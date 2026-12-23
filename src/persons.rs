//! Who is who, from three things at once (video only):
//!
//! * **who can be on the court** – the line-ups between two stops of the clock ([`crate::lineups`]),
//! * **what a player looks like** – number, hair, sleeves, shoes, learnt from this game ([`crate::net`]),
//! * **where he can have got to** – between two pictures nobody jumps across the court.
//!
//! The slots of the live tracker change persons unnoticed in a scramble. Here [`tracklets`] first
//! follows boxes in the picture only as long as there is no doubt. [`solve`] then deals out the
//! players over all of these short pieces together (Gibbs sampling: one player is at one place at a
//! time and his pieces have to be within reach of each other). [`fill`] closes the gaps from the
//! position before and after. What stays doubtful gets no number.

use crate::net::Rng;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// A person found in one analysed frame.
#[derive(Clone, Copy, Debug)]
pub struct Spot {
    /// Number of the analysed frame.
    pub frame: u32,
    /// Box in shares of the picture (middle, width, height).
    pub cx: f32,
    pub cy: f32,
    pub w: f32,
    pub h: f32,
    /// Feet on the court (m).
    pub x: f32,
    pub y: f32,
    pub color: Option<[u8; 3]>,
    /// The detector says referee.
    pub referee: bool,
}

fn overlap(a: &Spot, b: &Spot, shift: (f32, f32)) -> f32 {
    let (ax, ay) = (a.cx + shift.0, a.cy + shift.1);
    let x = (ax + a.w / 2.0).min(b.cx + b.w / 2.0) - (ax - a.w / 2.0).max(b.cx - b.w / 2.0);
    let y = (ay + a.h / 2.0).min(b.cy + b.h / 2.0) - (ay - a.h / 2.0).max(b.cy - b.h / 2.0);
    let s = x.max(0.0) * y.max(0.0);
    s / (a.w * a.h + b.w * b.h - s).max(1e-9)
}

/// Follow boxes from frame to frame while it is beyond doubt who is who: the best overlap both ways,
/// clearly ahead of the second best, nobody in front. `spots` sorted by frame; returns their indices.
pub fn tracklets(spots: &[Spot]) -> Vec<Vec<usize>> {
    const LEAST: f32 = 0.3;
    const SECOND: f32 = 0.7;
    const CROWD: f32 = 0.6;
    let n = spots.len();
    let mut frames: Vec<(usize, usize)> = Vec::new();
    let mut a = 0;
    while a < n {
        let b = a + spots[a..].partition_point(|s| s.frame == spots[a].frame);
        frames.push((a, b));
        a = b;
    }
    let mut crowd = vec![0f32; n];
    for &(a, b) in &frames {
        for i in a..b {
            crowd[i] = (a..b).filter(|j| *j != i).map(|j| overlap(&spots[i], &spots[j], (0.0, 0.0))).fold(0.0, f32::max);
        }
    }
    let (mut next, mut prev, mut speed) = (vec![usize::MAX; n], vec![usize::MAX; n], vec![(0f32, 0f32); n]);
    // the best of a row or column and the second best
    let two = |v: &mut dyn Iterator<Item = f32>| v.enumerate().fold((usize::MAX, 0f32, 0f32), |m, (i, x)| if m.0 == usize::MAX || x > m.1 { (i, x, if m.0 == usize::MAX { 0.0 } else { m.1 }) } else { (m.0, m.1, m.2.max(x)) });
    for w in frames.windows(2) {
        let ((a, b), (c, d)) = (w[0], w[1]);
        if spots[c].frame != spots[a].frame + 1 {
            continue;
        }
        let o: Vec<Vec<f32>> = (a..b).map(|i| (c..d).map(|j| overlap(&spots[i], &spots[j], speed[i])).collect()).collect();
        let cols: Vec<_> = (0..d - c).map(|j| two(&mut o.iter().map(|r| r[j]))).collect();
        for (i, row) in o.iter().enumerate() {
            let (j, best, second) = two(&mut row.iter().copied());
            if j == usize::MAX || best < LEAST || cols[j].0 != i || second.max(cols[j].2) > SECOND * best || crowd[a + i].max(crowd[c + j]) > CROWD {
                continue;
            }
            let (i, j) = (a + i, c + j);
            next[i] = j;
            prev[j] = i;
            let old = if prev[i] == usize::MAX { (0.0, 0.0) } else { speed[i] };
            speed[j] = (0.6 * (spots[j].cx - spots[i].cx) + 0.4 * old.0, 0.6 * (spots[j].cy - spots[i].cy) + 0.4 * old.1);
        }
    }
    (0..n)
        .filter(|i| prev[*i] == usize::MAX)
        .map(|i| {
            let mut t = vec![i];
            while next[t[t.len() - 1]] != usize::MAX {
                t.push(next[t[t.len() - 1]]);
            }
            t
        })
        .collect()
}

