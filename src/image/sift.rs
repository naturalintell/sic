//! Scale-invariant keypoints (Lowe 2004), written for figures: small inputs are doubled,
//! the contrast floor is low so blots still give points, and points are spread evenly.

use rayon::prelude::*;

#[derive(Clone)]
pub struct Gray {
    pub w: usize,
    pub h: usize,
    pub d: Vec<f32>,
}
impl Gray {
    pub fn new(w: usize, h: usize) -> Gray {
        Gray {
            w,
            h,
            d: vec![0.0; w * h],
        }
    }
    #[inline]
    pub fn at(&self, x: usize, y: usize) -> f32 {
        self.d[y * self.w + x]
    }
    /// Bilinear sample; None outside.
    #[inline]
    pub fn sample(&self, x: f32, y: f32) -> Option<f32> {
        if x < 0.0 || y < 0.0 || x > (self.w - 1) as f32 || y > (self.h - 1) as f32 {
            return None;
        }
        let (x0, y0) = (
            (x as usize).min(self.w.saturating_sub(2)),
            (y as usize).min(self.h.saturating_sub(2)),
        );
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let i = y0 * self.w + x0;
        let (a, b) = (self.d[i], self.d[i + 1]);
        let (c, d) = (self.d[i + self.w], self.d[i + self.w + 1]);
        Some((a * (1.0 - fx) + b * fx) * (1.0 - fy) + (c * (1.0 - fx) + d * fx) * fy)
    }
    pub fn half(&self) -> Gray {
        let mut o = Gray::new(self.w / 2, self.h / 2);
        for y in 0..o.h {
            for x in 0..o.w {
                o.d[y * o.w + x] = self.at(2 * x, 2 * y);
            }
        }
        o
    }
    fn double(&self) -> Gray {
        let mut o = Gray::new(self.w * 2, self.h * 2);
        for y in 0..o.h {
            for x in 0..o.w {
                o.d[y * o.w + x] = self
                    .sample(
                        (x as f32 * 0.5).min((self.w - 1) as f32),
                        (y as f32 * 0.5).min((self.h - 1) as f32),
                    )
                    .unwrap_or(0.0);
            }
        }
        o
    }
    pub fn blur(&self, sigma: f32) -> Gray {
        let r = (sigma * 3.5).ceil() as usize;
        let k: Vec<f32> = (0..=r)
            .map(|i| (-((i * i) as f32) / (2.0 * sigma * sigma)).exp())
            .collect();
        let s: f32 = k[0] + 2.0 * k[1..].iter().sum::<f32>();
        let k: Vec<f32> = k.iter().map(|x| x / s).collect();
        let (w, h) = (self.w, self.h);
        let mut t = vec![0.0f32; w * h];
        t.par_chunks_mut(w)
            .zip(self.d.par_chunks(w))
            .for_each(|(o, i)| {
                for x in 0..w {
                    let mut a = i[x] * k[0];
                    for (j, c) in k.iter().enumerate().skip(1) {
                        a += c * (i[x.saturating_sub(j)] + i[(x + j).min(w - 1)]);
                    }
                    o[x] = a;
                }
            });
        let mut o = Gray::new(w, h);
        o.d.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            for (x, v) in row.iter_mut().enumerate() {
                *v = t[y * w + x] * k[0];
            }
            for (j, c) in k.iter().enumerate().skip(1) {
                let (a, b) = (y.saturating_sub(j) * w, (y + j).min(h - 1) * w);
                for x in 0..w {
                    row[x] += c * (t[a + x] + t[b + x]);
                }
            }
        });
        o
    }
}

#[derive(Clone)]
pub struct Kp {
    pub x: f32,
    pub y: f32,
    pub s: f32,
    pub a: f32,
    pub d: [u8; 128],
    /// Signs of the descriptor, for a fast first comparison.
    pub bits: u128,
}

