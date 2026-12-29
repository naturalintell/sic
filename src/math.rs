//! Mathematics: arithmetic printed in text, and counterexamples to claimed identities and inequalities.

use crate::finding::{Finding, Outcome, Severity, Tier};
use anyhow::{Context, Result, bail};
use num_bigint::BigInt;
use num_integer::Integer;
use num_traits::{One, Signed, ToPrimitive, Zero};
use rayon::prelude::*;
use regex::Regex;
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::LazyLock;

// ------------------------------------------------------------------ expressions
#[derive(Clone, Debug)]
pub enum E {
    N(BigInt),
    /// decimal literal: mantissa, places
    F(BigInt, u32),
    V(usize),
    Bin(char, Box<E>, Box<E>),
    Neg(Box<E>),
    Call(String, Vec<E>),
    /// sum or product: is_sum, slot, low, high, body
    Fold(bool, usize, Box<E>, Box<E>, Box<E>),
    // propositions
    Cmp(&'static str, Box<E>, Box<E>),
    Not(Box<E>),
    And(Box<E>, Box<E>),
    Or(Box<E>, Box<E>),
    Imp(Box<E>, Box<E>),
    Iff(Box<E>, Box<E>),
    Pred(String, Vec<E>),
}

fn lex(s: &str) -> Vec<String> {
    let s = s
        .replace("**", "^")
        .replace(['\u{d7}', '\u{b7}', '\u{22c5}'], "*")
        .replace(['\u{2212}', '\u{2013}'], "-")
        .replace('\u{2264}', "<=")
        .replace('\u{2265}', ">=")
        .replace('\u{2260}', "!=")
        .replace('\u{2223}', "|")
        .replace("==", "=");
    let c: Vec<char> = s.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    while i < c.len() {
        let st = i;
        if c[i].is_whitespace() {
            i += 1;
            continue;
        }
        if c[i].is_ascii_digit() {
            while i < c.len()
                && (c[i].is_ascii_digit()
                    || (c[i] == '.' && c.get(i + 1).is_some_and(|x| x.is_ascii_digit())))
            {
                i += 1;
            }
        } else if c[i].is_alphabetic() || c[i] == '_' {
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_') {
                i += 1;
            }
        } else {
            let three: String = c[i..(i + 3).min(c.len())].iter().collect();
            let two: String = c[i..(i + 2).min(c.len())].iter().collect();
            i += if three == "<->" || three == "<=>" {
                3
            } else if ["<=", ">=", "!=", "->", "=>", "//", "&&", "||"].contains(&two.as_str()) {
                2
            } else {
                1
            };
        }
        out.push(c[st..i].iter().collect());
    }
    out
}

struct P<'a> {
    t: Vec<String>,
    i: usize,
    vars: &'a mut Vec<String>,
}
const PREDS: &[&str] = &["prime", "even", "odd", "square", "divides", "coprime"];
const FUNS: &[&str] = &[
    "gcd",
    "lcm",
    "abs",
    "min",
    "max",
    "mod",
    "factorial",
    "binom",
    "floor",
    "sqrt",
    "exp",
    "ln",
    "log",
    "sin",
    "cos",
    "tan",
    "tanh",
    "phi",
    "sigma",
    "tau",
    "isqrt",
];

