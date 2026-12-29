//! The operations behind both the command line and the MCP server.

use crate::finding::{Input, Outcome};
use crate::{api, cert, data, doc, image, lean, ml, registry, retract, scan};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub const PLAYBOOKS: &[(&str, &str, &str)] = &[
    (
        "psychology",
        "psychology, social science, education, survey research",
        include_str!("../playbooks/psychology.md"),
    ),
    (
        "medicine",
        "clinical trials, epidemiology, public health",
        include_str!("../playbooks/medicine.md"),
    ),
    (
        "biology",
        "molecular biology, blots, microscopy, omics",
        include_str!("../playbooks/biology.md"),
    ),
    (
        "chemistry",
        "chemistry, materials, characterisation data",
        include_str!("../playbooks/chemistry.md"),
    ),
    (
        "physics",
        "physics, engineering, devices, energy",
        include_str!("../playbooks/physics.md"),
    ),
    (
        "machine-learning",
        "AI benchmarks, leaderboards, evaluation code, demos",
        include_str!("../playbooks/machine-learning.md"),
    ),
    (
        "mathematics",
        "proofs, identities, formal proofs in Lean",
        include_str!("../playbooks/mathematics.md"),
    ),
    (
        "arts",
        "art history, archaeology, history, literature, provenance",
        include_str!("../playbooks/arts.md"),
    ),
    (
        "economics",
        "economics, finance, econometrics, field experiments",
        include_str!("../playbooks/economics.md"),
    ),
    (
        "publishing",
        "peer review, citation networks, paper mills, journals",
        include_str!("../playbooks/publishing.md"),
    ),
];

pub fn playbook(name: &str) -> Result<&'static str> {
    let n = name.to_lowercase().replace([' ', '_'], "-");
    PLAYBOOKS
        .iter()
        .find(|p| {
            p.0 == n || p.1.contains(&n.replace('-', " ")) || (n.len() > 3 && p.0.starts_with(&n))
        })
        .map(|p| p.2)
        .with_context(|| {
            format!(
                "no playbook for {name}. Available: {}",
                PLAYBOOKS.iter().map(|p| p.0).collect::<Vec<_>>().join(", ")
            )
        })
}

pub fn list(discipline: Option<&str>) -> Value {
    let d = discipline.map(|d| d.to_lowercase());
    registry::CHECKS
        .iter()
        .filter(|c| d.as_ref().is_none_or(|d| c.fields.contains(&"all") || c.fields.iter().any(|f| f.contains(d.as_str()))))
        .map(|c| json!({"id": c.id, "tier": c.tier, "title": c.title, "disciplines": c.fields, "input": if c.example.is_some() { "json" } else { "file" }}))
        .collect()
}

pub fn explain(id: &str) -> Result<Value> {
    let c = registry::get(id).with_context(|| format!("no check called {id}; run `sic list`"))?;
    Ok(json!({
        "id": c.id, "title": c.title, "tier": c.tier, "disciplines": c.fields,
        "means": c.means, "innocent_explanations": c.innocent, "verify_by": c.verify,
        "fires_on_clean_controls": registry::base_rate(c.id),
        "example_input": c.example.and_then(|e| serde_json::from_str::<Value>(e).ok()),
        "command": match c.example {
            Some(e) => format!("sic check {} --json '{e}'", c.id),
            None if c.id.starts_with("proof.") => "sic lean-audit <file.lean> [--target <statement.lean>]".into(),
            None if c.id == "ml.contamination" => "sic compare --train <file> --test <file>".into(),
            None if matches!(c.id, "refs.unresolved" | "refs.mismatch") => "sic refs <paper> --online".into(),
            None => format!("sic scan <path> --only {}", c.id),
        },
    }))
}

fn ext(p: &Path) -> String {
    p.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase()
}

