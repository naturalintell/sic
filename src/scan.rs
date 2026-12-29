//! Looks at a path, decides what it is, and runs every check that applies.

use crate::data::{compare, forensics, load, signal, xlsx};
use crate::doc::{self, Doc, refs, text};
use crate::finding::{Input, Outcome, Tier};
use crate::image;
use crate::stats::{percent, statcheck, summary, tables};
use crate::{api, cert};
use anyhow::{Context, Result};
use rayon::prelude::*;
use regex::Regex;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

#[derive(Clone, Default)]
pub struct Options {
    /// Keep only checks whose id starts with one of these.
    pub only: Vec<String>,
    pub min_tier: Option<Tier>,
    pub certify: bool,
    pub no_images: bool,
    /// Ignore what is already on record about the document itself
    pub blind: bool,
}

const DOCS: &[&str] = &[
    "pdf", "docx", "xml", "nxml", "html", "htm", "xhtml", "tex", "ltx", "txt", "md", "bib",
];
pub const DATA: &[&str] = &["csv", "tsv", "xlsx", "xlsm", "xls", "ods", "xlsb", "tab"];

pub const CODE: &[&str] = &["py", "ipynb"];
pub const PICS: &[&str] = &["jpg", "jpeg", "png", "tif", "tiff", "webp", "bmp", "gif"];

fn ext(p: &Path) -> String {
    p.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase()
}
fn known(e: &str) -> bool {
    DOCS.contains(&e)
        || DATA.contains(&e)
        || PICS.contains(&e)
        || CODE.contains(&e)
        || e == "json"
        || e == "lean"
}

pub fn expand(paths: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut v = vec![];
    for p in paths {
        if p.is_dir() {
            for e in walkdir::WalkDir::new(p).sort_by_file_name().into_iter().filter_entry(|e| e.depth() == 0 || !matches!(e.file_name().to_str(), Some(n) if n.starts_with('.') || matches!(n, "node_modules" | "target" | "__pycache__" | "venv"))).flatten() {
                if e.file_type().is_file() && known(&ext(e.path())) && (ext(e.path()) != "json" || e.file_name().to_string_lossy().ends_with("claims.json")) {
                    v.push(e.into_path());
                }
            }
        } else if p.is_file() {
            v.push(p.clone());
        } else {
            anyhow::bail!("{} does not exist", p.display());
        }
    }
    Ok(v)
}

pub fn document(d: &Doc, blind: bool) -> Outcome {
    let mut o = text::check(d);
    o.merge(refs::check(d));
    o.merge(refs::check_body(d));
    o.merge(crate::retract::check(d, blind));
    let flat = doc::Flat::new(&d.text);
    for mut x in [
        statcheck::check_text(&flat.text),
        summary::check_text(&flat.text),
        percent::check_text(&flat.text),
        crate::chem::check_text(&flat.text),
        crate::math::arithmetic(&flat.text),
    ] {
        for f in &mut x.findings {
            if let Some(i) = f.at["offset"].as_u64() {
                f.at = d.at(flat.orig(i as usize));
            }
        }
        o.merge(x);
    }
    for t in &d.tables {
        o.merge(tables::check_table(t));
        o.merge(crate::physics::solar_table(t));
    }
    if d.tables.is_empty() && !matches!(d.kind.as_str(), "bibtex") {
        o.skip("stats.table_arithmetic", "no table could be read: only JATS XML, HTML without merged cells and Markdown tables are; copy the numbers out and use `sic check stats.table_arithmetic`");
    }
    by_hand(d, &mut o);
    for n in &d.notes {
        o.notes.push(json!({"document": n}));
    }
    o
}

