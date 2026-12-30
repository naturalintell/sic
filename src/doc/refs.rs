//! Reference lists: parsing, checks that need no network, and an online resolver.

use super::{Doc, Ref, clip};
use crate::finding::{Finding, Outcome, Severity};
use regex::Regex;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex};
#[cfg(not(target_family = "wasm"))]
use std::time::Duration;
use std::time::Instant;

macro_rules! re {
    ($n:ident, $p:expr) => {
        static $n: LazyLock<Regex> = LazyLock::new(|| Regex::new($p).unwrap());
    };
}
re!(DOI, r#"(?i)\b(10\.\d{4,9}/[^\s"<>\{\}|\\^`]+)"#);
re!(
    ARXIV,
    r"(?i)arxiv(?:\.org/(?:abs|pdf)/|\s*(?:preprint)?\s*(?:arxiv)?\s*[:. ]\s*)\s*(\d{4}\.\d{3,6}|[a-z-]+(?:\.[A-Z]{2})?/\d{7})"
);
re!(
    YEAR,
    r"(?:^|[^\d./:-])((?:1[6-9]|20)\d{2})[a-z]?(?:$|[^\d/-])"
);
re!(
    ISBN,
    r"(?i)\bISBN(?:-1[03])?:?\s*((?:97[89][- ]?)?(?:\d[- ]?){9}[\dXx])\b"
);
re!(ORCID, r"\b(\d{4}-\d{4}-\d{4}-\d{3}[\dX])\b");
re!(URL, r#"https?://[^\s"<>\{\}|\\^`]+"#);
re!(
    HEAD,
    r"(?mi)^[\s\d.]*(?:references(?: and notes)?|bibliography|literature cited|works cited|reference list)\s*:?\s*$"
);
re!(
    NUMBERED,
    r"(?m)^[ \t]*(?:\[(\d{1,4})\][ \t]*|(\d{1,3})\.[ \t]+)"
);
re!(MARK, r"\[\d{1,4}\] ?\p{Lu}");
re!(
    PLACE,
    r#"(?i)\[citation needed\]|\bx{4}\.x{4,5}\b|\b10\.x{4}|\b10\.\d{4,5}/(?:x{3,}|example|placeholder|123456(?:78|789)?|abcde?f?)\b|\binsert (?:citation|reference)\b|\(author,? (?:year|n\.?d\.?)\)|\bauthor(?:'s)? names?\b.*\bjournal name\b|\barxiv:x{4}|\bfirstname lastname\b|\[(?:author|title|journal|year|doi)\]|\bjohn doe\b.*\bjane (?:doe|smith)\b"#
);

pub fn clean_doi(s: &str) -> String {
    let s = s
        .trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_start_matches("dx.")
        .trim_start_matches("doi.org/")
        .trim_start_matches("doi:")
        .trim();
    let mut s = s.trim_end_matches(['.', ',', ';', ':']).to_string();
    while s.ends_with(')') && s.matches('(').count() < s.matches(')').count()
        || s.ends_with(']') && !s.contains('[')
    {
        s.pop();
    }
    s
}

pub fn parse_one(raw: &str) -> Ref {
    let raw: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut r = Ref {
        raw: clip(&raw, 700),
        ..Default::default()
    };
    r.doi = DOI.captures(&raw).map(|c| clean_doi(&c[1]));
    r.arxiv = ARXIV.captures(&raw).map(|c| c[1].to_string());
    r.url = URL
        .find(&raw)
        .map(|m| m.as_str().trim_end_matches(['.', ',', ')']).to_string());
    // identifiers and page ranges also contain four digits: drop them first
    let bare = URL.replace_all(&raw, " ");
    let bare = DOI.replace_all(&bare, " ");
    let bare = ARXIV.replace_all(&bare, " ");
    static PAGES: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\d+\s?[\u{2013}\u{2014}-]\s?\d+").unwrap());
    let bare = PAGES.replace_all(&bare, " ");
    let years: Vec<i32> = YEAR
        .captures_iter(&bare)
        .filter_map(|c| c[1].parse().ok())
        .collect();
    static PAREN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\(((?:1[6-9]|20)\d{2})[a-z]?(?:,[^)]*)?\)").unwrap());
    r.year = PAREN
        .captures(&bare)
        .and_then(|c| c[1].parse().ok())
        .or(years
            .iter()
            .rev()
            .find(|y| **y <= today_year() + 1)
            .or(years.last())
            .copied());
    static QUOTED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new("[\u{201c}\"]([^\u{201d}\"]{12,300})[\u{201d}\"]").unwrap());
    r.title = QUOTED
        .captures(&raw)
        .map(|c| c[1].trim_end_matches([',', '.']).to_string())
        .or_else(|| guess_title(&bare));
    static FIRST: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\p{Lu}[\p{L}'\u{2019}-]{2,}").unwrap());
    r.author = FIRST.find(&bare).map(|m| m.as_str().to_string());
    r
}

/// Longest sentence that reads like a title rather than a list of names.
fn guess_title(s: &str) -> Option<String> {
    let mut best: Option<(f64, &str)> = None;
    static CUT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\(\d{4}[a-z]?\)[.,]?|[.?!]\s+|\s{2,}").unwrap());
    for p in CUT.split(s) {
        let p = p.trim().trim_matches([',', '.', ' ']);
        let w: Vec<&str> = p.split_whitespace().collect();
        if w.len() < 3 {
            continue;
        }
        let low = w
            .iter()
            .filter(|x| {
                x.chars().next().is_some_and(|c| c.is_lowercase())
                    && x.len() > 2
                    && !matches!(**x, "and" | "et" | "al" | "eds" | "vol" | "pp")
            })
            .count();
        let score = low as f64 * 2.0 + w.len() as f64 * 0.2
            - p.matches(',').count() as f64
            - p.chars().filter(|c| c.is_ascii_digit()).count() as f64 * 0.4;
        if low >= 2 && best.is_none_or(|b| score > b.0) {
            best = Some((score, p));
        }
    }
    best.map(|b| b.1.to_string())
}

/// Splits the reference section of plain or extracted text.
pub fn from_text(t: &str) -> Vec<Ref> {
    let Some(h) = HEAD.find_iter(t).last() else {
        return vec![];
    };
    let mut sec = &t[h.end()..];
    static END: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?mi)^\s*(?:appendix|appendices|supplementary|supporting information|[A-Z]\.?\s+appendix|checklist|author contributions|acknowledge?ments?)\b.*$").unwrap()
    });
    if let Some(e) = END.find_iter(sec).find(|m| m.start() > 400) {
        sec = &sec[..e.start()];
    }
    let marks: Vec<(usize, usize, u32)> = NUMBERED
        .captures_iter(sec)
        .map(|c| {
            (
                c.get(0).unwrap().start(),
                c.get(0).unwrap().end(),
                c.get(1).or(c.get(2)).unwrap().as_str().parse().unwrap_or(0),
            )
        })
        .collect();
    // Keep the longest run of markers that count up. Extraction may lose a few or start on a later page.
    let mut seq: Vec<(usize, usize, u32)> = vec![];
    for (i, m) in marks
        .iter()
        .enumerate()
        .filter(|(i, m)| *i < 12 || m.2 == 1)
    {
        let mut run = vec![*m];
        for x in &marks[i + 1..] {
            let last = run.last().unwrap().2;
            if x.2 > last && x.2 <= last + 3 {
                run.push(*x);
            }
        }
        if run.len() > seq.len() {
            seq = run;
        }
    }
    let mut out = vec![];
    if seq.len() >= 3 {
        for (i, m) in seq.iter().enumerate() {
            let e = seq.get(i + 1).map_or(sec.len().min(m.1 + 900), |n| n.0);
            let mut e = e.min(m.1 + 1500);
            while !sec.is_char_boundary(e) {
                e -= 1;
            }
            let mut r = parse_one(&sec[m.1..e].replace("-\n", "").replace('\n', " "));
            r.key = m.2.to_string();
            out.push(r);
        }
        return out;
    }
    // author-year lists: an entry ends with a line that ends in a full stop
    let mut cur = String::new();
    static START: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^\s*\p{Lu}[\p{L}'\u{2019}. -]*(?:,|\s\p{Lu}|\s(?:and|et))").unwrap()
    });
    let mut lines = sec.lines().peekable();
    while let Some(l) = lines.next() {
        let l = l.trim();
        if l.is_empty() || l.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        if cur.ends_with('-') {
            cur.pop();
        } else if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(l);
        let next = lines.peek().map(|s| s.trim()).unwrap_or("");
        let has_year = YEAR.is_match(&cur);
        if cur.len() > 40
            && has_year
            && (l.ends_with('.') || l.ends_with(|c: char| c.is_ascii_digit()) || next.is_empty())
            && (next.is_empty() || START.is_match(next))
        {
            let mut r = parse_one(&cur);
            r.key = (out.len() + 1).to_string();
            out.push(r);
            cur.clear();
        }
        if cur.len() > 1500 {
            cur.clear();
        }
    }
    out
}

