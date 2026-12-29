//! Differential test: the Rust GRIM and GRIMMER checks against the Lean checkers that are proved correct.
//! Run with `cargo test --release --test oracle -- --ignored` (needs Lean).

use sic::cert;
use sic::num::{Dec, Rng};
use sic::stats::grim::{MeanSd, Verdict, Why, grim_ok, grimmer};
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
#[ignore]
fn rust_agrees_with_the_proved_checker() {
    let lean = cert::ensure_library().expect("Lean and the library");
    let mut r = Rng::new(20260101);
    let (mut q, mut mine, mut exhausted) = (String::new(), vec![], 0);
    let n_cases: usize = std::env::var("ORACLE_CASES")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(40_000);
    for i in 0..n_cases {
        let n = 2 + r.below(120) as i128;
        let k = 1 + r.below(4) as i128;
        let dp = 1 + r.below(3) as u32;
        let t = 10i128.pow(dp);
        let m = (r.f64() * 6.0 * t as f64) as i128 + t;
        if i % 2 == 0 {
            // mean = (c * s) / b for a random multiplier c
            let c = 1 + r.below(100) as i128;
            q += &format!("grim {m} {t} {c} {n}\n");
            mine.push(grim_ok(Dec { mant: m, dp }, c, n).to_string());
        } else {
            let sd = Dec {
                mant: (r.f64() * 3.0 * t as f64) as i128,
                dp,
            };
            let (lo, hi) = if r.below(2) == 0 {
                (Some(1), Some([5, 7, 10][r.below(3)]))
            } else {
                (None, None)
            };
            let pop = r.below(4) == 0;
            let o = |x: Option<i128>, k: i128| x.map_or("-".into(), |x| (x * k).to_string());
            q += &format!(
                "grimmer {m} {t} {} {t} {n} {k} {} {} {}\n",
                sd.mant,
                !pop as u8,
                o(lo, k),
                o(hi, k)
            );
            let v = grimmer(&MeanSd {
                label: None,
                mean: Dec { mant: m, dp },
                sd: Some(sd),
                se: None,
                n,
                items: k,
                min: lo,
                max: hi,
                population_sd: pop,
            });
            // `Exhausted` comes from a full search that is stronger than the proved criterion
            exhausted += matches!(v, Verdict::Impossible(Why::Exhausted)) as usize;
            mine.push((!matches!(v, Verdict::Impossible(w) if w != Why::Exhausted)).to_string());
        }
    }
    let mut p = Command::new(lean)
        .current_dir(cert::lean_dir().unwrap())
        .env("LEAN_PATH", ".lake/build/lib/lean")
        .args(["--run", "Oracle.lean"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut w = p.stdin.take().unwrap();
    let h = std::thread::spawn(move || w.write_all(q.as_bytes()).map(|_| q));
    let out = String::from_utf8(p.wait_with_output().unwrap().stdout).unwrap();
    let q = h.join().unwrap().unwrap();
    let theirs: Vec<&str> = out.lines().collect();
    assert_eq!(theirs.len(), mine.len());
    let (mut no, mut bad) = (0, vec![]);
    for ((a, b), l) in mine.iter().zip(&theirs).zip(q.lines()) {
        no += (*b == "false") as usize;
        if a != b {
            bad.push(format!("{l}: rust {a}, lean {b}"));
        }
    }
    println!(
        "{} cases, {no} impossible, {} disagreements; full search ruled out {exhausted} more",
        mine.len(),
        bad.len()
    );
    assert!(bad.is_empty(), "{:#?}", &bad[..bad.len().min(20)]);
}