impl P<'_> {
    fn peek(&self) -> &str {
        self.t.get(self.i).map_or("", |s| s.as_str())
    }
    fn eat(&mut self, a: &[&str]) -> bool {
        let y = a.contains(&self.peek());
        self.i += y as usize;
        y
    }
    fn need(&mut self, s: &str) -> Result<()> {
        if !self.eat(&[s]) {
            bail!(
                "expected {s:?} before {:?}",
                self.t.get(self.i..).unwrap_or(&[]).join(" ")
            );
        }
        Ok(())
    }
    fn prop(&mut self) -> Result<E> {
        let a = self.or()?;
        if self.eat(&["->", "=>", "implies"]) {
            return Ok(E::Imp(a.into(), self.prop()?.into()));
        }
        if self.eat(&["<->", "<=>", "iff"]) {
            return Ok(E::Iff(a.into(), self.prop()?.into()));
        }
        Ok(a)
    }
    fn or(&mut self) -> Result<E> {
        let mut a = self.and()?;
        while self.eat(&["or", "||"]) {
            a = E::Or(a.into(), self.and()?.into());
        }
        Ok(a)
    }
    fn and(&mut self) -> Result<E> {
        let mut a = self.not()?;
        while self.eat(&["and", "&&", "&"]) {
            a = E::And(a.into(), self.not()?.into());
        }
        Ok(a)
    }
    fn not(&mut self) -> Result<E> {
        if self.eat(&["not", "!"]) {
            return Ok(E::Not(self.not()?.into()));
        }
        // a parenthesis may hold a proposition or a number: try the proposition first
        if self.peek() == "(" {
            let s = self.i;
            self.i += 1;
            if let Ok(p) = self.prop()
                && self.eat(&[")"])
                && !matches!(
                    self.peek(),
                    "+" | "-"
                        | "*"
                        | "/"
                        | "//"
                        | "%"
                        | "^"
                        | "="
                        | "!="
                        | "<"
                        | "<="
                        | ">"
                        | ">="
                        | "|"
                )
            {
                return Ok(p);
            }
            self.i = s;
        }
        self.cmp()
    }
    fn cmp(&mut self) -> Result<E> {
        if PREDS.contains(&self.peek()) && self.t.get(self.i + 1).is_some_and(|x| x == "(") {
            let f = self.peek().to_string();
            self.i += 2;
            let a = self.args()?;
            if a.len()
                != if matches!(f.as_str(), "divides" | "coprime") {
                    2
                } else {
                    1
                }
            {
                bail!("{f} takes a different number of arguments");
            }
            return Ok(E::Pred(f, a));
        }
        let mut l = self.sum()?;
        // "n^2 + n + 41 is prime"
        if self.eat(&["is"]) {
            let neg = self.eat(&["not"]);
            self.eat(&["a", "an"]);
            let p = self.peek().to_string();
            self.i += 1;
            let e = if p == "composite" {
                E::Not(E::Pred("prime".into(), vec![l]).into())
            } else if PREDS[..4].contains(&p.as_str()) {
                E::Pred(p, vec![l])
            } else {
                bail!("unknown property {p:?}; use prime, composite, even, odd or square")
            };
            return Ok(if neg { E::Not(e.into()) } else { e });
        }
        let mut out: Option<E> = None;
        loop {
            let op = match self.peek() {
                "=" => "=",
                "!=" => "!=",
                "<" => "<",
                "<=" => "<=",
                ">" => ">",
                ">=" => ">=",
                "|" => "|",
                _ => break,
            };
            self.i += 1;
            let r = self.sum()?;
            let c = if op == "|" {
                E::Pred("divides".into(), vec![l, r.clone()])
            } else {
                E::Cmp(op, l.into(), r.clone().into())
            };
            out = Some(match out {
                None => c,
                Some(o) => E::And(o.into(), c.into()),
            });
            l = r;
        }
        out.with_context(|| {
            format!(
                "no comparison before {:?}",
                self.t.get(self.i..).unwrap_or(&[]).join(" ")
            )
        })
    }
    fn args(&mut self) -> Result<Vec<E>> {
        let mut v = vec![self.sum()?];
        while self.eat(&[","]) {
            v.push(self.sum()?);
        }
        self.need(")")?;
        Ok(v)
    }
    fn sum(&mut self) -> Result<E> {
        let mut a = if self.eat(&["-"]) {
            E::Neg(self.prod()?.into())
        } else {
            self.eat(&["+"]);
            self.prod()?
        };
        while matches!(self.peek(), "+" | "-") {
            let o = self.peek().chars().next().unwrap();
            self.i += 1;
            a = E::Bin(o, a.into(), self.prod()?.into());
        }
        Ok(a)
    }
    fn prod(&mut self) -> Result<E> {
        let mut a = self.pow()?;
        loop {
            let o = match self.peek() {
                "*" => '*',
                "/" => '/',
                "//" => 'd',
                "%" | "mod" => '%',
                t if t == "("
                    || (t.chars().next().is_some_and(|c| c.is_alphabetic())
                        && !["and", "or", "is", "iff", "implies", "not"].contains(&t)) =>
                {
                    a = E::Bin('*', a.into(), self.pow()?.into());
                    continue;
                }
                _ => return Ok(a),
            };
            self.i += 1;
            a = E::Bin(o, a.into(), self.pow()?.into());
        }
    }
    fn pow(&mut self) -> Result<E> {
        let mut a = self.atom()?;
        while self.eat(&["!"]) {
            a = E::Call("factorial".into(), vec![a]);
        }
        if self.eat(&["^"]) {
            let neg = self.eat(&["-"]);
            let b = self.pow()?;
            a = E::Bin('^', a.into(), if neg { E::Neg(b.into()) } else { b }.into());
        }
        Ok(a)
    }
    fn atom(&mut self) -> Result<E> {
        let t = self.peek().to_string();
        self.i += 1;
        if t == "(" {
            let a = self.sum()?;
            self.need(")")?;
            return Ok(a);
        }
        if t.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            return Ok(match t.split_once('.') {
                Some((a, b)) => E::F(format!("{a}{b}").parse()?, b.len() as u32),
                None => E::N(t.parse()?),
            });
        }
        if !t.chars().next().is_some_and(|c| c.is_alphabetic()) {
            bail!("unexpected {t:?}");
        }
        if self.peek() == "(" && (t == "sum" || t == "prod") {
            // sum(i, 1, n, i^2)
            self.i += 1;
            let v = self.peek().to_string();
            self.i += 1;
            self.need(",")?;
            let lo = self.sum()?;
            self.need(",")?;
            let hi = self.sum()?;
            self.need(",")?;
            self.vars.push(v);
            let k = self.vars.len() - 1;
            let b = self.sum()?;
            self.vars[k] = String::new(); // out of scope, slot kept
            self.need(")")?;
            return Ok(E::Fold(t == "sum", k, lo.into(), hi.into(), b.into()));
        }
        if self.peek() == "(" && FUNS.contains(&t.as_str()) {
            self.i += 1;
            return Ok(E::Call(t, self.args()?));
        }
        match self.vars.iter().rposition(|v| *v == t) {
            Some(k) => Ok(E::V(k)),
            None => bail!("{t:?} has no range in vars"),
        }
    }
}

// ------------------------------------------------------------------ evaluation
/// Exact fraction.
#[derive(Clone, Debug, PartialEq)]
pub struct Q(BigInt, BigInt);
impl Q {
    fn new(a: BigInt, b: BigInt) -> Option<Q> {
        if b.is_zero() {
            return None;
        }
        let g = a.gcd(&b);
        let g = if b.is_negative() { -g } else { g };
        Some(if g.is_one() {
            Q(a, b)
        } else {
            Q(a / &g, b / &g)
        })
    }
    fn int(a: BigInt) -> Q {
        Q(a, BigInt::one())
    }
    fn whole(&self) -> Option<&BigInt> {
        self.1.is_one().then_some(&self.0)
    }
    fn cmp(&self, o: &Q) -> std::cmp::Ordering {
        (&self.0 * &o.1).cmp(&(&o.0 * &self.1))
    }
}

/// Deterministic Miller-Rabin below 3.3e24, probable prime with 13 bases above.
pub fn is_prime(n: &BigInt) -> bool {
    let two = BigInt::from(2);
    if *n < two {
        return false;
    }
    let small = [2u32, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41];
    for p in small {
        let p = BigInt::from(p);
        if *n == p {
            return true;
        }
        if n.is_multiple_of(&p) {
            return false;
        }
    }
    let m = n - 1u32;
    let s = m.trailing_zeros().unwrap_or(0);
    let d = &m >> s;
    'b: for a in small {
        let mut x = BigInt::from(a).modpow(&d, n);
        if x.is_one() || x == m {
            continue;
        }
        for _ in 0..s.saturating_sub(1) {
            x = x.modpow(&two, n);
            if x == m {
                continue 'b;
            }
        }
        return false;
    }
    true
}
pub fn factor(n: &BigInt) -> Option<BigInt> {
    let mut p = 2u64;
    while p < 2_000_000 {
        let b = BigInt::from(p);
        if &b * &b > *n {
            return None;
        }
        if n.is_multiple_of(&b) {
            return Some(b);
        }
        p += if p == 2 { 1 } else { 2 };
    }
    // Pollard's rho for the rest
    for c in 1u32..8 {
        let f = |x: &BigInt| (x * x + c) % n;
        let (mut x, mut y) = (BigInt::from(2), BigInt::from(2));
        for _ in 0..200_000 {
            x = f(&x);
            y = f(&f(&y));
            let g = (&x - &y).abs().gcd(n);
            if g == *n {
                break;
            }
            if !g.is_one() {
                return Some(g);
            }
        }
    }
    None
}

