//! The game clock of a whole video, read from everything the board showed.
//!
//! Cheap LED boards light their digits one after the other: in a single frame often only a part of
//! the clock is lit, sometimes only the score row. A digit is therefore never decided on its own.
//! For every frame and digit position it is measured how much each digit 0–9 explains the picture
//! (or that the position is dark), and the most plausible **course** of the clock over all frames
//! is searched (dynamic programming): it stands still or runs down, and is set anew now and then,
//! most likely to a usual length and after it reached 0:00.
//!
//! What makes it work on digits only a few pixels wide:
//! * the brightness decides the shape (colour is stored at half the resolution),
//! * the dark board is subtracted; a digit must be about as bright as the board's LEDs, so the
//!   glow of a neighbour is not taken for a "1",
//! * the board is followed by its lit digits (it drifts by a few pixels over a game),
//! * the digit layout is fine-tuned on the video itself ([`ClockReader::tune`]): the calibration
//!   only has to be roughly right.

use super::{cells, Config};

/// Frames per second that are kept.
pub const MAX_FPS: f64 = 7.0;
const MASKS: [u8; 10] = [0x3F, 0x06, 0x5B, 0x4F, 0x66, 0x6D, 0x7D, 0x07, 0x7F, 0x6F];
const LINES: [[f32; 4]; 7] = [
    [0.12, 0.0, 0.88, 0.0],
    [1.0, 0.08, 1.0, 0.44],
    [1.0, 0.56, 1.0, 0.92],
    [0.12, 1.0, 0.88, 1.0],
    [0.0, 0.56, 0.0, 0.92],
    [0.0, 0.08, 0.0, 0.44],
    [0.12, 0.5, 0.88, 0.5],
];
/// Seconds per block (drift, LED level).
const BLOCK_S: f64 = 60.0;
/// Seconds of the background estimate.
const DARK_S: f64 = 90.0;
/// Evidence of one second of video counts this much.
const WEIGHT_PER_S: f32 = 1.3;
/// Evidence per frame a tens digit of the minutes needs (clocks above 9:59 are rare).
const LEAD: f32 = 0.6;
/// Evidence the tens of a score need per frame in which its ones are lit.
const TENS: f32 = 4.0;

/// Digit layout in pixels of the kept picture: centre lines of the strokes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    /// Left edge and top of the first digit.
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// From one digit to the next, and the extra gap of the colon.
    pub pitch: f32,
    pub colon: f32,
    /// Leaning right at the top, per pixel of height.
    pub slant: f32,
    /// Blur of the strokes.
    pub sigma: f32,
}

impl Layout {
    fn to_array(self) -> [f32; 8] {
        [self.x, self.y, self.w, self.h, self.pitch, self.colon, self.slant, self.sigma]
    }
    fn from_array(a: &[f32]) -> Self {
        Self { x: a[0], y: a[1], w: a[2], h: a[3], pitch: a[4], colon: a[5], slant: a[6], sigma: a[7] }
    }
    fn sane(&self) -> bool {
        self.w > 1.5 && self.h > 1.3 * self.w && self.h < 4.0 * self.w && self.pitch > 1.1 * self.w && self.pitch < 2.6 * self.w && self.colon > -0.2 * self.w && self.colon < 2.0 * self.w && self.slant.abs() < 0.4 && self.sigma > 0.12 * self.w && self.sigma < 0.5 * self.w
    }
}

/// One digit position: pixels it covers and the ten digits drawn on them (mean-free) with their energy.
struct CellT {
    px: Vec<u32>,
    t: Vec<[f32; 10]>,
    nn: [f32; 10],
}

pub struct ClockReader {
    /// a score (two digits, only goes up) instead of the clock
    score: bool,
    /// movement of the board per minute, taken over from the clock (region pixels)
    drift: Option<Vec<(f32, f32)>>,
    digits: usize,
    layout: Layout,
    /// kept area in region pixels and the reduction for large boards
    area: [usize; 4],
    red: usize,
    rw: usize,
    w: usize,
    h: usize,
    step: f64,
    next_t: f64,
    times: Vec<f64>,
    /// brightness, `w * h` per kept frame
    pix: Vec<u8>,
}

/// The clock second by second.
#[derive(Clone, Debug, Default)]
pub struct ClockCourse {
    pub t0: f64,
    /// Clock value (s) per second of video from `t0`; empty if no clock could be read.
    pub values: Vec<u16>,
    /// How well every second is backed by the picture (0 = only by the course around it).
    pub support: Vec<f32>,
}

impl ClockCourse {
    pub fn at(&self, t: f64) -> Option<u32> {
        let i = (t - self.t0).floor();
        if i < 0.0 { None } else { self.values.get(i as usize).map(|v| *v as u32) }
    }
}

