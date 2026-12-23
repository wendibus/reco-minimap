//! A small image network that learns the players of **one** game from scratch, on the processor.
//!
//! No model file and no weights from elsewhere: seven convolutions and one linear layer (about
//! 0.7 million values) are trained on pictures of this game and thrown away afterwards. The upper
//! and the lower half of the body are pooled apart, so that a number, sleeves and hair do not mix
//! with socks and shoes. Used by [`crate::tools::players`].

use matrixmultiply::sgemm;

/// Size of a picture (RGB, row by row).
pub const W: usize = 48;
pub const H: usize = 128;
pub const PIXELS: usize = W * H * 3;

/// Channels in and out and the step of every convolution (3 x 3, one pixel of border).
const LAYERS: [(usize, usize, usize); 7] = [(3, 24, 2), (24, 48, 2), (48, 64, 1), (64, 96, 2), (96, 128, 1), (128, 160, 2), (160, 192, 1)];
/// Groups of the group normalisation.
const GROUPS: usize = 8;
const LAST: usize = 192;
const FEATURES: usize = LAST * 2;
const DROPOUT: f32 = 0.3;
const SMOOTH: f32 = 0.1;
const BATCH: usize = 64;
const RATE: f32 = 3e-3;
const DECAY: f32 = 0.02;

/// Small deterministic random numbers (xorshift*).
#[derive(Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03);
        if r.0 == 0 {
            r.0 = 1;
        }
        (0..4).for_each(|_| {
            r.next();
        });
        r
    }
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    /// 0 ≤ x < 1
    pub fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.unit() as f32
    }
    pub fn below(&mut self, n: usize) -> usize {
        ((self.unit() * n as f64) as usize).min(n.saturating_sub(1))
    }
    fn normal(&mut self) -> f32 {
        let (u, v) = (self.unit().max(1e-12), self.unit());
        ((-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()) as f32
    }
}

/// Where a layer's values lie in the parameter vector, and the size of its output.
#[derive(Clone, Copy)]
struct Place {
    ci: usize,
    co: usize,
    step: usize,
    weights: usize,
    scale: usize,
    shift: usize,
    /// input and output size
    iw: usize,
    ih: usize,
    ow: usize,
    oh: usize,
}

fn places() -> (Vec<Place>, usize) {
    let (mut v, mut at, mut iw, mut ih) = (Vec::new(), 0, W, H);
    for (ci, co, step) in LAYERS {
        let (ow, oh) = (iw.div_ceil(step), ih.div_ceil(step));
        v.push(Place { ci, co, step, weights: at, scale: at + ci * co * 9, shift: at + ci * co * 9 + co, iw, ih, ow, oh });
        at += ci * co * 9 + 2 * co;
        (iw, ih) = (ow, oh);
    }
    (v, at)
}

#[derive(Clone)]
pub struct Net {
    pub classes: usize,
    p: Vec<f32>,
}

/// Memory of one picture on its way through the network.
struct Pass {
    cols: Vec<Vec<f32>>,
    /// after the normalisation, before the rectifier
    normed: Vec<Vec<f32>>,
    /// normalised without scale and shift, and 1 / deviation per group
    unit: Vec<Vec<f32>>,
    inv: Vec<[f32; GROUPS]>,
    act: Vec<Vec<f32>>,
    feat: Vec<f32>,
    out: Vec<f32>,
    tmp: Vec<f32>,
    back: Vec<f32>,
}

/// `a` (m x k) times `b` (k x n) into `c`, each optionally transposed by its strides.
#[allow(clippy::too_many_arguments)]
fn gemm(m: usize, k: usize, n: usize, a: &[f32], ta: bool, b: &[f32], tb: bool, beta: f32, c: &mut [f32]) {
    assert!(a.len() >= m * k && b.len() >= k * n && c.len() >= m * n);
    let (ra, ca) = if ta { (1, m as isize) } else { (k as isize, 1) };
    let (rb, cb) = if tb { (1, k as isize) } else { (n as isize, 1) };
    // SAFETY: the lengths were checked above, the strides stay within them
    unsafe { sgemm(m, k, n, 1.0, a.as_ptr(), ra, ca, b.as_ptr(), rb, cb, beta, c.as_mut_ptr(), n as isize, 1) }
}

