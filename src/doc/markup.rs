//! JATS XML, HTML, LaTeX and Word documents.

use super::{Doc, Embedded, Hidden, refs};
use crate::stats::tables::Table;
use anyhow::{Context, Result};
use regex::Regex;
use roxmltree::Node;
use serde_json::json;
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::sync::LazyLock;

fn name<'a>(n: &Node<'a, '_>) -> &'a str {
    n.tag_name().name()
}
fn kid<'a, 'i>(n: Node<'a, 'i>, t: &str) -> Option<Node<'a, 'i>> {
    n.children().find(|c| name(c) == t)
}
fn deep<'a, 'i>(n: Node<'a, 'i>, t: &str) -> Option<Node<'a, 'i>> {
    n.descendants().find(|c| name(c) == t)
}

/// Text of a node, keeping superscript exponents readable as `10^-5`.
fn flow(n: Node, out: &mut String, skip: &[&str]) {
    for c in n.children() {
        if c.is_text() {
            out.push_str(c.text().unwrap_or(""));
            continue;
        }
        let t = name(&c);
        if skip.contains(&t) {
            continue;
        }
        match t {
            "sup" | "sub" => {
                let mut s = String::new();
                flow(c, &mut s, skip);
                let refs = c.descendants().any(|x| name(&x) == "xref");
                let digit = out.ends_with(|c: char| c.is_ascii_digit());
                if t == "sup" && !refs && digit && s.starts_with(['-', '\u{2212}', '\u{2013}']) {
                    out.push('^');
                } else if refs || (digit && s.starts_with(|c: char| c.is_ascii_digit())) {
                    out.push(if refs { ' ' } else { '^' });
                }
                out.push_str(&s);
            }
            "p" | "title" | "sec" | "abstract" | "list-item" | "caption" | "disp-formula"
            | "td" | "tr" | "label" | "mixed-citation" => {
                if !out.ends_with(['\n', ' ']) && !out.is_empty() {
                    out.push(if t == "td" || t == "label" { ' ' } else { '\n' });
                }
                flow(c, out, skip);
                out.push(if t == "td" || t == "label" { ' ' } else { '\n' });
            }
            "break" => out.push(' '),
            "tex-math" => {}
            _ => flow(c, out, skip),
        }
    }
}
fn txt(n: Node) -> String {
    let mut s = String::new();
    flow(n, &mut s, &[]);
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn grid(t: Node) -> (usize, Vec<Vec<String>>) {
    let mut rows: Vec<Vec<Option<String>>> = vec![];
    let mut head = 0;
    let trs: Vec<Node> = t.descendants().filter(|n| name(n) == "tr").collect();
    for (r, tr) in trs.iter().enumerate() {
        if rows.len() <= r {
            rows.push(vec![]);
        }
        let in_head = tr.ancestors().any(|a| name(&a) == "thead");
        let cells: Vec<Node> = tr
            .children()
            .filter(|c| matches!(name(c), "td" | "th"))
            .collect();
        if in_head || (r == head && !cells.is_empty() && cells.iter().all(|c| name(c) == "th")) {
            head = r + 1;
        }
        let mut c = 0;
        for td in cells {
            while rows[r].get(c).is_some_and(|x| x.is_some()) {
                c += 1;
            }
            let span = |k: &str| {
                td.attribute(k)
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .unwrap_or(1)
                    .clamp(1, 60)
            };
            let (cs, rs) = (span("colspan"), span("rowspan"));
            let s = txt(td);
            for dr in 0..rs {
                while rows.len() <= r + dr {
                    rows.push(vec![]);
                }
                for dc in 0..cs {
                    let row = &mut rows[r + dr];
                    while row.len() <= c + dc {
                        row.push(None);
                    }
                    // a spanned number belongs to one cell only, so it is not summed twice
                    row[c + dc] = Some(if (dr, dc) == (0, 0) || r < head {
                        s.clone()
                    } else {
                        String::new()
                    });
                }
            }
            c += cs;
        }
    }
    (
        head,
        rows.into_iter()
            .map(|r| r.into_iter().map(|c| c.unwrap_or_default()).collect())
            .collect(),
    )
}

pub fn jats(s: &str) -> Result<Doc> {
    let opt = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    let x = roxmltree::Document::parse_with_options(s, opt).context("malformed XML")?;
    let art = deep(x.root(), "article").context("no <article>")?;
    let mut d = Doc {
        kind: "jats".into(),
        article_type: art.attribute("article-type").map(|s| s.into()),
        ..Default::default()
    };
    if let Some(m) = deep(art, "article-meta") {
        d.title = deep(m, "article-title").map(txt);
        d.doi = m
            .descendants()
            .find(|n| name(n) == "article-id" && n.attribute("pub-id-type") == Some("doi"))
            .map(txt);
        d.year = m
            .descendants()
            .filter(|n| name(n) == "pub-date")
            .filter_map(|n| kid(n, "year"))
            .filter_map(|y| txt(y).parse().ok())
            .min();
        if let Some(j) = deep(art, "journal-title") {
            d.meta.insert("journal".into(), txt(j));
        }
        for t in ["kwd-group", "article-categories"] {
            if let Some(k) = deep(m, t) {
                d.meta.insert(t.into(), txt(k));
            }
        }
    }
    if let Some(t) = &d.title {
        d.text = format!("{t}\n");
    }
    for a in art.descendants().filter(|n| name(n) == "abstract") {
        flow(a, &mut d.text, &[]);
        d.text.push('\n');
    }
    if let Some(b) = kid(art, "body") {
        flow(
            b,
            &mut d.text,
            &["table", "graphic", "inline-graphic", "media"],
        );
    }
    if let Some(b) = kid(art, "back") {
        flow(b, &mut d.text, &["ref-list", "table"]);
    }
    for w in art.descendants().filter(|n| name(n) == "table-wrap") {
        for t in w.descendants().filter(|n| name(n) == "table") {
            let (h, cells) = grid(t);
            d.tables.push(Table {
                label: kid(w, "label").map(txt).unwrap_or_default(),
                caption: kid(w, "caption").map(txt).unwrap_or_default(),
                header_rows: h,
                cells,
            });
        }
    }
    for g in art.descendants().filter(|n| name(n) == "graphic") {
        if let Some(h) = g.attributes().find(|a| a.name() == "href") {
            d.figures.push(h.value().into());
        }
    }
    // Citations in the body, expanding ranges such as [3-7]
    let ids: Vec<&str> = art
        .descendants()
        .filter(|n| name(n) == "ref")
        .map(|n| n.attribute("id").unwrap_or(""))
        .collect();
    let pos: HashMap<&str, usize> = ids.iter().enumerate().map(|(i, k)| (*k, i)).collect();
    let mut cited = vec![0u32; ids.len()];
    let mut any = false;
    let xr: Vec<Node> = art
        .descendants()
        .filter(|n| name(n) == "xref" && n.attribute("ref-type") == Some("bibr"))
        .collect();
    for (k, n) in xr.iter().enumerate() {
        for r in n.attribute("rid").unwrap_or("").split_whitespace() {
            let Some(&i) = pos.get(r) else { continue };
            any = true;
            cited[i] += 1;
            if let Some(nx) = xr.get(k + 1)
                && nx.parent() == n.parent()
                && let Some(gap) = n
                    .next_sibling()
                    .filter(|g| g.is_text())
                    .and_then(|g| g.text())
                && matches!(
                    gap.trim(),
                    "-" | "\u{2013}" | "\u{2010}" | "\u{2011}" | "\u{2212}"
                )
                && let Some(&j) = nx.attribute("rid").and_then(|r| pos.get(r))
                && j > i
                && j - i < 60
            {
                cited[i + 1..j].iter_mut().for_each(|c| *c += 1);
            }
        }
    }
    for (i, r) in art.descendants().filter(|n| name(n) == "ref").enumerate() {
        let id = |k: &str| {
            r.descendants()
                .find(|n| name(n) == "pub-id" && n.attribute("pub-id-type") == Some(k))
                .map(txt)
        };
        let raw = r
            .children()
            .find(|c| name(c).contains("citation"))
            .map(txt)
            .unwrap_or_else(|| txt(r));
        let mut e = refs::parse_one(&raw);
        e.key = ids[i].into();
        e.doi = id("doi").map(|d| refs::clean_doi(&d)).or(e.doi);
        e.pmid = id("pmid");
        e.title = deep(r, "article-title").map(txt).or(e.title);
        e.journal = deep(r, "source").map(txt);
        e.author = deep(r, "surname").map(txt);
        e.year = deep(r, "year")
            .and_then(|y| txt(y).get(..4).and_then(|y| y.parse().ok()))
            .or(e.year);
        e.cited = any.then_some(cited[i]);
        d.refs.push(e);
    }
    if d.text.split_whitespace().count() < 100 {
        d.notes
            .push("the XML holds no full text (front matter only)".into());
    }
    Ok(d)
}

static TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<!--.*?-->|<(/?)([a-zA-Z][a-zA-Z0-9:-]*)([^>]*)>").unwrap());
static STYLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?is)style\s*=\s*(?:"([^"]*)"|'([^']*)')"#).unwrap());
static CLASS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?is)\b(class|id)\s*=\s*(?:"([^"]*)"|'([^']*)')"#).unwrap());
static RULE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)([^{}]+)\{([^{}]*)\}").unwrap());

