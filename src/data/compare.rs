//! Compares two datasets that are claimed to be independent.

use super::load::{Column, Sheet};
use crate::finding::{Finding, Outcome, Severity};
use crate::num::{chi2_sf, ks_sf};
use serde_json::json;
use std::collections::{BTreeMap, HashSet};

pub fn ks2(a: &mut [f64], b: &mut [f64]) -> (f64, f64) {
    a.sort_by(f64::total_cmp);
    b.sort_by(f64::total_cmp);
    let (n, m) = (a.len(), b.len());
    let (mut i, mut j, mut d) = (0, 0, 0.0f64);
    while i < n && j < m {
        let x = a[i].min(b[j]);
        while i < n && a[i] <= x {
            i += 1;
        }
        while j < m && b[j] <= x {
            j += 1;
        }
        d = d.max((i as f64 / n as f64 - j as f64 / m as f64).abs());
    }
    (d, ks_sf(d, (n * m) as f64 / (n + m) as f64))
}

/// A sheet with its measured columns and their value counts, worked out once.
pub struct Ready {
    sheet: Sheet,
    cols: Vec<(Column, Counts)>,
}
impl Ready {
    pub fn new(sheet: Sheet) -> Self {
        let cols = sheet
            .cols
            .iter()
            .filter(|c| c.numeric() && !c.is_index() && c.distinct >= 15)
            .map(|c| (c.clone(), counts(c)))
            .collect();
        Ready { sheet, cols }
    }
}

pub fn check(ra: &Ready, rb: &Ready) -> Outcome {
    let mut o = Outcome::default();
    let (a, b) = (&ra.sheet, &rb.sheet);
    // Whole records present in both files
    let shared: Vec<&Column> = ra
        .cols
        .iter()
        .map(|c| &c.0)
        .filter(|c| b.col(&c.name).is_some())
        .collect();
    if shared.len() >= 3 {
        o.ran("data.shared_records", a.rows as u64);
        let key = |s: &Sheet, r: usize| -> Option<Vec<u64>> {
            shared
                .iter()
                .map(|c| s.col(&c.name).unwrap().num[r].map(|x| x.to_bits()))
                .collect()
        };
        let set: HashSet<Vec<u64>> = (0..b.rows).filter_map(|r| key(b, r)).collect();
        let hit: Vec<usize> = (0..a.rows)
            .filter(|&r| key(a, r).is_some_and(|k| set.contains(&k)))
            .collect();
        let bits: f64 = shared
            .iter()
            .map(|c| (c.distinct as f64).log2())
            .sum::<f64>()
            * 0.5;
        if !hit.is_empty() && bits > ((a.rows * b.rows) as f64).log2() + 10.0 {
            o.push(
                Finding::new("data.shared_records", if hit.len() >= 3 { Severity::High } else { Severity::Medium }, format!("{} of {} records in {:?} also appear in {:?}", hit.len(), a.rows, a.name, b.name))
                    .at(json!({"rows_in_first": hit.iter().take(30).map(|r| r + a.first_row).collect::<Vec<_>>()}))
                    .evidence(json!({"columns_matched": shared.iter().map(|c| &c.name).collect::<Vec<_>>()})),
            );
        }
    } else {
        o.skip(
            "data.shared_records",
            "the files share fewer than 3 numeric column names",
        );
    }
    // Same distribution, spike for spike
    let mut n = 0;
    for (x, kx) in &ra.cols {
        for (y, ky) in &rb.cols {
            if x.n_num.min(y.n_num) < 200 {
                continue;
            }
            n += 1;
            if let Some(m) = same_shape(x, y, kx, ky) {
                let (sev, how) = match &m.filled {
                    Some((c, v, k)) => (
                        Severity::High,
                        format!(
                            ", but only after the {k} missing answers of {c:?} are filled in with {v}"
                        ),
                    ),
                    None => (
                        if m.ne > 3000.0 {
                            Severity::High
                        } else {
                            Severity::Medium
                        },
                        String::new(),
                    ),
                };
                o.push(
                    Finding::new("data.distribution_clone", sev, format!("{:?} in {:?} and {:?} in {:?} have the same distribution down to its spikes (n = {} and {}, chi2({}) = {:.1}, p = {:.2}){how}", x.name, a.name, y.name, b.name, x.n_num, y.n_num, m.df, m.chi2, m.p))
                        .at(json!({"columns": [x.name, y.name]}))
                        .evidence(json!({"chi2": m.chi2, "df": m.df, "p": m.p, "largest_spike": m.top, "p_without_filling": m.raw_p, "smallest_difference_that_would_show": m.visible})),
                );
            }
        }
    }
    o.ran("data.distribution_clone", n);
    o
}

