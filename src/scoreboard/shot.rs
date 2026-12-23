//! The shot clock: a two-digit seven-segment display that counts down from 24 (14) and, in many
//! halls, the 60 seconds of a time-out as well. Unlike the hall scoreboard it stands near the
//! camera, does not flicker in the video and is often walked past.
//!
//! The course is found for the whole video at once: every frame says how well each value 0..60 (or a
//! dark display) fits the brightness along the segments, and the rules say what may follow what –
//! one less, a reset to 24 or 14, a time-out. A frame in which somebody stands in front says nothing.

use super::quad::Quad;

/// Where the two digits are: corners of the block of both digits (top left, top right, bottom
/// right, bottom left) in pixels of `Config::frame`, slanted as the digits are.
#[derive(Debug, Clone, PartialEq)]
pub struct ShotCfg {
    pub corners: Quad,
    /// Gap between the digits relative to the digit width.
    pub gap_ratio: f64,
}

/// States: 0 = display dark, `v + 1` = value `v`.
const STATES: usize = 62;
/// Points sampled along each segment.
const PTS: usize = 5;
/// Frames of a stretch in which the display keeps its place (about a minute at 6 per second).
const BLOCK: usize = 360;
/// Fit below which a frame shows something else than the display.
const HIDDEN: f32 = -7.0;

/// Segments a..g of 0..9 and of a dark digit.
const SEG: [[bool; 7]; 11] = {
    const T: bool = true;
    const F: bool = false;
    [
        [T, T, T, T, T, T, F],
        [F, T, T, F, F, F, F],
        [T, T, F, T, T, F, T],
        [T, T, T, T, F, F, T],
        [F, T, T, F, F, T, T],
        [T, F, T, T, F, T, T],
        [T, F, T, T, T, T, T],
        [T, T, T, F, F, F, F],
        [T, T, T, T, T, T, T],
        [T, T, T, T, F, T, T],
        [F, F, F, F, F, F, F],
    ]
};

/// Centre lines of the segments in the digit box.
const LINE: [[f32; 4]; 7] = [
    [0.2, 0.04, 0.8, 0.04],
    [0.94, 0.12, 0.94, 0.42],
    [0.94, 0.58, 0.94, 0.88],
    [0.2, 0.96, 0.8, 0.96],
    [0.06, 0.58, 0.06, 0.88],
    [0.06, 0.12, 0.06, 0.42],
    [0.2, 0.5, 0.8, 0.5],
];

/// The digit block as an affine frame in pixels of the crop: origin, along the digits, downwards.
#[derive(Clone, Copy, Debug)]
struct Geo {
    o: [f32; 2],
    u: [f32; 2],
    v: [f32; 2],
    /// Width of a digit relative to the block.
    digit: f32,
}

impl Geo {
    fn point(&self, digit: usize, x: f32, y: f32) -> (f32, f32) {
        let a = if digit == 0 { x * self.digit } else { 1.0 - self.digit + x * self.digit };
        (self.o[0] + a * self.u[0] + y * self.v[0], self.o[1] + a * self.u[1] + y * self.v[1])
    }
}

/// What the display showed: one entry per change, in time order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ShotCourse {
    pub changes: Vec<ShotChange>,
    /// Share of the frames in which the display was seen.
    pub seen: f64,
    /// Last moment read.
    pub end: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShotChange {
    pub t: f64,
    /// `None`: dark, or hidden for a while (`hidden`).
    pub value: Option<u32>,
    pub hidden: bool,
}

pub struct ShotReader {
    region: [usize; 4],
    geo: Geo,
    times: Vec<f64>,
    px: Vec<u8>,
}

type Sample = [[f32; 7]; 2];

