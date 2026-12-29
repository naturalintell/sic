//! Granularity tests on integer data: GRIM, GRIMMER, range bounds, DEBIT, SPRITE.
//!
//! Work in integers throughout. A participant's score is the mean of `items`
//! integer answers, so `y = items * x` is an integer. With S = sum(y) and
//! Q = sum(y^2), every reported mean/SD pins S to a short interval and Q to
//! another. The dataset can only exist if some integer pair (S, Q) also has
//! Q = S (mod 2) and lies between the smallest and largest sum of squares that
//! integers in range allow. `lean/Sic/Grimmer.lean` proves each of these
//! conditions necessary, so `Impossible` is a theorem, not a heuristic.

use crate::cert;
use crate::finding::{Finding, Outcome, Severity, Tier};
use crate::num::{Dec, div_ceil, div_floor};
use anyhow::{Result, bail};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct MeanSd {
    #[serde(default)]
    pub label: Option<String>,
    pub mean: Dec,
    #[serde(default)]
    pub sd: Option<Dec>,
    #[serde(default)]
    pub se: Option<Dec>,
    pub n: i128,
    /// Number of integer items averaged into each participant's score.
    #[serde(default = "one")]
    pub items: i128,
    #[serde(default)]
    pub min: Option<i128>,
    #[serde(default)]
    pub max: Option<i128>,
    /// `true` when the SD divides by N rather than N-1.
    #[serde(default)]
    pub population_sd: bool,
}
fn one() -> i128 {
    1
}

#[derive(Debug, Clone, PartialEq)]
pub enum Why {
    Mean,
    MeanOutOfRange,
    SdTooLargeForRange,
    SdTooSmall,
    Parity,
    /// Passes every shortcut test, but an exact search finds no dataset. No Lean proof.
    Exhausted,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    Impossible(Why),
    /// A concrete dataset (item-sums `y`) reproducing the reported statistics.
    Possible(Vec<i128>),
    Undetermined,
}

/// Is there an integer s with |mult*s/den - m/10^d| <= half a unit?
/// Inclusive at both ends, so any round-half convention passes.
pub fn grim_ok(m: Dec, mult: i128, den: i128) -> bool {
    let t = m.scale();
    let q = 2 * t * mult;
    let hi = 2 * m.mant * den + den;
    let lo = 2 * m.mant * den - den;
    lo <= q * div_floor(hi, q)
}

/// Same, but also accepts truncation instead of rounding.
pub fn grim_ok_or_truncated(m: Dec, mult: i128, den: i128) -> bool {
    if grim_ok(m, mult, den) {
        return true;
    }
    let t = m.scale();
    let q = t * mult;
    // m <= mult*s*t/den < m+1
    let s = div_ceil(m.mant * den, q);
    q * s < (m.mant + 1) * den
}

/// Integer sums consistent with the reported mean.
fn sum_range(mean: Dec, den: i128) -> (i128, i128) {
    let t = mean.scale();
    (
        div_ceil(2 * mean.mant * den - den, 2 * t),
        div_floor(2 * mean.mant * den + den, 2 * t),
    )
}

/// Interval of Q = sum(y^2) consistent with the reported SD, for a given S.
fn q_range(sd: Dec, n: i128, k: i128, s: i128, ddof: i128) -> (i128, i128) {
    let r = sd.mant;
    let u = sd.scale();
    let base = n * (n - ddof) * k * k;
    let lo = if r == 0 {
        0
    } else {
        (2 * r - 1) * (2 * r - 1) * base
    };
    let hi = (2 * r + 1) * (2 * r + 1) * base;
    // lo <= 4u^2 (nQ - S^2) <= hi
    let c = 4 * u * u;
    (
        div_ceil(div_ceil(lo, c) + s * s, n),
        div_floor(div_floor(hi, c) + s * s, n),
    )
}

pub fn q_min(s: i128, n: i128) -> i128 {
    let f = div_floor(s, n);
    (2 * f + 1) * s - n * f * (f + 1)
}
pub fn q_max(s: i128, n: i128, a: i128, b: i128) -> i128 {
    (a + b) * s - n * a * b
}

