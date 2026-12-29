//! Fabrication traces inside a dataset.
//!
//! Coincidence is measured in bits. A value held by a fraction f of rows carries
//! -log2 f bits, so matching on it by chance is worth that much surprise. A copy is
//! reported only when the total surprise far exceeds the number of places we looked.

use super::load::{Column, Sheet, is_missing};
use crate::finding::{Finding, Outcome, Severity};
use crate::num::{binom_sf, chi2_sf, ks_sf, norm_sf};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

/// Surprise of two independent draws coinciding at each value. Counting repeats alone
/// caps a finely resolved measurement at log2 n, so for columns with many distinct
/// values the local density times the resolution is used, limited by how often values
/// in the column really do collide (which exposes hidden lattices such as thirds).
fn match_bits(c: &Column) -> Vec<f64> {
    let base = bits(c);
    let mut v: Vec<(f64, usize)> = c
        .num
        .iter()
        .enumerate()
        .filter_map(|(i, x)| x.map(|x| (x, i)))
        .collect();
    let n = v.len();
    if n < 30 || c.distinct * 2 < n || c.dp > 9 {
        return base;
    }
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    let scale = 10f64.powi(c.dp as i32);
    let step = v
        .iter()
        .fold(0u64, |g, x| gcd(g, (x.0 * scale).round().abs() as u64))
        .max(1) as f64
        / scale;
    let mut collide = 0u64;
    let mut i = 0;
    while i < n {
        let j = (i..n).take_while(|&j| v[j].0 == v[i].0).last().unwrap() + 1;
        collide += ((j - i) * (j - i - 1) / 2) as u64;
        i = j;
    }
    let cap = ((n * (n - 1) / 2) as f64 / (collide + 1) as f64).log2();
    let mut out = base;
    let k = (n / 20).clamp(5, 50);
    for i in 0..n {
        let (lo, hi) = (i.saturating_sub(k), (i + k).min(n - 1));
        let width = v[hi].0 - v[lo].0;
        if width > 0.0 {
            let p = (hi - lo) as f64 / n as f64 * step / width;
            out[v[i].1] = out[v[i].1].max((-p.min(1.0).log2()).min(cap));
        }
    }
    out
}
fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// Extra bits of surprise demanded beyond the look-elsewhere correction.
const MARGIN: f64 = 25.0;

fn bits(c: &Column) -> Vec<f64> {
    let mut f: HashMap<&str, u32> = HashMap::new();
    for v in &c.raw {
        *f.entry(v.trim()).or_default() += 1;
    }
    let n = c.raw.len() as f64;
    c.raw
        .iter()
        .map(|v| {
            if is_missing(v) {
                0.0
            } else {
                (n / f[v.trim()] as f64).log2()
            }
        })
        .collect()
}

fn names_json(s: &Sheet, v: &[usize]) -> Value {
    json!(
        v.iter()
            .take(6)
            .map(|&r| row_name(s, r))
            .collect::<Vec<_>>()
    )
}

/// Line numbers in the file, as a spreadsheet shows them: the header is line 1.
fn rows_json(s: &Sheet, v: &[usize]) -> Value {
    json!(
        v.iter()
            .take(30)
            .map(|r| r + s.first_row)
            .collect::<Vec<_>>()
    )
}

pub fn check_sheet(s: &Sheet) -> Outcome {
    let mut o = Outcome::default();
    if s.rows < 10 || s.cols.is_empty() {
        o.skip(
            "data.*",
            format!("sheet {:?} has {} rows; need at least 10", s.name, s.rows),
        );
        return o;
    }
    duplicate_rows(s, &mut o);
    repeated_blocks(s, &mut o);
    sort_anomaly(s, &mut o);
    heaping_vanishes(s, &mut o);
    uniform_generator(s, &mut o);
    decimal_repeats(s, &mut o);
    gene_dates(s, &mut o);
    for f in &mut o.findings {
        if !s.name.is_empty()
            && let Some(m) = f.at.as_object_mut()
        {
            m.insert("sheet".into(), json!(s.name));
        }
    }
    o
}

