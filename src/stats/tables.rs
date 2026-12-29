//! Arithmetic inside printed tables: totals, averages, and count (percent) cells.
//!
//! A table's layout is inferred, never assumed. A "Total" or "Average" line is
//! only tested against the block it demonstrably summarizes: most of its cells must
//! already add up. The cells that do not are then real contradictions rather than
//! misread structure.

use crate::cert;
use crate::finding::{Finding, Outcome, Severity};
use crate::num::Dec;
use crate::stats::percent;
use anyhow::{Result, bail};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::LazyLock;

#[derive(Default, Clone, Debug, Serialize)]
pub struct Table {
    pub label: String,
    pub caption: String,
    pub header_rows: usize,
    pub cells: Vec<Vec<String>>,
}

static NUM: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^[\s*†‡§a-e]*([-\u{2212}+]?(?:\d{1,3}(?:,\d{3})+|\d+)?(?:\.\d+)?)\s*%?[\s*†‡§a-e]*$",
    )
    .unwrap()
});
static COUNT_PCT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^\s*(\d{1,3}(?:,\d{3})+|\d+)\s*[\(\[]\s*(\d{1,3}(?:\.\d+)?)\s*%?\s*[\)\]][\s*†‡§a-e]*$",
    )
    .unwrap()
});
static N_EQ: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\bn\s*=\s*(\d{1,3}(?:,\d{3})+|\d+)").unwrap());
static TOTAL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^\s*(?:grand |sub)?(?:total|sum)\b").unwrap());
static AVG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\s*(?:(?:macro|overall|grand)[ -]?)?(?:average|avg\.?|mean)\s*(?:accuracy|score|\(%\))?\s*$").unwrap()
});