impl ShotReader {
    /// `full_w`, `full_h`: size of the video (the calibration may refer to another one).
    pub fn new(cfg: &ShotCfg, frame: [u32; 2], full_w: usize, full_h: usize) -> Self {
        let (sx, sy) = (full_w as f32 / frame[0].max(1) as f32, full_h as f32 / frame[1].max(1) as f32);
        let c: Vec<[f32; 2]> = cfg.corners.iter().map(|p| [p[0] as f32 * sx, p[1] as f32 * sy]).collect();
        let mean = |a: [f32; 2], b: [f32; 2]| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        let sub = |a: [f32; 2], b: [f32; 2]| [a[0] - b[0], a[1] - b[1]];
        let u = mean(sub(c[1], c[0]), sub(c[2], c[3]));
        let v = mean(sub(c[3], c[0]), sub(c[2], c[1]));
        // room for the camera to move
        let (mx, my) = (v[1].abs() * 0.9 + 4.0, v[1].abs() * 0.6 + 4.0);
        let lo = |k: usize, m: f32| (c.iter().map(|p| p[k]).fold(f32::MAX, f32::min) - m).max(0.0) as usize & !1;
        let hi = |k: usize, m: f32, max: usize| ((c.iter().map(|p| p[k]).fold(f32::MIN, f32::max) + m).ceil().max(0.0) as usize).min(max);
        let (x0, y0) = (lo(0, mx).min(full_w.saturating_sub(4)), lo(1, my).min(full_h.saturating_sub(4)));
        let (w, h) = ((hi(0, mx, full_w).max(x0 + 4) - x0) & !1, (hi(1, my, full_h).max(y0 + 4) - y0) & !1);
        let geo = Geo { o: [c[0][0] - x0 as f32, c[0][1] - y0 as f32], u, v, digit: (1.0 / (2.0 + cfg.gap_ratio.clamp(0.0, 2.0))) as f32 };
        Self { region: [x0, y0, w, h], geo, times: Vec::new(), px: Vec::new() }
    }

    /// The part of the video needed: [x, y, width, height].
    pub fn region(&self) -> [usize; 4] {
        self.region
    }

    pub fn frames(&self) -> usize {
        self.times.len()
    }

    /// One frame of the region (RGB24). More than eight a second are not needed.
    pub fn push(&mut self, t: f64, rgb: &[u8]) {
        if rgb.len() != self.region[2] * self.region[3] * 3 || self.times.last().is_some_and(|l| t - l < 0.12) {
            return;
        }
        self.times.push(t);
        // red or amber digits: green keeps them sharp, video stores colour at half the resolution
        self.px.extend(rgb.chunks_exact(3).map(|p| ((p[0] as u32 * 7 + p[1] as u32 * 3) / 10) as u8));
    }

    fn frame(&self, i: usize) -> &[u8] {
        let n = self.region[2] * self.region[3];
        &self.px[i * n..(i + 1) * n]
    }

    /// Brightness along the segments; NaN where most of a segment lies outside the picture.
    fn sample(&self, i: usize, g: &Geo, dx: f32, dy: f32) -> Sample {
        let (w, h, f) = (self.region[2], self.region[3], self.frame(i));
        let mut out = [[f32::NAN; 7]; 2];
        for (d, segs) in out.iter_mut().enumerate() {
            for (s, l) in segs.iter_mut().zip(LINE) {
                let (mut sum, mut n) = (0.0, 0);
                for k in 0..PTS {
                    let a = k as f32 / (PTS - 1) as f32;
                    let (x, y) = g.point(d, l[0] + a * (l[2] - l[0]), l[1] + a * (l[3] - l[1]));
                    let (x, y) = (x + dx, y + dy);
                    if x < 0.0 || y < 0.0 || x >= (w - 1) as f32 || y >= (h - 1) as f32 {
                        continue;
                    }
                    let (x0, y0) = (x as usize, y as usize);
                    let (a, b) = (x - x0 as f32, y - y0 as f32);
                    let q = |x: usize, y: usize| f[y * w + x] as f32;
                    sum += (q(x0, y0) * (1.0 - a) + q(x0 + 1, y0) * a) * (1.0 - b) + (q(x0, y0 + 1) * (1.0 - a) + q(x0 + 1, y0 + 1) * a) * b;
                    n += 1;
                }
                if n >= 3 {
                    *s = sum / n as f32;
                }
            }
        }
        out
    }

