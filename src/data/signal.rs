//! Identical noise in measurements that should be independent.
//!
//! Curves can agree; their noise cannot. Second differences strip the smooth signal
//! and leave the noise, so a near-perfect correlation between second differences means
//! one trace was made from the other by scaling, shifting, or adding a smooth curve
//! (Schön 2002; Skinner 2018 on arXiv:1807.08572; the 2024 Rochester report on Dias).

use super::load::Sheet;
use crate::finding::{Finding, Outcome, Severity};
use anyhow::{Result, bail};
use serde::Deserialize;
use serde_json::json;

fn d2(v: &[f64]) -> Vec<f64> {
    v.windows(3).map(|w| w[0] - 2.0 * w[1] + w[2]).collect()
}
pub fn corr(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len() as f64;
    let (ma, mb) = (a.iter().sum::<f64>() / n, b.iter().sum::<f64>() / n);
    let (mut sab, mut saa, mut sbb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        sab += (x - ma) * (y - mb);
        saa += (x - ma).powi(2);
        sbb += (y - mb).powi(2);
    }
    if saa <= 0.0 || sbb <= 0.0 {
        0.0
    } else {
        sab / (saa * sbb).sqrt()
    }
}
/// Second differences of white noise change sign about 73% of the time; smooth curves rarely do.
fn noisy(d: &[f64]) -> bool {
    let c = d.windows(2).filter(|w| w[0] * w[1] < 0.0).count();
    let z = d.iter().filter(|x| **x == 0.0).count();
    // a clock or grid column has only a handful of different steps
    let top = d.iter().fold(0.0f64, |m, x| m.max(x.abs()));
    let mut k: Vec<i64> = d.iter().map(|x| (x / top * 1e4).round() as i64).collect();
    k.sort();
    k.dedup();
    c * 100 > d.len() * 50 && z * 5 < d.len() && k.len() > 8
}

/// One shared spike can carry a correlation on its own: it must survive without the three largest points.
fn solid(a: &[f64], b: &[f64]) -> bool {
    let mut ix: Vec<usize> = (0..a.len()).collect();
    ix.sort_by(|&i, &j| (b[j] * a[j]).abs().total_cmp(&(b[i] * a[i]).abs()));
    let k = &ix[3.min(ix.len())..];
    let (x, y): (Vec<f64>, Vec<f64>) = k.iter().map(|&i| (a[i], b[i])).unzip();
    corr(&x, &y).abs() > 0.96
}

pub struct Hit {
    pub r: f64,
    pub start_a: usize,
    pub start_b: usize,
    pub len: usize,
    pub whole: bool,
}

/// Best match between the noise of `a` and `b`; `same` compares a trace with itself.
pub fn clone_of(a: &[f64], b: &[f64], same: bool) -> Option<Hit> {
    let (da, db) = (d2(a), d2(b));
    let n = da.len().min(db.len());
    if n < 28 || !noisy(&da) || !noisy(&db) {
        return None;
    }
    if !same {
        let r = corr(&da[..n], &db[..n]);
        if r.abs() > 0.95 && solid(&da[..n], &db[..n]) {
            return Some(Hit {
                r,
                start_a: 0,
                start_b: 0,
                len: n + 2,
                whole: true,
            });
        }
    }
    // Windows of one trace slid along the other
    const W: usize = 24;
    let step = (da.len() / 400).max(W / 2);
    let mut best: Option<Hit> = None;
    let mut i = 0;
    while i + W <= da.len() {
        let w = &da[i..i + W];
        let from = if same { i + W } else { 0 };
        for j in from..(db.len() + 1).saturating_sub(W) {
            // cheap reject on the first few points
            let r = corr(w, &db[j..j + W]);
            if r.abs() > 0.985
                && solid(w, &db[j..j + W])
                && best.as_ref().is_none_or(|h| r.abs() > h.r.abs())
            {
                best = Some(Hit {
                    r,
                    start_a: i,
                    start_b: j,
                    len: W + 2,
                    whole: false,
                });
            }
        }
        i += step;
    }
    let mut h = best?;
    // grow while the longer window still correlates
    loop {
        let l = h.len - 2 + 4;
        if h.start_a + l > da.len()
            || h.start_b + l > db.len()
            || (same && h.start_a + l > h.start_b)
        {
            break;
        }
        let r = corr(&da[h.start_a..h.start_a + l], &db[h.start_b..h.start_b + l]);
        if r.abs() < 0.985 {
            break;
        }
        h.r = r;
        h.len = l + 2;
    }
    Some(h)
}

