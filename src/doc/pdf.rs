//! A small PDF interpreter that works out which text a reader can actually see.
//!
//! Extracted text (what a language model reads) and painted text (what a person sees)
//! differ when the text is white, microscopic, transparent, clipped, off the page, under
//! another object, in rendering mode 3, or in a layer that is switched off. This walks
//! the drawing operators and records, for every run of text, whether and why it is hidden.

use super::{Doc, Embedded, Hidden};
use anyhow::{Context, Result};
use lopdf::content::Content;
use lopdf::{Dictionary, Document, Encoding, Object, ObjectId};
use serde_json::json;
use std::collections::{HashMap, HashSet};

type M = [f64; 6];
fn mul(a: M, b: M) -> M {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
        a[4] * b[0] + a[5] * b[2] + b[4],
        a[4] * b[1] + a[5] * b[3] + b[5],
    ]
}
fn pt(m: M, x: f64, y: f64) -> (f64, f64) {
    (x * m[0] + y * m[2] + m[4], x * m[1] + y * m[3] + m[5])
}
#[derive(Clone, Copy, Debug)]
struct Box4(f64, f64, f64, f64);
impl Box4 {
    const ALL: Box4 = Box4(-1e9, -1e9, 1e9, 1e9);
    fn of(p: &[(f64, f64)]) -> Box4 {
        p.iter()
            .fold(Box4(f64::MAX, f64::MAX, f64::MIN, f64::MIN), |b, q| {
                Box4(b.0.min(q.0), b.1.min(q.1), b.2.max(q.0), b.3.max(q.1))
            })
    }
    fn has(&self, x: f64, y: f64) -> bool {
        x >= self.0 && x <= self.2 && y >= self.1 && y <= self.3
    }
    fn cut(&self, o: Box4) -> Box4 {
        Box4(
            self.0.max(o.0),
            self.1.max(o.1),
            self.2.min(o.2),
            self.3.min(o.3),
        )
    }
}

fn num(o: &Object) -> Option<f64> {
    match o {
        Object::Integer(i) => Some(*i as f64),
        Object::Real(r) => Some(*r as f64),
        _ => None,
    }
}
fn nums(v: &[Object]) -> Vec<f64> {
    v.iter().filter_map(num).collect()
}

type Rgb = Option<[f64; 3]>;
fn rgb(v: &[f64]) -> Rgb {
    match v {
        [g] => Some([*g; 3]),
        [r, g, b] => Some([*r, *g, *b]),
        [c, m, y, k] => Some([
            (1.0 - c) * (1.0 - k),
            (1.0 - m) * (1.0 - k),
            (1.0 - y) * (1.0 - k),
        ]),
        _ => None,
    }
}

struct Font<'a> {
    enc: Option<Encoding<'a>>,
    widths: HashMap<u32, f64>,
    default: f64,
    two: bool,
    /// Type 3 glyph space may not be 1/1000.
    unit: f64,
}

#[derive(Clone)]
struct Gs {
    ctm: M,
    fill: Rgb,
    /// Colour space of `sc`/`scn` is one we can turn into RGB.
    plain: bool,
    alpha: f64,
    clip: Box4,
    font: Option<ObjKey>,
    size: f64,
    tc: f64,
    tw: f64,
    tz: f64,
    tl: f64,
    rise: f64,
    mode: i64,
}
type ObjKey = usize;

struct Run {
    text: String,
    b: Box4,
    size: f64,
    fill: Rgb,
    alpha: f64,
    mode: i64,
    clipped: bool,
    off: bool,
    order: usize,
    horizontal: bool,
}
struct Paint {
    b: Box4,
    fill: Rgb,
    rect: bool,
    opaque: bool,
    order: usize,
    image: bool,
}

struct Walk<'a> {
    doc: &'a Document,
    fonts: Vec<Font<'a>>,
    font_ix: HashMap<*const Dictionary, usize>,
    runs: Vec<Run>,
    paints: Vec<Paint>,
    order: usize,
    off: &'a HashSet<ObjectId>,
    actual: Vec<(String, usize)>,
    depth: usize,
    images: Vec<(ObjectId, Box4)>,
    ops: usize,
}

fn sub<'a>(doc: &'a Document, d: &'a Dictionary, k: &[u8]) -> Option<&'a Dictionary> {
    d.get_deref(k, doc).ok().and_then(|o| o.as_dict().ok())
}