    /// Dark and lit level over some frames.
    fn levels(s: &[Sample]) -> Option<(f32, f32)> {
        let mut v: Vec<f32> = s.iter().flatten().flatten().copied().filter(|x| !x.is_nan()).collect();
        if v.len() < 50 {
            return None;
        }
        v.sort_by(f32::total_cmp);
        let (off, on) = (v[v.len() / 5], v[v.len() * 93 / 100]);
        (on - off > 35.0).then_some((off, on))
    }

    /// How well every state fits a frame (0 = perfectly).
    fn fit(s: &Sample, (off, on): (f32, f32)) -> [f32; STATES] {
        let mut digit = [[0.0f32; 11]; 2];
        for (d, o) in digit.iter_mut().enumerate() {
            for (n, o) in o.iter_mut().enumerate() {
                for k in 0..7 {
                    if s[d][k].is_nan() {
                        continue;
                    }
                    let z = ((s[d][k] - off) / (on - off)).clamp(-0.3, 1.3);
                    let e = if SEG[n][k] { z - 1.0 } else { z };
                    *o -= (e * e / 0.08).min(6.0);
                }
            }
        }
        let mut out = [0.0; STATES];
        out[0] = digit[0][10] + digit[1][10];
        for v in 0..STATES - 1 {
            out[v + 1] = digit[0][if v < 10 { 10 } else { v / 10 }] + digit[1][v % 10];
        }
        out
    }

    /// Mean fit of the better three quarters of some frames.
    fn quality(&self, idx: &[usize], g: &Geo, dx: f32, dy: f32, lv: Option<(f32, f32)>) -> f32 {
        let s: Vec<Sample> = idx.iter().map(|i| self.sample(*i, g, dx, dy)).collect();
        let Some(lv) = lv.or_else(|| Self::levels(&s)) else { return f32::MIN };
        // a segment outside the picture proves nothing: a place that needs it is the worse one
        let out = |s: &Sample| s.iter().flatten().filter(|x| x.is_nan()).count() as f32 * 0.25;
        let mut q: Vec<f32> = s.iter().map(|s| Self::fit(s, lv).into_iter().fold(f32::MIN, f32::max) - out(s)).collect();
        q.sort_by(f32::total_cmp);
        let q = &q[q.len() / 4..];
        q.iter().sum::<f32>() / q.len().max(1) as f32
    }

    /// Corrects a calibration that is a few pixels off, on the video itself.
    fn tune(&self) -> Geo {
        let n = self.frames().min(4000);
        let idx: Vec<usize> = (0..n).step_by((n / 250).max(1)).collect();
        let h = self.geo.v[1].abs().max(8.0);
        // place first: the best few, as a wrong one can look good before its size is right
        let mut starts: Vec<(f32, Geo, [i32; 2])> = Vec::new();
        for scale in [0.88f32, 1.0, 1.14] {
            for ix in -8i32..=8 {
                for iy in -5i32..=5 {
                    let mut g = self.geo;
                    let k = (scale - 1.0) / 2.0;
                    for a in 0..2 {
                        g.o[a] -= (g.u[a] + g.v[a]) * k;
                        g.u[a] *= scale;
                        g.v[a] *= scale;
                    }
                    g.o[0] += ix as f32 * h * 0.05;
                    g.o[1] += iy as f32 * h * 0.05;
                    starts.push((self.quality(&idx, &g, 0.0, 0.0, None) - 0.01 * (ix * ix + iy * iy) as f32, g, [ix, iy]));
                }
            }
        }
        starts.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut picked: Vec<(f32, Geo, [i32; 2])> = Vec::new();
        for s in starts {
            if picked.len() < 6 && picked.iter().all(|p| (p.2[0] - s.2[0]).abs() + (p.2[1] - s.2[1]).abs() > 2) {
                picked.push(s);
            }
        }
        picked.into_iter().map(|(_, g, _)| self.refine(&idx, g, h)).max_by(|a, b| a.0.total_cmp(&b.0)).map_or(self.geo, |b| b.1)
    }