fn sign_bits(d: &[u8; 128]) -> u128 {
    let mut s = *d;
    s.sort_unstable();
    let m = s[64];
    d.iter()
        .enumerate()
        .fold(0, |b, (i, v)| b | (((*v > m) as u128) << i))
}

/// The descriptor this keypoint would have in a mirror image.
pub fn mirrored(d: &[u8; 128]) -> [u8; 128] {
    let mut o = [0; 128];
    for r in 0..4 {
        for c in 0..4 {
            for b in 0..8 {
                o[(3 - r) * 32 + c * 8 + (8 - b) % 8] = d[r * 32 + c * 8 + b];
            }
        }
    }
    o
}
impl Kp {
    pub fn mirror(&self) -> Kp {
        let d = mirrored(&self.d);
        Kp {
            d,
            bits: sign_bits(&d),
            ..*self
        }
    }
}

pub fn detect(img: &Gray, max: usize) -> Vec<Kp> {
    const S: usize = 3;
    let up = img.w.max(img.h) < 1300;
    let first = if up { img.double() } else { img.clone() };
    let have: f32 = if up { 1.0 } else { 0.5 };
    let mut base = first.blur((1.6f32 * 1.6 - have * have).sqrt());
    let mut mul: f32 = if up { 0.5 } else { 1.0 };
    let k = 2f32.powf(1.0 / S as f32);
    struct Cand {
        x: f32,
        y: f32,
        s: f32,
        v: f32,
        o: usize,
        l: usize,
    }
    let mut octs: Vec<(Vec<Gray>, f32)> = vec![];
    let mut cand: Vec<Cand> = vec![];
    for oct in 0..5 {
        if base.w < 24 || base.h < 24 {
            break;
        }
        let mut g = vec![base];
        for i in 1..S + 3 {
            let p = 1.6 * k.powi(i as i32 - 1);
            let n = g[i - 1].blur((p * p * (k * k - 1.0)).sqrt());
            g.push(n);
        }
        let dog: Vec<Gray> = (0..S + 2)
            .map(|i| Gray {
                w: g[0].w,
                h: g[0].h,
                d: g[i + 1].d.iter().zip(&g[i].d).map(|(a, b)| a - b).collect(),
            })
            .collect();
        let (w, h) = (g[0].w, g[0].h);
        for l in 1..=S {
            let (a, b, c) = (&dog[l - 1], &dog[l], &dog[l + 1]);
            let mut v: Vec<Cand> = (6..h - 6)
                .into_par_iter()
                .flat_map_iter(|y| {
                    let mut out = vec![];
                    for x in 6..w - 6 {
                        let v = b.at(x, y);
                        if v.abs() < 0.006 {
                            continue;
                        }
                        let mut ext = true;
                        'n: for (z, p) in [b, a, c].into_iter().enumerate() {
                            for yy in y - 1..=y + 1 {
                                for xx in x - 1..=x + 1 {
                                    if (z, xx, yy) == (0, x, y) {
                                        continue;
                                    }
                                    let q = p.at(xx, yy);
                                    if (v > 0.0 && q >= v) || (v < 0.0 && q <= v) {
                                        ext = false;
                                        break 'n;
                                    }
                                }
                            }
                        }
                        if !ext {
                            continue;
                        }
                        let dxx = b.at(x + 1, y) + b.at(x - 1, y) - 2.0 * v;
                        let dyy = b.at(x, y + 1) + b.at(x, y - 1) - 2.0 * v;
                        let dxy = (b.at(x + 1, y + 1) - b.at(x - 1, y + 1) - b.at(x + 1, y - 1)
                            + b.at(x - 1, y - 1))
                            / 4.0;
                        let (tr, det) = (dxx + dyy, dxx * dyy - dxy * dxy);
                        if det <= 0.0 || tr * tr / det > 13.5 * 13.5 / 12.5 {
                            continue;
                        }
                        let dx = (b.at(x + 1, y) - b.at(x - 1, y)) / 2.0;
                        let dy = (b.at(x, y + 1) - b.at(x, y - 1)) / 2.0;
                        let ox = (-(dyy * dx - dxy * dy) / det).clamp(-0.6, 0.6);
                        let oy = (-(dxx * dy - dxy * dx) / det).clamp(-0.6, 0.6);
                        out.push(Cand {
                            x: x as f32 + ox,
                            y: y as f32 + oy,
                            s: 1.6 * k.powi(l as i32),
                            v: v.abs(),
                            o: oct,
                            l,
                        });
                    }
                    out
                })
                .collect();
            cand.append(&mut v);
        }
        let next = g[S].half();
        octs.push((g, mul));
        base = next;
        mul *= 2.0;
    }
    // Keep the strongest in each cell so one busy panel cannot use up the budget.
    if cand.len() > max {
        const N: usize = 12;
        let cell = |c: &Cand| {
            let m = octs[c.o].1;
            ((c.x * m / img.w as f32 * N as f32) as usize).min(N - 1)
                + N * ((c.y * m / img.h as f32 * N as f32) as usize).min(N - 1)
        };
        cand.sort_by(|a, b| b.v.total_cmp(&a.v));
        let mut n = [0usize; N * N];
        let mut keyed: Vec<(usize, Cand)> = cand
            .into_iter()
            .map(|c| {
                let i = cell(&c);
                n[i] += 1;
                (n[i], c)
            })
            .collect();
        keyed.sort_by_key(|x| x.0);
        keyed.truncate(max);
        cand = keyed.into_iter().map(|x| x.1).collect();
    }
    cand.par_iter()
        .flat_map_iter(|c| {
            let (g, m) = (&octs[c.o].0[c.l], octs[c.o].1);
            orient(g, c.x, c.y, c.s).into_iter().map(move |a| {
                let d = describe(g, c.x, c.y, c.s, a);
                Kp {
                    x: c.x * m,
                    y: c.y * m,
                    s: c.s * m,
                    a,
                    bits: sign_bits(&d),
                    d,
                }
            })
        })
        .collect()
}