/// Two or more files of one kind, looking for material that should not be shared.
pub fn compare(files: &[PathBuf]) -> Result<Outcome> {
    if files.len() < 2 {
        bail!("compare needs two or more files, or --train and --test");
    }
    let mut o = Outcome::default();
    let name = |p: &Path| p.display().to_string();
    let (mut docs, mut sheets, mut pics) = (vec![], vec![], vec![]);
    for p in files {
        let e = ext(p);
        if scan::DATA.contains(&e.as_str()) {
            sheets.extend(data::load::load(p)?.into_iter().map(|mut s| {
                s.name = format!("{}:{}", name(p), s.name);
                s
            }));
            continue;
        }
        let bytes = std::fs::read(p).with_context(|| name(p))?;
        if scan::PICS.contains(&e.as_str()) {
            pics.push(image::Named {
                name: name(p),
                img: ::image::load_from_memory(&bytes).with_context(|| name(p))?,
                at: json!({"file": name(p)}),
            });
        } else {
            let mut d = doc::read(&bytes, &e, true).with_context(|| name(p))?;
            pics.extend(
                std::mem::take(&mut d.images)
                    .into_iter()
                    .map(|x| image::Named {
                        name: format!("{}:{}", name(p), x.name),
                        img: x.img,
                        at: json!({"file": name(p), "in": x.at}),
                    }),
            );
            docs.push((name(p), d));
        }
    }
    for i in 0..docs.len() {
        for j in i + 1..docs.len() {
            o.merge(doc::text::reuse(
                &docs[i].1, &docs[j].1, &docs[i].0, &docs[j].0,
            ));
        }
    }
    let sheets: Vec<_> = sheets.into_iter().map(data::compare::Ready::new).collect();
    for i in 0..sheets.len() {
        for j in i + 1..sheets.len() {
            o.merge(data::compare::check(&sheets[i], &sheets[j]));
        }
    }
    if pics.len() > 1 {
        o.merge(image::check(pics));
    }
    Ok(o)
}

pub fn contamination(train: &[PathBuf], test: &[PathBuf]) -> Result<Outcome> {
    let read = |v: &[PathBuf]| -> Result<Vec<String>> {
        let mut o = vec![];
        for p in v {
            o.extend(ml::records(p).with_context(|| p.display().to_string())?);
        }
        Ok(o)
    };
    let (a, b) = (read(train)?, read(test)?);
    if a.is_empty() || b.is_empty() {
        bail!("no records read: {} training, {} test", a.len(), b.len());
    }
    let mut o = ml::contamination(&a, &b);
    o.notes
        .push(json!({"train_items": a.len(), "test_items": b.len()}));
    Ok(o)
}

/// The cells of every table the scan can read, as printed.
pub fn tables(file: &Path) -> Result<Value> {
    let bytes = std::fs::read(file).with_context(|| format!("cannot read {}", file.display()))?;
    let ext = file.extension().and_then(|e| e.to_str()).unwrap_or("");
    let d = doc::read(&bytes, &ext.to_lowercase(), false)?;
    if d.tables.is_empty() {
        return Ok(
            json!({"tables": [], "note": "only JATS XML, HTML without merged cells and Markdown tables are read"}),
        );
    }
    Ok(json!({"tables": d.tables}))
}

/// Lists the references as an agent needs them; `online` looks each one up.
pub fn refs(file: &Path, online: bool, limit: usize, blind: bool) -> Result<Outcome> {
    let bytes = std::fs::read(file).with_context(|| file.display().to_string())?;
    let d = doc::read(&bytes, &ext(file), false)?;
    let mut o = doc::refs::check(&d);
    o.merge(retract::check(&d, blind));
    if d.refs.is_empty() {
        o.notes.push(json!({"references": "none found; for a PDF with an unusual layout, save the list as .bib or plain text under a `References` heading"}));
    } else if online {
        // the note that says to look them up has done its work
        o.skipped.retain(|s| s.check != "refs.resolve");
        o.merge(doc::refs::Online::default().check(&d.refs, limit));
        if d.refs.len() > limit {
            o.skip(
                "refs.resolve",
                format!(
                    "only the first {limit} of {} references were looked up; raise --limit",
                    d.refs.len()
                ),
            );
        }
    } else {
        o.notes.push(json!({"references": d.refs.iter().take(limit).map(|r| json!({"key": r.key, "title": r.title, "author": r.author, "year": r.year, "doi": r.doi, "arxiv": r.arxiv})).collect::<Vec<_>>()}));
        o.skip(
            "refs.unresolved",
            "offline: add --online, or look the entries up yourself",
        );
    }
    Ok(o.with_file(&file.display().to_string()))
}

