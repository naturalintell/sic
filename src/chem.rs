//! Chemistry: exact masses, elemental analyses.

use crate::finding::{Finding, Outcome, Severity};
use crate::num::Dec;
use anyhow::{Context, Result, bail};
use regex::Regex;
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::LazyLock;

/// symbol, mass of the most abundant isotope, standard atomic weight, common heavier isotope offsets
const EL: &[(&str, f64, f64, &[f64])] = &[
    ("H", 1.00782503, 1.008, &[]),
    ("D", 2.01410178, 2.014, &[]),
    ("Li", 7.01600344, 6.94, &[]),
    ("B", 11.0093054, 10.81, &[-0.9963685]),
    ("C", 12.0, 12.011, &[]),
    ("N", 14.003074, 14.007, &[]),
    ("O", 15.99491462, 15.999, &[]),
    ("F", 18.99840316, 18.998, &[]),
    ("Na", 22.98976928, 22.990, &[]),
    ("Mg", 23.9850417, 24.305, &[]),
    ("Al", 26.98153853, 26.982, &[]),
    ("Si", 27.97692653, 28.085, &[]),
    ("P", 30.973762, 30.974, &[]),
    ("S", 31.97207117, 32.06, &[]),
    ("Cl", 34.96885268, 35.45, &[1.99704992]),
    ("K", 38.96370649, 39.098, &[]),
    ("Ca", 39.96259086, 40.078, &[]),
    ("Ti", 47.94794198, 47.867, &[]),
    ("V", 50.94395704, 50.942, &[]),
    ("Cr", 51.94050623, 51.996, &[]),
    ("Mn", 54.93804391, 54.938, &[]),
    ("Fe", 55.93493633, 55.845, &[]),
    ("Co", 58.93319429, 58.933, &[]),
    ("Ni", 57.93534241, 58.693, &[1.99544334]),
    ("Cu", 62.92959772, 63.546, &[1.99819198]),
    ("Zn", 63.92914201, 65.38, &[1.99689201, 3.99570256]),
    ("Ga", 68.9255735, 69.723, &[1.99912893]),
    ("As", 74.92159457, 74.922, &[]),
    ("Se", 79.9165218, 78.971, &[-1.99921295]),
    ("Br", 78.9183376, 79.904, &[1.99795300]),
    ("Zr", 89.9046977, 91.224, &[]),
    ("Mo", 97.90540482, 95.95, &[]),
    ("Ru", 101.9043441, 101.07, &[]),
    ("Rh", 102.905498, 102.91, &[]),
    ("Pd", 105.9034804, 106.42, &[1.99841, 3.0017]),
    ("Ag", 106.9050916, 107.87, &[1.9996637]),
    ("Sn", 119.9022016, 118.71, &[-2.0005]),
    ("Te", 129.9062227, 127.60, &[]),
    ("I", 126.9044719, 126.90, &[]),
    ("Ir", 192.9629216, 192.22, &[]),
    ("Pt", 194.9647917, 195.08, &[1.0002, -0.9988]),
    ("Au", 196.9665688, 196.97, &[]),
    ("Hg", 201.9706434, 200.59, &[]),
    ("Pb", 207.9766525, 207.2, &[]),
    ("Bi", 208.9803991, 208.98, &[]),
];
const ELECTRON: f64 = 0.00054858;

fn el(s: &str) -> Option<&'static (&'static str, f64, f64, &'static [f64])> {
    EL.iter().find(|e| e.0 == s)
}

