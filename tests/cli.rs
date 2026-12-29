//! The binary as an agent uses it.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_sic");

fn run(args: &[&str], env: &[(&str, &str)]) -> Value {
    let o = Command::new(BIN)
        .args(args)
        .envs(env.iter().copied())
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    serde_json::from_slice(&o.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&o.stdout)))
}
fn checks(v: &Value) -> Vec<&str> {
    v["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["check"].as_str().unwrap())
        .collect()
}

#[test]
fn scan_finds_what_was_planted_in_the_examples() {
    let v = run(&["scan", "examples", "--max-findings", "100"], &[]);
    assert_eq!(v["triage"], "strong_signals");
    let c = checks(&v);
    for want in [
        "text.hidden_prompt",
        "text.tortured_phrases",
        "text.llm_residue",
        "stats.pvalue",
        "stats.percent",
        "refs.impossible",
        "math.arithmetic",
        "data.duplicate_rows",
        "image.duplicate",
        "signal.noise_clone",
        "data.xlsx_calcchain",
        "graph.review_ring",
        "ml.metrics",
        "code.failure_as_success",
        "stats.grim",
        "math.counterexample",
        "phys.limit",
        "arts.anachronism",
    ] {
        assert!(c.contains(&want), "{want} missing from {c:?}");
    }
    // every finding comes with its innocent explanations and a way to verify it
    for id in &c {
        assert!(
            v["guidance"][id]["innocent_explanations"]
                .as_array()
                .is_some_and(|a| !a.is_empty()),
            "{id}"
        );
        assert!(v["guidance"][id]["verify_by"].is_string());
    }
    // the correct entry in claims.json stays quiet
    assert!(!v["findings"].to_string().contains("this one is fine"));
}

/// The same files must give the same report, byte for byte, and commands name and hash what they read.
#[test]
fn reports_repeat_exactly() {
    let one = run(&["scan", "examples", "--verbose"], &[]);
    for _ in 0..4 {
        assert_eq!(one, run(&["scan", "examples", "--verbose"], &[]));
    }
    // no file with an untested claim goes unnamed
    let d = std::env::temp_dir().join(format!("sic-skip-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    for n in ["a.html", "b.html"] {
        std::fs::write(d.join(n), "<table><tr><th>Item</th><th>Mean</th><th>SD</th></tr><tr><td>x</td><td>3.10</td><td>1.00</td></tr></table>").unwrap();
    }
    let v = run(&["scan", d.to_str().unwrap()], &[]);
    let s = v["coverage"]["skipped"].as_array().unwrap();
    let g = s.iter().find(|s| s["check"] == "stats.grimmer").unwrap();
    assert_eq!(g["files"].as_array().unwrap().len(), 2, "{g}");
    let t = run(&["tables", d.join("a.html").to_str().unwrap()], &[]);
    assert_eq!(t["tables"][0]["cells"][1][1], "3.10");
    std::fs::remove_dir_all(&d).unwrap();
    // the cap never hides a whole check
    let all = run(&["scan", "examples"], &[]);
    let few = run(&["scan", "examples", "--max-findings", "12"], &[]);
    let kinds = |v: &Value| {
        let mut k: Vec<String> = v["findings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["check"].to_string())
            .collect();
        k.sort();
        k.dedup();
        k
    };
    assert!(kinds(&all).len() > 5);
    assert_eq!(kinds(&all).len().min(12), kinds(&few).len());
    let v = run(&["compare", "README.md", "AGENTS.md"], &[]);
    assert_eq!(v["inputs"].as_array().unwrap().len(), 2);
    assert_eq!(v["inputs"][0]["sha256"].as_str().unwrap().len(), 64);
}

#[test]
fn errors_are_json_and_say_what_to_do() {
    let v = run(&["check", "stats.grimm", "--json", "{}"], &[]);
    assert!(
        v["error"]
            .as_str()
            .unwrap()
            .contains("Did you mean stats.grim"),
        "{v}"
    );
    let v = run(
        &["check", "stats.grim", "--json", "{\"mean\":\"3.5\"}"],
        &[],
    );
    assert!(v["error"].as_str().unwrap().contains("Example"), "{v}");
    assert!(run(&["scan", "no/such/file"], &[])["error"].is_string());
}

/// A stand-in for Crossref and arXiv.
fn registry() -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        let mut asked = 0;
        for s in l.incoming().flatten() {
            asked += 1;
            let mut r = BufReader::new(s);
            let mut line = String::new();
            r.read_line(&mut line).unwrap();
            loop {
                let mut h = String::new();
                if r.read_line(&mut h).unwrap() == 0 || h == "\r\n" {
                    break;
                }
            }
            // the first request is refused as too fast, as the real services do
            let (code, body) = if asked == 1 {
                (429, String::new())
            } else if line.contains("filter=") {
                (200, json!({"message": {"items": [{"title": ["Trial of a new drug"], "subtitle": ["results after two years of treatment"], "DOI": "10.1000/BATCH"}]}}).to_string())
            } else if line.contains("id_list=1706.03762") {
                (200, "<feed><entry><id>http://arxiv.org/abs/1706.03762v7</id><title>Attention Is All You Need</title></entry></feed>".into())
            } else if line.contains("/handles/10.11501/jalc") {
                (200, json!({"responseCode": 1}).to_string())
            } else if line.contains("/handles/") {
                (404, json!({"responseCode": 100}).to_string())
            } else if line.contains("/works/10.11501/jalc/agency") {
                (
                    200,
                    json!({"message": {"agency": {"id": "jalc", "label": "JaLC"}}}).to_string(),
                )
            } else if line.contains("/works/10.1000/real") {
                (200, json!({"message": {"title": ["A study of real things in large groups"], "DOI": "10.1000/real"}}).to_string())
            } else if line.contains("/works/10.1000/es") {
                (200, json!({"message": {"title": ["Cuantificación de la fibrosis hepática"], "DOI": "10.1000/es", "author": [{"family": "Berzigotti"}], "issued": {"date-parts": [[2018, 1]]}}}).to_string())
            } else if line.contains("/works/10.1000/math") {
                (200, json!({"message": {"title": ["Cascade models with infinite<mml:math xmlns:mml=\"http://www.w3.org/1998/Math/MathML\" display=\"inline\"><mml:mrow><mml:mn>1</mml:mn></mml:mrow></mml:math>noise"], "DOI": "10.1000/math"}}).to_string())
            } else if line.contains("/works/10.1000/other") {
                (200, json!({"message": {"title": ["Seismic response of masonry dams"], "DOI": "10.1000/other"}}).to_string())
            } else if line.contains("/works?") {
                (200, json!({"message": {"items": [{"title": ["Butterflies of the Northern Plains"], "DOI": "10.1/x"}, {"title": ["Social psychology"], "DOI": "10.1/y"}]}}).to_string())
            } else {
                (404, "Resource not found.".into())
            };
            let mut s = r.into_inner();
            let _ = write!(
                s,
                "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    url
}

#[test]
fn online_references() {
    let f = std::env::temp_dir().join(format!("sic-refs-{}.bib", std::process::id()));
    std::fs::write(&f, "@article{good, title={A study of real things in large groups}, author={Smith, A}, year=2019, doi={10.1000/real}}\n@article{ghost, title={A paper that was never written at all}, author={Doe, C}, year=2020, doi={10.1000/ghost}}\n@article{swap, title={Trust and cooperation among young adults}, author={Poe, E}, year=2021, doi={10.1000/other}}\n@article{nodoi, title={Entirely imaginary results about nothing whatsoever}, author={Roe, R}, journal={Journal of Social Psychology}, year=2018}\n@article{batch, title={Trial of a new drug: results after two years of treatment}, author={Lee, K}, year=2016, doi={10.1000/batch}}\n@article{jalc, title={A Japanese thesis about rivers}, author={Sato, K}, year=2001, doi={10.11501/jalc}}\n@article{typo, title={Butterflies of the Northern Plains}, author={Lee, K}, year=2016, doi={10.1000/typo}}\n@article{acm, title={A paper about learning from data}, author={Lee, K}, year=2017, doi={10.5555/3295222.1}}\n@article{math, title={Cascade models with infinite 1/f noise}, author={Lee, K}, year=2013, doi={10.1000/math}}\n@article{spanish, title={Imaging biomarkers in liver fibrosis}, author={Berzigotti, A}, year=2018, doi={10.1000/es}}\n@article{later, title={Imaging biomarkers in liver fibrosis}, author={Berzigotti, A}, year=2008, doi={10.1000/es}}\n@article{arx, title={Attention is all you need}, author={Vaswani, A}, year=2017, journal={arXiv preprint arXiv:1706.03762}}\n").unwrap();
    let u = registry();
    let look = |handles: String| {
        run(
            &["refs", f.to_str().unwrap(), "--online"],
            &[
                ("SIC_CROSSREF", &u),
                ("SIC_ARXIV", &format!("{u}/arxiv")),
                ("SIC_DOI", &handles),
                ("NO_PROXY", "127.0.0.1"),
                ("no_proxy", "127.0.0.1"),
            ],
        )
    };
    let v = look(format!("{u}/handles"));
    let of = |v: &Value, key: &str| -> Vec<String> {
        v["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["at"]["reference"] == key)
            .map(|f| f["severity"].as_str().unwrap().to_string())
            .collect()
    };
    // invented DOI and title; a slip in the DOI of a real work; a DOI kept by another agency
    assert_eq!(of(&v, "ghost"), ["medium"]);
    assert_eq!(of(&v, "typo"), ["low"]);
    // another title by the same first author: a translation, or at most a wrong identifier
    assert_eq!(of(&v, "spanish"), ["low"]);
    assert_eq!(of(&v, "later"), ["medium"]);
    assert_eq!(of(&v, "swap"), ["high"]);
    assert!(of(&v, "jalc").is_empty());
    // when doi.org cannot be reached, nothing is said to be unregistered
    let w = look("http://127.0.0.1:9/handles".into());
    assert_eq!(of(&w, "ghost"), ["medium"]);
    assert!(of(&w, "jalc").is_empty());
    assert!(
        !w["findings"].to_string().contains("is not registered"),
        "{w}"
    );
    std::fs::remove_file(&f).unwrap();
    let st: Vec<(&str, &str)> = v["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find_map(|n| n["references"].as_array())
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["reference"].as_str().unwrap(),
                r["status"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        st,
        [
            ("good", "ok"),
            ("ghost", "id_not_found"),
            ("swap", "id_points_elsewhere"),
            ("nodoi", "no_match"),
            ("batch", "ok"),
            ("jalc", "exists_not_in_crossref"),
            ("typo", "id_not_found"),
            ("acm", "no_match"),
            ("math", "ok"),
            ("spanish", "title_differs"),
            ("later", "title_differs"),
            ("arx", "ok")
        ]
    );
    let skipped = v["coverage"]["skipped"].to_string();
    assert!(!skipped.contains("needs the network"), "{skipped}");
    assert!(checks(&v).contains(&"refs.unresolved") && checks(&v).contains(&"refs.mismatch"));
}

#[test]
fn mcp_session() {
    let mut p = Command::new(BIN)
        .arg("mcp")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut i = p.stdin.take().unwrap();
    for m in [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"0"}}}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"sic_check","arguments":{"claims":[{"check":"math.arithmetic","input":{"text":"Since 91 is prime, we stop."}}]}}}),
        json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"sic_scan","arguments":{"paths":["/no/such/file"]}}}),
        json!({"jsonrpc":"2.0","id":5,"method":"nope"}),
    ] {
        writeln!(i, "{m}").unwrap();
    }
    drop(i);
    let mut s = String::new();
    p.stdout.take().unwrap().read_to_string(&mut s).unwrap();
    p.wait().unwrap();
    let r: Vec<Value> = s
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(
        r.iter()
            .map(|x| x["id"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        [1, 2, 3, 4, 5]
    );
    assert_eq!(r[0]["result"]["serverInfo"]["name"], "sic");
    assert!(
        r[1]["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["inputSchema"]["type"] == "object")
    );
    assert!(
        r[2]["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("91 is not prime")
    );
    assert_eq!(r[3]["result"]["isError"], true);
    assert_eq!(r[4]["error"]["code"], -32601);
}