pub fn bibtex(s: &str) -> Vec<Ref> {
    static ENTRY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?m)@(\w+)\s*\{\s*([^,\s]+)\s*,").unwrap());
    static FIELD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b([a-z]+)\s*=\s*").unwrap());
    let es: Vec<(usize, usize, String, String)> = ENTRY
        .captures_iter(s)
        .map(|c| {
            (
                c.get(0).unwrap().start(),
                c.get(0).unwrap().end(),
                c[1].to_lowercase(),
                c[2].to_string(),
            )
        })
        .collect();
    let mut out = vec![];
    for (i, e) in es.iter().enumerate() {
        if matches!(e.2.as_str(), "string" | "preamble" | "comment") {
            continue;
        }
        let body = &s[e.1..es.get(i + 1).map_or(s.len(), |n| n.0)];
        let mut f: HashMap<String, String> = HashMap::new();
        let mut p = 0;
        while let Some(c) = FIELD.captures_at(body, p) {
            let st = c.get(0).unwrap().end();
            let b = body.as_bytes();
            let (v, end) = match b.get(st) {
                Some(b'{') => {
                    let mut depth = 0;
                    let mut j = st;
                    while j < b.len() {
                        depth += (b[j] == b'{') as i32 - (b[j] == b'}') as i32;
                        j += 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    (&body[st + 1..j.saturating_sub(1).max(st + 1)], j)
                }
                Some(b'"') => {
                    let j = body[st + 1..].find('"').map_or(body.len(), |x| x + st + 1);
                    (&body[st + 1..j], j + 1)
                }
                _ => {
                    let j = body[st..]
                        .find([',', '\n', '}'])
                        .map_or(body.len(), |x| x + st);
                    (&body[st..j], j)
                }
            };
            f.insert(
                c[1].to_lowercase(),
                v.replace(['{', '}'], "")
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
            );
            p = end.max(st).min(body.len());
        }
        let g = |k: &str| f.get(k).cloned().filter(|v| !v.is_empty());
        let raw = [
            g("author"),
            g("title"),
            g("journal").or(g("booktitle")),
            g("year"),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(". ");
        let aid = g("eprint").or_else(|| ARXIV.captures(body).map(|c| c[1].to_string()));
        out.push(Ref {
            key: e.3.clone(),
            raw: clip(&raw, 700),
            title: g("title"),
            year: g("year").and_then(|y| y.get(..4).and_then(|y| y.parse().ok())),
            doi: g("doi").map(|d| clean_doi(&d)),
            arxiv: aid,
            pmid: g("pmid"),
            url: g("url"),
            journal: g("journal").or(g("booktitle")),
            author: g("author").map(|a| {
                let a = a.split(" and ").next().unwrap().to_string();
                if let Some((l, _)) = a.split_once(',') {
                    l.into()
                } else {
                    a.rsplit(' ').next().unwrap().into()
                }
            }),
            cited: None,
        });
    }
    out
}

/// Best guess at the document's own year: metadata, then the newest cited year.
pub fn guess_year(d: &Doc) -> Option<i32> {
    let m = d
        .meta
        .get("CreationDate")
        .and_then(|c| {
            c.trim_start_matches("D:")
                .get(..4)
                .and_then(|y| y.parse::<i32>().ok())
        })
        .filter(|y| (1990..2100).contains(y));
    m
}

pub fn today_year() -> i32 {
    let s = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    1970 + (s as f64 / 31_556_952.0) as i32
}
fn today_yymm() -> i32 {
    let s = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as f64
        / 31_556_952.0;
    (1970 + s as i32 - 2000) * 100 + (s.fract() * 12.0) as i32 + 1
}

fn isbn_ok(s: &str) -> bool {
    let d: Vec<u32> = s
        .chars()
        .filter_map(|c| {
            if c == 'X' || c == 'x' {
                Some(10)
            } else {
                c.to_digit(10)
            }
        })
        .collect();
    match d.len() {
        10 => {
            d.iter()
                .enumerate()
                .map(|(i, x)| x * (10 - i as u32))
                .sum::<u32>()
                % 11
                == 0
        }
        13 => {
            d.iter()
                .enumerate()
                .map(|(i, x)| x * if i % 2 == 0 { 1 } else { 3 })
                .sum::<u32>()
                % 10
                == 0
        }
        _ => true,
    }
}
fn orcid_ok(s: &str) -> bool {
    let d: Vec<u32> = s
        .chars()
        .filter(|c| *c != '-')
        .map(|c| {
            if c == 'X' {
                10
            } else {
                c.to_digit(10).unwrap()
            }
        })
        .collect();
    let t = d[..15].iter().fold(0, |t, x| (t + x) * 2 % 11);
    (12 - t) % 11 == d[15]
}

pub fn check(d: &Doc) -> Outcome {
    let mut o = Outcome::default();
    let now = today_year();
    let n = d.refs.len() as u64;
    if n == 0 {
        o.skip("refs.*", "no reference list recognised");
        return o;
    }
    o.ran("refs.impossible", n);
    o.ran("refs.placeholder", n);
    let doc_year = d.year.unwrap_or(now).min(now);
    for r in &d.refs {
        let merged = r.raw.len() > 600
            || YEAR.find_iter(&r.raw).count() > 3
            || MARK.find_iter(&r.raw).count() > 0;
        let at = json!({"reference": r.key, "text": clip(&r.raw, 260)});
        let mut bad = |sev, why: String| {
            o.findings.push(
                Finding::new(
                    "refs.impossible",
                    sev,
                    format!("reference {}: {why}", r.key),
                )
                .at(at.clone()),
            )
        };
        if let Some(a) = &r.arxiv
            && let Some((ym, num)) = a.split_once('.')
            && let Ok(ym) = ym.parse::<i32>()
        {
            let (yy, mm) = (ym / 100, ym % 100);
            if ym < 704 || !(1..=12).contains(&mm) {
                bad(
                    Severity::High,
                    format!(
                        "arXiv:{a} cannot exist (identifiers start with a year and a month, from 0704)"
                    ),
                );
            } else if ym > today_yymm() {
                bad(Severity::High, format!("arXiv:{a} is dated in the future"));
            } else if (ym >= 1501 && num.len() != 5) || (ym < 1501 && num.len() != 4) {
                bad(
                    Severity::Medium,
                    format!("arXiv:{a} has the wrong number of digits for its date"),
                );
            } else if let Some(y) = r.year
                && y < 2000 + yy - 1
                && y > 1990
                && !merged
                // text after the identifier usually belongs to the next entry
                && r.raw.split_once(a.as_str()).is_none_or(|(_, t)| t.chars().filter(|c| c.is_alphabetic()).count() < 15)
                && !YEAR.captures_iter(&r.raw).any(|c| c[1].parse::<i32>().is_ok_and(|x| x >= 2000 + yy - 1 && x <= now))
            {
                bad(
                    Severity::Low,
                    format!("dated {y}, but arXiv:{a} was issued in {}", 2000 + yy),
                );
            }
        }
        if let Some(y) = r.year {
            if merged {
            } else if y > now + 1 {
                bad(Severity::Medium, format!("dated {y}, in the future"));
            } else if y > doc_year + 1 {
                bad(
                    Severity::Medium,
                    format!("dated {y}, but the document itself is from {doc_year}"),
                );
            }
        }
        if let Some(c) = ISBN.captures(&r.raw)
            && !isbn_ok(&c[1])
        {
            bad(
                Severity::Low,
                format!("ISBN {} fails its check digit", &c[1]),
            );
        }
        if let Some(m) = PLACE.find(&r.raw) {
            o.findings.push(
                Finding::new(
                    "refs.placeholder",
                    Severity::High,
                    format!(
                        "reference {} contains placeholder text: \"{}\"",
                        r.key,
                        clip(m.as_str(), 80)
                    ),
                )
                .at(at),
            );
        }
    }
    if d.refs.iter().any(|r| r.cited.is_some()) {
        o.ran("refs.uncited", n);
        let un: Vec<&Ref> = d.refs.iter().filter(|r| r.cited == Some(0)).collect();
        if un.len() >= 5 && un.len() * 10 >= d.refs.len() {
            o.push(
                Finding::new(
                    "refs.uncited",
                    if un.len() * 4 >= d.refs.len() {
                        Severity::Medium
                    } else {
                        Severity::Low
                    },
                    format!(
                        "{} of {} references are never cited in the text",
                        un.len(),
                        d.refs.len()
                    ),
                )
                .at(json!({"references": un.iter().take(40).map(|r| &r.key).collect::<Vec<_>>()})),
            );
        }
    }
    let dois = d.refs.iter().filter(|r| r.doi.is_some()).count();
    o.skip("refs.resolve", format!("needs the network: run `sic refs <file> --online` to check that these {n} references exist ({dois} have DOIs)"));
    o
}

/// ORCID check digits and placeholder citations in running text.
pub fn check_body(d: &Doc) -> Outcome {
    let mut o = Outcome::default();
    for c in ORCID.captures_iter(&d.text) {
        o.ran("refs.impossible", 1);
        if !orcid_ok(&c[1]) {
            o.push(
                Finding::new(
                    "refs.impossible",
                    Severity::Low,
                    format!("ORCID {} fails its check digit", &c[1]),
                )
                .at(d.at(c.get(0).unwrap().start())),
            );
        }
    }
    for m in PLACE.find_iter(&d.text).take(5) {
        if d.refs.iter().any(|r| r.raw.contains(m.as_str())) {
            continue;
        }
        o.push(
            Finding::new(
                "refs.placeholder",
                Severity::Medium,
                format!("placeholder left in the text: \"{}\"", clip(m.as_str(), 80)),
            )
            .at(d.at(m.start())),
        );
    }
    o
}

// ------------------------------------------------------------------ online

fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| {
            w.len() > 2
                && !matches!(
                    *w,
                    "the" | "and" | "for" | "with" | "from" | "using" | "via"
                )
        })
        .map(|w| w.to_string())
        .collect()
}
/// Share of words two titles have in common (Dice).
pub fn title_sim(a: &str, b: &str) -> f64 {
    let (a, b) = (words(a), words(b));
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let mut c: HashMap<&str, i32> = HashMap::new();
    b.iter().for_each(|w| *c.entry(w).or_default() += 1);
    let hit = a
        .iter()
        .filter(|w| {
            c.get_mut(w.as_str()).is_some_and(|k| {
                *k -= 1;
                *k >= 0
            })
        })
        .count();
    2.0 * hit as f64 / (a.len() + b.len()) as f64
}

