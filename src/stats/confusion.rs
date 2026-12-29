//! Classification metrics against the integer confusion matrix that must sit behind them.

use crate::cert;
use crate::finding::{Finding, Outcome, Severity};
use crate::num::{Dec, div_ceil, div_floor};
use anyhow::{Result, bail};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Metrics {
    #[serde(default)]
    pub label: Option<String>,
    /// Real positives and negatives in the test set.
    #[serde(default)]
    pub positives: Option<u64>,
    #[serde(default)]
    pub negatives: Option<u64>,
    /// Test-set size, when the class split is unknown.
    #[serde(default)]
    pub n: Option<u64>,
    #[serde(default)]
    pub accuracy: Option<String>,
    #[serde(default)]
    pub precision: Option<String>,
    #[serde(default)]
    pub recall: Option<String>,
    #[serde(default)]
    pub specificity: Option<String>,
    #[serde(default)]
    pub f1: Option<String>,
}

#[derive(Clone, Copy)]
struct M {
    d: Dec,
    c: i128,
}
impl M {
    fn ok(&self, num: i128, den: i128) -> bool {
        let t = self.d.scale();
        den > 0 && (2 * t * self.c * num - 2 * self.d.mant * den).abs() <= den
    }
    fn range(&self, den: i128) -> (i128, i128) {
        let q = 2 * self.d.scale() * self.c;
        (
            div_ceil(2 * self.d.mant * den - den, q),
            div_floor(2 * self.d.mant * den + den, q),
        )
    }
    fn lo(&self) -> f64 {
        self.d.lo() / self.c as f64
    }
    fn hi(&self) -> f64 {
        self.d.hi() / self.c as f64
    }
}

/// Each value has its own unit: papers print "accuracy 99.8%, recall 0.82" side by side.
fn parse(s: &Option<String>, plain_percent: bool) -> Result<Option<M>> {
    let Some(s) = s else { return Ok(None) };
    let Some(d) = Dec::parse(s) else {
        bail!("not a number: {s:?}")
    };
    let pct = s.contains('%') || d.f() > 1.0;
    if !pct && plain_percent && d.mant != 0 {
        bail!(
            "{s:?} could be a fraction or a percentage next to the other values: write \"{s}%\" or \"{}%\"",
            Dec {
                mant: d.mant * 100,
                dp: d.dp
            }
            .f() as f32
        );
    }
    Ok(Some(M {
        d,
        c: if pct { 100 } else { 1 },
    }))
}

/// Finds integers (tp, tn) reproducing every metric, or None. `Err` if too large to search.
fn search(p: i128, n: i128, m: &[Option<M>; 5]) -> Result<Option<(i128, i128)>> {
    let [rec, spec, prec, acc, f1] = m;
    let (tl, th) = rec.map_or((0, p), |r| r.range(p));
    let mut steps = 0u64;
    for tp in tl.max(0)..=th.min(p) {
        let (mut nl, mut nh) = spec.map_or((0, n), |s| s.range(n));
        if let Some(a) = acc {
            let (a0, a1) = a.range(p + n);
            nl = nl.max(a0 - tp);
            nh = nh.min(a1 - tp);
        }
        for tn in nl.max(0)..=nh.min(n) {
            steps += 1;
            if steps > 60_000_000 {
                bail!("test set too large to search exhaustively");
            }
            let fp = n - tn;
            if prec.is_none_or(|x| x.ok(tp, tp + fp))
                && f1.is_none_or(|x| x.ok(2 * tp, tp + fp + p))
            {
                return Ok(Some((tp, tn)));
            }
        }
    }
    Ok(None)
}

