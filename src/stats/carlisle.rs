//! Tests for groups that are too alike or too different to be random.

use crate::finding::{Finding, Outcome, Severity};
use crate::num::{Dec, Rng, f_sf, norm_ppf, norm_sf};
use crate::stats::summary::{Group, f_range};
use anyhow::{Result, bail};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Baseline {
    #[serde(default)]
    pub label: Option<String>,
    pub variables: Vec<Var>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Var {
    #[serde(default)]
    pub name: Option<String>,
    pub groups: Vec<Group>,
}

/// Carlisle (2017): randomized baselines should give uniform p-values.
/// Each tail uses the p-value rounding makes most innocent.
pub fn check_baseline(b: &Baseline) -> Result<Outcome> {
    let mut o = Outcome::default();
    if b.variables.len() < 4 {
        bail!("need at least 4 baseline variables; fewer say nothing");
    }
    o.ran("stats.baseline_balance", 1);
    let mut ps = vec![];
    for v in &b.variables {
        if v.groups.len() < 2 || v.groups.iter().any(|g| g.n < 2 || g.sd.f() <= 0.0) {
            continue;
        }
        let (lo, hi, _) = f_range(&v.groups);
        let n: u64 = v.groups.iter().map(|g| g.n).sum();
        let (d1, d2) = (
            v.groups.len() as f64 - 1.0,
            (n - v.groups.len() as u64) as f64,
        );
        ps.push((
            v.name.clone().unwrap_or_default(),
            f_sf(hi, d1, d2),
            f_sf(lo, d1, d2),
        ));
    }
    let k = ps.len() as f64;
    if ps.len() < 4 {
        bail!("fewer than 4 usable variables");
    }
    let st = |f: &dyn Fn(&(String, f64, f64)) -> f64| {
        ps.iter()
            .map(|x| norm_ppf(f(x).clamp(1e-12, 1.0 - 1e-12)))
            .sum::<f64>()
            / k.sqrt()
    };
    // too similar: large p even at the low end of each range
    let p_similar = norm_sf(st(&|x| x.1));
    // too different: small p even at the high end
    let p_different = 1.0 - norm_sf(st(&|x| x.2));
    let ev = json!({
        "p_too_similar": p_similar, "p_too_different": p_different,
        "per_variable": ps.iter().map(|(n, a, b)| json!({"name": n, "p_range": [a, b]})).collect::<Vec<_>>(),
        "assumes": "simple randomization and roughly independent variables",
    });
    let label = b
        .label
        .as_ref()
        .map(|l| format!("{l}: "))
        .unwrap_or_default();
    let sev = |p: f64| {
        if p < 1e-6 {
            Severity::High
        } else {
            Severity::Medium
        }
    };
    if p_similar < 1e-3 {
        o.push(Finding::new("stats.baseline_balance", sev(p_similar), format!("{label}{} baseline variables are more alike across groups than randomization would produce (p = {p_similar:.1e})", ps.len())).evidence(ev));
    } else if p_different < 1e-3 {
        o.push(Finding::new("stats.baseline_balance", sev(p_different), format!("{label}{} baseline variables differ more across groups than randomization would produce (p = {p_different:.1e})", ps.len())).evidence(ev));
    } else {
        o.notes.push(json!({"label": b.label, "p_too_similar": p_similar, "p_too_different": p_different, "note": "consistent with randomization"}));
    }
    Ok(o)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sds {
    #[serde(default)]
    pub label: Option<String>,
    /// SDs of independent groups measured on one scale.
    pub groups: Vec<SdN>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SdN {
    pub sd: Dec,
    pub n: u64,
}

/// Simonsohn (2013): are the SDs of independent samples too similar to each other?
pub fn check_sds(s: &Sds) -> Result<Outcome> {
    let mut o = Outcome::default();
    if s.groups.len() < 3 || s.groups.iter().any(|g| g.n < 2 || g.sd.f() <= 0.0) {
        bail!("need at least 3 groups with n >= 2 and positive SDs");
    }
    o.ran("stats.sd_similarity", 1);
    let df: f64 = s.groups.iter().map(|g| g.n as f64 - 1.0).sum();
    let pooled = (s
        .groups
        .iter()
        .map(|g| (g.n as f64 - 1.0) * g.sd.f().powi(2))
        .sum::<f64>()
        / df)
        .sqrt();
    let disp = |v: &[f64]| {
        let m = v.iter().sum::<f64>() / v.len() as f64;
        (v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / v.len() as f64).sqrt()
    };
    let obs = disp(&s.groups.iter().map(|g| g.sd.f()).collect::<Vec<_>>());
    let mut r = Rng::new(20260101);
    let sims = 100_000;
    let mut le = 0;
    let mut v = vec![0.0; s.groups.len()];
    for _ in 0..sims {
        for (x, g) in v.iter_mut().zip(&s.groups) {
            let d = g.n as f64 - 1.0;
            let q = 10f64.powi(g.sd.dp as i32);
            *x = ((pooled * (r.chi2(d) / d).sqrt()) * q).round() / q;
        }
        if disp(&v) <= obs + 1e-12 {
            le += 1;
        }
    }
    let p = (le as f64 + 1.0) / (sims as f64 + 1.0);
    let label = s
        .label
        .as_ref()
        .map(|l| format!("{l}: "))
        .unwrap_or_default();
    let ev = json!({"p": p, "pooled_sd": pooled, "sd_of_sds": obs, "simulations": sims, "assumes": "independent samples, normal data, one true SD"});
    if p < 0.001 {
        o.push(
            Finding::new(
                "stats.sd_similarity",
                if p < 1e-4 {
                    Severity::High
                } else {
                    Severity::Medium
                },
                format!(
                    "{label}{} SDs are more alike than independent samples would be (p = {p:.1e})",
                    s.groups.len()
                ),
            )
            .evidence(ev),
        );
    } else {
        o.notes
            .push(json!({"label": s.label, "p": p, "note": "SD spread is unremarkable"}));
    }
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::from_value;
    #[test]
    fn too_similar_groups() {
        let v = |m1: &str, m2: &str| json!({"groups": [{"mean": m1, "sd": "10.0", "n": 50}, {"mean": m2, "sd": "10.0", "n": 50}]});
        let same: Vec<_> = (0..12)
            .map(|i| v(&format!("{}.00", 50 + i), &format!("{}.01", 50 + i)))
            .collect();
        assert_eq!(
            check_baseline(&from_value(json!({"variables": same})).unwrap())
                .unwrap()
                .findings
                .len(),
            1
        );
        let varied = [
            "50.0", "52.1", "49.0", "51.3", "50.9", "48.8", "50.2", "53.0",
        ]
        .iter()
        .map(|m| v("50.6", m))
        .collect::<Vec<_>>();
        assert!(
            check_baseline(&from_value(json!({"variables": varied})).unwrap())
                .unwrap()
                .findings
                .is_empty()
        );
    }
    #[test]
    fn identical_sds() {
        let g = |s: &[&str]| json!({"groups": s.iter().map(|x| json!({"sd": x, "n": 15})).collect::<Vec<_>>()});
        assert_eq!(
            check_sds(
                &from_value(g(&["25.09", "24.58", "25.65", "25.17", "25.10", "24.98"])).unwrap()
            )
            .unwrap()
            .findings
            .len(),
            1
        );
        assert!(
            check_sds(
                &from_value(g(&["21.09", "28.58", "25.65", "19.17", "30.10", "24.98"])).unwrap()
            )
            .unwrap()
            .findings
            .is_empty()
        );
    }
}