fn load_font<'a>(doc: &'a Document, f: &'a Dictionary) -> Font<'a> {
    let mut widths = HashMap::new();
    let mut default = 0.5;
    let t = f.get(b"Subtype").and_then(|s| s.as_name()).unwrap_or(b"");
    let mut unit = 0.001;
    if t == b"Type3"
        && let Ok(m) = f.get_deref(b"FontMatrix", doc).and_then(|o| o.as_array())
        && let Some(a) = m.first().and_then(num)
    {
        unit = a.abs();
    }
    let two = t == b"Type0";
    if two {
        default = 1.0;
        if let Some(d) = f
            .get_deref(b"DescendantFonts", doc)
            .ok()
            .and_then(|o| o.as_array().ok())
            .and_then(|a| a.first())
            .and_then(|o| doc.dereference(o).ok())
            .and_then(|o| o.1.as_dict().ok())
        {
            if let Some(w) = d.get_deref(b"DW", doc).ok().and_then(num) {
                default = w * 0.001;
            }
            if let Ok(w) = d.get_deref(b"W", doc).and_then(|o| o.as_array()) {
                let mut i = 0;
                while i + 1 < w.len() {
                    let Some(a) = num(&w[i]) else { break };
                    match doc.dereference(&w[i + 1]).map(|x| x.1) {
                        Ok(Object::Array(l)) => {
                            for (k, x) in l.iter().enumerate() {
                                widths.insert(a as u32 + k as u32, num(x).unwrap_or(0.0) * 0.001);
                            }
                            i += 2;
                        }
                        Ok(b) => {
                            let (Some(b), Some(x)) = (num(b), w.get(i + 2).and_then(num)) else {
                                break;
                            };
                            for c in a as u32..=(b as u32).min(a as u32 + 70_000) {
                                widths.insert(c, x * 0.001);
                            }
                            i += 3;
                        }
                        _ => break,
                    }
                }
            }
        }
    } else if let Ok(w) = f.get_deref(b"Widths", doc).and_then(|o| o.as_array()) {
        let first = f
            .get_deref(b"FirstChar", doc)
            .ok()
            .and_then(num)
            .unwrap_or(0.0) as u32;
        for (k, x) in w.iter().enumerate() {
            if let Some(x) = doc.dereference(x).ok().and_then(|o| num(o.1)) {
                widths.insert(first + k as u32, x * unit);
            }
        }
    }
    Font {
        enc: f.get_font_encoding_with_limit(doc, 50_000_000).ok(),
        widths,
        default,
        two,
        unit,
    }
}

impl<'a> Walk<'a> {
    fn font(&mut self, res: Option<&'a Dictionary>, name: &[u8]) -> Option<usize> {
        let f = sub(self.doc, sub(self.doc, res?, b"Font")?, name)?;
        let key = f as *const Dictionary;
        if let Some(i) = self.font_ix.get(&key) {
            return Some(*i);
        }
        self.fonts.push(load_font(self.doc, f));
        self.font_ix.insert(key, self.fonts.len() - 1);
        Some(self.fonts.len() - 1)
    }

    /// Is this optional-content entry (group or membership dict) switched off?
    fn layer_off(&self, o: &Object) -> bool {
        if let Object::Reference(id) = o
            && self.off.contains(id)
        {
            return true;
        }
        let Ok((_, Object::Dictionary(d))) = self.doc.dereference(o) else {
            return false;
        };
        match d.get(b"OCGs") {
            Ok(Object::Reference(id)) => self.off.contains(id),
            Ok(Object::Array(a)) => {
                !a.is_empty()
                    && a.iter()
                        .all(|x| matches!(x, Object::Reference(id) if self.off.contains(id)))
            }
            _ => false,
        }
    }