fn css_hides(css: &str) -> Option<&'static str> {
    let c: String = css
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let val = |k: &str| {
        c.split(';').rev().find_map(|p| {
            p.strip_prefix(k)
                .and_then(|v| v.strip_prefix(':'))
                .map(|v| v.replace("!important", ""))
        })
    };
    let white = |v: &str| {
        matches!(
            v,
            "white" | "#fff" | "#ffffff" | "#fefefe" | "rgb(255,255,255)" | "transparent"
        ) || v.starts_with("rgba(") && v.ends_with(",0)")
    };
    let zero = |v: String| {
        v.trim_end_matches(|c: char| c.is_alphabetic() || c == '%')
            .parse::<f64>()
            .is_ok_and(|x| x < 1.5)
    };
    if val("display").is_some_and(|v| v == "none") {
        Some("display:none")
    } else if val("visibility").is_some_and(|v| v == "hidden") {
        Some("visibility:hidden")
    } else if val("opacity").is_some_and(|v| v.parse::<f64>().is_ok_and(|x| x < 0.05)) {
        Some("transparent")
    } else if val("font-size")
        .is_some_and(|v| v.ends_with("px") | v.ends_with("pt") | (v == "0") && zero(v.clone()))
    {
        Some("microscopic font")
    } else if val("color").is_some_and(|v| {
        white(&v)
            || val("background-color")
                .or(val("background"))
                .is_some_and(|b| b == v)
    }) && val("background-color")
        .or(val("background"))
        .is_none_or(|b| white(&b) || Some(b) == val("color"))
    {
        Some("same colour as background")
    } else if ["left", "top", "text-indent", "margin-left", "right"]
        .iter()
        .any(|k| {
            val(k).is_some_and(|v| {
                v.trim_end_matches(|c: char| c.is_alphabetic())
                    .parse::<f64>()
                    .is_ok_and(|x| x <= -900.0)
            })
        })
    {
        Some("outside the page")
    } else if val("clip-path")
        .is_some_and(|v| v.starts_with("inset(100%") || v.starts_with("inset(50%"))
        || val("clip").is_some_and(|v| v.starts_with("rect(0") || v.starts_with("rect(1px"))
    {
        Some("clipped away")
    } else {
        None
    }
}