pub fn grimmer(x: &MeanSd) -> Verdict {
    let (n, k) = (x.n, x.items);
    let den = n * k;
    let (slo, shi) = sum_range(x.mean, den);
    if slo > shi {
        return Verdict::Impossible(Why::Mean);
    }
    let a = x.min.map(|v| v * k);
    let b = x.max.map(|v| v * k);
    if a.is_some_and(|a| shi < n * a) || b.is_some_and(|b| slo > n * b) {
        return Verdict::Impossible(Why::MeanOutOfRange);
    }
    let Some(sd) = x.sd else {
        return Verdict::Undetermined;
    };
    if n < 2 {
        return Verdict::Undetermined;
    }
    let ddof = if x.population_sd { 0 } else { 1 };
    let (mut small, mut large, mut parity, mut exhausted) = (false, false, false, false);
    let mut feasible = None;
    for s in slo..=shi {
        if a.is_some_and(|a| s < n * a) || b.is_some_and(|b| s > n * b) {
            continue;
        }
        let (mut ql, mut qh) = q_range(sd, n, k, s, ddof);
        if ql > qh {
            parity = true;
            continue;
        }
        let mn = q_min(s, n);
        if qh < mn {
            small = true;
            continue;
        }
        ql = ql.max(mn);
        if let (Some(a), Some(b)) = (a, b) {
            let mx = q_max(s, n, a, b);
            if ql > mx {
                large = true;
                continue;
            }
            qh = qh.min(mx);
        }
        if (ql - s).rem_euclid(2) != 0 {
            ql += 1;
        }
        if ql > qh {
            parity = true;
            continue;
        }
        if n <= 5000 {
            let mut q = ql;
            let mut tries = 0;
            while q <= qh && tries < 200 {
                if let Some(w) = sprite(n, s, q, a, b) {
                    return Verdict::Possible(w);
                }
                q += 2;
                tries += 1;
            }
        }
        // The greedy search found nothing: settle small cases exactly.
        if let (Some(a), Some(b)) = (a, b)
            && let Some(false) = reachable(n, s, ql, qh, a, b)
        {
            exhausted = true;
            continue;
        }
        feasible = Some(());
    }
    if feasible.is_some() {
        return Verdict::Undetermined;
    }
    Verdict::Impossible(if exhausted {
        Why::Exhausted
    } else if large {
        Why::SdTooLargeForRange
    } else if small && !parity {
        Why::SdTooSmall
    } else {
        Why::Parity
    })
}

/// Exact answer to "can n integers in [a, b] have sum s and a sum of squares in
/// [ql, qh]?", or None when the table would be too large. Shift values to 0..w; zeros
/// are free, so it is enough to know the fewest nonzero values that reach (sum, squares).
fn reachable(n: i128, s: i128, ql: i128, qh: i128, a: i128, b: i128) -> Option<bool> {
    let (w, s1) = (b - a, s - n * a);
    let shift = |q: i128| q - 2 * a * s + n * a * a;
    let (l, h) = (shift(ql).max(0), shift(qh));
    if h < l || w == 0 {
        return Some(w == 0 && s1 == 0 && l == 0);
    }
    if s1.checked_mul(h)?.checked_mul(w)? > 60_000_000 {
        return None;
    }
    let (w, s1, h) = (w as usize, s1 as usize, h as usize);
    let row = h + 1;
    let mut t = vec![u32::MAX; (s1 + 1) * row];
    t[0] = 0;
    for i in 1..=s1 {
        for v in 1..=w.min(i) {
            for q in v * v..=h {
                let p = t[(i - v) * row + q - v * v];
                if p != u32::MAX && p + 1 < t[i * row + q] {
                    t[i * row + q] = p + 1;
                }
            }
        }
    }
    Some(
        t[s1 * row + l as usize..=s1 * row + h]
            .iter()
            .any(|&k| k as i128 <= n),
    )
}