    fn run(&mut self, bytes: &[u8], res: Option<&'a Dictionary>, start: Gs, mut off: usize) {
        let Ok(content) = Content::decode(bytes) else {
            return;
        };
        let mut g = start;
        let mut stack: Vec<Gs> = vec![];
        let (mut tm, mut tlm) = (
            [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        );
        let mut path: Vec<(f64, f64)> = vec![];
        let mut rects = 0;
        let mut segs = 0;
        let mut clip_next = false;
        let mut marks: Vec<(bool, Option<(String, usize)>)> = vec![];
        for op in &content.operations {
            self.ops += 1;
            if self.ops > 6_000_000 {
                return;
            }
            self.order += 1;
            let a = &op.operands;
            let n = nums(a);
            match op.operator.as_str() {
                "q" => stack.push(g.clone()),
                "Q" => {
                    if let Some(x) = stack.pop() {
                        g = x;
                    }
                }
                "cm" if n.len() == 6 => g.ctm = mul([n[0], n[1], n[2], n[3], n[4], n[5]], g.ctm),
                "g" | "rg" | "k" => {
                    g.fill = rgb(&n);
                    g.plain = true;
                }
                "cs" => {
                    let name = a.first().and_then(|o| o.as_name().ok()).unwrap_or(b"");
                    g.plain = self.plain_space(res, name);
                    g.fill = if g.plain { Some([0.0; 3]) } else { None };
                }
                "sc" | "scn" => {
                    g.fill = if g.plain && n.len() == a.len() {
                        rgb(&n)
                    } else {
                        None
                    };
                }
                "gs" => {
                    if let Some(d) =
                        res.and_then(|r| sub(self.doc, r, b"ExtGState"))
                            .and_then(|e| {
                                a.first()
                                    .and_then(|o| o.as_name().ok())
                                    .and_then(|n| sub(self.doc, e, n))
                            })
                    {
                        if let Some(x) = d.get_deref(b"ca", self.doc).ok().and_then(num) {
                            g.alpha = x;
                        }
                        if let Ok(f) = d.get_deref(b"Font", self.doc).and_then(|o| o.as_array())
                            && f.len() == 2
                            && let Some(fd) = self
                                .doc
                                .dereference(&f[0])
                                .ok()
                                .and_then(|o| o.1.as_dict().ok())
                        {
                            self.fonts.push(load_font(self.doc, fd));
                            g.font = Some(self.fonts.len() - 1);
                            g.size = num(&f[1]).unwrap_or(g.size);
                        }
                    }
                }
                // paths
                "re" if n.len() == 4 => {
                    let (x, y, w, h) = (n[0], n[1], n[2], n[3]);
                    path.extend([
                        pt(g.ctm, x, y),
                        pt(g.ctm, x + w, y),
                        pt(g.ctm, x + w, y + h),
                        pt(g.ctm, x, y + h),
                    ]);
                    rects += 1;
                }
                "m" | "l" if n.len() == 2 => {
                    path.push(pt(g.ctm, n[0], n[1]));
                    segs += 1;
                }
                "c" | "v" | "y" => {
                    path.extend(n.chunks_exact(2).map(|p| pt(g.ctm, p[0], p[1])));
                    segs += 100;
                }
                "W" | "W*" => clip_next = true,
                "f" | "F" | "f*" | "b" | "b*" | "B" | "B*" | "n" | "s" | "S" => {
                    if !path.is_empty() {
                        let b = Box4::of(&path);
                        if op.operator != "n"
                            && op.operator != "s"
                            && op.operator != "S"
                            && off == 0
                        {
                            // four corners, all on the bounding box: also a rectangle
                            let corner = |p: &(f64, f64)| {
                                ((p.0 - b.0).abs() < 0.01 || (p.0 - b.2).abs() < 0.01)
                                    && ((p.1 - b.1).abs() < 0.01 || (p.1 - b.3).abs() < 0.01)
                            };
                            let rect = (rects == 1 && segs == 0)
                                || (rects == 0
                                    && (4..=5).contains(&segs)
                                    && path.iter().all(corner));
                            self.paints.push(Paint {
                                b: b.cut(g.clip),
                                fill: g.fill,
                                rect,
                                opaque: g.alpha > 0.97,
                                order: self.order,
                                image: false,
                            });
                        }
                        if clip_next {
                            g.clip = g.clip.cut(b);
                        }
                    }
                    clip_next = false;
                    path.clear();
                    rects = 0;
                    segs = 0;
                }
                "sh" => self.paints.push(Paint {
                    b: g.clip,
                    fill: None,
                    rect: false,
                    opaque: false,
                    order: self.order,
                    image: false,
                }),
                "BI" => {
                    let b = Box4::of(&[
                        pt(g.ctm, 0.0, 0.0),
                        pt(g.ctm, 1.0, 0.0),
                        pt(g.ctm, 1.0, 1.0),
                        pt(g.ctm, 0.0, 1.0),
                    ]);
                    self.paints.push(Paint {
                        b: b.cut(g.clip),
                        fill: None,
                        rect: false,
                        opaque: false,
                        order: self.order,
                        image: true,
                    });
                }
                "Do" => {
                    let Some((id, st)) = res
                        .and_then(|r| sub(self.doc, r, b"XObject"))
                        .and_then(|x| {
                            a.first()
                                .and_then(|o| o.as_name().ok())
                                .and_then(|n| x.get(n).ok())
                        })
                        .and_then(|o| self.doc.dereference(o).ok())
                        .and_then(|(i, o)| o.as_stream().ok().map(|s| (i, s)))
                    else {
                        continue;
                    };
                    let hide = st.dict.get(b"OC").is_ok_and(|o| self.layer_off(o));
                    match st
                        .dict
                        .get(b"Subtype")
                        .and_then(|s| s.as_name())
                        .unwrap_or(b"")
                    {
                        b"Image" => {
                            let b = Box4::of(&[
                                pt(g.ctm, 0.0, 0.0),
                                pt(g.ctm, 1.0, 0.0),
                                pt(g.ctm, 1.0, 1.0),
                                pt(g.ctm, 0.0, 1.0),
                            ]);
                            let masked = st.dict.has(b"SMask")
                                || st.dict.has(b"Mask")
                                || st.dict.has(b"ImageMask");
                            if off == 0 && !hide {
                                self.paints.push(Paint {
                                    b: b.cut(g.clip),
                                    fill: None,
                                    rect: !masked,
                                    opaque: !masked && g.alpha > 0.97,
                                    order: self.order,
                                    image: true,
                                });
                                if let Some(id) = id {
                                    self.images.push((id, b));
                                }
                            }
                        }
                        b"Form" if self.depth < 12 => {
                            let mut g2 = g.clone();
                            if let Ok(m) = st
                                .dict
                                .get_deref(b"Matrix", self.doc)
                                .and_then(|o| o.as_array())
                            {
                                let m = nums(m);
                                if m.len() == 6 {
                                    g2.ctm = mul([m[0], m[1], m[2], m[3], m[4], m[5]], g2.ctm);
                                }
                            }
                            if let Ok(bb) = st
                                .dict
                                .get_deref(b"BBox", self.doc)
                                .and_then(|o| o.as_array())
                            {
                                let v = nums(bb);
                                if v.len() == 4 {
                                    g2.clip = g2.clip.cut(Box4::of(&[
                                        pt(g2.ctm, v[0], v[1]),
                                        pt(g2.ctm, v[2], v[1]),
                                        pt(g2.ctm, v[2], v[3]),
                                        pt(g2.ctm, v[0], v[3]),
                                    ]));
                                }
                            }
                            let r2 = sub(self.doc, &st.dict, b"Resources").or(res);
                            if let Ok(c) = st.get_plain_content_with_limit(100_000_000) {
                                self.depth += 1;
                                self.run(&c, r2, g2, off + hide as usize);
                                self.depth -= 1;
                            }
                        }
                        _ => {}
                    }
                }
                // marked content
                "BMC" => marks.push((false, None)),
                "BDC" => {
                    let props = a.get(1).and_then(|o| match o {
                        Object::Name(k) => res
                            .and_then(|r| sub(self.doc, r, b"Properties"))
                            .and_then(|p| p.get(k).ok()),
                        o => Some(o),
                    });
                    let hide = a.first().and_then(|o| o.as_name().ok()) == Some(b"OC")
                        && props.is_some_and(|o| self.layer_off(o));
                    off += hide as usize;
                    let act = props
                        .and_then(|o| self.doc.dereference(o).ok())
                        .and_then(|o| o.1.as_dict().ok())
                        .and_then(|d| d.get_deref(b"ActualText", self.doc).ok())
                        .and_then(|o| lopdf::decode_text_string(o).ok())
                        .map(|t| (t, self.runs.len()));
                    marks.push((hide, act));
                }
                "EMC" => {
                    if let Some((h, act)) = marks.pop() {
                        off -= h as usize;
                        if let Some((t, from)) = act {
                            let shown: usize = self.runs[from.min(self.runs.len())..]
                                .iter()
                                .map(|r| r.text.chars().count())
                                .sum();
                            if t.chars().count() > 60 && t.chars().count() > shown * 2 {
                                self.actual.push((t, self.order));
                            }
                        }
                    }
                }
                // text
                "BT" => {
                    tm = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
                    tlm = tm;
                }
                "Tf" => {
                    g.font = a
                        .first()
                        .and_then(|o| o.as_name().ok())
                        .and_then(|n| self.font(res, n));
                    g.size = n.last().copied().unwrap_or(g.size);
                }
                "Tc" => g.tc = n.first().copied().unwrap_or(0.0),
                "Tw" => g.tw = n.first().copied().unwrap_or(0.0),
                "Tz" => g.tz = n.first().copied().unwrap_or(100.0) / 100.0,
                "TL" => g.tl = n.first().copied().unwrap_or(0.0),
                "Ts" => g.rise = n.first().copied().unwrap_or(0.0),
                "Tr" => g.mode = n.first().copied().unwrap_or(0.0) as i64,
                "Td" | "TD" if n.len() == 2 => {
                    if op.operator == "TD" {
                        g.tl = -n[1];
                    }
                    tlm = mul([1.0, 0.0, 0.0, 1.0, n[0], n[1]], tlm);
                    tm = tlm;
                }
                "Tm" if n.len() == 6 => {
                    tlm = [n[0], n[1], n[2], n[3], n[4], n[5]];
                    tm = tlm;
                }
                "T*" => {
                    tlm = mul([1.0, 0.0, 0.0, 1.0, 0.0, -g.tl], tlm);
                    tm = tlm;
                }
                "Tj" | "'" | "\"" | "TJ" => {
                    if op.operator == "'" || op.operator == "\"" {
                        if op.operator == "\"" && n.len() == 2 {
                            (g.tw, g.tc) = (n[0], n[1]);
                        }
                        tlm = mul([1.0, 0.0, 0.0, 1.0, 0.0, -g.tl], tlm);
                        tm = tlm;
                    }
                    let one;
                    let items: &[Object] = match a.last() {
                        Some(Object::Array(v)) => v,
                        Some(s @ Object::String(..)) => {
                            one = [s.clone()];
                            &one
                        }
                        _ => continue,
                    };
                    self.show(items, &mut tm, &g, off > 0);
                }
                _ => {}
            }
        }
    }

    /// Draws an annotation's normal appearance, fitted from its BBox into its Rect.
    fn annotation(&mut self, an: &'a Dictionary, g: &Gs) {
        let v4 = |d: &Dictionary, k: &[u8]| {
            d.get_deref(k, self.doc)
                .ok()
                .and_then(|o| o.as_array().ok())
                .map(|a| nums(a))
                .filter(|v| v.len() == 4)
        };
        let Some(st) = sub(self.doc, an, b"AP")
            .and_then(|ap| ap.get_deref(b"N", self.doc).ok())
            .and_then(|o| match o {
                Object::Stream(s) => Some(s),
                // a dictionary of states: draw the current one
                Object::Dictionary(d) => d
                    .get_deref(an.get(b"AS").ok()?.as_name().ok()?, self.doc)
                    .ok()?
                    .as_stream()
                    .ok(),
                _ => None,
            })
        else {
            return;
        };
        let (Some(r), Some(b)) = (v4(an, b"Rect"), v4(&st.dict, b"BBox")) else {
            return;
        };
        let (r, b) = (
            Box4::of(&[(r[0], r[1]), (r[2], r[3])]),
            Box4::of(&[(b[0], b[1]), (b[2], b[3])]),
        );
        let m = st
            .dict
            .get_deref(b"Matrix", self.doc)
            .ok()
            .and_then(|o| o.as_array().ok())
            .map(|a| nums(a))
            .filter(|m| m.len() == 6)
            .map(|m| [m[0], m[1], m[2], m[3], m[4], m[5]])
            .unwrap_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
        let t = Box4::of(&[
            pt(m, b.0, b.1),
            pt(m, b.2, b.1),
            pt(m, b.2, b.3),
            pt(m, b.0, b.3),
        ]);
        let (sx, sy) = (
            (r.2 - r.0) / (t.2 - t.0).max(1e-6),
            (r.3 - r.1) / (t.3 - t.1).max(1e-6),
        );
        let mut g = g.clone();
        g.ctm = mul(m, [sx, 0.0, 0.0, sy, r.0 - t.0 * sx, r.1 - t.1 * sy]);
        // bit 2 = hidden, bit 6 = no view
        let flags = an.get(b"F").ok().and_then(num).unwrap_or(0.0) as i64;
        let hide = flags & 0b10_0010 != 0 || an.get(b"OC").is_ok_and(|o| self.layer_off(o));
        if let Ok(c) = st.get_plain_content_with_limit(50_000_000) {
            self.run(&c, sub(self.doc, &st.dict, b"Resources"), g, hide as usize);
        }
    }

    fn plain_space(&self, res: Option<&Dictionary>, name: &[u8]) -> bool {
        match name {
            b"DeviceGray" | b"DeviceRGB" | b"DeviceCMYK" | b"G" | b"RGB" | b"CMYK" => true,
            _ => {
                let Some(o) = res
                    .and_then(|r| r.get_deref(b"ColorSpace", self.doc).ok())
                    .and_then(|c| c.as_dict().ok())
                    .and_then(|c| c.get_deref(name, self.doc).ok())
                else {
                    return false;
                };
                match o {
                    Object::Name(n) => {
                        matches!(n.as_slice(), b"DeviceGray" | b"DeviceRGB" | b"DeviceCMYK")
                    }
                    Object::Array(v) => matches!(
                        v.first().and_then(|x| x.as_name().ok()),
                        Some(b"ICCBased" | b"CalRGB" | b"CalGray")
                    ),
                    _ => false,
                }
            }
        }
    }

    fn show(&mut self, items: &[Object], tm: &mut M, g: &Gs, off: bool) {
        let Some(f) = g.font.and_then(|i| self.fonts.get(i)) else {
            return;
        };
        let mut text = String::new();
        let trm = |tm: M| {
            mul(
                mul([g.size * g.tz, 0.0, 0.0, g.size, 0.0, g.rise], tm),
                g.ctm,
            )
        };
        let m0 = trm(*tm);
        let size = (m0[2] * m0[2] + m0[3] * m0[3]).sqrt()
            * (f.unit / 0.001)
                .clamp(0.2, 60.0)
                .min(if f.unit > 0.01 { 1.0 } else { 60.0 });
        for it in items {
            match it {
                Object::String(s, _) => {
                    if let Some(t) = f.enc.as_ref().and_then(|e| e.bytes_to_string(s).ok()) {
                        text.push_str(&t);
                    }
                    let mut adv = 0.0;
                    let mut one = |c: u32, space: bool| {
                        adv += (f.widths.get(&c).copied().unwrap_or(f.default) * g.size
                            + g.tc
                            + if space { g.tw } else { 0.0 })
                            * g.tz
                    };
                    if f.two {
                        s.chunks(2)
                            .for_each(|c| one(c.iter().fold(0, |a, b| a << 8 | *b as u32), false));
                    } else {
                        s.iter().for_each(|c| one(*c as u32, *c == 32));
                    }
                    *tm = mul([1.0, 0.0, 0.0, 1.0, adv, 0.0], *tm);
                }
                o => {
                    if let Some(k) = num(o) {
                        if k < -180.0 && !text.ends_with(' ') && !text.is_empty() {
                            text.push(' ');
                        }
                        *tm = mul([1.0, 0.0, 0.0, 1.0, -k / 1000.0 * g.size * g.tz, 0.0], *tm);
                    }
                }
            }
        }
        if text.is_empty() {
            return;
        }
        let m1 = trm(*tm);
        let (h0, h1) = (pt(m0, 0.0, 0.7), pt(m1, 0.0, 0.7));
        let b = Box4::of(&[(m0[4], m0[5]), (m1[4], m1[5]), h0, h1]);
        let (cx, cy) = ((b.0 + b.2) / 2.0, (b.1 + b.3) / 2.0);
        let clipped = !g.clip.has(cx, cy)
            && (b.2 < g.clip.0
                || b.0 > g.clip.2
                || b.3 < g.clip.1
                || b.1 > g.clip.3
                || g.clip.0 > g.clip.2
                || g.clip.1 > g.clip.3);
        self.runs.push(Run {
            text,
            b,
            size,
            fill: g.fill,
            alpha: g.alpha,
            mode: g.mode,
            clipped,
            off,
            order: self.order,
            horizontal: m0[1].abs() < m0[0].abs() * 0.2 && m0[0] > 0.0,
        });
    }
}

fn close(a: Rgb, b: Rgb) -> bool {
    matches!((a, b), (Some(a), Some(b)) if a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 0.07))
}