/// Identical records that measured data should not repeat.
fn duplicate_rows(s: &Sheet, o: &mut Outcome) {
    // A record is only distinctive if several measured columns match by coincidence.
    let use_cols: Vec<&Column> = s
        .cols
        .iter()
        .filter(|c| c.numeric() && !c.is_index() && c.distinct >= 5)
        .collect();
    if use_cols.len() < 3 {
        o.skip(
            "data.duplicate_rows",
            "fewer than 3 measured numeric columns",
        );
        return;
    }
    o.ran("data.duplicate_rows", s.rows as u64);
    // Ignore columns that are functions of an earlier column: they add no surprise.
    let mut kept: Vec<&Column> = vec![];
    for c in use_cols {
        let dep = kept.iter().any(|k| {
            let mut m: HashMap<&str, &str> = HashMap::new();
            let (mut rep, mut same) = (0, 0);
            for (a, b) in k.raw.iter().zip(&c.raw) {
                if let Some(p) = m.insert(a.trim(), b.trim()) {
                    rep += 1;
                    if p == b.trim() {
                        same += 1;
                    }
                }
            }
            rep >= 10 && same * 10 >= rep * 9
        });
        if !dep {
            kept.push(c);
        }
    }
    if kept.len() < 3 {
        return;
    }
    let b: Vec<Vec<f64>> = kept.iter().map(|c| match_bits(c)).collect();
    let mut groups: HashMap<Vec<&str>, Vec<usize>> = HashMap::new();
    for r in 0..s.rows {
        groups
            .entry(kept.iter().map(|c| c.raw[r].trim()).collect())
            .or_default()
            .push(r);
    }
    let look = 2.0 * (s.rows as f64).log2();
    // Halve all but the most informative column to allow for correlation.
    let weight = |r: usize| {
        let mut x: Vec<f64> = b.iter().map(|c| c[r]).collect();
        x.sort_by(|a, b| b.total_cmp(a));
        (
            x[0] + 0.5 * x[1..].iter().sum::<f64>(),
            x.iter().filter(|x| **x > 0.0).count(),
        )
    };
    let mut twins: Vec<Vec<usize>> = groups.into_values().filter(|v| v.len() > 1).collect();
    twins.sort(); // hash order differs from run to run, the report must not
    // Neighbouring rows that repeat at one distance were copied together: add up their surprise.
    let mut pairs: std::collections::BTreeMap<(usize, usize), f64> = Default::default(); // (distance, first row)
    for v in twins.iter().filter(|v| v.len() <= 4) {
        for (i, a) in v.iter().enumerate() {
            for c in &v[i + 1..] {
                pairs.insert((c - a, *a), weight(*a).0);
            }
        }
    }
    let mut together: std::collections::HashSet<usize> = Default::default();
    let mut top_run = 0.0f64;
    for (&(d, a), _) in &pairs {
        if a > 0 && pairs.contains_key(&(d, a - 1)) {
            continue;
        }
        let run: Vec<f64> = (a..).map_while(|r| pairs.get(&(d, r)).copied()).collect();
        let bits: f64 = run.iter().sum();
        if run.len() >= 2 && run.len() <= d && bits > look + MARGIN {
            together.extend(a..a + run.len());
            top_run = top_run.max(bits);
        }
    }
    let mut dup: Vec<(f64, Vec<usize>)> = twins
        .into_iter()
        .filter_map(|v| {
            let (t, n) = weight(v[0]);
            (v.iter().any(|r| together.contains(r)) || (t > look + MARGIN * 0.4 && n >= 3))
                .then_some((t, v))
        })
        .collect();
    if dup.is_empty() {
        return;
    }
    dup.sort_by(|a, b| b.0.total_cmp(&a.0));
    let extra: usize = dup.iter().map(|d| d.1.len() - 1).sum();
    let frac = extra as f64 / s.rows as f64;
    // Whole-file duplication is an export quirk, a handful of copies is the odd case.
    let sev = if frac > 0.3 {
        Severity::Low
    } else if top_run > 80.0 && frac < 0.1 {
        Severity::High
    } else if extra >= 3 || top_run > 0.0 {
        Severity::Medium
    } else {
        Severity::Low
    };
    o.push(
        Finding::new("data.duplicate_rows", sev, format!("{extra} row(s) repeat another row exactly across {} measured columns", kept.len()))
            .at(json!({"rows": dup.iter().take(10).map(|d| rows_json(s, &d.1)).collect::<Vec<_>>(), "row_names": dup.iter().take(3).map(|d| names_json(s, &d.1)).collect::<Vec<_>>()}))
            .evidence(json!({"columns": kept.iter().map(|c| &c.name).collect::<Vec<_>>(), "fraction_of_rows": frac, "most_surprising_bits": dup[0].0})),
    );
}

/// What the file itself calls a row: the first text cell, or else the first cell.
fn row_name(s: &Sheet, r: usize) -> String {
    let cell = |c: &Column| {
        c.raw
            .get(r)
            .map(|v| v.trim().to_string())
            .unwrap_or_default()
    };
    let id = s
        .cols
        .iter()
        .find(|c| c.n_num == 0 && c.distinct * 10 >= s.rows * 9);
    let c = id.or(s.cols.first());
    c.map(|c| format!("{} {}", c.name, cell(c)))
        .unwrap_or_default()
}

/// Runs of values that recur elsewhere in the same column, or in another column.
/// Columns that describe the layout of a study repeat by design.
static DESIGN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"(?i)^(?:.*[_. ])?(?:id|plot|plat|gen|genotype|entry|seq|num|number|no|start|end|time|day|date|week|month|year|hour|visit|block|row|col|column|rep|stratum|subject|patient|family|station|district|x|y|lat|long?|age|dose|conc|population|pop)(?:[_. ].*)?$|(?:id|ID|SEQ|DY|num|_number)$|(?i)lag").unwrap()
});

