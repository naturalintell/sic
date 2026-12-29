//! Exact decimals and the special functions behind p-value recomputation.
//!
//! Reported statistics are parsed as exact decimals (`3.50` is mantissa 350 with
//! 2 decimals, not the float 3.5) because trailing zeros carry the precision
//! that every granularity test depends on.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Dec {
    pub mant: i128,
    pub dp: u32,
}

impl Dec {
    pub fn new(mant: i128, dp: u32) -> Self {
        Dec { mant, dp }
    }

    /// Parses `3.47`, `.05`, `-1.20`, `1,234.5`, `45%`, and the Unicode minus sign.
    pub fn parse(s: &str) -> Option<Dec> {
        let mut t: String = s.trim().trim_end_matches('%').trim().to_string();
        t = t.replace(['\u{2212}', '\u{2013}', '\u{2010}', '\u{2011}'], "-");
        t = t.replace(['\u{00b7}', '\u{2219}', '\u{22c5}'], ".");
        if t.contains(',') {
            // Only accept commas as thousands separators.
            let intpart = t.split('.').next().unwrap_or("");
            let groups: Vec<&str> = intpart.trim_start_matches('-').split(',').collect();
            if groups.len() < 2
                || groups[0].is_empty()
                || groups[0].len() > 3
                || groups[1..].iter().any(|g| g.len() != 3)
            {
                return None;
            }
            t = t.replace(',', "");
        }
        let (neg, body) = match t.strip_prefix('-') {
            Some(b) => (true, b),
            None => (false, t.strip_prefix('+').unwrap_or(&t)),
        };
        let (i, f) = body.split_once('.').unwrap_or((body, ""));
        if (i.is_empty() && f.is_empty())
            || !i.bytes().all(|b| b.is_ascii_digit())
            || !f.bytes().all(|b| b.is_ascii_digit())
            || i.len() + f.len() > 30
        {
            return None;
        }
        let m: i128 = format!("0{i}{f}").parse().ok()?;
        Some(Dec {
            mant: if neg { -m } else { m },
            dp: f.len() as u32,
        })
    }

    pub fn scale(&self) -> i128 {
        10i128.pow(self.dp)
    }
    pub fn f(&self) -> f64 {
        self.mant as f64 / 10f64.powi(self.dp as i32)
    }
    /// Half a unit in the last reported place.
    pub fn half_ulp(&self) -> f64 {
        0.5 * 10f64.powi(-(self.dp as i32))
    }
    pub fn lo(&self) -> f64 {
        self.f() - self.half_ulp()
    }
    pub fn hi(&self) -> f64 {
        self.f() + self.half_ulp()
    }
}

impl fmt::Display for Dec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let a = self.mant.unsigned_abs();
        let sign = if self.mant < 0 { "-" } else { "" };
        if self.dp == 0 {
            return write!(f, "{sign}{a}");
        }
        let s = 10u128.pow(self.dp);
        write!(f, "{sign}{}.{:0w$}", a / s, a % s, w = self.dp as usize)
    }
}

impl Serialize for Dec {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

/// Accepts strings (preferred, keeps trailing zeros) or JSON numbers.
impl<'de> Deserialize<'de> for Dec {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = serde_json::Value::deserialize(d)?;
        let s = match &v {
            serde_json::Value::String(s) => s.clone(),
            serde_json::Value::Number(n) => n.to_string(),
            _ => {
                return Err(serde::de::Error::custom(
                    "expected a decimal string such as \"3.50\"",
                ));
            }
        };
        Dec::parse(&s).ok_or_else(|| serde::de::Error::custom(format!("not a decimal: {s:?}")))
    }
}

pub fn div_floor(a: i128, b: i128) -> i128 {
    let q = a / b;
    if a % b != 0 && ((a < 0) != (b < 0)) {
        q - 1
    } else {
        q
    }
}
pub fn div_ceil(a: i128, b: i128) -> i128 {
    -div_floor(-a, b)
}

// ---------------------------------------------------------------------------
// Special functions
// ---------------------------------------------------------------------------