fn inherited<'a>(doc: &'a Document, page: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    let mut d = page;
    for _ in 0..40 {
        if let Ok(o) = d.get_deref(key, doc) {
            return Some(o);
        }
        d = sub(doc, d, b"Parent")?;
    }
    None
}

/// Layers that are off when the file is opened.
fn layers_off(doc: &Document) -> HashSet<ObjectId> {
    let mut off = HashSet::new();
    let Some(oc) = doc
        .catalog()
        .ok()
        .and_then(|c| sub(doc, c, b"OCProperties"))
    else {
        return off;
    };
    let ids = |d: &Dictionary, k: &[u8]| -> Vec<ObjectId> {
        d.get_deref(k, doc)
            .ok()
            .and_then(|o| o.as_array().ok())
            .map(|a| a.iter().filter_map(|o| o.as_reference().ok()).collect())
            .unwrap_or_default()
    };
    if let Some(d) = sub(doc, oc, b"D") {
        if d.get(b"BaseState")
            .and_then(|o| o.as_name())
            .is_ok_and(|n| n == b"OFF")
        {
            off.extend(ids(oc, b"OCGs"));
            for i in ids(d, b"ON") {
                off.remove(&i);
            }
        }
        off.extend(ids(d, b"OFF"));
    }
    off
}