/// Parses C12H15NO2, Ca(OH)2, CuSO4·5H2O. None if any symbol is unknown.
pub fn formula(s: &str) -> Option<BTreeMap<&'static str, f64>> {
    let mut out: BTreeMap<&'static str, f64> = BTreeMap::new();
    for part in s.split(['\u{b7}', '\u{2022}', '*']) {
        let c: Vec<char> = part
            .trim()
            .chars()
            .map(|c| match c {
                '\u{2080}'..='\u{2089}' => (b'0' + (c as u32 - 0x2080) as u8) as char,
                c => c,
            })
            .filter(|c| !c.is_whitespace())
            .collect();
        let mut i = 0;
        let num = |i: &mut usize| -> f64 {
            let s = *i;
            while *i < c.len() && (c[*i].is_ascii_digit() || (c[*i] == '.' && *i > s)) {
                *i += 1;
            }
            c[s..*i].iter().collect::<String>().parse().unwrap_or(1.0)
        };
        let lead = num(&mut i);
        let mut st: Vec<BTreeMap<&'static str, f64>> = vec![BTreeMap::new()];
        while i < c.len() {
            if c[i] == '(' || c[i] == '[' {
                st.push(BTreeMap::new());
                i += 1;
            } else if c[i] == ')' || c[i] == ']' {
                i += 1;
                let k = num(&mut i);
                let g = st.pop()?;
                let t = st.last_mut()?;
                for (e, n) in g {
                    *t.entry(e).or_default() += n * k;
                }
            } else if c[i].is_ascii_uppercase() {
                let two: String = c[i..(i + 2).min(c.len())].iter().collect();
                let e = if two.len() == 2 && c[i + 1].is_ascii_lowercase() {
                    i += 2;
                    el(&two)?
                } else {
                    i += 1;
                    el(&two[..1])?
                };
                let k = num(&mut i);
                *st.last_mut()?.entry(e.0).or_default() += k;
            } else {
                return None;
            }
        }
        if st.len() != 1 {
            return None;
        }
        for (e, n) in st.pop()? {
            *out.entry(e).or_default() += n * lead;
        }
    }
    (!out.is_empty()).then_some(out)
}

pub fn mono(f: &BTreeMap<&'static str, f64>) -> f64 {
    f.iter().map(|(e, n)| el(e).unwrap().1 * n).sum()
}
pub fn weight(f: &BTreeMap<&'static str, f64>) -> f64 {
    f.iter().map(|(e, n)| el(e).unwrap().2 * n).sum()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mass {
    #[serde(default)]
    pub label: String,
    pub formula: String,
    /// e.g. "[M+Na]+". Omitted: every common reading is tried.
    #[serde(default)]
    pub adduct: Option<String>,
    pub calcd: Dec,
    #[serde(default)]
    pub found: Option<Dec>,
}

/// Every m/z the formula could reasonably be printed with.
fn readings(f: &BTreeMap<&'static str, f64>, adduct: Option<&str>) -> Vec<(String, f64)> {
    let m = mono(f);
    static AD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^\[?\s*(\d?)M\s*((?:[+\u{2212}\u{2013}-]\s*\d?[A-Z][A-Za-z0-9]*\s*)*)\]?\s*(\d?)\s*([+\u{2212}\u{2013}-])?\s*(\d?)$").unwrap()
    });
    static PIECE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"([+\u{2212}\u{2013}-])\s*(\d?)([A-Z][A-Za-z0-9]*)").unwrap());
    let mut v = vec![
        ("the formula as an ion".to_string(), m, 1.0),
        ("the formula as an anion".to_string(), m, -1.0),
    ];
    let std: &[(&str, &str, f64)] = &[
        ("[M+H]+", "H", 1.0),
        ("[M+Na]+", "Na", 1.0),
        ("[M+K]+", "K", 1.0),
        ("[M+Li]+", "Li", 1.0),
        ("[M+NH4]+", "NH4", 1.0),
        ("[M+Cl]-", "Cl", -1.0),
        ("[M+HCOO]-", "CHO2", -1.0),
    ];
    let mut known = false;
    if let Some(c) = adduct.and_then(|a| AD.captures(a.trim())) {
        let k: f64 = c[1].parse().unwrap_or(1.0);
        let z: f64 = c[3].parse().or(c[5].parse()).unwrap_or(1.0);
        let sg = if c.get(4).is_some_and(|x| x.as_str() != "+") {
            -1.0
        } else {
            1.0
        };
        let mut t = k * m;
        known = true;
        for p in PIECE.captures_iter(&c[2]) {
            let n: f64 = p[2].parse().unwrap_or(1.0);
            match formula(&p[3]) {
                Some(g) => t += if &p[1] == "+" { n } else { -n } * mono(&g),
                None => known = false,
            }
        }
        if known {
            v.push((adduct.unwrap().trim().to_string(), t / z, sg));
        }
    }
    if !known {
        for (n, g, s) in std {
            v.push((n.to_string(), m + mono(&formula(g).unwrap()), *s));
        }
        v.push(("[M-H]-".into(), m - el("H").unwrap().1, -1.0));
    }
    let mut out = vec![];
    for (n, x, s) in v {
        // some authors forget the electron; that is sloppy, not wrong
        for (e, t) in [(ELECTRON * s, ""), (0.0, ", electron mass ignored")] {
            out.push((format!("{n}{t}"), x - e));
            for (el_, _, _, iso) in f.keys().map(|k| el(k).unwrap()) {
                for d in *iso {
                    out.push((format!("{n}, other {el_} isotope{t}"), x - e + d));
                }
            }
        }
    }
    out
}

