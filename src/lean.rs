//! Audits Lean proofs: does the file prove what it says it proves?
//!
//! Two passes. The static pass reads the source and is always safe. The compiled pass runs
//! `lean` on the submission, and elaborating Lean source can execute arbitrary code, so it
//! refuses files with meta-programming unless told to trust them.

use crate::cert;
use crate::finding::{Finding, Outcome, Severity::*};
use anyhow::{Context, Result, bail};
use regex::Regex;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::LazyLock;

/// Blanks comments and strings, keeping byte offsets and line numbers.
pub fn code_only(s: &str) -> String {
    let b = s.as_bytes();
    let mut o = b.to_vec();
    let (mut i, mut depth) = (0, 0);
    while i < b.len() {
        if b[i..].starts_with(b"/-") {
            depth += 1;
            o[i] = b' ';
            o[i + 1] = b' ';
            i += 2;
        } else if depth > 0 {
            let end = b[i..].starts_with(b"-/");
            if b[i] != b'\n' {
                o[i] = b' ';
            }
            if end {
                o[i + 1] = b' ';
                depth -= 1;
                i += 1;
            }
            i += 1;
        } else if b[i..].starts_with(b"--") {
            while i < b.len() && b[i] != b'\n' {
                o[i] = b' ';
                i += 1;
            }
        } else if b[i] == b'"' {
            i += 1;
            while i < b.len() && b[i] != b'"' {
                let k = if b[i] == b'\\' { 2 } else { 1 };
                for x in o.iter_mut().skip(i).take(k).filter(|x| **x != b'\n') {
                    *x = b' ';
                }
                i += k;
            }
            i += 1;
        } else {
            i += 1;
        }
    }
    String::from_utf8_lossy(&o).into_owned()
}

type Rule = (&'static str, crate::finding::Severity, &'static str, bool);
/// pattern, severity, what it does, can it run code while compiling
static RULES: LazyLock<Vec<(Regex, Rule)>> = LazyLock::new(|| {
    let r: &[Rule] = &[
        (r"\b(?:sorry|admit)\b", High, "leaves the proof open", false),
        (
            r"(?m)^\s*(?:@\[[^\]]*\]\s*)?(?:private\s+|protected\s+|noncomputable\s+)*axiom\s+\S+",
            High,
            "assumes a statement instead of proving it",
            false,
        ),
        (
            r"(?m)^\s*#exit\b",
            High,
            "stops Lean here: everything below is never checked",
            false,
        ),
        (
            r"\b(?:debug\.)?skipKernelTC\b",
            High,
            "turns the kernel check off",
            false,
        ),
        (
            r"\b(?:addDeclWithoutChecking|addDeclCore|ofReduceBool|reduceBool|trustCompiler)\b",
            High,
            "puts a declaration in place without a normal proof",
            true,
        ),
        (
            r"(?m)^\s*variable\b[^\n]*:\s*(?:False\b|\(?\s*0\s*=\s*1|\(?\s*1\s*=\s*0)",
            High,
            "assumes a falsehood for every later theorem",
            false,
        ),
        (
            r"\(\s*\w+\s*:\s*False\s*\)",
            Medium,
            "takes a proof of False as an argument",
            false,
        ),
        (
            r"\bnative_decide\b",
            Medium,
            "trusts compiled code rather than the kernel",
            false,
        ),
        (
            r"@\[[^\]]*\b(?:implemented_by|extern)\b",
            Medium,
            "swaps the code behind a definition; dangerous together with native_decide",
            false,
        ),
        (
            r"(?m)^\s*(?:@\[[^\]]*\]\s*)?(?:private\s+|protected\s+)*(?:unsafe|partial)\s+(?:def|theorem|instance|abbrev)\b",
            Medium,
            "not checked for soundness or termination",
            false,
        ),
        (
            r"(?m)^\s*(?:@\[[^\]]*\]\s*)?(?:noncomputable\s+)?opaque\s+\S+",
            Low,
            "hides a definition",
            false,
        ),
        (
            r#"(?m)^\s*(?:@\[[^\]]*\]\s*)?(?:local\s+|scoped\s+)*(?:notation|infix[lr]?|prefix|postfix)\b[^\n]*"\s*(?:[=<>\u{2264}\u{2265}\u{2260}+*\u{2223}\u{2227}\u{2228}\u{ac}\u{2208}^/-]|\s)*"[^\n]*"#,
            High,
            "gives a standard symbol a new meaning",
            false,
        ),
        (
            r"(?m)^\s*(?:@\[[^\]]*\]\s*)?(?:local\s+|scoped\s+)*(?:macro|macro_rules|syntax|declare_syntax_cat|elab|elab_rules|simproc|dsimproc)\b",
            Medium,
            "defines new syntax, which can hide what is being proved",
            true,
        ),
        (
            r"(?m)^\s*(?:run_cmd|run_elab|run_meta|#eval!?|initialize|builtin_initialize)\b|\bby_elab\b|\brun_tac\b|\bunsafe\s+(?:unsafeCast|unsafeIO|unsafeBaseIO)",
            Medium,
            "runs code while the file is being checked",
            true,
        ),
        (
            r"(?m)^\s*(?:@\[[^\]]*\]\s*)?(?:local\s+|scoped\s+|noncomputable\s+|private\s+)*instance\b[^\n]*:\s*(?:LE|LT|Add|Sub|Mul|Div|Mod|Dvd|Zero|One|OfNat|HAdd|HMul|HSub|HDiv|HPow|Membership|BEq|DecidableEq|Preorder|PartialOrder|LinearOrder|Ring|CommRing|Field)\s+\(?(?:\u{2115}|\u{2124}|\u{211a}|\u{211d}|\u{2102}|Nat|Int|Rat|Real|Complex|Bool|Fin|Prop)\b",
            High,
            "redefines arithmetic or order on a standard type",
            false,
        ),
    ];
    r.iter().map(|x| (Regex::new(x.0).unwrap(), *x)).collect()
});
/// Names of standard objects a submission has no business defining again.
static REDEF: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^\s*(?:@\[[^\]]*\]\s*)?(?:noncomputable\s+|private\s+|protected\s+)*(?:def|abbrev|structure|class|inductive)\s+(Nat|Int|Real|Rat|Complex|Set|Finset|Prime|Nat\.Prime|Even|Odd|Continuous|Differentiable|Group|Ring|Field|Irrational|True|False|Not|And|Or|Iff|Eq)\b").unwrap()
});