const MAX_BITS: u64 = 200_000;

fn num(e: &E, v: &mut Vec<Q>) -> Option<Q> {
    Some(match e {
        E::N(n) => Q::int(n.clone()),
        E::F(m, d) => Q::new(m.clone(), BigInt::from(10).pow(*d))?,
        E::V(i) => v.get(*i)?.clone(),
        E::Neg(a) => {
            let a = num(a, v)?;
            Q(-a.0, a.1)
        }
        E::Bin(o, a, b) => {
            let (a, b) = (num(a, v)?, num(b, v)?);
            match o {
                '+' => {
                    if a.1 == b.1 && a.1.is_one() {
                        Q::int(a.0 + b.0)
                    } else {
                        Q::new(&a.0 * &b.1 + &b.0 * &a.1, a.1 * b.1)?
                    }
                }
                '-' => {
                    if a.1 == b.1 && a.1.is_one() {
                        Q::int(a.0 - b.0)
                    } else {
                        Q::new(&a.0 * &b.1 - &b.0 * &a.1, a.1 * b.1)?
                    }
                }
                '*' => {
                    if a.1.is_one() && b.1.is_one() {
                        Q::int(a.0 * b.0)
                    } else {
                        Q::new(a.0 * b.0, a.1 * b.1)?
                    }
                }
                '/' => Q::new(a.0 * b.1, a.1 * b.0)?,
                'd' => {
                    let (x, y) = (a.whole()?, b.whole()?);
                    if y.is_zero() {
                        return None;
                    }
                    Q::int(x.div_floor(y))
                }
                '%' => {
                    let (x, y) = (a.whole()?, b.whole()?);
                    if y.is_zero() {
                        return None;
                    }
                    Q::int(x.mod_floor(&y.abs()))
                }
                '^' => {
                    let k = b.whole()?.to_i64()?;
                    if k.unsigned_abs() * (a.0.bits() + a.1.bits()).max(1) > MAX_BITS {
                        return None;
                    }
                    let (x, y) = (
                        a.0.pow(k.unsigned_abs() as u32),
                        a.1.pow(k.unsigned_abs() as u32),
                    );
                    if k < 0 { Q::new(y, x)? } else { Q(x, y) }
                }
                _ => return None,
            }
        }
        E::Fold(sum, k, lo, hi, b) => {
            let (lo, hi) = (
                num(lo, v)?.whole()?.to_i64()?,
                num(hi, v)?.whole()?.to_i64()?,
            );
            if hi - lo > 100_000 {
                return None;
            }
            let mut t = Q::int(if *sum { BigInt::zero() } else { BigInt::one() });
            while v.len() <= *k {
                v.push(Q::int(BigInt::zero()));
            }
            for i in lo..=hi {
                v[*k] = Q::int(i.into());
                let x = num(b, v)?;
                t = if *sum {
                    Q::new(&t.0 * &x.1 + &x.0 * &t.1, t.1 * x.1)?
                } else {
                    Q::new(t.0 * x.0, t.1 * x.1)?
                };
                if t.0.bits() > MAX_BITS {
                    return None;
                }
            }
            t
        }
        E::Call(f, a) => {
            let a: Vec<Q> = a.iter().map(|x| num(x, v)).collect::<Option<_>>()?;
            let w = |i: usize| a.get(i).and_then(|x| x.whole());
            match f.as_str() {
                "abs" => Q(a[0].0.abs(), a[0].1.clone()),
                "min" => a.iter().skip(1).fold(a[0].clone(), |m, x| {
                    if x.cmp(&m).is_lt() { x.clone() } else { m }
                }),
                "max" => a.iter().skip(1).fold(a[0].clone(), |m, x| {
                    if x.cmp(&m).is_gt() { x.clone() } else { m }
                }),
                "floor" => Q::int(a[0].0.div_floor(&a[0].1)),
                "gcd" => Q::int(w(0)?.gcd(w(1)?)),
                "lcm" => Q::int(w(0)?.lcm(w(1)?)),
                "mod" => {
                    if w(1)?.is_zero() {
                        return None;
                    }
                    Q::int(w(0)?.mod_floor(&w(1)?.abs()))
                }
                "isqrt" => {
                    if w(0)?.is_negative() {
                        return None;
                    }
                    Q::int(w(0)?.sqrt())
                }
                "sqrt" => {
                    let r = |x: &BigInt| -> Option<BigInt> {
                        if x.is_negative() {
                            return None;
                        }
                        let s = x.sqrt();
                        (&s * &s == *x).then_some(s)
                    };
                    Q(r(&a[0].0)?, r(&a[0].1)?)
                }
                "factorial" => {
                    let n = w(0)?.to_u32()?;
                    if n > 5000 {
                        return None;
                    }
                    Q::int((1..=n).fold(BigInt::one(), |t, i| t * i))
                }
                "binom" => {
                    let (n, k) = (w(0)?.to_i64()?, w(1)?.to_i64()?);
                    if k < 0 || n < k {
                        return Some(Q::int(BigInt::zero()));
                    }
                    if n > 5000 {
                        return None;
                    }
                    Q::int((0..k).fold(BigInt::one(), |t, i| t * (n - i) / (i + 1)))
                }
                "phi" | "sigma" | "tau" => {
                    let n = w(0)?.to_u64()?;
                    if n == 0 || n > 10_000_000 {
                        return None;
                    }
                    let t: u64 = match f.as_str() {
                        "phi" => {
                            let (mut m, mut r, mut p) = (n, n, 2);
                            while p * p <= m {
                                if m % p == 0 {
                                    while m % p == 0 {
                                        m /= p;
                                    }
                                    r -= r / p;
                                }
                                p += 1;
                            }
                            if m > 1 {
                                r -= r / m;
                            }
                            r
                        }
                        k => {
                            let mut t = 0;
                            let mut d = 1;
                            while d * d <= n {
                                if n % d == 0 {
                                    t += if k == "tau" { 1 } else { d };
                                    if d * d != n {
                                        t += if k == "tau" { 1 } else { n / d };
                                    }
                                }
                                d += 1;
                            }
                            t
                        }
                    };
                    Q::int(t.into())
                }
                _ => return None,
            }
        }
        _ => return None,
    })
}
/// None: undefined here (division by zero, value too large, non-integer exponent).
fn truth(e: &E, v: &mut Vec<Q>) -> Option<bool> {
    Some(match e {
        E::Cmp(o, a, b) => {
            let c = num(a, v)?.cmp(&num(b, v)?);
            match *o {
                "=" => c.is_eq(),
                "!=" => c.is_ne(),
                "<" => c.is_lt(),
                "<=" => c.is_le(),
                ">" => c.is_gt(),
                _ => c.is_ge(),
            }
        }
        E::Not(a) => !truth(a, v)?,
        E::And(a, b) => match truth(a, v) {
            Some(false) => false,
            Some(true) => truth(b, v)?,
            None => {
                if truth(b, v) == Some(false) {
                    false
                } else {
                    return None;
                }
            }
        },
        E::Or(a, b) => match truth(a, v) {
            Some(true) => true,
            Some(false) => truth(b, v)?,
            None => {
                if truth(b, v) == Some(true) {
                    true
                } else {
                    return None;
                }
            }
        },
        E::Imp(a, b) => match truth(a, v)? {
            false => true,
            true => truth(b, v)?,
        },
        E::Iff(a, b) => truth(a, v)? == truth(b, v)?,
        E::Pred(p, a) => {
            let a: Vec<Q> = a.iter().map(|x| num(x, v)).collect::<Option<_>>()?;
            let w = |i: usize| a[i].whole();
            match p.as_str() {
                "prime" => is_prime(w(0)?),
                "even" => w(0)?.is_even(),
                "odd" => w(0)?.is_odd(),
                "square" => {
                    let x = w(0)?;
                    !x.is_negative() && {
                        let s = x.sqrt();
                        &s * &s == *x
                    }
                }
                "divides" => {
                    let (d, n) = (w(0)?, w(1)?);
                    if d.is_zero() {
                        n.is_zero()
                    } else {
                        n.is_multiple_of(d)
                    }
                }
                "coprime" => w(0)?.gcd(w(1)?).is_one(),
                _ => return None,
            }
        }
        _ => return None,
    })
}