fn repeated_blocks(s: &Sheet, o: &mut Outcome) {
    let cols: Vec<usize> = (0..s.cols.len())
        .filter(|&i| {
            let c = &s.cols[i];
            c.numeric()
                && !c.is_index()
                && c.distinct >= 12
                && c.distinct * 12 >= c.n_num
                && !DESIGN.is_match(&c.name)
        })
        .take(400)
        .collect();
    o.ran("data.repeated_block", cols.len() as u64);
    if cols.is_empty() {
        return;
    }
    let n = s.rows;
    let bs: Vec<Vec<f64>> = cols.iter().map(|&i| match_bits(&s.cols[i])).collect();
    let look = 2.0 * ((n * cols.len()) as f64).log2();
    const L: usize = 4;
    // Index every run of L consecutive numeric values.
    let mut idx: HashMap<Vec<u64>, Vec<(u32, u32)>> = HashMap::new();
    for (ci, &i) in cols.iter().enumerate() {
        let v = &s.cols[i].num;
        for r in 0..n.saturating_sub(L - 1) {
            let w: Option<Vec<u64>> = v[r..r + L].iter().map(|x| x.map(|x| x.to_bits())).collect();
            let Some(w) = w else { continue };
            if w.windows(2).filter(|p| p[0] == p[1]).count() >= 2 {
                continue;
            }
            idx.entry(w).or_default().push((ci as u32, r as u32));
        }
    }
    struct Hit {
        a: (usize, usize),
        b: (usize, usize),
        len: usize,
        bits: f64,
    }
    let mut hits: Vec<Hit> = vec![];
    // Windows in file order, so that every copied segment is found once and in the same order each time.
    let mut runs: Vec<&Vec<(u32, u32)>> = idx.values().collect();
    runs.sort();
    // (column, column, distance) -> last segment looked at, to skip the other windows inside it
    let mut last: HashMap<(u32, u32, i64), (usize, usize)> = HashMap::new();
    let mut found = std::collections::HashSet::new();
    for v in runs {
        if v.len() < 2 || v.len() > 40 {
            continue; // a pattern that recurs everywhere is a design variable
        }
        for (k, &(ca, ra)) in v.iter().enumerate() {
            for &(cb, rb) in &v[k + 1..] {
                let ((ca, ra), (cb, rb)) = if (ca, ra) <= (cb, rb) {
                    ((ca, ra), (cb, rb))
                } else {
                    ((cb, rb), (ca, ra))
                };
                if ca != cb && ra == rb {
                    continue; // same rows, two columns: derived or mirrored column
                }
                let key = (ca, cb, rb as i64 - ra as i64);
                if last
                    .get(&key)
                    .is_some_and(|e| (e.0..e.1).contains(&(ra as usize)))
                {
                    continue;
                }
                let (x, y) = (
                    &s.cols[cols[ca as usize]].num,
                    &s.cols[cols[cb as usize]].num,
                );
                let (mut i, mut j) = (ra as usize, rb as usize);
                while i > 0 && j > 0 && x[i - 1].is_some() && x[i - 1] == y[j - 1] {
                    i -= 1;
                    j -= 1;
                }
                let mut len = 0;
                while i + len < n && j + len < n && x[i + len].is_some() && x[i + len] == y[j + len]
                {
                    len += 1;
                }
                last.insert(key, (i, i + len));
                if !found.insert((ca, cb, i, j)) {
                    continue;
                }
                let seg = &x[i..i + len];
                // arithmetic progressions and monotone runs are schedules, not data
                let d: Vec<f64> = seg
                    .windows(2)
                    .map(|w| w[1].unwrap() - w[0].unwrap())
                    .collect();
                let mono = d.iter().all(|x| *x >= 0.0) || d.iter().all(|x| *x <= 0.0);
                if mono {
                    continue;
                }
                // count each distinct value once: repeats inside a run are cheap
                let mut seen = std::collections::HashSet::new();
                let b: f64 = (0..len)
                    .filter(|k| seen.insert(seg[*k].unwrap().to_bits()))
                    .map(|k| bs[ca as usize][i + k].min(bs[cb as usize][j + k]))
                    .sum();
                if b > look + MARGIN {
                    hits.push(Hit {
                        a: (cols[ca as usize], i),
                        b: (cols[cb as usize], j),
                        len,
                        bits: b,
                    });
                }
            }
        }
    }
    if hits.is_empty() {
        return;
    }
    // A column repeating with one fixed period is a balanced design or stacked panel.
    let mut periods: HashMap<(usize, usize, usize), usize> = HashMap::new();
    for h in &hits {
        *periods
            .entry((h.a.0, h.b.0, h.b.1.abs_diff(h.a.1)))
            .or_default() += h.len;
    }
    hits.retain(|h| {
        let covered = periods[&(h.a.0, h.b.0, h.b.1.abs_diff(h.a.1))];
        let lag = h.b.1.abs_diff(h.a.1);
        !(h.a.0 == h.b.0 && lag > 0 && covered * 10 >= (n - lag) * 8)
    });
    // One column that is another shifted by a few rows is a lagged variable.
    let mut lags: HashMap<(usize, usize), bool> = HashMap::new();
    hits.retain(|h| {
        h.a.0 == h.b.0
            || !*lags.entry((h.a.0, h.b.0)).or_insert_with(|| {
                let (x, y) = (&s.cols[h.a.0].num, &s.cols[h.b.0].num);
                let lag = h.b.1 as i64 - h.a.1 as i64;
                let m = (0..n as i64)
                    .filter(|i| {
                        x[*i as usize].is_some()
                            && (0..n as i64).contains(&(i + lag))
                            && x[*i as usize] == y[(i + lag) as usize]
                    })
                    .count();
                m * 2 > n
            })
    });
    hits.sort_by(|a, b| b.bits.total_cmp(&a.bits).then((a.a, a.b).cmp(&(b.a, b.b))));
    let name = |i: usize| &s.cols[i].name;
    // Columns that repeat over the same rows are one copied block, not several.
    let mut groups: Vec<Vec<&Hit>> = vec![];
    for h in &hits {
        let lag = |h: &Hit| h.b.1 as i64 - h.a.1 as i64;
        let same = h.a.0 == h.b.0;
        match groups.iter_mut().find(|g| {
            let l = g[0];
            same && l.a.0 == l.b.0
                && lag(l) == lag(h)
                && h.a.1 < l.a.1 + l.len
                && l.a.1 < h.a.1 + h.len
        }) {
            Some(g) => g.push(h),
            None => groups.push(vec![h]),
        }
    }
    let total = groups.len();
    for g in groups.iter().take(5) {
        let h = g[0];
        let same = h.a.0 == h.b.0;
        let severe = g
            .iter()
            .any(|h| s.cols[h.a.0].dp >= 1 && (h.bits > 80.0 || h.len >= 8));
        let also: Vec<&String> = g[1..].iter().map(|h| name(h.a.0)).collect();
        let ex: Vec<f64> = s.cols[h.a.0].num[h.a.1..h.a.1 + h.len.min(8)]
            .iter()
            .flatten()
            .copied()
            .collect();
        o.push(
            Finding::new(
                "data.repeated_block",
                if severe { Severity::High } else { Severity::Medium },
                format!(
                    "{} consecutive values in {:?}{}, file rows {}-{}, reappear in {} file rows {}-{}",
                    h.len,
                    name(h.a.0),
                    if also.is_empty() { String::new() } else { format!(" and {} more column(s)", also.len()) },
                    h.a.1 + s.first_row,
                    h.a.1 + h.len - 1 + s.first_row,
                    if same { "the same column at".to_string() } else { format!("{:?} at", name(h.b.0)) },
                    h.b.1 + s.first_row,
                    h.b.1 + h.len - 1 + s.first_row
                ),
            )
            .at(json!({"columns": [name(h.a.0), name(h.b.0)], "rows": [h.a.1 + s.first_row, h.b.1 + s.first_row], "length": h.len, "row_names": [row_name(s, h.a.1), row_name(s, h.b.1)]}))
            .evidence(json!({"also_repeated": also, "first_values": ex, "surprise_bits": h.bits.round(), "bits_expected_by_chance": look.round(), "repeated_blocks_total": total})),
        );
    }
}