/// For every output place the 3 x 3 surroundings of all channels in one column.
fn to_columns(q: &Place, x: &[f32], out: &mut [f32]) {
    let n = q.ow * q.oh;
    for c in 0..q.ci {
        for ky in 0..3 {
            for kx in 0..3 {
                let row = &mut out[((c * 3 + ky) * 3 + kx) * n..][..n];
                for oy in 0..q.oh {
                    let y = (oy * q.step + ky) as isize - 1;
                    let o = &mut row[oy * q.ow..][..q.ow];
                    if y < 0 || y >= q.ih as isize {
                        o.fill(0.0);
                        continue;
                    }
                    let line = &x[(c * q.ih + y as usize) * q.iw..][..q.iw];
                    for (ox, v) in o.iter_mut().enumerate() {
                        *v = (ox * q.step + kx).checked_sub(1).and_then(|i| line.get(i)).copied().unwrap_or(0.0);
                    }
                }
            }
        }
    }
}

/// The way back of [`to_columns`]: sums up.
fn from_columns(q: &Place, cols: &[f32], x: &mut [f32]) {
    let n = q.ow * q.oh;
    x.fill(0.0);
    for c in 0..q.ci {
        for ky in 0..3 {
            for kx in 0..3 {
                let row = &cols[((c * 3 + ky) * 3 + kx) * n..][..n];
                for oy in 0..q.oh {
                    let y = (oy * q.step + ky) as isize - 1;
                    if y < 0 || y >= q.ih as isize {
                        continue;
                    }
                    let line = &mut x[(c * q.ih + y as usize) * q.iw..][..q.iw];
                    for (ox, v) in row[oy * q.ow..][..q.ow].iter().enumerate() {
                        if let Some(t) = (ox * q.step + kx).checked_sub(1).and_then(|i| line.get_mut(i)) {
                            *t += v;
                        }
                    }
                }
            }
        }
    }
}

impl Pass {
    fn new(classes: usize) -> Self {
        let (pl, _) = places();
        let size = |f: &dyn Fn(&Place) -> usize| pl.iter().map(|q| vec![0f32; f(q)]).collect::<Vec<_>>();
        let largest = pl.iter().map(|q| q.ci * 9 * q.ow * q.oh).max().unwrap_or(0);
        let mut act = size(&|q| q.co * q.ow * q.oh);
        act.insert(0, vec![0.0; PIXELS]);
        Self {
            cols: size(&|q| q.ci * 9 * q.ow * q.oh),
            normed: size(&|q| q.co * q.ow * q.oh),
            unit: size(&|q| q.co * q.ow * q.oh),
            inv: vec![[0.0; GROUPS]; pl.len()],
            act,
            feat: vec![0.0; FEATURES],
            out: vec![0.0; classes],
            tmp: vec![0.0; largest],
            back: vec![0.0; largest.max(PIXELS)],
        }
    }
}

impl Net {
    pub fn new(classes: usize, seed: u64) -> Self {
        let (pl, n) = places();
        let mut r = Rng::new(seed);
        let mut p = vec![0f32; n + (FEATURES + 1) * classes];
        for q in &pl {
            let s = (2.0 / (q.ci * 9) as f32).sqrt();
            p[q.weights..q.scale].iter_mut().for_each(|v| *v = r.normal() * s);
            p[q.scale..q.shift].fill(1.0);
        }
        p[n..n + FEATURES * classes].iter_mut().for_each(|v| *v = r.normal() * 0.02);
        Self { classes, p }
    }

    /// `pass.act[0]` holds the picture (channel by channel). `drop`: which features are left out.
    fn forward(&self, pl: &[Place], pass: &mut Pass, drop: Option<&[f32]>) {
        for (i, q) in pl.iter().enumerate() {
            let n = q.ow * q.oh;
            to_columns(q, &pass.act[i], &mut pass.cols[i]);
            let y = &mut pass.unit[i];
            gemm(q.co, q.ci * 9, n, &self.p[q.weights..q.scale], false, &pass.cols[i], false, 0.0, y);
            let per = q.co / GROUPS * n;
            for g in 0..GROUPS {
                let s = &mut y[g * per..(g + 1) * per];
                let mean = s.iter().sum::<f32>() / per as f32;
                let var = s.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / per as f32;
                let inv = 1.0 / (var + 1e-5).sqrt();
                s.iter_mut().for_each(|v| *v = (*v - mean) * inv);
                pass.inv[i][g] = inv;
            }
            for c in 0..q.co {
                let (a, b) = (self.p[q.scale + c], self.p[q.shift + c]);
                let r = c * n..(c + 1) * n;
                for ((o, h), v) in pass.normed[i][r.clone()].iter_mut().zip(&mut pass.act[i + 1][r.clone()]).zip(&y[r]) {
                    *o = v * a + b;
                    *h = o.max(0.0);
                }
            }
        }
        let q = pl[pl.len() - 1];
        let half = q.oh / 2 * q.ow;
        let n = q.ow * q.oh;
        let last = &pass.act[pl.len()];
        for c in 0..LAST {
            let s = &last[c * n..(c + 1) * n];
            pass.feat[c] = s[..half].iter().sum::<f32>() / half as f32;
            pass.feat[LAST + c] = s[half..].iter().sum::<f32>() / (n - half) as f32;
        }
        if let Some(d) = drop {
            pass.feat.iter_mut().zip(d).for_each(|(f, d)| *f *= d);
        }
        let at = self.p.len() - (FEATURES + 1) * self.classes;
        for k in 0..self.classes {
            let w = &self.p[at + k * FEATURES..][..FEATURES];
            pass.out[k] = w.iter().zip(&pass.feat).map(|(a, b)| a * b).sum::<f32>() + self.p[at + FEATURES * self.classes + k];
        }
    }

