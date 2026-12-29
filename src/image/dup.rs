//! Finds regions that appear twice, in one picture or across several.

use super::sift::{Gray, Kp, dist};
use rayon::prelude::*;

/// Similarity transform, optionally with a reflection: q = s R(a) F p + t.
#[derive(Clone, Copy, Debug)]
pub struct Sim {
    pub s: f32,
    pub a: f32,
    pub flip: bool,
    pub tx: f32,
    pub ty: f32,
}
impl Sim {
    fn from_pair(p: &Kp, q: &Kp, flip: bool) -> Sim {
        let s = q.s / p.s;
        // the keypoint's own axis maps onto the partner's axis
        let a = if flip { q.a + p.a } else { q.a - p.a };
        let mut m = Sim {
            s,
            a,
            flip,
            tx: 0.0,
            ty: 0.0,
        };
        let (x, y) = m.map(p.x, p.y);
        (m.tx, m.ty) = (q.x - x, q.y - y);
        m
    }
    #[inline]
    pub fn map(&self, x: f32, y: f32) -> (f32, f32) {
        let y = if self.flip { -y } else { y };
        let (sn, cs) = self.a.sin_cos();
        (
            self.s * (cs * x - sn * y) + self.tx,
            self.s * (sn * x + cs * y) + self.ty,
        )
    }
    /// Least squares over point pairs.
    fn fit(v: &[(f32, f32, f32, f32)], flip: bool) -> Option<Sim> {
        let n = v.len() as f64;
        let (mut mx, mut my, mut mu, mut mv) = (0.0, 0.0, 0.0, 0.0);
        let f = |p: &(f32, f32, f32, f32)| {
            (
                p.0 as f64,
                if flip { -p.1 } else { p.1 } as f64,
                p.2 as f64,
                p.3 as f64,
            )
        };
        for p in v {
            let p = f(p);
            (mx, my, mu, mv) = (mx + p.0, my + p.1, mu + p.2, mv + p.3);
        }
        (mx, my, mu, mv) = (mx / n, my / n, mu / n, mv / n);
        let (mut a, mut b, mut d) = (0.0, 0.0, 0.0);
        for p in v {
            let p = f(p);
            let (x, y, u, w) = (p.0 - mx, p.1 - my, p.2 - mu, p.3 - mv);
            a += x * u + y * w;
            b += x * w - y * u;
            d += x * x + y * y;
        }
        if d < 1e-6 {
            return None;
        }
        let (a, b) = (a / d, b / d);
        let s = (a * a + b * b).sqrt();
        Some(Sim {
            s: s as f32,
            a: b.atan2(a) as f32,
            flip,
            tx: (mu - (a * mx - b * my)) as f32,
            ty: (mv - (b * mx + a * my)) as f32,
        })
    }
    pub fn degrees(&self) -> f32 {
        let d = self.a.to_degrees().rem_euclid(360.0);
        if d > 180.0 { d - 360.0 } else { d }
    }
}

/// A picture prepared for matching.
pub struct Pic {
    pub g: Gray,
    /// Where the pixels look like a photograph rather than drawn graphics.
    pub photo: Vec<bool>,
    pub kps: Vec<Kp>,
    pub mir: Vec<Kp>,
    /// Factor from these pixels back to the original file.
    pub scale: f32,
    pub rgb: image::RgbImage,
}

/// Fraction of a (2r+1) window where `m` is true, via an integral image.
fn density(m: &[bool], w: usize, h: usize, r: usize) -> Vec<f32> {
    let mut i = vec![0u32; (w + 1) * (h + 1)];
    for y in 0..h {
        let mut row = 0;
        for x in 0..w {
            row += m[y * w + x] as u32;
            i[(y + 1) * (w + 1) + x + 1] = i[y * (w + 1) + x + 1] + row;
        }
    }
    let mut o = vec![0.0; w * h];
    for y in 0..h {
        let (a, b) = (y.saturating_sub(r), (y + r + 1).min(h));
        for x in 0..w {
            let (c, d) = (x.saturating_sub(r), (x + r + 1).min(w));
            let s =
                i[b * (w + 1) + d] + i[a * (w + 1) + c] - i[a * (w + 1) + d] - i[b * (w + 1) + c];
            o[y * w + x] = s as f32 / ((b - a) * (d - c)) as f32;
        }
    }
    o
}