/// A tracklet for [`solve`].
#[derive(Clone, Debug)]
pub struct Piece {
    pub t0: f64,
    pub t1: f64,
    /// Place on the court at its beginning and end (m).
    pub from: (f32, f32),
    pub to: (f32, f32),
    /// Cost of being nobody (0) or player `k` (1..): minus the evidence.
    pub cost: Vec<f32>,
}

/// Median place over the first or last four spots.
pub fn end_of(spots: &[Spot], t: &[usize], last: bool) -> (f32, f32) {
    let k = if last { &t[t.len().saturating_sub(4)..] } else { &t[..t.len().min(4)] };
    let mid = |f: &dyn Fn(&Spot) -> f32| median(k.iter().map(|i| f(&spots[*i])).collect());
    (mid(&|s| s.x), mid(&|s| s.y))
}

pub fn median(mut v: Vec<f32>) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    let n = v.len();
    if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 }
}

/// Cost of the way from one piece of a player to his next.
fn way(a: &Piece, b: &Piece) -> f32 {
    let dt = (b.t0 - a.t1).max(0.17) as f32;
    if dt > 40.0 {
        return 0.0;
    }
    let d = ((b.from.0 - a.to.0).powi(2) + (b.from.1 - a.to.1).powi(2)).sqrt();
    let s = (0.45 + 1.5 * dt.powf(0.85)).min(6.0);
    0.3 * (0.5 * d * d / (s * s) + 2.0 * (s / 6.0).ln()).min(12.0)
}

struct Chain<'a> {
    p: &'a [Piece],
    beside: &'a [Vec<(u32, f32)>],
    who: Vec<usize>,
    of: Vec<BTreeSet<usize>>,
}

const OPEN: usize = usize::MAX;

impl Chain<'_> {
    /// Cost of piece `i` for player `k`, given all others.
    fn cost(&self, i: usize, k: usize) -> f32 {
        let mut e = self.p[i].cost[k];
        if k == 0 {
            return e;
        }
        for (j, sec) in &self.beside[i] {
            if self.who[*j as usize] == k {
                e += (4.0 + 4.0 * sec).min(40.0);
            }
        }
        let a = self.of[k].range(..i).next_back();
        let b = self.of[k].range(i + 1..).next();
        e += a.map_or(0.0, |a| way(&self.p[*a], &self.p[i])) + b.map_or(0.0, |b| way(&self.p[i], &self.p[*b]));
        if let (Some(a), Some(b)) = (a, b) {
            e -= way(&self.p[*a], &self.p[*b]);
        }
        e
    }
    fn put(&mut self, i: usize, k: usize) {
        self.who[i] = k;
        if k > 0 {
            self.of[k].insert(i);
        }
    }
    /// Take the piece away; returns what it cost.
    fn take(&mut self, i: usize) -> f32 {
        let k = self.who[i];
        if k > 0 {
            self.of[k].remove(&i);
        }
        self.who[i] = OPEN;
        self.cost(i, k)
    }
}

