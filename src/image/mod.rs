//! Figure forensics: copied regions, reused panels, erased patches, tell-tale metadata.

pub mod dup;
pub mod sift;

use crate::finding::{Finding, Outcome, Severity};
use dup::{Match, Pic};
use image::DynamicImage;
use rayon::prelude::*;
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub struct Named {
    pub name: String,
    pub img: DynamicImage,
    pub at: Value,
}

fn rect(b: &[f32; 4], s: f32) -> Value {
    json!([
        (b[0] * s) as i64,
        (b[1] * s) as i64,
        (b[2] * s) as i64,
        (b[3] * s) as i64
    ])
}

/// How the copy was transformed, in words.
fn how(m: &Match) -> String {
    let mut v = vec![];
    // a flip about any axis is a mirror image plus a rotation
    if m.sim.flip {
        v.push("mirrored".to_string());
    }
    let d = m.sim.degrees();
    if d.abs() > 2.0 && !(m.sim.flip && (d.abs() - 180.0).abs() < 2.0) {
        v.push(format!("rotated {:.0} degrees", d));
    }
    if (m.sim.s - 1.0).abs() > 0.04 {
        v.push(format!("scaled x{:.2}", m.sim.s));
    }
    if v.is_empty() {
        "shifted only".into()
    } else {
        v.join(", ")
    }
}

/// Decides how seriously to take a verified repeat. None: ignore.
///
/// The limits were set on development figures only (planted copies and clean papers).
pub fn grade(m: &Match) -> Option<(Severity, Option<&'static str>)> {
    // Letters, table rows and line art repeat all the time; so do straight edges.
    if m.hard > 0.25 || m.line > 0.955 || m.tones < 1.8 {
        return None;
    }
    let real = if m.line > 0.5 {
        // Bands on a blot look alike without being copies: ask for agreement in the fine detail.
        m.inliers >= 6 && m.area >= 900 && m.ncc >= 0.97 && m.fine >= 0.93
    } else {
        (m.inliers >= 6 && m.area >= 900 && m.ncc >= 0.90 && m.fine >= 0.80)
            || (m.inliers >= 4 && m.area >= 2500 && m.ncc >= 0.96 && m.fine >= 0.85)
            || (m.inliers >= 8 && m.area >= 2000 && m.ncc >= 0.87 && m.fine >= 0.55)
    };
    if !real {
        return None;
    }
    if m.sim.s > 1.35 || m.sim.s < 0.74 {
        return Some((
            Severity::Low,
            Some("the copy is magnified, as in an inset or zoomed panel"),
        ));
    }
    if m.tint > 0.10 || m.recolor > 0.02 {
        return Some((
            Severity::Low,
            Some(
                "the two regions differ in colour, as in separate and merged channels of one field",
            ),
        ));
    }
    if m.rivals >= 2 {
        return Some((
            Severity::Low,
            Some("the region matches several others, as in a repeating pattern"),
        ));
    }
    let strong =
        m.inliers >= 14 && m.ncc > 0.95 && m.fine > 0.90 && m.area >= 2500 && m.hard < 0.22;
    Some((
        if strong {
            Severity::High
        } else {
            Severity::Medium
        },
        None,
    ))
}

fn r3(x: f32) -> f64 {
    (x as f64 * 1000.0).round() / 1000.0
}

fn evidence(m: &Match, sa: f32, note: Option<&str>) -> Value {
    json!({
        "transform": how(m), "matching_points": m.inliers, "matched_pixels": (m.area as f32 * sa * sa) as u64,
        "local_correlation": r3(m.ncc), "fine_detail_correlation": r3(m.fine),
        "stripe_likeness": r3(m.line), "hard_edge_share": r3(m.hard),
        "caution": note,
    })
}

