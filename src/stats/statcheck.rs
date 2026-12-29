//! Recomputes p-values from test statistics reported in text.
//!
//! Follows statcheck (Nuijten et al. 2016) in what counts as an APA result, with
//! two differences: the rounding interval of the test statistic is propagated, and
//! a one-tailed reading is accepted silently when it reproduces the reported p.

use crate::finding::{Finding, Outcome, Severity};
use crate::num::{Dec, chi2_sf, f_sf, norm_sf, t_p2};
use regex::Regex;
use serde::Serialize;
use serde_json::json;
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    T,
    F,
    Chi2,
    R,
    Z,
    Q,
}

#[derive(Debug, Clone, Serialize)]
pub struct Test {
    pub kind: Kind,
    pub df1: f64,
    pub df2: f64,
    pub stat: Dec,
    /// The statistic was reported as `<` or `>` rather than `=`.
    pub stat_op: char,
    pub p_op: char,
    pub p: Option<Dec>,
    pub raw: String,
    pub offset: usize,
}

const NUM: &str = r"[-\u{2212}\u{2013}]?\s?(?:\d{1,3}(?:,\d{3})+|\d*)\.?\d+";
const OP: &str = r"(?:=|<|>|\u{2264}|\u{2265}|\u{2a7d}|\u{2a7e})";

static RE: LazyLock<Regex> = LazyLock::new(|| {
    let p = format!(
        r"(?:\bp|\bP|\bps|\u{{1d45d}})\s*(?:-?\s?values?\s*)?({OP})\s*({NUM})(?:\s*[x×]\s*10\s*\^?\s*([-\u{{2212}}\u{{2013}}]\s*\d+))?|\b(?:[pP]\s*[=>]?\s*)?(ns|n\.s\.)"
    );
    let df = r"\(\s*(\d+(?:\.\d+)?)\s*(?:,\s*(\d+(?:[.,]\d+)?)\s*)?(?:,\s*[Nn]\s*=\s*\d+(?:,\d{3})*\s*)?\)";
    Regex::new(&format!(
        r"(?:(?P<sym>\b[tFrQ]\b|\u{{03c7}}\s?\^?\s?[2\u{{00b2}}]?|\u{{1d712}}\s?\^?[2\u{{00b2}}]?|\bX\s?\^?\s?[2\u{{00b2}}]|\bchi-?\s?squared?|\b[Qq][a-z]*\b)\s*(?:_?\w{{0,3}}\s*)?{df}|(?P<z>\b[zZ]\b))\s*(?P<sop>{OP})\s*(?P<stat>{NUM})\s*[,;]\s*(?:{p})"
    ))
    .unwrap()
});

fn opchar(s: &str) -> char {
    match s {
        "\u{2264}" | "\u{2a7d}" | "<" => '<',
        "\u{2265}" | "\u{2a7e}" | ">" => '>',
        _ => '=',
    }
}

pub fn extract(text: &str) -> Vec<Test> {
    let mut out = vec![];
    for c in RE.captures_iter(text) {
        let m = c.get(0).unwrap();
        // capture groups: 2,3 are the dfs of the symbol branch
        let g = |i: usize| c.get(i).map(|x| x.as_str());
        let Some(stat) = c
            .name("stat")
            .and_then(|s| Dec::parse(&s.as_str().replace(' ', "")))
        else {
            continue;
        };
        let (kind, df1, df2) = if c.name("z").is_some() {
            (Kind::Z, 0.0, 0.0)
        } else {
            let sym = c.name("sym").unwrap().as_str();
            let d1 = g(2).and_then(|s| s.parse::<f64>().ok());
            let d2 = g(3).map(|s| {
                if s.contains(',') {
                    s.replace(',', "")
                } else {
                    s.into()
                }
            });
            let d2 = d2.and_then(|s: String| s.parse::<f64>().ok());
            match (sym.chars().next().unwrap(), d1, d2) {
                ('t', Some(d), None) => (Kind::T, d, 0.0),
                ('r', Some(d), None) => (Kind::R, d, 0.0),
                ('F', Some(a), Some(b)) => (Kind::F, a, b),
                ('Q' | 'q', Some(d), None) => (Kind::Q, d, 0.0),
                ('X' | '\u{03c7}' | '\u{1d712}' | 'c', Some(d), None) => (Kind::Chi2, d, 0.0),
                _ => continue,
            }
        };
        let n = c.len();
        let (pop, pv, pexp, ns) = (g(n - 4), g(n - 3), g(n - 2), g(n - 1));
        let (p_op, p) = if ns.is_some() {
            ('n', None)
        } else {
            let Some(mut d) = pv.and_then(|s| Dec::parse(&s.replace(' ', ""))) else {
                continue;
            };
            if let Some(e) = pexp {
                let e: String = e.chars().filter(|c| c.is_ascii_digit()).collect();
                d.dp += e.parse::<u32>().unwrap_or(0).min(25);
            }
            if d.mant < 0 {
                continue;
            }
            (opchar(pop.unwrap_or("=")), Some(d))
        };
        out.push(Test {
            kind,
            df1,
            df2,
            stat,
            stat_op: opchar(c.name("sop").unwrap().as_str()),
            p_op,
            p,
            raw: m.as_str().split_whitespace().collect::<Vec<_>>().join(" "),
            offset: m.start(),
        });
    }
    out
}