fn lis_outliers(v: &[f64]) -> Vec<usize> {
    // Longest non-decreasing subsequence; everything outside it is out of place.
    let mut tails: Vec<usize> = vec![];
    let mut prev = vec![usize::MAX; v.len()];
    for i in 0..v.len() {
        let p = tails.partition_point(|&t| v[t] <= v[i]);
        if p > 0 {
            prev[i] = tails[p - 1];
        }
        if p == tails.len() {
            tails.push(i);
        } else {
            tails[p] = i;
        }
    }
    let mut keep = vec![false; v.len()];
    let mut k = tails.last().copied().unwrap_or(usize::MAX);
    while k != usize::MAX {
        keep[k] = true;
        k = prev[k];
    }
    (0..v.len()).filter(|&i| !keep[i]).collect()
}

/// Rows out of place in a file that is otherwise sorted (Data Colada 109, 111).
/// Column in which the displaced rows push their own block away from the others, beyond the block's normal rows.
fn displaced_effect(
    s: &Sheet,
    ranges: &[std::ops::Range<usize>],
    out: &[usize],
    sort: &str,
) -> Option<(String, f64)> {
    let bad: std::collections::HashSet<usize> = out.iter().copied().collect();
    let cols: Vec<&Column> = s
        .cols
        .iter()
        .filter(|c| c.name != sort && c.n_num == s.rows && c.distinct >= 5 && !c.is_index())
        .collect();
    let mut best: Option<(String, f64)> = None;
    for c in &cols {
        let v: Vec<f64> = c.num.iter().map(|x| x.unwrap()).collect();
        let mean = |it: &mut dyn Iterator<Item = usize>| {
            let (mut a, mut n) = (0.0, 0.0);
            for i in it {
                a += v[i];
                n += 1.0;
            }
            if n > 0.0 { a / n } else { f64::NAN }
        };
        let (mut z, mut k) = (0.0, 0.0);
        for r in ranges {
            let own = mean(&mut r.clone().filter(|i| !bad.contains(i)));
            let rest = mean(&mut (0..s.rows).filter(|i| !r.contains(i) && !bad.contains(i)));
            let (mut ss, mut n) = (0.0, 0.0);
            for i in r.clone().filter(|i| !bad.contains(i)) {
                ss += (v[i] - own).powi(2);
                n += 1.0;
            }
            let sd = (ss / (n - 1.0f64).max(1.0)).sqrt();
            if sd <= 0.0 || !own.is_finite() || !rest.is_finite() {
                continue;
            }
            for &i in out.iter().filter(|i| r.contains(i)) {
                z += (v[i] - own) / sd * (own - rest).signum();
                k += 1.0;
            }
        }
        let z = if k > 0.0 { z / f64::sqrt(k) } else { 0.0 };
        if norm_sf(z) * (cols.len() as f64) < 1e-3 && best.as_ref().is_none_or(|b| z > b.1) {
            best = Some((c.name.clone(), z));
        }
    }
    best
}

fn sort_anomaly(s: &Sheet, o: &mut Outcome) {
    if s.rows < 20 {
        return;
    }
    o.ran("data.sort_anomaly", s.cols.len() as u64);
    // Encode every column as sortable numbers; text sorts by first appearance.
    let enc: Vec<Option<Vec<f64>>> = s
        .cols
        .iter()
        .map(|c| {
            if c.n_num == s.rows {
                return Some(c.num.iter().map(|x| x.unwrap()).collect());
            }
            if c.distinct <= 12 && c.raw.iter().all(|v| !v.trim().is_empty()) {
                let mut m: HashMap<&str, f64> = HashMap::new();
                return Some(
                    c.raw
                        .iter()
                        .map(|v| {
                            let k = m.len() as f64;
                            *m.entry(v.trim()).or_insert(k)
                        })
                        .collect(),
                );
            }
            None
        })
        .collect();
    let group: Vec<(String, Vec<std::ops::Range<usize>>)> = {
        let mut g = vec![(String::new(), vec![0..s.rows])];
        for (c, e) in s.cols.iter().zip(&enc) {
            let Some(e) = e else { continue };
            if c.distinct < 2 || c.distinct > 12 {
                continue;
            }
            let mut r = vec![];
            let mut st = 0;
            for i in 1..=s.rows {
                if i == s.rows || e[i] != e[st] {
                    r.push(st..i);
                    st = i;
                }
            }
            // contiguous blocks, one per level: the file is sorted by this column first
            if r.len() == c.distinct && r.iter().all(|x| x.len() >= 8) {
                g.push((c.name.clone(), r));
            }
        }
        g
    };
    let mut best: Option<(usize, Finding)> = None;
    for (gname, ranges) in &group {
        for (c, e) in s.cols.iter().zip(&enc) {
            let Some(e) = e else { continue };
            if &c.name == gname || c.distinct < 8 || c.n_num != s.rows {
                continue;
            }
            for dir in [1.0, -1.0] {
                let mut out = vec![];
                let mut ok = true;
                let mut runs_distinct = 0;
                for r in ranges {
                    let v: Vec<f64> = e[r.clone()].iter().map(|x| x * dir).collect();
                    let bad = lis_outliers(&v);
                    let mut u = v.clone();
                    u.sort_by(f64::total_cmp);
                    u.dedup();
                    runs_distinct = runs_distinct.max(u.len());
                    if bad.len() * 100 > v.len() * 35 {
                        ok = false;
                        break;
                    }
                    out.extend(bad.into_iter().map(|i| i + r.start));
                }
                // At least one block must be long and perfectly ordered or nearly so.
                if !ok || out.is_empty() || runs_distinct < 6 || out.len() * 100 > s.rows * 12 {
                    continue;
                }
                let clean = ranges
                    .iter()
                    .filter(|r| !out.iter().any(|i| r.contains(i)))
                    .count();
                let grouped = clean > 0 && ranges.len() > 1;
                // Do the displaced rows carry the result? That is what an edited group label looks like.
                let effect = if ranges.len() > 1 {
                    displaced_effect(s, ranges, &out, &c.name)
                } else {
                    None
                };
                let sev = if effect.is_some() {
                    Severity::High
                } else if grouped {
                    Severity::Medium
                } else {
                    Severity::Low
                };
                let f = Finding::new(
                    "data.sort_anomaly",
                    sev,
                    format!(
                        "the file is sorted by {}{:?} except for {} row(s) that sit out of order",
                        if gname.is_empty() { String::new() } else { format!("{gname:?}, then ") },
                        c.name,
                        out.len()
                    ),
                )
                .at(json!({"rows": rows_json(s, &out), "row_names": names_json(s, &out), "column": c.name}))
                .evidence(json!({
                    "out_of_order": out.iter().take(20).map(|&i| json!({"row": i + s.first_row, "value": e[i], "between": [i.checked_sub(1).map(|k| e[k]), e.get(i + 1)]})).collect::<Vec<_>>(),
                    "sorted_within": gname, "perfectly_sorted_blocks": clean, "blocks": ranges.len(),
                    "displaced_rows_drive": effect.map(|(k, z)| json!({"column": k, "z": (z * 10.0).round() / 10.0})),
                }));
                if best.as_ref().is_none_or(|b| out.len() < b.0) {
                    best = Some((out.len(), f));
                }
            }
        }
    }
    if let Some((_, f)) = best {
        o.push(f);
    }
}