pub fn check_mass(m: &Mass) -> Result<Outcome> {
    let mut o = Outcome::default();
    o.ran("chem.exact_mass", 1);
    let f =
        formula(&m.formula).with_context(|| format!("cannot read the formula {:?}", m.formula))?;
    if m.calcd.dp < 2 {
        bail!(
            "calcd needs at least two decimals; {} looks like a nominal mass",
            m.calcd
        );
    }
    let r = readings(&f, m.adduct.as_deref());
    let (name, best) = r
        .iter()
        .min_by(|a, b| {
            (a.1 - m.calcd.f())
                .abs()
                .total_cmp(&(b.1 - m.calcd.f()).abs())
        })
        .unwrap();
    let gap = (best - m.calcd.f()).abs();
    // Conventions explain a gap only if the number then fits to its last digit.
    let tol = m.calcd.half_ulp() + if m.calcd.dp >= 4 { 0.0006 } else { 0.0012 };
    if gap <= tol {
        return Ok(o);
    }
    let agrees = m
        .found
        .is_some_and(|x| (x.f() - m.calcd.f()).abs() / m.calcd.f() < 10e-6);
    let ppm = gap / best * 1e6;
    let lab = if m.label.is_empty() {
        String::new()
    } else {
        format!("{}: ", m.label)
    };
    let sev = if gap < 0.006 {
        Severity::Low
    } else if agrees {
        Severity::High
    } else {
        Severity::Medium
    };
    o.push(
        Finding::new("chem.exact_mass", sev, format!("{lab}calculated m/z {} is wrong for {}{}: the nearest reading ({name}) gives {best:.4}{}", m.calcd, m.formula, m.adduct.as_deref().map(|a| format!(" {a}")).unwrap_or_default(), if agrees { ", yet the measured value agrees with the wrong number" } else { "" }))
            .evidence(json!({"formula": m.formula, "printed_calcd": m.calcd, "found": m.found, "recomputed": (best * 1e4).round() / 1e4, "error_ppm": ppm.round(), "reading": name})),
    );
    Ok(o)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Anal {
    #[serde(default)]
    pub label: String,
    pub formula: String,
    pub calcd: BTreeMap<String, Dec>,
    #[serde(default)]
    pub found: BTreeMap<String, Dec>,
}

pub fn check_anal(a: &Anal) -> Result<Outcome> {
    let mut o = Outcome::default();
    o.ran("chem.elemental_analysis", 1);
    let f =
        formula(&a.formula).with_context(|| format!("cannot read the formula {:?}", a.formula))?;
    let w = weight(&f);
    let mut wrong = vec![];
    let mut follow = 0;
    for (e, p) in &a.calcd {
        let Some(x) = el(e) else {
            bail!("unknown element {e}")
        };
        let real = 100.0 * f.get(x.0).copied().unwrap_or(0.0) * x.2 / w;
        if (real - p.f()).abs() > p.half_ulp() + 0.06 {
            wrong.push(json!({"element": e, "printed": p, "recomputed": (real * 100.0).round() / 100.0, "found": a.found.get(e)}));
            // measured value near the wrong figure and far from the right one
            follow += a
                .found
                .get(e)
                .is_some_and(|q| (q.f() - p.f()).abs() < 0.4 && (q.f() - real).abs() > 0.4)
                as usize;
        }
    }
    if !wrong.is_empty() {
        let lab = if a.label.is_empty() {
            String::new()
        } else {
            format!("{}: ", a.label)
        };
        let sev = if follow > 0 {
            Severity::High
        } else if wrong.iter().any(|w| {
            (w["recomputed"].as_f64().unwrap()
                - w["printed"]
                    .as_str()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0.0))
            .abs()
                > 0.4
        }) {
            Severity::Medium
        } else {
            Severity::Low
        };
        o.push(
            Finding::new(
                "chem.elemental_analysis",
                sev,
                format!(
                    "{lab}calculated {} for {} {} wrong{}",
                    wrong
                        .iter()
                        .map(|w| w["element"].as_str().unwrap())
                        .collect::<Vec<_>>()
                        .join(", "),
                    a.formula,
                    if wrong.len() == 1 { "is" } else { "are" },
                    if follow > 0 {
                        "; the measured values agree with the wrong figures"
                    } else {
                        ""
                    }
                ),
            )
            .evidence(json!({"formula": a.formula, "wrong": wrong})),
        );
    }
    Ok(o)
}