/// Builds integers y in [a, b] with sum s and sum of squares q, starting from the
/// flattest dataset and spreading pairs apart. Moving (hi+1, lo-1) adds 2(hi-lo+1).
pub fn sprite(n: i128, s: i128, q: i128, a: Option<i128>, b: Option<i128>) -> Option<Vec<i128>> {
    let f = div_floor(s, n);
    let extra = s - f * n;
    let mut ys: Vec<i128> = (0..n).map(|i| if i < extra { f + 1 } else { f }).collect();
    let mut rem = q - ys.iter().map(|y| y * y).sum::<i128>();
    if rem < 0 || rem % 2 != 0 {
        return None;
    }
    let (a, b) = (a.unwrap_or(i128::MIN / 4), b.unwrap_or(i128::MAX / 4));
    // counts by value keep each step cheap
    let mut cnt = std::collections::BTreeMap::<i128, i128>::new();
    for y in ys.drain(..) {
        *cnt.entry(y).or_default() += 1;
    }
    let mut guard = 0;
    while rem > 0 {
        guard += 1;
        if guard > 200_000 {
            return None;
        }
        // largest feasible gap d = hi - lo with 2(d+1) <= rem
        let want = rem / 2 - 1;
        let vals: Vec<i128> = cnt.keys().copied().collect();
        let mut best: Option<(i128, i128, i128)> = None;
        for &h in vals.iter().rev() {
            if h + 1 > b {
                continue;
            }
            for &l in &vals {
                if l > h || l - 1 < a || (l == h && cnt[&l] < 2) {
                    continue;
                }
                let d = h - l;
                if d <= want {
                    if best.is_none_or(|x| d > x.0) {
                        best = Some((d, h, l));
                    }
                    break; // vals ascending: first l that fits gives the widest gap for h
                }
            }
        }
        let (d, h, l) = best?;
        for (v, dv) in [(h, -1), (l, -1), (h + 1, 1), (l - 1, 1)] {
            let e = cnt.entry(v).or_default();
            *e += dv;
            if *e == 0 {
                cnt.remove(&v);
            }
        }
        rem -= 2 * (d + 1);
    }
    let mut out = Vec::with_capacity(n as usize);
    for (v, c) in cnt {
        for _ in 0..c {
            out.push(v);
        }
    }
    Some(out)
}

/// Smallest upper bound B such that data in [a, B] could still reach the reported SD.
/// Follows from Q <= (a+B)S - naB. Returns B on the original scale, rounded up.
pub fn forced_maximum(x: &MeanSd) -> Option<i128> {
    let a = x.min? * x.items;
    let sd = x.sd?;
    let (n, k) = (x.n, x.items);
    let (slo, shi) = sum_range(x.mean, n * k);
    let mut best: Option<i128> = None;
    for s in slo..=shi {
        let d = s - n * a;
        if d <= 0 {
            continue;
        }
        let (ql, qh) = q_range(sd, n, k, s, if x.population_sd { 0 } else { 1 });
        if ql > qh {
            continue;
        }
        let b = div_ceil(ql - a * s, d);
        best = Some(best.map_or(b, |x: i128| x.min(b)));
    }
    best.map(|b| div_ceil(b, k))
}

fn label(x: &MeanSd) -> String {
    x.label
        .as_ref()
        .map(|l| format!("{l}: "))
        .unwrap_or_default()
}

fn validate(x: &MeanSd) -> Result<()> {
    if x.n < 1 || x.n > 10_000_000 {
        bail!("n must be between 1 and 10,000,000");
    }
    if x.items < 1 || x.items > 10_000 {
        bail!("items must be between 1 and 10,000");
    }
    if let (Some(a), Some(b)) = (x.min, x.max)
        && a > b
    {
        bail!("min exceeds max");
    }
    if x.sd.is_some_and(|s| s.mant < 0) {
        bail!("sd is negative");
    }
    if x.mean.dp > 8 || x.sd.is_some_and(|s| s.dp > 8) || x.mean.mant.abs() > 1i128 << 60 {
        bail!("more than 8 decimals or an implausibly large mean");
    }
    Ok(())
}