/// Claims the scan can see but not check, because it takes a reader to say what the numbers are.
fn by_hand(d: &Doc, o: &mut Outcome) {
    static MEAN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\bmeans?\b|^m$|\bm \(|\bs\.?d\.?\b|\u{b1}").unwrap());
    static METRIC: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)\baccuracy\b|\bprecision\b|\brecall\b|\bf1\b|\bsensitivity\b|\bspecificity\b",
        )
        .unwrap()
    });
    let label = |t: &tables::Table| {
        if t.label.is_empty() {
            "a table".into()
        } else {
            t.label.clone()
        }
    };
    let (mut means, mut metrics) = (vec![], vec![]);
    for t in &d.tables {
        let head = t.cells.iter().take(t.header_rows.max(1)).flatten();
        let first = t.cells.iter().filter_map(|r| r.first());
        let names: Vec<&String> = head.chain(first).collect();
        if names.iter().any(|s| MEAN.is_match(s)) {
            means.push(label(t));
        }
        if names.iter().filter(|s| METRIC.is_match(s)).count() >= 2 {
            metrics.push(label(t));
        }
    }
    if !means.is_empty() {
        o.skip("stats.grimmer", format!("means or SDs in {} were not tested: the scan cannot tell which are averages of whole numbers. Send mean, SD and n to `check --batch` with `stats.grimmer` (`sic tables <file>` prints the cells as JSON), and group comparisons into `stats.recompute_test`", means.join(", ")));
    }
    if !metrics.is_empty() {
        o.skip("ml.metrics", format!("the scores in {} were not tested: send each row with the class sizes to `check --batch` with `ml.metrics` (`sic tables <file>` prints the cells as JSON)", metrics.join(", ")));
    }
    let low = d.text.to_lowercase();
    if [
        "painting",
        "canvas",
        "manuscript leaf",
        "sculpture",
        "engraving",
        "pigment",
    ]
    .iter()
    .any(|w| low.contains(w))
    {
        let mut seen: Vec<&str> = crate::arts::FIRSTS
            .iter()
            .filter_map(|f| f.names.iter().find(|n| n.len() > 5 && low.contains(**n)))
            .copied()
            .collect();
        seen.dedup();
        if !seen.is_empty() {
            seen.truncate(6);
            o.skip("arts.anachronism", format!("names dated materials ({}): send them with the date claimed for the work to `check arts.anachronism`", seen.join(", ")));
        }
    }
}

impl Options {
    fn images(&self) -> bool {
        !self.no_images && self.wants("image")
    }
    /// Whether --only leaves anything to do in this family, or for this check.
    fn wants(&self, id: &str) -> bool {
        self.only.is_empty()
            || self
                .only
                .iter()
                .any(|x| x.starts_with(id) || id.starts_with(x.as_str()))
    }
}

/// Which check families a kind of file can feed. Used to skip reading files no wanted check looks at.
fn wanted(e: &str, opt: &Options) -> bool {
    let fam: &[&str] = if e == "lean" {
        &["proof"]
    } else if CODE.contains(&e) {
        &["code"]
    } else if PICS.contains(&e) {
        &["image"]
    } else if DATA.contains(&e) {
        &["data", "signal", "ml", "stats"]
    } else {
        &[
            "text", "refs", "stats", "chem", "phys", "image", "math", "ml", "graph", "record",
        ]
    };
    opt.only.is_empty()
        || opt.only.iter().any(|x| {
            let h = x.split('.').next().unwrap_or(x);
            fam.iter().any(|f| f.starts_with(h))
        })
}
const MAX_TEXT: usize = 30 << 20;

struct Part {
    input: Input,
    out: Outcome,
    sheets: Vec<load::Sheet>,
    pics: Vec<image::Named>,
}

