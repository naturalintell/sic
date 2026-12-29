//! The output contract. Everything an agent reads comes through these types.

use crate::registry;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// How much a finding can be trusted, and why. Ordered weakest to strongest.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    /// Resembles known problem text or code. A lead, nothing more.
    Pattern,
    /// Improbable under a stated null model. Carries a p-value or score.
    Statistical,
    /// A physical trace in the file itself: hidden text, cloned pixels, copied rows.
    Forensic,
    /// Recomputing from the paper's own numbers contradicts the paper (floating point,
    /// and dependent on a stated modelling assumption such as "two-tailed").
    Recomputed,
    /// Arithmetically impossible as reported. Checkable by the Lean kernel.
    Proof,
}

impl Tier {
    pub fn parse(s: &str) -> Option<Tier> {
        Some(match s {
            "pattern" => Tier::Pattern,
            "statistical" => Tier::Statistical,
            "forensic" => Tier::Forensic,
            "recomputed" => Tier::Recomputed,
            "proof" => Tier::Proof,
            _ => return None,
        })
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Info,
    Low,
    Medium,
    High,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Finding {
    pub check: String,
    pub tier: Tier,
    pub severity: Severity,
    /// One sentence that states the problem with the actual numbers in it.
    pub claim: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// Page, line, cell range, bounding box: whatever lets the agent re-find it.
    #[serde(skip_serializing_if = "Value::is_null", default)]
    pub at: Value,
    #[serde(skip_serializing_if = "Value::is_null", default)]
    pub evidence: Value,
    /// Lean source proving the claim, when tier is `proof`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lean: Option<String>,
}

impl Finding {
    pub fn new(check: &str, severity: Severity, claim: impl Into<String>) -> Self {
        let tier = registry::get(check)
            .map(|c| c.tier)
            .unwrap_or(Tier::Pattern);
        Finding {
            check: check.into(),
            tier,
            severity,
            claim: claim.into(),
            file: None,
            at: Value::Null,
            evidence: Value::Null,
            lean: None,
        }
    }
    pub fn tier(mut self, t: Tier) -> Self {
        self.tier = t;
        self
    }
    /// Where to look. Always an object in the output; a list becomes {"places": [...]}.
    pub fn at(mut self, v: impl Into<Value>) -> Self {
        let v = v.into();
        self.at = if v.is_object() || v.is_null() {
            v
        } else if v.is_array() {
            json!({"places": v})
        } else {
            json!({"place": v})
        };
        self
    }
    pub fn evidence(mut self, v: Value) -> Self {
        self.evidence = v;
        self
    }
    pub fn lean(mut self, s: String) -> Self {
        self.lean = Some(s);
        self
    }
    pub fn file(mut self, f: &str) -> Self {
        self.file = Some(f.into());
        self
    }
}

#[derive(Serialize, Clone, Debug)]
pub struct Skipped {
    pub check: String,
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct Input {
    pub path: String,
    pub kind: String,
    pub sha256: String,
    pub bytes: u64,
}

/// Result of running checks: what fired, what ran clean, and what never ran.
#[derive(Default, Clone, Debug)]
pub struct Outcome {
    pub findings: Vec<Finding>,
    /// Checks that ran, with how many items each one examined.
    pub ran: BTreeMap<String, u64>,
    pub skipped: Vec<Skipped>,
    /// Non-finding context worth reading (witness datasets, extracted counts).
    pub notes: Vec<Value>,
}

impl Outcome {
    pub fn ran(&mut self, check: &str, items: u64) {
        *self.ran.entry(check.into()).or_default() += items;
    }
    pub fn skip(&mut self, check: &str, reason: impl Into<String>) {
        self.skipped.push(Skipped {
            check: check.into(),
            reason: reason.into(),
            file: None,
        });
    }
    pub fn push(&mut self, f: Finding) {
        self.findings.push(f);
    }
    pub fn merge(&mut self, o: Outcome) {
        self.findings.extend(o.findings);
        for (k, v) in o.ran {
            *self.ran.entry(k).or_default() += v;
        }
        self.skipped.extend(o.skipped);
        self.notes.extend(o.notes);
    }
    pub fn with_file(mut self, path: &str) -> Self {
        for f in &mut self.findings {
            if f.file.is_none() {
                f.file = Some(path.into());
            }
        }
        for s in &mut self.skipped {
            s.file.get_or_insert_with(|| path.into());
        }
        self
    }
}

/// Triage level for the whole run. Deliberately never says "fraud".
pub fn triage(findings: &[Finding]) -> &'static str {
    let strong = findings
        .iter()
        .any(|f| f.tier >= Tier::Forensic && f.severity >= Severity::High);
    let review = findings.iter().any(|f| f.severity >= Severity::Medium);
    if strong {
        "strong_signals"
    } else if review {
        "needs_review"
    } else if findings.is_empty() {
        "no_signals"
    } else {
        "minor_signals"
    }
}

pub struct Render<'a> {
    pub inputs: &'a [Input],
    pub outcome: &'a Outcome,
    pub max_findings: usize,
    pub verbose: bool,
}

impl Render<'_> {
    /// Groups findings by check so the per-check guidance is printed once, not per finding.
    /// One entry per check and reason, naming the files. At most three reasons per check are spelled out.
    fn skipped(&self) -> Vec<Value> {
        let mut v: Vec<(&Skipped, Vec<&str>, usize)> = vec![];
        for s in &self.outcome.skipped {
            let seen = v.iter().filter(|x| x.0.check == s.check).count();
            let at = if seen < 3 {
                v.iter()
                    .position(|x| x.0.check == s.check && x.0.reason == s.reason)
            } else {
                v.iter()
                    .position(|x| x.0.check == s.check && x.0.reason == s.reason)
                    .or(v.iter().rposition(|x| x.0.check == s.check))
            };
            let k = at.unwrap_or_else(|| {
                v.push((s, vec![], 0));
                v.len() - 1
            });
            v[k].2 += 1;
            if let Some(f) = &s.file
                && v[k].1.len() < 5
            {
                v[k].1.push(f);
            }
        }
        v.into_iter()
            .map(|(s, files, n)| {
                let mut j = json!({"check": s.check, "reason": s.reason});
                if !files.is_empty() {
                    j["files"] = json!(files);
                }
                if n > 1 {
                    j["times"] = json!(n);
                }
                j
            })
            .collect()
    }