impl ClockReader {
    /// `region` is the part of the `full_w` x `full_h` frame that [`push`](Self::push) receives.
    /// `None` for clocks without three or four digits.
    pub fn new(cfg: &Config, full_w: usize, full_h: usize, region: [usize; 4]) -> Option<Self> {
        let n = cfg.clock.digits;
        if !(3..=4).contains(&n) {
            return None;
        }
        let lines = cells::clock_lines(cfg, full_w, full_h, region);
        // box per digit from its vertical strokes
        let bx = |d: &[[f64; 4]; 7]| {
            let x0 = (d[4][0] + d[5][0] + d[4][2] + d[5][2]) / 4.0;
            let x1 = (d[1][0] + d[2][0] + d[1][2] + d[2][2]) / 4.0;
            let y0 = (d[0][1] + d[0][3]) / 2.0;
            let y1 = (d[3][1] + d[3][3]) / 2.0;
            (x0, y0, x1 - x0, y1 - y0)
        };
        let b: Vec<_> = lines.iter().map(bx).collect();
        let red = ((b[0].3 / 14.0).round() as usize).max(1);
        let r = red as f64;
        let last = b[n - 1];
        // room for the drift, for a layout that is off by most of a digit and for the glow
        let (mx, my) = (4.5 * r + 1.3 * b[0].2 + 3.0, 1.5 * r + 0.35 * b[0].3 + 3.0);
        let x0 = (b[0].0 - mx).max(0.0) as usize;
        let y0 = (b.iter().map(|q| q.1).fold(f64::MAX, f64::min) - my).max(0.0) as usize;
        let x1 = ((last.0 + last.2 + mx).ceil() as usize).min(region[2]);
        let y1 = ((b.iter().map(|q| q.1 + q.3).fold(0.0, f64::max) + my).ceil() as usize).min(region[3]);
        if x1 < x0 + 8 || y1 < y0 + 6 {
            return None;
        }
        let (w, h) = ((x1 - x0) / red, (y1 - y0) / red);
        let pitch = (b[n - 1].0 - b[n - 2].0) / r;
        let layout = Layout {
            x: ((b[0].0 - x0 as f64) / r) as f32,
            y: ((b[0].1 - y0 as f64) / r) as f32,
            w: (b[0].2 / r) as f32,
            h: (b[0].3 / r) as f32,
            pitch: pitch as f32,
            colon: ((b[n - 2].0 - b[n - 3].0) / r - pitch) as f32,
            slant: cfg.clock.slant as f32,
            sigma: (0.28 * b[0].2 / r) as f32,
        };
        Some(Self { score: false, drift: None, digits: n, layout, area: [x0, y0, w * red, h * red], red, rw: region[2], w, h, step: 1.0 / MAX_FPS, next_t: f64::NEG_INFINITY, times: Vec::new(), pix: Vec::new() })
    }

    /// Reader for a score block with two digits. A frame drawn around one digit only, or beside the
    /// digits, is no obstacle: [`tune_score`](Self::tune_score) looks for them around it.
    pub fn new_score(cfg: &Config, f: &super::FieldCfg, full_w: usize, full_h: usize, region: [usize; 4]) -> Option<Self> {
        if f.digits > 2 {
            return None; // scores beyond 99 on three digits: the digit reader handles them
        }
        let [x0, y0, x1, y1] = cells::block(cfg, f, full_w, full_h, region);
        let h = y1 - y0;
        if h < 3.0 {
            return None;
        }
        let red = ((h / 14.0).round() as usize).max(1);
        let r = red as f64;
        let mid = (x0 + x1) / 2.0;
        // two digits are about 1.1 heights wide; twice that to either side, plus the drift
        let half = ((x1 - x0) / 2.0).max(0.6 * h) + 0.9 * h + 4.0 * r;
        let ax0 = (mid - half).max(0.0) as usize;
        let ay0 = (y0 - 0.45 * h - 1.5 * r - 2.0).max(0.0) as usize;
        let ax1 = ((mid + half).ceil() as usize).min(region[2]);
        let ay1 = ((y1 + 0.45 * h + 1.5 * r + 2.0).ceil() as usize).min(region[3]);
        if ax1 < ax0 + 8 || ay1 < ay0 + 6 {
            return None;
        }
        let (w, ht) = ((ax1 - ax0) / red, (ay1 - ay0) / red);
        let dw = 0.42 * h / r;
        let layout = Layout { x: ((mid - ax0 as f64) / r - 1.1 * dw) as f32, y: ((y0 - ay0 as f64) / r) as f32, w: dw as f32, h: (h / r) as f32, pitch: (1.5 * dw) as f32, colon: 0.0, slant: 0.1, sigma: (0.25 * dw) as f32 };
        Some(Self { score: true, drift: None, digits: 2, layout, area: [ax0, ay0, w * red, ht * red], red, rw: region[2], w, h: ht, step: 1.0 / MAX_FPS, next_t: f64::NEG_INFINITY, times: Vec::new(), pix: Vec::new() })
    }

    /// Movement of the board per minute as followed by the clock's digits.
    pub fn board_drift(&self) -> Vec<(f32, f32)> {
        let (img, level) = self.prepare(0..self.times.len());
        self.follow(&self.layout, &img, &level, false, false).1.into_iter().map(|(x, y)| (x * self.red as f32, y * self.red as f32)).collect()
    }

    pub fn set_drift(&mut self, d: Vec<(f32, f32)>) {
        self.drift = (!d.is_empty()).then(|| d.into_iter().map(|(x, y)| (x / self.red as f32, y / self.red as f32)).collect());
    }

    /// Margin (px) the frame region should have around the digit blocks.
    pub fn margin(cfg: &Config, full_w: usize) -> usize {
        let s = full_w as f64 / cfg.frame[0].max(1) as f64;
        let l = cells::clock_lines(cfg, full_w, (cfg.frame[1] as f64 * s) as usize, [0, 0, full_w, 0]);
        let w = l.first().map(|d| (d[1][0] - d[5][0]).abs()).unwrap_or(8.0);
        ((1.5 * w + 10.0) as usize).clamp(8, 80)
    }