fn share_multiple(v: &[f64], m: f64) -> f64 {
    v.iter().filter(|x| (**x / m).round() * m == **x).count() as f64 / v.len() as f64
}

/// People round; random-number generators do not. Two columns that should have been
/// reported the same way but only one shows rounding (Data Colada 98, LaCour 2015).
fn favourite(v: &[f64]) -> (f64, f64) {
    let mut m: HashMap<u64, usize> = HashMap::new();
    for x in v {
        *m.entry(x.to_bits()).or_default() += 1;
    }
    m.into_iter()
        .map(|(k, n)| (n, f64::from_bits(k)))
        .max_by(|a, b| a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)))
        .map_or((0.0, 0.0), |(n, x)| (x, n as f64 / v.len() as f64))
}

fn heaping_vanishes(s: &Sheet, o: &mut Outcome) {
    let c: Vec<(&Column, Vec<f64>)> = s
        .cols
        .iter()
        .filter(|c| c.numeric() && !c.is_index() && c.dp == 0)
        .map(|c| (c, c.values()))
        .filter(|(_, v)| v.len() >= 200)
        .collect();
    let mut pairs = 0;
    let mut out = vec![];
    let mut lost = vec![];
    for (i, (a, va)) in c.iter().enumerate() {
        for (b, vb) in &c[i + 1..] {
            if !comparable(&a.name, &b.name) {
                continue;
            }
            let (ma, mb) = (median(va), median(vb));
            if ma <= 0.0 || mb <= 0.0 || !(0.33..3.0).contains(&(ma / mb)) {
                continue;
            }
            pairs += 1;
            // One favourite answer (50 on a 0-100 scale) that all but disappears in the matching column
            let (fa, na) = favourite(va);
            let (fb, nb) = favourite(vb);
            let at =
                |v: &[f64], x: f64| v.iter().filter(|y| **y == x).count() as f64 / v.len() as f64;
            for (x, share, other, h, l) in [(fa, na, vb, a, b), (fb, nb, va, b, a)] {
                let left = at(other, x);
                if share > 0.1
                    && x % 10.0 == 0.0
                    && x != 0.0
                    && a.distinct >= 30
                    && b.distinct >= 30
                    && left < share / 5.0
                    && (share - left) * (other.len() as f64).sqrt() > 4.0
                {
                    lost.push((h.name.clone(), l.name.clone(), x, share, left));
                }
            }
            for m in [10.0, 50.0, 100.0, 1000.0] {
                if ma < m * 1.0 || a.distinct < 30 || b.distinct < 30 {
                    continue;
                }
                let (sa, sb) = (share_multiple(va, m), share_multiple(vb, m));
                let (hi, lo, hc, lc, nl) = if sa > sb {
                    (sa, sb, a, b, vb.len())
                } else {
                    (sb, sa, b, a, va.len())
                };
                let null = 1.0 / m;
                // heaped column clearly above chance; the other indistinguishable from chance
                let z_lo = (lo - null).abs() / (null * (1.0 - null) / nl as f64).sqrt();
                let z_gap = (hi - lo)
                    / ((hi * (1.0 - hi) / va.len() as f64) + (lo * (1.0 - lo) / vb.len() as f64))
                        .sqrt()
                        .max(1e-9);
                if hi > 1.6 * null && z_gap > 8.0 && (z_lo < 3.5 || lo < 1.3 * null) {
                    out.push((z_gap, m, hi, lo, hc.name.clone(), lc.name.clone()));
                    break;
                }
            }
        }
    }
    o.ran("data.heaping_vanishes", pairs);
    if let Some((h, l, x, share, left)) = lost.first() {
        o.push(
            Finding::new("data.heaping_vanishes", Severity::High, format!("{:.1}% of answers in {h:?} are exactly {x}, but only {:.1}% in the matching column {l:?}: people keep giving round answers, added random noise does not", share * 100.0, left * 100.0))
                .at(json!({"columns": lost.iter().take(10).map(|k| [&k.0, &k.1]).collect::<Vec<_>>()}))
                .evidence(json!({"value": x, "share": share, "share_in_matching_column": left, "column_pairs": lost.len()})),
        );
    }
    out.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (z, m, hi, lo, h, l) in out.into_iter().take(3) {
        o.push(
            Finding::new("data.heaping_vanishes", if z > 15.0 { Severity::High } else { Severity::Medium }, format!("{h:?} is rounded to multiples of {m} in {:.1}% of rows, but the matching column {l:?} only {:.1}% of the time, as a random generator would give", hi * 100.0, lo * 100.0))
                .at(json!({"columns": [h, l]}))
                .evidence(json!({"multiple": m, "rounded_share": hi, "unrounded_share": lo, "expected_without_rounding": 1.0 / m, "z": z})),
        );
    }
}