pub fn p_value(kind: Kind, stat: f64, df1: f64, df2: f64) -> f64 {
    match kind {
        Kind::T => t_p2(stat, df1),
        Kind::F => f_sf(stat, df1, df2),
        Kind::Chi2 | Kind::Q => chi2_sf(stat, df1),
        Kind::Z => (2.0 * norm_sf(stat.abs())).min(1.0),
        Kind::R => {
            if stat.abs() >= 1.0 {
                return 0.0;
            }
            t_p2(stat * (df1 / (1.0 - stat * stat)).sqrt(), df1)
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Judged {
    pub test: Test,
    pub recomputed_p: f64,
    pub p_range: (f64, f64),
    pub consistent: bool,
    /// Crosses .05: the conclusion changes, not just a digit.
    pub decision_error: bool,
    pub one_tailed_would_fit: bool,
    pub impossible: Option<String>,
}

pub fn judge(t: &Test) -> Judged {
    let s = t.stat.f().abs();
    let h = t.stat.half_ulp();
    let hi = p_value(t.kind, (s - h).max(0.0), t.df1, t.df2);
    let lo = p_value(t.kind, s + h, t.df1, t.df2);
    let mid = p_value(t.kind, s, t.df1, t.df2);
    let mut impossible = None;
    if t.kind == Kind::R && t.stat.f().abs() > 1.0 {
        impossible = Some("a correlation cannot exceed 1".to_string());
    }
    if matches!(t.kind, Kind::F | Kind::Chi2 | Kind::Q) && t.stat.mant < 0 {
        impossible = Some("this statistic cannot be negative".into());
    }
    if let Some(p) = t.p
        && p.f() > 1.0
    {
        impossible = Some("a p-value cannot exceed 1".into());
    }
    let fits = |lo: f64, hi: f64| -> bool {
        // allowed interval for the true p, inclusive with a whisker of float slack
        let e = 1e-9;
        match (t.p_op, t.p) {
            ('n', _) => hi >= 0.05 - e,
            ('=', Some(p)) => {
                if p.mant == 0 {
                    // "p = .000" is software output for p < .0005
                    lo <= p.hi() + e
                } else {
                    lo <= p.hi() + e && hi >= p.lo() - e
                }
            }
            ('<', Some(p)) => lo < p.f() + e,
            ('>', Some(p)) => hi > p.f() - e,
            _ => true,
        }
    };
    let (lo, hi) = match t.stat_op {
        '<' => (lo.min(mid), 1.0),
        '>' => (0.0, hi.max(mid)),
        _ => (lo, hi),
    };
    let consistent = fits(lo, hi);
    let one =
        !consistent && matches!(t.kind, Kind::T | Kind::Z | Kind::R) && fits(lo / 2.0, hi / 2.0);
    let sig = |p: f64| p < 0.05;
    let reported_sig = match (t.p_op, t.p) {
        ('n', _) => Some(false),
        ('=', Some(p)) => Some(p.f() <= 0.05),
        ('<', Some(p)) if p.f() <= 0.05 => Some(true),
        ('>', Some(p)) if p.f() >= 0.05 => Some(false),
        _ => None,
    };
    let decision_error = !consistent
        && !one
        && reported_sig.is_some_and(|r| r != sig(mid) && r != sig(lo) && r != sig(hi));
    Judged {
        test: t.clone(),
        recomputed_p: mid,
        p_range: (lo, hi),
        consistent,
        decision_error,
        one_tailed_would_fit: one,
        impossible,
    }
}

pub fn fmt_p(p: f64) -> String {
    if p < 0.0001 {
        format!("{p:.1e}")
    } else {
        format!("{p:.4}")
    }
}

pub fn check_text(text: &str) -> Outcome {
    let mut o = Outcome::default();
    let tests = extract(text);
    o.ran("stats.pvalue", tests.len() as u64);
    let mut inconsistent = 0;
    let mut list = vec![];
    for t in &tests {
        let j = judge(t);
        let at = json!({"offset": t.offset, "line": 1 + text[..t.offset].matches('\n').count()});
        if let Some(why) = &j.impossible {
            o.push(
                Finding::new(
                    "stats.pvalue",
                    Severity::High,
                    format!("\"{}\": {why}", t.raw),
                )
                .at(at)
                .evidence(json!({"text": t.raw})),
            );
            continue;
        }
        if j.consistent || j.one_tailed_would_fit {
            continue;
        }
        inconsistent += 1;
        list.push(t.raw.clone());
        // Rounding of the statistic or the degrees of freedom can do this much.
        if !j.decision_error
            && t.p
                .is_some_and(|p| (p.f() - j.recomputed_p).abs() < 0.01f64.min(0.15 * p.f()))
        {
            continue;
        }
        // p = .001 for a true .036 is not a slip of rounding even though both pass .05
        let inflated = t.p_op != 'n'
            && t.p.is_some_and(|p| {
                p.f() <= 0.01 && j.recomputed_p > 0.01 && j.recomputed_p > 5.0 * p.hi()
            });
        let sev = if j.decision_error {
            Severity::High
        } else if inflated {
            Severity::Medium
        } else {
            Severity::Low
        };
        let tail = if j.decision_error {
            ", which flips significance at .05"
        } else {
            ""
        };
        o.push(
            Finding::new(
                "stats.pvalue",
                sev,
                format!(
                    "\"{}\" recomputes to p = {}{tail}",
                    t.raw,
                    fmt_p(j.recomputed_p)
                ),
            )
            .at(at)
            .evidence(json!({
                "text": t.raw, "recomputed_p": j.recomputed_p,
                "p_range_from_rounding": [j.p_range.0, j.p_range.1],
                "decision_error": j.decision_error,
            })),
        );
    }
    if tests.len() >= 5 && inconsistent * 2 >= tests.len() {
        o.push(
            Finding::new(
                "stats.pvalue",
                Severity::High,
                format!(
                    "{inconsistent} of {} reported tests do not match their own p-values",
                    tests.len()
                ),
            )
            .evidence(json!({"tests": tests.len(), "inconsistent": inconsistent, "which": list})),
        );
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    fn one(s: &str) -> Judged {
        let t = extract(s);
        assert_eq!(t.len(), 1, "{s}: {t:?}");
        judge(&t[0])
    }
    #[test]
    fn reads_apa_results() {
        assert!(one("t(28) = 2.20, p = .036").consistent);
        assert!(one("F(2, 45) = 3.20, p = .050").consistent);
        assert!(one("\u{03c7}2(1, N = 90) = 3.50, p = .061").consistent);
        assert!(one("r(28) = .35, p = .058").consistent);
        assert!(one("z = 1.96, p = .05").consistent);
        assert!(one("t(28) = \u{2212}2.20, p < .05").consistent);
        assert!(one("Q(5) = 11.2, p = .048").consistent);
    }
    #[test]
    fn catches_errors() {
        let j = one("t(28) = 1.20, p = .04");
        assert!(!j.consistent && j.decision_error);
        let j = one("t(28) = 2.20, p = .03");
        assert!(!j.consistent && !j.decision_error);
        assert!(one("t(28) = 1.80, p = .041").one_tailed_would_fit);
        assert!(one("r(20) = 1.35, p = .02").impossible.is_some());
        assert!(one("F(1, 20) = 0.40, p = ns").consistent);
    }
}