fn unescape(s: &str) -> String {
    static E: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"&(#x?[0-9a-fA-F]+|[a-zA-Z]+);").unwrap());
    E.replace_all(s, |c: &regex::Captures| {
        let k = &c[1];
        if let Some(h) = k.strip_prefix("#x").or(k.strip_prefix("#X")) {
            return u32::from_str_radix(h, 16)
                .ok()
                .and_then(char::from_u32)
                .map(String::from)
                .unwrap_or_default();
        }
        if let Some(h) = k.strip_prefix('#') {
            return h
                .parse()
                .ok()
                .and_then(char::from_u32)
                .map(String::from)
                .unwrap_or_default();
        }
        match k {
            "amp" => "&",
            "lt" => "<",
            "gt" => ">",
            "quot" => "\"",
            "apos" => "'",
            "nbsp" => " ",
            "ndash" => "\u{2013}",
            "mdash" => "\u{2014}",
            "minus" => "\u{2212}",
            "times" => "\u{d7}",
            _ => return c[0].to_string(),
        }
        .to_string()
    })
    .into_owned()
}

static HTML_TABLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<table\b[^>]*>(.*?)</table\s*>").unwrap());
static HTML_ROW: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<tr\b[^>]*>(.*?)(?:</tr\s*>|\z)").unwrap());
static HTML_CELL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<(t[dh])\b([^>]*)>(.*?)(?:</t[dh]\s*>|\z)").unwrap());
static HTML_SPAN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)(col|row)span\s*=\s*["']?\s*([2-9]|\d\d)"#).unwrap());
static HTML_CAPTION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<caption\b[^>]*>(.*?)</caption").unwrap());

/// Plain tables only: one with merged cells or another table inside is left out, not guessed at.
fn html_tables(s: &str) -> Vec<Table> {
    let clean = |t: &str| {
        let t = unescape(&TAG.replace_all(t, " "));
        t.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let mut out = vec![];
    for (k, t) in HTML_TABLE.captures_iter(s).enumerate() {
        let body = &t[1];
        if HTML_SPAN.is_match(body) || body.to_ascii_lowercase().contains("<table") {
            continue;
        }
        let (mut cells, mut head) = (vec![], 0);
        for r in HTML_ROW.captures_iter(body) {
            let row: Vec<(bool, String)> = HTML_CELL
                .captures_iter(&r[1])
                .map(|c| (c[1].eq_ignore_ascii_case("th"), clean(&c[3])))
                .collect();
            if head == cells.len() && !row.is_empty() && row.iter().all(|c| c.0) {
                head += 1;
            }
            cells.push(row.into_iter().map(|c| c.1).collect());
        }
        out.push(Table {
            label: format!("Table {}", k + 1),
            caption: HTML_CAPTION
                .captures(body)
                .map(|c| clean(&c[1]))
                .unwrap_or_default(),
            header_rows: head,
            cells,
        });
    }
    out
}

/// Tables written with pipes, as in Markdown.
pub fn pipe_tables(s: &str) -> Vec<Table> {
    let row = |l: &str| -> Vec<String> {
        l.trim()
            .trim_matches('|')
            .split('|')
            .map(|c| c.trim().trim_matches(['*', '`']).to_string())
            .collect()
    };
    let rule =
        |l: &str| l.contains('|') && l.contains("---") && l.chars().all(|c| " |:-\t".contains(c));
    let lines: Vec<&str> = s.lines().collect();
    let (mut out, mut i) = (vec![], 1);
    while i < lines.len() {
        if !rule(lines[i]) || !lines[i - 1].contains('|') {
            i += 1;
            continue;
        }
        let mut cells = vec![row(lines[i - 1])];
        i += 1;
        while i < lines.len() && lines[i].contains('|') {
            cells.push(row(lines[i]));
            i += 1;
        }
        out.push(Table {
            label: format!("Table {}", out.len() + 1),
            caption: String::new(),
            header_rows: 1,
            cells,
        });
    }
    out
}

pub fn html(s: &str) -> Doc {
    let mut d = Doc {
        kind: "html".into(),
        tables: html_tables(s),
        ..Default::default()
    };
    // class and id rules that hide things
    let mut hide: HashMap<String, &'static str> = HashMap::new();
    let mut pos = 0;
    let low = s.to_ascii_lowercase();
    while let Some(a) = low[pos..].find("<style").map(|i| i + pos) {
        let e = low[a..].find("</style").map(|i| i + a).unwrap_or(s.len());
        for c in RULE.captures_iter(&s[a..e]) {
            if let Some(w) = css_hides(&c[2]) {
                for sel in c[1].split(',') {
                    hide.insert(
                        sel.trim()
                            .rsplit([' ', '>'])
                            .next()
                            .unwrap_or("")
                            .to_string(),
                        w,
                    );
                }
            }
        }
        pos = e.max(a + 1);
    }
    let mut stack: Vec<(String, Option<&'static str>)> = vec![];
    let mut last = 0;
    let mut raw: Option<String> = None;
    let emit = |d: &mut Doc, t: &str, why: Option<&'static str>, off: usize| {
        let t = unescape(t);
        match why {
            Some(w) if t.chars().filter(|c| c.is_alphanumeric()).count() >= 3 => {
                let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
                let line = 1 + s[..off].matches('\n').count();
                match d.hidden.last_mut() {
                    Some(h) if h.why == w && h.at["until"] == json!(line) => {
                        h.text += " ";
                        h.text += &t;
                    }
                    _ => d.hidden.push(Hidden {
                        text: t,
                        why: w,
                        page: None,
                        at: json!({"line": line, "until": line}),
                    }),
                }
            }
            Some(_) => {}
            None => d.text.push_str(&t),
        }
    };
    for c in TAG.captures_iter(s) {
        let m = c.get(0).unwrap();
        if m.start() < last {
            continue;
        }
        if let Some(r) = &raw {
            // inside <script>/<style>: only its own end tag matters
            if c.get(2).is_some_and(|t| t.as_str().eq_ignore_ascii_case(r)) && &c[1] == "/" {
                raw = None;
                last = m.end();
            }
            continue;
        }
        emit(
            &mut d,
            &s[last..m.start()],
            stack.iter().rev().find_map(|x| x.1),
            last,
        );
        last = m.end();
        let Some(t) = c.get(2).map(|t| t.as_str().to_lowercase()) else {
            let t = m
                .as_str()
                .trim_start_matches("<!--")
                .trim_end_matches("-->")
                .trim();
            if t.len() > 30 {
                d.hidden.push(Hidden {
                    text: super::clip(t, 3000),
                    why: "HTML comment",
                    page: None,
                    at: json!({"line": 1 + s[..m.start()].matches('\n').count()}),
                });
            }
            continue;
        };
        if matches!(
            t.as_str(),
            "p" | "div" | "br" | "li" | "tr" | "h1" | "h2" | "h3" | "h4" | "td" | "th" | "section"
        ) && !d.text.ends_with('\n')
        {
            d.text.push(if t == "td" || t == "th" { ' ' } else { '\n' });
        }
        if &c[1] == "/" {
            if let Some(i) = stack.iter().rposition(|x| x.0 == t) {
                stack.truncate(i);
            }
            continue;
        }
        let attrs = &c[3];
        if t == "script" || t == "style" {
            raw = Some(t);
            continue;
        }
        if attrs.ends_with('/')
            || matches!(
                t.as_str(),
                "br" | "img"
                    | "meta"
                    | "link"
                    | "hr"
                    | "input"
                    | "source"
                    | "wbr"
                    | "col"
                    | "base"
                    | "area"
                    | "embed"
                    | "track"
            )
        {
            continue;
        }
        let mut why = STYLE
            .captures(attrs)
            .and_then(|s| css_hides(s.get(1).or(s.get(2)).unwrap().as_str()))
            .or(hide.get(&t).copied());
        for k in CLASS.captures_iter(attrs) {
            let pre = if k[1].eq_ignore_ascii_case("id") {
                "#"
            } else {
                "."
            };
            for v in k.get(2).or(k.get(3)).unwrap().as_str().split_whitespace() {
                why = why.or(hide.get(&format!("{pre}{v}")).copied());
            }
        }
        if attrs.split_whitespace().any(|a| a == "hidden") {
            why = why.or(Some("hidden attribute"));
        }
        stack.push((t, why));
    }
    emit(
        &mut d,
        &s[last.min(s.len())..],
        stack.iter().rev().find_map(|x| x.1),
        last.min(s.len()),
    );
    if let Some(a) = low.find("<title") {
        d.title = s[a..]
            .split_once('>')
            .and_then(|x| x.1.split_once('<'))
            .map(|x| unescape(x.0).trim().to_string());
    }
    d
}

static TEX_WHITE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\\(?:textcolor|color|colorbox)\s*(?:\[[^\]]*\])?\{\s*(?:white|1\s*,\s*1\s*,\s*1|1(?:\.0)?|FFFFFF|255\s*,\s*255\s*,\s*255)\s*\}").unwrap()
});
static TEX_SMALL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\\fontsize\s*\{\s*(0?\.\d+|0|1)\s*(?:pt)?\s*\}\s*\{[^}]*\}\s*\\selectfont|\\scalebox\s*\{\s*0?\.0\d*\s*\}|\\(?:phantom|hphantom|vphantom)\b|\\transparent\s*\{\s*0(?:\.0\d*)?\s*\}").unwrap()
});
static TEX_CMD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\\(?:cite[a-z]*|ref|eqref|label|includegraphics|usepackage|documentclass|bibliography|bibliographystyle|input|include)\*?(?:\[[^\]]*\])*\{[^}]*\}|\\begin\{[^}]*\}(?:\[[^\]]*\])?|\\end\{[^}]*\}|\\[a-zA-Z@]+\*?(?:\[[^\]]*\])?|[{}~]").unwrap()
});
static TEX_COMMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)(^|[^\\])%(.*)$").unwrap());