fn median(v: &[f64]) -> f64 {
    let mut x = v.to_vec();
    x.sort_by(f64::total_cmp);
    x[x.len() / 2]
}

/// Same variable at two times: names equal once digits and before/after words go.
fn comparable(a: &str, b: &str) -> bool {
    let norm = |s: &str| {
        let l = s.to_lowercase();
        let mut t: String = l
            .chars()
            .map(|c| if c.is_alphabetic() { c } else { ' ' })
            .collect();
        for w in [
            "baseline", "update", "updated", "previous", "prev", "pre", "post", "before", "after",
            "wave", "time", "first", "second", "followup", "follow", "up", "t", "w",
        ] {
            t = t
                .split_whitespace()
                .filter(|x| *x != w)
                .collect::<Vec<_>>()
                .join(" ");
        }
        t
    };
    a != b && norm(a) == norm(b) && !(norm(a).is_empty() && a.trim() == b.trim())
}

/// A measured quantity, or a before/after change, that is flat with hard edges.
fn uniform_generator(s: &Sheet, o: &mut Outcome) {
    let c: Vec<&Column> = s
        .cols
        .iter()
        .filter(|c| c.numeric() && !c.is_index() && c.n_num >= 300 && c.distinct >= 100)
        .collect();
    let mut series: Vec<(String, Vec<f64>)> = vec![];
    for x in &c {
        let l = x.name.to_lowercase();
        if [
            "id", "index", "seed", "rand", "key", "code", "row", "zip", "number", "no",
        ]
        .iter()
        .any(|k| {
            l == *k
                || l.ends_with(&format!("_{k}"))
                || l.ends_with(&format!(".{k}"))
                || l.starts_with("id")
        }) || [
            "subject", "child", "obs", "col", "plot", "block", "lat", "lon", "station", "patient",
            "school",
        ]
        .iter()
        .any(|k| l.starts_with(k))
        {
            continue;
        }
        // values that run in file order are a grid or an identifier
        let v = x.values();
        if v.windows(2).filter(|w| w[1] >= w[0]).count() * 10 > v.len() * 8 {
            continue;
        }
        // unique integers covering their whole range are identifiers
        if x.dp == 0 && x.distinct == x.n_num {
            continue;
        }
        series.push((x.name.clone(), x.values()));
    }
    for (i, a) in c.iter().enumerate() {
        for b in &c[i + 1..] {
            if comparable(&a.name, &b.name) {
                let d: Vec<f64> = a
                    .num
                    .iter()
                    .zip(&b.num)
                    .filter_map(|(x, y)| Some(y.as_ref()? - x.as_ref()?))
                    .collect();
                if d.len() >= 300 {
                    series.push((format!("{} minus {}", b.name, a.name), d));
                }
            }
        }
    }
    o.ran("data.uniform_generator", series.len() as u64);
    for (name, mut v) in series {
        v.sort_by(f64::total_cmp);
        let (lo, hi) = (v[0], v[v.len() - 1]);
        let n = v.len() as f64;
        if hi <= lo {
            continue;
        }
        let mut d: f64 = 0.0;
        for (i, x) in v.iter().enumerate() {
            let f = (x - lo) / (hi - lo);
            d = d
                .max((f - i as f64 / n).abs())
                .max(((i + 1) as f64 / n - f).abs());
        }
        let p = ks_sf(d, n);
        let mut u = v.clone();
        u.dedup();
        if p > 0.05 && u.len() as f64 > 0.3 * n.min(hi - lo + 1.0) {
            let round =
                |x: f64| x == 0.0 || (x / 10f64.powf(x.abs().log10().floor())).fract().abs() < 1e-3;
            o.push(
                Finding::new("data.uniform_generator", Severity::Medium, format!("{name:?} is evenly spread from {lo} to {hi} with hard edges (n = {n}); natural measurements bunch up"))
                    .at(json!({"series": name}))
                    .evidence(json!({"n": n, "min": lo, "max": hi, "ks_distance_from_uniform": d, "ks_p": p, "edges_are_round_numbers": round(lo.round()) && round((hi / 10.0).round() * 10.0)})),
            );
        }
    }
}