    /// Size, slant and place in ever smaller steps.
    fn refine(&self, idx: &[usize], g: Geo, h: f32) -> (f32, Geo) {
        let mut best = (self.quality(idx, &g, 0.0, 0.0, None), g);
        let mut step = h * 0.06;
        while step > h * 0.008 {
            let mut better = false;
            for k in 0..7 {
                for s in [-step, step] {
                    let mut g = best.1;
                    match k {
                        0 | 1 => g.o[k] += s,
                        2 | 3 => g.u[k - 2] += s,
                        4 | 5 => g.v[k - 4] += s,
                        _ => g.digit = (g.digit + s / h * 0.4).clamp(0.3, 0.5),
                    }
                    let q = self.quality(idx, &g, 0.0, 0.0, None);
                    if q > best.0 + 0.002 {
                        best = (q, g);
                        better = true;
                    }
                }
            }
            if !better {
                step *= 0.5;
            }
        }
        best
    }

    /// The course over all frames pushed. `None`: no readable display at that place.
    pub fn finish(&self) -> Option<ShotCourse> {
        let n = self.frames();
        if n < 60 {
            return None;
        }
        let g = self.tune();
        let first: Vec<usize> = (0..n.min(4000)).step_by((n.min(4000) / 250).max(1)).collect();
        let lv = Self::levels(&first.iter().map(|i| self.sample(*i, &g, 0.0, 0.0)).collect::<Vec<_>>())?;
        let mut fits: Vec<[f32; STATES]> = Vec::with_capacity(n);
        let mut at = (0.0f32, 0.0f32);
        for a in (0..n).step_by(BLOCK) {
            let b = (a + BLOCK).min(n);
            let idx: Vec<usize> = (a..b).step_by(6).collect();
            let mut best = (f32::MIN, at);
            for ix in -7i32..=7 {
                for iy in -3i32..=3 {
                    let p = (at.0 + ix as f32 * 0.5, at.1 + iy as f32 * 0.5);
                    let q = self.quality(&idx, &g, p.0, p.1, Some(lv)) - 0.005 * (ix * ix) as f32 - 0.0125 * (iy * iy) as f32;
                    if q > best.0 {
                        best = (q, p);
                    }
                }
            }
            if best.0 > HIDDEN - 1.0 {
                at = best.1;
            }
            fits.extend((a..b).map(|i| Self::fit(&self.sample(i, &g, at.0, at.1), lv)));
        }
        let top: Vec<f32> = fits.iter().map(|f| f.iter().copied().fold(f32::MIN, f32::max)).collect();
        let seen = top.iter().filter(|q| **q > HIDDEN).count() as f64 / n as f64;
        // a wall or a poster fits "dark" at best: digits must have been read
        let lit = fits.iter().zip(&top).filter(|(f, q)| **q > HIDDEN && f[0] < **q - 3.0).count();
        if seen < 0.3 || lit * 20 < n {
            return None;
        }
        let states = course(&fits, &top);
        // read at a wrong place digits still appear, but they do not count down
        Some(changes(&self.times, &states, &top, seen)).filter(|c| c.counts() && c.odd() < 0.1)
    }
}

/// The most plausible sequence of states.
fn course(fits: &[[f32; STATES]], top: &[f32]) -> Vec<usize> {
    let mut cost = [[14.0f32; STATES]; STATES];
    for (i, c) in cost.iter_mut().enumerate() {
        c[25] = 5.0; // 24
        c[15] = 5.5; // 14
        c[60] = 7.0; // time-out
        c[61] = 7.0;
        c[0] = 8.0;
        if i == 0 {
            c[1..].iter_mut().for_each(|x| *x = x.min(8.0));
        }
        if i > 1 {
            c[i - 1] = 2.0;
        }
        c[i] = 0.0;
    }
    let mut score = [0.0f32; STATES];
    let mut back: Vec<[u8; STATES]> = Vec::with_capacity(fits.len());
    for (f, q) in fits.iter().zip(top) {
        // somebody in front of it: the frame counts little or nothing
        let trust = ((q - HIDDEN) / 4.0).clamp(0.0, 1.0);
        let (mut next, mut from) = ([f32::MIN; STATES], [0u8; STATES]);
        for (i, c) in cost.iter().enumerate() {
            for j in 0..STATES {
                let s = score[i] - c[j];
                if s > next[j] {
                    (next[j], from[j]) = (s, i as u8);
                }
            }
        }
        let max = next.iter().zip(f).map(|(n, f)| n + (f - q).max(-10.0) * trust).fold(f32::MIN, f32::max);
        for j in 0..STATES {
            score[j] = next[j] + (f[j] - q).max(-10.0) * trust - max;
        }
        back.push(from);
    }
    let mut s = (0..STATES).max_by(|a, b| score[*a].total_cmp(&score[*b])).unwrap_or(0);
    let mut out = vec![0; fits.len()];
    for i in (0..fits.len()).rev() {
        out[i] = s;
        s = back[i][s] as usize;
    }
    out
}