pub fn ln_gamma(x: f64) -> f64 {
    // Lanczos, g = 7, n = 9.
    const C: [f64; 9] = [
        0.999_999_999_999_809_9,
        676.520_368_121_885_1,
        -1_259.139_216_722_402_8,
        771.323_428_777_653_1,
        -176.615_029_162_140_6,
        12.507_343_278_686_905,
        -0.138_571_095_265_720_12,
        9.984_369_578_019_572e-6,
        1.505_632_735_149_311_6e-7,
    ];
    if x < 0.5 {
        return (std::f64::consts::PI / (std::f64::consts::PI * x).sin()).ln() - ln_gamma(1.0 - x);
    }
    let x = x - 1.0;
    let t = x + 7.5;
    let mut a = C[0];
    for (i, c) in C.iter().enumerate().skip(1) {
        a += c / (x + i as f64);
    }
    0.5 * (2.0 * std::f64::consts::PI).ln() + (x + 0.5) * t.ln() - t + a.ln()
}

fn betacf(a: f64, b: f64, x: f64) -> f64 {
    const FPMIN: f64 = 1e-300;
    let (qab, qap, qam) = (a + b, a + 1.0, a - 1.0);
    let mut c = 1.0;
    let mut d = 1.0 - qab * x / qap;
    if d.abs() < FPMIN {
        d = FPMIN;
    }
    d = 1.0 / d;
    let mut h = d;
    for m in 1..1000 {
        let m = m as f64;
        let m2 = 2.0 * m;
        let aa = m * (b - m) * x / ((qam + m2) * (a + m2));
        d = 1.0 + aa * d;
        if d.abs() < FPMIN {
            d = FPMIN;
        }
        c = 1.0 + aa / c;
        if c.abs() < FPMIN {
            c = FPMIN;
        }
        d = 1.0 / d;
        h *= d * c;
        let aa = -(a + m) * (qab + m) * x / ((a + m2) * (qap + m2));
        d = 1.0 + aa * d;
        if d.abs() < FPMIN {
            d = FPMIN;
        }
        c = 1.0 + aa / c;
        if c.abs() < FPMIN {
            c = FPMIN;
        }
        d = 1.0 / d;
        let del = d * c;
        h *= del;
        if (del - 1.0).abs() < 1e-15 {
            break;
        }
    }
    h
}

/// Regularized incomplete beta I_x(a, b).
pub fn betai(a: f64, b: f64, x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let bt = (ln_gamma(a + b) - ln_gamma(a) - ln_gamma(b) + a * x.ln() + b * (-x).ln_1p()).exp();
    if x < (a + 1.0) / (a + b + 2.0) {
        bt * betacf(a, b, x) / a
    } else {
        1.0 - bt * betacf(b, a, 1.0 - x) / b
    }
}

/// Upper regularized incomplete gamma Q(a, x).
pub fn gammq(a: f64, x: f64) -> f64 {
    if x <= 0.0 {
        return 1.0;
    }
    let gln = ln_gamma(a);
    if x < a + 1.0 {
        let mut ap = a;
        let mut sum = 1.0 / a;
        let mut del = sum;
        for _ in 0..5000 {
            ap += 1.0;
            del *= x / ap;
            sum += del;
            if del.abs() < sum.abs() * 1e-16 {
                break;
            }
        }
        1.0 - sum * (-x + a * x.ln() - gln).exp()
    } else {
        let mut b = x + 1.0 - a;
        let mut c = 1e300;
        let mut d = 1.0 / b;
        let mut h = d;
        for i in 1..5000 {
            let an = -(i as f64) * (i as f64 - a);
            b += 2.0;
            d = an * d + b;
            if d.abs() < 1e-300 {
                d = 1e-300;
            }
            c = b + an / c;
            if c.abs() < 1e-300 {
                c = 1e-300;
            }
            d = 1.0 / d;
            let del = d * c;
            h *= del;
            if (del - 1.0).abs() < 1e-16 {
                break;
            }
        }
        (-x + a * x.ln() - gln).exp() * h
    }
}