/// How probable each player (1..; 0 = nobody) is for every piece. `pieces` sorted by `t0`.
/// Independent chains run on their own threads and are averaged.
pub fn solve(pieces: &[Piece], chains: usize, sweeps: usize) -> Vec<Vec<f32>> {
    let n = pieces.len();
    let states = pieces.first().map_or(0, |p| p.cost.len());
    if states < 2 {
        return vec![vec![1.0; states]; n];
    }
    // pieces at the same time, with the seconds they share
    let mut beside: Vec<Vec<(u32, f32)>> = vec![Vec::new(); n];
    for i in 0..n {
        for j in i + 1..n {
            if pieces[j].t0 > pieces[i].t1 {
                break;
            }
            let sec = (pieces[i].t1.min(pieces[j].t1) - pieces[j].t0) as f32;
            beside[i].push((j as u32, sec));
            beside[j].push((i as u32, sec));
        }
    }
    let one = |seed: u64| -> Vec<Vec<f32>> {
        let mut r = Rng::new(seed);
        let mut c = Chain { p: pieces, beside: &beside, who: vec![OPEN; n], of: vec![BTreeSet::new(); states] };
        (0..n).for_each(|i| c.put(i, r.below(states)));
        let mut sum = vec![vec![0f32; states]; n];
        let mut w = vec![0f32; states];
        for s in 0..sweeps {
            // cooling, then counting
            let part = s as f32 / sweeps as f32;
            let heat = if part < 0.6 { 6.0 * (1.0f32 / 6.0).powf(part / 0.6) } else { 1.0 };
            for i in 0..n {
                c.take(i);
                (0..states).for_each(|k| w[k] = c.cost(i, k));
                let low = w.iter().copied().fold(f32::MAX, f32::min);
                w.iter_mut().for_each(|v| *v = (-(*v - low) / heat).exp());
                let all: f32 = w.iter().sum();
                if part >= 0.7 {
                    sum[i].iter_mut().zip(&w).for_each(|(a, b)| *a += b / all);
                }
                let mut u = r.unit() as f32 * all;
                let k = w.iter().position(|v| { u -= v; u <= 0.0 }).unwrap_or(states - 1);
                c.put(i, k);
            }
            // two players exchanged for a while
            for _ in 0..n {
                let b = r.below(n);
                let (k1, k2) = (c.who[b], r.below(states));
                if k1 == k2 {
                    continue;
                }
                let until = pieces[b].t0 + r.unit().powi(3) * 400.0;
                let g: Vec<usize> = (b..n).take_while(|e| pieces[*e].t0 <= until).filter(|e| c.who[*e] == k1 || c.who[*e] == k2).collect();
                let old: Vec<usize> = g.iter().map(|e| c.who[*e]).collect();
                let mut e = 0.0;
                g.iter().for_each(|x| e -= c.take(*x));
                for (x, o) in g.iter().zip(&old) {
                    let k = if *o == k1 { k2 } else { k1 };
                    e += c.cost(*x, k);
                    c.put(*x, k);
                }
                if e > 0.0 && r.unit() as f32 >= (-e / heat).exp() {
                    g.iter().for_each(|x| { c.take(*x); });
                    g.iter().zip(&old).for_each(|(x, o)| c.put(*x, *o));
                }
            }
        }
        sum
    };
    let all: Vec<Vec<Vec<f32>>> = std::thread::scope(|s| {
        let one = &one;
        let j: Vec<_> = (0..chains.max(1)).map(|q| s.spawn(move || one(q as u64 + 1))).collect();
        j.into_iter().filter_map(|j| j.join().ok()).collect()
    });
    (0..n)
        .map(|i| {
            let v: Vec<f32> = (0..states).map(|k| all.iter().map(|m| m[i][k]).sum()).collect();
            let s = v.iter().sum::<f32>().max(1e-9);
            v.into_iter().map(|x| x / s).collect()
        })
        .collect()
}

/// Where a player was: per frame the spot, and whether it is one of his own pieces (not filled in).
pub type Trail = BTreeMap<u32, (usize, bool)>;

/// Close the gaps between a player's pieces with spots nobody has yet, by where he has to be and
/// what the picture looks like. `on(frame)`: who is on the court; `like(spot, player)`: probability
/// from the picture, `None` where it was not looked at. `used` is updated.
pub fn fill<'a>(spots: &[Spot], rate: f64, trails: &mut BTreeMap<usize, Trail>, used: &mut [bool], on: &dyn Fn(u32) -> Option<&'a [usize]>, like: &dyn Fn(usize, usize) -> Option<f32>, size: (f32, f32)) -> usize {
    const WORST: f64 = 4.0;
    let fixed: HashMap<usize, Vec<(u32, f32, f32)>> = trails.iter().map(|(k, t)| (*k, t.iter().map(|(f, s)| (*f, spots[s.0].x, spots[s.0].y)).collect())).collect();
    let mut filled = 0;
    let mut a = 0;
    while a < spots.len() {
        let z = spots[a].frame;
        let b = a + spots[a..].partition_point(|s| s.frame == z);
        let free: Vec<usize> = (a..b).filter(|j| !used[*j] && !spots[*j].referee && spots[*j].x > -0.4 && spots[*j].x < size.0 + 0.4 && spots[*j].y > -0.1 && spots[*j].y < size.1 + 0.5).collect();
        a = b;
        let Some(on) = on(z) else { continue };
        let who: Vec<usize> = on.iter().copied().filter(|k| trails.get(k).is_some_and(|t| !t.contains_key(&z))).collect();
        if free.is_empty() || who.is_empty() {
            continue;
        }
        let cost: Vec<Vec<f64>> = who
            .iter()
            .map(|k| {
                let f = &fixed[k];
                let e = f.partition_point(|p| p.0 < z);
                let (l, r) = (e.checked_sub(1).map(|e| f[e]), f.get(e));
                let since = l.map_or(99.0, |l| (z - l.0) as f64 / rate);
                let till = r.map_or(99.0, |r| (r.0 - z) as f64 / rate);
                let near = since.min(till);
                if near > 3.0 {
                    return vec![99.0; free.len()];
                }
                let p = match (l, r) {
                    (Some(l), Some(r)) if since < 6.0 && till < 6.0 => {
                        let w = (till / (since + till)) as f32;
                        (l.1 * w + r.1 * (1.0 - w), l.2 * w + r.2 * (1.0 - w))
                    }
                    (Some(l), _) if since < till => (l.1, l.2),
                    (_, Some(r)) => (r.1, r.2),
                    _ => return vec![99.0; free.len()],
                };
                let s = 0.6 + 1.3 * near.powf(0.9);
                free.iter()
                    .map(|j| {
                        let d = ((spots[*j].x - p.0).powi(2) + (spots[*j].y - p.1).powi(2)).sqrt() as f64;
                        if d > 1.5 + 7.0 * near {
                            return 99.0;
                        }
                        let l = like(*j, *k).map_or(0.12, |p| p as f64 * 0.94 + 0.004);
                        0.5 * (d / s).powi(2) + 1.5 * (s / 0.6).ln() - 1.2 * l.ln()
                    })
                    .collect()
            })
            .collect();
        // `free` must not be fewer than `who` for the assignment: places for "not found"
        let wide: Vec<Vec<f64>> = cost.iter().map(|r| r.iter().map(|v| v.min(WORST)).chain(who.iter().map(|_| WORST)).collect()).collect();
        for (u, j) in crate::identity::hungarian(&wide, who.len(), free.len() + who.len()).into_iter().enumerate() {
            if j < free.len() && cost[u][j] < WORST {
                if let Some(t) = trails.get_mut(&who[u]) {
                    t.insert(z, (free[j], false));
                    used[free[j]] = true;
                    filled += 1;
                }
            }
        }
    }
    filled
}