fn one(p: &Path, opt: &Options) -> Part {
    let name = p.display().to_string();
    let e = ext(p);
    let mut inp = Input {
        path: name.clone(),
        kind: e.clone(),
        ..Default::default()
    };
    let mut o = Outcome::default();
    if !wanted(&e, opt) {
        return Part {
            input: inp,
            out: o,
            sheets: vec![],
            pics: vec![],
        };
    }
    if !DATA.contains(&e.as_str())
        && !matches!(e.as_str(), "pdf" | "docx")
        && std::fs::metadata(p).is_ok_and(|m| m.len() as usize > MAX_TEXT)
    {
        o.skip(
            "*",
            format!(
                "{name}: over {} MB of text; split it or scan the relevant part",
                MAX_TEXT >> 20
            ),
        );
        return Part {
            input: inp,
            out: o,
            sheets: vec![],
            pics: vec![],
        };
    }
    let bytes = match std::fs::read(p) {
        Ok(b) => b,
        Err(x) => {
            o.skip("*", format!("{name}: {x}"));
            return Part {
                input: inp,
                out: o,
                sheets: vec![],
                pics: vec![],
            };
        }
    };
    inp.sha256 = hex(&bytes);
    inp.bytes = bytes.len() as u64;
    let (mut sheets, mut pics) = (vec![], vec![]);
    let r: Result<()> = (|| {
        if DATA.contains(&e.as_str()) {
            inp.kind = "data".into();
            let v = load::load(p)?;
            for s in &v {
                if opt.wants("data.") {
                    o.merge(forensics::check_sheet(s));
                }
                if opt.wants("signal.")
                    && let Some(x) = signal::check_sheet(s)
                {
                    o.merge(x);
                }
            }
            if matches!(e.as_str(), "xlsx" | "xlsm") {
                o.merge(xlsx::check(&bytes)?);
            }
            sheets = v;
        } else if e == "json" {
            inp.kind = "claims".into();
            o.merge(api::batch(
                &serde_json::from_slice(&bytes).context("not valid JSON")?,
            )?);
        } else if CODE.contains(&e.as_str()) {
            inp.kind = "code".into();
            if crate::code::is_unit_test(&name) {
                return Ok(());
            }
            o.merge(crate::code::check_source(
                &String::from_utf8_lossy(&bytes),
                e == "ipynb",
            ));
        } else if e == "lean" {
            inp.kind = "lean".into();
            o.merge(crate::lean::check_source(&String::from_utf8_lossy(&bytes)));
            o.skip(
                "proof.axioms",
                "only the source was read; `sic lean-audit <file>` compiles and checks it",
            );
        } else if PICS.contains(&e.as_str()) {
            inp.kind = "image".into();
            if opt.images() {
                let file = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("image")
                    .to_string();
                o.merge(image::metadata(&bytes, &file));
                let img = ::image::load_from_memory(&bytes).context("cannot decode this image")?;
                pics.push(image::Named {
                    name: file,
                    img,
                    at: json!({"file": name}),
                });
            }
        } else {
            let mut d = doc::read(&bytes, &e, opt.images())?;
            inp.kind = d.kind.clone();
            pics.extend(
                std::mem::take(&mut d.images)
                    .into_iter()
                    .map(|x| image::Named {
                        name: x.name,
                        img: x.img,
                        at: json!({"file": name, "in": x.at}),
                    }),
            );
            o.merge(document(&d, opt.blind));
        }
        Ok(())
    })();
    if let Err(x) = r {
        o.skip("*", format!("{name}: {x:#}"));
    }
    Part {
        input: inp,
        out: o.with_file(&name),
        sheets,
        pics,
    }
}