/// States per frame -> changes; hidden for more than two seconds = not known.
fn changes(times: &[f64], states: &[usize], top: &[f32], seen: f64) -> ShotCourse {
    let n = times.len();
    let mut hidden = vec![false; n];
    let mut i = 0;
    while i < n {
        let mut j = i;
        while j < n && top[j] <= HIDDEN {
            j += 1;
        }
        if j > i && times[j.min(n - 1)] - times[i] > 2.0 {
            hidden[i..j].fill(true);
        }
        i = j.max(i + 1);
    }
    let mut c = ShotCourse { changes: Vec::new(), seen, end: times[n - 1] };
    for i in 0..n {
        let value = if hidden[i] { None } else { states[i].checked_sub(1).map(|v| v as u32) };
        if c.changes.last().is_none_or(|l| (l.value, l.hidden) != (value, hidden[i])) {
            c.changes.push(ShotChange { t: times[i], value, hidden: hidden[i] });
        }
    }
    c
}

impl ShotCourse {
    /// Did it count down in seconds, at least a few?
    fn counts(&self) -> bool {
        let one = |w: &&[ShotChange]| matches!((w[0].value, w[1].value), (Some(a), Some(b)) if b + 1 == a) && (0.6..1.5).contains(&(w[1].t - w[0].t));
        self.changes.windows(2).filter(one).count() >= 5
    }

    /// Share of the changes no shot clock makes: neither one less nor a reset.
    pub fn odd(&self) -> f64 {
        let v: Vec<(u32, u32)> = self.changes.windows(2).filter_map(|w| Some((w[0].value?, w[1].value?))).collect();
        let odd = v.iter().filter(|(a, b)| *b + 1 != *a && !matches!(b, 24 | 14 | 60 | 59)).count();
        odd as f64 / v.len().max(1) as f64
    }

    pub fn at(&self, t: f64) -> Option<u32> {
        let k = self.changes.partition_point(|c| c.t <= t);
        self.changes[k.checked_sub(1)?].value.filter(|_| t <= self.end + 0.5)
    }

    /// Time-outs: the display counts a minute (values above 24). Start times.
    pub fn timeouts(&self) -> Vec<f64> {
        let mut out: Vec<f64> = Vec::new();
        for (i, c) in self.changes.iter().enumerate() {
            let long = |c: &ShotChange| c.value.is_some_and(|v| v > 24);
            // really counting, not a display being set by hand
            let counts = self.changes[i..].iter().take(6).filter(|c| long(c)).count() >= 5;
            if long(c) && counts && out.last().is_none_or(|l| c.t - l > 70.0) {
                out.push(c.t);
            }
        }
        out
    }