    pub fn layout(&self) -> Layout {
        self.layout
    }

    pub fn set_layout(&mut self, l: Layout) {
        self.layout = l;
    }

    pub fn frames(&self) -> usize {
        self.times.len()
    }

    /// One RGB24 frame of the region at video time `t` (more frames than needed are skipped).
    pub fn push(&mut self, t: f64, rgb: &[u8]) {
        if t + 1e-9 < self.next_t {
            return;
        }
        self.next_t = if self.next_t.is_finite() && t - self.next_t < self.step { self.next_t + self.step } else { t + self.step };
        self.times.push(t);
        let [ax, ay, _, _] = self.area;
        let n = (self.red * self.red) as f32;
        for y in 0..self.h {
            for x in 0..self.w {
                let mut s = 0f32;
                for j in 0..self.red {
                    for i in 0..self.red {
                        let o = ((ay + y * self.red + j) * self.rw + ax + x * self.red + i) * 3;
                        // brightness with a little more red (LEDs), still full resolution
                        s += 0.31 * rgb[o] as f32 + 0.62 * rgb[o + 1] as f32 + 0.07 * rgb[o + 2] as f32;
                    }
                }
                self.pix.push((s / n).round().clamp(0.0, 255.0) as u8);
            }
        }
    }

    fn values(&self) -> usize {
        if self.score { 100 } else if self.digits == 4 { 1201 } else { 600 }
    }

    fn cell_templates(&self, l: &Layout, dx: f32, dy: f32) -> Vec<CellT> {
        let n = self.digits;
        let side = 0.35 * l.w;
        (0..n)
            .map(|k| {
                let cx = l.x + dx + k as f32 * l.pitch + if k + 2 >= n { l.colon } else { 0.0 };
                let cy = l.y + dy;
                let (mut px, mut t) = (Vec::new(), Vec::new());
                let vs = side.max(1.8);
                for y in (cy - vs).ceil().max(0.0) as usize..((cy + l.h + vs).floor().max(-1.0) + 1.0).min(self.h as f32) as usize {
                    for x in (cx - side).ceil().max(0.0) as usize..((cx + l.w + side).floor().max(-1.0) + 1.0).min(self.w as f32) as usize {
                        let mut seg = [0f32; 7];
                        for (s, q) in seg.iter_mut().zip(&LINES) {
                            let p = |u: f32, v: f32| (cx + u * l.w + l.slant * l.h * (0.5 - v), cy + v * l.h);
                            let ((ax, ay), (bx, by)) = (p(q[0], q[1]), p(q[2], q[3]));
                            let (vx, vy) = (bx - ax, by - ay);
                            let (fx, fy) = (x as f32 - ax, y as f32 - ay);
                            let u = ((fx * vx + fy * vy) / (vx * vx + vy * vy)).clamp(0.0, 1.0);
                            let d2 = (fx - u * vx).powi(2) + (fy - u * vy).powi(2);
                            *s = (-d2 / (2.0 * l.sigma * l.sigma)).exp();
                        }
                        px.push((y * self.w + x) as u32);
                        t.push(std::array::from_fn(|d| (0..7).filter(|s| MASKS[d] >> s & 1 == 1).map(|s| seg[s]).fold(0.0, f32::max)));
                    }
                }
                let m = t.len().max(1) as f32;
                let mean: [f32; 10] = std::array::from_fn(|d| t.iter().map(|v: &[f32; 10]| v[d]).sum::<f32>() / m);
                t.iter_mut().for_each(|v| (0..10).for_each(|d| v[d] -= mean[d]));
                let nn = std::array::from_fn(|d| t.iter().map(|v| v[d] * v[d]).sum::<f32>().max(1e-3));
                CellT { px, t, nn }
            })
            .collect()
    }

    /// Evidence for every digit at every position in frame `f` (0 = says nothing).
    fn evidence(&self, img: &[f32], cells: &[CellT], level: f32) -> Vec<[f32; 10]> {
        cells
            .iter()
            .map(|c| {
                if c.px.len() < 8 {
                    return [0.0; 10];
                }
                let m = c.px.len() as f32;
                let mean = c.px.iter().map(|&i| img[i as usize]).sum::<f32>() / m;
                let (mut dot, mut tot) = ([0f32; 10], 0f32);
                for (&i, t) in c.px.iter().zip(&c.t) {
                    let v = img[i as usize] - mean;
                    tot += v * v;
                    for d in 0..10 {
                        dot[d] += v * t[d];
                    }
                }
                let gain: [f32; 10] = std::array::from_fn(|d| {
                    let a = dot[d] / c.nn[d];
                    let b = a.clamp(0.55 * level, 1.6 * level);
                    (2.0 * b * a - b * b) * c.nn[d]
                });
                let rest = gain.iter().map(|g| (tot - g).max(0.0)).fold(f32::MAX, f32::min);
                let s2 = 64.0 + rest / m;
                let e: [f32; 10] = std::array::from_fn(|d| gain[d] / (2.0 * s2) - 4.0);
                // one frame counts for so much at most, but the distance between the digits stays
                let over = (e.iter().copied().fold(0.0, f32::max) - 15.0).max(0.0);
                e.map(|v| (v - over).max(0.0))
            })
            .collect()
    }