/// The argument or group that follows position `i`.
fn tex_group(s: &str, i: usize) -> &str {
    let b = s.as_bytes();
    let mut k = i;
    while k < b.len() && b[k].is_ascii_whitespace() {
        k += 1;
    }
    let (mut depth, start) = if b.get(k) == Some(&b'{') {
        (0i32, k)
    } else {
        (1, i)
    };
    for j in start..b.len() {
        match b[j] {
            b'{' if j == 0 || b[j - 1] != b'\\' => depth += 1,
            b'}' if j == 0 || b[j - 1] != b'\\' => {
                depth -= 1;
                if depth <= 0 {
                    return s[start..j].trim_start_matches('{');
                }
            }
            _ => {}
        }
    }
    let mut e = (start + 2000).min(s.len());
    while !s.is_char_boundary(e) {
        e -= 1;
    }
    &s[start..e]
}

pub fn latex(s: &str) -> Doc {
    let mut d = Doc {
        kind: "latex".into(),
        ..Default::default()
    };
    let line = |o: usize| json!({"line": 1 + s[..o].matches('\n').count()});
    for (re, why) in [
        (&TEX_WHITE, "white text"),
        (&TEX_SMALL, "microscopic or phantom text"),
    ] {
        for m in re.find_iter(s) {
            let g = tex_group(s, m.end());
            let t = TEX_CMD
                .replace_all(g, " ")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if t.chars().filter(|c| c.is_alphabetic()).count() >= 3 {
                d.hidden.push(Hidden {
                    text: super::clip(&t, 3000),
                    why,
                    page: None,
                    at: line(m.start()),
                });
            }
        }
    }
    let body = TEX_COMMENT.replace_all(s, "$1");
    let body = body
        .split_once("\\begin{document}")
        .map(|x| x.1.to_string())
        .unwrap_or(body.into_owned());
    d.text = TEX_CMD
        .replace_all(&body, |c: &regex::Captures| {
            if c[0].starts_with("\\cite") {
                "[cite]"
            } else {
                " "
            }
        })
        .into_owned();
    static ITEM: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?s)\\bibitem(?:\[[^\]]*\])?\{([^}]*)\}(.*?)(?:\\bibitem|\\end\{thebibliography\}|$)",
        )
        .unwrap()
    });
    let mut p = 0;
    while let Some(c) = ITEM.captures_at(s, p) {
        let mut r = refs::parse_one(&TEX_CMD.replace_all(&c[2], " "));
        r.key = c[1].into();
        r.cited = Some(s.matches(r.key.as_str()).count().saturating_sub(1) as u32);
        d.refs.push(r);
        p = c.get(2).unwrap().end().max(p + 1);
        if p >= s.len() {
            break;
        }
    }
    d
}

