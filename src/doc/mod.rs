//! Turns any manuscript format into one `Doc`: visible text, hidden text, tables, references.

pub mod markup;
pub mod pdf;
pub mod refs;
pub mod text;

use crate::stats::tables::Table;
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Text a machine reads but a person does not see.
#[derive(Clone, Debug)]
pub struct Hidden {
    pub text: String,
    pub why: &'static str,
    pub page: Option<u32>,
    pub at: Value,
}

pub struct Embedded {
    pub name: String,
    pub page: Option<u32>,
    pub img: image::DynamicImage,
    pub at: Value,
}

#[derive(Clone, Debug, Default)]
pub struct Ref {
    pub key: String,
    pub raw: String,
    pub title: Option<String>,
    pub year: Option<i32>,
    pub doi: Option<String>,
    pub arxiv: Option<String>,
    pub pmid: Option<String>,
    pub url: Option<String>,
    pub journal: Option<String>,
    /// First author's family name.
    pub author: Option<String>,
    /// Times cited in the body, when the format says so.
    pub cited: Option<u32>,
}

#[derive(Default)]
pub struct Doc {
    pub kind: String,
    pub text: String,
    /// Byte offset in `text` where each page starts.
    pub pages: Vec<usize>,
    pub hidden: Vec<Hidden>,
    pub tables: Vec<Table>,
    pub refs: Vec<Ref>,
    pub images: Vec<Embedded>,
    /// Image files the document points at (JATS).
    pub figures: Vec<String>,
    pub meta: BTreeMap<String, String>,
    pub title: Option<String>,
    pub doi: Option<String>,
    pub year: Option<i32>,
    pub article_type: Option<String>,
    pub notes: Vec<String>,
}

impl Doc {
    pub fn page_of(&self, offset: usize) -> Option<usize> {
        if self.pages.is_empty() {
            None
        } else {
            Some(self.pages.partition_point(|p| *p <= offset).max(1))
        }
    }
    /// Location of a byte offset, in the terms that fit the format.
    pub fn at(&self, offset: usize) -> Value {
        match self.page_of(offset) {
            Some(p) => json!({"page": p}),
            None => {
                json!({"line": 1 + self.text.as_bytes()[..offset.min(self.text.len())].iter().filter(|b| **b == b'\n').count()})
            }
        }
    }
}

/// The text with line breaks removed and hyphenated line ends rejoined, plus a map back
/// to offsets in the original.
pub struct Flat {
    pub text: String,
    map: Vec<(usize, usize)>,
}
impl Flat {
    pub fn new(s: &str) -> Flat {
        let mut text = String::with_capacity(s.len());
        let mut map = vec![];
        let b = s.as_bytes();
        let mut it = s.char_indices().peekable();
        while let Some((i, c)) = it.next() {
            if c == '-'
                && b.get(i + 1) == Some(&b'\n')
                && text.ends_with(|c: char| c.is_lowercase())
                && b.get(i + 2).is_some_and(|c| c.is_ascii_lowercase())
            {
                it.next();
                map.push((text.len(), i + 2));
                continue;
            }
            if c.is_whitespace() || matches!(c, '\u{a0}' | '\u{2009}' | '\u{202f}' | '\u{200a}') {
                if !text.ends_with(' ') {
                    map.push((text.len(), i));
                    text.push(' ');
                } else {
                    map.push((text.len(), i + c.len_utf8()));
                }
                continue;
            }
            if map.last().is_none_or(|(a, o)| text.len() - a != i - o) {
                map.push((text.len(), i));
            }
            match c {
                '\u{fb01}' => text.push_str("fi"),
                '\u{fb02}' => text.push_str("fl"),
                '\u{fb00}' => text.push_str("ff"),
                '\u{fb03}' => text.push_str("ffi"),
                '\u{fb04}' => text.push_str("ffl"),
                '\u{ad}' => {}
                c => text.push(c),
            }
        }
        Flat { text, map }
    }
    pub fn orig(&self, i: usize) -> usize {
        match self.map.partition_point(|m| m.0 <= i).checked_sub(1) {
            Some(k) => self.map[k].1 + (i - self.map[k].0),
            None => i,
        }
    }
}

pub fn snippet(s: &str, a: usize, b: usize, pad: usize) -> String {
    let mut l = a.saturating_sub(pad);
    while !s.is_char_boundary(l) {
        l -= 1;
    }
    let mut r = (b + pad).min(s.len());
    while !s.is_char_boundary(r) {
        r += 1;
    }
    s[l..r].trim().to_string()
}
pub fn clip(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.into()
    } else {
        s.chars().take(n).collect::<String>() + "..."
    }
}

/// `ext` is the lower-case file extension.
pub fn read(bytes: &[u8], ext: &str, want_images: bool) -> Result<Doc> {
    let mut d = if bytes.starts_with(b"%PDF")
        || bytes[..bytes.len().min(1024)]
            .windows(5)
            .any(|w| w == b"%PDF-")
    {
        // a malformed file must not take the whole run down
        match std::panic::catch_unwind(|| pdf::read(bytes, want_images)) {
            Ok(r) => r?,
            Err(_) => bail!("the PDF parser crashed on this file"),
        }
    } else {
        let s = String::from_utf8_lossy(bytes);
        match ext {
            "docx" => markup::docx(bytes, want_images)?,
            "xml" | "nxml" if s.contains("<article") => markup::jats(&s)?,
            "html" | "htm" | "xhtml" => markup::html(&s),
            "tex" | "ltx" => markup::latex(&s),
            "bib" => Doc {
                kind: "bibtex".into(),
                refs: refs::bibtex(&s),
                text: String::new(),
                ..Default::default()
            },
            _ => Doc {
                kind: "text".into(),
                tables: markup::pipe_tables(&s),
                text: s.into_owned(),
                ..Default::default()
            },
        }
    };
    if d.refs.is_empty() {
        d.refs = refs::from_text(&d.text);
    }
    if d.year.is_none() {
        d.year = refs::guess_year(&d);
    }
    Ok(d)
}