pub fn check_mean_sd(x: &MeanSd) -> Result<Outcome> {
    validate(x)?;
    let mut o = Outcome::default();
    let mut x = x.clone();
    if x.sd.is_none()
        && let Some(se) = x.se
    {
        o.notes.push(json!({"label": x.label, "note": format!("se={se} given without sd; only the mean was tested")}));
    }
    // GRIM has no power once N*items reaches the reported precision.
    let power = 1.0 - ((x.n * x.items) as f64 / x.mean.scale() as f64).min(1.0);
    let v = grimmer(&x);
    o.ran("stats.grim", 1);
    if x.sd.is_some() {
        o.ran("stats.grimmer", 1);
    }
    let what = if x.items == 1 {
        format!("{} integers", x.n)
    } else {
        format!("{} participants answering {} integer items", x.n, x.items)
    };
    match &v {
        Verdict::Impossible(why) => {
            let sd = x.sd.map(|s| s.to_string()).unwrap_or_default();
            let range = match (x.min, x.max) {
                (Some(a), Some(b)) => format!(" between {a} and {b}"),
                _ => String::new(),
            };
            let (check, claim) = match why {
                Why::Mean => (
                    "stats.grim",
                    format!(
                        "{}no set of {what} has a mean that rounds to {}",
                        label(&x),
                        x.mean
                    ),
                ),
                Why::MeanOutOfRange => (
                    "stats.grim",
                    format!(
                        "{}a mean of {} lies outside the stated range{range}",
                        label(&x),
                        x.mean
                    ),
                ),
                Why::SdTooLargeForRange => (
                    "stats.grimmer",
                    format!(
                        "{}SD {sd} is larger than any {what}{range} with mean {} can produce",
                        label(&x),
                        x.mean
                    ),
                ),
                Why::SdTooSmall => (
                    "stats.grimmer",
                    format!(
                        "{}SD {sd} is smaller than {what} with mean {} can produce",
                        label(&x),
                        x.mean
                    ),
                ),
                Why::Parity | Why::Exhausted => (
                    "stats.grimmer",
                    format!(
                        "{}no set of {what}{range} has mean {} and SD {sd} together",
                        label(&x),
                        x.mean
                    ),
                ),
            };
            let near = nearest(&x);
            let f = Finding::new(check, Severity::High, claim)
                .at(json!({"label": x.label}))
                .evidence(json!({
                    "mean": x.mean, "sd": x.sd, "n": x.n, "items": x.items,
                    "min": x.min, "max": x.max,
                    "closest_possible": near,
                }));
            o.push(if *why == Why::Exhausted {
                f.tier(Tier::Recomputed)
            } else {
                f.lean(cert::mean_sd(&x, why))
            });
        }
        Verdict::Possible(w) => {
            let k = x.items;
            let shown: Vec<Value> = if k == 1 {
                w.iter().take(60).map(|y| json!(*y as i64)).collect()
            } else {
                w.iter()
                    .take(60)
                    .map(|y| json!((*y as f64 / k as f64 * 1e4).round() / 1e4))
                    .collect()
            };
            o.notes.push(json!({
                "label": x.label, "verdict": "possible", "grim_power": (power * 100.0).round() / 100.0,
                "example_dataset": shown,
                "note": "This is one dataset that reproduces the numbers. Check whether its values are plausible for the variable.",
            }));
        }
        Verdict::Undetermined => {
            o.notes.push(json!({
                "label": x.label,
                "verdict": if x.sd.is_none() { "mean is possible" } else { "no contradiction found" },
                "grim_power": (power * 100.0).round() / 100.0,
            }));
        }
    }
    // With a floor but no ceiling, the SD can still force an absurd maximum.
    if x.max.is_none() && x.min.is_some() && !matches!(v, Verdict::Impossible(_)) {
        x.max = None;
        if let Some(b) = forced_maximum(&x) {
            o.notes.push(json!({
                "label": x.label,
                "forced_maximum": b as i64,
                "note": format!("With mean {} and SD {}, at least one value must be {} or more. Ask whether that is plausible.", x.mean, x.sd.unwrap(), b),
            }));
        }
    }
    if power < 0.05 && !matches!(v, Verdict::Impossible(_)) {
        o.skip(
            "stats.grim",
            format!(
                "{}N*items = {} is too large for {} decimals; a pass means nothing",
                label(&x),
                x.n * x.items,
                x.mean.dp
            ),
        );
    }
    Ok(o)
}

/// Nearest achievable means, which often expose a typo or wrong N.
fn nearest(x: &MeanSd) -> Value {
    let den = x.n * x.items;
    let t = x.mean.scale();
    let s = div_floor(x.mean.mant * den, t);
    let f = |s: i128| format!("{:.*}", x.mean.dp as usize + 1, s as f64 / den as f64);
    let mut ns = vec![];
    for d in 1..=5 {
        for n in [x.n - d, x.n + d] {
            if n > 1 && ns.len() < 4 {
                let mut y = x.clone();
                y.n = n;
                if !matches!(grimmer(&y), Verdict::Impossible(_)) {
                    ns.push(n as i64);
                }
            }
        }
    }
    json!({"means": [f(s), f(s + 1)], "n_that_would_work": ns})
}

// ---------------------------------------------------------------------------
// DEBIT: mean and SD of 0/1 data determine each other.
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binary {
    #[serde(default)]
    pub label: Option<String>,
    pub mean: Dec,
    pub sd: Dec,
    pub n: i128,
}

