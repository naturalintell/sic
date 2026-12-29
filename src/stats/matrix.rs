//! A correlation matrix must be positive semidefinite.
//!
//! The certificate is a weight vector: for standardized columns the variance of
//! `sum v_i x_i` is v'Rv and cannot be negative (`gram_nonneg` in Lean). We look
//! for v with floating point, then redo the arithmetic in exact integers with every
//! correlation pushed to the friendliest end of its rounding interval.

use crate::finding::{Finding, Outcome, Severity};
use crate::num::Dec;
use anyhow::{Result, bail};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Matrix {
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub names: Vec<String>,
    /// Full square matrix, or just the lower triangle (rows of growing length).
    pub matrix: Vec<Vec<Dec>>,
}

pub fn min_eigen(a: &[Vec<f64>]) -> (f64, Vec<f64>) {
    let n = a.len();
    let mut a = a.to_vec();
    let mut v = vec![vec![0.0; n]; n];
    for (i, r) in v.iter_mut().enumerate() {
        r[i] = 1.0;
    }
    for _ in 0..100 {
        let off: f64 = (0..n)
            .flat_map(|i| (0..i).map(move |j| (i, j)))
            .map(|(i, j)| a[i][j] * a[i][j])
            .sum();
        if off < 1e-22 {
            break;
        }
        for p in 0..n {
            for q in p + 1..n {
                if a[p][q].abs() < 1e-15 {
                    continue;
                }
                let th = (a[q][q] - a[p][p]) / (2.0 * a[p][q]);
                let t = th.signum() / (th.abs() + (th * th + 1.0).sqrt());
                let t = if th == 0.0 { 1.0 } else { t };
                let c = 1.0 / (t * t + 1.0).sqrt();
                let s = t * c;
                for k in 0..n {
                    let (x, y) = (a[k][p], a[k][q]);
                    a[k][p] = c * x - s * y;
                    a[k][q] = s * x + c * y;
                }
                for k in 0..n {
                    let (x, y) = (a[p][k], a[q][k]);
                    a[p][k] = c * x - s * y;
                    a[q][k] = s * x + c * y;
                }
                for r in v.iter_mut() {
                    let (x, y) = (r[p], r[q]);
                    r[p] = c * x - s * y;
                    r[q] = s * x + c * y;
                }
            }
        }
    }
    let i = (0..n).min_by(|&i, &j| a[i][i].total_cmp(&a[j][j])).unwrap();
    (a[i][i], v.iter().map(|r| r[i]).collect())
}

pub fn check(m: &Matrix) -> Result<Outcome> {
    let n = m.matrix.len();
    if !(3..=200).contains(&n) {
        bail!("need between 3 and 200 variables");
    }
    let mut o = Outcome::default();
    o.ran("stats.correlation_matrix", 1);
    let label = m
        .label
        .as_ref()
        .map(|l| format!("{l}: "))
        .unwrap_or_default();
    let get = |i: usize, j: usize| -> Option<Dec> {
        if i == j {
            return Some(Dec::new(1, 0));
        }
        m.matrix[i].get(j).or_else(|| m.matrix[j].get(i)).copied()
    };
    let mut r = vec![vec![0.0; n]; n];
    for i in 0..n {
        for j in 0..n {
            let Some(d) = get(i, j) else {
                bail!(
                    "entry ({i},{j}) missing: rows must form a full square or a lower triangle including the diagonal"
                )
            };
            if d.f().abs() > 1.0 {
                o.push(Finding::new(
                    "stats.correlation_matrix",
                    Severity::High,
                    format!(
                        "{label}correlation {d} between variables {} and {} exceeds 1",
                        i + 1,
                        j + 1
                    ),
                ));
                return Ok(o);
            }
            r[i][j] = d.f();
        }
    }
    let (ev, v) = min_eigen(&r);
    if ev >= 0.0 {
        return Ok(o);
    }
    // Exact check in units of 10^-dp with integer weights.
    let dp = (0..n)
        .flat_map(|i| (0..i).map(move |j| (i, j)))
        .map(|(i, j)| get(i, j).unwrap().dp)
        .max()
        .unwrap();
    let big = 10i128.pow(dp) * 2;
    let vm = v.iter().fold(0.0f64, |a, x| a.max(x.abs()));
    let w: Vec<i128> = v
        .iter()
        .map(|x| (x / vm * 1000.0).round() as i128)
        .collect();
    let mut q = 0i128;
    for i in 0..n {
        q += w[i] * w[i] * big;
        for j in 0..i {
            let d = get(i, j).unwrap();
            let u = big / d.scale();
            q += 2 * (w[i] * w[j] * d.mant * u + (w[i] * w[j]).abs() * u / 2);
        }
    }
    if q < 0 {
        let name = |i: usize| m.names.get(i).cloned().unwrap_or(format!("v{}", i + 1));
        let mut top: Vec<usize> = (0..n).collect();
        top.sort_by_key(|&i| -w[i].abs());
        o.push(
            Finding::new(
                "stats.correlation_matrix",
                Severity::High,
                format!("{label}these {n} variables cannot have this correlation matrix: a weighted sum of them would have negative variance"),
            )
            .evidence(json!({
                "smallest_eigenvalue": ev,
                "weights_giving_negative_variance": top.iter().take(12).map(|&i| json!([name(i), w[i] as i64])).collect::<Vec<_>>(),
                "rounding": "allowed for in every entry",
            })),
        );
    } else {
        o.notes.push(json!({"label": m.label, "smallest_eigenvalue": ev, "note": "Slightly negative, but rounding can explain it."}));
    }
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn psd() {
        let m = |s: &str| {
            check(&serde_json::from_str(s).unwrap())
                .unwrap()
                .findings
                .len()
        };
        assert_eq!(m(r#"{"matrix":[["1"],[".90","1"],[".90","-.50","1"]]}"#), 1);
        assert_eq!(m(r#"{"matrix":[["1"],[".50","1"],[".40",".30","1"]]}"#), 0);
        assert_eq!(m(r#"{"matrix":[["1"],["1.00","1"],[".40",".40","1"]]}"#), 0);
    }
}
