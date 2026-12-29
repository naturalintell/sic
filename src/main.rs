use anyhow::{Context, Result};
use clap::{Parser, Subcommand, ValueEnum};
use serde_json::{Value, json};
use sic::finding::{Input, Outcome, Render, Tier};
use sic::{api, doc, mcp, ops, retract, scan};
use std::io::Read;
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "sic",
    version,
    about = "Research fraud detection. Output is JSON on stdout."
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Clone, Copy, ValueEnum, PartialEq)]
enum Format {
    Json,
    Md,
}

#[derive(clap::Args)]
struct Out {
    /// json for agents, md for people
    #[arg(long, value_enum, default_value = "json")]
    format: Format,
    #[arg(long, default_value_t = 40)]
    max_findings: usize,
    /// Send every proof-tier finding to the Lean kernel
    #[arg(long)]
    certify: bool,
    /// Include Lean source in the output
    #[arg(long)]
    verbose: bool,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run every applicable check on files or folders
    Scan {
        #[arg(required = true)]
        paths: Vec<PathBuf>,
        /// Only checks with these id prefixes, comma-separated (e.g. stats,text.hidden)
        #[arg(long, value_delimiter = ',')]
        only: Vec<String>,
        /// pattern | statistical | forensic | recomputed | proof
        #[arg(long, value_parser = |s: &str| Tier::parse(s).ok_or("unknown tier"))]
        min_tier: Option<Tier>,
        #[arg(long)]
        no_images: bool,
        /// Ignore what is already on record about these documents (own retraction, notices)
        #[arg(long)]
        blind: bool,
        #[command(flatten)]
        out: Out,
    },
    /// Run one check on JSON input, or a batch of them
    Check {
        /// Check id from `sic list`; omit with --batch
        id: Option<String>,
        /// Input as JSON; use - to read stdin
        #[arg(long)]
        json: Option<String>,
        /// File with [{"check": id, "input": {...}}, ...]
        #[arg(long)]
        batch: Option<PathBuf>,
        #[command(flatten)]
        out: Out,
    },
    /// List the checks
    List {
        /// Filter by discipline, e.g. medicine
        #[arg(long)]
        discipline: Option<String>,
    },
    /// Everything known about one check
    Explain { id: String },
    /// Step-by-step plan for one discipline; without a name, lists them
    Playbook { discipline: Option<String> },
    /// Shared text, rows or images between files; or test items found in training data
    Compare {
        files: Vec<PathBuf>,
        #[arg(long, requires = "test", num_args = 1..)]
        train: Vec<PathBuf>,
        #[arg(long, requires = "train", num_args = 1..)]
        test: Vec<PathBuf>,
        #[command(flatten)]
        out: Out,
    },
    /// List and check a paper's references
    Refs {
        file: PathBuf,
        /// Look every reference up in Crossref, arXiv and doi.org (sends titles and identifiers there)
        #[arg(long)]
        online: bool,
        #[arg(long, default_value_t = 200)]
        limit: usize,
        #[arg(long)]
        blind: bool,
        #[command(flatten)]
        out: Out,
    },
    /// Check that a Lean file proves what it claims
    LeanAudit {
        file: PathBuf,
        /// A .lean file with the intended statement, proved by sorry
        #[arg(long)]
        target: Option<PathBuf>,
        /// A built Lake project that provides the imports (e.g. Mathlib)
        #[arg(long)]
        project: Option<PathBuf>,
        /// Compile even if the file has meta-programs, which can run code on this machine
        #[arg(long)]
        trust: bool,
        /// Seconds allowed for each Lean run
        #[arg(long, default_value_t = 300)]
        timeout: u64,
        #[command(flatten)]
        out: Out,
    },
    /// Print the tables of a document as JSON, to pick numbers from
    Tables { file: PathBuf },
    /// Re-check the Lean proofs in a report saved with --verbose
    Certify {
        report: PathBuf,
        /// Keep the generated Lean file here
        #[arg(long)]
        save: Option<PathBuf>,
    },
    /// Download the public lists: tortured phrases and retracted works
    Fetch,
    /// Run every built-in example and the Lean kernel
    Selftest,
    /// Serve the tools over the Model Context Protocol (stdio)
    Mcp,
}