pub fn read(bytes: &[u8], want_images: bool) -> Result<Doc> {
    let mut pdf = Document::load_mem(bytes).context("not a readable PDF")?;
    if pdf.is_encrypted() {
        let _ = pdf.decrypt("");
    }
    let pdf = &pdf;
    let off = layers_off(pdf);
    let mut d = Doc {
        kind: "pdf".into(),
        ..Default::default()
    };
    let mut seen_img = HashSet::new();
    let mut unreadable = 0;
    let pages: Vec<(u32, ObjectId)> = pdf.get_pages().into_iter().collect();
    for &(no, id) in pages.iter().take(2000) {
        d.pages.push(d.text.len());
        let Ok(page) = pdf.get_dictionary(id) else {
            continue;
        };
        let media = inherited(pdf, page, b"CropBox")
            .or(inherited(pdf, page, b"MediaBox"))
            .and_then(|o| o.as_array().ok())
            .map(|a| {
                a.iter()
                    .filter_map(|o| pdf.dereference(o).ok().and_then(|o| num(o.1)))
                    .collect::<Vec<_>>()
            })
            .filter(|v| v.len() == 4)
            .unwrap_or(vec![0.0, 0.0, 612.0, 792.0]);
        let media = Box4::of(&[(media[0], media[1]), (media[2], media[3])]);
        let res = inherited(pdf, page, b"Resources").and_then(|o| o.as_dict().ok());
        let content = pdf
            .get_page_content_with_limit(id, 300_000_000)
            .unwrap_or_default();
        let mut w = Walk {
            doc: pdf,
            fonts: vec![],
            font_ix: HashMap::new(),
            runs: vec![],
            paints: vec![],
            order: 0,
            off: &off,
            actual: vec![],
            depth: 0,
            images: vec![],
            ops: 0,
        };
        let g = Gs {
            ctm: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            fill: Some([0.0; 3]),
            plain: true,
            alpha: 1.0,
            clip: Box4::ALL,
            font: None,
            size: 1.0,
            tc: 0.0,
            tw: 0.0,
            tz: 1.0,
            tl: 0.0,
            rise: 0.0,
            mode: 0,
        };
        w.run(&content, res, g.clone(), 0);
        for an in pdf.get_page_annotations(id).unwrap_or_default() {
            w.annotation(an, &g);
        }
        if w.runs.iter().any(|r| r.text.contains('\u{fffd}')) {
            unreadable += 1;
        }
        page_text(&mut d, no, &w, media);
        if want_images {
            for (iid, b) in &w.images {
                if seen_img.insert(*iid)
                    && let Some(img) = decode_image(pdf, *iid)
                {
                    d.images.push(Embedded { name: format!("page{no}-obj{}", iid.0), page: Some(no), img, at: json!({"page": no, "bbox": [b.0.round(), b.1.round(), b.2.round(), b.3.round()]}) });
                }
            }
        }
        // Notes and form fields a reader may never open
        for an in pdf.get_page_annotations(id).unwrap_or_default() {
            if let Some(t) = an
                .get_deref(b"Contents", pdf)
                .ok()
                .and_then(|o| lopdf::decode_text_string(o).ok())
                .filter(|t| t.len() > 20)
            {
                d.hidden.push(Hidden {
                    text: t,
                    why: "annotation",
                    page: Some(no),
                    at: json!({"page": no}),
                });
            }
        }
    }
    if let Ok(info) = pdf
        .trailer
        .get(b"Info")
        .and_then(|o| pdf.dereference(o))
        .and_then(|o| o.1.as_dict())
    {
        for (k, v) in info.iter() {
            if let Some(t) = pdf
                .dereference(v)
                .ok()
                .and_then(|o| lopdf::decode_text_string(o.1).ok())
                .filter(|t| !t.trim().is_empty())
            {
                d.meta.insert(String::from_utf8_lossy(k).into(), t);
            }
        }
    }
    d.title = d.meta.get("Title").cloned();
    if unreadable > 0 {
        d.notes.push(format!("{unreadable} page(s) contain glyphs with no Unicode mapping; text there may be incomplete"));
    }
    if d.text.trim().len() < 200 * pages.len().min(3) {
        d.notes.push(
            "almost no extractable text: probably a scan. Run OCR and scan the text file as well"
                .into(),
        );
    }
    Ok(d)
}