    /// Frames `idx` without the dark board, and the LED level for each.
    fn prepare(&self, idx: std::ops::Range<usize>) -> (Vec<f32>, Vec<f32>) {
        let (n, px) = (idx.len(), self.w * self.h);
        let mut out = vec![0f32; n * px];
        let fps = self.fps();
        let block = ((DARK_S * fps) as usize).max(20);
        let mut a = 0;
        while a < n {
            let b = (a + block).min(n);
            let (wa, wb) = (idx.start + a, idx.start + b);
            let (wa, wb) = (wa.saturating_sub(block / 2), (wb + block / 2).min(self.times.len()));
            let mut hist = vec![[0u16; 256]; px];
            for f in wa..wb {
                for (h, v) in hist.iter_mut().zip(&self.pix[f * px..(f + 1) * px]) {
                    h[*v as usize] += 1;
                }
            }
            let need = ((wb - wa) as f32 * 0.15) as u32;
            let dark: Vec<f32> = hist
                .iter()
                .map(|h| {
                    let mut c = 0u32;
                    h.iter().position(|k| { c += *k as u32; c > need }).unwrap_or(0) as f32
                })
                .collect();
            for f in a..b {
                let src = &self.pix[(idx.start + f) * px..(idx.start + f + 1) * px];
                for (o, (v, d)) in out[f * px..(f + 1) * px].iter_mut().zip(src.iter().zip(&dark)) {
                    *o = *v as f32 - d;
                }
            }
            a = b;
        }
        // level: the brightest few per cent of the clock row, upper fifth over three minutes
        let l = &self.layout;
        let (y0, y1) = ((l.y.max(0.0)) as usize, ((l.y + l.h).ceil() as usize + 1).min(self.h));
        let k = (((y1 - y0) * self.w) as f32 * 0.03).ceil().max(4.0) as usize;
        let peak: Vec<f32> = (0..n)
            .map(|f| {
                let mut r = out[f * px + y0 * self.w..f * px + y1 * self.w].to_vec();
                let k = k.min(r.len());
                r.select_nth_unstable_by(k - 1, |a, b| b.total_cmp(a));
                r[..k].iter().sum::<f32>() / k as f32
            })
            .collect();
        let bl = ((BLOCK_S * fps) as usize).max(20);
        let mut level = Vec::with_capacity(n);
        for b in 0..n.div_ceil(bl) {
            let mut w = peak[(b * bl).saturating_sub(bl)..((b + 2) * bl).min(n)].to_vec();
            w.sort_by(|a, b| a.total_cmp(b));
            let v = w[((w.len() - 1) as f32 * 0.8) as usize].max(15.0);
            level.extend(std::iter::repeat_n(v, bl.min(n - b * bl)));
        }
        (out, level)
    }

    fn fps(&self) -> f64 {
        let n = self.times.len();
        if n < 2 { MAX_FPS } else { ((n - 1) as f64 / (self.times[n - 1] - self.times[0]).max(1e-3)).min(MAX_FPS * 1.5) }
    }

    /// Evidence per frame with the board followed over blocks of a minute.
    fn followed(&self, l: &Layout, img: &[f32], level: &[f32], coarse: bool) -> Vec<Vec<[f32; 10]>> {
        self.follow(l, img, level, coarse, true).0
    }

    /// Evidence with a known movement of the board; `first` is the frame `img` begins with.
    fn moved(&self, l: &Layout, img: &[f32], level: &[f32], first: usize) -> Vec<Vec<[f32; 10]>> {
        let px = self.w * self.h;
        let bl = ((BLOCK_S * self.fps()) as usize).max(20);
        let none = vec![(0.0, 0.0)];
        let d = self.drift.as_ref().unwrap_or(&none);
        let mut now = usize::MAX;
        let mut tpl = Vec::new();
        (0..level.len())
            .map(|f| {
                let b = ((first + f) / bl).min(d.len() - 1);
                if b != now {
                    now = b;
                    tpl = self.cell_templates(l, d[b].0, d[b].1);
                }
                self.evidence(&img[f * px..(f + 1) * px], &tpl, level[f])
            })
            .collect()
    }