#[inline]
fn grad(g: &Gray, x: usize, y: usize) -> (f32, f32) {
    (
        g.at(x + 1, y) - g.at(x - 1, y),
        g.at(x, y + 1) - g.at(x, y - 1),
    )
}

fn orient(g: &Gray, x: f32, y: f32, s: f32) -> Vec<f32> {
    let sg = 1.5 * s;
    let r = (3.0 * sg) as i32;
    let mut h = [0f32; 36];
    for dy in -r..=r {
        for dx in -r..=r {
            let (px, py) = (x as i32 + dx, y as i32 + dy);
            if px < 1 || py < 1 || px >= g.w as i32 - 1 || py >= g.h as i32 - 1 {
                continue;
            }
            let (a, b) = grad(g, px as usize, py as usize);
            let w = (-((dx * dx + dy * dy) as f32) / (2.0 * sg * sg)).exp();
            let t = b.atan2(a).to_degrees().rem_euclid(360.0) / 10.0;
            h[t as usize % 36] += w * (a * a + b * b).sqrt();
        }
    }
    for _ in 0..2 {
        let p = h;
        for i in 0..36 {
            h[i] = 0.25 * p[(i + 35) % 36] + 0.5 * p[i] + 0.25 * p[(i + 1) % 36];
        }
    }
    let m = h.iter().copied().fold(0.0, f32::max);
    let mut v: Vec<(f32, f32)> = (0..36)
        .filter_map(|i| {
            let (l, c, r) = (h[(i + 35) % 36], h[i], h[(i + 1) % 36]);
            (c > l && c > r && c >= 0.8 * m).then(|| {
                (
                    c,
                    ((i as f32 + 0.5 + 0.5 * (l - r) / (l - 2.0 * c + r)) * 10.0).to_radians(),
                )
            })
        })
        .collect();
    v.sort_by(|a, b| b.0.total_cmp(&a.0));
    v.into_iter().take(2).map(|x| x.1).collect()
}

