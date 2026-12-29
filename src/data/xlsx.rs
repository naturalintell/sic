//! Reads what a spreadsheet remembers about its own editing.
//!
//! An .xlsx is a zip of XML. `calcChain.xml` keeps formulas in the order Excel first
//! calculated them, so a row that was moved by hand still sits next to its old
//! neighbours there (Data Colada 109). Style records keep the font of every cell, so
//! pasted-in values can betray themselves (Data Colada 98).

use crate::finding::{Finding, Outcome, Severity};
use anyhow::{Context, Result};
use serde_json::json;
use std::collections::{BTreeMap, HashMap};
use std::io::{Cursor, Read};

fn read(z: &mut zip::ZipArchive<Cursor<&[u8]>>, name: &str) -> Option<String> {
    let f = z.by_name(name).ok()?;
    let mut s = Vec::new();
    f.take(300_000_000).read_to_end(&mut s).ok()?;
    Some(String::from_utf8_lossy(&s).into_owned())
}

fn doc(s: &str) -> Option<roxmltree::Document<'_>> {
    roxmltree::Document::parse(s).ok()
}

/// "AB12" -> ("AB", 12)
fn cell(r: &str) -> Option<(&str, u32)> {
    let i = r.find(|c: char| c.is_ascii_digit())?;
    Some((&r[..i], r[i..].parse().ok()?))
}

struct Cell {
    row: u32,
    font: usize,
    formula: Option<String>,
    numeric: bool,
}