fn fnum(e: &E, v: &mut Vec<f64>) -> f64 {
    match e {
        E::N(n) => n.to_f64().unwrap_or(f64::NAN),
        E::F(m, d) => m.to_f64().unwrap_or(f64::NAN) / 10f64.powi(*d as i32),
        E::V(i) => v[*i],
        E::Neg(a) => -fnum(a, v),
        E::Bin(o, a, b) => {
            let (a, b) = (fnum(a, v), fnum(b, v));
            match o {
                '+' => a + b,
                '-' => a - b,
                '*' => a * b,
                '/' => a / b,
                '^' => {
                    if b.fract() == 0.0 {
                        a.powi(b as i32)
                    } else {
                        a.powf(b)
                    }
                }
                'd' => (a / b).floor(),
                _ => a.rem_euclid(b),
            }
        }
        E::Fold(sum, k, lo, hi, b) => {
            let (lo, hi) = (fnum(lo, v) as i64, fnum(hi, v) as i64);
            while v.len() <= *k {
                v.push(0.0);
            }
            let mut t = if *sum { 0.0 } else { 1.0 };
            for i in lo..=hi.min(lo + 100_000) {
                v[*k] = i as f64;
                let x = fnum(b, v);
                if *sum { t += x } else { t *= x }
            }
            t
        }
        E::Call(f, a) => {
            let a: Vec<f64> = a.iter().map(|x| fnum(x, v)).collect();
            match f.as_str() {
                "sqrt" => a[0].sqrt(),
                "exp" => a[0].exp(),
                "ln" | "log" => a[0].ln(),
                "sin" => a[0].sin(),
                "cos" => a[0].cos(),
                "tan" => a[0].tan(),
                "tanh" => a[0].tanh(),
                "abs" => a[0].abs(),
                "floor" => a[0].floor(),
                "min" => a.iter().copied().fold(f64::INFINITY, f64::min),
                "max" => a.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                _ => f64::NAN,
            }
        }
        _ => f64::NAN,
    }
}
/// How clearly the statement fails: positive means false by that relative margin.
fn fails(e: &E, v: &mut Vec<f64>) -> f64 {
    match e {
        E::Cmp(o, a, b) => {
            let (a, b) = (fnum(a, v), fnum(b, v));
            let s = 1f64.max(a.abs()).max(b.abs());
            match *o {
                "=" => (a - b).abs() / s,
                "<" | "<=" => (a - b) / s,
                ">" | ">=" => (b - a) / s,
                _ => -1.0,
            }
        }
        E::Not(a) => -fails(a, v),
        E::And(a, b) => fails(a, v).max(fails(b, v)),
        E::Or(a, b) => fails(a, v).min(fails(b, v)),
        E::Imp(a, b) => (-fails(a, v)).min(fails(b, v)),
        _ => f64::NAN,
    }
}