fn hex(b: &[u8]) -> String {
    Sha256::digest(b)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Path, size and hash of files a command read, so that a report can say exactly what was checked.
pub fn inputs<P: AsRef<Path>>(files: &[P]) -> Vec<Input> {
    let read = |p: &P| {
        let b = std::fs::read(p).ok()?;
        Some(Input {
            path: p.as_ref().display().to_string(),
            kind: ext(p.as_ref()),
            sha256: hex(&b),
            bytes: b.len() as u64,
        })
    };
    files.iter().filter_map(read).collect()
}

pub fn run(paths: &[PathBuf], opt: &Options) -> Result<(Vec<Input>, Outcome)> {
    let files = expand(paths)?;
    let res: Vec<_> = files.par_iter().map(|p| one(p, opt)).collect();
    let mut inputs = vec![];
    let mut o = Outcome::default();
    let mut all: Vec<load::Sheet> = vec![];
    let mut pics = vec![];
    for r in res {
        inputs.push(r.input);
        o.merge(r.out);
        all.extend(r.sheets);
        pics.extend(r.pics);
    }
    let before = o.findings.len();
    if opt.wants("image.erased_patch") {
        for x in pics.par_iter().map(image::erased).collect::<Vec<_>>() {
            o.merge(x);
        }
    }
    if !pics.is_empty() && (opt.wants("image.copy_move") || opt.wants("image.duplicate")) {
        o.merge(image::check(pics));
    }
    // every finding names its file at the top level
    for f in &mut o.findings[before..] {
        f.file = [&f.at["source"], &f.at["source_a"]]
            .iter()
            .find_map(|s| s["file"].as_str().map(str::to_string));
    }
    if opt.wants("data.") && (2..=12).contains(&all.len()) {
        let all: Vec<_> = all.into_iter().map(compare::Ready::new).collect();
        for i in 0..all.len() {
            for j in i + 1..all.len() {
                o.merge(compare::check(&all[i], &all[j]));
            }
        }
    }
    finish(&mut o, opt);
    Ok((inputs, o))
}

/// Applies filters and, when asked, sends every proof to the Lean kernel.
/// The same claim twice in one file (abstract and results, say) is one finding.
fn merge_repeats(o: &mut Outcome) {
    let mut at: std::collections::HashMap<(String, Option<String>, String), usize> =
        Default::default();
    let mut out: Vec<crate::finding::Finding> = vec![];
    for f in std::mem::take(&mut o.findings) {
        match at.entry((f.check.clone(), f.file.clone(), f.claim.clone())) {
            std::collections::hash_map::Entry::Occupied(e) => {
                let g = &mut out[*e.get()];
                if !g.at.is_object() {
                    g.at = json!({});
                }
                match g.at.get_mut("also").and_then(|a| a.as_array_mut()) {
                    Some(a) => a.push(f.at),
                    None => g.at["also"] = json!([f.at]),
                }
            }
            std::collections::hash_map::Entry::Vacant(e) => {
                e.insert(out.len());
                out.push(f);
            }
        }
    }
    o.findings = out;
}

pub fn finish(o: &mut Outcome, opt: &Options) {
    let keep =
        |id: &str| opt.only.is_empty() || opt.only.iter().any(|p| id.starts_with(p.as_str()));
    o.findings.retain(|f| keep(&f.check));
    o.ran.retain(|k, _| keep(k));
    o.skipped.retain(|s| keep(&s.check) || s.check == "*");
    // the same skip reason once per file is enough
    let mut seen = std::collections::HashSet::new();
    o.skipped
        .retain(|s| seen.insert((s.check.clone(), s.reason.clone(), s.file.clone())));
    merge_repeats(o);
    // "proof" means that a certificate exists. A search that is too large for one is a recomputation.
    for f in &mut o.findings {
        if f.tier == Tier::Proof && f.lean.is_none() && !f.check.starts_with("proof.") {
            f.tier = Tier::Recomputed;
        }
    }
    if opt.certify {
        certify(o);
    }
    o.findings
        .retain(|f| opt.min_tier.is_none_or(|t| f.tier >= t));
}

fn certify(o: &mut Outcome) {
    {
        let ix: Vec<usize> = (0..o.findings.len())
            .filter(|&i| o.findings[i].lean.is_some())
            .collect();
        if ix.is_empty() {
            return;
        }
        let bodies: Vec<String> = ix
            .iter()
            .map(|&i| o.findings[i].lean.clone().unwrap())
            .collect();
        match cert::verify(&bodies, None) {
            Ok(st) => {
                for (i, s) in ix.into_iter().zip(st) {
                    let f = &mut o.findings[i];
                    if s["kernel_checked"] != json!(true) {
                        f.tier = Tier::Recomputed;
                    }
                    if f.evidence.is_null() {
                        f.evidence = json!({});
                    }
                    f.evidence["lean"] = s;
                }
            }
            Err(e) => {
                // asked for a kernel check and did not get one: do not claim more than was done
                for i in ix {
                    o.findings[i].tier = Tier::Recomputed;
                }
                o.skip("lean.certify", format!("{e:#}"))
            }
        }
    }
}
