//! Recomputes tests, effect sizes, and interval/p-value agreement from summary statistics.

use crate::finding::{Finding, Outcome, Severity};
use crate::num::{Dec, f_sf, norm_ppf, norm_sf, t_p2};
use anyhow::{Result, bail};
use regex::Regex;
use serde::Deserialize;
use serde_json::json;
use std::sync::LazyLock;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Group {
    pub mean: Dec,
    pub sd: Dec,
    pub n: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Anova {
    #[serde(default)]
    pub label: Option<String>,
    pub groups: Vec<Group>,
    /// Reported statistic: `t` for two groups or `F` for any number.
    #[serde(default)]
    pub t: Option<Dec>,
    #[serde(default)]
    pub f: Option<Dec>,
    #[serde(default)]
    pub p: Option<Dec>,
    #[serde(default)]
    pub d: Option<Dec>,
    #[serde(default)]
    pub df: Option<Dec>,
}

/// Smallest and largest one-way F over every mean/SD the rounding allows.
pub fn f_range(gs: &[Group]) -> (f64, f64, f64) {
    let n: f64 = gs.iter().map(|g| g.n as f64).sum();
    let k = gs.len() as f64;
    let msw = |s: f64| {
        gs.iter()
            .map(|g| {
                let sd = (g.sd.f() + s * g.sd.half_ulp()).max(0.0);
                (g.n as f64 - 1.0) * sd * sd
            })
            .sum::<f64>()
            / (n - k)
    };
    let ssb = |ms: &[f64]| {
        let gm = gs.iter().zip(ms).map(|(g, m)| g.n as f64 * m).sum::<f64>() / n;
        gs.iter()
            .zip(ms)
            .map(|(g, m)| g.n as f64 * (m - gm).powi(2))
            .sum::<f64>()
    };
    let mid: Vec<f64> = gs.iter().map(|g| g.mean.f()).collect();
    // SSB is convex in the means: maximum at a corner, minimum by coordinate descent.
    let mut hi: f64 = 0.0;
    if gs.len() <= 12 {
        for c in 0..(1u32 << gs.len()) {
            let v: Vec<f64> = gs
                .iter()
                .enumerate()
                .map(|(i, g)| {
                    if c >> i & 1 == 1 {
                        g.mean.hi()
                    } else {
                        g.mean.lo()
                    }
                })
                .collect();
            hi = hi.max(ssb(&v));
        }
    }
    let mut v = mid.clone();
    for _ in 0..60 {
        for i in 0..gs.len() {
            let w: f64 = gs
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .map(|(_, g)| g.n as f64)
                .sum();
            let m = gs
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .map(|(j, g)| g.n as f64 * v[j])
                .sum::<f64>()
                / w;
            v[i] = m.clamp(gs[i].mean.lo(), gs[i].mean.hi());
        }
    }
    let lo = ssb(&v);
    let (a, b, c) = (msw(1.0), msw(-1.0), msw(0.0));
    let q = |s: f64, m: f64| {
        if m > 0.0 {
            s / (k - 1.0) / m
        } else {
            f64::INFINITY
        }
    };
    (q(lo, a), q(hi, b), q(ssb(&mid), c))
}

/// Welch's t, for papers that did not assume equal variances.
fn welch_range(a: &Group, b: &Group) -> (f64, f64) {
    let t = |s: f64, e: f64| {
        let d = ((a.mean.f() - b.mean.f()).abs() + s * (a.mean.half_ulp() + b.mean.half_ulp()))
            .max(0.0);
        let v = |g: &Group| (g.sd.f() + e * g.sd.half_ulp()).max(0.0).powi(2) / g.n as f64;
        let den = (v(a) + v(b)).sqrt();
        if den > 0.0 { d / den } else { f64::INFINITY }
    };
    (t(-1.0, 1.0), t(1.0, -1.0))
}

pub fn check_anova(a: &Anova) -> Result<Outcome> {
    if a.groups.len() < 2 || a.groups.len() > 12 || a.groups.iter().any(|g| g.n < 2) {
        bail!("need 2 to 12 groups with n >= 2 each");
    }
    let mut o = Outcome::default();
    o.ran("stats.recompute_test", 1);
    let label = a
        .label
        .as_ref()
        .map(|l| format!("{l}: "))
        .unwrap_or_default();
    let (lo, hi, mid) = f_range(&a.groups);
    let n: u64 = a.groups.iter().map(|g| g.n).sum();
    let (d1, d2) = (
        a.groups.len() as f64 - 1.0,
        (n - a.groups.len() as u64) as f64,
    );
    let two = a.groups.len() == 2;
    let (plo, phi, pmid) = (f_sf(hi, d1, d2), f_sf(lo, d1, d2), f_sf(mid, d1, d2));
    let welch = two.then(|| welch_range(&a.groups[0], &a.groups[1]));
    let ev = json!({
        "recomputed": if two { json!({"t": mid.sqrt(), "t_range": [lo.sqrt(), hi.sqrt()], "df": d2, "p": pmid, "welch_t_range": welch.map(|w| [w.0, w.1])}) }
                      else { json!({"F": mid, "F_range": [lo, hi], "df": [d1, d2], "p": pmid}) },
        "assumes": "independent groups, no covariates, SDs not SEs",
    });
    let mut add = |claim: String, sev: Severity| {
        o.push(
            Finding::new("stats.recompute_test", sev, format!("{label}{claim}"))
                .evidence(ev.clone()),
        );
    };
    if let Some(t) = a.t {
        if !two {
            bail!("t needs exactly two groups");
        }
        let (tl, th) = (t.f().abs() - t.half_ulp(), t.f().abs() + t.half_ulp());
        let (wl, wh) = welch.unwrap();
        let ok = |l: f64, h: f64| th >= l - 1e-9 && tl <= h + 1e-9;
        if !ok(lo.sqrt(), hi.sqrt()) && !ok(wl, wh) {
            let ratio = t.f().abs() / mid.sqrt();
            add(
                format!(
                    "reported t = {t}, but the means, SDs and Ns give t = {:.2} (range {:.2} to {:.2})",
                    mid.sqrt(),
                    lo.sqrt(),
                    hi.sqrt()
                ),
                if !(0.67..1.5).contains(&ratio) {
                    Severity::High
                } else {
                    Severity::Medium
                },
            );
        }
    }
    if let Some(f) = a.f
        && (f.hi() < lo - 1e-9 || f.lo() > hi + 1e-9)
    {
        let ratio = f.f() / mid;
        add(
            format!(
                "reported F = {f}, but the means, SDs and Ns give F({d1}, {d2}) = {mid:.2} (range {lo:.2} to {hi:.2})"
            ),
            if !(0.5..2.0).contains(&ratio) {
                Severity::High
            } else {
                Severity::Medium
            },
        );
    }
    if let Some(p) = a.p
        && (p.hi() < plo - 1e-9 || p.lo() > phi + 1e-9)
    {
        let flips = (p.f() < 0.05) != (pmid < 0.05) && (plo < 0.05) == (phi < 0.05);
        // Welch p could rescue the two-group case
        let w_ok = welch.is_some_and(|(wl, wh)| {
            let df = (a.groups[0].n.min(a.groups[1].n) - 1) as f64;
            p.lo() <= t_p2(wl, df) + 1e-9 && p.hi() >= t_p2(wh, d2) - 1e-9
        });
        if !w_ok {
            add(
                format!(
                    "reported p = {p}, but the summary statistics give p = {} (range {} to {})",
                    crate::stats::statcheck::fmt_p(pmid),
                    crate::stats::statcheck::fmt_p(plo),
                    crate::stats::statcheck::fmt_p(phi)
                ),
                if flips {
                    Severity::High
                } else {
                    Severity::Medium
                },
            );
        }
    }
    if let Some(d) = a.d
        && two
    {
        let sp = (a
            .groups
            .iter()
            .map(|g| (g.n as f64 - 1.0) * g.sd.f().powi(2))
            .sum::<f64>()
            / d2)
            .sqrt();
        let got = (a.groups[0].mean.f() - a.groups[1].mean.f()).abs() / sp;
        let slack = (a.groups[0].mean.half_ulp() + a.groups[1].mean.half_ulp()) / sp
            + 0.1 * got
            + d.half_ulp();
        if (d.f().abs() - got).abs() > slack {
            add(
                format!("reported Cohen's d = {d}, but the means and SDs give d = {got:.2}"),
                Severity::Medium,
            );
        }
    }
    if let Some(df) = a.df
        && df.f() > d2 + 1e-9
    {
        add(
            format!("reported df = {df} exceeds the {d2} that {n} independent participants allow"),
            Severity::High,
        );
    }
    if a.t.is_none() && a.f.is_none() && a.p.is_none() && a.d.is_none() && a.df.is_none() {
        o.notes.push(json!({"label": a.label, "recomputed": ev["recomputed"], "note": "nothing reported to compare against"}));
    }
    Ok(o)
}

// ---------------------------------------------------------------------------
// Confidence intervals against estimates and p-values
// ---------------------------------------------------------------------------

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Interval {
    #[serde(default)]
    pub label: Option<String>,
    pub estimate: Dec,
    pub lower: Dec,
    pub upper: Dec,
    #[serde(default)]
    pub p: Option<Dec>,
    /// `=`, `<` or `>`.
    #[serde(default)]
    pub p_op: Option<String>,
    /// `true` for ratios (OR, RR, HR), whose intervals are symmetric on the log scale.
    pub ratio: bool,
    #[serde(default = "ninety_five")]
    pub level: f64,
}
fn ninety_five() -> f64 {
    95.0
}

pub fn check_interval(i: &Interval) -> Outcome {
    let mut o = Outcome::default();
    o.ran("stats.interval", 1);
    let label = i
        .label
        .as_ref()
        .map(|l| format!("{l}: "))
        .unwrap_or_default();
    let shown = format!(
        "{} ({}% CI {} to {})",
        i.estimate, i.level, i.lower, i.upper
    );
    let (e, l, u) = (i.estimate, i.lower, i.upper);
    let base = json!({"estimate": e, "lower": l, "upper": u, "p": i.p});
    if l.f() > u.f() {
        return o; // almost always an extraction problem, not a claim about the paper
    }
    if e.hi() < l.lo() - 1e-12 || e.lo() > u.hi() + 1e-12 {
        o.push(
            Finding::new(
                "stats.interval",
                Severity::High,
                format!("{label}{shown}: the estimate lies outside its own interval"),
            )
            .evidence(base),
        );
        return o;
    }
    let tr = |x: f64| if i.ratio { x.max(1e-9).ln() } else { x };
    if i.ratio && l.lo() <= 0.0 {
        return o;
    }
    let z = norm_ppf(0.5 + i.level / 200.0);
    // Extremes of the standard error and estimate given rounding.
    let w_lo = (tr(u.lo()) - tr(l.hi())).max(0.0) / (2.0 * z);
    let w_hi = (tr(u.hi()) - tr(l.lo())) / (2.0 * z);
    let mid_e = tr(e.f());
    let centre_lo = 0.5 * (tr(l.lo()) + tr(u.lo()));
    let centre_hi = 0.5 * (tr(l.hi()) + tr(u.hi()));
    let (e_lo, e_hi) = (tr(e.lo()), tr(e.hi()));
    let gap = if !i.ratio {
        (e.lo() - centre_hi).max(centre_lo - e.hi())
    } else {
        (e_lo - centre_hi).max(centre_lo - e_hi)
    };
    let half = z * 0.5 * (w_lo + w_hi);
    if half > 0.0 && gap > if i.ratio { 0.35 } else { 0.2 } * half {
        o.push(
            Finding::new(
                "stats.interval",
                Severity::Low,
                format!(
                    "{label}{shown}: the estimate sits far from the centre of the interval{}",
                    if i.ratio { " on the log scale" } else { "" }
                ),
            )
            .evidence(json!({"values": base, "offset_as_fraction_of_half_width": gap / half})),
        );
        return o; // an asymmetric interval makes the p check meaningless
    }
    let Some(p) = i.p else { return o };
    let null = 0.0;
    let d_lo = if (e_lo - null) * (e_hi - null) <= 0.0 {
        0.0
    } else {
        (e_lo - null).abs().min((e_hi - null).abs())
    };
    let d_hi = (e_lo - null).abs().max((e_hi - null).abs());
    let p_min = if w_lo > 0.0 {
        2.0 * norm_sf(d_hi / w_lo)
    } else {
        0.0
    };
    let p_max = if w_hi > 0.0 {
        2.0 * norm_sf(d_lo / w_hi)
    } else {
        1.0
    };
    let p_mid = 2.0 * norm_sf((mid_e - null).abs() / (0.5 * (w_lo + w_hi)));
    let op = i.p_op.as_deref().unwrap_or("=");
    // The Wald p and the paper's test can legitimately differ; only gross conflicts count.
    let excl = (l.lo() - if i.ratio { 1.0 } else { 0.0 })
        * (u.hi() - if i.ratio { 1.0 } else { 0.0 })
        > 0.0
        && (l.hi() - if i.ratio { 1.0 } else { 0.0 }) * (u.lo() - if i.ratio { 1.0 } else { 0.0 })
            > 0.0;
    let incl = (l.hi() - if i.ratio { 1.0 } else { 0.0 })
        * (u.lo() - if i.ratio { 1.0 } else { 0.0 })
        < 0.0
        && (l.lo() - if i.ratio { 1.0 } else { 0.0 }) * (u.hi() - if i.ratio { 1.0 } else { 0.0 })
            < 0.0;
    let alpha = 1.0 - i.level / 100.0;
    let conflict = match op {
        "=" => (excl && p.lo() > alpha * 1.5) || (incl && p.hi() < alpha / 1.5),
        "<" => incl && p.f() <= alpha / 1.5,
        ">" => excl && p.f() >= alpha * 1.5,
        _ => false,
    };
    if conflict {
        let null_s = if i.ratio { "1" } else { "0" };
        o.push(
            Finding::new(
                "stats.interval",
                Severity::High,
                format!(
                    "{label}{shown} {} {null_s}, yet p {op} {p}; the interval implies p = {}",
                    if excl { "excludes" } else { "includes" },
                    crate::stats::statcheck::fmt_p(p_mid)
                ),
            )
            .evidence(
                json!({"values": base, "implied_p": p_mid, "implied_p_range": [p_min, p_max]}),
            ),
        );
    } else if op == "=" && p.mant != 0 {
        let lp = |x: f64| x.max(1e-300).log10();
        let far = (lp(p.lo()) - lp(p_max)).max(lp(p_min) - lp(p.hi()));
        if far > 0.7 && p_mid < 0.5 {
            o.push(
                Finding::new(
                    "stats.interval",
                    // both agree on significance, so another test may explain it
                    if (p_mid < 0.05) == (p.f() < 0.05) {
                        Severity::Low
                    } else {
                        Severity::Medium
                    },
                    format!(
                        "{label}{shown} implies p = {}, but p = {p} is reported",
                        crate::stats::statcheck::fmt_p(p_mid)
                    ),
                )
                .evidence(
                    json!({"values": base, "implied_p": p_mid, "implied_p_range": [p_min, p_max]}),
                ),
            );
        }
    }
    o
}

static RATIO: LazyLock<Regex> = LazyLock::new(|| {
    let n = r"(\d+(?:[.\u{00b7}]\d+)?)";
    Regex::new(&format!(
        r"\b(a?ORs?|a?HRs?|a?RRs?|IRR|SHR|[Oo]dds [Rr]atio|[Hh]azard [Rr]atio|[Rr]elative [Rr]isk|[Rr]isk [Rr]atio)\b[^\d;.]{{0,14}}{n}\s*[,;]?\s*[\(\[]?\s*(?:95\s*%\s*)?(?:CI|confidence interval)\s*(?:95\s*%)?\s*[,:=]?\s*[\(\[]?\s*{n}\s*(?:-|\u{{2013}}|\u{{2014}}|\u{{2212}}|to|,|;)\s*{n}\s*[\)\]]?\s*(?:[,;:]?\s*[\(\[]?\s*[pP]\s*(?:-?\s?value)?\s*([=<>\u{{2264}}])\s*(0?[.\u{{00b7}}]\d+))?"
    ))
    .unwrap()
});

pub fn check_text(text: &str) -> Outcome {
    let mut o = Outcome::default();
    o.ran("stats.interval", 0);
    for c in RATIO.captures_iter(text) {
        let d = |i: usize| c.get(i).and_then(|m| Dec::parse(m.as_str()));
        let (Some(e), Some(l), Some(u)) = (d(2), d(3), d(4)) else {
            continue;
        };
        let op = c.get(5).map(|m| {
            if m.as_str() == "\u{2264}" {
                "<"
            } else {
                m.as_str()
            }
            .to_string()
        });
        let m = c.get(0).unwrap();
        let mut r = check_interval(&Interval {
            label: None,
            estimate: e,
            lower: l,
            upper: u,
            p: d(6),
            p_op: op,
            ratio: true,
            level: 95.0,
        });
        for f in &mut r.findings {
            f.at = json!({"offset": m.start(), "text": m.as_str().split_whitespace().collect::<Vec<_>>().join(" ")});
        }
        o.merge(r);
    }
    o
}

// ---------------------------------------------------------------------------
// Regression tables: coefficient / SE = t, and stars match p
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Coef {
    #[serde(default)]
    pub label: Option<String>,
    pub coef: Dec,
    pub se: Dec,
    #[serde(default)]
    pub t: Option<Dec>,
    #[serde(default)]
    pub p: Option<Dec>,
    /// Number of significance stars printed beside the coefficient.
    #[serde(default)]
    pub stars: Option<usize>,
    /// p thresholds for 1, 2, 3 stars. Economics default: 0.10, 0.05, 0.01.
    #[serde(default = "econ")]
    pub thresholds: Vec<f64>,
    #[serde(default)]
    pub df: Option<f64>,
}
fn econ() -> Vec<f64> {
    vec![0.10, 0.05, 0.01]
}

pub fn check_coef(c: &Coef) -> Outcome {
    let mut o = Outcome::default();
    o.ran("stats.regression", 1);
    let label = c
        .label
        .as_ref()
        .map(|l| format!("{l}: "))
        .unwrap_or_default();
    let a = c.coef.f().abs();
    let (h, s) = (c.coef.half_ulp(), c.se.half_ulp());
    let lo = (a - h).max(0.0) / (c.se.f() + s);
    let hi = if c.se.f() - s > 0.0 {
        (a + h) / (c.se.f() - s)
    } else {
        f64::INFINITY
    };
    let p = |t: f64| c.df.map_or(2.0 * norm_sf(t), |d| t_p2(t, d));
    let ev = json!({"t_range": [lo, hi], "p_range": [p(hi), p(lo)]});
    if let Some(t) = c.t
        && (t.f().abs() + t.half_ulp() < lo - 1e-9 || t.f().abs() - t.half_ulp() > hi + 1e-9)
    {
        o.push(
            Finding::new(
                "stats.regression",
                Severity::Medium,
                format!(
                    "{label}coefficient {} / SE {} gives t between {lo:.2} and {hi:.2}, not {t}",
                    c.coef, c.se
                ),
            )
            .evidence(ev.clone()),
        );
    }
    if let Some(q) = c.p
        && (q.hi() < p(hi) * 0.8 - 1e-9 || q.lo() > p(lo) * 1.25 + 1e-9)
    {
        o.push(
            Finding::new(
                "stats.regression",
                Severity::Medium,
                format!(
                    "{label}coefficient {} / SE {} implies p between {:.4} and {:.4}, not {q}",
                    c.coef,
                    c.se,
                    p(hi),
                    p(lo)
                ),
            )
            .evidence(ev.clone()),
        );
    }
    if let Some(k) = c.stars {
        let count = |p: f64| c.thresholds.iter().filter(|t| p < **t).count();
        let (mn, mx) = (count(p(lo) * 1.15), count(p(hi) * 0.85));
        if k < mn || k > mx {
            o.push(
                Finding::new(
                    "stats.regression",
                    if k > mx {
                        Severity::High
                    } else {
                        Severity::Low
                    },
                    format!(
                        "{label}{k} star(s) printed, but coefficient {} / SE {} earns {}",
                        c.coef,
                        c.se,
                        if mn == mx {
                            mn.to_string()
                        } else {
                            format!("{mn} to {mx}")
                        }
                    ),
                )
                .evidence(ev),
            );
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    fn d(s: &str) -> Dec {
        Dec::parse(s).unwrap()
    }
    #[test]
    fn t_from_summary() {
        // scipy.stats.ttest_ind_from_stats(5.1,1.2,30, 4.3,1.4,32) -> t=2.4082, p=0.01912
        let g = |m: &str, s: &str, n| Group {
            mean: d(m),
            sd: d(s),
            n,
        };
        let mut a = Anova {
            label: None,
            groups: vec![g("5.10", "1.20", 30), g("4.30", "1.40", 32)],
            t: Some(d("2.41")),
            f: None,
            p: Some(d("0.019")),
            d: Some(d("0.61")),
            df: Some(d("60")),
        };
        assert!(check_anova(&a).unwrap().findings.is_empty());
        a.t = Some(d("3.90"));
        assert_eq!(check_anova(&a).unwrap().findings.len(), 1);
        a.t = None;
        a.df = Some(d("95"));
        assert_eq!(check_anova(&a).unwrap().findings.len(), 1);
    }
    #[test]
    fn intervals_from_text() {
        assert!(
            check_text("OR 1.45 (95% CI 1.10-1.91; p = 0.008)")
                .findings
                .is_empty()
        );
        assert_eq!(
            check_text("OR 1.45 (95% CI 1.10-1.91; p = 0.38)")
                .findings
                .len(),
            1
        );
        assert_eq!(
            check_text("HR = 2.45, 95% CI: 1.10 to 1.91").findings.len(),
            1
        );
        assert!(
            check_text("HR = 0.72 (95% CI, 0.51 to 1.02)")
                .findings
                .is_empty()
        );
    }
}