impl Pic {
    pub fn new(img: &image::DynamicImage) -> Pic {
        let m = img.width().max(img.height());
        let scale = if m > 1500 { m as f32 / 1500.0 } else { 1.0 };
        let rgb = if scale > 1.0 {
            img.resize(1500, 1500, image::imageops::FilterType::Triangle)
                .to_rgb8()
        } else {
            img.to_rgb8()
        };
        let (w, h) = (rgb.width() as usize, rgb.height() as usize);
        let g = Gray {
            w,
            h,
            d: rgb
                .pixels()
                .map(|p| (0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32) / 255.0)
                .collect(),
        };
        // texture: the 3x3 neighbourhood is not flat
        let mut tex = vec![false; w * h];
        if w > 2 && h > 2 {
            tex.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
                if y == 0 || y == h - 1 {
                    return;
                }
                for x in 1..w - 1 {
                    let (mut lo, mut hi) = (2f32, -1f32);
                    for yy in y - 1..=y + 1 {
                        for v in &g.d[yy * w + x - 1..=yy * w + x + 1] {
                            lo = lo.min(*v);
                            hi = hi.max(*v);
                        }
                    }
                    row[x] = hi - lo > 1.6 / 255.0;
                }
            });
        }
        // Charts and labels sit on a flat white or black ground; photographs do not.
        let flat: Vec<bool> = g.d.iter().map(|v| *v > 0.975 || *v < 0.012).collect();
        let (dt, df) = (density(&tex, w, h, 8), density(&flat, w, h, 8));
        let photo: Vec<bool> = dt
            .iter()
            .zip(&df)
            .map(|(t, f)| *t > 0.62 && *f < 0.25)
            .collect();
        let kps: Vec<Kp> = if w < 32 || h < 32 {
            vec![]
        } else {
            super::sift::detect(&g, 5000)
                .into_iter()
                .filter(|k| photo[(k.y as usize).min(h - 1) * w + (k.x as usize).min(w - 1)])
                .collect()
        };
        let mir = kps.iter().map(|k| k.mirror()).collect();
        Pic {
            g,
            photo,
            kps,
            mir,
            scale,
            rgb,
        }
    }
    pub fn photo_share(&self) -> f32 {
        self.photo.iter().filter(|x| **x).count() as f32 / self.photo.len().max(1) as f32
    }
}

pub struct Match {
    pub sim: Sim,
    pub inliers: usize,
    /// Verified pixels in the first region.
    pub area: usize,
    /// Median local correlation and correlation of fine detail over the region.
    pub ncc: f32,
    pub fine: f32,
    pub box_a: [f32; 4],
    pub box_b: [f32; 4],
    /// Share of the region that is perfectly smooth, as between the lines of a drawing.
    pub flat: f32,
    /// Share of the region within 4 grey levels of its most common level, and tonal entropy in bits.
    pub mode: f32,
    pub tones: f32,
    /// Share of the region on hard edges (local range over 90 of 255).
    pub hard: f32,
    /// 1 when all edges run the same way (stripes, axes), 0 when they run every way.
    pub line: f32,
    /// Mean colour difference between the two regions (0 to 1).
    pub tint: f32,
    /// Share of pixels whose hue differs clearly, as where one stain is overlaid.
    pub recolor: f32,
    /// Number of unrelated offsets that fit almost as well: a sign of a periodic pattern.
    pub rivals: usize,
}