/// Rebuilds Lean certificates from a saved report, or from the claims in it.
pub fn certify(report: &Value, keep: Option<&Path>) -> Result<Value> {
    let fs = report["findings"]
        .as_array()
        .context("this is not a sic report: no `findings`")?;
    let v: Vec<(&Value, String)> = fs
        .iter()
        .filter_map(|f| Some((f, f["lean"].as_str()?.to_string())))
        .collect();
    if v.is_empty() {
        bail!(
            "no Lean source in this report; produce it with --verbose, or use --certify directly"
        );
    }
    let st = cert::verify(&v.iter().map(|x| x.1.clone()).collect::<Vec<_>>(), keep)?;
    let ok = st
        .iter()
        .filter(|s| s["kernel_checked"] == json!(true))
        .count();
    Ok(
        json!({"checked": st.len(), "accepted": ok, "lean_file": keep, "results": v.iter().zip(st).map(|((f, _), s)| json!({"check": f["check"], "claim": f["claim"], "lean": s})).collect::<Vec<_>>()}),
    )
}

/// Runs every built-in example. Each must produce the finding it illustrates.
pub fn selftest() -> Value {
    let (mut bad, mut n, mut lean_src) = (vec![], 0, vec![]);
    for c in registry::CHECKS {
        // "..." marks an example that shows the shape only
        let Some(e) = c.example.filter(|e| !e.contains("...")) else {
            continue;
        };
        n += 1;
        match serde_json::from_str(e)
            .map_err(anyhow::Error::from)
            .and_then(|v| api::call(c.id, &v))
        {
            Ok(o) if o.findings.iter().any(|f| f.check == c.id) => {
                lean_src.extend(o.findings.into_iter().filter_map(|f| f.lean))
            }
            Ok(_) => bad.push(json!({"check": c.id, "problem": "its example raised nothing"})),
            Err(e) => bad.push(json!({"check": c.id, "problem": format!("{e:#}")})),
        }
    }
    let lean = match cert::verify(&lean_src, None) {
        Ok(s) => {
            json!({"certificates": s.len(), "accepted_by_kernel": s.iter().filter(|x| x["kernel_checked"] == json!(true)).count()})
        }
        Err(e) => json!({"available": false, "reason": format!("{e:#}")}),
    };
    let auditor = cert::find_lean().map(|_| {
        let f = std::env::temp_dir().join(format!("sic-selftest-{}.lean", std::process::id()));
        let r = std::fs::write(&f, "def Small (n : Nat) : Prop := n < 3\ntheorem t (n : Nat) (h : Small n) (k : 9 < n) : n = 7 := by unfold Small at h; omega\n")
            .map_err(anyhow::Error::from)
            .and_then(|_| lean_audit(&f, None, None, false, 300));
        let _ = std::fs::remove_file(&f);
        match r {
            Ok(o) if o.findings.iter().any(|x| x.check == "proof.vacuous") => json!("works"),
            Ok(o) => json!({"broken": o.skipped.first().map(|s| s.reason.clone())}),
            Err(e) => json!({"broken": format!("{e:#}")}),
        }
    });
    if auditor.as_ref().is_some_and(|a| a != &json!("works")) {
        bad.push(json!({"check": "proof.vacuous", "problem": auditor}));
    }
    let ext = doc::text::external_dir();
    json!({"ok": bad.is_empty(), "lean_auditor": auditor, "checks": registry::CHECKS.len(), "examples_run": n, "failures": bad, "lean": lean,
        "lists": {"tortured_phrases": if ext.is_some() { "full" } else { "built-in only; run `sic fetch`" }, "retractions": retract::DB.as_ref().map(|m| m.len())}})
}

pub fn lean_audit(
    file: &Path,
    target: Option<&Path>,
    project: Option<&Path>,
    trust: bool,
    timeout: u64,
) -> Result<Outcome> {
    Ok(lean::audit(&lean::Audit {
        file,
        target,
        project,
        trust,
        timeout,
    })?
    .with_file(&file.display().to_string()))
}

pub fn scan(paths: &[PathBuf], opt: &scan::Options) -> Result<(Vec<Input>, Outcome)> {
    scan::run(paths, opt)
}