    #[allow(clippy::type_complexity)]
    fn follow(&self, l: &Layout, img: &[f32], level: &[f32], coarse: bool, read: bool) -> (Vec<Vec<[f32; 10]>>, Vec<(f32, f32)>) {
        let (n, px) = (level.len(), self.w * self.h);
        let st = if coarse { 1.0 } else { 0.5 };
        let grid = |r: f32| (0..=(2.0 * r / st).round() as i32).map(move |i| -r + i as f32 * st);
        let shifts: Vec<(f32, f32)> = grid(4.0).flat_map(|x| grid(if coarse { 1.0 } else { 1.5 }).map(move |y| (x, y))).collect();
        let bl = ((BLOCK_S * self.fps()) as usize).max(20);
        let nb = n.div_ceil(bl);
        let tpl: Vec<Vec<CellT>> = shifts.iter().map(|s| self.cell_templates(l, s.0, s.1)).collect();
        let skip = usize::from(self.digits == 4);
        // how much the lit half of the frames is explained at every shift; a few frames are enough
        let threads = std::thread::available_parallelism().map(|t| t.get()).unwrap_or(4).min(8);
        let score: Vec<Vec<f32>> = par(threads, nb, |b| {
            let fr: Vec<usize> = (b * bl..((b + 1) * bl).min(n)).step_by(if coarse { 1 } else { 2 }).collect();
            tpl.iter()
                .map(|t| {
                    let mut s: Vec<f32> = fr.iter().map(|&f| self.evidence(&img[f * px..(f + 1) * px], t, level[f]).iter().skip(skip).map(|c| c.iter().copied().fold(0.0, f32::max)).sum()).collect();
                    s.sort_by(|a, b| b.total_cmp(a));
                    let k = (s.len() / 2).max(1);
                    s[..k].iter().sum::<f32>() / k as f32
                })
                .collect()
        });
        // the smoothest good way through the shifts
        let m = shifts.len();
        let mut d = score[0].clone();
        let mut back = Vec::new();
        for sc in &score[1..] {
            let mut nd = vec![0f32; m];
            let mut bk = vec![0usize; m];
            for j in 0..m {
                let (bv, bi) = (0..m).map(|i| (d[i] - (shifts[i].0 - shifts[j].0).powi(2) - (shifts[i].1 - shifts[j].1).powi(2), i)).fold((f32::MIN, 0), |a, c| if c.0 > a.0 { c } else { a });
                nd[j] = bv + sc[j];
                bk[j] = bi;
            }
            d = nd;
            back.push(bk);
        }
        let mut at = (0..m).max_by(|a, b| d[*a].total_cmp(&d[*b])).unwrap_or(0);
        let mut way = vec![at; nb];
        for b in (0..nb.saturating_sub(1)).rev() {
            at = back[b][at];
            way[b] = at;
        }
        let path = way.iter().map(|w| shifts[*w]).collect();
        if !read {
            return (Vec::new(), path);
        }
        (par(threads, nb, |b| (b * bl..((b + 1) * bl).min(n)).map(|f| self.evidence(&img[f * px..(f + 1) * px], &tpl[way[b]], level[f])).collect::<Vec<_>>()).into_iter().flatten().collect(), path)
    }

    /// Evidence per second of video and clock value.
    fn per_second(&self, ev: &[Vec<[f32; 10]>], times: &[f64], t0: f64) -> Vec<Vec<f32>> {
        let nv = self.values();
        let secs = ((times.last().copied().unwrap_or(t0) - t0).max(0.0)) as usize + 1;
        let w = WEIGHT_PER_S / self.fps() as f32;
        let mut a = vec![vec![0f32; nv]; secs];
        let k = self.digits;
        if self.score {
            for (e, t) in ev.iter().zip(times) {
                let row = &mut a[((t - t0).max(0.0) as usize).min(secs - 1)];
                // while the ones are lit, tens that belong to the score show up too, sooner or later;
                // if they never do, the place is dark and what is seen there is only a glow
                let due = if e[1].iter().any(|x| *x > 5.0) { TENS } else { 0.0 };
                for (v, o) in row.iter_mut().enumerate() {
                    let tens = if v < 10 { 0.0 } else { e[0][v / 10] - due };
                    *o += (e[1][v % 10] + tens) * w;
                }
            }
            return a;
        }
        for (e, t) in ev.iter().zip(times) {
            let row = &mut a[((t - t0).max(0.0) as usize).min(secs - 1)];
            for (v, o) in row.iter_mut().enumerate() {
                let (m, s) = (v / 60, v % 60);
                let mut g = e[k - 1][s % 10] + e[k - 2][s / 10] + e[k - 3][m % 10];
                if k == 4 && m >= 10 {
                    g += e[0][m / 10] - LEAD;
                }
                *o += g * w;
            }
        }
        // long clocks are rare: periods last ten minutes, half time up to fifteen
        for row in a.iter_mut() {
            for (v, o) in row.iter_mut().enumerate().skip(601) {
                *o -= if v > 900 { 0.8 } else { 0.15 };
            }
        }
        a
    }