/// Same digits after the decimal point, different digits before it: a value was
/// copied and its leading digits edited.
fn decimal_repeats(s: &Sheet, o: &mut Outcome) {
    let c: Vec<&Column> = s
        .cols
        .iter()
        .filter(|c| c.numeric() && !c.is_index() && c.dp >= 1 && c.distinct >= 10)
        .take(120)
        .collect();
    let mut pairs = 0u64;
    let mut hits = vec![];
    for (i, a) in c.iter().enumerate() {
        for b in &c[i + 1..] {
            if a.dp != b.dp || a.dp > 6 {
                continue;
            }
            let t = 10f64.powi(a.dp as i32);
            let xs: Vec<(i64, i64)> = a
                .num
                .iter()
                .zip(&b.num)
                .filter_map(|(x, y)| {
                    Some((
                        (x.as_ref()? * t).round() as i64,
                        (y.as_ref()? * t).round() as i64,
                    ))
                })
                .collect();
            if xs.len() < 15 {
                continue;
            }
            let m = t as i64;
            // Replicate rows count once, and decimals shared by many rows (.0, .5) say nothing.
            let mut once = std::collections::HashSet::new();
            let xs: Vec<(i64, i64)> = xs.into_iter().filter(|p| once.insert(*p)).collect();
            let common = |f: &dyn Fn(&(i64, i64)) -> i64| {
                let mut h = HashMap::<i64, usize>::new();
                for p in &xs {
                    *h.entry(f(p).rem_euclid(m)).or_default() += 1;
                }
                h.retain(|_, n| *n * 100 > xs.len() * if m > 10 { 6 } else { 25 });
                h
            };
            let (ca, cb) = (common(&|p| p.0), common(&|p| p.1));
            let xs: Vec<(i64, i64)> = xs
                .into_iter()
                .filter(|p| {
                    !ca.contains_key(&p.0.rem_euclid(m)) && !cb.contains_key(&p.1.rem_euclid(m))
                })
                .collect();
            if xs.len() < 15 {
                continue;
            }
            pairs += 1;
            // chance rate from the actual decimal distributions, not 1/10^dp
            let (mut fa, mut fb) = (BTreeMap::<i64, f64>::new(), BTreeMap::<i64, f64>::new());
            for (x, y) in &xs {
                *fa.entry(x.rem_euclid(m)).or_default() += 1.0;
                *fb.entry(y.rem_euclid(m)).or_default() += 1.0;
            }
            let n = xs.len() as f64;
            let p0: f64 = fa
                .iter()
                .map(|(k, v)| v / n * fb.get(k).unwrap_or(&0.0) / n)
                .sum();
            let same: Vec<usize> = xs
                .iter()
                .enumerate()
                .filter(|(_, (x, y))| x != y && x.rem_euclid(m) == y.rem_euclid(m))
                .map(|(i, _)| i)
                .collect();
            let p = binom_sf(same.len() as u64, xs.len() as u64, p0.max(1.0 / t));
            // A constant offset is a derived column, not edited digits.
            let mut diffs: Vec<i64> = same.iter().map(|&i| xs[i].1 - xs[i].0).collect();
            diffs.sort();
            diffs.dedup();
            if same.len() >= 5 && diffs.len() >= 3 && diffs.len() * 5 >= same.len().min(50) {
                hits.push((p, a.name.clone(), b.name.clone(), same, n, p0));
            }
        }
    }
    o.ran("data.decimal_repeats", pairs);
    hits.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (p, a, b, same, n, p0) in hits
        .into_iter()
        .filter(|h| h.0 * (pairs as f64) < 1e-6)
        .take(3)
    {
        o.push(
            Finding::new("data.decimal_repeats", if p < 1e-12 { Severity::High } else { Severity::Medium }, format!("{} of {n} rows have the same decimals in {a:?} and {b:?} but different whole numbers", same.len()))
                .at(json!({"columns": [a, b], "rows": rows_json(s, &same)}))
                .evidence(json!({"matches": same.len(), "expected": p0 * n, "p": p})),
        );
    }
}

/// Excel turning SEPT2 into 2-Sep. An integrity problem for the data, not misconduct.
fn gene_dates(s: &Sheet, o: &mut Outcome) {
    use regex::Regex;
    use std::sync::LazyLock;
    static D: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^\s*(?:\d{1,2}-(?:Mar|Sep|Sept|Dec|Oct|Feb|Apr)|(?:Mar|Sep|Sept|Dec|Oct)-\d{1,2})\s*$").unwrap()
    });
    static G: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Z][A-Z0-9-]{1,9}\d?$").unwrap());
    for c in &s.cols {
        let dates: Vec<usize> = c
            .raw
            .iter()
            .enumerate()
            .filter(|(_, v)| D.is_match(v))
            .map(|(i, _)| i)
            .collect();
        let genes = c.raw.iter().filter(|v| G.is_match(v.trim())).count();
        if !dates.is_empty() && genes >= 20 && genes > dates.len() * 5 {
            o.push(Finding::new("data.gene_dates", Severity::Low, format!("{} gene symbol(s) in {:?} were converted to dates by a spreadsheet", dates.len(), c.name)).at(json!({"rows": rows_json(s, &dates)})).evidence(json!({"examples": dates.iter().take(5).map(|&i| &c.raw[i]).collect::<Vec<_>>()})));
        }
    }
    o.ran("data.gene_dates", s.cols.len() as u64);
}

// ---------------------------------------------------------------------------
// Digit tests: run on request, because honest data fails them all the time.
// ---------------------------------------------------------------------------

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Digits {
    pub values: Vec<String>,
    /// `terminal` or `benford`.
    pub test: String,
}