// ------------------------------------------------------------------ Lean translation
fn lean_num(e: &E, v: &[BigInt]) -> Option<String> {
    Some(match e {
        E::N(n) => format!("({n} : Int)"),
        E::V(i) => format!("({} : Int)", v.get(*i)?),
        E::Neg(a) => format!("(-{})", lean_num(a, v)?),
        E::Bin(o @ ('+' | '-' | '*'), a, b) => {
            format!("({} {o} {})", lean_num(a, v)?, lean_num(b, v)?)
        }
        E::Bin('^', a, b) => {
            let k = num(b, &mut v.iter().cloned().map(Q::int).collect())?;
            format!("({} ^ {})", lean_num(a, v)?, k.whole()?.to_u32()?)
        }
        E::Bin('d', a, b) => format!("(Int.fdiv {} {})", lean_num(a, v)?, lean_num(b, v)?),
        E::Bin('%', a, b) => format!("({} % {})", lean_num(a, v)?, lean_num(b, v)?),
        E::Call(f, a) if f == "gcd" => format!(
            "(Int.gcd {} {} : Int)",
            lean_num(&a[0], v)?,
            lean_num(&a[1], v)?
        ),
        _ => return None,
    })
}
fn lean_prop(e: &E, v: &[BigInt]) -> Option<String> {
    Some(match e {
        E::Cmp(o, a, b) => format!(
            "({} {} {})",
            lean_num(a, v)?,
            match *o {
                "!=" => "≠",
                "<=" => "≤",
                ">=" => "≥",
                o => o,
            },
            lean_num(b, v)?
        ),
        E::Not(a) => format!("(¬ {})", lean_prop(a, v)?),
        E::And(a, b) => format!("({} ∧ {})", lean_prop(a, v)?, lean_prop(b, v)?),
        E::Or(a, b) => format!("({} ∨ {})", lean_prop(a, v)?, lean_prop(b, v)?),
        E::Imp(a, b) => format!("({} → {})", lean_prop(a, v)?, lean_prop(b, v)?),
        E::Iff(a, b) => format!("({} ↔ {})", lean_prop(a, v)?, lean_prop(b, v)?),
        E::Pred(p, a) => {
            let x = lean_num(&a[0], v)?;
            match p.as_str() {
                "even" => format!("({x} % 2 = 0)"),
                "odd" => format!("({x} % 2 = 1)"),
                "divides" => format!("({x} ∣ {})", lean_num(&a[1], v)?),
                "coprime" => format!("(Int.gcd {x} {} = 1)", lean_num(&a[1], v)?),
                "prime" => {
                    let n = num(&a[0], &mut v.iter().cloned().map(Q::int).collect())?;
                    if n.whole()?.abs() > BigInt::from(6000) {
                        return None; // trial division in the kernel gets slow
                    }
                    format!("(Prime (Int.toNat {x}))")
                }
                _ => return None,
            }
        }
        _ => return None,
    })
}

fn certificate(e: &E, claim: &str, names: &[String], v: &[BigInt]) -> Option<String> {
    let at = names
        .iter()
        .zip(v)
        .map(|(n, x)| format!("{n} = {x}"))
        .collect::<Vec<_>>()
        .join(", ");
    let doc = format!(
        "/-- The claim \"{}\" fails at {at}. -/",
        claim.replace("-/", "- /")
    );
    // a large composite: show its factors instead of trying every divisor
    if let E::Pred(p, a) = e
        && p == "prime"
    {
        let n = num(&a[0], &mut v.iter().cloned().map(Q::int).collect())?
            .whole()?
            .clone();
        if n > BigInt::from(3) {
            let f = factor(&n)?;
            let g = &n / &f;
            let x = lean_num(&a[0], v)?;
            return Some(format!(
                "{doc}\ntheorem finding : {x} = (({f} * {g} : Nat) : Int) ∧ ¬ Prime ({f} * {g}) :=\n  ⟨by decide +kernel, not_prime_mul (by decide) (by decide)⟩\n"
            ));
        }
    }
    Some(format!(
        "{doc}\ntheorem finding : ¬ {} := by decide +kernel\n",
        lean_prop(e, v)?
    ))
}

// ------------------------------------------------------------------ search
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Claim {
    #[serde(default)]
    pub label: String,
    /// e.g. "n^2 + n + 41 is prime" or "a^2 + b^2 >= 2*a*b"
    pub claim: String,
    /// Inclusive range of every variable
    pub vars: BTreeMap<String, [f64; 2]>,
    /// "int" (default, exact) or "real"
    #[serde(default)]
    pub domain: Option<String>,
}