/// Titles at least this alike are the same work. Set on 55 real references and 20 invented ones.
const SAME: f64 = 0.85;
const FIELDS: &str = "title,DOI,original-title,subtitle,short-title,author,issued";

/// Where a reference is registered: (on arXiv?, identifier).
fn place(r: &Ref) -> Option<(bool, String)> {
    // ACM prints identifiers under 10.5555 for papers that have no DOI, such as those of NeurIPS and ICML
    if let Some(d) = r.doi.as_ref().filter(|d| !d.starts_with("10.5555/")) {
        let low = d.to_lowercase();
        return Some(match low.strip_prefix("10.48550/arxiv.") {
            Some(a) => (true, plain_id(a)),
            None => (false, low),
        });
    }
    r.arxiv.as_ref().map(|a| (true, plain_id(a)))
}

/// An arXiv identifier without its version.
fn plain_id(a: &str) -> String {
    static V: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"v\d+$").unwrap());
    V.replace(a.trim(), "").to_lowercase()
}

/// Whether the registered first author is the one cited.
fn same_author(w: &Value, r: &Ref) -> bool {
    let a = w["author"][0]["family"]
        .as_str()
        .unwrap_or("")
        .to_lowercase();
    // free text starts with the authors
    let cited = r.author.clone().unwrap_or_else(|| clip(&r.raw, 40));
    a.chars().count() >= 3 && cited.to_lowercase().contains(&a)
}