    /// Find the digit layout that makes the most sense of the video, starting from the calibration.
    /// Returns the score before and after (evidence per second that fits a running clock).
    pub fn tune(&mut self) -> (f32, f32) {
        let n = self.times.len();
        let fps = self.fps();
        let len = ((50.0 * fps) as usize).min(n);
        if len < 60 {
            return (0.0, 0.0);
        }
        // stretches spread over the video
        let parts = (n / len).clamp(1, 8);
        let cuts: Vec<usize> = (0..parts).map(|i| ((i as f64 + 0.5) / parts as f64 * n as f64) as usize).map(|c| c.saturating_sub(len / 2).min(n - len)).collect();
        let data: Vec<(Vec<f32>, Vec<f32>, usize)> = cuts.iter().map(|&c| { let (i, l) = self.prepare(c..c + len); (i, l, c) }).collect();
        let rate = |l: &Layout, coarse: bool| -> f32 {
            if !l.sane() {
                return -1.0;
            }
            let threads = std::thread::available_parallelism().map(|t| t.get()).unwrap_or(4).min(8);
            let mut s: Vec<f32> = par(threads, data.len(), |i| {
                    let (img, level, c) = &data[i];
                    let ev = self.followed(l, img, level, coarse);
                    let tm = &self.times[*c..*c + len];
                    let a = self.per_second(&ev, tm, tm[0]);
                    course(&a, false).1 / a.len() as f32
                });
            // stretches with a hidden or dark clock say nothing about the layout
            s.sort_by(|a, b| b.total_cmp(a));
            let k = (s.len() * 3).div_ceil(4);
            s[..k].iter().sum::<f32>() / k as f32
        };
        let score = |l: &Layout| rate(l, true);
        let start = self.layout;
        let before = score(&start);
        // the drawn frame may include a dot or a gap: other divisions of the same width, right-aligned or not
        let nd = self.digits as f32;
        let full = start.pitch * (nd - 1.0) + start.colon + start.w;
        let mut first: Vec<(f32, Layout)> = vec![(before, start)];
        for right in [0.0f32, 0.12, 0.24] {
            for left in [0.0f32, 0.12] {
                for colon in [0.0f32, 0.45, 0.9, 1.3] {
                    for gap in [0.35f32, 0.6, 0.85] {
                        let fw = full * (1.0 - right - left);
                        let w = fw / (nd + (nd - 1.0) * gap + colon);
                        let l = Layout { x: start.x + full * left, y: start.y, w, h: start.h, pitch: w * (1.0 + gap), colon: colon * w, slant: if start.slant == 0.0 { 0.1 } else { start.slant }, sigma: 0.28 * w };
                        first.push((score(&l), l));
                    }
                }
            }
        }
        first.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut best = first[0];
        for (_, l) in first.iter().take(5) {
            let step = [0.25 * l.w, 0.12 * l.h, 0.15 * l.w, 0.1 * l.h, 0.1 * l.w, 0.25 * l.w, 0.06, 0.05 * l.w];
            let r = simplex(l.to_array(), step, 110, |a| score(&Layout::from_array(a)));
            if r.0 > best.0 {
                best = (r.0, Layout::from_array(&r.1));
            }
        }
        // the last bit with the board followed to half a pixel
        let l = best.1;
        let step = [0.12 * l.w, 0.06 * l.h, 0.1 * l.w, 0.06 * l.h, 0.06 * l.w, 0.15 * l.w, 0.04, 0.05 * l.w];
        let r = simplex(l.to_array(), step, 70, |a| rate(&Layout::from_array(a), false));
        self.layout = Layout::from_array(&r.1);
        (before, r.0)
    }

    /// Find the two digits of a score around the drawn frame; `clock`: the tuned layout of the
    /// clock and its reduction (the digits of a board are usually alike).
    pub fn tune_score(&mut self, clock: Option<Layout>) -> f32 {
        let n = self.times.len();
        let len = ((25.0 * self.fps()) as usize).min(n);
        if len < 40 {
            return 0.0;
        }
        let parts = (n / len).clamp(1, 16);
        let data: Vec<(Vec<f32>, Vec<f32>, usize)> = (0..parts)
            .map(|i| ((i as f64 + 0.5) / parts as f64 * n as f64) as usize)
            .map(|c| c.saturating_sub(len / 2).min(n - len))
            .map(|c| { let (i, l) = self.prepare(c..c + len); (i, l, c) })
            .collect();
        let threads = std::thread::available_parallelism().map(|t| t.get()).unwrap_or(4).min(8);
        let score = |l: &Layout| -> f32 {
            if !l.sane() || l.x < -l.w || l.x + l.pitch > self.w as f32 || l.y < -1.0 || l.y + 0.8 * l.h > self.h as f32 {
                return -1.0;
            }
            let mut s: Vec<f32> = par(threads, data.len(), |i| {
                let (img, level, c) = &data[i];
                let a = self.per_second(&self.moved(l, img, level, *c), &self.times[*c..*c + len], self.times[*c]);
                rising(&a, 1).1 / a.len() as f32
            });
            s.sort_by(|a, b| b.total_cmp(a));
            let k = (s.len() * 3).div_ceil(4);
            s[..k].iter().sum::<f32>() / k as f32
        };
        let base = self.layout;
        let mut sizes = vec![(base.w, base.h, base.pitch, base.slant, base.sigma)];
        if let Some(c) = clock.filter(|c| c.h > 0.6 * base.h && c.h < 1.6 * base.h) {
            sizes.insert(0, (c.w, c.h, c.pitch, c.slant, c.sigma));
        }
        let mut first: Vec<(f32, Layout)> = Vec::new();
        for (w, h, pitch, slant, sigma) in sizes {
            let mut y = 0.0f32;
            while y + 0.85 * h < self.h as f32 {
                let mut x = 0.0f32;
                while x + pitch + 0.8 * w < self.w as f32 {
                    let l = Layout { x, y, w, h, pitch, colon: 0.0, slant, sigma };
                    first.push((score(&l), l));
                    x += 0.35 * w;
                }
                y += 0.12 * h;
            }
        }
        first.sort_by(|a, b| b.0.total_cmp(&a.0));
        let Some(mut best) = first.first().copied() else { return 0.0 };
        for (_, l) in first.iter().take(4) {
            let step = [0.2 * l.w, 0.08 * l.h, 0.12 * l.w, 0.08 * l.h, 0.12 * l.w, 0.0, 0.05, 0.05 * l.w];
            let r = simplex(l.to_array(), step, 110, |a| score(&Layout::from_array(a)));
            if r.0 > best.0 {
                best = (r.0, Layout::from_array(&r.1));
            }
        }
        self.layout = best.1;
        best.0
    }