pub fn counterexample(c: &Claim) -> Result<Outcome> {
    let mut o = Outcome::default();
    let names: Vec<String> = c.vars.keys().cloned().collect();
    let mut slots = names.clone();
    let mut p = P {
        t: lex(&c.claim),
        i: 0,
        vars: &mut slots,
    };
    let e = p
        .prop()
        .with_context(|| format!("cannot read the claim {:?}", c.claim))?;
    if p.i < p.t.len() {
        bail!("cannot read the claim after {:?}", p.t[..p.i].join(" "));
    }
    let r: Vec<[f64; 2]> = c.vars.values().copied().collect();
    if r.iter()
        .any(|x| x[0] > x[1] || !x[0].is_finite() || !x[1].is_finite())
    {
        bail!("each range needs [low, high] with low <= high");
    }
    let lab = if c.label.is_empty() {
        String::new()
    } else {
        format!("{}: ", c.label)
    };
    let shown = |v: &[String]| {
        names
            .iter()
            .zip(v)
            .map(|(n, x)| format!("{n} = {x}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    if c.domain.as_deref() == Some("real") {
        const T: usize = 2_000_000;
        let d = r.len().max(1);
        let g = ((T as f64).powf(1.0 / d as f64) as usize).clamp(3, 20_001);
        let grid = g.pow(d as u32).min(T);
        let pt = |k: usize| -> Vec<f64> {
            if k < grid {
                let mut k = k;
                r.iter()
                    .map(|x| {
                        let i = k % g;
                        k /= g;
                        x[0] + (x[1] - x[0]) * i as f64 / (g - 1) as f64
                    })
                    .collect()
            } else {
                let mut q = crate::num::Rng::new(k as u64);
                r.iter().map(|x| x[0] + (x[1] - x[0]) * q.f64()).collect()
            }
        };
        let n = grid + T / 4;
        o.ran("math.counterexample", n as u64);
        let best = (0..n)
            .into_par_iter()
            .filter_map(|k| {
                let mut v = pt(k);
                let f = fails(&e, &mut v);
                (f > 1e-7).then_some((f, k))
            })
            .max_by(|a, b| a.0.total_cmp(&b.0));
        match best {
            Some((f, k)) => {
                let v = pt(k);
                let mut x = Finding::new("math.counterexample", if f > 1e-4 { Severity::High } else { Severity::Medium }, format!("{lab}\"{}\" fails at {}", c.claim, shown(&v.iter().map(|x| format!("{x}")).collect::<Vec<_>>()))).evidence(json!({"at": names.iter().zip(&v).collect::<BTreeMap<_, _>>(), "relative_margin": f, "points_tried": n, "arithmetic": "double precision"}));
                x.tier = Tier::Recomputed;
                o.push(x);
            }
            None => o.notes.push(json!({"math.counterexample": format!("no counterexample among {n} points; this is not a proof")})),
        }
        return Ok(o);
    }
    let lo: Vec<i64> = r.iter().map(|x| x[0].ceil() as i64).collect();
    let sz: Vec<u64> = r
        .iter()
        .zip(&lo)
        .map(|(x, l)| (x[1].floor() as i64 - l + 1).max(0) as u64)
        .collect();
    let all: f64 = sz.iter().map(|x| *x as f64).product();
    const CAP: u64 = 20_000_000;
    let n = if all > CAP as f64 { CAP } else { all as u64 };
    if n == 0 {
        bail!("a range holds no integer");
    }
    let pt = |k: u64| -> Vec<i64> {
        if all <= CAP as f64 {
            let mut k = k;
            // last variable moves fastest, so the first hit is small in every variable
            let mut v = vec![0; sz.len()];
            for i in (0..sz.len()).rev() {
                v[i] = lo[i] + (k % sz[i]) as i64;
                k /= sz[i];
            }
            v
        } else {
            let mut q = crate::num::Rng::new(k);
            let small = k % 2 == 0;
            sz.iter()
                .zip(&lo)
                .map(|(s, l)| l + q.below((if small { (*s).min(200) } else { *s }) as usize) as i64)
                .collect()
        }
    };
    let undefined = std::sync::atomic::AtomicU64::new(0);
    let hit = (0..n).into_par_iter().find_first(|&k| {
        let mut v: Vec<Q> = pt(k).into_iter().map(|x| Q::int(x.into())).collect();
        match truth(&e, &mut v) {
            Some(b) => !b,
            None => {
                undefined.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                false
            }
        }
    });
    let und = undefined.into_inner();
    o.ran("math.counterexample", n);
    match hit {
        Some(k) => {
            let v: Vec<BigInt> = pt(k).into_iter().map(|x| x.into()).collect();
            let mut f = Finding::new("math.counterexample", Severity::High, format!("{lab}\"{}\" is false at {}", c.claim, shown(&v.iter().map(|x| x.to_string()).collect::<Vec<_>>()))).evidence(json!({"at": names.iter().zip(&v).map(|(n, x)| (n, x.to_string())).collect::<BTreeMap<_, _>>(), "arithmetic": "exact"}));
            match certificate(&e, &c.claim, &names, &v) {
                Some(l) => f = f.lean(l),
                None => f.tier = Tier::Recomputed,
            }
            o.push(f);
        }
        None => o.notes.push(json!({"math.counterexample": format!("true at all {} integer points tried{}{}; this is not a proof", n - und, if und > 0 { format!(", undefined at {und}") } else { String::new() }, if all > CAP as f64 { " (random sample of a larger range)" } else { "" })})),
    }
    Ok(o)
}

// ------------------------------------------------------------------ arithmetic in prose
static EQN: LazyLock<Regex> = LazyLock::new(|| {
    let n = r"\d{1,3}(?:,\d{3})+(?:\.\d+)?|\d+(?:\.\d+)?";
    Regex::new(&format!(r"(?P<l>[\(\s]*(?:{n})(?:\s*\^\s*\{{?\(?-?\d+\)?\}}?)?[\)\s]*(?:(?:\s[+\-\u{{2212}}/]\s|\s*[\u{{d7}}\u{{b7}}\u{{22c5}}*]\s*|\s*\\(?:times|cdot)\s*)[\(\s]*(?:{n})(?:\s*\^\s*\{{?\(?-?\d+\)?\}}?)?[\)]*){{1,12}})\s*=\s*(?P<r>[-\u{{2212}}]?(?:{n}))(?P<post>.?.?)")).unwrap()
});
static PRIME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|[^\w.,^+\-*/])(\d{2,40}) is (?:a |an )?(not )?(?:a )?(prime|composite)\b")
        .unwrap()
});

/// "3^7 = 2178" on its own
static POW: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|[\s(])(?P<l>\d{1,6}\s?\^\s?\{?\d{1,3}\}?)\s*=\s*(?P<r>\d{1,3}(?:,\d{3})+|\d+)(?:[\s,;)]|\.\s|\.?$)").unwrap()
});
static ANY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?P<l>[\d(][\d\s.,+*/^()\x{d7}\x{b7}\x{f7}\x{2212}\x{2013}-]*[\d)])\s*=\s*(?P<r>[-\x{2212}]?\d[\d,]*(?:\.\d+)?(?:\s*/\s*\d+)?)").unwrap()
});

