//! Arts and humanities: materials and typefaces younger than the claimed date, broken provenance.

use crate::finding::{Finding, Outcome, Severity};
use anyhow::{Result, bail};
use serde::Deserialize;
use serde_json::json;
use std::sync::LazyLock;

pub struct First {
    pub year: i32,
    pub names: Vec<&'static str>,
    pub kind: &'static str,
    pub note: &'static str,
}
pub static FIRSTS: LazyLock<Vec<First>> = LazyLock::new(|| {
    include_str!("../lexicons/firsts.txt")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let v: Vec<&'static str> = l.split('|').collect();
            Some(First {
                year: v.first()?.parse().ok()?,
                names: v.get(1)?.split(';').collect(),
                kind: v.get(2)?,
                note: v.get(3)?,
            })
        })
        .collect()
});

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Object {
    #[serde(default)]
    pub label: String,
    /// Latest year of the claimed date of making
    pub claimed_year: i32,
    /// Pigments, supports, typefaces, techniques or isotopes found on the object
    pub found: Vec<String>,
}

fn plain(s: &str) -> String {
    s.to_lowercase()
        .replace(['\u{2019}', '\u{2018}'], "'")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn anachronism(x: &Object) -> Outcome {
    let mut o = Outcome::default();
    let mut unknown = vec![];
    for f in &x.found {
        let s = plain(f);
        // the most specific name wins ("rutile titanium white" before "titanium white")
        let hit = FIRSTS
            .iter()
            .flat_map(|e| e.names.iter().map(move |n| (n.len(), *n, e)))
            .filter(|(_, n, _)| {
                let p = format!(" {s} ");
                p.contains(&format!(" {n} "))
            })
            .max_by_key(|h| h.0);
        let Some((_, n, e)) = hit else {
            unknown.push(f.clone());
            continue;
        };
        o.ran("arts.anachronism", 1);
        let gap = e.year - x.claimed_year;
        if gap > 0 {
            let lab = if x.label.is_empty() {
                String::new()
            } else {
                format!("{}: ", x.label)
            };
            let sev = if gap >= 15 {
                Severity::High
            } else {
                Severity::Medium
            };
            o.push(Finding::new("arts.anachronism", sev, format!("{lab}{n} was not available before {}, {gap} years after the claimed date of {}", e.year, x.claimed_year)).evidence(json!({"found": f, "earliest": e.year, "claimed": x.claimed_year, "kind": e.kind, "note": e.note})));
        }
    }
    if !unknown.is_empty() {
        o.skip(
            "arts.anachronism",
            format!("no first-use date on file for: {}", unknown.join(", ")),
        );
    }
    o
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Life {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub born: Option<i32>,
    #[serde(default)]
    pub died: Option<i32>,
    #[serde(default)]
    pub from: Option<i32>,
    #[serde(default)]
    pub to: Option<i32>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Provenance {
    #[serde(default)]
    pub label: String,
    /// Claimed year of making
    #[serde(default)]
    pub created: Option<i32>,
    #[serde(default)]
    pub artist: Option<Life>,
    /// Owners in order
    #[serde(default)]
    pub owners: Vec<Life>,
    /// Year of the youngest tree ring in the panel or stretcher
    #[serde(default)]
    pub youngest_ring: Option<i32>,
}

pub fn provenance(p: &Provenance) -> Result<Outcome> {
    let mut o = Outcome::default();
    o.ran("arts.provenance", 1);
    let lab = if p.label.is_empty() {
        String::new()
    } else {
        format!("{}: ", p.label)
    };
    let mut bad =
        |s: Severity, m: String| o.push(Finding::new("arts.provenance", s, format!("{lab}{m}")));
    if let (Some(c), Some(a)) = (p.created, &p.artist) {
        if a.died.is_some_and(|d| c > d + 1) {
            bad(
                Severity::High,
                format!("dated {c}, after the artist's death in {}", a.died.unwrap()),
            );
        }
        if a.born.is_some_and(|b| c < b + 8) {
            bad(
                Severity::High,
                format!("dated {c}, but the artist was born in {}", a.born.unwrap()),
            );
        }
    }
    if let (Some(r), Some(c)) = (p.youngest_ring, p.created)
        && r > c
    {
        bad(
            Severity::High,
            format!("the wood still grew in {r}, after the claimed date of {c}"),
        );
    }
    let mut last: Option<(&str, i32)> = p.created.map(|c| ("creation", c));
    for (i, w) in p.owners.iter().enumerate() {
        let n = if w.name.is_empty() {
            format!("owner {}", i + 1)
        } else {
            w.name.clone()
        };
        if let (Some(f), Some(t)) = (w.from, w.to)
            && t < f
        {
            bail!("{n}: `to` is before `from`");
        }
        if let (Some(f), Some(c)) = (w.from, p.created)
            && f < c
        {
            bad(
                Severity::High,
                format!("{n} is listed from {f}, before the object was made in {c}"),
            );
        }
        if let (Some(f), Some(b)) = (w.from, w.born)
            && f < b
        {
            bad(
                Severity::High,
                format!("{n} is listed from {f} but was born in {b}"),
            );
        }
        if let (Some(f), Some(d)) = (w.from, w.died)
            && f > d
        {
            bad(
                Severity::High,
                format!("{n} acquired it in {f} but died in {d}"),
            );
        }
        if let (Some(t), Some(d)) = (w.to, w.died)
            && t > d + 5
        {
            bad(
                Severity::Medium,
                format!("{n} is listed until {t} but died in {d}"),
            );
        } else if let (Some(t), Some(d)) = (w.to, w.died)
            && t > d + 1
        {
            bad(
                Severity::Low,
                format!(
                    "{n} is listed until {t} but died in {d}; if the estate or heirs held it, the record should say so"
                ),
            );
        }
        if let (Some(f), Some((ln, l))) = (w.from, last) {
            if f < l && ln != "creation" {
                bad(
                    Severity::Medium,
                    format!("{n} is listed from {f} while {ln} still owned it until {l}"),
                );
            }
            if f - l > 40 {
                bad(
                    Severity::Low,
                    format!("no owner is recorded between {l} and {f}"),
                );
            }
            // standard due-diligence window for looted art
            if l < 1945 && f > 1933 && f - l > 2 {
                bad(
                    Severity::Medium,
                    format!("ownership is undocumented for part of 1933-1945 ({l} to {f})"),
                );
            }
        }
        if let Some(e) = w.to.or(w.from) {
            last = Some((w.name.as_str(), e));
        }
    }
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn anachronisms() {
        let x = |y: i32, f: &str| {
            anachronism(&Object {
                label: String::new(),
                claimed_year: y,
                found: vec![f.into()],
            })
        };
        assert_eq!(x(1914, "titanium white").findings.len(), 1); // Beltracchi's "Rotes Bild mit Pferden"
        assert!(x(1914, "Prussian blue").findings.is_empty());
        assert_eq!(x(2006, "Calibri").findings.len(), 0);
        assert!(x(1930, "titanium white (anatase)").findings.is_empty());
        assert_eq!(x(1930, "rutile titanium white").findings.len(), 1);
        assert_eq!(x(1500, "azurite").skipped.len(), 1);
    }
    #[test]
    fn provenance_breaks() {
        let p: Provenance = serde_json::from_str(r#"{"created":1890,"artist":{"born":1853,"died":1890},"owners":[{"name":"A","from":1891,"to":1936},{"name":"B","from":1950,"to":1970}]}"#).unwrap();
        assert_eq!(provenance(&p).unwrap().findings.len(), 1);
        let p: Provenance = serde_json::from_str(
            r#"{"created":1895,"artist":{"born":1853,"died":1890},"youngest_ring":1902}"#,
        )
        .unwrap();
        assert_eq!(provenance(&p).unwrap().findings.len(), 2);
    }
}