static HRMS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i:calcd|calc\.?|calculated)\.?\s*(?i:exact\s+)?(?i:mass\s+)?(?i:\[?m/z\]?\s*)?(?i:for)?:?\s*((?:[A-Z][a-z]?\s?\d*\s?){2,14})\s*[,;]?\s*[\(]?(\[\s*\d?M[^\]]{0,12}\]\s*\d?[+\u{2212}\u{2013}-]?)?[\)]?\s*(?:\d?[+\u{2212}\u{2013}-])?\s*[,;:=]?\s*[\(]?(?:(?i:m/z)\s*[:=]?\s*)?(\d{2,4}\.\d{3,5})\s*[,;.\)]*\s*(?:(?i:m/z|Da|amu)\s*)?[,;.\)]*\s*(?i:found|obsd|observed|measured)\.?\s*[:=,]?\s*(?:(?i:m/z)\s*[:=]?\s*)?(?:\[[^\]]{1,14}\]\s*[+\u{2212}\u{2013}-]?\s*)?(\d{2,4}\.\d{3,5})").unwrap()
});
/// "m/z 311.0526 [M + Na]+ (calcd for C15H12O6Na, 311.0532)"
static HRMS2: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(\d{2,4}\.\d{3,5})\s*[,;]?\s*(\[\s*\d?M[^\]]{0,12}\]\s*\d?[+\u{2212}\u{2013}-]?)?\s*[\(\[,;]?\s*(?i:calcd|calc\.?|calculated)\.?\s*(?i:for)?:?\s*((?:[A-Z][a-z]?\s?\d*\s?){2,14})\s*(?:\[[^\]]{1,14}\]\s*)?(?:\d?[+\u{2212}\u{2013}-])?\s*[,;:=]?\s*(?:(?i:m/z)\s*)?(\d{2,4}\.\d{3,5})").unwrap()
});
static ANAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i:anal)[a-z]*\.?\s*(?i:calcd|calc\.?|calculated)\.?\s*(?:\(%\)\s*)?(?i:for)?:?\s*((?:[A-Z][a-z]?\s?\d*\s?){2,14})\s*(?:\([^)]{0,20}\))?\s*[:;,(]?\s*((?:[A-Z][a-z]?\s*[,:]?\s*\d{1,2}\.\d{1,2}\s*%?\s*[;,.]?\s*){2,6})\)?[^A-Za-z]{0,4}(?i:found)\s*(?:\(%\))?\s*[:,;(]?\s*((?:[A-Z][a-z]?\s*[,:]?\s*\d{1,2}\.\d{1,2}\s*%?\s*[;,.]?\s*){2,6})").unwrap()
});
static ONE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"([A-Z][a-z]?)\s*[,:]?\s*(\d{1,2}\.\d{1,2})").unwrap());