/// Text that someone chose to check: every sum, quotient and fraction counts, not only products.
pub fn arithmetic_given(t: &str) -> Outcome {
    let mut o = arithmetic(t);
    let before: String = o
        .findings
        .iter()
        .map(|f| f.claim.split_whitespace().collect::<String>())
        .collect();
    let mut seen = o.ran.get("math.arithmetic").copied().unwrap_or(0);
    for c in ANY.captures_iter(t) {
        let l = c["l"]
            .rsplit(", ")
            .next()
            .unwrap()
            .replace(',', "")
            .replace(['\u{2212}', '\u{2013}'], "-")
            .replace(['\u{d7}', '\u{b7}'], "*")
            .replace('\u{f7}', "/");
        let shown = format!(
            "{} = {}",
            c["l"].rsplit(", ").next().unwrap().trim(),
            c["r"].trim()
        );
        if !l.trim().contains(['+', '-', '*', '/', '^'])
            || l.matches('(').count() != l.matches(')').count()
            || before.contains(&shown.split_whitespace().collect::<String>())
        {
            continue;
        }
        let eval = |s: &str| {
            let mut none = vec![];
            let mut p = P {
                t: lex(s),
                i: 0,
                vars: &mut none,
            };
            let e = p.sum().ok()?;
            (p.i >= p.t.len())
                .then(|| num(&e, &mut vec![]))
                .flatten()
                .map(|q| (e, q))
        };
        let Some((e, got)) = eval(&l) else { continue };
        let r = c["r"].replace(',', "").replace('\u{2212}', "-");
        let x = got.0.to_f64().unwrap_or(f64::NAN) / got.1.to_f64().unwrap_or(f64::NAN);
        seen += 1;
        let (want, slack, exact) = if r.contains('/') {
            let Some((_, w)) = eval(&r) else { continue };
            (
                w.0.to_f64().unwrap_or(f64::NAN) / w.1.to_f64().unwrap_or(f64::NAN),
                1e-12,
                true,
            )
        } else {
            let Some(d) = crate::num::Dec::parse(&r) else {
                continue;
            };
            (
                d.f(),
                if d.dp == 0 && got.whole().is_some() {
                    0.0
                } else {
                    d.half_ulp()
                },
                d.dp == 0 && got.whole().is_some(),
            )
        };
        // decimals on the left were rounded themselves: allow half a unit in each last digit
        let mut left = 0.0;
        for t in l
            .split(|c: char| !(c.is_ascii_digit() || c == '.'))
            .filter(|t| t.contains('.'))
        {
            if let Some(d) = crate::num::Dec::parse(t) {
                left += d.half_ulp() / d.f().abs().max(1e-9) * x.abs().max(d.f());
            }
        }
        // whole numbers are compared exactly: a double cannot see an error of 2 in 10^18
        let whole = match (got.whole(), r.parse::<BigInt>()) {
            (Some(_), Ok(w)) => Some(got.0 == w),
            _ => None,
        };
        if whole.unwrap_or(
            !x.is_finite() || (x - want).abs() <= (slack + left) * (1.0 + 1e-9) + 1e-12 * x.abs(),
        ) {
            continue;
        }
        let real = if got.whole().is_some() {
            got.0.to_string()
        } else if r.contains('/') {
            format!("{}/{}", got.0, got.1)
        } else {
            format!("{x:.6}")
        };
        let mut f = Finding::new(
            "math.arithmetic",
            if exact || (x - want).abs() > 0.01 * x.abs() {
                Severity::Medium
            } else {
                Severity::Low
            },
            format!("\"{shown}\": the left side is {real}"),
        )
        .at(json!({"offset": c.get(0).unwrap().start()}));
        match exact.then(|| lean_num(&e, &[])).flatten().filter(|_| !r.contains('/') && !l.contains('/')) {
            Some(ln) => f = f.lean(format!("/-- As printed: {shown}. -/\ntheorem finding : \u{ac} ({ln} = ({r} : Int)) := by decide +kernel\n")),
            None => f.tier = Tier::Recomputed,
        }
        o.push(f);
    }
    o.ran.insert("math.arithmetic".into(), seen);
    o
}