pub fn check_digits(d: &Digits) -> anyhow::Result<Outcome> {
    let mut o = Outcome::default();
    let digits: Vec<String> = d
        .values
        .iter()
        .map(|v| v.chars().filter(|c| c.is_ascii_digit()).collect::<String>())
        .collect();
    let (name, exp, idx): (&str, Vec<f64>, Vec<usize>) = match d.test.as_str() {
        "terminal" => (
            "last digits are not evenly spread",
            vec![0.1; 10],
            digits
                .iter()
                .filter(|s| s.len() >= 3)
                .filter_map(|s| s.bytes().last())
                .map(|b| (b - b'0') as usize)
                .collect(),
        ),
        "benford" => {
            let e = (1..=9).map(|k| (1.0 + 1.0 / k as f64).log10()).collect();
            (
                "leading digits depart from Benford's law",
                e,
                digits
                    .iter()
                    .filter_map(|s| s.trim_start_matches('0').bytes().next())
                    .map(|b| (b - b'1') as usize)
                    .collect(),
            )
        }
        t => anyhow::bail!("test must be terminal or benford, not {t:?}"),
    };
    if idx.len() < 100 {
        anyhow::bail!(
            "need at least 100 usable values (3+ digits each for terminal), got {}",
            idx.len()
        );
    }
    o.ran("data.digits", idx.len() as u64);
    let n = idx.len() as f64;
    let mut c = vec![0u32; exp.len()];
    for i in idx {
        c[i] += 1;
    }
    let x2: f64 = c
        .iter()
        .zip(&exp)
        .map(|(o, e)| (*o as f64 - e * n).powi(2) / (e * n))
        .sum();
    let p = chi2_sf(x2, exp.len() as f64 - 1.0);
    let ev = json!({"counts": c, "chi2": x2, "p": p, "n": n});
    if p < 1e-4 {
        o.push(
            Finding::new(
                "data.digits",
                Severity::Low,
                format!("{name} (n = {n}, p = {p:.1e})"),
            )
            .evidence(ev),
        );
    } else {
        o.notes.push(json!({"digits": ev, "note": "unremarkable"}));
    }
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::num::Rng;

    fn sheet(names: &[&str], cols: Vec<Vec<String>>) -> Sheet {
        let rows = cols[0].len();
        Sheet {
            name: "t".into(),
            cols: names
                .iter()
                .zip(cols)
                .map(|(n, c)| Column::new(n.to_string(), c))
                .collect(),
            rows,
            first_row: 2,
        }
    }
    fn noise(r: &mut Rng, n: usize, m: f64, s: f64) -> Vec<String> {
        (0..n)
            .map(|_| format!("{:.2}", m + s * r.normal()))
            .collect()
    }
    fn ids(o: &Outcome) -> Vec<&str> {
        o.findings.iter().map(|f| f.check.as_str()).collect()
    }

    #[test]
    fn clean_noise_is_quiet() {
        let mut r = Rng::new(5);
        for _ in 0..20 {
            let s = sheet(
                &["a", "b", "c", "d"],
                (0..4)
                    .map(|i| noise(&mut r, 200, 50.0 + i as f64, 9.0))
                    .collect(),
            );
            assert!(
                check_sheet(&s).findings.is_empty(),
                "{:?}",
                check_sheet(&s).findings
            );
        }
    }
    #[test]
    fn two_blocks_at_one_distance_are_both_found() {
        let mut r = Rng::new(9);
        let mut c: Vec<Vec<String>> = (0..3).map(|_| noise(&mut r, 200, 50.0, 9.0)).collect();
        for k in 0..8 {
            c[0][100 + k] = c[0][10 + k].clone();
            c[1][100 + k] = c[1][10 + k].clone();
            c[0][150 + k] = c[0][60 + k].clone();
        }
        let o = check_sheet(&sheet(&["a", "b", "c"], c));
        let f: Vec<_> = o
            .findings
            .iter()
            .filter(|f| f.check == "data.repeated_block")
            .collect();
        assert_eq!(f.len(), 2, "{f:?}");
        // the block copied in two columns is one finding that names both
        assert!(
            f.iter()
                .any(|f| f.evidence["also_repeated"].as_array().unwrap().len() == 1)
        );
    }
    #[test]
    fn copied_block_and_rows() {
        let mut r = Rng::new(6);
        let mut c: Vec<Vec<String>> = (0..4).map(|_| noise(&mut r, 120, 50.0, 9.0)).collect();
        for k in 0..6 {
            c[1][80 + k] = c[1][10 + k].clone();
        }
        assert!(
            ids(&check_sheet(&sheet(&["a", "b", "c", "d"], c.clone())))
                .contains(&"data.repeated_block")
        );
        for row in [5, 9, 13] {
            for col in c.iter_mut() {
                col[row + 50] = col[row].clone();
            }
        }
        assert!(
            ids(&check_sheet(&sheet(&["a", "b", "c", "d"], c))).contains(&"data.duplicate_rows")
        );
    }
    #[test]
    fn edited_rows_break_the_sort() {
        // Data Colada 111: sorted by group, then by the outcome, with edited rows.
        let mut r = Rng::new(7);
        let mut g0: Vec<i64> = (0..60).map(|_| 1 + r.below(12) as i64).collect();
        let mut g1: Vec<i64> = (0..60).map(|_| 1 + r.below(12) as i64).collect();
        g0.sort();
        g1.sort();
        let s = |a: &[i64], b: &[i64]| {
            sheet(
                &["cheated", "uses", "x"],
                vec![
                    (0..120).map(|i| (i / 60).to_string()).collect(),
                    a.iter().chain(b).map(|x| x.to_string()).collect(),
                    noise(&mut Rng::new(1), 120, 5.0, 1.0),
                ],
            )
        };
        assert!(check_sheet(&s(&g0, &g1)).findings.is_empty());
        for i in [5, 12, 20, 33] {
            g1[i] = 13;
        }
        let o = check_sheet(&s(&g0, &g1));
        assert_eq!(ids(&o), ["data.sort_anomaly"]);
        assert_eq!(o.findings[0].severity, Severity::Medium);
        // the same edit, now with the displaced rows pushing the outcome apart
        let mut t = s(&g0, &g1);
        let mut x = t.cols[2].raw.clone();
        for (i, v) in x.iter_mut().enumerate() {
            let y: f64 = v.parse::<f64>().unwrap()
                + if i >= 60 { 0.3 } else { 0.0 }
                + if [65, 72, 80, 93].contains(&i) {
                    4.0
                } else {
                    0.0
                };
            *v = format!("{y:.2}");
        }
        t.cols[2] = Column::new("x".into(), x);
        let o = check_sheet(&t);
        assert_eq!(
            o.findings
                .iter()
                .find(|f| f.check == "data.sort_anomaly")
                .unwrap()
                .severity,
            Severity::High
        );
    }
}
