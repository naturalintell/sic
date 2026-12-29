//! Counts, denominators and percentages that cannot belong together.

use crate::cert;
use crate::finding::{Finding, Outcome, Severity};
use crate::num::Dec;
use crate::stats::grim::{grim_ok, grim_ok_or_truncated};
use regex::Regex;
use serde::Deserialize;
use serde_json::json;
use std::sync::LazyLock;

/// Does `count/total` print as `pct`? Accepts rounding, truncation, and one digit of
/// double rounding, because all three are common and none is misconduct.
pub fn matches(count: i128, total: i128, pct: Dec) -> bool {
    let t = pct.scale();
    let (num, m) = (100 * count * t, pct.mant * total);
    // |100c/T - p| <= half unit
    2 * (num - m).abs() <= total
        || (num >= m && num < m + total)
        // double rounding: 33.45 -> 33.5 -> 34
        || 20 * (num - m).abs() <= 11 * total
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Percent {
    #[serde(default)]
    pub label: Option<String>,
    pub percent: Dec,
    pub n: i128,
    #[serde(default)]
    pub count: Option<i128>,
}

pub fn check(p: &Percent) -> Outcome {
    let mut o = Outcome::default();
    o.ran("stats.percent", 1);
    if p.n <= 0 {
        return o;
    }
    let label = p
        .label
        .as_ref()
        .map(|l| format!("{l}: "))
        .unwrap_or_default();
    match p.count {
        // 0.46 for 46%: a fraction, not an error
        Some(c)
            if p.percent.dp >= 2
                && p.percent.f() <= 1.0
                && matches(
                    c,
                    p.n,
                    Dec {
                        mant: p.percent.mant,
                        dp: p.percent.dp - 2,
                    },
                ) => {}
        Some(c) if !matches(c, p.n, p.percent) => o.push(
            Finding::new(
                "stats.percent",
                Severity::Medium,
                format!(
                    "{label}{c} of {} is {:.2}%, not {}%",
                    p.n,
                    100.0 * c as f64 / p.n as f64,
                    p.percent
                ),
            )
            .evidence(json!({"count": c as i64, "n": p.n as i64, "percent": p.percent}))
            .lean(cert::percent(c, p.n, p.percent)),
        ),
        None if !grim_ok_or_truncated(p.percent, 100, p.n) => o.push(
            Finding::new(
                "stats.percent",
                Severity::High,
                format!(
                    "{label}no whole number of cases out of {} gives {}%",
                    p.n, p.percent
                ),
            )
            .evidence(json!({"n": p.n as i64, "percent": p.percent}))
            .lean(if grim_ok(p.percent, 100, p.n) {
                String::new()
            } else {
                cert::percent_any(p.n, p.percent)
            }),
        ),
        _ => {}
    }
    o
}

// "12/34 (35.3%)", "35.3% (12/34)", "12 of 34 (35.3%)", "12 out of 34 patients (35%)"
static FWD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?P<pre>^|[^\d])(?P<c>\d{1,3}(?:,\d{3})+|\d+)\s*(?:/|of(?: the)?|out of(?: the)?)\s*(?P<n>\d{1,3}(?:,\d{3})+|\d+)(?:\s+[a-z]{3,14}){0,2}\s*[\(\[,]\s*(?P<p>\d{1,3}(?:[.\x{00b7}]\d+)?)\s*%\s*(?P<post>[\)\],;.]|$)").unwrap()
});
static REV: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?P<pre>[^\d.,\x{2013}\x{00b1}<>~\x{2248}/-]|^)\s?(?P<p>\d{1,3}(?:[.\x{00b7}]\d+)?)\s*%\s*[\(\[]\s*(?:n\s*=\s*)?(?P<c>\d{1,3}(?:,\d{3})+|\d+)\s*(?:/|of|out of)\s*(?P<n>\d{1,3}(?:,\d{3})+|\d+)\s*[\)\]]").unwrap()
});
/// "Of the 52 participants, 24 (46.2%) were women"
static OF: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?P<pre>\b)(?:Of|Among|In|From)(?: the| these| those| all| a total of)* (?P<n>\d{1,3}(?:,\d{3})+|\d+) (?:[a-z][a-z-]{2,20} ){0,3}[a-z][a-z-]{2,20}(?: \([^()]{0,40}\))?, (?P<c>\d{1,3}(?:,\d{3})+|\d+) \((?P<p>\d{1,3}(?:[.\x{00b7}]\d+)?) ?%\)").unwrap()
});

pub fn check_text(text: &str) -> Outcome {
    let mut o = Outcome::default();
    let mut seen = 0;
    for (re, fwd) in [(&FWD, true), (&REV, false), (&OF, false)] {
        for m in re.captures_iter(text) {
            let int = |k: &str| {
                m.name(k)
                    .and_then(|x| x.as_str().replace(',', "").parse::<i128>().ok())
            };
            let (Some(c), Some(n), Some(p)) = (
                int("c"),
                int("n"),
                m.name("p").and_then(|x| Dec::parse(x.as_str())),
            ) else {
                continue;
            };
            // Dates, ratios and slashed codes are not fractions.
            let pre = m.name("pre").map(|x| x.as_str()).unwrap_or("");
            if n == 0
                || c > n
                || (fwd
                    && pre
                        .chars()
                        .any(|c| c.is_ascii_digit() || "./,-\u{2013}".contains(c)))
                || p.f() > 100.0
            {
                continue;
            }
            seen += 1;
            if matches(c, n, p) {
                continue;
            }
            let raw = m.get(0).unwrap();
            let real = 100.0 * c as f64 / n as f64;
            let gap = (real - p.f()).abs();
            let sev = if gap > 5.0 {
                Severity::Medium
            } else {
                Severity::Low
            };
            o.push(
                Finding::new("stats.percent", sev, format!("\"{}\": {c}/{n} is {real:.*}%, not {p}%", raw.as_str().trim(), p.dp as usize + 1))
                    .at(json!({"offset": raw.start(), "line": 1 + text[..raw.start()].matches('\n').count()}))
                    .evidence(json!({"count": c as i64, "n": n as i64, "percent": p, "actual": real}))
                    .lean(cert::percent(c, n, p)),
            );
        }
    }
    o.ran("stats.percent", seen);
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fractions_in_prose() {
        for ok in [
            "12/34 (35.3%)",
            "35.3% (12/34)",
            "12 of 34 patients (35%)",
            "1,200/3,400 (35.3%)",
            "2/3 (66%)",
            "67% (2/3)",
            "Of the 52 participants, 24 (46.2%) were women",
        ] {
            let o = check_text(ok);
            assert_eq!(o.ran["stats.percent"], 1, "{ok}");
            assert!(o.findings.is_empty(), "{ok}");
        }
        assert_eq!(
            check_text("Response was seen in 12/34 (45.3%).")
                .findings
                .len(),
            1
        );
        assert_eq!(
            check_text("Of 52 enrolled patients, 24 (57.0%) died.")
                .findings
                .len(),
            1
        );
        assert!(check_text("on 12/03/2021 (35.3%)").findings.is_empty());
    }
}
