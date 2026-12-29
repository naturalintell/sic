//! Retraction Watch: works cited after they were retracted, and the document's own record.

use crate::doc::{Doc, clip, text};
use crate::finding::{Finding, Outcome, Severity::*};
use anyhow::{Context, Result, bail};
use regex::Regex;
use serde_json::json;
use std::collections::HashMap;
use std::path::Path;
use std::sync::LazyLock;

pub struct Entry {
    /// yyyy-mm-dd
    pub date: String,
    pub nature: String,
    pub reasons: String,
}
/// Lines of `doi \t date \t nature \t reasons`, written by `sic fetch`.
pub static DB: LazyLock<Option<HashMap<String, Entry>>> = LazyLock::new(|| {
    let s = std::fs::read_to_string(
        text::external_dir()
            .or(text::cache_dir())?
            .join("retractions.tsv"),
    )
    .ok()?;
    Some(parse(&s))
});
pub fn parse(s: &str) -> HashMap<String, Entry> {
    s.lines()
        .filter_map(|l| {
            let mut c = l.split('\t');
            Some((
                c.next()?.to_string(),
                Entry {
                    date: c.next()?.into(),
                    nature: c.next()?.into(),
                    reasons: c.next().unwrap_or("").into(),
                },
            ))
        })
        .collect()
}

/// Shrinks the 69 MB Retraction Watch CSV to what the check needs.
pub fn compact(csv: &[u8]) -> Result<String> {
    let mut r = csv::ReaderBuilder::new().flexible(true).from_reader(csv);
    let h = r.headers()?.clone();
    let col = |n: &str| {
        h.iter()
            .position(|x| x.trim_start_matches('\u{feff}') == n)
            .with_context(|| format!("column {n} missing"))
    };
    let (d, dt, na, re) = (
        col("OriginalPaperDOI")?,
        col("RetractionDate")?,
        col("RetractionNature")?,
        col("Reason")?,
    );
    let mut v: Vec<(String, String, String, String)> = vec![];
    for x in r.byte_records().flatten() {
        let g = |i: usize| {
            String::from_utf8_lossy(x.get(i).unwrap_or(b""))
                .trim()
                .to_string()
        };
        let doi = g(d).to_lowercase();
        if !doi.starts_with("10.") {
            continue;
        }
        let q = g(dt);
        let p: Vec<u32> = q
            .split([' ', '/'])
            .take(3)
            .filter_map(|x| x.parse().ok())
            .collect();
        let date = if let [m, d, y] = p[..] {
            format!("{y:04}-{m:02}-{d:02}")
        } else {
            continue;
        };
        let reasons: Vec<String> = g(re)
            .split(';')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .take(4)
            .collect();
        v.push((doi, date, g(na), reasons.join("; ").replace('\t', " ")));
    }
    if v.len() < 1000 {
        bail!("only {} usable rows", v.len());
    }
    // one row per work, the latest event wins, so a reinstated paper is no longer retracted
    v.sort();
    let mut m: HashMap<String, (String, String, String)> = HashMap::new();
    for (doi, a, b, c) in v {
        // a later correction does not undo a retraction
        if matches!(m.get(&doi), Some(o) if o.1 == "Retraction" && b != "Reinstatement") {
            continue;
        }
        m.insert(doi, (a, b, c));
    }
    let mut v: Vec<String> = m
        .into_iter()
        .filter(|(_, x)| x.1 == "Retraction" || x.1 == "Expression of concern")
        .map(|(d, (a, b, c))| format!("{d}\t{a}\t{b}\t{c}"))
        .collect();
    v.sort();
    Ok(v.join("\n"))
}

static NOTICE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\bRETRACTED(?: ARTICLE)?\s*:|\bthis (?:article|paper) has been retracted\b|\b(?:editors?(?:-in-chief)?|publisher|journal|authors?)[^.]{0,80}\b(?:have|has|had|is|are) (?:retract(?:ed|ing)) this (?:article|paper)\b").unwrap()
});