pub fn arithmetic(t: &str) -> Outcome {
    let mut o = Outcome::default();
    let mut seen = 0;
    let mut lhs: std::collections::HashMap<String, u32> = Default::default();
    for c in EQN.captures_iter(t) {
        let (l, r) = (c.name("l").unwrap(), c.name("r").unwrap());
        // plain sums in prose are mostly tables and page layout
        if !l
            .as_str()
            .contains(['*', '^', '\u{d7}', '\u{b7}', '\u{22c5}', '\\'])
        {
            continue;
        }
        // the left side must start where a number or bracket starts, not inside a longer expression
        let start = l.start() + l.as_str().len() - l.as_str().trim_start().len();
        let before = t[..start].chars().next_back().unwrap_or(' ');
        let b2 = t[..start].trim_end().chars().next_back().unwrap_or(' ');
        if before.is_alphanumeric()
            || "^_.,+-*/=\\{}\u{2212}\u{d7}\u{b7}<>|\u{3a3}\u{b1}\u{2013}%\u{2248}\u{221a}!"
                .contains(before)
            || "^_+*/\u{2212}\u{d7}\u{b7}\u{b1}\u{221a}-([\u{2013}{|<>=\u{2248}\u{2264}\u{2265}!:"
                .contains(b2)
        {
            continue;
        }
        let post = c.name("post").map_or("", |x| x.as_str());
        let after = post.trim_start().chars().next().unwrap_or(' ');
        if post.starts_with(|c: char| c.is_alphanumeric() || "^%!\u{b0}".contains(c))
            || "+-*/\u{d7}\u{b7}\u{2212}\u{b1}^\\\u{2013}(\u{22c5}!=".contains(after)
            || (post.starts_with(['.', ','])
                && post.chars().nth(1).is_some_and(|c| c.is_ascii_digit()))
        {
            continue;
        }
        let ls = l
            .as_str()
            .replace("\\times", "*")
            .replace("\\cdot", "*")
            .replace(['{', '}'], "")
            .replace(',', "");
        // unbalanced brackets: we caught a fragment
        if ls.matches('(').count() != ls.matches(')').count() {
            continue;
        }
        let mut none = vec![];
        let mut p = P {
            t: lex(&ls),
            i: 0,
            vars: &mut none,
        };
        let Ok(e) = p.sum() else { continue };
        if p.i < p.t.len() {
            continue;
        }
        let rs = r.as_str().replace(',', "").replace('\u{2212}', "-");
        let Some(want) = crate::num::Dec::parse(&rs) else {
            continue;
        };
        let Some(got) = num(&e, &mut vec![]) else {
            continue;
        };
        seen += 1;
        *lhs.entry(ls.split_whitespace().collect::<String>())
            .or_default() += 1;
        // rounding on the right; inputs with decimals may have been rounded too
        let x = got.0.to_f64().unwrap_or(f64::NAN) / got.1.to_f64().unwrap_or(f64::NAN);
        let decimals = ls.contains('.');
        let tol = want.half_ulp() + if decimals { 0.02 * x.abs() } else { 0.0 };
        let off = (x - want.f()).abs();
        if !x.is_finite() || off <= tol * (1.0 + 1e-9) {
            continue;
        }
        let exact = !decimals && want.dp == 0 && got.whole().is_some();
        // products and powers only in whole numbers are unambiguous; sums in prose rarely are
        let sev = if exact
            && off / x.abs().max(1.0) > 0.0
            && (ls.contains('*') || ls.contains('^') || ls.contains('\u{d7}'))
        {
            Severity::Medium
        } else {
            Severity::Low
        };
        let mut f = Finding::new(
            "math.arithmetic",
            sev,
            format!(
                "\"{}\": the left side is {}",
                format!("{} = {}", l.as_str().trim(), r.as_str()),
                if got.whole().is_some() {
                    got.0.to_string()
                } else {
                    format!("{x:.6}")
                }
            ),
        )
        .at(json!({"offset": start}));
        if exact && let Some(ln) = lean_num(&e, &[]) {
            f = f.lean(format!("/-- As printed: {} = {}. -/\ntheorem finding : ¬ ({ln} = ({} : Int)) := by decide +kernel\n", ls.trim(), rs, rs));
        } else {
            f.tier = Tier::Recomputed;
        }
        f.evidence = json!({"left": ls.split_whitespace().collect::<String>()});
        o.push(f);
    }
    for c in POW.captures_iter(t) {
        let ls = c["l"].replace(['{', '}'], "");
        let mut none = vec![];
        let mut p = P {
            t: lex(&ls),
            i: 0,
            vars: &mut none,
        };
        let (Ok(e), Ok(want)) = (p.sum(), c["r"].replace(',', "").parse::<BigInt>()) else {
            continue;
        };
        let Some(got) = num(&e, &mut vec![]) else {
            continue;
        };
        seen += 1;
        *lhs.entry(ls.split_whitespace().collect::<String>())
            .or_default() += 1;
        if got.whole().is_some() && got.0 != want {
            let mut f = Finding::new(
                "math.arithmetic",
                Severity::Medium,
                format!("\"{} = {}\": the left side is {}", &c["l"], &c["r"], got.0),
            )
            .at(json!({"offset": c.get(0).unwrap().start()}));
            match lean_num(&e, &[]) {
                Some(ln) => f = f.lean(format!("/-- As printed: {ls} = {want}. -/\ntheorem finding : \u{ac} ({ln} = ({want} : Int)) := by decide +kernel\n")),
                None => f.tier = Tier::Recomputed,
            }
            f.evidence = json!({"left": ls.split_whitespace().collect::<String>()});
            o.push(f);
        }
    }
    // one left side with several right sides is a table that lost its layout
    o.findings.retain(|f| {
        lhs.get(f.evidence["left"].as_str().unwrap_or(""))
            .is_none_or(|n| *n < 2)
    });
    for c in PRIME.captures_iter(t) {
        let n: BigInt = c[1].parse().unwrap();
        seen += 1;
        let says = (&c[3] == "prime") != c.get(2).is_some();
        if is_prime(&n) != says {
            let mut f = Finding::new(
                "math.arithmetic",
                Severity::High,
                format!("{n} is {}prime", if says { "not " } else { "" }),
            )
            .at(json!({"offset": c.get(1).unwrap().start()}));
            match says.then(|| factor(&n)).flatten() {
                Some(a) => f = f.lean(format!("/-- {n} was called prime. -/\ntheorem finding : {n} = {a} * {} ∧ ¬ Prime ({a} * {}) :=\n  ⟨by decide +kernel, not_prime_mul (by decide) (by decide)⟩\n", &n / &a, &n / &a)),
                None => f.tier = Tier::Recomputed,
            }
            o.push(f);
        }
    }
    o.ran("math.arithmetic", seen);
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cx(c: &str, v: &[(&str, f64, f64)], d: Option<&str>) -> Outcome {
        counterexample(&Claim {
            label: String::new(),
            claim: c.into(),
            vars: v.iter().map(|x| (x.0.to_string(), [x.1, x.2])).collect(),
            domain: d.map(|s| s.into()),
        })
        .unwrap()
    }
    #[test]
    fn search() {
        let o = cx("n^2 + n + 41 is prime", &[("n", 0., 100.)], None);
        assert!(
            o.findings[0].claim.ends_with("n = 40"),
            "{}",
            o.findings[0].claim
        );
        assert!(o.findings[0].lean.as_ref().unwrap().contains("41 * 41"));
        assert!(
            cx("sum(i, 1, n, i) = n*(n+1)/2", &[("n", 0., 200.)], None)
                .findings
                .is_empty()
        );
        assert!(
            cx("6 | n^3 - n", &[("n", -50., 50.)], None)
                .findings
                .is_empty()
        );
        assert_eq!(
            cx("prime(n) -> odd(n)", &[("n", 1., 50.)], None).findings[0].evidence["at"]["n"],
            "2"
        );
        assert_eq!(
            cx(
                "a^4 + b^4 + c^4 != d^4",
                &[
                    ("a", 95800., 95800.),
                    ("b", 217519., 217519.),
                    ("c", 414560., 414560.),
                    ("d", 422481., 422481.)
                ],
                None
            )
            .findings
            .len(),
            1
        );
        assert!(
            cx(
                "(a + b)/2 >= sqrt(a*b)",
                &[("a", 0., 10.), ("b", 0., 10.)],
                Some("real")
            )
            .findings
            .is_empty()
        );
        assert_eq!(
            cx("exp(x) <= 1 + x + x^2", &[("x", 0., 3.)], Some("real"))
                .findings
                .len(),
            1
        );
    }
    #[test]
    fn prose() {
        let n = |s: &str| arithmetic(s).findings.len();
        assert_eq!(n("We have 12 × 34 = 408 cells, and 2^10 + 1 = 1025."), 0);
        assert_eq!(n("We have 12 × 34 = 418 cells."), 1);
        assert_eq!(n("Since 91 is prime, the group is cyclic."), 1);
        assert_eq!(n("with x + 3 × 4 = 15 and p = 0.05, n = 12"), 0);
    }
}