    /// The course of a score over everything pushed: it only goes up, by one to three points at a time.
    pub fn finish_score(&self) -> ClockCourse {
        let n = self.times.len();
        if n < 20 {
            return ClockCourse::default();
        }
        let (img, level) = self.prepare(0..n);
        let t0 = self.times[0];
        let a = self.per_second(&self.moved(&self.layout, &img, &level, 0), &self.times, t0);
        let (mut values, _) = rising(&a, 0);
        undo_dips(&mut values);
        let support: Vec<f32> = a.iter().zip(&values).map(|(r, v)| r[*v as usize]).collect();
        if support.iter().filter(|s| **s > 3.0).count() * 10 < support.len() {
            return ClockCourse::default();
        }
        ClockCourse { t0, values, support }
    }

    /// The course of the clock over everything pushed.
    pub fn finish(&self) -> ClockCourse {
        let n = self.times.len();
        if n < 20 {
            return ClockCourse::default();
        }
        let (img, level) = self.prepare(0..n);
        let ev = self.followed(&self.layout, &img, &level, false);
        let t0 = self.times[0];
        let a = self.per_second(&ev, &self.times, t0);
        let (values, _) = course(&a, true);
        let support: Vec<f32> = a.iter().zip(&values).map(|(r, v)| r[*v as usize]).collect();
        // a board that never showed a clock: no course at all
        if support.iter().filter(|s| **s > 3.0).count() * 10 < support.len() {
            return ClockCourse::default();
        }
        ClockCourse { t0, values, support }
    }
}

/// Most plausible course through the evidence: stand still, run down, or be set. Returns it with its score.
fn course(a: &[Vec<f32>], resets: bool) -> (Vec<u16>, f32) {
    let (n, m) = (a.len(), a.first().map(|r| r.len()).unwrap_or(0));
    if n == 0 || m == 0 {
        return (Vec::new(), 0.0);
    }
    const ANY: f32 = 70.0;
    let mut cost = vec![ANY; m];
    // usual lengths: period, half time, breaks, time-outs
    for (s, c) in [(1200usize, 40.0f32), (900, 24.0), (720, 34.0), (600, 20.0), (480, 34.0), (300, 30.0), (120, 26.0), (60, 24.0)] {
        if s < m {
            cost[s] = c;
            cost[s - 1] = cost[s - 1].min(c + 2.0);
        }
    }
    let mut d = a[0].clone();
    let mut back: Vec<Vec<u16>> = Vec::with_capacity(n);
    for row in &a[1..] {
        let (g, ga) = d.iter().enumerate().fold((f32::MIN, 0), |b, (i, v)| if *v > b.0 { (*v, i) } else { b });
        let (z, za) = if d[0] >= d[1] { (d[0], 0) } else { (d[1], 1) };
        let mut nd = vec![0f32; m];
        let mut bk = vec![0u16; m];
        for v in 0..m {
            let mut b = (d[v], v);
            for (k, c) in [(1usize, 0.1f32), (2, 3.0)] {
                if v + k < m && d[v + k] - c > b.0 {
                    b = (d[v + k] - c, v + k);
                }
            }
            if resets {
                if g - cost[v] > b.0 {
                    b = (g - cost[v], ga);
                }
                // set anew after it ran out: much more likely
                let c = if cost[v] < ANY { 0.4 * cost[v] } else { ANY };
                if z - c > b.0 {
                    b = (z - c, za);
                }
            }
            nd[v] = b.0 + row[v];
            bk[v] = b.1 as u16;
        }
        d = nd;
        back.push(bk);
    }
    let (s, mut at) = d.iter().enumerate().fold((f32::MIN, 0), |b, (i, v)| if *v > b.0 { (*v, i) } else { b });
    let mut out = vec![at as u16; n];
    for i in (1..n).rev() {
        at = back[i - 1][at] as usize;
        out[i - 1] = at as u16;
    }
    (out, s)
}

/// A score that falls and later stands at the old value again never fell (somebody stood in front
/// of the board).
fn undo_dips(v: &mut [u16]) {
    let mut i = 1;
    while i < v.len() {
        if v[i] < v[i - 1] {
            let old = v[i - 1];
            if let Some(j) = (i..v.len()).find(|&j| v[j] >= old).filter(|&j| v[j] <= old + 3) {
                v[i..j].iter_mut().for_each(|x| *x = old);
                i = j;
            }
        }
        i += 1;
    }
}

/// The whole board of a video.
#[derive(Clone, Debug, Default)]
pub struct BoardCourse {
    pub clock: ClockCourse,
    pub left: ClockCourse,
    pub right: ClockCourse,
    pub shot: Option<super::shot::ShotCourse>,
}