    /// The course for showing it: while somebody stood in front, the count goes on in between when
    /// the values before and after fit the time that passed (or both are the same). Otherwise that
    /// stretch stays empty.
    pub fn bridged(&self) -> Self {
        let mut out: Vec<ShotChange> = Vec::with_capacity(self.changes.len());
        for (i, c) in self.changes.iter().enumerate() {
            if !c.hidden {
                if out.last().is_none_or(|l| l.value != c.value) {
                    out.push(*c);
                }
                continue;
            }
            let end = self.changes.get(i + 1);
            match (out.last().copied().and_then(|l| Some((l.t, l.value?))), end.and_then(|e| Some((e.t, e.value?)))) {
                (Some((_, a)), Some((_, b))) if a == b => {}
                // one less for every second since the last change, as long as it leads to the value after
                (Some((t0, a)), Some((t1, b))) if b < a && ((t1 - t0) - (a - b) as f64).abs() < 1.6 => {
                    let step = (t1 - t0) / (a - b) as f64;
                    out.extend((1..a - b).map(|k| ShotChange { t: t0 + k as f64 * step, value: Some(a - k), hidden: false }).filter(|x| x.t >= c.t));
                }
                _ => out.push(ShotChange { t: c.t, value: None, hidden: false }),
            }
        }
        Self { changes: out, ..self.clone() }
    }

    /// Every jump to 24 or 14 (time, value): a new attack, a rebound, a foul, a ball out of bounds.
    pub fn resets(&self) -> Vec<(f64, u32)> {
        let mut last = None;
        let mut out = Vec::new();
        for c in self.changes.iter().filter(|c| !c.hidden) {
            if let Some(v @ (24 | 14)) = c.value {
                if last != Some(v) && last != Some(v + 1) {
                    out.push((c.t, v));
                }
            }
            last = c.value;
        }
        out
    }

    /// Moments the 24 (14) seconds ran out. The end of a time-out is none.
    pub fn expired(&self) -> Vec<f64> {
        let to = self.time_out();
        let seen: Vec<usize> = (0..self.changes.len()).filter(|&i| !self.changes[i].hidden).collect();
        seen.windows(2).filter(|w| self.changes[w[0]].value == Some(1) && self.changes[w[1]].value == Some(0) && !to[w[1]]).map(|w| self.changes[w[1]].t).collect()
    }

    /// Per change: does the display count a time-out? From the 60 down to the end, also below 25.
    fn time_out(&self) -> Vec<bool> {
        let (mut minute, mut last) = (false, None::<u32>);
        self.changes
            .iter()
            .map(|c| {
                if !c.hidden {
                    minute = match (last, c.value) {
                        (_, Some(v)) if v > 24 => true,
                        (Some(l), Some(v)) if v < l => minute,
                        _ => false,
                    };
                    last = c.value;
                }
                minute
            })
            .collect()
    }