/// Column names that say one was derived from the other.
fn related(a: &str, b: &str) -> bool {
    let w = |s: &str| -> String {
        s.chars()
            .filter(|c| c.is_alphabetic())
            .collect::<String>()
            .to_lowercase()
    };
    // sample_1 and sample_2 are two samples; pop and pop16 are one quantity
    let digits = |s: &str| s.contains(|c: char| c.is_ascii_digit());
    if digits(a) && digits(b) && w(a) == w(b) {
        return false;
    }
    let (a, b) = (w(a), w(b));
    let (s, l) = if a.len() < b.len() { (a, b) } else { (b, a) };
    (s.len() >= 2 && l.contains(&s)) || l == format!("l{s}") || l == format!("log{s}")
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Traces {
    /// Two or more traces sampled at the same points, by name.
    pub traces: serde_json::Map<String, serde_json::Value>,
}

fn run(tr: &[(String, Vec<f64>)], sheet: Option<&Sheet>, axis: bool) -> Outcome {
    let mut o = Outcome::default();
    let mut n = 0;
    for (i, (na, a)) in tr.iter().enumerate() {
        for (nb, b) in &tr[i..] {
            let same = na == nb;
            n += 1;
            let Some(h) = clone_of(a, b, same) else {
                continue;
            };
            let exact = !same && h.whole && corr(a, b).abs() > 0.999_999_9;
            let off = sheet.map_or(1, |s| s.first_row);
            let claim = if same {
                format!(
                    "the noise in {na:?} repeats inside the same trace: {} points at {} match those at {}",
                    h.len,
                    h.start_a + off,
                    h.start_b + off
                )
            } else if h.whole {
                format!(
                    "{na:?} and {nb:?} carry the same noise over {} points (correlation of second differences {:.4}){}",
                    h.len,
                    h.r,
                    if exact {
                        "; one is an exact linear rescaling of the other"
                    } else {
                        ""
                    }
                )
            } else {
                format!(
                    "{} points of noise in {na:?} (from {}) match {nb:?} (from {}) with correlation {:.4}, but the traces differ elsewhere",
                    h.len,
                    h.start_a + off,
                    h.start_b + off,
                    h.r
                )
            };
            // an exact rescaling may just be a unit conversion, and nearly equal columns are often derived;
            // without a measurement axis this may be an economic series rather than an instrument trace
            let derived = !same && h.whole && corr(a, b).abs() > 0.995;
            let severity = match (axis, exact || derived) {
                (true, false) => Severity::High,
                (true, true) => Severity::Medium,
                // pop and pop16, Oil and LogOil: one was computed from the other
                // and prices or rates that move together for a while are no instrument trace
                (false, _) if same || !h.whole || related(na, nb) => Severity::Low,
                (false, _) => Severity::Medium,
            };
            o.push(
                Finding::new("signal.noise_clone", severity, claim)
                    .at(json!({"traces": [na, nb], "start": [h.start_a + off, h.start_b + off], "length": h.len}))
                    .evidence(json!({"noise_correlation": h.r, "exact_linear_copy": exact})),
            );
        }
    }
    o.ran("signal.noise_clone", n);
    o
}

pub fn check(t: &Traces) -> Result<Outcome> {
    let mut tr = vec![];
    for (k, v) in &t.traces {
        let Ok(v) = serde_json::from_value::<Vec<f64>>(v.clone()) else {
            bail!("trace {k:?} must be an array of numbers")
        };
        if v.len() < 30 {
            bail!("trace {k:?} has {} points; need at least 30", v.len());
        }
        tr.push((k.clone(), v));
    }
    if tr.is_empty() || tr.len() > 60 {
        bail!("give between 1 and 60 traces");
    }
    Ok(run(&tr, None, true))
}

/// Measured curves are smooth plus noise; survey rows in arbitrary order are not.
fn smooth(v: &[f64]) -> bool {
    v.len() > 3 && corr(&v[1..], &v[..v.len() - 1]) > 0.9
}
static AXIS: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"(?i)^\W*(?:x|t|q|f|v|time|temp\w*|wave\w*|energy|angle|(?:2|two).?theta|field|freq\w*|volt\w*|bias|potential|position|distance|depth|pressure|frame|sec\w*|min\w*|raman.*|nm|ev|hz|k)\b").unwrap()
});

/// Runs on a sheet that looks like measured curves: an ordered x column, then noisy floats.
pub fn check_sheet(s: &Sheet) -> Option<Outcome> {
    let x = s.cols.first()?;
    let v = x.values();
    if v.len() < 30 || v.len() != s.rows || x.distinct * 10 < s.rows * 9 {
        return None;
    }
    let up = v.windows(2).filter(|w| w[1] > w[0]).count();
    if up * 100 < v.len() * 97 && (v.len() - up) * 100 < v.len() * 97 {
        return None;
    }
    let axis = AXIS.is_match(&x.name) && (x.dp > 0 || !x.is_index());
    let tr: Vec<(String, Vec<f64>)> = s.cols[1..]
        .iter()
        .filter(|c| c.n_num == s.rows && c.dp >= 1 && c.distinct * 2 > s.rows)
        .take(24)
        .map(|c| (c.name.clone(), c.values()))
        .filter(|(_, v)| v.len() <= 20_000 && (axis || smooth(v)))
        .collect();
    if tr.is_empty() {
        None
    } else {
        Some(run(&tr, Some(s), axis))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::num::Rng;
    #[test]
    fn names_of_two_samples_are_not_one_quantity() {
        assert!(related("pop", "pop16") && related("Oil", "LogOil") && related("y", "ly"));
        assert!(
            !related("sample_1", "sample_2")
                && !related("device A", "device B")
                && !related("cars", "gas")
        );
    }
    #[test]
    fn rescaled_noise_is_found_and_real_noise_is_not() {
        let mut r = Rng::new(3);
        let n = 200;
        let e: Vec<f64> = (0..n).map(|_| r.normal()).collect();
        let f: Vec<f64> = (0..n).map(|_| r.normal()).collect();
        let base = |i: usize| (i as f64 / 30.0).sin() * 20.0;
        let a: Vec<f64> = (0..n).map(|i| base(i) + e[i]).collect();
        let b: Vec<f64> = (0..n)
            .map(|i| (i as f64 / 50.0).exp() + 0.3 * e[i])
            .collect();
        let c: Vec<f64> = (0..n).map(|i| base(i) + f[i]).collect();
        assert!(clone_of(&a, &b, false).unwrap().whole);
        assert!(clone_of(&a, &c, false).is_none());
        let mut d = c.clone();
        for i in 0..60 {
            d[100 + i] = base(100 + i) + 2.0 * e[20 + i];
        }
        let h = clone_of(&a, &d, false).unwrap();
        assert!(!h.whole && h.len >= 40, "{}", h.len);
        assert!(clone_of(&a, &a, true).is_none());
    }
}