pub fn check(pics: Vec<Named>) -> Outcome {
    let mut o = Outcome::default();
    let ps: Vec<(Named, Pic)> = pics
        .into_par_iter()
        .filter(|n| n.img.width() >= 48 && n.img.height() >= 48)
        .map(|n| {
            let p = Pic::new(&n.img);
            (n, p)
        })
        .collect();
    let photo: Vec<usize> = (0..ps.len())
        .filter(|&i| ps[i].1.photo_share() > 0.02 && ps[i].1.kps.len() >= 8)
        .collect();
    o.ran("image.copy_move", photo.len() as u64);
    if ps.len() > photo.len() {
        o.notes.push(json!({"images": ps.len(), "photographic": photo.len(), "note": "charts and drawings are not compared for copied regions"}));
    }
    let inner: Vec<Finding> = photo
        .par_iter()
        .flat_map_iter(|&i| {
            let (n, p) = &ps[i];
            let ms = dup::find(p, p, true);
            let hits: Vec<_> = ms.iter().filter_map(|m| grade(m).map(|g| (m, g))).collect();
            // four or more repeats of one picture: a grid comparing versions of the same input
            let grid = hits.iter().filter(|(_, g)| g.0 >= Severity::Medium).count() >= 4;
            hits.into_iter()
                .take(if grid { 1 } else { usize::MAX })
                .filter_map(|(m, (sev, note))| {
                    let (sev, note) = if grid { (Severity::Low, Some("the picture is repeated four or more times, as in a panel comparing versions of one input")) } else { (sev, note) };
                    Some(
                        Finding::new("image.copy_move", sev, format!("a region of {} appears twice in the same image ({}, {} matching points)", n.name, how(m), m.inliers))
                            .at(json!({"image": n.name, "source": n.at, "region_a": rect(&m.box_a, p.scale), "region_b": rect(&m.box_b, p.scale)}))
                            .evidence(evidence(m, p.scale, note)),
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect();
    o.findings.extend(inner);
    let mut jobs = vec![];
    for (k, &i) in photo.iter().enumerate() {
        for &j in &photo[k + 1..] {
            jobs.push((i, j));
        }
    }
    const CAP: usize = 20_000;
    if jobs.len() > CAP {
        o.skip(
            "image.duplicate",
            format!(
                "{} images make {} pairs; only the first {CAP} were compared",
                photo.len(),
                jobs.len()
            ),
        );
        jobs.truncate(CAP);
    }
    o.ran("image.duplicate", jobs.len() as u64);
    let cross: Vec<Finding> = jobs
        .par_iter()
        .flat_map_iter(|&(i, j)| {
            let ((na, a), (nb, b)) = (&ps[i], &ps[j]);
            dup::find(a, b, false)
                .iter()
                .filter_map(|m| {
                    let (sev, note) = grade(m)?;
                    let whole = m.area as f32 > 0.6 * a.photo.iter().filter(|x| **x).count() as f32;
                    Some(
                        Finding::new("image.duplicate", sev, format!("{} {} {} ({}, {} matching points)", if whole { "most of" } else { "part of" }, na.name, format_args!("reappears in {}", nb.name), how(m), m.inliers))
                            .at(json!({"image_a": na.name, "source_a": na.at, "region_a": rect(&m.box_a, a.scale), "image_b": nb.name, "source_b": nb.at, "region_b": rect(&m.box_b, b.scale)}))
                            .evidence(evidence(m, a.scale, note)),
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect();
    o.findings.extend(many_repeats(cross));
    o
}

/// A paper that compares methods prints the same inputs many times. Eight or more strong pairs in one
/// document are reported as one minor finding: a reuse meant to deceive is a few pictures, not dozens.
fn many_repeats(v: Vec<Finding>) -> Vec<Finding> {
    let home = |f: &Finding| f.at["source_a"]["file"].as_str().unwrap_or("").to_string();
    let same = |f: &Finding| f.at["source_a"]["file"] == f.at["source_b"]["file"];
    let mut strong: BTreeMap<String, usize> = BTreeMap::new();
    for f in v
        .iter()
        .filter(|f| same(f) && f.severity >= Severity::Medium)
    {
        *strong.entry(home(f)).or_default() += 1;
    }
    let mut done = std::collections::HashSet::new();
    v.into_iter()
        .filter_map(|mut f| {
            let n = strong.get(&home(&f)).copied().unwrap_or(0);
            if n < 8 || !same(&f) {
                return Some(f);
            }
            if f.severity < Severity::Medium || !done.insert(home(&f)) {
                return None;
            }
            f.severity = Severity::Low;
            f.claim = format!("{n} pairs of pictures in this document share a region, as in a figure comparing methods on the same inputs; the first is given here");
            f.evidence["pairs"] = json!(n);
            Some(f)
        })
        .collect()
}

/// Generator and editor traces in the file's own metadata.
pub fn metadata(bytes: &[u8], name: &str) -> Outcome {
    let mut o = Outcome::default();
    o.ran("image.metadata", 1);
    let head = &bytes[..bytes.len().min(400_000)];
    let tail = &bytes[bytes.len().saturating_sub(60_000)..];
    let has = |k: &[u8]| {
        head.windows(k.len()).any(|w| w.eq_ignore_ascii_case(k))
            || tail.windows(k.len()).any(|w| w.eq_ignore_ascii_case(k))
    };
    let png = bytes.starts_with(b"\x89PNG");
    let gen_: &[(&[u8], &str)] = &[
        (
            b"trainedAlgorithmicMedia",
            "IPTC tag for AI-generated media",
        ),
        (b"Midjourney", "Midjourney"),
        (b"DALL-E", "DALL-E"),
        (b"DALL\xc2\xb7E", "DALL-E"),
        (b"Made with Google AI", "Google image generator"),
        (b"Adobe Firefly", "Adobe Firefly"),
        (b"stable-diffusion", "Stable Diffusion"),
        (b"Stable Diffusion", "Stable Diffusion"),
        (b"\"class_type\": \"KSampler\"", "ComfyUI workflow"),
        (b"Sampler: Euler", "Stable Diffusion settings"),
        (b"negative prompt:", "Stable Diffusion prompt"),
        (b"GPT-4o", "OpenAI image generator"),
        (b"gpt-image", "OpenAI image generator"),
    ];
    if let Some((_, what)) = gen_.iter().find(|(k, _)| has(k)) {
        o.push(Finding::new(
            "image.metadata",
            Severity::Medium,
            format!("{name} carries metadata from an image generator ({what})"),
        ));
    } else if png && has(b"c2pa") && has(b"OpenAI") {
        o.push(Finding::new(
            "image.metadata",
            Severity::Medium,
            format!("{name} carries a content credential naming OpenAI"),
        ));
    }
    o
}

/// Rectangles of one exact grey level inside a noisy photograph: erased or painted over.
pub fn erased(n: &Named) -> Outcome {
    let mut o = Outcome::default();
    o.ran("image.erased_patch", 1);
    let g = n.img.to_luma8();
    let (w, h) = (g.width() as usize, g.height() as usize);
    const B: usize = 8;
    let (bw, bh) = (w / B, h / B);
    if bw < 8 || bh < 8 {
        return o;
    }
    let d = g.as_raw();
    // per block: (is flat, value, spread)
    let blk: Vec<(bool, u8, u8)> = (0..bw * bh)
        .map(|i| {
            let (bx, by) = (i % bw * B, i / bw * B);
            let (mut lo, mut hi) = (255u8, 0u8);
            for y in by..by + B {
                for v in &d[y * w + bx..y * w + bx + B] {
                    lo = lo.min(*v);
                    hi = hi.max(*v);
                }
            }
            (hi == lo, lo, hi - lo)
        })
        .collect();
    let mut seen = vec![false; bw * bh];
    let mut hits = vec![];
    for s in 0..bw * bh {
        if seen[s] || !blk[s].0 || blk[s].1 < 12 || blk[s].1 > 243 {
            continue;
        }
        let (mut st, mut comp) = (vec![s], vec![]);
        seen[s] = true;
        while let Some(i) = st.pop() {
            comp.push(i);
            let (x, y) = (i % bw, i / bw);
            for (nx, ny) in [
                (x.wrapping_sub(1), y),
                (x + 1, y),
                (x, y.wrapping_sub(1)),
                (x, y + 1),
            ] {
                if nx < bw && ny < bh {
                    let j = ny * bw + nx;
                    if !seen[j] && blk[j].0 && blk[j].1 == blk[s].1 {
                        seen[j] = true;
                        st.push(j);
                    }
                }
            }
        }
        if comp.len() < 6 {
            continue;
        }
        let (x0, x1) = (
            comp.iter().map(|i| i % bw).min().unwrap(),
            comp.iter().map(|i| i % bw).max().unwrap(),
        );
        let (y0, y1) = (
            comp.iter().map(|i| i / bw).min().unwrap(),
            comp.iter().map(|i| i / bw).max().unwrap(),
        );
        let fill = comp.len() as f32 / ((x1 - x0 + 1) * (y1 - y0 + 1)) as f32;
        // the ring around it must be photographic noise of a similar grey
        let mut ring = vec![];
        for y in y0.saturating_sub(2)..=(y1 + 2).min(bh - 1) {
            for x in x0.saturating_sub(2)..=(x1 + 2).min(bw - 1) {
                if x + 1 < x0 || x > x1 + 1 || y + 1 < y0 || y > y1 + 1 {
                    ring.push(blk[y * bw + x]);
                }
            }
        }
        if ring.len() < 10 {
            continue;
        }
        let noisy = ring
            .iter()
            .filter(|b| b.2 >= 2 && (b.1 as i32 + b.2 as i32 / 2 - blk[s].1 as i32).abs() < 60)
            .count();
        // Chart bars and panel backgrounds also have a noisy rim (JPEG ringing). In a photograph the wider
        // surroundings hold few other flat areas.
        let m = (x1 - x0).max(y1 - y0).clamp(6, 24);
        let (mut all, mut flat) = (0, 0);
        for y in y0.saturating_sub(m)..=(y1 + m).min(bh - 1) {
            for x in x0.saturating_sub(m)..=(x1 + m).min(bw - 1) {
                if x < x0 || x > x1 || y < y0 || y > y1 {
                    let b = blk[y * bw + x];
                    all += 1;
                    flat += (b.2 <= 1) as usize;
                }
            }
        }
        let photo = flat * 10 < all;
        if fill > 0.8 && photo && noisy * 10 >= ring.len() * 5 && comp.len() * 4 < bw * bh {
            hits.push((
                comp.len() * B * B,
                [x0 * B, y0 * B, (x1 + 1) * B, (y1 + 1) * B],
                blk[s].1,
            ));
        }
    }
    hits.sort_by(|a, b| b.0.cmp(&a.0));
    for (area, r, v) in hits.into_iter().take(3) {
        o.push(Finding::new("image.erased_patch", Severity::Medium, format!("{} has a perfectly flat rectangle (grey level {v}, {area} pixels) inside a noisy area", n.name)).at(json!({"image": n.name, "source": n.at, "region": r})));
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::num::Rng;
    fn field(seed: u64, w: u32, h: u32) -> image::RgbImage {
        let mut r = Rng::new(seed);
        let mut g = sift::Gray::new(w as usize, h as usize);
        g.d.iter_mut().for_each(|v| *v = r.f64() as f32);
        let (a, b) = (g.blur(4.0), g.blur(1.2));
        image::RgbImage::from_fn(w, h, |x, y| {
            let v = 0.5
                + 6.0 * (a.at(x as usize, y as usize) - 0.5)
                + 1.2 * (b.at(x as usize, y as usize) - 0.5);
            image::Rgb([(v.clamp(0.02, 0.96) * 255.0) as u8; 3])
        })
    }
    fn named(n: &str, i: image::RgbImage) -> Named {
        Named {
            name: n.into(),
            img: i.into(),
            at: Value::Null,
        }
    }
    #[test]
    fn finds_a_turned_copy_and_stays_quiet_otherwise() {
        let clean = field(5, 420, 320);
        assert!(
            check(vec![
                named("a", clean.clone()),
                named("b", field(6, 420, 320))
            ])
            .findings
            .is_empty()
        );
        let mut bad = clean.clone();
        let p = image::imageops::rotate90(&image::imageops::flip_horizontal(
            &image::imageops::crop_imm(&clean, 20, 30, 120, 100).to_image(),
        ));
        image::imageops::overlay(&mut bad, &p, 260, 150);
        let o = check(vec![named("a", bad)]);
        assert_eq!(
            o.findings.len(),
            1,
            "{:?}",
            o.findings.iter().map(|f| &f.claim).collect::<Vec<_>>()
        );
        assert_eq!(o.findings[0].severity, Severity::High);
    }
    #[test]
    fn erased_rectangle() {
        let mut i = field(9, 400, 300);
        assert!(erased(&named("a", i.clone())).findings.is_empty());
        for y in 96..152 {
            for x in 160..240 {
                i.put_pixel(x, y, image::Rgb([128; 3]));
            }
        }
        assert_eq!(erased(&named("a", i)).findings.len(), 1);
    }
}
