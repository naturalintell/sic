//! `sic check <id> --json '{...}'`: one check on numbers or text the caller extracted.

use crate::data::{forensics, signal};
use crate::doc::text;
use crate::finding::Outcome;
use crate::registry;
use crate::stats::{carlisle, confusion, grim, matrix, percent, statcheck, summary, tables};
use anyhow::{Context, Result, bail};
use serde::de::DeserializeOwned;
use serde_json::Value;

fn de<T: DeserializeOwned>(id: &str, v: &Value) -> Result<T> {
    serde_json::from_value(v.clone()).with_context(|| {
        match registry::get(id).and_then(|c| c.example) {
            Some(e) => format!("bad input for {id}. Example: {e}"),
            None => format!("bad input for {id}"),
        }
    })
}

fn text_of(id: &str, v: &Value) -> Result<String> {
    v["text"]
        .as_str()
        .map(|s| s.to_string())
        .with_context(|| format!("{id} takes {{\"text\": \"...\"}}"))
}

/// `"p": "<0.001"` is how papers print it; the check wants the sign in `p_op`.
fn p_with_sign(v: &Value) -> Value {
    let mut v = v.clone();
    if let Some(p) = v["p"].as_str().map(str::trim)
        && let Some(op) = ["<", ">", "="].into_iter().find(|o| p.starts_with(o))
    {
        let rest = p[1..].trim().to_string();
        v["p_op"] = Value::from(op);
        v["p"] = Value::from(rest);
    }
    v
}

pub fn call(id: &str, v: &Value) -> Result<Outcome> {
    Ok(match id {
        "stats.grim" | "stats.grimmer" => grim::check_mean_sd(&de(id, v)?)?,
        "stats.debit" => grim::check_debit(&de(id, v)?)?,
        "stats.pvalue" => statcheck::check_text(&text_of(id, v)?),
        "stats.recompute_test" => summary::check_anova(&de(id, v)?)?,
        "stats.interval" => summary::check_interval(&de(id, &p_with_sign(v))?),
        "stats.regression" => summary::check_coef(&de(id, v)?),
        "stats.percent" => match v.get("text") {
            Some(_) => percent::check_text(&text_of(id, v)?),
            None => percent::check(&de(id, v)?),
        },
        "stats.table_arithmetic" => tables::check_total(&de(id, v)?)?,
        "stats.correlation_matrix" => matrix::check(&de(id, v)?)?,
        "stats.baseline_balance" => carlisle::check_baseline(&de(id, v)?)?,
        "stats.sd_similarity" => carlisle::check_sds(&de(id, v)?)?,
        "ml.metrics" => confusion::check(&de(id, v)?)?,
        "data.digits" => forensics::check_digits(&de(id, v)?)?,
        "signal.noise_clone" => signal::check(&de(id, v)?)?,
        "ml.lead" => crate::ml::lead(&de(id, v)?)?,
        "chem.exact_mass" => match v.get("text") {
            Some(_) => crate::chem::check_text(&text_of(id, v)?),
            None => crate::chem::check_mass(&de(id, v)?)?,
        },
        "chem.elemental_analysis" => crate::chem::check_anal(&de(id, v)?)?,
        "phys.solar_cell" => crate::physics::solar(&de(id, v)?),
        "phys.thermoelectric" => crate::physics::thermo(&de(id, v)?),
        "phys.limit" => crate::physics::limit(&de(id, v)?)?,
        "phys.dimensions" => crate::physics::dimensions(&de(id, v)?)?,
        "arts.anachronism" => crate::arts::anachronism(&de(id, v)?),
        "arts.provenance" => crate::arts::provenance(&de(id, v)?)?,
        "graph.citation_cartel" => crate::graph::cartels(&de(id, v)?)?,
        "graph.review_ring" => crate::graph::rings(&de(id, v)?)?,
        "proof.source" => {
            crate::lean::check_source(v["source"].as_str().context("give {\"source\": \"...\"}")?)
        }
        "math.arithmetic" => crate::math::arithmetic_given(&text_of(id, v)?),
        "math.counterexample" => crate::math::counterexample(&de(id, v)?)?,
        "text.quote" => text::check_quote(&de(id, v)?)?,
        _ => match registry::get(id) {
            Some(_) => bail!("{id} needs a file: use `sic scan <path> --only {id}`"),
            None => {
                let near: Vec<&str> = registry::CHECKS
                    .iter()
                    .map(|c| c.id)
                    .filter(|c| {
                        c.contains(id.rsplit('.').next().unwrap_or(id))
                            || id.contains(c.rsplit('.').next().unwrap())
                    })
                    .collect();
                bail!(
                    "no check called {id}.{} Run `sic list`",
                    if near.is_empty() {
                        String::new()
                    } else {
                        format!(" Did you mean {}?", near.join(", "))
                    }
                )
            }
        },
    })
}

/// A list of `{"check": id, "input": {...}}`, or the same with the fields inline.
pub fn batch(v: &Value) -> Result<Outcome> {
    let items = v
        .as_array()
        .or(v["claims"].as_array())
        .context("expected an array of {\"check\": id, \"input\": {...}}")?;
    let mut o = Outcome::default();
    for (i, it) in items.iter().enumerate() {
        let id = it["check"]
            .as_str()
            .with_context(|| format!("item {i} has no \"check\""))?;
        let input = match it.get("input") {
            Some(x) => x.clone(),
            None => {
                let mut m = it.clone();
                m.as_object_mut().unwrap().shift_remove("check");
                m
            }
        };
        match call(id, &input) {
            Ok(mut x) => {
                if items.len() > 3 {
                    for n in x.notes.iter_mut().filter_map(|n| n.as_object_mut()) {
                        if n.shift_remove("example_dataset").is_some() {
                            n.shift_remove("note");
                        }
                    }
                }
                o.merge(x)
            }
            Err(e) => o.skip(id, format!("item {i}: {e:#}")),
        }
    }
    Ok(o)
}