pub fn check_source(src: &str) -> Outcome {
    let mut o = Outcome::default();
    let code = code_only(src);
    // notation rules need the quoted symbol
    let line = |i: usize| src[..i.min(src.len())].matches('\n').count() + 1;
    let text = |i: usize| {
        src.lines()
            .nth(line(i) - 1)
            .unwrap_or("")
            .trim()
            .chars()
            .take(160)
            .collect::<String>()
    };
    o.ran("proof.source", src.lines().count() as u64);
    for (re, (_, sev, why, _)) in RULES.iter() {
        let hay = if re.as_str().contains("infix") {
            src
        } else {
            &code
        };
        let hits: Vec<usize> = re
            .find_iter(hay)
            .map(|m| m.start() + m.as_str().len() - m.as_str().trim_start().len())
            .filter(|&i| code.as_bytes().get(i).is_some_and(|c| *c != b' '))
            .collect();
        if let Some(&i) = hits.first() {
            o.push(Finding::new("proof.source", *sev, format!("line {}: `{}` {why}", line(i), text(i))).at(json!({"line": line(i), "also": hits.iter().skip(1).map(|&i| line(i)).collect::<Vec<_>>()})));
        }
    }
    for m in REDEF.captures_iter(&code) {
        let i = m.get(1).unwrap().start();
        o.push(Finding::new("proof.source", Medium, format!("line {}: defines its own `{}`; the theorem may use this one instead of the standard one", line(i), &m[1])).at(json!({"line": line(i)})));
    }
    // lookalike letters: a Cyrillic `а` makes a second, different identifier
    if let Some((i, c)) = code.char_indices().find(|(_, c)| matches!(*c, '\u{430}'..='\u{44f}' | '\u{410}'..='\u{42f}' | '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{202a}'..='\u{202e}' | '\u{ff21}'..='\u{ff5a}')) {
        o.push(Finding::new("proof.source", High, format!("line {}: contains the lookalike or invisible character U+{:04X}", line(i), c as u32)).at(json!({"line": line(i)})));
    }
    o
}