pub fn docx(bytes: &[u8], want_images: bool) -> Result<Doc> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).context("not a Word document")?;
    let mut d = Doc {
        kind: "docx".into(),
        ..Default::default()
    };
    let mut get = |n: &str| -> Option<Vec<u8>> {
        let mut v = vec![];
        z.by_name(n)
            .ok()?
            .take(300_000_000)
            .read_to_end(&mut v)
            .ok()?;
        Some(v)
    };
    let body = get("word/document.xml").context("no word/document.xml")?;
    let core = get("docProps/core.xml").unwrap_or_default();
    let body = String::from_utf8_lossy(&body).into_owned();
    let x = roxmltree::Document::parse(&body)?;
    let mut para = 0;
    for p in x.descendants().filter(|n| name(n) == "p") {
        para += 1;
        let shade = p.descendants().any(|n| {
            name(&n) == "shd"
                && n.attributes()
                    .any(|a| a.name() == "fill" && !matches!(a.value(), "auto" | "FFFFFF"))
        });
        for r in p.descendants().filter(|n| name(n) == "r") {
            let t: String = r
                .children()
                .filter(|n| matches!(name(n), "t" | "tab" | "br"))
                .map(|n| n.text().unwrap_or(" "))
                .collect();
            if t.is_empty() {
                continue;
            }
            let pr = kid(r, "rPr");
            let val = |k: &str| {
                pr.and_then(|p| kid(p, k)).map(|n| {
                    n.attributes()
                        .find(|a| a.name() == "val")
                        .map(|a| a.value().to_string())
                        .unwrap_or("1".into())
                })
            };
            let why = if val("vanish").is_some_and(|v| v != "0" && v != "false") {
                Some("hidden-text formatting")
            } else if val("color").is_some_and(|c| c.eq_ignore_ascii_case("FFFFFF")) && !shade {
                Some("same colour as background")
            } else if val("sz")
                .and_then(|v| v.parse::<f64>().ok())
                .is_some_and(|v| v <= 3.0)
            {
                Some("microscopic font")
            } else {
                None
            };
            match why {
                Some(w) => match d.hidden.last_mut() {
                    Some(h) if h.why == w && h.at["paragraph"] == json!(para) => h.text += &t,
                    _ => d.hidden.push(Hidden {
                        text: t,
                        why: w,
                        page: None,
                        at: json!({"paragraph": para}),
                    }),
                },
                None => d.text.push_str(&t),
            }
        }
        d.text.push('\n');
    }
    if let Ok(x) = roxmltree::Document::parse(&String::from_utf8_lossy(&core)) {
        for n in x.descendants() {
            if let (
                k @ ("title" | "creator" | "keywords" | "description" | "subject"
                | "lastModifiedBy"),
                Some(t),
            ) = (name(&n), n.text())
            {
                d.meta.insert(k.into(), t.into());
            }
        }
    }
    if want_images {
        let names: Vec<String> = zip::ZipArchive::new(Cursor::new(bytes))?
            .file_names()
            .flatten()
            .map(|s| s.into_owned())
            .filter(|n| n.starts_with("word/media/"))
            .collect();
        for n in names {
            if let Some(img) = get(&n).and_then(|b| image::load_from_memory(&b).ok()) {
                d.images.push(Embedded {
                    at: json!({"part": n}),
                    name: n,
                    page: None,
                    img,
                });
            }
        }
    }
    Ok(d)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn html_and_pipe_tables() {
        let h = html(
            "<p>x</p><table><caption>Scores</caption><tr><th>Item</th><th>M (n = 9)</th></tr><tr><td>A<sup>a</sup></td><td>4.00</td></tr></table><table><tr><td rowspan=2>a</td></tr></table>",
        );
        assert_eq!(h.tables.len(), 1); // the one with merged cells is left out
        assert_eq!(
            (h.tables[0].header_rows, h.tables[0].caption.as_str()),
            (1, "Scores")
        );
        assert_eq!(h.tables[0].cells[1], ["A a", "4.00"]);
        let p = pipe_tables("text | with pipe\n\n| a | b |\n|---|:-:|\n| 1 | **2** |\nend");
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].cells, [["a", "b"], ["1", "2"]]);
    }
}