    /// Value at `t` and whether it belongs to a time-out.
    pub fn shown(&self) -> impl Fn(f64) -> Option<(u32, bool)> + '_ {
        let to = self.time_out();
        move |t| {
            let v = self.at(t)?;
            Some((v, to[self.changes.partition_point(|c| c.t <= t) - 1]))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CFG: ShotCfg = ShotCfg { corners: [[23.0, 20.0], [51.0, 20.0], [48.0, 44.0], [20.0, 44.0]], gap_ratio: 0.4 };

    /// A 90 x 70 picture with `v` on the display, moved by `dx`; `None` = dark.
    fn picture(v: Option<u32>, dx: f32) -> Vec<u8> {
        let r = ShotReader::new(&CFG, [90, 70], 90, 70);
        let g = r.geo;
        let mut p = vec![30u8; 90 * 70 * 3];
        for d in 0..2 {
            let n = match v {
                None => 10,
                Some(v) if d == 0 && v < 10 => 10,
                Some(v) if d == 0 => v as usize / 10,
                Some(v) => v as usize % 10,
            };
            for (k, l) in LINE.iter().enumerate().filter(|(k, _)| SEG[n][*k]) {
                let _ = k;
                for i in 0..=40 {
                    let a = i as f32 / 40.0;
                    let (x, y) = g.point(d, l[0] + a * (l[2] - l[0]), l[1] + a * (l[3] - l[1]));
                    let (x, y) = (x + r.region[0] as f32 + dx, y + r.region[1] as f32);
                    for yy in (y - 1.0).round() as i32..=(y + 1.0).round() as i32 {
                        for xx in (x - 1.0).round() as i32..=(x + 1.0).round() as i32 {
                            if (0..90).contains(&xx) && (0..70).contains(&yy) {
                                p[(yy as usize * 90 + xx as usize) * 3..][..3].copy_from_slice(&[230, 90, 80]);
                            }
                        }
                    }
                }
            }
        }
        p
    }

    fn read(cfg: &ShotCfg, show: impl Fn(f64) -> Vec<u8>, secs: usize) -> Option<ShotCourse> {
        let mut r = ShotReader::new(cfg, [90, 70], 90, 70);
        let [x, y, w, h] = r.region();
        for i in 0..secs * 6 {
            let t = i as f64 / 6.0;
            let p = show(t);
            let crop: Vec<u8> = (y..y + h).flat_map(|yy| p[(yy * 90 + x) * 3..(yy * 90 + x + w) * 3].to_vec()).collect();
            r.push(t, &crop);
        }
        r.finish()
    }

    /// Counts from 24, reset after 15 s, somebody in front from 40 to 42 s, a time-out from 60 s on.
    fn value(t: f64) -> Option<u32> {
        match t {
            t if t < 60.0 => Some(24 - (t % 15.0) as u32),
            // the 60 stands for a while first
            t if t < 72.0 => Some(60),
            t if t < 133.0 => Some(60 - (t - 72.0) as u32),
            t if t < 140.0 => None,
            t => Some(24 - ((t - 140.0) as u32).min(24)),
        }
    }

    #[test]
    fn the_course_is_read_with_a_time_out_and_somebody_in_front() {
        let show = |t: f64| if (40.0..41.5).contains(&t) { vec![120u8; 90 * 70 * 3] } else { picture(value(t), (t / 80.0) as f32) };
        // calibrated two pixels off
        let mut cfg = CFG;
        cfg.corners.iter_mut().for_each(|p| *p = [p[0] + 2.0, p[1] - 1.5]);
        let c = read(&cfg, show, 170).expect("display");
        let wrong: Vec<f64> = (0..169).map(|s| s as f64 + 0.5).filter(|t| !(40.0..41.6).contains(t) && c.at(*t) != value(*t)).collect();
        assert!(wrong.is_empty(), "{wrong:?}");
        let to = c.timeouts();
        assert!(to.len() == 1 && (to[0] - 60.0).abs() < 0.5, "{to:?}");
        let re = c.resets();
        assert!(re.len() == 5 && re.iter().all(|r| r.1 == 24) && (re[1].0 - 15.0).abs() < 0.5, "{re:?}");
        let show = c.shown();
        assert_eq!((show(50.5).map(|s| s.1), show(80.5).map(|s| s.1), show(130.5).map(|s| s.1), show(150.5).map(|s| s.1)), (Some(false), Some(true), Some(true), Some(false)));
        let ex = c.expired();
        assert!(ex.len() == 1 && (ex[0] - 164.0).abs() < 0.5, "{ex:?}");
    }

    #[test]
    fn a_long_cover_is_not_guessed_and_no_display_gives_nothing() {
        let show = |t: f64| if (20.0..26.0).contains(&t) { vec![120u8; 90 * 70 * 3] } else { picture(value(t), 0.0) };
        let c = read(&CFG, show, 58).expect("display");
        assert_eq!((c.at(18.5), c.at(23.0), c.at(28.5)), (Some(21), None, Some(11)));
        assert!(c.changes.iter().any(|c| c.hidden));
        // for the picture the count goes on: 20 before and 13 after fit the time in between
        let b = c.bridged();
        assert_eq!(b.at(23.5).map(|v| v.abs_diff(value(23.5).unwrap()) <= 1), Some(true), "{:?}", b.changes);
        let lost = ShotCourse { changes: vec![ShotChange { t: 0.0, value: Some(9), hidden: false }, ShotChange { t: 1.0, value: None, hidden: true }, ShotChange { t: 5.0, value: Some(23), hidden: false }], seen: 1.0, end: 9.0 };
        assert_eq!((lost.bridged().at(3.0), lost.bridged().at(5.5)), (None, Some(23)));
        assert!(read(&CFG, |_| vec![90u8; 90 * 70 * 3], 30).is_none());
        // digits that never count: a poster, or the wrong place
        assert!(read(&CFG, |_| picture(Some(11), 0.0), 60).is_none());
    }
}