fn describe(g: &Gray, x: f32, y: f32, s: f32, a: f32) -> [u8; 128] {
    let (sn, cs) = a.sin_cos();
    let bw = 3.0 * s;
    let r = (bw * 2.5 * std::f32::consts::SQRT_2) as i32 + 1;
    let mut h = [0f32; 128];
    for dy in -r..=r {
        for dx in -r..=r {
            let (px, py) = (x as i32 + dx, y as i32 + dy);
            if px < 1 || py < 1 || px >= g.w as i32 - 1 || py >= g.h as i32 - 1 {
                continue;
            }
            let (fx, fy) = (px as f32 - x, py as f32 - y);
            let (u, v) = ((cs * fx + sn * fy) / bw, (-sn * fx + cs * fy) / bw);
            let (c, q) = (u + 1.5, v + 1.5);
            if c <= -1.0 || q <= -1.0 || c >= 4.0 || q >= 4.0 {
                continue;
            }
            let (gx, gy) = grad(g, px as usize, py as usize);
            let mag = (gx * gx + gy * gy).sqrt() * (-(u * u + v * v) / 8.0).exp();
            let t = ((gy.atan2(gx) - a).rem_euclid(std::f32::consts::TAU)) / std::f32::consts::TAU
                * 8.0;
            let (c0, q0, t0) = (c.floor(), q.floor(), t.floor());
            let (fc, fq, ft) = (c - c0, q - q0, t - t0);
            for (i, wq) in [(q0, 1.0 - fq), (q0 + 1.0, fq)] {
                if !(0.0..4.0).contains(&i) {
                    continue;
                }
                for (j, wc) in [(c0, 1.0 - fc), (c0 + 1.0, fc)] {
                    if !(0.0..4.0).contains(&j) {
                        continue;
                    }
                    let b = i as usize * 32 + j as usize * 8;
                    h[b + t0 as usize % 8] += mag * wq * wc * (1.0 - ft);
                    h[b + (t0 as usize + 1) % 8] += mag * wq * wc * ft;
                }
            }
        }
    }
    let n = h.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
    h.iter_mut().for_each(|x| *x = (*x / n).min(0.2));
    let n = h.iter().sum::<f32>().max(1e-9);
    // square root of the L1-normalised histogram (RootSIFT)
    let mut o = [0u8; 128];
    for (o, x) in o.iter_mut().zip(h) {
        *o = ((x / n).sqrt() * 512.0).min(255.0) as u8;
    }
    o
}

/// Squared distance between two descriptors.
#[inline]
pub fn dist(a: &[u8; 128], b: &[u8; 128]) -> u32 {
    a.iter()
        .zip(b)
        .map(|(x, y)| {
            let d = *x as i32 - *y as i32;
            (d * d) as u32
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::num::Rng;
    #[test]
    fn mirror_descriptor_matches_real_mirror() {
        let mut r = Rng::new(2);
        let mut g = Gray::new(200, 200);
        g.d.iter_mut().for_each(|v| *v = r.f64() as f32);
        let g = g.blur(3.0);
        let (lo, hi) =
            g.d.iter()
                .fold((9f32, -9f32), |a, v| (a.0.min(*v), a.1.max(*v)));
        let g = Gray {
            d: g.d.iter().map(|v| (v - lo) / (hi - lo)).collect(),
            ..g
        };
        let mut f = g.clone();
        for y in 0..200 {
            for x in 0..200 {
                f.d[y * 200 + x] = g.at(199 - x, y);
            }
        }
        let (a, b) = (detect(&g, 500), detect(&f, 500));
        assert!(a.len() > 60);
        let hit = a
            .iter()
            .filter(|k| {
                let m = mirrored(&k.d);
                b.iter().any(|j| {
                    (j.x - (199.0 - k.x)).abs() < 1.5
                        && (j.y - k.y).abs() < 1.5
                        && dist(&m, &j.d) < 9000
                })
            })
            .count();
        assert!(hit * 10 > a.len() * 7, "{hit} of {}", a.len());
    }
}