fn emit(inputs: &[Input], o: &Outcome, out: &Out) {
    let r = Render {
        inputs,
        outcome: o,
        max_findings: out.max_findings,
        verbose: out.verbose,
    };
    match out.format {
        Format::Json => println!("{}", serde_json::to_string_pretty(&r.json()).unwrap()),
        Format::Md => println!("{}", r.markdown()),
    }
}

fn show(v: &Value) {
    println!("{}", serde_json::to_string_pretty(v).unwrap());
}
fn done(files: &[&PathBuf], mut o: Outcome, out: &Out) {
    scan::finish(
        &mut o,
        &scan::Options {
            certify: out.certify,
            ..Default::default()
        },
    );
    emit(&scan::inputs(files), &o, out);
}

fn stdin() -> Result<String> {
    let mut s = String::new();
    std::io::stdin().read_to_string(&mut s)?;
    Ok(s)
}

fn run() -> Result<()> {
    match Cli::parse().cmd {
        Cmd::Scan {
            paths,
            only,
            min_tier,
            no_images,
            blind,
            out,
        } => {
            let opt = scan::Options {
                only,
                min_tier,
                certify: out.certify,
                no_images,
                blind,
            };
            let (i, o) = ops::scan(&paths, &opt)?;
            emit(&i, &o, &out);
        }
        Cmd::Check {
            id,
            json: j,
            batch,
            out,
        } => {
            let o = if let Some(b) = batch {
                let s = if b.as_os_str() == "-" {
                    stdin()?
                } else {
                    std::fs::read_to_string(b)?
                };
                api::batch(&serde_json::from_str(&s).context("batch is not valid JSON")?)?
            } else {
                let id = id.context("give a check id or --batch")?;
                let s = match j.as_deref() {
                    None | Some("-") => stdin()?,
                    Some(s) => s.to_string(),
                };
                let v: Value = serde_json::from_str(&s).context("--json is not valid JSON")?;
                api::call(&id, &v)?
            };
            done(&[], o, &out);
        }
        Cmd::List { discipline } => show(&ops::list(discipline.as_deref())),
        Cmd::Explain { id } => show(&ops::explain(&id)?),
        Cmd::Playbook {
            discipline: Some(d),
        } => println!("{}", ops::playbook(&d)?),
        Cmd::Playbook { discipline: None } => show(&json!(
            ops::PLAYBOOKS
                .iter()
                .map(|p| json!({"name": p.0, "covers": p.1}))
                .collect::<Vec<_>>()
        )),
        Cmd::Compare {
            files,
            train,
            test,
            out,
        } => done(
            &files.iter().chain(&train).chain(&test).collect::<Vec<_>>(),
            if train.is_empty() {
                ops::compare(&files)?
            } else {
                ops::contamination(&train, &test)?
            },
            &out,
        ),
        Cmd::Refs {
            file,
            online,
            limit,
            blind,
            out,
        } => done(&[&file], ops::refs(&file, online, limit, blind)?, &out),
        Cmd::LeanAudit {
            file,
            target,
            project,
            trust,
            timeout,
            out,
        } => done(
            &[&file].into_iter().chain(&target).collect::<Vec<_>>(),
            ops::lean_audit(&file, target.as_deref(), project.as_deref(), trust, timeout)?,
            &out,
        ),
        Cmd::Tables { file } => show(&ops::tables(&file)?),
        Cmd::Certify { report, save } => show(&ops::certify(
            &serde_json::from_str(&std::fs::read_to_string(report)?)?,
            save.as_deref(),
        )?),
        Cmd::Fetch => show(&retract::fetch(
            &doc::text::cache_dir().context("neither HOME nor XDG_CACHE_HOME is set")?,
        )?),
        Cmd::Selftest => {
            let r = ops::selftest();
            show(&r);
            if r["ok"] != json!(true) {
                std::process::exit(1);
            }
        }
        Cmd::Mcp => mcp::serve()?,
    }
    Ok(())
}

fn main() {
    // `sic list | head` should not panic
    unsafe extern "C" {
        #[cfg(unix)]
        fn signal(n: i32, h: usize) -> usize;
    }
    #[cfg(unix)]
    unsafe {
        signal(13, 0);
    }
    if let Err(e) = run() {
        println!("{}", json!({"error": format!("{e:#}")}));
        std::process::exit(2);
    }
}