pub fn check(d: &Doc, blind: bool) -> Outcome {
    let mut o = Outcome::default();
    if !blind {
        o.ran("record.retracted", 1);
        let head = clip(&d.text, 4000);
        let own = d.doi.as_ref().map(|x| x.to_lowercase());
        let rec = DB.as_ref().and_then(|m| m.get_key_value(own.as_deref()?));
        if let Some((doi, e)) = rec {
            o.push(
                Finding::new(
                    "record.retracted",
                    if e.nature == "Retraction" {
                        High
                    } else {
                        Medium
                    },
                    format!(
                        "this document ({doi}) has a {} on record since {}",
                        e.nature.to_lowercase(),
                        e.date
                    ),
                )
                .evidence(json!({"reasons": e.reasons, "source": "Retraction Watch"})),
            );
        } else if let Some(m) = d
            .title
            .as_deref()
            .and_then(|t| NOTICE.find(t))
            .or_else(|| NOTICE.find(&head))
        {
            o.push(Finding::new(
                "record.retracted",
                High,
                format!(
                    "the document carries a retraction notice: \"{}\"",
                    m.as_str()
                ),
            ));
        }
    }
    let Some(db) = DB.as_ref() else {
        if !d.refs.is_empty() {
            o.skip(
                "refs.retracted",
                "no retraction list yet: run `sic fetch` once",
            );
        }
        return o;
    };
    let n = d.refs.iter().filter(|r| r.doi.is_some()).count();
    if n == 0 {
        return o;
    }
    o.ran("refs.retracted", n as u64);
    let hits: Vec<_> = d
        .refs
        .iter()
        .filter_map(|r| {
            let k = r.doi.as_ref()?.to_lowercase();
            if d.doi.as_ref().is_some_and(|x| x.to_lowercase() == k) {
                return None;
            }
            let e = db.get(&k)?;
            (e.nature == "Retraction").then_some((r, k, e))
        })
        .collect();
    if hits.is_empty() {
        return o;
    }
    let before = |e: &Entry| {
        d.year.is_some_and(|y| {
            e.date
                .get(..4)
                .and_then(|x| x.parse::<i32>().ok())
                .is_some_and(|r| r < y)
        })
    };
    let early = hits.iter().filter(|h| before(h.2)).count();
    let sev = if hits.len() >= 3 { Medium } else { Low };
    o.push(Finding::new("refs.retracted", sev, format!("{} of {n} cited works have been retracted{}", hits.len(), if early > 0 { format!(", {early} of them before this paper's year") } else { String::new() }))
        .evidence(json!({"cited": hits.iter().map(|(r, k, e)| json!({"reference": r.key, "doi": k, "retracted": e.date, "before_this_paper": before(e), "reasons": e.reasons})).collect::<Vec<_>>()})));
    o
}

const PPS: &str = "https://raw.githubusercontent.com/scienceverse/snapshots/data/databases/pps/";
const RW: &str =
    "https://gitlab.com/crossref/retraction-watch-data/-/raw/main/retraction_watch.csv";

/// Downloads the public lists this repository does not ship.
pub fn fetch(dir: &Path) -> Result<serde_json::Value> {
    std::fs::create_dir_all(dir)?;
    let mut rep = vec![];
    for f in [
        "tortured.csv",
        "scigen.csv",
        "mathgen.csv",
        "sbir.csv",
        "dada.csv",
    ] {
        rep.push(match crate::net::get(&format!("{PPS}{f}")) {
            Ok(b) => {
                std::fs::write(dir.join(f), &b)?;
                json!({"file": f, "bytes": b.len()})
            }
            Err(e) => json!({"file": f, "error": format!("{e:#}")}),
        });
    }
    rep.push(match crate::net::get(RW).and_then(|b| compact(&b)) {
        Ok(s) => {
            std::fs::write(dir.join("retractions.tsv"), &s)?;
            json!({"file": "retractions.tsv", "works": s.lines().count()})
        }
        Err(e) => json!({"file": "retractions.tsv", "error": format!("{e:#}")}),
    });
    Ok(
        json!({"directory": dir, "files": rep, "sources": ["Problematic Paper Screener via scienceverse/snapshots", "Retraction Watch database, Crossref"]}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn notice() {
        assert!(NOTICE.is_match("RETRACTED ARTICLE: On things"));
        assert!(
            NOTICE.is_match("The Editor-in-Chief and the publisher have retracted this article.")
        );
        assert!(
            !NOTICE
                .is_match("We excluded retracted articles. The authors have studied this article.")
        );
    }
}