struct Match {
    chi2: f64,
    df: usize,
    p: f64,
    ne: f64,
    top: f64,
    filled: Option<(String, f64, usize)>,
    raw_p: Option<f64>,
    /// Total variation distance that this sample size would reliably expose.
    visible: f64,
}

type Counts = BTreeMap<i64, f64>;
fn counts(c: &Column) -> Counts {
    let mut m = Counts::new();
    for v in c.values() {
        *m.entry((v * 1e4).round() as i64).or_default() += 1.0;
    }
    m
}
/// Two-sample chi-square on the number of answers at each value; rare values are pooled.
fn homogeneity(a: &Counts, b: &Counts) -> Option<(f64, usize, f64)> {
    let (na, nb): (f64, f64) = (a.values().sum(), b.values().sum());
    let (mut chi, mut cells, mut rest) = (0.0, 0usize, (0.0, 0.0));
    let mut add = |x: f64, y: f64| {
        let t = x + y;
        let (ea, eb) = (t * na / (na + nb), t * nb / (na + nb));
        chi += (x - ea).powi(2) / ea + (y - eb).powi(2) / eb;
        cells += 1;
    };
    let keys: std::collections::BTreeSet<i64> = a.keys().chain(b.keys()).copied().collect();
    for k in keys {
        let (x, y) = (
            a.get(&k).copied().unwrap_or(0.0),
            b.get(&k).copied().unwrap_or(0.0),
        );
        if (x + y) * na.min(nb) / (na + nb) >= 5.0 {
            add(x, y);
        } else {
            rest = (rest.0 + x, rest.1 + y);
        }
    }
    if rest.0 + rest.1 > 0.0 {
        add(rest.0, rest.1);
    }
    (cells >= 12).then(|| (chi, cells - 1, chi2_sf(chi, (cells - 1) as f64)))
}

fn same_shape(x: &Column, y: &Column, a: &Counts, b: &Counts) -> Option<Match> {
    let spiky = |m: &Counts, n: usize| {
        let (top, at) = m
            .iter()
            .map(|(k, v)| (*v / n as f64, *k))
            .fold((0.0, 0), |p, q| if q.0 > p.0 { q } else { p });
        // zeros and near-constant columns look alike everywhere
        top > 5.0 / m.len() as f64 && top > 0.03 && top < 0.5 && at != 0
    };
    if !spiky(a, x.n_num) || !spiky(b, y.n_num) {
        return None;
    }
    let spike = |m: &Counts| {
        m.iter()
            .map(|(k, v)| (*v, *k))
            .fold((0.0, 0), |p, q| if q.0 > p.0 { q } else { p })
    };
    let raw = homogeneity(a, b)?;
    let build = |a: &Counts, b: &Counts, r: (f64, usize, f64), filled, raw_p| {
        let (na, nb): (f64, f64) = (a.values().sum(), b.values().sum());
        let ne = na * nb / (na + nb);
        let top = spike(a).0 / na;
        // spikes make the shape distinctive; a smooth curve is shared by many datasets
        let spiky = top > 5.0 / a.len() as f64 && top > 0.03 && top < 0.5;
        (r.2 > 0.05 && ne >= 500.0 && spiky).then(|| Match {
            chi2: r.0,
            df: r.1,
            p: r.2,
            ne,
            top,
            filled,
            raw_p,
            visible: ((2.0 * r.1 as f64).sqrt() * 2.5 / ne).sqrt() / 2.0,
        })
    };
    if let Some(m) = build(a, b, raw, None, None) {
        return Some(m);
    }
    // Someone may have filled missing answers with the most common value before copying.
    for (c, m, first) in [(x, a, true), (y, b, false)] {
        let miss = c.raw.len() - c.n_num;
        if miss * 50 < c.raw.len() || raw.2 > 0.001 {
            continue;
        }
        let v = spike(m).1;
        let mut f = m.clone();
        *f.entry(v).or_default() += miss as f64;
        let (p, q) = if first { (&f, b) } else { (a, &f) };
        if let Some(r) = homogeneity(p, q)
            && let Some(m) = build(
                p,
                q,
                r,
                Some((c.name.clone(), v as f64 / 1e4, miss)),
                Some(raw.2),
            )
        {
            return Some(m);
        }
    }
    None
}
