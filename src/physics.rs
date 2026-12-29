//! Physical limits, device figures of merit, and dimensional analysis.

use crate::finding::{Finding, Outcome, Severity};
use crate::num::Dec;
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Solar {
    #[serde(default)]
    pub label: String,
    pub voc_v: Dec,
    pub jsc_ma_cm2: Dec,
    /// percent, or a fraction below 1
    pub ff: Dec,
    pub pce_pct: Dec,
    #[serde(default)]
    pub bandgap_ev: Option<Dec>,
    /// Irradiance, 100 mW/cm2 unless stated
    #[serde(default)]
    pub power_mw_cm2: Option<Dec>,
}

pub fn solar(s: &Solar) -> Outcome {
    let mut o = Outcome::default();
    o.ran("phys.solar_cell", 1);
    let lab = if s.label.is_empty() {
        String::new()
    } else {
        format!("{}: ", s.label)
    };
    let k = if s.ff.f() <= 1.0 { 100.0 } else { 1.0 };
    let pin = s.power_mw_cm2.map_or(100.0, |p| p.f());
    let v = |x: &Dec| [x.lo().max(0.0), x.hi()];
    let (a, b, c) = (v(&s.voc_v), v(&s.jsc_ma_cm2), v(&s.ff));
    let lo = a[0] * b[0] * c[0] * k / pin;
    let hi = a[1] * b[1] * c[1] * k / pin;
    let mid = s.voc_v.f() * s.jsc_ma_cm2.f() * s.ff.f() * k / pin;
    let p = &s.pce_pct;
    let ev = json!({"voc_v": s.voc_v, "jsc_ma_cm2": s.jsc_ma_cm2, "ff": s.ff, "pce_pct": p, "recomputed_pct": (mid * 100.0).round() / 100.0});
    let rel = (p.f() - mid).abs() / mid.max(1e-9);
    if (p.lo() > hi || p.hi() < lo) && rel > 0.01 {
        let sev = if rel > 0.05 {
            Severity::High
        } else {
            Severity::Low
        };
        o.push(
            Finding::new(
                "phys.solar_cell",
                sev,
                format!("{lab}Voc x Jsc x FF gives {mid:.2}%, not {p}%"),
            )
            .evidence(ev.clone()),
        );
    }
    if let Some(g) = &s.bandgap_ev
        && s.voc_v.lo() > g.f()
    {
        o.push(
            Finding::new(
                "phys.solar_cell",
                Severity::High,
                format!(
                    "{lab}Voc {} V exceeds the band gap {g} eV of a single junction",
                    s.voc_v
                ),
            )
            .evidence(ev),
        );
    }
    o
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Thermo {
    #[serde(default)]
    pub label: String,
    pub seebeck_uv_k: Dec,
    pub conductivity_s_cm: Dec,
    pub thermal_w_mk: Dec,
    pub temperature_k: Dec,
    pub zt: Dec,
}
pub fn thermo(t: &Thermo) -> Outcome {
    let mut o = Outcome::default();
    o.ran("phys.thermoelectric", 1);
    let z = |s: f64, c: f64, k: f64, tt: f64| (s * 1e-6).powi(2) * c * 100.0 / k * tt;
    let s = t.seebeck_uv_k.f().abs();
    let h = t.seebeck_uv_k.half_ulp();
    let lo = z(
        (s - h).max(0.0),
        t.conductivity_s_cm.lo().max(0.0),
        t.thermal_w_mk.hi(),
        t.temperature_k.lo(),
    );
    let hi = z(
        s + h,
        t.conductivity_s_cm.hi(),
        t.thermal_w_mk.lo().max(1e-9),
        t.temperature_k.hi(),
    );
    let mid = z(
        s,
        t.conductivity_s_cm.f(),
        t.thermal_w_mk.f(),
        t.temperature_k.f(),
    );
    let rel = (t.zt.f() - mid).abs() / mid.max(1e-9);
    if (t.zt.lo() > hi || t.zt.hi() < lo) && rel > 0.02 {
        let lab = if t.label.is_empty() {
            String::new()
        } else {
            format!("{}: ", t.label)
        };
        o.push(
            Finding::new(
                "phys.thermoelectric",
                if rel > 0.1 {
                    Severity::High
                } else {
                    Severity::Low
                },
                format!("{lab}S^2 sigma T / kappa gives zT = {mid:.2}, not {}", t.zt),
            )
            .evidence(json!({"recomputed": mid, "range_from_rounding": [lo, hi]})),
        );
    }
    o
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limit {
    #[serde(default)]
    pub label: String,
    /// carnot | heat_pump | betz | single_junction_pv | battery_capacity | percent_of_whole
    pub kind: String,
    /// Percentages with their sign: "72%"
    pub value: serde_json::Value,
    #[serde(default)]
    pub t_hot_k: Option<f64>,
    #[serde(default)]
    pub t_cold_k: Option<f64>,
    #[serde(default)]
    pub formula: Option<String>,
    #[serde(default)]
    pub electrons: Option<f64>,
}
pub fn limit(l: &Limit) -> Result<Outcome> {
    let mut o = Outcome::default();
    o.ran("phys.limit", 1);
    let temps = || -> Result<(f64, f64)> {
        let (h, c) = (
            l.t_hot_k.context("needs t_hot_k")?,
            l.t_cold_k.context("needs t_cold_k")?,
        );
        if !(h > c && c > 0.0) {
            bail!("temperatures are in kelvin and t_hot_k must exceed t_cold_k");
        }
        Ok((h, c))
    };
    let (max, what) = match l.kind.as_str() {
        "carnot" => {
            let (h, c) = temps()?;
            (
                100.0 * (1.0 - c / h),
                "percent, Carnot limit for a heat engine".to_string(),
            )
        }
        "heat_pump" => {
            let (h, c) = temps()?;
            (
                h / (h - c),
                "coefficient of performance, Carnot limit for heating".to_string(),
            )
        }
        "betz" => (
            59.26,
            "percent, Betz limit for a rotor in free flow".to_string(),
        ),
        "single_junction_pv" => (
            33.8,
            "percent, Shockley-Queisser limit for one junction under one sun".to_string(),
        ),
        "battery_capacity" => {
            let f = l
                .formula
                .as_deref()
                .context("needs formula, e.g. \"LiFePO4\"")?;
            let w =
                crate::chem::weight(&crate::chem::formula(f).context("cannot read the formula")?);
            let n = l.electrons.context("needs electrons per formula unit")?;
            (
                26801.5 * n / w,
                format!("mAh/g, Faraday's law for {n} electron(s) per {f}"),
            )
        }
        "percent_of_whole" => (
            100.0,
            "percent (yield, recovery, Faradaic or quantum efficiency without multiplication)"
                .to_string(),
        ),
        k => bail!(
            "unknown kind {k}. Use carnot, heat_pump, betz, single_junction_pv, battery_capacity or percent_of_whole"
        ),
    };
    let raw = l
        .value
        .as_str()
        .map(String::from)
        .unwrap_or_else(|| l.value.to_string());
    let value = Dec::parse(&raw).with_context(|| format!("value {raw:?} is not a number"))?;
    if what.starts_with("percent") && !raw.contains('%') && value.f() <= 1.0 {
        bail!(
            "value {raw:?} could be a fraction or a percentage: write \"{}%\" or \"{raw}%\"",
            value.f() * 100.0
        );
    }
    if value.lo() > max {
        let over = value.f() / max - 1.0;
        let lab = if l.label.is_empty() {
            String::new()
        } else {
            format!("{}: ", l.label)
        };
        o.push(
            Finding::new("phys.limit", if over > 0.02 { Severity::High } else { Severity::Low }, format!("{lab}{raw} exceeds {max:.4} ({what})"))
                .evidence(json!({"value": raw, "limit": max, "excess_percent": (over * 1000.0).round() / 10.0})),
        );
    }
    Ok(o)
}

// ---------------------------------------------------------------- dimensions
type Dim = [f64; 7];
const D0: Dim = [0.0; 7];
//                          m    kg   s    A    K    mol  cd
fn unit(s: &str) -> Option<Dim> {
    Some(match s {
        "1" | "rad" | "sr" | "%" | "deg" | "" => D0,
        "m" | "L_" => [1., 0., 0., 0., 0., 0., 0.],
        "g" => [0., 1., 0., 0., 0., 0., 0.],
        "s" | "min" | "h" | "day" | "yr" => [0., 0., 1., 0., 0., 0., 0.],
        "A" => [0., 0., 0., 1., 0., 0., 0.],
        "K" | "degC" => [0., 0., 0., 0., 1., 0., 0.],
        "mol" => [0., 0., 0., 0., 0., 1., 0.],
        "cd" | "lm" => [0., 0., 0., 0., 0., 0., 1.],
        "N" => [1., 1., -2., 0., 0., 0., 0.],
        "J" | "eV" | "Wh" | "cal" => [2., 1., -2., 0., 0., 0., 0.],
        "W" => [2., 1., -3., 0., 0., 0., 0.],
        "Pa" | "bar" | "atm" | "Torr" => [-1., 1., -2., 0., 0., 0., 0.],
        "Hz" | "Bq" => [0., 0., -1., 0., 0., 0., 0.],
        "C" => [0., 0., 1., 1., 0., 0., 0.],
        "V" => [2., 1., -3., -1., 0., 0., 0.],
        "ohm" | "Ohm" | "\u{3a9}" | "\u{2126}" => [2., 1., -3., -2., 0., 0., 0.],
        "S" => [-2., -1., 3., 2., 0., 0., 0.],
        "F" => [-2., -1., 4., 2., 0., 0., 0.],
        "T" => [0., 1., -2., -1., 0., 0., 0.],
        "Wb" => [2., 1., -2., -1., 0., 0., 0.],
        "H" => [2., 1., -2., -2., 0., 0., 0.],
        "L" | "l" => [3., 0., 0., 0., 0., 0., 0.],
        "M" => [-3., 0., 0., 0., 0., 1., 0.],
        "Gy" | "Sv" => [2., 0., -2., 0., 0., 0., 0.],
        "lx" => [-2., 0., 0., 0., 0., 0., 1.],
        _ => return None,
    })
}
fn unit_prefixed(s: &str) -> Option<Dim> {
    unit(s).or_else(|| {
        [
            "da", "k", "M", "G", "T", "P", "h", "d", "c", "m", "u", "\u{b5}", "\u{3bc}", "n", "p",
            "f", "a",
        ]
        .iter()
        .find_map(|p| s.strip_prefix(p).filter(|r| !r.is_empty()).and_then(unit))
    })
}

/// A tiny expression reader shared by units ("kg*m/s^2") and equations ("E = m*c^2").
struct Ex<'a> {
    t: Vec<String>,
    i: usize,
    sym: &'a dyn Fn(&str) -> Result<Dim>,
}
fn lex(s: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let c: Vec<char> = s
        .replace("**", "^")
        .replace(['\u{b7}', '\u{d7}', '\u{22c5}'], "*")
        .replace(['\u{2212}', '\u{2013}'], "-")
        .chars()
        .collect();
    let mut i = 0;
    while i < c.len() {
        let s = i;
        if c[i].is_whitespace() {
            i += 1;
            continue;
        }
        if c[i].is_ascii_digit() || c[i] == '.' {
            while i < c.len()
                && (c[i].is_ascii_digit()
                    || c[i] == '.'
                    || (matches!(c[i], 'e' | 'E')
                        && c.get(i + 1)
                            .is_some_and(|x| x.is_ascii_digit() || matches!(x, '-' | '+'))))
            {
                i += if matches!(c[i], 'e' | 'E') { 2 } else { 1 };
            }
        } else if c[i].is_alphabetic() || c[i] == '_' || c[i] == '%' {
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_' || c[i] == '%') {
                i += 1;
            }
        } else {
            i += 1;
        }
        out.push(c[s..i].iter().collect());
    }
    out
}
fn same(a: &Dim, b: &Dim) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9)
}
fn show(d: &Dim) -> String {
    let v: Vec<String> = ["m", "kg", "s", "A", "K", "mol", "cd"]
        .iter()
        .zip(d)
        .filter(|x| x.1.abs() > 1e-9)
        .map(|(u, p)| {
            if *p == 1.0 {
                u.to_string()
            } else {
                format!("{u}^{p}")
            }
        })
        .collect();
    if v.is_empty() {
        "dimensionless".into()
    } else {
        v.join(" ")
    }
}
impl Ex<'_> {
    fn peek(&self) -> &str {
        self.t.get(self.i).map(|s| s.as_str()).unwrap_or("")
    }
    fn sum(&mut self) -> Result<Dim> {
        if matches!(self.peek(), "-" | "+") {
            self.i += 1;
        }
        let a = self.prod()?;
        while matches!(self.peek(), "+" | "-") {
            let s = self.i;
            self.i += 1;
            let b = self.prod()?;
            if !same(&a, &b) {
                bail!(
                    "DIM the terms around '{}' (token {s}) have different dimensions: {} and {}",
                    self.t[s],
                    show(&a),
                    show(&b)
                );
            }
        }
        Ok(a)
    }
    fn prod(&mut self) -> Result<Dim> {
        let mut a = self.pow()?;
        loop {
            match self.peek() {
                "*" => {
                    self.i += 1;
                    let b = self.pow()?;
                    a.iter_mut().zip(b).for_each(|(x, y)| *x += y);
                }
                "/" => {
                    self.i += 1;
                    let b = self.pow()?;
                    a.iter_mut().zip(b).for_each(|(x, y)| *x -= y);
                }
                // juxtaposition
                t if !t.is_empty() && (t == "(" || t.chars().next().unwrap().is_alphanumeric()) => {
                    let b = self.pow()?;
                    a.iter_mut().zip(b).for_each(|(x, y)| *x += y);
                }
                _ => return Ok(a),
            }
        }
    }
    fn pow(&mut self) -> Result<Dim> {
        let mut a = self.atom()?;
        // "s-1" and "cm2" as written in unit strings are handled by the caller
        if self.peek() == "^" {
            self.i += 1;
            let par = self.peek() == "(";
            if par {
                self.i += 1;
            }
            let mut sg = 1.0;
            while matches!(self.peek(), "-" | "+") {
                if self.peek() == "-" {
                    sg = -sg;
                }
                self.i += 1;
            }
            let mut e: f64 = match self.peek().parse() {
                Ok(x) => x,
                Err(_) if same(&a, &D0) => {
                    // dimensionless base: any dimensionless exponent will do
                    let d = if par { self.sum()? } else { self.atom()? };
                    if !same(&d, &D0) {
                        bail!("DIM an exponent has dimensions {}", show(&d));
                    }
                    if par {
                        self.i += 1;
                    }
                    return Ok(a);
                }
                Err(_) => bail!("the exponent of a quantity with units must be a number"),
            };
            self.i += 1;
            if par {
                if self.peek() == "/" {
                    self.i += 1;
                    e /= self.peek().parse::<f64>()?;
                    self.i += 1;
                }
                if self.peek() != ")" {
                    bail!("cannot read this exponent");
                }
                self.i += 1;
            }
            a.iter_mut().for_each(|x| *x *= sg * e);
        }
        Ok(a)
    }
    fn atom(&mut self) -> Result<Dim> {
        let t = self.peek().to_string();
        self.i += 1;
        if t == "(" {
            let a = self.sum()?;
            if self.peek() != ")" {
                bail!("missing )");
            }
            self.i += 1;
            return Ok(a);
        }
        if t.parse::<f64>().is_ok() || matches!(t.as_str(), "pi" | "\u{3c0}") {
            return Ok(D0);
        }
        if self.peek() == "("
            && matches!(
                t.as_str(),
                "sqrt"
                    | "exp"
                    | "ln"
                    | "log"
                    | "log10"
                    | "sin"
                    | "cos"
                    | "tan"
                    | "tanh"
                    | "sinh"
                    | "cosh"
                    | "abs"
            )
        {
            self.i += 1;
            let mut a = self.sum()?;
            if self.peek() != ")" {
                bail!("missing )");
            }
            self.i += 1;
            return match t.as_str() {
                "sqrt" => {
                    a.iter_mut().for_each(|x| *x /= 2.0);
                    Ok(a)
                }
                "abs" => Ok(a),
                _ if same(&a, &D0) => Ok(D0),
                _ => bail!("DIM the argument of {t} has dimensions {}", show(&a)),
            };
        }
        if t.is_empty() {
            bail!("the expression ends too early");
        }
        (self.sym)(&t)
    }
}