/// Most plausible course of a score. `free` = 1: a short stretch, only the start is open.
fn rising(a: &[Vec<f32>], free: u8) -> (Vec<u16>, f32) {
    let (n, m) = (a.len(), a.first().map(|r| r.len()).unwrap_or(0));
    if n == 0 || m == 0 {
        return (Vec::new(), 0.0);
    }
    // one, two, three points; more at once (hidden for a while) and corrections downwards
    const UP: [f32; 4] = [0.0, 9.0, 8.0, 9.5];
    const JUMP: f32 = 22.0;
    const DOWN: f32 = 90.0;
    let mut d: Vec<f32> = a[0].iter().enumerate().map(|(v, e)| e - if free == 1 { 0.0 } else { (v as f32 * 0.5).min(20.0) }).collect();
    let mut back: Vec<Vec<u16>> = Vec::with_capacity(n);
    for row in &a[1..] {
        // best predecessor above v
        let mut above = vec![(f32::MIN, 0usize); m + 1];
        for v in (0..m).rev() {
            above[v] = if d[v] > above[v + 1].0 { (d[v], v) } else { above[v + 1] };
        }
        let mut below = (f32::MIN, 0usize);
        let mut nd = vec![0f32; m];
        let mut bk = vec![0u16; m];
        for v in 0..m {
            let mut b = (d[v], v);
            for k in 1..=3usize.min(v) {
                if d[v - k] - UP[k] > b.0 {
                    b = (d[v - k] - UP[k], v - k);
                }
            }
            if v >= 4 && d[v - 4] > below.0 {
                below = (d[v - 4], v - 4);
            }
            if below.0 - JUMP > b.0 {
                b = (below.0 - JUMP, below.1);
            }
            if above[v + 1].0 - DOWN > b.0 {
                b = (above[v + 1].0 - DOWN, above[v + 1].1);
            }
            nd[v] = b.0 + row[v];
            bk[v] = b.1 as u16;
        }
        d = nd;
        back.push(bk);
    }
    let (s, mut at) = d.iter().enumerate().fold((f32::MIN, 0), |b, (i, v)| if *v > b.0 { (*v, i) } else { b });
    let mut out = vec![at as u16; n];
    for i in (1..n).rev() {
        at = back[i - 1][at] as usize;
        out[i - 1] = at as u16;
    }
    (out, s)
}

fn par<T: Send>(threads: usize, n: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    if n < 2 || threads < 2 {
        return (0..n).map(f).collect();
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut all: Vec<(usize, T)> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..threads.min(n))
            .map(|_| {
                s.spawn(|| {
                    let mut v = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if i >= n {
                            return v;
                        }
                        v.push((i, f(i)));
                    }
                })
            })
            .collect();
        hs.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    });
    all.sort_by_key(|x| x.0);
    all.into_iter().map(|x| x.1).collect()
}

/// Nelder–Mead, maximising.
fn simplex(x0: [f32; 8], step: [f32; 8], iters: usize, f: impl Fn(&[f32]) -> f32) -> (f32, [f32; 8]) {
    let mut s: Vec<(f32, [f32; 8])> = vec![(f(&x0), x0)];
    for i in 0..8 {
        let mut x = x0;
        x[i] += step[i];
        s.push((f(&x), x));
    }
    for _ in 0..iters {
        s.sort_by(|a, b| b.0.total_cmp(&a.0));
        let c: [f32; 8] = std::array::from_fn(|i| s[..8].iter().map(|p| p.1[i]).sum::<f32>() / 8.0);
        let at = |k: f32| -> (f32, [f32; 8]) {
            let x: [f32; 8] = std::array::from_fn(|i| c[i] + k * (c[i] - s[8].1[i]));
            (f(&x), x)
        };
        let r = at(1.0);
        if r.0 > s[0].0 {
            let e = at(2.0);
            s[8] = if e.0 > r.0 { e } else { r };
        } else if r.0 > s[7].0 {
            s[8] = r;
        } else {
            let q = if r.0 > s[8].0 { at(0.5) } else { at(-0.5) };
            if q.0 > s[8].0.max(r.0) {
                s[8] = q;
            } else {
                let b = s[0].1;
                for p in s.iter_mut().skip(1) {
                    let x: [f32; 8] = std::array::from_fn(|i| b[i] + 0.5 * (p.1[i] - b[i]));
                    *p = (f(&x), x);
                }
            }
        }
    }
    s.sort_by(|a, b| b.0.total_cmp(&a.0));
    s[0]
}

#[cfg(test)]
mod score_tests {
    use super::*;

    #[test]
    fn a_short_dip_of_the_score_is_undone_a_correction_stays() {
        let mut v = vec![20, 20, 14, 14, 20, 22, 22];
        undo_dips(&mut v);
        assert_eq!(v, [20, 20, 20, 20, 20, 22, 22]);
        let mut v = vec![20, 20, 18, 18, 18];
        undo_dips(&mut v);
        assert_eq!(v, [20, 20, 18, 18, 18]);
    }

    /// Evidence per second for scores 0..=99: `truth` is seen clearly except where `noise` says otherwise.
    #[test]
    fn a_score_rises_in_steps_through_misread_seconds() {
        let truth = |i: usize| if i < 40 { 7 } else if i < 80 { 9 } else { 12 };
        let a: Vec<Vec<f32>> = (0..120)
            .map(|i| {
                let shown = if i % 11 == 5 { 47 } else { truth(i) };
                (0..100).map(|s| if s == shown { 0.0 } else { -4.0 }).collect()
            })
            .collect();
        let (v, _) = rising(&a, 2);
        assert_eq!((v[20], v[60], v[110]), (7, 9, 12), "{v:?}");
        assert!(v.windows(2).all(|w| w[1] >= w[0]));
    }
}