/// Survival function of the standard normal, accurate in the tail.
pub fn norm_sf(z: f64) -> f64 {
    if z >= 0.0 {
        0.5 * gammq(0.5, z * z / 2.0)
    } else {
        1.0 - norm_sf(-z)
    }
}
pub fn norm_cdf(z: f64) -> f64 {
    norm_sf(-z)
}
pub fn t_p2(t: f64, df: f64) -> f64 {
    betai(df / 2.0, 0.5, df / (df + t * t))
}
pub fn f_sf(f: f64, d1: f64, d2: f64) -> f64 {
    if f <= 0.0 {
        1.0
    } else {
        betai(d2 / 2.0, d1 / 2.0, d2 / (d2 + d1 * f))
    }
}
pub fn chi2_sf(x: f64, df: f64) -> f64 {
    gammq(df / 2.0, x / 2.0)
}
pub fn norm_ppf(p: f64) -> f64 {
    let (mut lo, mut hi) = (-40.0, 40.0);
    for _ in 0..200 {
        let m = 0.5 * (lo + hi);
        if norm_cdf(m) < p { lo = m } else { hi = m }
    }
    0.5 * (lo + hi)
}
/// Upper tail P(X >= k) of a binomial, summed exactly in log space.
pub fn binom_sf(k: u64, n: u64, p: f64) -> f64 {
    if k == 0 {
        return 1.0;
    }
    if k > n {
        return 0.0;
    }
    if p <= 0.0 {
        return 0.0;
    }
    if p >= 1.0 {
        return 1.0;
    }
    betai(k as f64, (n - k + 1) as f64, p)
}
/// Asymptotic Kolmogorov survival function with Stephens' small-sample correction.
pub fn ks_sf(d: f64, n_eff: f64) -> f64 {
    let s = n_eff.sqrt();
    let l = (s + 0.12 + 0.11 / s) * d;
    if l < 0.2 {
        return 1.0;
    }
    let mut sum = 0.0;
    for k in 1..200 {
        let k = k as f64;
        let term = (-2.0 * k * k * l * l).exp();
        sum += if (k as i64) % 2 == 1 { term } else { -term };
        if term < 1e-18 {
            break;
        }
    }
    (2.0 * sum).clamp(0.0, 1.0)
}

/// Small deterministic PRNG so every simulation-based check is reproducible.
#[derive(Clone)]
pub struct Rng(u64);
impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03)
    }
    pub fn u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    pub fn f64(&mut self) -> f64 {
        (self.u64() >> 11) as f64 / (1u64 << 53) as f64
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.f64() * n as f64) as usize % n.max(1)
    }
    pub fn normal(&mut self) -> f64 {
        let u = 1.0 - self.f64();
        (-2.0 * u.ln()).sqrt() * (2.0 * std::f64::consts::PI * self.f64()).cos()
    }
    /// Chi-square / df draw via Marsaglia-Tsang.
    pub fn chi2(&mut self, df: f64) -> f64 {
        let a = df / 2.0;
        if a < 1.0 {
            let u = self.f64().max(1e-300);
            return self.chi2(df + 2.0) * u.powf(1.0 / a);
        }
        let d = a - 1.0 / 3.0;
        let c = 1.0 / (9.0 * d).sqrt();
        loop {
            let x = self.normal();
            let v = (1.0 + c * x).powi(3);
            if v > 0.0 && self.f64().max(1e-300).ln() < 0.5 * x * x + d - d * v + d * v.ln() {
                return 2.0 * d * v;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn close(a: f64, b: f64) {
        assert!((a - b).abs() <= 1e-10 * b.abs().max(1e-3), "{a} vs {b}");
    }
    #[test]
    fn decimals_keep_precision() {
        assert_eq!(Dec::parse("3.50").unwrap(), Dec::new(350, 2));
        assert_eq!(Dec::parse(".05").unwrap(), Dec::new(5, 2));
        assert_eq!(Dec::parse("\u{2212}1.20").unwrap(), Dec::new(-120, 2));
        assert_eq!(Dec::parse("1,234.5").unwrap(), Dec::new(12345, 1));
        assert!(Dec::parse("1,23").is_none());
        assert_eq!(Dec::new(-5, 2).to_string(), "-0.05");
    }
    #[test]
    fn special_functions_match_scipy() {
        // Reference values from scipy.stats 1.18.
        close(t_p2(2.2, 28.0), 0.036_225_484_778_837_82);
        close(f_sf(3.2, 2.0, 45.0), 0.050_189_328_199_917_94);
        close(chi2_sf(3.5, 1.0), 0.061_368_829_139_402_3);
        close(norm_sf(1.96) * 2.0, 0.049_995_790_296_440_87);
        close(norm_sf(8.0), 6.220_960_574_271_74e-16);
    }
}