/// Candidate correspondences: nearest descriptors that are clearly closer than the rest.
fn pairs(a: &Pic, b: &Pic, same: bool, flip: bool) -> Vec<(usize, usize)> {
    let qs = if flip { &a.mir } else { &a.kps };
    qs.par_iter()
        .enumerate()
        .flat_map_iter(|(i, p)| {
            let mut near: Vec<(u32, usize)> = vec![];
            for (j, q) in b.kps.iter().enumerate() {
                if (p.bits ^ q.bits).count_ones() > 34 {
                    continue;
                }
                if same {
                    if j == i {
                        continue;
                    }
                    let (dx, dy) = (p.x - q.x, p.y - q.y);
                    let far = 20f32.max(4.0 * p.s.max(q.s));
                    if dx * dx + dy * dy < far * far {
                        continue;
                    }
                }
                let d = dist(&p.d, &q.d);
                if d < 16_000 {
                    near.push((d, j));
                }
            }
            near.sort_unstable();
            // g2NN: keep the leading matches before the first clear jump in distance
            let mut keep = 0;
            for k in 0..near.len().min(4) {
                let next = near.get(k + 1).map_or(26_000, |n| n.0);
                if (near[k].0 as f32) < 0.55 * next as f32 {
                    keep = k + 1;
                    break;
                }
            }
            near.truncate(keep);
            near.into_iter()
                .map(move |(_, j)| (i, j))
                .collect::<Vec<_>>()
        })
        .collect()
}

fn box_filter(v: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let mut i = vec![0f64; (w + 1) * (h + 1)];
    for y in 0..h {
        let mut row = 0.0;
        for x in 0..w {
            row += v[y * w + x] as f64;
            i[(y + 1) * (w + 1) + x + 1] = i[y * (w + 1) + x + 1] + row;
        }
    }
    let mut o = vec![0.0; w * h];
    for y in 0..h {
        let (a, b) = (y.saturating_sub(r), (y + r + 1).min(h));
        for x in 0..w {
            let (c, d) = (x.saturating_sub(r), (x + r + 1).min(w));
            o[y * w + x] = ((i[b * (w + 1) + d] + i[a * (w + 1) + c]
                - i[a * (w + 1) + d]
                - i[b * (w + 1) + c])
                / ((b - a) * (d - c)) as f64) as f32;
        }
    }
    o
}