/// The same year or the next: with the same author, a work cited under a translated or changed title.
fn same_year(w: &Value, r: &Ref) -> bool {
    let y = w["issued"]["date-parts"][0][0].as_i64();
    matches!((y, r.year), (Some(y), Some(z)) if (y - z as i64).abs() <= 1)
}

/// How well a registered work fits the printed reference, over every form of its title.
fn fits(w: &Value, title: &str, raw: &str, searched: bool) -> f64 {
    // registered titles carry formulas and italics as markup
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^<>]*>").unwrap());
    let all = |k: &str| {
        w[k].as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| t.as_str())
    };
    let main = w["title"][0].as_str().unwrap_or("");
    all("title")
        .chain(all("original-title"))
        .chain(all("short-title"))
        .map(String::from)
        .chain(all("subtitle").map(|s| format!("{main} {s}")))
        // compare with the whole entry too, since title parsing can fail
        .map(|t| {
            let t = TAG.replace_all(&t, " ");
            // the words of a short title can turn up anywhere, for example in the journal's name
            let anywhere = !searched || words(&t).len() >= 5;
            title_sim(title, &t).max(if anywhere { contained(&t, raw) } else { 0.0 })
        })
        .fold(0.0, f64::max)
}

/// Crossref and arXiv are free services run for everyone: ask in batches, one request at a time, and keep
/// to the pace they state.
pub struct Online {
    agent: crate::net::Agent,
    /// Earliest time of the next request, to Crossref, arXiv and doi.org
    #[cfg_attr(target_family = "wasm", allow(dead_code))]
    next: [Mutex<Option<Instant>>; 3],
    /// doi.org did not answer once: do not wait for it on every reference
    no_doi_org: AtomicBool,
    pub crossref: String,
    pub arxiv: String,
    pub handles: String,
}
#[derive(Clone)]
enum Got {
    Work(Value),
    /// The DOI exists, but Crossref does not hold its record
    Elsewhere(String),
    /// The registry that decides says that there is no such identifier
    Missing,
    /// Crossref does not know the DOI, and doi.org could not be asked
    Unknown,
    Failed(String),
}