pub fn check(bytes: &[u8]) -> Result<Outcome> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).context("not a zip container")?;
    let mut o = Outcome::default();

    let wb = read(&mut z, "xl/workbook.xml").context("no xl/workbook.xml")?;
    let rels = read(&mut z, "xl/_rels/workbook.xml.rels").unwrap_or_default();
    let mut target: HashMap<String, String> = HashMap::new();
    if let Some(d) = doc(&rels) {
        for r in d
            .descendants()
            .filter(|n| n.has_tag_name("Relationship") || n.tag_name().name() == "Relationship")
        {
            if let (Some(i), Some(t)) = (r.attribute("Id"), r.attribute("Target")) {
                let t = t.trim_start_matches('/');
                target.insert(
                    i.into(),
                    if t.starts_with("xl/") {
                        t.into()
                    } else {
                        format!("xl/{t}")
                    },
                );
            }
        }
    }
    let mut sheets: Vec<(String, String, String)> = vec![]; // name, path, sheetId
    let mut hidden = vec![];
    if let Some(d) = doc(&wb) {
        for (i, s) in d
            .descendants()
            .filter(|n| n.tag_name().name() == "sheet")
            .enumerate()
        {
            let name = s.attribute("name").unwrap_or("").to_string();
            let rid = s
                .attributes()
                .find(|a| a.name() == "id" && a.namespace().is_some())
                .map(|a| a.value())
                .unwrap_or("");
            let path = target
                .get(rid)
                .cloned()
                .unwrap_or(format!("xl/worksheets/sheet{}.xml", i + 1));
            if s.attribute("state").is_some_and(|x| x != "visible") {
                hidden.push(name.clone());
            }
            sheets.push((name, path, s.attribute("sheetId").unwrap_or("").into()));
        }
    }
    o.ran("data.xlsx_internals", sheets.len() as u64);

    // style index -> font name
    let styles = read(&mut z, "xl/styles.xml").unwrap_or_default();
    let mut fonts: Vec<String> = vec![];
    let mut xf: Vec<usize> = vec![];
    if let Some(d) = doc(&styles) {
        if let Some(f) = d.descendants().find(|n| n.tag_name().name() == "fonts") {
            for x in f.children().filter(|n| n.tag_name().name() == "font") {
                let get = |t: &str| {
                    x.children()
                        .find(|n| n.tag_name().name() == t)
                        .and_then(|n| n.attribute("val"))
                        .unwrap_or("")
                        .to_string()
                };
                fonts.push(format!("{} {}", get("name"), get("sz")).trim().to_string());
            }
        }
        if let Some(c) = d.descendants().find(|n| n.tag_name().name() == "cellXfs") {
            for x in c.children().filter(|n| n.tag_name().name() == "xf") {
                xf.push(
                    x.attribute("fontId")
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0),
                );
            }
        }
    }

    // calcChain: i is the sheet id and is inherited from the previous cell when absent
    let chain = read(&mut z, "xl/calcChain.xml").unwrap_or_default();
    let mut order: HashMap<(String, String), Vec<u32>> = HashMap::new();
    if let Some(d) = doc(&chain) {
        let mut sheet = String::from("1");
        for c in d.descendants().filter(|n| n.tag_name().name() == "c") {
            if let Some(i) = c.attribute("i") {
                sheet = i.into();
            }
            if let Some((col, row)) = c.attribute("r").and_then(cell) {
                order
                    .entry((sheet.clone(), col.into()))
                    .or_default()
                    .push(row);
            }
        }
    }

    for (name, path, id) in &sheets {
        let Some(xml) = read(&mut z, path) else {
            continue;
        };
        let Some(d) = doc(&xml) else { continue };
        let mut cols: BTreeMap<String, Vec<Cell>> = BTreeMap::new();
        let mut hidden_rows = vec![];
        let mut heads: HashMap<String, String> = HashMap::new();
        for r in d.descendants().filter(|n| n.tag_name().name() == "row") {
            if r.attribute("hidden")
                .is_some_and(|v| v == "1" || v == "true")
            {
                hidden_rows.push(
                    r.attribute("r")
                        .and_then(|v| v.parse::<u32>().ok())
                        .unwrap_or(0),
                );
            }
            for c in r.children().filter(|n| n.tag_name().name() == "c") {
                let Some((col, row)) = c.attribute("r").and_then(cell) else {
                    continue;
                };
                let v = c
                    .children()
                    .find(|n| n.tag_name().name() == "v")
                    .and_then(|n| n.text());
                let f = c.children().find(|n| n.tag_name().name() == "f");
                let t = c.attribute("t").unwrap_or("n");
                if v.is_none() && f.is_none() {
                    continue;
                }
                let st: usize = c.attribute("s").and_then(|v| v.parse().ok()).unwrap_or(0);
                if row == 1 && t == "s" {
                    heads.insert(col.into(), format!("{col}1"));
                }
                cols.entry(col.into()).or_default().push(Cell {
                    row,
                    font: xf.get(st).copied().unwrap_or(0),
                    formula: f.map(|n| n.text().unwrap_or("(shared)").to_string()),
                    numeric: t == "n" && v.is_some_and(|x| x.parse::<f64>().is_ok()),
                });
            }
        }
        if !hidden_rows.is_empty() {
            o.push(
                Finding::new(
                    "data.xlsx_hidden",
                    Severity::Low,
                    format!("sheet {name:?} hides {} row(s)", hidden_rows.len()),
                )
                .at(
                    json!({"sheet": name, "rows": hidden_rows.iter().take(30).collect::<Vec<_>>()}),
                ),
            );
        }
        for (col, cells) in &cols {
            // Two fonts among the numbers of one column
            let nums: Vec<&Cell> = cells.iter().filter(|c| c.numeric && c.row > 1).collect();
            if nums.len() >= 20 {
                let mut by: BTreeMap<&str, Vec<u32>> = BTreeMap::new();
                for c in &nums {
                    by.entry(fonts.get(c.font).map(|s| s.as_str()).unwrap_or("?"))
                        .or_default()
                        .push(c.row);
                }
                let minor: usize = nums.len() - by.values().map(|v| v.len()).max().unwrap_or(0);
                if by.len() >= 2 && minor >= 2 {
                    let share = minor as f64 / nums.len() as f64;
                    o.push(
                        Finding::new("data.xlsx_fonts", if share > 0.05 { Severity::High } else { Severity::Medium }, format!("numbers in column {col} of {name:?} use {} different fonts ({:.0}% differ from the main one), which usually means values were pasted from elsewhere", by.len(), share * 100.0))
                            .at(json!({"sheet": name, "column": col}))
                            .evidence(json!(by.iter().map(|(f, r)| json!({"font": f, "cells": r.len(), "example_rows": r.iter().take(8).collect::<Vec<_>>()})).collect::<Vec<_>>())),
                    );
                }
            }
            // Random-number functions, and constants typed over formulas
            let fs: Vec<&Cell> = cells.iter().filter(|c| c.formula.is_some()).collect();
            let rnd: Vec<&&Cell> = fs
                .iter()
                .filter(|c| {
                    let f = c.formula.as_ref().unwrap().to_uppercase();
                    f.contains("RAND(") || f.contains("RANDBETWEEN(") || f.contains("RANDARRAY(")
                })
                .collect();
            if !rnd.is_empty() {
                o.push(
                    Finding::new("data.xlsx_random", Severity::High, format!("column {col} of {name:?} is computed with a random-number function in {} cell(s)", rnd.len()))
                        .at(json!({"sheet": name, "column": col, "rows": rnd.iter().take(10).map(|c| c.row).collect::<Vec<_>>()}))
                        .evidence(json!({"formula": rnd[0].formula})),
                );
            }
            let consts: Vec<u32> = nums
                .iter()
                .filter(|c| c.formula.is_none())
                .map(|c| c.row)
                .collect();
            if fs.len() >= 15 && !consts.is_empty() && consts.len() * 5 <= fs.len() {
                o.push(
                    Finding::new("data.xlsx_overwritten", Severity::Medium, format!("{} typed-in number(s) sit in column {col} of {name:?}, where the other {} cells are formulas", consts.len(), fs.len()))
                        .at(json!({"sheet": name, "column": col, "rows": consts.iter().take(30).collect::<Vec<_>>()})),
                );
            }
            // calcChain order
            if let Some(ch) = order
                .get(&(id.clone(), col.clone()))
                .filter(|c| c.len() >= 15)
            {
                let moved = out_of_place(ch);
                if !moved.is_empty() && moved.len() * 5 <= ch.len() {
                    o.push(
                        Finding::new("data.xlsx_calcchain", Severity::High, format!("{} row(s) of {name:?} were moved after their formulas were written: Excel still calculates them next to other rows", moved.len()))
                            .at(json!({"sheet": name, "column": col, "rows": moved.iter().map(|m| m.0).collect::<Vec<_>>()}))
                            .evidence(json!(moved.iter().take(20).map(|m| json!({"row_now": m.0, "calculated_between_rows": [m.1, m.2]})).collect::<Vec<_>>())),
                    );
                }
            }
        }
    }
    if !hidden.is_empty() {
        o.push(
            Finding::new(
                "data.xlsx_hidden",
                Severity::Low,
                format!("workbook hides sheet(s): {}", hidden.join(", ")),
            )
            .evidence(json!({"sheets": hidden})),
        );
    }
    let core = read(&mut z, "docProps/core.xml").unwrap_or_default();
    let app = read(&mut z, "docProps/app.xml").unwrap_or_default();
    let mut meta = serde_json::Map::new();
    for x in [&core, &app] {
        if let Some(d) = doc(x) {
            for n in d.descendants() {
                if let (
                    "creator" | "lastModifiedBy" | "created" | "modified" | "Application"
                    | "Company",
                    Some(t),
                ) = (n.tag_name().name(), n.text())
                {
                    meta.insert(n.tag_name().name().into(), json!(t));
                }
            }
        }
    }
    if !meta.is_empty() {
        o.notes.push(json!({"workbook_metadata": meta}));
    }
    Ok(o)
}