fn num(s: &str) -> Option<Dec> {
    let c = NUM.captures(s)?;
    let t = c.get(1)?.as_str();
    if !t.bytes().any(|b| b.is_ascii_digit()) {
        None
    } else {
        Dec::parse(t)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Agg {
    Sum,
    Mean,
}

/// Does `total` agree with `parts` for some choice of unrounded values?
pub fn agrees(parts: &[Dec], total: Dec, agg: Agg) -> bool {
    let slack: f64 = parts.iter().map(|p| p.half_ulp()).sum();
    let s: f64 = parts.iter().map(|p| p.f()).sum();
    let k = parts.len() as f64;
    let (v, h) = if agg == Agg::Sum {
        (s, slack)
    } else {
        (s / k, slack / k)
    };
    // integers printed as counts have no rounding slack
    let ints = parts.iter().all(|p| p.dp == 0) && total.dp == 0;
    let tol = if ints && agg == Agg::Sum {
        0.0
    } else {
        h + total.half_ulp() * if agg == Agg::Mean { 2.0 } else { 1.0 }
    };
    (v - total.f()).abs() <= tol + 1e-9
}

struct Line {
    parts: Vec<Dec>,
    total: Dec,
    at: (usize, usize),
    name: String,
}

fn judge(lines: &[Line], agg: Agg, t: &Table, o: &mut Outcome, axis: &str) {
    let ok = lines
        .iter()
        .filter(|l| agrees(&l.parts, l.total, agg))
        .count();
    let bad = lines.len() - ok;
    // The layout is only trusted when most lines work and at least two do.
    if ok < 2 || bad * 3 > ok {
        return;
    }
    o.ran("stats.table_arithmetic", lines.len() as u64);
    for l in lines.iter().filter(|l| !agrees(&l.parts, l.total, agg)) {
        let s: f64 = l.parts.iter().map(|p| p.f()).sum();
        let v = if agg == Agg::Sum {
            s
        } else {
            s / l.parts.len() as f64
        };
        let word = if agg == Agg::Sum { "sum to" } else { "average" };
        let dp = l.total.dp as usize + (agg == Agg::Mean) as usize;
        let rel = (v - l.total.f()).abs() / v.abs().max(1e-9);
        let mut f = Finding::new(
            "stats.table_arithmetic",
            if rel > 0.02 { Severity::Medium } else { Severity::Low },
            format!("{}: the {} entries for \"{}\" {word} {v:.dp$}, but the table prints {}", t.label, l.parts.len(), l.name, l.total),
        )
        .at(json!({"table": t.label, "row": l.at.0, "col": l.at.1}))
        .evidence(json!({"parts": l.parts, "printed": l.total, "computed": v, "consistent_neighbours": ok, "axis": axis}));
        let dp = l.total.dp;
        if agg == Agg::Sum && l.parts.iter().all(|p| p.dp == dp) {
            let parts: Vec<i128> = l.parts.iter().map(|p| p.mant).collect();
            let gap = (parts.iter().sum::<i128>() - l.total.mant).abs();
            if 2 * gap > parts.len() as i128 + 1 {
                f = f.lean(cert::total(&parts, l.total.mant, dp));
            }
        }
        o.push(f);
    }
}

pub fn check_table(t: &Table) -> Outcome {
    let mut o = Outcome::default();
    o.ran("stats.table_arithmetic", 0);
    let rows = &t.cells;
    let h = t.header_rows.min(rows.len());
    let width = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    let get = |r: usize, c: usize| {
        rows.get(r)
            .and_then(|x| x.get(c))
            .map(|s| s.as_str())
            .unwrap_or("")
    };
    let head = |c: usize| {
        (0..h)
            .rev()
            .map(|r| get(r, c))
            .find(|s| !s.trim().is_empty())
            .unwrap_or("")
            .trim()
            .to_string()
    };

    // Rows named Total / Average summarizing the rows above them
    let mut start = h;
    for r in h..rows.len() {
        let name = get(r, 0).trim().to_string();
        let agg = if TOTAL.is_match(&name) {
            Agg::Sum
        } else if AVG.is_match(&name) {
            Agg::Mean
        } else {
            continue;
        };
        if r - start >= 2 {
            let lines: Vec<Line> = (1..width)
                .filter_map(|c| {
                    let total = num(get(r, c))?;
                    let parts: Option<Vec<Dec>> = (start..r).map(|i| num(get(i, c))).collect();
                    Some(Line {
                        parts: parts?,
                        total,
                        at: (r, c),
                        name: head(c),
                    })
                })
                .collect();
            judge(&lines, agg, t, &mut o, "column");
        }
        start = r + 1;
    }
    // Columns headed Total / Average summarizing the columns beside them
    for c in 2..width {
        let name = head(c);
        let agg = if TOTAL.is_match(&name) {
            Agg::Sum
        } else if AVG.is_match(&name) {
            Agg::Mean
        } else {
            continue;
        };
        let mut best: Option<(usize, Vec<Line>)> = None;
        for from in 1..c - 1 {
            let lines: Vec<Line> = (h..rows.len())
                .filter_map(|r| {
                    let total = num(get(r, c))?;
                    let parts: Option<Vec<Dec>> = (from..c).map(|i| num(get(r, i))).collect();
                    Some(Line {
                        parts: parts?,
                        total,
                        at: (r, c),
                        name: get(r, 0).trim().to_string(),
                    })
                })
                .collect();
            let ok = lines
                .iter()
                .filter(|l| agrees(&l.parts, l.total, agg))
                .count();
            if best.as_ref().is_none_or(|b| ok > b.0) {
                best = Some((ok, lines));
            }
        }
        if let Some((_, lines)) = best {
            judge(&lines, agg, t, &mut o, "row");
        }
    }
    // "12 (34.3)" cells under a header that states n = 35
    let mut seen = 0;
    for c in 1..width {
        let hd: String = (0..h).map(|r| get(r, c)).collect::<Vec<_>>().join(" ");
        let Some(n) = N_EQ
            .captures(&hd)
            .and_then(|m| m[1].replace(',', "").parse::<i128>().ok())
        else {
            continue;
        };
        if n < 5 {
            continue;
        }
        let cells: Vec<(usize, i128, Dec)> = (h..rows.len())
            .filter_map(|r| {
                let m = COUNT_PCT.captures(get(r, c))?;
                Some((r, m[1].replace(',', "").parse().ok()?, Dec::parse(&m[2])?))
            })
            .filter(|(_, k, p)| *k <= n && p.f() <= 100.0)
            .collect();
        let ok = cells
            .iter()
            .filter(|(_, k, p)| percent::matches(*k, n, *p))
            .count();
        let bad = cells.len() - ok;
        seen += cells.len() as u64;
        if ok < 4 || bad * 4 > ok {
            continue;
        }
        let mut off: Vec<_> = cells
            .iter()
            .filter(|(_, k, p)| !percent::matches(*k, n, *p))
            .collect();
        // Several cells that agree on another denominator are one slip, not many.
        let tried = off.iter().filter(|c| c.2.dp > 0).flat_map(|(_, k, p)| {
            let mid = (*k as f64 * 100.0 / p.f().max(0.01)).round() as i128;
            [mid - 1, mid, mid + 1]
        });
        let other = tried
            .filter(|m| *m > 0)
            .map(|m| {
                (
                    off.iter()
                        .filter(|(_, k, p)| percent::matches(*k, m, *p))
                        .count(),
                    m,
                )
            })
            .max();
        if let Some((fit, m)) = other
            && fit >= 3
        {
            o.push(
                Finding::new("stats.percent", Severity::Low, format!("{}: {fit} percentages in column \"{}\" are computed on {m}, not on n = {n}", t.label, head(c)))
                    .at(json!({"table": t.label, "col": c, "rows": off.iter().map(|x| x.0).collect::<Vec<_>>()}))
                    .evidence(json!({"stated_n": n as i64, "implied_n": m as i64, "cells": fit})),
            );
            off.retain(|(_, k, p)| !percent::matches(*k, m, *p));
        }
        for (r, k, p) in off {
            let real = 100.0 * *k as f64 / n as f64;
            // A slightly smaller denominator usually means missing data.
            let alt = (1..n)
                .rev()
                .take((n as usize / 5).max(2))
                .find(|m| k <= m && percent::matches(*k, *m, *p));
            if alt.is_some() && p.dp <= 1 {
                continue;
            }
            o.push(
                Finding::new("stats.percent", if (real - p.f()).abs() > 5.0 { Severity::Medium } else { Severity::Low }, format!("{}: \"{} ({p})\" in column \"{}\" with n = {n} should read {real:.*}%", t.label, k, head(c), p.dp as usize))
                    .at(json!({"table": t.label, "row": r, "col": c, "row_name": get(*r, 0)}))
                    .evidence(json!({"count": *k as i64, "n": n as i64, "percent": p, "actual": real, "consistent_neighbours": ok}))
                    .lean(cert::percent(*k, n, *p)),
            );
        }
    }
    o.ran("stats.percent", seen);
    o
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Total {
    #[serde(default)]
    pub label: Option<String>,
    pub parts: Vec<Dec>,
    pub total: Dec,
    /// `sum` or `mean`.
    #[serde(default)]
    pub kind: Option<String>,
}

pub fn check_total(t: &Total) -> Result<Outcome> {
    if t.parts.len() < 2 {
        bail!("need at least two parts");
    }
    let agg = match t.kind.as_deref().unwrap_or("sum") {
        "sum" => Agg::Sum,
        "mean" | "average" => Agg::Mean,
        k => bail!("kind must be sum or mean, not {k:?}"),
    };
    let mut o = Outcome::default();
    o.ran("stats.table_arithmetic", 1);
    if !agrees(&t.parts, t.total, agg) {
        let s: f64 = t.parts.iter().map(|p| p.f()).sum();
        let v = if agg == Agg::Sum {
            s
        } else {
            s / t.parts.len() as f64
        };
        let label = t
            .label
            .as_ref()
            .map(|l| format!("{l}: "))
            .unwrap_or_default();
        let mut f = Finding::new(
            "stats.table_arithmetic",
            Severity::Medium,
            format!(
                "{label}the {} parts {} {v:.*}, not {}",
                t.parts.len(),
                if agg == Agg::Sum { "sum to" } else { "average" },
                t.total.dp as usize + 1,
                t.total
            ),
        )
        .evidence(json!({"parts": t.parts, "printed": t.total, "computed": v}));
        let dp = t.total.dp;
        let parts: Vec<i128> = t.parts.iter().map(|p| p.mant).collect();
        if agg == Agg::Sum
            && t.parts.iter().all(|p| p.dp == dp)
            && 2 * (parts.iter().sum::<i128>() - t.total.mant).abs() > parts.len() as i128 + 1
        {
            f = f.lean(cert::total(&parts, t.total.mant, dp));
        }
        o.push(f);
    }
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn t(rows: &[&[&str]]) -> Table {
        Table {
            label: "Table 1".into(),
            caption: String::new(),
            header_rows: 1,
            cells: rows
                .iter()
                .map(|r| r.iter().map(|s| s.to_string()).collect())
                .collect(),
        }
    }
    #[test]
    fn totals_and_averages() {
        let good: &[&[&str]] = &[
            &["Site", "A", "B", "C", "D"],
            &["x", "10", "20", "30", "4"],
            &["y", "11", "21", "31", "5"],
            &["Total", "21", "41", "61", "9"],
        ];
        assert!(check_table(&t(good)).findings.is_empty());
        let bad: &[&[&str]] = &[
            &["Site", "A", "B", "C", "D"],
            &["x", "10", "20", "30", "4"],
            &["y", "11", "21", "31", "5"],
            &["Total", "21", "41", "71", "9"],
        ];
        let o = check_table(&t(bad));
        assert_eq!(o.findings.len(), 1);
        assert!(o.findings[0].lean.is_some());
        let avg: &[&[&str]] = &[
            &["Model", "T1", "T2", "T3", "Avg"],
            &["a", "70.1", "80.2", "90.3", "80.2"],
            &["b", "71.0", "82.0", "93.0", "82.0"],
            &["c", "60.0", "61.0", "62.0", "61.0"],
            &["ours", "75.0", "85.0", "95.0", "89.4"],
        ];
        assert_eq!(check_table(&t(avg)).findings.len(), 1);
    }
    #[test]
    fn unknown_layout_is_left_alone() {
        let odd: &[&[&str]] = &[
            &["Site", "A", "B"],
            &["x", "10", "20"],
            &["y", "11", "21"],
            &["Total", "99", "77"],
        ];
        assert!(check_table(&t(odd)).findings.is_empty());
    }
}