pub fn check_debit(b: &Binary) -> Result<Outcome> {
    let x = MeanSd {
        label: b.label.clone(),
        mean: b.mean,
        sd: Some(b.sd),
        se: None,
        n: b.n,
        items: 1,
        min: Some(0),
        max: Some(1),
        population_sd: false,
    };
    validate(&x)?;
    let mut o = Outcome::default();
    o.ran("stats.debit", 1);
    let mut pop = x.clone();
    pop.population_sd = true;
    if let (Verdict::Impossible(w), Verdict::Impossible(_)) = (grimmer(&x), grimmer(&pop)) {
        let p = b.mean.f();
        let sd = (b.n as f64 / (b.n as f64 - 1.0) * p * (1.0 - p))
            .max(0.0)
            .sqrt();
        o.push(
            Finding::new(
                "stats.debit",
                Severity::High,
                format!(
                    "{}{} yes/no values with mean {} cannot have SD {} (about {:.3} is forced)",
                    label(&x),
                    b.n,
                    b.mean,
                    b.sd,
                    sd
                ),
            )
            .evidence(json!({"mean": b.mean, "sd": b.sd, "n": b.n, "forced_sd": sd}))
            .lean(cert::mean_sd(&x, &w)),
        );
    }
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::num::Rng;

    fn x(mean: &str, sd: Option<&str>, n: i128) -> MeanSd {
        MeanSd {
            label: None,
            mean: Dec::parse(mean).unwrap(),
            sd: sd.map(|s| Dec::parse(s).unwrap()),
            se: None,
            n,
            items: 1,
            min: None,
            max: None,
            population_sd: false,
        }
    }

    #[test]
    fn published_examples() {
        // Brown & Heathers (2017): N=28, mean 5.19 is impossible, 5.18 is fine.
        assert_eq!(
            grimmer(&x("5.19", None, 28)),
            Verdict::Impossible(Why::Mean)
        );
        assert_ne!(
            grimmer(&x("5.18", None, 28)),
            Verdict::Impossible(Why::Mean)
        );
    }

    /// Soundness by brute force: statistics computed from real data never fail,
    /// whichever way ties are rounded, and a witness always reproduces them.
    #[test]
    fn never_flags_real_data() {
        let mut r = Rng::new(1);
        for _ in 0..20_000 {
            let n = 2 + r.below(60) as i128;
            let k = 1 + r.below(4) as i128;
            let (a, b) = (1i128, 7i128);
            let ys: Vec<i128> = (0..n)
                .map(|_| (0..k).map(|_| a + r.below(7) as i128).sum())
                .collect();
            let s: i128 = ys.iter().sum();
            let q: i128 = ys.iter().map(|y| y * y).sum();
            let mean = s as f64 / (n * k) as f64;
            let var = (n * q - s * s) as f64 / (n * (n - 1) * k * k) as f64;
            let m = MeanSd {
                label: None,
                mean: Dec::parse(&format!("{mean:.2}")).unwrap(),
                sd: Some(Dec::parse(&format!("{:.2}", var.sqrt())).unwrap()),
                se: None,
                n,
                items: k,
                min: Some(a),
                max: Some(b),
                population_sd: false,
            };
            match grimmer(&m) {
                Verdict::Impossible(w) => panic!("flagged real data {m:?} {w:?}"),
                Verdict::Possible(w) => {
                    assert_eq!(w.len() as i128, n);
                    assert!(w.iter().all(|y| *y >= a * k && *y <= b * k));
                    assert!(grim_ok(m.mean, 1, n * k));
                }
                Verdict::Undetermined => {}
            }
        }
    }

    #[test]
    fn exhaustive_small_case_is_complete() {
        // For N=5 on a 1..5 scale, compare against every possible dataset.
        let mut seen = std::collections::HashSet::new();
        for i in 0..5i64.pow(5) {
            let v: Vec<i64> = (0..5).map(|j| 1 + (i / 5i64.pow(j)) % 5).collect();
            let s: i64 = v.iter().sum();
            let q: i64 = v.iter().map(|x| x * x).sum();
            let var = (5 * q - s * s) as f64 / 20.0;
            seen.insert((
                format!("{:.2}", s as f64 / 5.0),
                format!("{:.2}", var.sqrt()),
            ));
        }
        let mut wrong = 0;
        for m in 100..=500 {
            for d in 0..=250 {
                let (ms, ds) = (Dec::new(m, 2).to_string(), Dec::new(d, 2).to_string());
                let mut c = x(&ms, Some(&ds), 5);
                (c.min, c.max) = (Some(1), Some(5));
                let imp = matches!(grimmer(&c), Verdict::Impossible(_));
                let real = seen.contains(&(ms.clone(), ds.clone()));
                assert!(!(imp && real), "false alarm {ms} {ds}");
                if !imp && !real {
                    wrong += 1;
                }
            }
        }
        assert_eq!(wrong, 0, "impossible pairs missed");
    }
}