    /// Adds the derivatives of the loss for the picture that just went through; returns the loss.
    fn backward(&self, pl: &[Place], pass: &mut Pass, class: usize, drop: Option<&[f32]>, grad: &mut [f32]) -> f32 {
        let lp = log_softmax(&pass.out);
        let mut loss = 0.0;
        let at = self.p.len() - (FEATURES + 1) * self.classes;
        let mut df = vec![0f32; FEATURES];
        for k in 0..self.classes {
            let want = SMOOTH / self.classes as f32 + if k == class { 1.0 - SMOOTH } else { 0.0 };
            loss -= want * lp[k];
            let d = lp[k].exp() - want;
            let w = &self.p[at + k * FEATURES..][..FEATURES];
            for ((g, f), (o, w)) in grad[at + k * FEATURES..][..FEATURES].iter_mut().zip(&pass.feat).zip(df.iter_mut().zip(w)) {
                *g += d * f;
                *o += d * w;
            }
            grad[at + FEATURES * self.classes + k] += d;
        }
        if let Some(d) = drop {
            df.iter_mut().zip(d).for_each(|(f, d)| *f *= d);
        }
        let q = pl[pl.len() - 1];
        let (half, n) = (q.oh / 2 * q.ow, q.ow * q.oh);
        for c in 0..LAST {
            let b = &mut pass.back[c * n..(c + 1) * n];
            b[..half].fill(df[c] / half as f32);
            b[half..].fill(df[LAST + c] / (n - half) as f32);
        }
        for (i, q) in pl.iter().enumerate().rev() {
            let n = q.ow * q.oh;
            let d = &mut pass.back[..q.co * n];
            // rectifier, scale and shift
            for c in 0..q.co {
                let r = c * n..(c + 1) * n;
                let a = self.p[q.scale + c];
                let (mut gs, mut gb) = (0.0, 0.0);
                for ((d, o), u) in d[r.clone()].iter_mut().zip(&pass.normed[i][r.clone()]).zip(&pass.unit[i][r]) {
                    if *o <= 0.0 {
                        *d = 0.0;
                    }
                    gs += *d * u;
                    gb += *d;
                    *d *= a;
                }
                grad[q.scale + c] += gs;
                grad[q.shift + c] += gb;
            }
            // normalisation
            let per = q.co / GROUPS * n;
            for g in 0..GROUPS {
                let r = g * per..(g + 1) * per;
                let u = &pass.unit[i][r.clone()];
                let d = &mut d[r];
                let mean = d.iter().sum::<f32>() / per as f32;
                let along = d.iter().zip(u).map(|(a, b)| a * b).sum::<f32>() / per as f32;
                let inv = pass.inv[i][g];
                d.iter_mut().zip(u).for_each(|(d, u)| *d = (*d - mean - along * u) * inv);
            }
            gemm(q.co, n, q.ci * 9, d, false, &pass.cols[i], true, 1.0, &mut grad[q.weights..q.scale]);
            if i > 0 {
                let t = &mut pass.tmp[..q.ci * 9 * n];
                gemm(q.ci * 9, q.co, n, &self.p[q.weights..q.scale], true, d, false, 0.0, t);
                from_columns(q, t, &mut pass.back[..q.ci * q.iw * q.ih]);
            }
        }
        loss
    }