/// A place on a smoothed line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub frame: u32,
    pub x: f32,
    pub y: f32,
    /// Seen in this frame (otherwise between two sightings).
    pub seen: bool,
}

/// Smooth lines from places by frame: cut where the way is impossible or nothing was seen for three
/// seconds, sections of fewer than three places are dropped.
pub fn lines(at: &[(u32, f32, f32)], rate: f64) -> Vec<Vec<Point>> {
    let mut out = Vec::new();
    let mut s = 0;
    for e in 1..=at.len() {
        if e < at.len() {
            let g = (at[e].0 - at[e - 1].0) as f64 / rate;
            let d = ((at[e].1 - at[e - 1].1).powi(2) + (at[e].2 - at[e - 1].2).powi(2)).sqrt() as f64;
            if g <= 3.0 && d <= 1.2 + 7.0 * g {
                continue;
            }
        }
        let part = &at[s..e];
        s = e;
        if part.len() >= 3 {
            out.push(smooth(part));
        }
    }
    out
}

fn smooth(p: &[(u32, f32, f32)]) -> Vec<Point> {
    let (a, b) = (p[0].0, p[p.len() - 1].0);
    let mut k = 0;
    let mut v: Vec<Point> = (a..=b)
        .map(|f| {
            while p[k + 1..].first().is_some_and(|n| n.0 <= f) {
                k += 1;
            }
            if p[k].0 == f {
                return Point { frame: f, x: p[k].1, y: p[k].2, seen: true };
            }
            let w = (f - p[k].0) as f32 / (p[k + 1].0 - p[k].0) as f32;
            Point { frame: f, x: p[k].1 + (p[k + 1].1 - p[k].1) * w, y: p[k].2 + (p[k + 1].2 - p[k].2) * w, seen: false }
        })
        .collect();
    if v.len() < 5 {
        return v;
    }
    let n = v.len() as isize;
    let run = |f: &dyn Fn(isize) -> f32| -> Vec<f32> {
        let at = |i: isize| f(i.clamp(0, n - 1));
        let m: Vec<f32> = (0..n).map(|i| median((-2..=2).map(|d| at(i + d)).collect())).collect();
        // Gauss, 1.6 frames
        (0..n)
            .map(|i| {
                let (mut s, mut w) = (0.0, 0.0);
                for d in -6..=6isize {
                    let g = (-0.5 * (d as f32 / 1.6).powi(2)).exp();
                    s += g * m[(i + d).clamp(0, n - 1) as usize];
                    w += g;
                }
                s / w
            })
            .collect()
    };
    let (x, y) = (run(&|i| v[i as usize].x), run(&|i| v[i as usize].y));
    v.iter_mut().zip(x.into_iter().zip(y)).for_each(|(p, (x, y))| (p.x, p.y) = (x, y));
    v
}