/// Warps `b` onto `a` and measures where the two really agree.
fn verify(a: &Pic, b: &Pic, m: Sim, same: bool, seeds: &[(f32, f32)]) -> Option<Match> {
    let (w, h) = (a.g.w, a.g.h);
    // work only around the inliers
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, 0f32, 0f32);
    for s in seeds {
        (x0, y0, x1, y1) = (x0.min(s.0), y0.min(s.1), x1.max(s.0), y1.max(s.1));
    }
    let pad = 60.0 + 0.4 * (x1 - x0).max(y1 - y0);
    let (x0, y0) = ((x0 - pad).max(0.0) as usize, (y0 - pad).max(0.0) as usize);
    let (x1, y1) = (
        ((x1 + pad) as usize).min(w - 1),
        ((y1 + pad) as usize).min(h - 1),
    );
    let (cw, ch) = (x1 - x0 + 1, y1 - y0 + 1);
    let mut ia = vec![0f32; cw * ch];
    let mut ib = vec![0f32; cw * ch];
    let mut ok = vec![false; cw * ch];
    for y in 0..ch {
        for x in 0..cw {
            let (px, py) = (x + x0, y + y0);
            let i = y * cw + x;
            ia[i] = a.g.at(px, py);
            let (u, v) = m.map(px as f32, py as f32);
            if let Some(s) = b.g.sample(u, v) {
                ib[i] = s;
                let far = !same || (u - px as f32).powi(2) + (v - py as f32).powi(2) > 256.0;
                ok[i] = far
                    && a.photo[py * w + px]
                    && b.photo[(v as usize).min(b.g.h - 1) * b.g.w + (u as usize).min(b.g.w - 1)];
            } else {
                ib[i] = ia[i];
            }
        }
    }
    const R: usize = 5;
    let (ma, mb) = (box_filter(&ia, cw, ch, R), box_filter(&ib, cw, ch, R));
    let sq = |p: &[f32], q: &[f32]| -> Vec<f32> {
        box_filter(
            &p.iter().zip(q).map(|(a, b)| a * b).collect::<Vec<_>>(),
            cw,
            ch,
            R,
        )
    };
    let (aa, bb, ab) = (sq(&ia, &ia), sq(&ib, &ib), sq(&ia, &ib));
    let ncc: Vec<f32> = (0..cw * ch)
        .map(|i| {
            let (va, vb) = (aa[i] - ma[i] * ma[i], bb[i] - mb[i] * mb[i]);
            if !ok[i] || va < 5e-5 || vb < 5e-5 {
                0.0
            } else {
                (ab[i] - ma[i] * mb[i]) / (va * vb).sqrt()
            }
        })
        .collect();
    // region grown from the inliers through pixels that agree
    let mut lab = vec![false; cw * ch];
    let mut st: Vec<usize> = vec![];
    for s in seeds {
        let (x, y) = (
            s.0 as usize - x0.min(s.0 as usize),
            s.1 as usize - y0.min(s.1 as usize),
        );
        if x < cw && y < ch {
            st.push(y * cw + x);
        }
    }
    let mut mask = vec![];
    while let Some(i) = st.pop() {
        if lab[i] || ncc[i] < 0.80 {
            continue;
        }
        lab[i] = true;
        mask.push(i);
        let (x, y) = (i % cw, i / cw);
        if x > 0 {
            st.push(i - 1)
        }
        if x + 1 < cw {
            st.push(i + 1)
        }
        if y > 0 {
            st.push(i - cw)
        }
        if y + 1 < ch {
            st.push(i + cw)
        }
    }
    // Keep the largest solid piece: scattered letters and thin lines are not a copied region.
    let mut m0 = vec![false; cw * ch];
    mask.iter().for_each(|i| m0[*i] = true);
    let dens = density(&m0, cw, ch, 4);
    let mut left: std::collections::HashSet<usize> =
        mask.iter().copied().filter(|i| dens[*i] > 0.75).collect();
    let mut best: Vec<usize> = vec![];
    while let Some(&s) = left.iter().next() {
        left.remove(&s);
        let (mut st, mut comp) = (vec![s], vec![]);
        while let Some(i) = st.pop() {
            comp.push(i);
            for j in [i.wrapping_sub(1), i + 1, i.wrapping_sub(cw), i + cw] {
                if left.remove(&j) {
                    st.push(j);
                }
            }
        }
        if comp.len() > best.len() {
            best = comp;
        }
    }
    let mask = best;
    if mask.len() < 200 {
        return None;
    }
    let mut v: Vec<f32> = mask.iter().map(|i| ncc[*i]).collect();
    let k = v.len() / 2;
    let med = *v.select_nth_unstable_by(k, f32::total_cmp).1;
    // correlation of what is left after removing the smooth part
    let hp = |s: &[f32]| -> Vec<f32> {
        let b = box_filter(s, cw, ch, 1);
        s.iter().zip(b).map(|(x, y)| x - y).collect()
    };
    let (ha, hb) = (hp(&ia), hp(&ib));
    let (mut sab, mut saa, mut sbb) = (0f64, 1e-12f64, 1e-12f64);
    let mut tint = [0f64; 3];
    let mut recolor = 0usize;
    let (mut ba, mut bx) = (
        [f32::MAX, f32::MAX, 0.0, 0.0],
        [f32::MAX, f32::MAX, 0.0, 0.0],
    );
    for &i in &mask {
        sab += (ha[i] * hb[i]) as f64;
        saa += (ha[i] * ha[i]) as f64;
        sbb += (hb[i] * hb[i]) as f64;
        let (x, y) = ((i % cw + x0) as f32, (i / cw + y0) as f32);
        let (u, q) = m.map(x, y);
        ba = [ba[0].min(x), ba[1].min(y), ba[2].max(x), ba[3].max(y)];
        bx = [bx[0].min(u), bx[1].min(q), bx[2].max(u), bx[3].max(q)];
        let (pa, pb) = (
            a.rgb.get_pixel(x as u32, y as u32),
            b.rgb.get_pixel(
                (u.max(0.0) as u32).min(b.rgb.width() - 1),
                (q.max(0.0) as u32).min(b.rgb.height() - 1),
            ),
        );
        // compare hue, not brightness
        let (la, lb) = (
            pa.0.iter().map(|x| *x as f64).sum::<f64>() / 3.0,
            pb.0.iter().map(|x| *x as f64).sum::<f64>() / 3.0,
        );
        let mut far = 0f64;
        for c in 0..3 {
            let d = (pa[c] as f64 - la) - (pb[c] as f64 - lb);
            tint[c] += d;
            far = far.max(d.abs());
        }
        recolor += (far > 30.0) as usize;
    }
    let n = mask.len() as f64;
    // structure: smooth share, and how strongly gradients share one direction
    let mut hist = [0usize; 256];
    let mut hard = 0usize;
    let (mut smooth, mut jxx, mut jyy, mut jxy) = (0usize, 0f64, 0f64, 0f64);
    for &i in &mask {
        let (x, y) = (i % cw + x0, i / cw + y0);
        if x == 0 || y == 0 || x + 1 >= w || y + 1 >= h {
            continue;
        }
        let (mut lo, mut hi) = (2f32, -1f32);
        for yy in y - 1..=y + 1 {
            for v in &a.g.d[yy * w + x - 1..=yy * w + x + 1] {
                lo = lo.min(*v);
                hi = hi.max(*v);
            }
        }
        smooth += (hi - lo < 1.9 / 255.0) as usize;
        hard += (hi - lo > 90.0 / 255.0) as usize;
        hist[(a.g.at(x, y) * 255.0) as usize & 255] += 1;
        let (gx, gy) = (
            (a.g.at(x + 1, y) - a.g.at(x - 1, y)) as f64,
            (a.g.at(x, y + 1) - a.g.at(x, y - 1)) as f64,
        );
        jxx += gx * gx;
        jyy += gy * gy;
        jxy += gx * gy;
    }
    let line = ((jxx - jyy).powi(2) + 4.0 * jxy * jxy).sqrt() / (jxx + jyy).max(1e-12);
    let top = (0..256usize)
        .max_by_key(|&i| {
            hist[i.saturating_sub(1)..(i + 2).min(256)]
                .iter()
                .sum::<usize>()
        })
        .unwrap_or(0);
    let mode = hist[top.saturating_sub(4)..(top + 5).min(256)]
        .iter()
        .sum::<usize>() as f64
        / n;
    let tones: f64 = hist
        .chunks(8)
        .map(|c| c.iter().sum::<usize>() as f64 / n)
        .filter(|p| *p > 0.0)
        .map(|p| -p * p.log2())
        .sum();
    Some(Match {
        mode: mode as f32,
        tones: tones as f32,
        hard: hard as f32 / n as f32,
        flat: smooth as f32 / n as f32,
        line: line as f32,
        sim: m,
        inliers: seeds.len(),
        area: mask.len(),
        ncc: med,
        fine: (sab / (saa * sbb).sqrt()) as f32,
        box_a: ba,
        box_b: bx,
        tint: (tint.iter().map(|t| (t / n).abs()).sum::<f64>() / 255.0) as f32,
        recolor: recolor as f32 / n as f32,
        rivals: 0,
    })
}