    pub fn json(&self) -> Value {
        let mut fs: Vec<&Finding> = self.outcome.findings.iter().collect();
        fs.sort_by(|a, b| {
            (b.severity, b.tier)
                .cmp(&(a.severity, a.tier))
                .then(a.check.cmp(&b.check))
        });
        let total = fs.len();
        if total > self.max_findings {
            // the best finding of every check comes first, so that many of one kind cannot hide another
            let mut seen = std::collections::HashSet::new();
            let (mut keep, rest): (Vec<_>, Vec<_>) =
                (0..total).partition(|&i| seen.insert(fs[i].check.as_str()));
            keep.extend(rest);
            keep.truncate(self.max_findings);
            keep.sort();
            fs = keep.into_iter().map(|i| fs[i]).collect();
        }
        let shown: Vec<Value> = fs
            .iter()
            .take(self.max_findings)
            .enumerate()
            .map(|(i, f)| {
                let mut v = serde_json::to_value(f).unwrap();
                let o = v.as_object_mut().unwrap();
                if let Some(l) = o.remove("lean") {
                    if self.verbose {
                        o.insert("lean".into(), l);
                    } else {
                        o.insert(
                            "lean_certificate".into(),
                            json!("available: rerun with --certify"),
                        );
                    }
                }
                let mut m = serde_json::Map::new();
                m.insert("id".into(), json!(i + 1));
                m.extend(std::mem::take(o));
                Value::Object(m)
            })
            .collect();
        let mut guide = serde_json::Map::new();
        for f in fs.iter().take(self.max_findings) {
            if !guide.contains_key(&f.check)
                && let Some(c) = registry::get(&f.check)
            {
                let mut g = json!({
                    "means": c.means,
                    "innocent_explanations": c.innocent,
                    "verify_by": c.verify,
                });
                if let Some(b) = registry::base_rate(&f.check) {
                    g["fires_on_clean_controls"] = json!(b);
                }
                guide.insert(f.check.clone(), g);
            }
        }
        let mut by_check: BTreeMap<&str, usize> = BTreeMap::new();
        for f in &self.outcome.findings {
            *by_check.entry(&f.check).or_default() += 1;
        }
        let mut out = json!({
            "sic": env!("CARGO_PKG_VERSION"),
            "triage": triage(&self.outcome.findings),
            "inputs": self.inputs,
            "findings_total": total,
            "findings_by_check": by_check,
            "findings": shown,
            "guidance": guide,
            "coverage": {
                "ran": self.outcome.ran,
                "skipped": self.skipped(),
            },
        });
        if total > self.max_findings {
            out["truncated"] = json!(format!(
                "{} findings hidden (at least one of every check is shown); narrow with --only, or rerun with --max-findings {}",
                total - self.max_findings,
                total
            ));
        }
        if !self.outcome.notes.is_empty() {
            out["notes"] = json!(self.outcome.notes);
        }
        out["reminder"] = json!(
            "Findings are leads about files and numbers, not verdicts about people. Checks listed under coverage.skipped did not run, so their silence means nothing."
        );
        out
    }

    pub fn markdown(&self) -> String {
        let j = self.json();
        let mut s = format!(
            "# Sic report\n\nTriage: **{}** ({} finding(s))\n\n",
            j["triage"].as_str().unwrap(),
            j["findings_total"]
        );
        for i in self.inputs {
            s += &format!("- `{}` ({}), sha256 `{}`\n", i.path, i.kind, i.sha256);
        }
        for f in j["findings"].as_array().unwrap() {
            s += &format!(
                "\n## {}. {} [{} / {}]\n\n{}\n",
                f["id"],
                f["check"].as_str().unwrap(),
                f["tier"].as_str().unwrap(),
                f["severity"].as_str().unwrap(),
                f["claim"].as_str().unwrap()
            );
            if let Some(p) = f["file"].as_str() {
                s += &format!("\n- File: `{p}`\n");
            }
            if !f["at"].is_null() {
                s += &format!("- Location: `{}`\n", f["at"]);
            }
            if !f["evidence"].is_null() {
                s += &format!("- Evidence: `{}`\n", f["evidence"]);
            }
            let g = &j["guidance"][f["check"].as_str().unwrap()];
            if let Some(a) = g["innocent_explanations"].as_array() {
                s += "- Innocent explanations to rule out:\n";
                for x in a {
                    s += &format!("  - {}\n", x.as_str().unwrap_or(""));
                }
            }
            if let Some(v) = g["verify_by"].as_str() {
                s += &format!("- Verify by: {v}\n");
            }
        }
        s += "\n## Coverage\n\nRan: ";
        s += &self
            .outcome
            .ran
            .iter()
            .map(|(k, v)| format!("{k} ({v})"))
            .collect::<Vec<_>>()
            .join(", ");
        s += "\n\n";
        for k in &self.outcome.skipped {
            s += &format!("- Not run: {} ({})\n", k.check, k.reason);
        }
        s += &format!("\n> {}\n", j["reminder"].as_str().unwrap());
        s
    }
}