impl Default for Online {
    fn default() -> Self {
        let env = |k: &str, d: &str| std::env::var(k).unwrap_or(d.into());
        Online {
            agent: crate::net::agent(25),
            next: Default::default(),
            no_doi_org: Default::default(),
            crossref: env("SIC_CROSSREF", "https://api.crossref.org"),
            arxiv: env("SIC_ARXIV", "https://export.arxiv.org/api/query"),
            handles: env("SIC_DOI", "https://doi.org/api/handles"),
        }
    }
}

fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.~/".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

impl Online {
    #[cfg(target_family = "wasm")]
    fn get(&self, url: &str) -> Result<(u16, String), String> {
        let () = self.agent;
        match crate::net::ask(url) {
            Ok((0, _)) => Err("no answer".into()),
            r => r.map_err(|e| e.to_string()),
        }
    }
    #[cfg(not(target_family = "wasm"))]
    fn get(&self, url: &str) -> Result<(u16, String), String> {
        const TRIES: u32 = 4;
        let arxiv = url.starts_with(&self.arxiv);
        let doi_org = url.starts_with(&self.handles);
        let mut next = self.next[arxiv as usize + 2 * doi_org as usize]
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        for k in 0..TRIES {
            if let Some(w) = next.and_then(|t| t.checked_duration_since(Instant::now())) {
                std::thread::sleep(w);
            }
            let last = k + 1 == TRIES;
            match self.agent.get(url).call() {
                Ok(mut r) => {
                    let s = r.status().as_u16();
                    let head = |n: &str| -> Option<f64> {
                        let v = r.headers().get(n)?.to_str().ok()?;
                        v.trim_end_matches('s').parse().ok()
                    };
                    // arXiv asks for three seconds between requests; Crossref states its limit in the reply
                    let mut gap = if arxiv {
                        3.0
                    } else if doi_org {
                        0.2
                    } else {
                        let per = head("x-rate-limit-limit").unwrap_or(20.0).max(0.1);
                        1.1 * head("x-rate-limit-interval").unwrap_or(1.0) / per
                    };
                    let busy = matches!(s, 429 | 500..=599);
                    if busy {
                        gap = head("retry-after").unwrap_or(0.0).max((3 << k) as f64);
                    }
                    *next = Some(Instant::now() + Duration::from_secs_f64(gap.clamp(0.0, 30.0)));
                    if busy && !last {
                        continue;
                    }
                    return r
                        .body_mut()
                        .read_to_string()
                        .map(|b| (s, b))
                        .map_err(|e| e.to_string());
                }
                Err(e) if last => return Err(e.to_string()),
                Err(_) => *next = Some(Instant::now() + Duration::from_millis(800)),
            }
        }
        Err("gave up".into())
    }
    fn items(&self, url: &str) -> Result<Vec<Value>, String> {
        match self.get(url)? {
            (200, b) => {
                let v = serde_json::from_str::<Value>(&b).map_err(|e| e.to_string())?;
                Ok(v["message"]["items"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default())
            }
            (s, _) => Err(format!("HTTP {s}")),
        }
    }
    fn doi(&self, doi: &str) -> Got {
        match self.get(&format!("{}/works/{}", self.crossref, enc(doi))) {
            Ok((200, b)) => serde_json::from_str::<Value>(&b)
                .map(|v| Got::Work(v["message"].clone()))
                .unwrap_or(Got::Failed("unreadable reply".into())),
            Ok((404, _)) => self.absent(doi),
            Ok((s, _)) => Got::Failed(format!("HTTP {s}")),
            Err(e) => Got::Failed(e),
        }
    }
    /// Crossref holds only its own members' records, and lacks a few of those. Whether a DOI exists is for
    /// doi.org to say.
    fn absent(&self, doi: &str) -> Got {
        if !self.no_doi_org.load(Relaxed) {
            if let Ok((_, b)) = self.get(&format!("{}/{}", self.handles, enc(doi)))
                && let Ok(v) = serde_json::from_str::<Value>(&b)
            {
                match v["responseCode"].as_i64() {
                    Some(1 | 200) => return Got::Elsewhere("registered at doi.org".into()),
                    Some(100) => return Got::Missing,
                    _ => {}
                }
            }
            self.no_doi_org.store(true, Relaxed);
        }
        match self.get(&format!("{}/works/{}/agency", self.crossref, enc(doi))) {
            Ok((200, b)) => {
                let v = serde_json::from_str::<Value>(&b).unwrap_or_default();
                let a = &v["message"]["agency"];
                let n = a["label"].as_str().or(a["id"].as_str());
                Got::Elsewhere(format!("registered with {}", n.unwrap_or("another agency")))
            }
            Ok((404, _)) => Got::Unknown,
            Ok((s, _)) => Got::Failed(format!("HTTP {s}")),
            Err(e) => Got::Failed(e),
        }
    }
    /// The registered work that fits a printed reference best, and how well.
    fn closest(&self, title: &str, r: &Ref) -> Result<(f64, Value), String> {
        let raw = &r.raw;
        // entries from XML run authors, title and pages together, which no search can take apart
        let v = self.search(&if r.title.is_some() {
            let y = r.year.map(|y| y.to_string()).unwrap_or_default();
            format!(
                "{} {} {y}",
                clip(title, 250),
                r.author.as_deref().unwrap_or("")
            )
        } else {
            clip(raw, 300)
        })?;
        let best = v
            .into_iter()
            .map(|w| (fits(&w, title, raw, true), w))
            .max_by(|a, b| a.0.total_cmp(&b.0));
        Ok(best.unwrap_or((0.0, Value::Null)))
    }
    fn search(&self, q: &str) -> Result<Vec<Value>, String> {
        self.items(&format!(
            "{}/works?rows=5&select={FIELDS}&query.bibliographic={}",
            self.crossref,
            enc(q)
        ))
    }
    fn arxiv_many(&self, ids: &[&str]) -> Result<HashMap<String, Got>, String> {
        let (s, b) = self.get(&format!(
            "{}?max_results={}&id_list={}",
            self.arxiv,
            ids.len(),
            ids.iter().map(|i| enc(i)).collect::<Vec<_>>().join(",")
        ))?;
        if s != 200 {
            return Err(format!("HTTP {s}"));
        }
        let x = roxmltree::Document::parse(&b).map_err(|_| "unreadable reply".to_string())?;
        let mut m = HashMap::new();
        for e in x.descendants().filter(|n| n.tag_name().name() == "entry") {
            let g = |t: &str| {
                e.descendants()
                    .find(|n| n.tag_name().name() == t)
                    .and_then(|n| n.text())
                    .unwrap_or("")
                    .to_string()
            };
            if let Some((_, id)) = g("id").split_once("/abs/")
                && !g("title").is_empty()
            {
                let first = g("name");
                let year = g("published").get(..4).and_then(|y| y.parse::<i64>().ok());
                m.insert(
                    plain_id(id),
                    Got::Work(
                        json!({"title": [g("title")], "issued": {"date-parts": [[year]]},
                    "author": [{"family": first.split_whitespace().last()}]}),
                    ),
                );
            }
        }
        Ok(m)
    }
    fn arxiv(&self, id: &str) -> Got {
        match self.arxiv_many(&[id]) {
            Ok(m) => m.into_values().next().unwrap_or(Got::Missing),
            Err(e) => Got::Failed(e),
        }
    }
    /// Fetches what it can in a few large requests. What stays out is asked for one by one, so nothing is
    /// called missing on the word of a batch alone.
    fn ahead(&self, refs: &[Ref]) -> HashMap<String, Got> {
        let mut m = HashMap::new();
        let (mut dois, mut ids) = (vec![], vec![]);
        for r in refs {
            match place(r) {
                Some((true, a)) => ids.push(a),
                Some((false, d)) if !d.contains(',') => dois.push(d),
                _ => {}
            }
        }
        for c in dois.chunks(40).filter(|c| c.len() > 1) {
            let f: Vec<String> = c.iter().map(|d| format!("doi:{}", enc(d))).collect();
            let url = format!(
                "{}/works?rows={}&select={FIELDS}&filter={}",
                self.crossref,
                c.len(),
                f.join(",")
            );
            for w in self.items(&url).unwrap_or_default() {
                if let Some(d) = w["DOI"].as_str() {
                    m.insert(d.to_lowercase(), Got::Work(w.clone()));
                }
            }
        }
        for c in ids.chunks(50).filter(|c| c.len() > 1) {
            let c: Vec<&str> = c.iter().map(|s| s.as_str()).collect();
            m.extend(self.arxiv_many(&c).unwrap_or_default());
        }
        m
    }

    /// Looks every reference up. `limit` caps the number of requests.
    pub fn check(&self, refs: &[Ref], limit: usize) -> Outcome {
        let mut o = Outcome::default();
        let mut table = vec![];
        let (mut failed, mut done, mut unregistered) = (0, 0, 0);
        let refs = &refs[..refs.len().min(limit)];
        let known = self.ahead(refs);
        for r in refs {
            let at = json!({"reference": r.key, "text": clip(&r.raw, 260)});
            let title = r.title.clone().unwrap_or_default();
            let mut status = "unchecked";
            let mut detail = Value::Null;
            let mut look = |g: Got, id: String, o: &mut Outcome| match g {
                Got::Work(w) => {
                    let t = w["title"][0].as_str().unwrap_or("").to_string();
                    let sim = fits(&w, &title, &r.raw, false);
                    detail =
                        json!({"registered_title": t, "similarity": (sim * 100.0).round() / 100.0});
                    if t.is_empty() || sim >= 0.6 {
                        status = "ok";
                    } else if sim < 0.35 && same_author(&w, r) {
                        // a translated title, or a chapter cited by its book: seen in real reference lists
                        status = "title_differs";
                        let (sev, why) = if same_year(&w, r) {
                            (
                                Severity::Low,
                                "and year. Probably a translated or changed title",
                            )
                        } else if r.title.is_none() {
                            (
                                Severity::Low,
                                "but the entry gives no title of its own to compare",
                            )
                        } else {
                            (Severity::Medium, "but another year")
                        };
                        o.push(
                            Finding::new(
                                "refs.mismatch",
                                sev,
                                format!(
                                    "reference {}: {id} is registered under another title, \"{}\", with the same first author {why}",
                                    r.key,
                                    clip(&t, 140)
                                ),
                            )
                            .at(at.clone())
                            .evidence(detail.clone()),
                        );
                    } else if sim < 0.35 {
                        status = "id_points_elsewhere";
                        o.push(
                            Finding::new(
                                "refs.mismatch",
                                Severity::High,
                                format!(
                                    "reference {}: {id} belongs to a different work, \"{}\"",
                                    r.key,
                                    clip(&t, 140)
                                ),
                            )
                            .at(at.clone())
                            .evidence(detail.clone()),
                        );
                    } else {
                        status = "title_differs";
                        o.push(Finding::new("refs.mismatch", Severity::Low, format!("reference {}: {id} is registered under a different title, \"{}\"", r.key, clip(&t, 140))).at(at.clone()).evidence(detail.clone()));
                    }
                }
                Got::Elsewhere(a) => {
                    // it exists; its title is not known here, so it cannot be compared
                    status = "exists_not_in_crossref";
                    detail = json!(a);
                }
                g @ (Got::Missing | Got::Unknown) => {
                    let sure = matches!(g, Got::Missing);
                    // a slip in the identifier of a real work is common, so look for the work itself
                    let named = !id.starts_with("arXiv") && title.split_whitespace().count() >= 4;
                    let near = named
                        .then(|| self.closest(&title, r).ok())
                        .flatten()
                        .filter(|x| x.0 >= SAME);
                    let (sev, end) = match (&near, sure) {
                        (Some((_, w)), _) => {
                            let d = w["DOI"].as_str().unwrap_or("").to_string();
                            detail = json!({"found_as": d, "registered_title": w["title"][0]});
                            (
                                Severity::Low,
                                format!("; the work itself is registered as {d}"),
                            )
                        }
                        // arXiv hands out its own identifiers, so its word is final. Publishers sometimes fail to
                        // register the DOI they print on a real paper, so one missing DOI proves little.
                        (None, _) if id.starts_with("arXiv") => (Severity::High, String::new()),
                        (None, _) => {
                            unregistered += sure as usize;
                            let t = if named {
                                ", and Crossref has no work with this title"
                            } else {
                                ""
                            };
                            (
                                Severity::Medium,
                                format!(
                                    "{t}. Search for the title: a few real papers carry an unregistered DOI"
                                ),
                            )
                        }
                    };
                    status = if sure {
                        "id_not_found"
                    } else {
                        "id_not_in_crossref"
                    };
                    let what = if sure {
                        "is not registered"
                    } else {
                        "is not in Crossref"
                    };
                    o.push(
                        Finding::new(
                            "refs.unresolved",
                            sev,
                            format!("reference {}: {id} {what}{end}", r.key),
                        )
                        .at(at.clone())
                        .evidence(detail.clone()),
                    );
                }
                Got::Failed(e) => {
                    status = "lookup_failed";
                    detail = json!(e);
                    failed += 1;
                }
            };
            if let Some((arxiv, id)) = place(r) {
                let g = known.get(&id).cloned().unwrap_or_else(|| {
                    if arxiv {
                        self.arxiv(&id)
                    } else {
                        self.doi(&id)
                    }
                });
                let kind = if arxiv { "arXiv:" } else { "DOI " };
                look(g, format!("{kind}{id}"), &mut o);
            } else if title.split_whitespace().count() >= 4 {
                match self.closest(&title, r) {
                    Ok((s, w)) => {
                        detail = json!({"closest": w["title"][0], "doi": w["DOI"], "similarity": (s * 100.0).round() / 100.0});
                        if s >= SAME {
                            status = "ok";
                        } else {
                            status = "no_match";
                            let like = match w["title"][0].as_str() {
                                Some(t) if s >= 0.6 => {
                                    format!("; the closest is \"{}\"", clip(t, 140))
                                }
                                _ => String::new(),
                            };
                            o.push(
                                Finding::new(
                                    "refs.unresolved",
                                    Severity::Low,
                                    format!(
                                        "reference {}: no work with this title in Crossref{like}",
                                        r.key
                                    ),
                                )
                                .at(at.clone())
                                .evidence(detail.clone()),
                            );
                        }
                    }
                    Err(e) => {
                        status = "lookup_failed";
                        detail = json!(e);
                        failed += 1;
                    }
                }
            }
            done += 1;
            table.push(json!({"reference": r.key, "status": status, "detail": detail}));
            if failed >= 4 && failed == done {
                break; // the network is closed: stop rather than time out on every entry
            }
        }
        let ok = done - failed;
        if ok > 0 {
            o.ran("refs.resolve", ok as u64);
        }
        if failed > 0 {
            o.skip(
                "refs.resolve",
                format!(
                    "{failed} lookups failed, e.g. {}",
                    table
                        .iter()
                        .find(|t| t["status"] == "lookup_failed")
                        .map(|t| t["detail"].to_string())
                        .unwrap_or_default()
                ),
            );
        }
        let ghosts = o
            .findings
            .iter()
            .filter(|f| f.severity >= Severity::High)
            .count()
            + unregistered;
        if ghosts >= 3 {
            o.push(Finding::new("refs.unresolved", Severity::High, format!("{ghosts} of {done} references carry an identifier that is not registered or belongs to another work")));
        }
        o.notes.push(json!({"references": table}));
        o
    }
}

/// Share of the registered title's words that appear in the raw reference.
fn contained(title: &str, raw: &str) -> f64 {
    let t = words(title);
    if t.len() < 3 {
        return if !t.is_empty() && t.iter().all(|w| raw.to_lowercase().contains(w.as_str())) {
            1.0
        } else {
            0.0
        };
    }
    let r: std::collections::HashSet<String> = words(raw).into_iter().collect();
    t.iter().filter(|w| r.contains(*w)).count() as f64 / t.len() as f64
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numbered_and_author_year_lists() {
        let t = "Text.\nReferences\n[1] A. Smith, B. Jones. A study of things that matter. Journal, 12(3):4-9, 2019. doi:10.1000/xyz123.\n[2] C. Doe. Another long\ntitle about something. arXiv:2305.01234, 2023.\n[3] E. Poe. The third title of this list. 1849.\n";
        let r = from_text(t);
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].doi.as_deref(), Some("10.1000/xyz123"));
        assert_eq!(r[1].arxiv.as_deref(), Some("2305.01234"));
        assert_eq!(r[0].year, Some(2019));
        assert!(
            r[0].title.as_ref().unwrap().contains("study of things"),
            "{:?}",
            r[0].title
        );
        let t = "References\nSmith, A., & Jones, B. (2019). A study of things that matter. Journal of\nThings, 12, 4-9.\nVaswani, A. (2017). Attention is all you need. NeurIPS, 30.\n";
        assert_eq!(from_text(t).len(), 2);
    }
    #[test]
    fn impossible_ids() {
        let mk = |s: &str| {
            let mut r = parse_one(s);
            r.key = "1".into();
            check(&Doc {
                refs: vec![r],
                ..Default::default()
            })
            .findings
            .len()
        };
        assert_eq!(
            mk("A. Smith. A real looking title. arXiv:2305.01234, 2023."),
            0
        );
        assert_eq!(
            mk("A. Smith. A real looking title. arXiv:2317.01234, 2023."),
            1
        );
        assert_eq!(
            mk("A. Smith. A real looking title. arXiv:2305.01234, 2019."),
            1
        );
        assert_eq!(mk("A. Smith. A real looking title. Journal, 2061."), 1);
        assert_eq!(mk("Author, Title. arXiv:XXXX.XXXXX"), 1);
        assert!(
            isbn_ok("978-0-306-40615-7")
                && !isbn_ok("978-0-306-40615-8")
                && isbn_ok("0-306-40615-2")
        );
        assert!(orcid_ok("0000-0002-1825-0097") && !orcid_ok("0000-0002-1825-0098"));
    }
    #[test]
    fn bib() {
        let r = bibtex(
            "@article{a1,\n title={The {Deep} Thing},\n author={Smith, Al and Bo Li}, year=2020, doi=\"10.1/abc\"}\n@misc{b, title = {X}}",
        );
        assert_eq!(
            (
                r.len(),
                r[0].title.as_deref(),
                r[0].year,
                r[0].author.as_deref()
            ),
            (2, Some("The Deep Thing"), Some(2020), Some("Smith"))
        );
    }
}

#[cfg(test)]
mod online_tests {
    use super::*;

    #[test]
    fn a_chapter_cited_by_its_book_has_the_same_author() {
        let w = json!({"author": [{"family": "Gonnermann"}], "issued": {"date-parts": [[2013, 3, 14]]}});
        let r = Ref {
            raw: "Gonnermann, H. & Manga, M. in Modeling Volcanic Processes 55-84 (2009).".into(),
            year: Some(2009),
            ..Default::default()
        };
        assert!(same_author(&w, &r) && !same_year(&w, &r));
        let other = json!({"author": [{"family": "Lopes"}]});
        assert!(!same_author(&other, &r));
    }
}