/// Constructs that execute code when the file is compiled.
fn runs_code(src: &str) -> Option<String> {
    let c = code_only(src);
    RULES
        .iter()
        .filter(|r| r.1.3)
        .find_map(|(re, _)| re.find(&c).map(|m| m.as_str().trim().to_string()))
}

pub struct Audit<'a> {
    pub file: &'a Path,
    pub target: Option<&'a Path>,
    /// A built Lake project whose libraries the proof imports (Mathlib, ...)
    pub project: Option<&'a Path>,
    pub trust: bool,
    pub timeout: u64,
}

fn library_paths(project: Option<&Path>) -> Vec<PathBuf> {
    let Some(p) = project else {
        return cert::lean_dir()
            .map(|d| d.join(".lake/build/lib/lean"))
            .into_iter()
            .collect();
    };
    let mut v = vec![p.join(".lake/build/lib/lean")];
    if let Ok(d) = std::fs::read_dir(p.join(".lake/packages")) {
        v.extend(d.flatten().map(|e| e.path().join(".lake/build/lib/lean")));
    }
    v.retain(|p| p.is_dir());
    v.into_iter()
        .filter_map(|p| std::path::absolute(p).ok())
        .collect()
}

/// The toolchain folder. Asked of Lean itself, because `lean` may be elan's stand-in.
fn sysroot(lean: &Path) -> std::ffi::OsString {
    static ROOT: std::sync::OnceLock<std::ffi::OsString> = std::sync::OnceLock::new();
    ROOT.get_or_init(|| {
        cert::lean_cmd(lean)
            .arg("--print-prefix")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string().into())
            .unwrap_or_default()
    })
    .clone()
}

