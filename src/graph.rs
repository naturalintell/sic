//! Networks: citation cartels, reciprocal reviewing.

use crate::finding::{Finding, Outcome, Severity};
use anyhow::{Result, bail};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Citations {
    /// [citing, cited] or [citing, cited, count]; nodes are authors, journals or papers' groups
    pub edges: Vec<Value>,
    #[serde(default)]
    pub level: Option<String>,
}

/// log10 of the upper Poisson tail P(X >= k), good enough for ranking.
fn log10_pois_sf(k: f64, mu: f64) -> f64 {
    if k <= mu {
        return 0.0;
    }
    // leading term plus geometric bound
    let l = -mu + k * mu.ln() - crate::num::ln_gamma(k + 1.0);
    ((l - (1.0 - mu / (k + 1.0)).ln()) / std::f64::consts::LN_10).min(0.0)
}

pub fn cartels(c: &Citations) -> Result<Outcome> {
    let mut o = Outcome::default();
    let mut id: HashMap<String, usize> = HashMap::new();
    let mut names: Vec<String> = vec![];
    let mut w: HashMap<(usize, usize), f64> = HashMap::new();
    for (i, e) in c.edges.iter().enumerate() {
        let (Some(a), Some(b)) = (e[0].as_str(), e[1].as_str()) else {
            bail!("edge {i} must be [citing, cited] or [citing, cited, count]")
        };
        let n = e[2].as_f64().unwrap_or(1.0);
        let mut k = |s: &str| {
            *id.entry(s.trim().to_string()).or_insert_with(|| {
                names.push(s.trim().to_string());
                names.len() - 1
            })
        };
        let (a, b) = (k(a), k(b));
        *w.entry((a, b)).or_default() += n;
    }
    let n = names.len();
    if n < 8 {
        bail!(
            "{n} nodes are too few to tell a cartel from a small field; give at least 8, better 100 or more"
        );
    }
    let mut out = vec![0.0; n];
    let mut inn = vec![0.0; n];
    let mut selfc = vec![0.0; n];
    for (&(a, b), &x) in &w {
        if a == b {
            selfc[a] += x;
        } else {
            out[a] += x;
            inn[b] += x;
        }
    }
    let total: f64 = out.iter().sum();
    let pairs = (n * (n - 1)) as f64;
    // Excess: far more citations than the two nodes' activity explains (configuration model).
    let mut strong: HashMap<(usize, usize), (f64, f64)> = HashMap::new();
    for (&(a, b), &x) in &w {
        if a == b || x < 5.0 {
            continue;
        }
        // leave the pair itself out of the expectation, or a big cartel hides behind its own volume
        let mu = ((out[a] - x + 1.0) * (inn[b] - x + 1.0) / (total - x + 1.0)).max(0.05);
        let p = log10_pois_sf(x, mu) + pairs.log10();
        if p < -4.0 && x > 3.0 * mu {
            strong.insert((a, b), (mu, p));
        }
    }
    o.ran("graph.citation_cartel", w.len() as u64);
    // groups linked by excess in both directions, or in a closed ring
    let mut adj: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n];
    for &(a, b) in strong.keys() {
        adj[a].insert(b);
    }
    let reach = |s: usize| {
        let mut seen = BTreeSet::from([s]);
        let mut st = vec![s];
        while let Some(x) = st.pop() {
            for &y in &adj[x] {
                if seen.insert(y) {
                    st.push(y);
                }
            }
        }
        seen
    };
    let r: Vec<BTreeSet<usize>> = (0..n).map(reach).collect();
    let mut done = BTreeSet::new();
    for s in 0..n {
        if done.contains(&s) || adj[s].is_empty() {
            continue;
        }
        let g: Vec<usize> = r[s]
            .iter()
            .copied()
            .filter(|&t| r[t].contains(&s))
            .collect();
        if g.len() < 2 {
            continue;
        }
        done.extend(g.iter().copied());
        let set: BTreeSet<usize> = g.iter().copied().collect();
        let inside: f64 = w
            .iter()
            .filter(|((a, b), _)| a != b && set.contains(a) && set.contains(b))
            .map(|x| x.1)
            .sum();
        let gin: f64 = g.iter().map(|&i| inn[i]).sum();
        let gout: f64 = g.iter().map(|&i| out[i]).sum();
        let (si, so) = (inside / gin.max(1.0), inside / gout.max(1.0));
        // a specialised field also cites itself; a cartel lives mostly on its own citations
        let dens = g
            .iter()
            .flat_map(|&a| g.iter().map(move |&b| (a, b)))
            .filter(|p| p.0 != p.1 && strong.contains_key(p))
            .count() as f64
            / (g.len() * (g.len() - 1)) as f64;
        if si < 0.35 || dens < 0.5 {
            continue;
        }
        let sev = if si > 0.6 && dens > 0.7 {
            Severity::High
        } else {
            Severity::Medium
        };
        let who: Vec<&str> = g.iter().take(12).map(|&i| names[i].as_str()).collect();
        o.push(
            Finding::new("graph.citation_cartel", sev, format!("{} {}s give each other {:.0}% of the citations they receive: {}", g.len(), c.level.as_deref().unwrap_or("node"), 100.0 * si, who.join(", ")))
                .evidence(json!({"members": g.iter().map(|&i| &names[i]).collect::<Vec<_>>(), "citations_inside": inside, "share_of_received": si, "share_of_given": so, "pairs_in_excess": dens})),
        );
    }
    // one-way stacking: a donor that sends most of its citations to one target
    for (&(a, b), &(mu, p)) in &strong {
        if done.contains(&a) && done.contains(&b) {
            continue;
        }
        let x = w[&(a, b)];
        if x / out[a] > 0.4 && x / inn[b] > 0.3 && x >= 20.0 {
            o.push(
                Finding::new("graph.citation_stacking", Severity::Medium, format!("{} sends {:.0}% of its citations to {}, which receives {:.0}% of its citations from there", names[a], 100.0 * x / out[a], names[b], 100.0 * x / inn[b]))
                    .evidence(json!({"citations": x, "expected": mu, "log10_p_corrected": p})),
            );
        }
    }
    for i in 0..n {
        let all = inn[i] + selfc[i];
        if selfc[i] >= 20.0 && selfc[i] / all > 0.6 {
            o.push(
                Finding::new(
                    "graph.self_citation",
                    Severity::Low,
                    format!(
                        "{:.0}% of the citations to {} come from itself",
                        100.0 * selfc[i] / all,
                        names[i]
                    ),
                )
                .evidence(json!({"self": selfc[i], "received": all})),
            );
        }
    }
    Ok(o)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Review {
    pub reviewer: String,
    pub authors: Vec<String>,
    #[serde(default)]
    pub paper: Option<String>,
    #[serde(default)]
    pub score: Option<f64>,
    #[serde(default)]
    pub suggested_by_author: bool,
    #[serde(default)]
    pub reviewer_email: Option<String>,
    #[serde(default)]
    pub days_to_review: Option<f64>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reviews {
    pub reviews: Vec<Review>,
}

const FREE: &[&str] = &[
    "gmail.",
    "yahoo.",
    "hotmail.",
    "outlook.",
    "163.com",
    "126.com",
    "qq.com",
    "aol.",
    "mail.ru",
    "protonmail.",
    "gmx.",
];

pub fn rings(r: &Reviews) -> Result<Outcome> {
    let mut o = Outcome::default();
    o.ran("graph.review_ring", r.reviews.len() as u64);
    let key = |s: &str| s.trim().to_lowercase();
    let mut pair: BTreeMap<(String, String), Vec<&Review>> = BTreeMap::new();
    for v in &r.reviews {
        for a in &v.authors {
            if key(a) == key(&v.reviewer) {
                o.push(Finding::new(
                    "graph.review_ring",
                    Severity::High,
                    format!(
                        "{} reviewed a paper of their own{}",
                        v.reviewer,
                        v.paper
                            .as_ref()
                            .map(|p| format!(" ({p})"))
                            .unwrap_or_default()
                    ),
                ));
                continue;
            }
            pair.entry((key(&v.reviewer), key(a))).or_default().push(v);
        }
    }
    let scores: Vec<f64> = r.reviews.iter().filter_map(|v| v.score).collect();
    let mean = scores.iter().sum::<f64>() / scores.len().max(1) as f64;
    // mutual reviewing, joined into groups
    let mutual: Vec<(&String, &String)> = pair
        .keys()
        .filter(|(a, b)| a < b && pair.contains_key(&(b.clone(), a.clone())))
        .map(|(a, b)| (a, b))
        .collect();
    let mut grp: BTreeMap<&String, usize> = BTreeMap::new();
    let mut sets: Vec<BTreeSet<&String>> = vec![];
    for (a, b) in &mutual {
        match (grp.get(a).copied(), grp.get(b).copied()) {
            (None, None) => {
                sets.push(BTreeSet::from([*a, *b]));
                grp.insert(a, sets.len() - 1);
                grp.insert(b, sets.len() - 1);
            }
            (Some(i), None) => {
                sets[i].insert(b);
                grp.insert(b, i);
            }
            (None, Some(i)) => {
                sets[i].insert(a);
                grp.insert(a, i);
            }
            (Some(i), Some(j)) if i != j => {
                let m = std::mem::take(&mut sets[j]);
                for x in &m {
                    grp.insert(x, i);
                }
                sets[i].extend(m);
            }
            _ => {}
        }
    }
    // how often mutual pairs would arise if reviewers were drawn at random
    let people: BTreeSet<&String> = pair.keys().flat_map(|(a, b)| [a, b]).collect();
    let np = people.len() as f64;
    let q = pair.len() as f64 / (np * (np - 1.0)).max(1.0);
    let expect = np * (np - 1.0) / 2.0 * q * q;
    for s in sets.iter().filter(|s| !s.is_empty()) {
        let inside: Vec<&&Review> = pair
            .iter()
            .filter(|((a, b), _)| s.contains(a) && s.contains(b))
            .flat_map(|x| x.1)
            .collect();
        let sc: Vec<f64> = inside.iter().filter_map(|v| v.score).collect();
        let sm = sc.iter().sum::<f64>() / sc.len().max(1) as f64;
        let sev = if s.len() >= 3 && mutual.len() as f64 > 4.0 * expect + 2.0 {
            Severity::High
        } else if mutual.len() as f64 > 2.0 * expect + 1.0 || inside.len() >= 4 {
            Severity::Medium
        } else {
            Severity::Low
        };
        o.push(
            Finding::new("graph.review_ring", sev, format!("{} people review each other's papers: {}", s.len(), s.iter().take(12).map(|x| x.as_str()).collect::<Vec<_>>().join(", ")))
                .evidence(json!({"reviews_inside": inside.len(), "mean_score_inside": if sc.is_empty() { Value::Null } else { json!(sm) }, "mean_score_overall": if scores.is_empty() { Value::Null } else { json!(mean) }, "mutual_pairs": mutual.len(), "mutual_pairs_expected_by_chance": expect})),
        );
    }
    let sus: Vec<&Review> = r
        .reviews
        .iter()
        .filter(|v| {
            v.suggested_by_author
                && v.reviewer_email.as_ref().is_some_and(|e| {
                    FREE.iter().any(|f| {
                        e.to_lowercase()
                            .rsplit('@')
                            .next()
                            .unwrap_or("")
                            .starts_with(f)
                    })
                })
        })
        .collect();
    if !sus.is_empty() {
        let fast = sus
            .iter()
            .filter(|v| v.days_to_review.is_some_and(|d| d < 2.0))
            .count();
        o.push(
            Finding::new("graph.reviewer_identity", if fast > 0 || sus.len() >= 3 { Severity::Medium } else { Severity::Low }, format!("{} author-suggested reviewer(s) used a free e-mail address; {fast} answered within two days", sus.len()))
                .evidence(json!({"reviewers": sus.iter().map(|v| &v.reviewer).collect::<Vec<_>>()})),
        );
    }
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::num::Rng;
    fn net(cartel: usize, seed: u64) -> Citations {
        let mut r = Rng::new(seed);
        let mut e = vec![];
        for _ in 0..6000 {
            // uneven popularity, as in real fields
            let a = r.below(120);
            let b = (r.f64() * r.f64() * 120.0) as usize;
            if a != b {
                e.push(json!([format!("J{a}"), format!("J{b}")]));
            }
        }
        for i in 0..cartel {
            for j in 0..cartel {
                if i != j {
                    e.push(json!([
                        format!("J{}", 100 + i),
                        format!("J{}", 100 + j),
                        25
                    ]));
                }
            }
        }
        Citations {
            edges: e,
            level: Some("journal".into()),
        }
    }
    #[test]
    fn planted_cartel() {
        for s in 0..5 {
            assert!(cartels(&net(0, s)).unwrap().findings.is_empty());
            let o = cartels(&net(4, s)).unwrap();
            assert_eq!(o.findings.len(), 1);
            assert_eq!(
                o.findings[0].evidence["members"].as_array().unwrap().len(),
                4
            );
        }
    }
    #[test]
    fn ring() {
        let v = json!({"reviews":[{"reviewer":"A","authors":["B"]},{"reviewer":"B","authors":["C"]},{"reviewer":"C","authors":["A"]},{"reviewer":"B","authors":["A"]},{"reviewer":"C","authors":["B"]},{"reviewer":"A","authors":["C"]},{"reviewer":"X","authors":["Y"]}]});
        let o = rings(&serde_json::from_value(v).unwrap()).unwrap();
        assert_eq!(o.findings.len(), 1);
    }
}