/// All verified repeats between two pictures, or inside one.
pub fn find(a: &Pic, b: &Pic, same: bool) -> Vec<Match> {
    let mut out: Vec<Match> = vec![];
    for flip in [false, true] {
        let mut ps = pairs(a, b, same, flip);
        for _ in 0..6 {
            if ps.len() < 4 {
                break;
            }
            // every match proposes a transform; the one with most support wins
            let score = |m: &Sim, tol: f32| -> Vec<usize> {
                ps.iter()
                    .enumerate()
                    .filter(|(_, (i, j))| {
                        let (p, q) = (&a.kps[*i], &b.kps[*j]);
                        let (x, y) = m.map(p.x, p.y);
                        (x - q.x).powi(2) + (y - q.y).powi(2) < tol * tol && {
                            let r = q.s / p.s / m.s;
                            (0.6..1.7).contains(&r)
                        }
                    })
                    .map(|(k, _)| k)
                    .collect()
            };
            let step = (ps.len() / 700).max(1);
            let best = (0..ps.len())
                .step_by(step)
                .collect::<Vec<_>>()
                .par_iter()
                .filter_map(|&k| {
                    let (p, q) = (&a.kps[ps[k].0], &b.kps[ps[k].1]);
                    let m = Sim::from_pair(p, q, flip);
                    (0.25..4.0)
                        .contains(&m.s)
                        .then(|| (score(&m, 9.0).len(), k))
                })
                .max();
            let Some((n, k)) = best else { break };
            if n < 4 {
                break;
            }
            let mut m = Sim::from_pair(&a.kps[ps[k].0], &b.kps[ps[k].1], flip);
            let mut inl = score(&m, 9.0);
            for tol in [5.0, 3.0, 2.5] {
                let v: Vec<_> = inl
                    .iter()
                    .map(|&k| {
                        let (p, q) = (&a.kps[ps[k].0], &b.kps[ps[k].1]);
                        (p.x, p.y, q.x, q.y)
                    })
                    .collect();
                if v.len() < 3 {
                    break;
                }
                let Some(f) = Sim::fit(&v, flip) else { break };
                let i2 = score(&f, tol);
                if i2.len() < 4 {
                    break;
                }
                (m, inl) = (f, i2);
            }
            let mut seeds: Vec<(f32, f32)> = inl
                .iter()
                .map(|&k| (a.kps[ps[k].0].x, a.kps[ps[k].0].y))
                .collect();
            seeds.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
            seeds.dedup_by(|a, b| (a.0 - b.0).abs() < 1.5 && (a.1 - b.1).abs() < 1.5);
            if seeds.len() >= 4
                && let Some(r) = verify(a, b, m, same, &seeds)
            {
                // inside one picture every repeat shows up twice, once in each direction
                // a symmetric object matched with its own reflection
                let own = same
                    && (flip || (r.sim.degrees().abs() > 20.0))
                    && overlap(&r.box_a, &r.box_b) > 0.25;
                let twin = own
                    || same
                        && out.iter().any(|o| {
                            overlap(&o.box_a, &r.box_b) > 0.5 && overlap(&o.box_b, &r.box_a) > 0.5
                        });
                if !twin {
                    out.push(r);
                }
            }
            let drop: std::collections::HashSet<usize> =
                score(&m, 14.0).into_iter().chain([k]).collect();
            let mut i = 0;
            ps.retain(|_| {
                i += 1;
                !drop.contains(&(i - 1))
            });
        }
    }
    let n = out.len();
    for i in 0..n {
        out[i].rivals = (0..n)
            .filter(|&j| j != i && overlap(&out[i].box_a, &out[j].box_a) > 0.4)
            .count();
    }
    out.sort_by(|a, b| b.area.cmp(&a.area));
    out
}

pub fn overlap(a: &[f32; 4], b: &[f32; 4]) -> f32 {
    let i = (a[2].min(b[2]) - a[0].max(b[0])).max(0.0) * (a[3].min(b[3]) - a[1].max(b[1])).max(0.0);
    let s = |r: &[f32; 4]| (r[2] - r[0]) * (r[3] - r[1]);
    i / s(a).min(s(b)).max(1.0)
}
