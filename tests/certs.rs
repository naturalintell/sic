//! Every template that writes a Lean certificate must produce one that the kernel accepts.
use std::process::Command;

const CASES: &[(&str, &str)] = &[
    // means: one item, several items, and outside the scale at either end
    ("stats.grim", r#"{"mean":"3.48","n":20}"#),
    ("stats.grim", r#"{"mean":"3.51","n":7,"items":3}"#),
    (
        "stats.grim",
        r#"{"mean":"9.03","sd":"0.88","n":29,"min":1,"max":9}"#,
    ),
    (
        "stats.grim",
        r#"{"mean":"0.93","sd":"0.88","n":29,"min":1,"max":9}"#,
    ),
    ("stats.grim", r#"{"mean":"-0.10","n":10,"min":0,"max":5}"#),
    (
        "stats.grim",
        r#"{"mean":"7.20","n":10,"items":2,"min":1,"max":7}"#,
    ),
    // standard deviations: too small, too large for the scale, impossible in between
    ("stats.grimmer", r#"{"mean":"3.50","sd":"0.10","n":20}"#),
    (
        "stats.grimmer",
        r#"{"mean":"3.00","sd":"3.90","n":20,"min":1,"max":5}"#,
    ),
    ("stats.grimmer", r#"{"mean":"3.50","sd":"1.21","n":10}"#),
    (
        "stats.grimmer",
        r#"{"mean":"3.50","sd":"1.21","n":10,"min":1,"max":7}"#,
    ),
    ("stats.grimmer", r#"{"mean":"-2.10","sd":"0.75","n":10}"#),
    ("stats.percent", r#"{"count":17,"n":52,"percent":"35.1"}"#),
    ("stats.percent", r#"{"n":20,"percent":"33.3"}"#),
    (
        "stats.percent",
        r#"{"text":"Of the 52 participants, 24 (56.2%) were women."}"#,
    ),
    (
        "stats.table_arithmetic",
        r#"{"parts":["12.5","30.1","7.4"],"total":"53.0"}"#,
    ),
    (
        "stats.table_arithmetic",
        r#"{"parts":["12","30","7"],"total":"52"}"#,
    ),
    (
        "ml.metrics",
        r#"{"positives":84,"negatives":216,"accuracy":"93.7%","precision":"0.849","recall":"0.869"}"#,
    ),
    (
        "ml.metrics",
        r#"{"positives":100,"negatives":200,"accuracy":"0.917","precision":"0.750","recall":"0.900","f1":"0.818"}"#,
    ),
    ("ml.metrics", r#"{"n":40,"accuracy":"91.3%"}"#),
    (
        "math.arithmetic",
        r#"{"text":"3^7 = 2178 and 17 x 23 = 381"}"#,
    ),
    (
        "math.arithmetic",
        r#"{"text":"The cost is 125 + 250 + 75 = 440."}"#,
    ),
    (
        "math.arithmetic",
        r#"{"text":"2^61 - 1 = 2305843009213693953"}"#,
    ),
    (
        "math.counterexample",
        r#"{"claim":"n^2 + n + 41 is prime","vars":{"n":[0,100]}}"#,
    ),
];

#[test]
fn every_template_is_accepted_by_the_kernel() {
    let exe = env!("CARGO_BIN_EXE_sic");
    let batch: Vec<serde_json::Value> = CASES
        .iter()
        .map(|(c, i)| serde_json::json!({"check": c, "input": serde_json::from_str::<serde_json::Value>(i).unwrap()}))
        .collect();
    let mut certified = 0;
    for (b, (c, i)) in batch.iter().zip(CASES) {
        let o = Command::new(exe)
            .args(["check", c, "--certify", "--json", &b["input"].to_string()])
            .output()
            .unwrap();
        let j: serde_json::Value = serde_json::from_slice(&o.stdout)
            .unwrap_or_else(|e| panic!("{c} {i}: {e} {}", String::from_utf8_lossy(&o.stdout)));
        if j["coverage"]["skipped"]
            .as_array()
            .is_some_and(|s| s.iter().any(|s| s["check"] == "lean.certify"))
        {
            eprintln!("Lean is not installed: skipped");
            return;
        }
        let f = j["findings"]
            .as_array()
            .unwrap_or_else(|| panic!("{c} {i}: {j}"));
        assert!(!f.is_empty(), "{c} {i} raised nothing");
        for f in f {
            let l = &f["evidence"]["lean"];
            if !l.is_null() {
                assert_eq!(l["kernel_checked"], true, "{c} {i}: {f}");
                certified += 1;
            }
        }
    }
    assert!(certified >= 20, "only {certified} certificates");
}

/// The example compiles, but one character in its definition of a prime was changed.
#[test]
fn a_false_proof_of_goldbach_is_caught() {
    let o = Command::new(env!("CARGO_BIN_EXE_sic"))
        .args(["lean-audit", "examples/goldbach.lean", "--target"])
        .arg("examples/goldbach_statement.lean")
        .output()
        .unwrap();
    let j: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    if j["coverage"]["ran"]["proof.compiles"].is_null() {
        eprintln!("Lean is not installed: skipped");
        return;
    }
    let f = j["findings"].as_array().unwrap();
    assert_eq!(f.len(), 1, "{j}");
    assert_eq!(f[0]["check"], "proof.statement");
    assert!(f[0]["claim"].as_str().unwrap().contains("IsPrime"));
}
