//! Loads delimited text and spreadsheets into typed columns.

use crate::num::Dec;
use anyhow::{Context, Result, bail};
use calamine::{Data, Reader};
use std::path::Path;

#[derive(Clone, Debug, Default)]
pub struct Column {
    pub name: String,
    pub raw: Vec<String>,
    pub num: Vec<Option<f64>>,
    /// Most decimals seen in any value.
    pub dp: u32,
    pub n_num: usize,
    pub distinct: usize,
}

impl Column {
    pub fn new(name: String, raw: Vec<String>) -> Self {
        let mut dp = 0;
        let mut n_num = 0;
        let num: Vec<Option<f64>> = raw
            .iter()
            .map(|s| {
                let t = s.trim();
                if t.is_empty() {
                    return None;
                }
                let v = match Dec::parse(t) {
                    Some(d) => {
                        dp = dp.max(d.dp);
                        Some(d.f())
                    }
                    None => t.parse::<f64>().ok().filter(|x| x.is_finite()),
                };
                if v.is_some() {
                    n_num += 1;
                }
                v
            })
            .collect();
        let distinct = raw
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect::<std::collections::HashSet<_>>()
            .len();
        Column {
            name,
            raw,
            num,
            dp,
            n_num,
            distinct,
        }
    }
    pub fn filled(&self) -> usize {
        self.raw.iter().filter(|s| !is_missing(s)).count()
    }
    pub fn numeric(&self) -> bool {
        self.n_num >= 8 && self.n_num * 10 >= self.filled() * 9
    }
    pub fn values(&self) -> Vec<f64> {
        self.num.iter().flatten().copied().collect()
    }
    /// 1,2,3,... or any strictly regular counter.
    pub fn is_index(&self) -> bool {
        let v = self.values();
        if v.len() < 5 {
            return false;
        }
        let d = v[1] - v[0];
        let reg = v
            .windows(2)
            .filter(|w| (w[1] - w[0] - d).abs() < 1e-9)
            .count();
        let steps = v
            .windows(2)
            .filter(|w| (w[1] - w[0] - 1.0).abs() < 1e-9)
            .count();
        (d != 0.0 && reg * 10 >= (v.len() - 1) * 9) || steps * 10 >= (v.len() - 1) * 8
    }
}

pub fn is_missing(s: &str) -> bool {
    matches!(
        s.trim(),
        "" | "NA" | "N/A" | "NaN" | "nan" | "." | "-" | "null" | "NULL" | "None"
    )
}

#[derive(Clone, Debug, Default)]
pub struct Sheet {
    pub name: String,
    pub cols: Vec<Column>,
    pub rows: usize,
    /// Spreadsheet row number of the first data row, for reporting.
    pub first_row: usize,
}

impl Sheet {
    pub fn from_grid(name: &str, grid: Vec<Vec<String>>) -> Sheet {
        let grid: Vec<Vec<String>> = {
            // drop leading empty rows
            let skip = grid
                .iter()
                .take_while(|r| r.iter().all(|c| c.trim().is_empty()))
                .count();
            grid.into_iter().skip(skip).collect()
        };
        let width = grid.iter().map(|r| r.len()).max().unwrap_or(0);
        let head = grid.first().is_some_and(|r| {
            let filled: Vec<&String> = r.iter().filter(|c| !c.trim().is_empty()).collect();
            !filled.is_empty()
                && filled.iter().filter(|c| Dec::parse(c).is_none()).count() * 2 > filled.len()
        });
        let body = if head { &grid[1..] } else { &grid[..] };
        let cols = (0..width)
            .map(|c| {
                let name = if head {
                    grid[0].get(c).cloned().unwrap_or_default()
                } else {
                    String::new()
                };
                let name = if name.trim().is_empty() {
                    format!("col{}", c + 1)
                } else {
                    name.trim().to_string()
                };
                Column::new(
                    name,
                    body.iter()
                        .map(|r| r.get(c).cloned().unwrap_or_default())
                        .collect(),
                )
            })
            .collect();
        Sheet {
            name: name.into(),
            cols,
            rows: body.len(),
            first_row: if head { 2 } else { 1 },
        }
    }
    pub fn col(&self, name: &str) -> Option<&Column> {
        self.cols.iter().find(|c| c.name == name)
    }
}

pub fn delimited(bytes: &[u8], name: &str) -> Result<Sheet> {
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim_start_matches('\u{feff}');
    let first: String = text.lines().take(5).collect::<Vec<_>>().join("\n");
    let sep = [b'\t', b';', b',', b'|']
        .into_iter()
        .max_by_key(|s| first.bytes().filter(|b| b == s).count())
        .unwrap();
    let mut r = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .delimiter(sep)
        .from_reader(text.as_bytes());
    let mut grid = vec![];
    for rec in r.records() {
        let rec = rec.context("malformed delimited file")?;
        grid.push(rec.iter().map(|s| s.to_string()).collect());
        if grid.len() > 2_000_000 {
            bail!("more than 2,000,000 rows");
        }
    }
    Ok(Sheet::from_grid(name, grid))
}

pub fn load(path: &Path) -> Result<Vec<Sheet>> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    match ext.as_str() {
        "xlsx" | "xlsm" | "xls" | "ods" | "xlsb" => {
            let mut wb = calamine::open_workbook_auto(path).context("opening workbook")?;
            let names = wb.sheet_names().to_vec();
            let mut out = vec![];
            for n in names {
                let Ok(r) = wb.worksheet_range(&n) else {
                    continue;
                };
                let grid = r
                    .rows()
                    .map(|row| {
                        row.iter()
                            .map(|c| match c {
                                Data::Empty => String::new(),
                                Data::Float(f) => format!("{f}"),
                                other => other.to_string(),
                            })
                            .collect()
                    })
                    .collect();
                let mut s = Sheet::from_grid(&n, grid);
                s.first_row += r.start().map(|s| s.0 as usize).unwrap_or(0);
                out.push(s);
            }
            Ok(out)
        }
        _ => Ok(vec![delimited(&std::fs::read(path)?, name)?]),
    }
}