pub fn unit_dim(s: &str) -> Result<Dim> {
    // "m s-1", "mA cm-2", "W/m2"
    let mut out = String::new();
    let c: Vec<char> = s.replace(['\u{2212}', '\u{2013}'], "-").chars().collect();
    for i in 0..c.len() {
        let after = i > 0 && c[i - 1].is_alphabetic();
        if after
            && (c[i].is_ascii_digit()
                || (c[i] == '-' && c.get(i + 1).is_some_and(|x| x.is_ascii_digit())))
        {
            out.push('^');
        }
        out.push(c[i]);
    }
    let f = |u: &str| unit_prefixed(u).with_context(|| format!("unknown unit {u:?}"));
    let mut e = Ex {
        t: lex(&out),
        i: 0,
        sym: &f,
    };
    if e.t.is_empty() {
        return Ok(D0);
    }
    let d = e.sum()?;
    if e.i < e.t.len() {
        bail!("cannot read the unit {s:?}");
    }
    Ok(d)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Equation {
    #[serde(default)]
    pub label: String,
    /// "E = m*c^2"
    pub equation: String,
    /// Unit of every symbol; "1" for dimensionless ones
    pub units: BTreeMap<String, String>,
}
pub fn dimensions(q: &Equation) -> Result<Outcome> {
    let mut o = Outcome::default();
    o.ran("phys.dimensions", 1);
    let mut u: BTreeMap<&str, Dim> = BTreeMap::new();
    for (k, v) in &q.units {
        u.insert(k, unit_dim(v).with_context(|| format!("unit of {k}"))?);
    }
    let f = |s: &str| {
        u.get(s)
            .copied()
            .with_context(|| format!("no unit given for {s:?}"))
    };
    let side = |s: &str| -> Result<Dim> {
        let mut e = Ex {
            t: lex(s),
            i: 0,
            sym: &f,
        };
        let d = e.sum()?;
        if e.i < e.t.len() {
            bail!("cannot read {:?}", e.t[e.i..].join(" "));
        }
        Ok(d)
    };
    let parts: Vec<&str> = q.equation.split('=').collect();
    if parts.len() < 2 {
        bail!("write the equation as \"left = right\"");
    }
    let lab = if q.label.is_empty() {
        String::new()
    } else {
        format!("{}: ", q.label)
    };
    let mut first: Option<Dim> = None;
    for p in parts {
        match side(p) {
            Ok(d) => {
                if let Some(a) = first
                    && !same(&a, &d)
                {
                    o.push(
                        Finding::new(
                            "phys.dimensions",
                            Severity::High,
                            format!(
                                "{lab}the two sides of {:?} have different dimensions: {} and {}",
                                q.equation,
                                show(&a),
                                show(&d)
                            ),
                        )
                        .evidence(json!({"left": show(&a), "right": show(&d)})),
                    );
                    break;
                }
                first.get_or_insert(d);
            }
            Err(e) if e.to_string().starts_with("DIM ") => {
                o.push(Finding::new(
                    "phys.dimensions",
                    Severity::High,
                    format!("{lab}in {:?}, {}", q.equation, &e.to_string()[4..]),
                ));
                break;
            }
            Err(e) => return Err(e),
        }
    }
    Ok(o)
}

/// Solar-cell tables: any table with Voc, Jsc, FF and PCE columns.
pub fn solar_table(t: &crate::stats::tables::Table) -> Outcome {
    let mut o = Outcome::default();
    let h = t.header_rows.min(3);
    if h == 0 || t.cells.len() <= h {
        return o;
    }
    let w = t.cells.iter().map(|r| r.len()).max().unwrap_or(0);
    let head: Vec<String> = (0..w)
        .map(|c| {
            t.cells[..h]
                .iter()
                .filter_map(|r| r.get(c))
                .map(|s| s.to_lowercase())
                .collect::<Vec<_>>()
                .join(" ")
                .split_whitespace()
                .collect::<String>()
        })
        .collect();
    let find = |f: &dyn Fn(&str) -> bool| {
        let v: Vec<usize> = (0..w).filter(|&c| f(&head[c])).collect();
        if v.len() == 1 { Some(v[0]) } else { None }
    };
    let (Some(v), Some(j), Some(f), Some(p)) = (
        find(&|s| s.contains("voc") || s.contains("v_oc")),
        find(&|s| s.contains("jsc") || s.contains("j_sc")),
        find(&|s| s.starts_with("ff") || s.contains("fillfactor")),
        find(&|s| s.starts_with("pce") || s.starts_with("\u{3b7}") || s.contains("efficiency")),
    ) else {
        return o;
    };
    if head[p].contains("ce/") || head[j].contains("eqe") {
        return o;
    }
    let mv = head[v].contains("mv");
    let first = |s: &str| {
        let s = s.trim();
        let e = s
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(s.len());
        Dec::parse(&s[..e])
    };
    let mut fits = 0;
    let mut out = vec![];
    for r in &t.cells[h..] {
        let g = |c: usize| r.get(c).and_then(|s| first(s));
        let (Some(mut voc), Some(jsc), Some(ff), Some(pce)) = (g(v), g(j), g(f), g(p)) else {
            continue;
        };
        if mv {
            voc = Dec::new(voc.mant, voc.dp + 3);
        }
        let s = Solar {
            label: format!("{}, {}", t.label, r[0].trim()),
            voc_v: voc,
            jsc_ma_cm2: jsc,
            ff,
            pce_pct: pce,
            bandgap_ev: None,
            power_mw_cm2: None,
        };
        let x = solar(&s);
        fits += x.findings.is_empty() as usize;
        o.ran("phys.solar_cell", 1);
        out.extend(x.findings);
    }
    // other light levels, units or averaged columns make every row disagree
    if fits >= 2 && fits >= 2 * out.len() {
        o.findings = out;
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
    fn devices() {
        let mk = |p: &str| Solar {
            label: String::new(),
            voc_v: d("1.12"),
            jsc_ma_cm2: d("23.9"),
            ff: d("79.5"),
            pce_pct: d(p),
            bandgap_ev: Some(d("1.55")),
            power_mw_cm2: None,
        };
        assert!(solar(&mk("21.3")).findings.is_empty());
        assert_eq!(solar(&mk("24.3")).findings.len(), 1);
        let t = Thermo {
            label: String::new(),
            seebeck_uv_k: d("200"),
            conductivity_s_cm: d("1000"),
            thermal_w_mk: d("1.5"),
            temperature_k: d("300"),
            zt: d("0.80"),
        };
        assert!(thermo(&t).findings.is_empty());
        let l = |k: &str, v: &str| Limit {
            label: String::new(),
            kind: k.into(),
            value: v.into(),
            t_hot_k: Some(600.0),
            t_cold_k: Some(300.0),
            formula: Some("LiFePO4".into()),
            electrons: Some(1.0),
        };
        assert!(limit(&l("carnot", "49")).unwrap().findings.is_empty());
        assert_eq!(limit(&l("carnot", "55")).unwrap().findings.len(), 1);
        assert!(
            limit(&l("battery_capacity", "169"))
                .unwrap()
                .findings
                .is_empty()
        );
        assert_eq!(
            limit(&l("battery_capacity", "210")).unwrap().findings.len(),
            1
        );
    }
    #[test]
    fn dims() {
        let q = |e: &str, u: &[(&str, &str)]| {
            dimensions(&Equation {
                label: String::new(),
                equation: e.into(),
                units: u
                    .iter()
                    .map(|(a, b)| (a.to_string(), b.to_string()))
                    .collect(),
            })
            .unwrap()
            .findings
            .len()
        };
        assert_eq!(q("E = m*c^2", &[("E", "J"), ("m", "kg"), ("c", "m/s")]), 0);
        assert_eq!(q("E = m*c", &[("E", "J"), ("m", "kg"), ("c", "m s-1")]), 1);
        assert_eq!(
            q(
                "F = q*(E + v*B)",
                &[
                    ("F", "N"),
                    ("q", "C"),
                    ("E", "V/m"),
                    ("v", "m/s"),
                    ("B", "T")
                ]
            ),
            0
        );
        assert_eq!(
            q(
                "k = A*exp(-Ea/(R*T))",
                &[
                    ("k", "s-1"),
                    ("A", "s-1"),
                    ("Ea", "kJ mol-1"),
                    ("R", "J mol-1 K-1"),
                    ("T", "K")
                ]
            ),
            0
        );
        assert_eq!(
            q(
                "k = A*exp(-Ea/R)",
                &[
                    ("k", "s-1"),
                    ("A", "s-1"),
                    ("Ea", "kJ mol-1"),
                    ("R", "J mol-1 K-1")
                ]
            ),
            1
        );
        assert_eq!(
            q(
                "T = 2*pi*sqrt(L/g)",
                &[("T", "s"), ("L", "m"), ("g", "m/s^2")]
            ),
            0
        );
    }
}