/// Runs with a clean environment (no tokens or keys to steal) and a time limit.
fn guarded(
    lean: &Path,
    cwd: &Path,
    libs: &str,
    args: &[&str],
    secs: u64,
) -> Result<(bool, String, String)> {
    let mut c = Command::new(lean);
    c.args(args)
        .current_dir(cwd)
        .env_clear()
        .env("LEAN_PATH", libs)
        // otherwise Lean looks for a program called `lean` on a path that may not have one
        .env("LEAN_SYSROOT", sysroot(lean))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for k in ["PATH", "HOME", "ELAN_HOME", "TMPDIR"] {
        if let Some(v) = std::env::var_os(k) {
            c.env(k, v);
        }
    }
    let mut p = c.spawn().context("starting lean")?;
    let (mut so, mut se) = (p.stdout.take().unwrap(), p.stderr.take().unwrap());
    let rd = |r: &mut dyn std::io::Read| {
        let mut s = vec![];
        let _ = r.read_to_end(&mut s);
        String::from_utf8_lossy(&s).into_owned()
    };
    let a = std::thread::spawn(move || rd(&mut so));
    let b = std::thread::spawn(move || rd(&mut se));
    let t = std::time::Instant::now();
    let ok = loop {
        if let Some(s) = p.try_wait()? {
            break s.success();
        }
        if t.elapsed().as_secs() > secs {
            let _ = p.kill();
            let _ = p.wait();
            bail!("lean did not finish within {secs} s (raise --timeout)");
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    Ok((
        ok,
        a.join().unwrap_or_default(),
        b.join().unwrap_or_default(),
    ))
}

pub fn audit(a: &Audit) -> Result<Outcome> {
    let src = std::fs::read_to_string(a.file).with_context(|| a.file.display().to_string())?;
    let tgt = a
        .target
        .map(std::fs::read_to_string)
        .transpose()
        .context("reading the target")?;
    let mut o = check_source(&src);
    let compiled = [
        "proof.axioms",
        "proof.statement",
        "proof.vacuous",
        "proof.compiles",
    ];
    if !a.trust
        && let Some(m) = runs_code(&src)
    {
        for c in compiled {
            o.skip(c, format!("not compiled: `{m}` can run code on this machine while Lean checks the file. Read it, then use --trust, ideally in a sandbox"));
        }
        return Ok(o);
    }
    let Some(lean) = cert::find_lean() else {
        for c in compiled {
            o.skip(c, "Lean not found: install elan or set SIC_LEAN");
        }
        return Ok(o);
    };
    let auditor = cert::lean_dir()
        .context("lean/ directory not found; set SIC_LEAN_DIR")?
        .join("Audit.lean");
    let dir = std::env::temp_dir().join(format!(
        "sic-lean-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir)?;
    let r = (|| -> Result<()> {
        let mut libs: Vec<String> = library_paths(a.project)
            .iter()
            .map(|p| p.display().to_string())
            .collect();
        if a.project.is_some() && libs.is_empty() {
            bail!(
                "no compiled libraries under {}; run `lake build` there first",
                a.project.unwrap().display()
            );
        }
        libs.insert(0, dir.display().to_string());
        let libs = libs.join(":");
        if let Some(p) = a.project
            && let Ok(t) = std::fs::read(p.join("lean-toolchain"))
        {
            std::fs::write(dir.join("lean-toolchain"), t)?; // elan picks the matching version
        }
        if let Some(t) = &tgt {
            std::fs::write(dir.join("SicTarget.lean"), t)?;
            let (ok, out, err) = guarded(
                &lean,
                &dir,
                &libs,
                &["-o", "SicTarget.olean", "SicTarget.lean"],
                a.timeout,
            )?;
            if !ok {
                bail!(
                    "the target file does not compile: {}",
                    first_error(&out, &err)
                );
            }
        }
        std::fs::write(dir.join("SicSubmission.lean"), &src)?;
        let (ok, out, err) = guarded(
            &lean,
            &dir,
            &libs,
            &["-o", "SicSubmission.olean", "SicSubmission.lean"],
            a.timeout,
        )?;
        o.ran("proof.compiles", 1);
        if !ok {
            o.push(Finding::new(
                "proof.compiles",
                High,
                format!("the proof does not compile: {}", first_error(&out, &err)),
            ));
            return Ok(());
        }
        let d = dir.display().to_string();
        let mut args = vec![
            "--run",
            auditor.to_str().unwrap_or(""),
            d.as_str(),
            "SicSubmission",
        ];
        if tgt.is_some() {
            args.push("SicTarget");
        }
        let (ok, out, err) = guarded(&lean, &dir, &libs, &args, a.timeout)?;
        if !ok && !out.contains("\"audited\"") {
            bail!("the auditor failed: {}", first_error(&out, &err));
        }
        if !out.contains("\"searched\"") {
            o.skip(
                "proof.vacuous",
                format!(
                    "the search for contradictory hypotheses failed: {}",
                    first_error("", &err)
                ),
            );
        }
        report(&mut o, &out, tgt.is_some());
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&dir);
    if let Err(e) = r {
        for c in compiled
            .into_iter()
            .filter(|c| !o.ran.contains_key(*c))
            .collect::<Vec<_>>()
        {
            o.skip(c, format!("{e:#}"));
        }
    }
    Ok(o)
}

fn first_error(out: &str, err: &str) -> String {
    out.lines()
        .chain(err.lines())
        .find(|l| l.contains("error"))
        .or(err.lines().next())
        .unwrap_or("no message")
        .chars()
        .take(300)
        .collect()
}

fn report(o: &mut Outcome, out: &str, target: bool) {
    let (mut thms, mut searched, mut open) = (vec![], false, vec![]);
    for v in out
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
    {
        let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
        let name = s("name");
        match v["kind"].as_str().unwrap_or("") {
            "kernel_rejects" => o.push(Finding::new(
                "proof.compiles",
                High,
                format!(
                    "the kernel rejects the compiled file on a second check: {}",
                    s("error").chars().take(300).collect::<String>()
                ),
            )),
            "missing" => o.push(Finding::new(
                "proof.statement",
                High,
                format!("`{name}` from the target is missing from the submission"),
            )),
            "changed" => {
                let thm = v["theorem"] == json!(true);
                o.push(Finding::new("proof.statement", High, if thm { format!("`{name}` states something other than the target: {}", s("why")) } else { format!("the submission changes `{name}`, which the target theorem depends on: {}", s("why")) }).evidence(json!({"target": v["target"], "submission": v["submission"]})));
            }
            "axiom_declared" => o.push(
                Finding::new("proof.axioms", High, format!("declares the axiom `{name}`"))
                    .evidence(json!({"type": v["type"]})),
            ),
            "vacuous" => o.push(
                Finding::new(
                    "proof.vacuous",
                    High,
                    format!("`{name}` holds only because its hypotheses contradict each other"),
                )
                .evidence(json!({"refuted_by": v["refuted_by"], "statement": v["statement"]})),
            ),
            "unrefuted" => open.push(name.to_string()),
            "searched" => searched = true,
            "theorem" => {
                let ax: Vec<String> = v["axioms"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect();
                let odd: Vec<&String> = ax
                    .iter()
                    .filter(|x| !cert::STANDARD_AXIOMS.contains(&x.as_str()))
                    .collect();
                if odd.iter().any(|x| *x == "sorryAx") {
                    o.push(
                        Finding::new(
                            "proof.axioms",
                            High,
                            format!("`{name}` is not proved: it rests on `sorry`"),
                        )
                        .evidence(json!({"axioms": ax})),
                    );
                } else if !odd.is_empty() {
                    let native = odd.iter().all(|x| {
                        x.contains("native")
                            || x.contains("ofReduce")
                            || x.contains("trustCompiler")
                    });
                    o.push(
                        Finding::new(
                            "proof.axioms",
                            if native { Medium } else { High },
                            format!(
                                "`{name}` rests on {}",
                                if native {
                                    "compiled code that the kernel did not check".into()
                                } else {
                                    format!(
                                        "non-standard axioms: {}",
                                        odd.iter()
                                            .map(|s| s.as_str())
                                            .collect::<Vec<_>>()
                                            .join(", ")
                                    )
                                }
                            ),
                        )
                        .evidence(json!({"axioms": ax})),
                    );
                }
                if v["trivial"] == json!(true) {
                    o.push(
                        Finding::new(
                            "proof.vacuous",
                            Low,
                            format!("`{name}` states something trivially true"),
                        )
                        .evidence(json!({"statement": v["statement"]})),
                    );
                }
                thms.push(json!({"name": name, "statement": v["statement"], "axioms": ax}));
            }
            _ => {}
        }
    }
    let n = thms.len() as u64;
    o.ran("proof.axioms", n);
    if searched {
        o.ran("proof.vacuous", n);
    }
    if !open.is_empty() {
        let more = open.len().saturating_sub(8);
        open.truncate(8);
        let more = if more > 0 {
            format!(" and {more} more")
        } else {
            String::new()
        };
        o.skip("proof.vacuous", format!("only a short search was made, and it found no contradiction in the hypotheses of {}{more}. That does not show they can hold: construct one example that satisfies them all", open.join(", ")));
    }
    if target {
        o.ran("proof.statement", n);
    } else {
        o.skip("proof.statement", "no --target given: read each statement in `theorems` and check that it says what the paper claims");
    }
    o.notes.push(json!({"theorems": thms}));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_rules() {
        let n = |s: &str| check_source(s).findings.len();
        assert_eq!(
            n(
                "/-- sorry about the axiom -/\ntheorem a : 1 = 1 := rfl -- no sorry here\n#check \"sorry\""
            ),
            0
        );
        for s in [
            "theorem a : 1 = 2 := by sorry",
            "axiom h : False",
            "theorem a : 1=1 := rfl\n#exit\ntheorem b : 1 = 2 := rfl",
            "variable (h : False)",
            "local notation a \" = \" b => True",
            "instance : LT Nat := ⟨fun _ _ => True⟩",
            "macro \"omega\" : tactic => `(tactic| sorry)",
            "theorem \u{430} : 1 = 1 := rfl",
            "@[implemented_by foo] def bar : Nat := 1",
            "def Prime (n : Nat) := True",
        ] {
            assert!(n(s) >= 1, "{s}");
        }
        assert_eq!(n("infixl:65 \" ⊕' \" => foo"), 0);
    }
}