    /// Log-probabilities of every picture (`images`: pictures of [`PIXELS`] bytes in a row).
    pub fn predict(&self, images: &[u8], threads: usize) -> Vec<Vec<f32>> {
        let n = images.len() / PIXELS;
        let part = n.div_ceil(threads.max(1)).max(1);
        let (pl, _) = places();
        std::thread::scope(|s| {
            let jobs: Vec<_> = images[..n * PIXELS]
                .chunks(part * PIXELS)
                .map(|c| {
                    let pl = &pl;
                    s.spawn(move || {
                        let mut pass = Pass::new(self.classes);
                        c.chunks_exact(PIXELS)
                            .map(|im| {
                                planes(im, &mut pass.act[0]);
                                self.forward(pl, &mut pass, None);
                                log_softmax(&pass.out)
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            jobs.into_iter().flat_map(|j| j.join().unwrap_or_default()).collect()
        })
    }
}

fn log_softmax(v: &[f32]) -> Vec<f32> {
    let m = v.iter().copied().fold(f32::MIN, f32::max);
    let s = v.iter().map(|x| (x - m).exp()).sum::<f32>().ln();
    v.iter().map(|x| x - m - s).collect()
}

fn planes(im: &[u8], out: &mut [f32]) {
    for c in 0..3 {
        for (o, p) in out[c * W * H..(c + 1) * W * H].iter_mut().zip(im.chunks_exact(3)) {
            *o = (p[c] as f32 - 115.0) / 60.0;
        }
    }
}

/// The picture a little brighter or darker, tinted, moved, and sometimes with something in front.
fn varied(im: &[u8], r: &mut Rng, out: &mut [f32]) {
    let (all, plus) = (r.range(0.75, 1.3), r.range(-12.0, 12.0));
    let (dx, dy) = (r.below(9) as isize - 4, r.below(15) as isize - 7);
    let cover = (r.unit() < 0.4).then(|| {
        let (h, w) = (16 + r.below(32), 9 + r.below(21));
        (r.below(W - w), r.below(H - h), w, h, [r.range(-1.9, 2.3), r.range(-1.9, 2.3), r.range(-1.9, 2.3)])
    });
    for c in 0..3 {
        let k = all * r.range(0.92, 1.08);
        for y in 0..H {
            let sy = (y as isize - dy).clamp(0, H as isize - 1) as usize;
            for x in 0..W {
                let sx = (x as isize - dx).clamp(0, W as isize - 1) as usize;
                out[(c * H + y) * W + x] = ((im[(sy * W + sx) * 3 + c] as f32 * k + plus).clamp(0.0, 255.0) - 115.0) / 60.0;
            }
        }
        if let Some((x0, y0, w, h, col)) = cover {
            for y in y0..y0 + h {
                out[(c * H + y) * W + x0..][..w].fill(col[c]);
            }
        }
    }
}

/// A picture to learn from: its place in `images`, who it is, and how often it is shown (relative).
#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub image: usize,
    pub class: usize,
    pub weight: f32,
}

/// Learn from `samples` in `steps` steps of 64 pictures. The result depends on the seed only, not
/// on the number of threads. `progress` gets the step; `false` stops early (`None`).
pub fn train(images: &[u8], samples: &[Sample], classes: usize, steps: usize, seed: u64, threads: usize, progress: &mut dyn FnMut(usize) -> bool) -> Option<Net> {
    let mut net = Net::new(classes, seed);
    let (pl, _) = places();
    let mut sum = 0f64;
    let table: Vec<f64> = samples.iter().map(|s| { sum += s.weight as f64; sum }).collect();
    if samples.is_empty() || sum <= 0.0 {
        return None;
    }
    let mut r = Rng::new(seed ^ 0x5eed);
    let n = net.p.len();
    let (mut m, mut v) = (vec![0f32; n], vec![0f32; n]);
    // fixed parts of the batch, so that the sums do not depend on the machine
    const PARTS: usize = 8;
    let mut parts: Vec<(Pass, Vec<f32>)> = (0..PARTS).map(|_| (Pass::new(classes), vec![0f32; n])).collect();
    let threads = threads.clamp(1, PARTS);
    for step in 0..steps {
        if !progress(step) {
            return None;
        }
        let batch: Vec<(usize, u64)> = (0..BATCH)
            .map(|_| {
                let u = r.unit() * sum;
                (table.partition_point(|t| *t <= u).min(samples.len() - 1), r.next())
            })
            .collect();
        std::thread::scope(|s| {
            for (k, own) in parts.chunks_mut(PARTS.div_ceil(threads)).enumerate() {
                let (batch, pl, net) = (&batch, &pl, &net);
                let first = k * PARTS.div_ceil(threads);
                s.spawn(move || {
                    let mut drop = vec![0f32; FEATURES];
                    for (j, (pass, grad)) in own.iter_mut().enumerate() {
                        grad.fill(0.0);
                        for (i, seed) in &batch[(first + j) * BATCH / PARTS..(first + j + 1) * BATCH / PARTS] {
                            let mut r = Rng::new(*seed);
                            let x = &samples[*i];
                            varied(&images[x.image * PIXELS..][..PIXELS], &mut r, &mut pass.act[0]);
                            drop.iter_mut().for_each(|d| *d = if r.unit() < DROPOUT as f64 { 0.0 } else { 1.0 / (1.0 - DROPOUT) });
                            net.forward(pl, pass, Some(&drop));
                            net.backward(pl, pass, x.class, Some(&drop), grad);
                        }
                    }
                });
            }
        });
        let (first, rest) = parts.split_at_mut(1);
        let g = &mut first[0].1;
        for (_, o) in rest.iter() {
            g.iter_mut().zip(o).for_each(|(a, b)| *a += b);
        }
        // Adam with decoupled weight decay; the rate rises, then falls along a cosine
        let t = (step + 1) as f32;
        let rate = RATE * (t / 100.0).min(1.0) * 0.5 * (1.0 + (std::f32::consts::PI * step as f32 / steps as f32).cos());
        let (c1, c2) = (1.0 - 0.9f32.powf(t), 1.0 - 0.999f32.powf(t));
        for (((p, g), m), v) in net.p.iter_mut().zip(g.iter()).zip(&mut m).zip(&mut v) {
            let g = g / BATCH as f32;
            *m += 0.1 * (g - *m);
            *v += 0.001 * (g * g - *v);
            *p -= rate * (DECAY * *p + *m / c1 / ((*v / c2).sqrt() + 1e-8));
        }
    }
    Some(net)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derivatives_match_small_changes() {
        let mut net = Net::new(4, 3);
        let (pl, _) = places();
        let mut r = Rng::new(9);
        let im: Vec<u8> = (0..PIXELS).map(|_| r.below(256) as u8).collect();
        let mut pass = Pass::new(4);
        let mut g = vec![0f32; net.p.len()];
        planes(&im, &mut pass.act[0]);
        net.forward(&pl, &mut pass, None);
        net.backward(&pl, &mut pass, 2, None, &mut g);
        let mut none = vec![0f32; net.p.len()];
        // the strongest value of every kind in every layer
        let mut spots = Vec::new();
        for q in &pl {
            for r in [q.weights..q.scale, q.scale..q.shift, q.shift..q.shift + q.co] {
                spots.extend(r.max_by(|a, b| g[*a].abs().total_cmp(&g[*b].abs())));
            }
        }
        for i in spots {
            let (old, e) = (net.p[i], 2e-3);
            let mut at = |v: f32| {
                net.p[i] = v;
                net.forward(&pl, &mut pass, None);
                net.backward(&pl, &mut pass, 2, None, &mut none)
            };
            let num = (at(old + e) - at(old - e)) / (2.0 * e);
            net.p[i] = old;
            assert!((num - g[i]).abs() < 0.15 * g[i].abs().max(0.01), "{i}: {num} {}", g[i]);
        }
    }

    #[test]
    fn learns_where_a_stripe_is_and_does_not_depend_on_threads() {
        let mut r = Rng::new(1);
        let mut im = Vec::new();
        let mut s = Vec::new();
        for i in 0..90 {
            let c = i % 3;
            for y in 0..H {
                for _ in 0..W {
                    let on = (y / 12) == [1, 4, 9][c];
                    let v = if on { 210 } else { 60 } + r.below(30);
                    im.extend([v as u8, 70, 90]);
                }
            }
            s.push(Sample { image: i, class: c, weight: 1.0 });
        }
        let short = |threads| train(&im, &s[..60], 3, 3, 5, threads, &mut |_| true).unwrap();
        assert!(short(1).p == short(4).p);
        let a = train(&im, &s[..60], 3, 20, 5, 2, &mut |_| true).unwrap();
        let p = a.predict(&im[60 * PIXELS..], 2);
        assert_eq!(p.len(), 30);
        let right = p.iter().enumerate().filter(|(i, p)| (0..3).max_by(|a, b| p[*a].total_cmp(&p[*b])) == Some((i + 60) % 3)).count();
        assert!(right >= 27, "{right}");
        assert!(train(&im, &s, 3, 5, 5, 1, &mut |k| k < 2).is_none());
    }
}