pub fn check_text(t: &str) -> Outcome {
    let mut o = Outcome::default();
    let clean = |s: &str| s.split_whitespace().collect::<String>();
    let a = HRMS.captures_iter(t).map(|c| (c, [1, 2, 3, 4]));
    let b = HRMS2.captures_iter(t).map(|c| (c, [3, 2, 4, 1]));
    for (c, k) in a.chain(b) {
        let m = Mass {
            label: String::new(),
            formula: clean(&c[k[0]]),
            adduct: c.get(k[1]).map(|a| clean(a.as_str())),
            calcd: Dec::parse(&c[k[2]]).unwrap(),
            found: Dec::parse(&c[k[3]]),
        };
        if let Ok(mut x) = check_mass(&m) {
            x.findings
                .iter_mut()
                .for_each(|f| f.at = json!({"offset": c.get(0).unwrap().start()}));
            o.merge(x);
        }
    }
    for c in ANAL.captures_iter(t) {
        let v = |s: &str| {
            ONE.captures_iter(s)
                .filter_map(|c| Some((c[1].to_string(), Dec::parse(&c[2])?)))
                .collect::<BTreeMap<_, _>>()
        };
        let a = Anal {
            label: String::new(),
            formula: clean(&c[1]),
            calcd: v(&c[2]),
            found: v(&c[3]),
        };
        if let Ok(mut x) = check_anal(&a) {
            x.findings
                .iter_mut()
                .for_each(|f| f.at = json!({"offset": c.get(0).unwrap().start()}));
            o.merge(x);
        }
    }
    let bad = o
        .findings
        .iter()
        .filter(|f| f.severity == Severity::High)
        .count();
    if bad >= 3 {
        o.push(Finding::new(
            "chem.exact_mass",
            Severity::High,
            format!("{bad} compounds have measured values that agree with wrongly calculated ones"),
        ));
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn masses() {
        // caffeine, aspirin, glucose: textbook monoisotopic masses
        for (f, m) in [
            ("C8H10N4O2", 194.0804),
            ("C9H8O4", 180.0423),
            ("C6H12O6", 180.0634),
        ] {
            assert!((mono(&formula(f).unwrap()) - m).abs() < 1e-3, "{f}");
        }
        assert!((weight(&formula("CuSO4\u{b7}5H2O").unwrap()) - 249.68).abs() < 0.02);
        let t = "HRMS (ESI) m/z calcd for C8H10N4O2Na [M+Na]+ 217.0696, found 217.0699. HRMS (ESI): calcd for C8H11N4O2 [M + H]+ 195.0877, found 195.0880.";
        let o = check_text(t);
        assert_eq!(
            (o.ran["chem.exact_mass"], o.findings.len()),
            (2, 0),
            "{:?}",
            o.findings.iter().map(|f| &f.claim).collect::<Vec<_>>()
        );
        let o = check_text("HRMS (ESI) calcd for C8H10N4O2 [M+H]+ 197.0877, found 197.0880.");
        assert_eq!(o.findings[0].severity, Severity::High);
    }
    #[test]
    fn analyses() {
        let ok = check_text("Anal. Calcd for C9H8O4: C, 60.00; H, 4.48. Found: C, 59.87; H, 4.52.");
        assert_eq!(
            (ok.ran["chem.elemental_analysis"], ok.findings.len()),
            (1, 0)
        );
        let bad =
            check_text("Anal. Calcd for C9H8O4: C, 62.10; H, 4.48. Found: C, 62.05; H, 4.52.");
        assert_eq!(bad.findings[0].severity, Severity::High);
    }
}