/// Entries that break an otherwise steady run of row numbers: (row, before, after).
fn out_of_place(ch: &[u32]) -> Vec<(u32, Option<u32>, Option<u32>)> {
    let steps = ch.windows(2).filter(|w| w[0].abs_diff(w[1]) == 1).count();
    if steps * 10 < ch.len() * 6 {
        return vec![]; // no fill-down pattern to compare against
    }
    let up = ch.windows(2).filter(|w| w[1] > w[0]).count() * 2 > ch.len();
    let v: Vec<i64> = ch
        .iter()
        .map(|x| if up { *x as i64 } else { -(*x as i64) })
        .collect();
    // longest increasing subsequence keeps the untouched rows
    let mut tails: Vec<usize> = vec![];
    let mut prev = vec![usize::MAX; v.len()];
    for i in 0..v.len() {
        let p = tails.partition_point(|&t| v[t] < v[i]);
        if p > 0 {
            prev[i] = tails[p - 1];
        }
        if p == tails.len() {
            tails.push(i)
        } else {
            tails[p] = i
        }
    }
    let mut keep = vec![false; v.len()];
    let mut k = *tails.last().unwrap();
    while k != usize::MAX {
        keep[k] = true;
        k = prev[k];
    }
    (0..ch.len())
        .filter(|&i| !keep[i])
        .map(|i| {
            (
                ch[i],
                i.checked_sub(1).map(|j| ch[j]),
                ch.get(i + 1).copied(),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn moved_rows() {
        let mut c: Vec<u32> = (2..60).collect();
        assert!(super::out_of_place(&c).is_empty());
        let r = c.remove(40);
        c.insert(10, r);
        assert_eq!(super::out_of_place(&c), vec![(42, Some(11), Some(12))]);
        c.reverse();
        assert_eq!(super::out_of_place(&c).len(), 1);
    }
}