fn page_text(d: &mut Doc, no: u32, w: &Walk, media: Box4) {
    let page_area = (media.2 - media.0) * (media.3 - media.1);
    let scanned = w
        .paints
        .iter()
        .any(|p| p.image && (p.b.2 - p.b.0) * (p.b.3 - p.b.1) > 0.6 * page_area);
    let mut last: Option<&Run> = None;
    let mut cur: Option<(&'static str, String, Box4, Rgb, f64, usize)> = None;
    let mut since = 0;
    let flush = |d: &mut Doc, c: &mut Option<(&'static str, String, Box4, Rgb, f64, usize)>| {
        if let Some((why, t, b, fill, size, _)) = c.take() {
            let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
            if t.chars().filter(|c| c.is_alphanumeric()).count() >= 3 {
                d.hidden.push(Hidden { text: t, why, page: Some(no), at: json!({"page": no, "bbox": [b.0.round(), b.1.round(), b.2.round(), b.3.round()], "font_size": (size * 100.0).round() / 100.0, "colour": fill.map(|f| f.map(|x| (x * 100.0).round() / 100.0))}) });
            }
        }
    };
    let opaque: Vec<&Paint> = w
        .paints
        .iter()
        .filter(|p| p.rect && p.opaque && (p.b.2 - p.b.0) > 5.0 && (p.b.3 - p.b.1) > 3.0)
        .collect();
    let lo = w.paints.len().saturating_sub(40_000);
    for r in &w.runs {
        let (cx, cy) = ((r.b.0 + r.b.2) / 2.0, (r.b.1 + r.b.3) / 2.0);
        let blank = r.text.trim().is_empty();
        let why = if blank {
            None
        } else if r.off {
            Some("layer switched off")
        } else if matches!(r.mode, 3 | 7) {
            if scanned {
                None
            } else {
                Some("invisible rendering mode")
            }
        } else if !media.has(cx, cy) {
            Some("outside the page")
        } else if r.clipped {
            Some("clipped away")
        } else if r.alpha < 0.05 {
            Some("transparent")
        } else if r.size < 1.0 {
            Some("microscopic font")
        } else if matches!(r.mode, 0 | 4) && {
            let bg = w.paints[lo..]
                .iter()
                .rev()
                .find(|p| p.order < r.order && p.b.has(cx, cy));
            match bg {
                None => close(r.fill, Some([1.0; 3])),
                Some(p) => (p.rect || close(p.fill, Some([1.0; 3]))) && close(r.fill, p.fill),
            }
        } {
            Some("same colour as background")
        } else if (1.0..5.0).contains(&r.size) {
            Some("very small font")
        } else if opaque.iter().any(|p| {
            p.order > r.order
                && p.b.0 <= r.b.0 + 0.5
                && p.b.2 >= r.b.2 - 0.5
                && p.b.1 <= r.b.1 + 0.5
                && p.b.3 >= r.b.3 - 0.5
        }) {
            Some("covered by another object")
        } else {
            None
        };
        // Layout: new line when the baseline moves, a space when there is a gap.
        let mut sep = "";
        if let Some(l) = last {
            let dy = (l.b.1 - r.b.1).abs();
            if dy > 0.6 * r.size.max(l.size) || (!r.horizontal && l.horizontal) {
                sep = "\n";
            } else if r.b.0 - l.b.2 > 0.15 * r.size.max(1.0) || r.b.0 < l.b.0 - 1.0 {
                sep = " ";
            }
        }
        last = Some(r);
        if let Some(y) = why {
            match &mut cur {
                Some((w0, t, b, ..)) if *w0 == y && since <= 2 => {
                    t.push_str(sep);
                    t.push_str(&r.text);
                    *b = Box4(
                        b.0.min(r.b.0),
                        b.1.min(r.b.1),
                        b.2.max(r.b.2),
                        b.3.max(r.b.3),
                    );
                }
                _ => {
                    flush(d, &mut cur);
                    cur = Some((y, r.text.clone(), r.b, r.fill, r.size, r.order));
                }
            }
            since = 0;
            // readable with effort: keep it in the visible text as well
            if y != "very small font" {
                continue;
            }
        }
        if !blank && why.is_none() {
            since += 1;
        } else if blank && let Some(c) = &mut cur {
            c.1.push(' ');
        }
        if !d.text.is_empty() && !d.text.ends_with(['\n', ' ']) {
            d.text.push_str(sep);
        }
        d.text.push_str(&r.text);
    }
    flush(d, &mut cur);
    d.text.push_str("\n\n");
    for (t, _) in &w.actual {
        d.hidden.push(Hidden {
            text: t.clone(),
            why: "replacement text differs from what is shown",
            page: Some(no),
            at: json!({"page": no}),
        });
    }
}

fn decode_image(pdf: &Document, id: ObjectId) -> Option<image::DynamicImage> {
    let s = pdf.get_object(id).ok()?.as_stream().ok()?;
    let geti = |k: &[u8]| {
        s.dict
            .get_deref(k, pdf)
            .ok()
            .and_then(num)
            .map(|x| x as u32)
    };
    let (w, h) = (geti(b"Width")?, geti(b"Height")?);
    if w < 32 || h < 32 || (w as u64 * h as u64) > 200_000_000 {
        return None;
    }
    let filters = s.filters().unwrap_or_default();
    match filters.last() {
        Some(&b"DCTDecode") => {
            let raw = if filters.len() == 1 {
                s.content.clone()
            } else {
                return None;
            };
            return image::load_from_memory_with_format(&raw, image::ImageFormat::Jpeg).ok();
        }
        Some(&b"JPXDecode" | &b"CCITTFaxDecode" | &b"JBIG2Decode") => return None,
        _ => {}
    }
    let data = s.get_plain_content_with_limit(1_000_000_000).ok()?;
    let bpc = geti(b"BitsPerComponent").unwrap_or(8);
    let cs = s.dict.get_deref(b"ColorSpace", pdf).ok()?;
    let comps = |o: &Object| -> Option<u32> {
        match o {
            Object::Name(n) => match n.as_slice() {
                b"DeviceGray" => Some(1),
                b"DeviceRGB" => Some(3),
                b"DeviceCMYK" => Some(4),
                _ => None,
            },
            Object::Array(v) => match v.first()?.as_name().ok()? {
                b"ICCBased" => pdf
                    .dereference(v.get(1)?)
                    .ok()?
                    .1
                    .as_stream()
                    .ok()?
                    .dict
                    .get(b"N")
                    .ok()
                    .and_then(num)
                    .map(|n| n as u32),
                b"CalRGB" => Some(3),
                b"CalGray" => Some(1),
                _ => None,
            },
            _ => None,
        }
    };
    let n = (w * h) as usize;
    if let Object::Array(v) = cs
        && v.first().and_then(|x| x.as_name().ok()) == Some(b"Indexed")
        && bpc == 8
    {
        let base = comps(pdf.dereference(v.get(1)?).ok()?.1)? as usize;
        let pal = match pdf.dereference(v.get(3)?).ok()?.1 {
            Object::String(s, _) => s.clone(),
            Object::Stream(s) => s.get_plain_content().ok()?,
            _ => return None,
        };
        let mut out = Vec::with_capacity(n * 3);
        for &i in data.get(..n)? {
            let c: Vec<f64> = pal
                .get(i as usize * base..(i as usize + 1) * base)?
                .iter()
                .map(|x| *x as f64 / 255.0)
                .collect();
            out.extend(rgb(&c)?.map(|x| (x * 255.0) as u8));
        }
        return image::RgbImage::from_raw(w, h, out).map(Into::into);
    }
    if bpc != 8 {
        return None;
    }
    match comps(cs)? {
        1 => image::GrayImage::from_raw(w, h, data.get(..n)?.to_vec()).map(Into::into),
        3 => image::RgbImage::from_raw(w, h, data.get(..n * 3)?.to_vec()).map(Into::into),
        4 => {
            let v: Vec<u8> = data
                .get(..n * 4)?
                .chunks_exact(4)
                .flat_map(|c| {
                    rgb(&[
                        c[0] as f64 / 255.0,
                        c[1] as f64 / 255.0,
                        c[2] as f64 / 255.0,
                        c[3] as f64 / 255.0,
                    ])
                    .unwrap()
                    .map(|x| (x * 255.0) as u8)
                })
                .collect();
            image::RgbImage::from_raw(w, h, v).map(Into::into)
        }
        _ => None,
    }
}