pub fn check(x: &Metrics) -> Result<Outcome> {
    let mut o = Outcome::default();
    o.ran("ml.metrics", 1);
    let raw = [&x.recall, &x.specificity, &x.precision, &x.accuracy, &x.f1];
    // "accuracy 1.012" among fractions is a fraction above one, not one percent
    let plain: Vec<(&str, Dec)> = ["recall", "specificity", "precision", "accuracy", "F1"]
        .into_iter()
        .zip(raw)
        .filter_map(|(k, r)| {
            let s = r.as_ref().filter(|s| !s.contains('%'))?;
            Some((k, Dec::parse(s)?))
        })
        .collect();
    if plain
        .iter()
        .any(|(_, d)| d.dp >= 2 && d.lo() < 1.0 && d.mant != 0)
        && let Some((k, d)) = plain
            .iter()
            .find(|(_, d)| d.dp >= 2 && d.lo() > 1.0 && d.f() < 1.5)
    {
        o.push(
            Finding::new("ml.metrics", Severity::High, format!("{}{k} {d} is above 1", x.label.as_ref().map(|l| format!("{l}: ")).unwrap_or_default()))
                .evidence(json!({"accuracy": x.accuracy, "precision": x.precision, "recall": x.recall, "specificity": x.specificity, "f1": x.f1})),
        );
        return Ok(o);
    }
    // percentages printed without their sign
    let pct = raw.iter().any(|r| {
        r.as_ref()
            .is_some_and(|s| !s.contains('%') && Dec::parse(s).is_some_and(|d| d.f() > 1.0))
    });
    let m = [
        parse(&x.recall, pct)?,
        parse(&x.specificity, pct)?,
        parse(&x.precision, pct)?,
        parse(&x.accuracy, pct)?,
        parse(&x.f1, pct)?,
    ];
    if m.iter().flatten().count() == 0 {
        bail!("give at least one of accuracy, precision, recall, specificity, f1");
    }
    let label = x
        .label
        .as_ref()
        .map(|l| format!("{l}: "))
        .unwrap_or_default();
    let ev = json!({"accuracy": x.accuracy, "precision": x.precision, "recall": x.recall, "specificity": x.specificity, "f1": x.f1, "positives": x.positives, "negatives": x.negatives, "n": x.n});

    // F1 is increasing in both precision and recall, so endpoints bound it.
    if let (Some(p), Some(r), Some(f)) = (m[2], m[0], m[4]) {
        let h = |a: f64, b: f64| {
            if a + b > 0.0 {
                2.0 * a * b / (a + b)
            } else {
                0.0
            }
        };
        let (lo, hi) = (h(p.lo().max(0.0), r.lo().max(0.0)), h(p.hi(), r.hi()));
        if f.hi() < lo - 1e-9 || f.lo() > hi + 1e-9 {
            let k = f.c as f64;
            o.push(
                Finding::new("ml.metrics", Severity::High, format!("{label}F1 = {} cannot follow from precision {} and recall {} (they give {:.4} to {:.4})", f.d, p.d, r.d, lo * k, hi * k))
                    .evidence(json!({"reported": ev, "f1_range": [lo * k, hi * k], "assumes": "one binary or micro-averaged result; macro-averaged F1 is not the harmonic mean of macro precision and recall"})),
            );
            return Ok(o);
        }
    }
    let describe = || {
        ["recall", "specificity", "precision", "accuracy", "f1"]
            .iter()
            .zip(raw)
            .filter_map(|(k, v)| v.as_ref().map(|v| format!("{k} {v}")))
            .collect::<Vec<_>>()
            .join(", ")
    };
    match (x.positives, x.negatives, x.n) {
        (Some(p), Some(n), _) => match search(p as i128, n as i128, &m) {
            Ok(None) => {
                let mut fields = vec![];
                for (name, v) in ["sens", "spec", "prec", "acc", "f1"].iter().zip(m) {
                    if let Some(v) = v {
                        fields.push((*name, v.d, v.c == 100));
                    }
                }
                let mut f = Finding::new("ml.metrics", Severity::High, format!("{label}no confusion matrix with {p} positives and {n} negatives gives {}", describe())).evidence(ev);
                if (p + 1) * (n + 1) <= 400_000 || (x.recall.is_some() && p.max(n) <= 20_000) {
                    f = f.lean(cert::confusion(&fields, p, n));
                }
                o.push(f);
            }
            Ok(Some((tp, tn))) => o.notes.push(json!({"label": x.label, "verdict": "possible", "confusion_matrix": {"tp": tp as i64, "fn": p as i128 as i64 - tp as i64, "tn": tn as i64, "fp": n as i64 - tn as i64}})),
            Err(e) => o.skip("ml.metrics", e.to_string()),
        },
        (_, _, Some(n)) => {
            if n > 4000 {
                // Only accuracy is testable without the class split.
                if let Some(a) = m[3] {
                    let (l, h) = a.range(n as i128);
                    if l > h {
                        o.push(Finding::new("ml.metrics", Severity::High, format!("{label}accuracy {} is not a whole number of correct answers out of {n}", a.d)).evidence(ev).lean(cert::percent_any(n as i128, a.d)));
                    }
                }
                o.skip("ml.metrics", "n > 4000 without class counts; give positives and negatives for the full test");
                return Ok(o);
            }
            let found = (0..=n as i128).find_map(|p| match search(p, n as i128 - p, &m) {
                Ok(Some(t)) => Some((p, t)),
                _ => None,
            });
            match found {
                None => {
                    let mut f = Finding::new("ml.metrics", Severity::High, format!("{label}no confusion matrix over {n} test items gives {}, whatever the class balance", describe())).evidence(ev);
                    if let Some(a) = m[3]
                        && a.range(n as i128).0 > a.range(n as i128).1
                        && pct
                    {
                        f = f.lean(cert::percent_any(n as i128, a.d));
                    }
                    o.push(f);
                }
                Some((p, (tp, tn))) => o.notes.push(json!({"label": x.label, "verdict": "possible", "example": {"positives": p as i64, "tp": tp as i64, "tn": tn as i64}})),
            }
        }
        _ => o.notes.push(json!({"label": x.label, "note": "Without n or class counts only the F1 identity was tested."})),
    }
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn m(v: serde_json::Value) -> Outcome {
        check(&serde_json::from_value(v).unwrap()).unwrap()
    }
    #[test]
    fn each_value_keeps_its_own_unit() {
        // tp=404 fn=88 fp=20 tn=56350: accuracy 99.81%, precision 0.953, recall 0.821
        assert!(m(json!({"positives": 492, "negatives": 56370, "accuracy": "99.81%", "precision": "0.953", "recall": "0.821"})).findings.is_empty());
        assert_eq!(m(json!({"positives": 84, "negatives": 216, "accuracy": "93.7%", "precision": "0.849", "recall": "0.869"})).findings.len(), 1);
        // 0.82 beside bare percentages is ambiguous
        assert!(
            check(
                &serde_json::from_value(json!({"n": 100, "accuracy": "91", "recall": "0.82"}))
                    .unwrap()
            )
            .is_err()
        );
    }
    #[test]
    fn real_matrices_pass_and_edited_ones_fail() {
        // tp=90 fn=10 tn=170 fp=30
        let good = json!({"positives": 100, "negatives": 200, "accuracy": "86.67%", "precision": "75.00%", "recall": "90.00%", "f1": "81.82%"});
        assert!(m(good).findings.is_empty());
        let bad = json!({"positives": 100, "negatives": 200, "accuracy": "91.67%", "precision": "75.00%", "recall": "90.00%", "f1": "81.82%"});
        assert_eq!(m(bad).findings.len(), 1);
        assert_eq!(
            m(json!({"precision": "0.80", "recall": "0.60", "f1": "0.75"}))
                .findings
                .len(),
            1
        );
        assert_eq!(m(json!({"n": 40, "accuracy": "91.3%"})).findings.len(), 1);
    }
}
