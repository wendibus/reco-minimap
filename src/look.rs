//! What a player looks like – shoes, socks, tights, sleeves, hair, height – to tell him from his
//! team-mates while his number cannot be seen.
//!
//! No faces and no network: per body height the typical and the extreme colours of the picture
//! ([`describe`]), and the height in relation to where he stands. After the game the clearly read
//! numbers are the teacher: [`Looks::learn`] finds what sets the players **of this game** apart
//! (linear discriminant analysis with shrinkage). Nothing is kept beyond the game.

use crate::{resolve::Reading, team::Team};
use std::collections::HashMap;

/// Body zones from head to feet.
pub const ZONES: usize = 16;
/// Values of a description.
pub const LEN: usize = ZONES * 9;

/// Colours of a player's picture (`w` x `h` RGB, cut a little narrower than his box): per zone the
/// mean, a low and a high value of brightness (relative to the whole figure: the light in the hall
/// differs), red–green and yellow–blue. The extremes keep small things such as shoes and socks.
pub fn describe(w: usize, h: usize, rgb: &[u8]) -> Option<[i8; LEN]> {
    const TW: usize = 12;
    const TH: usize = 64;
    if w < 4 || h < ZONES || rgb.len() < w * h * 3 {
        return None;
    }
    // area average to 12 x 64
    let mut px = [[0i32; 3]; TW * TH];
    for ty in 0..TH {
        let (y0, y1) = (ty * h / TH, ((ty + 1) * h).div_ceil(TH).max(ty * h / TH + 1).min(h));
        for tx in 0..TW {
            let (x0, x1) = (tx * w / TW, ((tx + 1) * w).div_ceil(TW).max(tx * w / TW + 1).min(w));
            let mut s = [0u32; 3];
            for y in y0..y1 {
                for x in x0..x1 {
                    for c in 0..3 {
                        s[c] += rgb[(y * w + x) * 3 + c] as u32;
                    }
                }
            }
            let n = ((y1 - y0) * (x1 - x0)) as u32;
            let [r, g, b] = s.map(|v| ((v + n / 2) / n) as i32);
            px[ty * TW + tx] = [(r + g + b) / 3, r - g, (r + g) / 2 - b];
        }
    }
    let mut l: Vec<i32> = px.iter().map(|p| p[0]).collect();
    l.sort_unstable();
    let mid = l[l.len() / 2];
    let mut out = [0i8; LEN];
    let per = TW * TH / ZONES;
    for z in 0..ZONES {
        for c in 0..3 {
            let mut v: Vec<i32> = px[z * per..(z + 1) * per].iter().map(|p| if c == 0 { (p[0] - mid).div_euclid(2) } else { p[c] }).collect();
            v.sort_unstable();
            let k = per / 11;
            for (i, x) in [v.iter().sum::<i32>() / per as i32, v[k], v[per - 1 - k]].into_iter().enumerate() {
                out[(z * 3 + i) * 3 + c] = x.clamp(-127, 127) as i8;
            }
        }
    }
    Some(out)
}

/// One picture of a player.
#[derive(Clone, Debug)]
pub struct Look {
    pub d: [i8; LEN],
    /// Height of his box over the usual height at that place in the picture (log).
    pub height: f32,
}

fn vector(l: &Look) -> Vec<f32> {
    l.d.iter().map(|v| *v as f32 / 20.0).chain([l.height.clamp(-0.5, 0.5) * 8.0]).collect()
}

/// A picture of the player of a track.
#[derive(Clone, Debug)]
pub struct Seen {
    pub t: f64,
    pub id: u32,
    pub segment: u32,
    pub team: Team,
    /// Row of his feet and height of his box (shares of the picture height).
    pub foot: f32,
    pub h: f32,
    pub d: [i8; LEN],
}

/// Height of every box over the usual one in its row of the picture (log): the figures themselves
/// say how large a player appears where.
fn heights(s: &[Seen]) -> Vec<f32> {
    const ROWS: usize = 40;
    let row = |f: f32| ((f * ROWS as f32) as usize).min(ROWS - 1);
    let mut b: Vec<Vec<f32>> = vec![Vec::new(); ROWS];
    s.iter().for_each(|x| b[row(x.foot)].push(x.h.max(1e-4).ln()));
    let m: Vec<Option<f32>> = b
        .iter_mut()
        .map(|v| {
            v.sort_by(|a, b| a.total_cmp(b));
            (v.len() >= 30).then(|| v[v.len() / 2])
        })
        .collect();
    s.iter()
        .map(|x| {
            // between the middles of two rows
            let p = x.foot * ROWS as f32 - 0.5;
            let (i, k) = (p.floor().max(0.0) as usize, p - p.floor());
            let usual = match (m.get(i).copied().flatten(), m.get(i + 1).copied().flatten()) {
                (Some(a), Some(b)) => a + (b - a) * k,
                (Some(a), None) | (None, Some(a)) => a,
                _ => return 0.0,
            };
            x.h.max(1e-4).ln() - usual
        })
        .collect()
}

/// Evidence for the resolution of the whole game from what the players look like, one entry per
/// track and second. The clear number readings of the same game are the teacher.
pub fn readings(seen: &[Seen], numbers: &[Reading]) -> Vec<Reading> {
    let hs = heights(seen);
    let sure: HashMap<(u64, u32), (Team, u8)> = numbers.iter().filter_map(|r| Some(((r.t.to_bits(), r.id), r.sure?))).collect();
    let look = |i: usize| Look { d: seen[i].d, height: hs[i] };
    let samples: Vec<(f64, Team, u8, Look)> = (0..seen.len()).filter_map(|i| sure.get(&(seen[i].t.to_bits(), seen[i].id)).map(|w| (seen[i].t, w.0, w.1, look(i)))).collect();
    let l = Looks::learn(&samples);
    if l.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<(Reading, f32, i64)> = Vec::new();
    let mut at: HashMap<(u32, u32), usize> = HashMap::new();
    for (i, s) in seen.iter().enumerate() {
        let e = l.evidence(s.team, &look(i));
        if e.is_empty() {
            continue;
        }
        let sec = s.t.floor() as i64;
        if let Some(&k) = at.get(&(s.id, s.segment)) {
            let (r, n, q) = &mut out[k];
            if *q == sec && r.evidence.first().map(|x| x.0) == Some(s.team) && r.evidence.len() == e.len() {
                r.evidence.iter_mut().zip(&e).for_each(|(a, b)| a.2 += b.2);
                *n += 1.0;
                r.t = s.t;
                continue;
            }
        }
        at.insert((s.id, s.segment), out.len());
        out.push((Reading { t: s.t, id: s.id, segment: s.segment, evidence: e, sure: None }, 1.0, sec));
    }
    let mut v: Vec<Reading> = out
        .into_iter()
        .map(|(mut r, n, _)| {
            r.evidence.iter_mut().for_each(|e| e.2 /= n);
            r
        })
        .collect();
    v.sort_by(|a, b| a.t.total_cmp(&b.t));
    v
}

/// Discriminants of one team's players.
struct TeamLooks {
    team: Team,
    numbers: Vec<u8>,
    w: Vec<Vec<f32>>,
    b: Vec<f32>,
    /// makes the log-likelihoods honest (measured on samples left out)
    temper: f32,
}

#[derive(Default)]
pub struct Looks {
    teams: Vec<TeamLooks>,
}

/// Pictures a player needs to be learnt.
const MIN_SAMPLES: usize = 15;

impl Looks {
    /// Learn from pictures of players whose number was read clearly. `time` keeps neighbouring
    /// pictures together when the reliability is measured.
    pub fn learn(samples: &[(f64, Team, u8, Look)]) -> Self {
        let mut teams = Vec::new();
        for team in [Team::Home, Team::Away] {
            let s: Vec<(usize, u8, Vec<f32>)> = samples.iter().filter(|x| x.1 == team).map(|x| ((x.0 / 240.0) as usize % 3, x.2, vector(&x.3))).collect();
            let mut numbers: Vec<u8> = s.iter().map(|x| x.1).collect();
            numbers.sort_unstable();
            numbers.dedup();
            numbers.retain(|n| s.iter().filter(|x| x.1 == *n).count() >= MIN_SAMPLES);
            let s: Vec<_> = s.into_iter().filter(|x| numbers.contains(&x.1)).collect();
            if numbers.len() < 2 {
                continue;
            }
            // how sure may it be? thirds left out in turn
            let mut held: Vec<(Vec<f32>, usize)> = Vec::new();
            for k in 0..3 {
                let tr: Vec<&(usize, u8, Vec<f32>)> = s.iter().filter(|x| x.0 != k).collect();
                let Some((w, b)) = lda(&tr, &numbers) else { continue };
                for x in s.iter().filter(|x| x.0 == k) {
                    held.push((scores(&w, &b, &x.2), numbers.iter().position(|n| *n == x.1).unwrap_or(0)));
                }
            }
            let gain = |t: f32| -> f32 { held.iter().map(|(s, y)| llr(s, t)[*y]).sum::<f32>() / held.len().max(1) as f32 };
            let temper = [0.02f32, 0.04, 0.07, 0.1, 0.15, 0.2, 0.3, 0.45].into_iter().max_by(|a, b| gain(*a).total_cmp(&gain(*b))).unwrap_or(0.1);
            if held.is_empty() || gain(temper) < 0.05 {
                continue; // the players of this team look too much alike
            }
            let all: Vec<&(usize, u8, Vec<f32>)> = s.iter().collect();
            if let Some((w, b)) = lda(&all, &numbers) {
                teams.push(TeamLooks { team, numbers, w, b, temper });
            }
        }
        Self { teams }
    }

    pub fn is_empty(&self) -> bool {
        self.teams.is_empty()
    }

    /// Log-likelihood ratio of a picture for the players of `team` that were learnt; others: nothing.
    pub fn evidence(&self, team: Team, l: &Look) -> Vec<(Team, u8, f32)> {
        let Some(t) = self.teams.iter().find(|t| t.team == team) else { return Vec::new() };
        let r = llr(&scores(&t.w, &t.b, &vector(l)), t.temper);
        t.numbers.iter().zip(r).map(|(n, v)| (team, *n, v)).collect()
    }
}

fn scores(w: &[Vec<f32>], b: &[f32], x: &[f32]) -> Vec<f32> {
    w.iter().zip(b).map(|(w, b)| w.iter().zip(x).map(|(a, b)| a * b).sum::<f32>() + b).collect()
}

/// ln(p · classes)
fn llr(s: &[f32], temper: f32) -> Vec<f32> {
    let m = s.iter().copied().fold(f32::MIN, f32::max);
    let e: Vec<f32> = s.iter().map(|v| ((v - m) * temper).exp()).collect();
    let sum: f32 = e.iter().sum();
    e.iter().map(|v| (v / sum * s.len() as f32).max(0.02).ln()).collect()
}

/// Weights and offsets per class. Shared covariance, shrunk halfway to its diagonal.
#[allow(clippy::type_complexity)]
fn lda(s: &[&(usize, u8, Vec<f32>)], numbers: &[u8]) -> Option<(Vec<Vec<f32>>, Vec<f32>)> {
    let n = s.first()?.2.len();
    let mut mu = vec![vec![0f64; n]; numbers.len()];
    let mut cnt = vec![0f64; numbers.len()];
    let class = |x: &u8| numbers.iter().position(|n| n == x).unwrap_or(0);
    for x in s {
        let c = class(&x.1);
        cnt[c] += 1.0;
        mu[c].iter_mut().zip(&x.2).for_each(|(m, v)| *m += *v as f64);
    }
    if cnt.iter().any(|c| *c < 4.0) {
        return None;
    }
    mu.iter_mut().zip(&cnt).for_each(|(m, c)| m.iter_mut().for_each(|v| *v /= c));
    let mut cov = vec![vec![0f64; n]; n];
    for x in s {
        let m = &mu[class(&x.1)];
        let d: Vec<f64> = x.2.iter().zip(m).map(|(v, m)| *v as f64 - m).collect();
        for i in 0..n {
            for j in 0..=i {
                cov[i][j] += d[i] * d[j];
            }
        }
    }
    for i in 0..n {
        for j in 0..=i {
            cov[i][j] *= if i == j { 1.0 } else { 0.7 } / s.len() as f64;
        }
        cov[i][i] += 2e-2;
    }
    // Cholesky
    for i in 0..n {
        for j in 0..=i {
            let k: f64 = (0..j).map(|k| cov[i][k] * cov[j][k]).sum();
            if i == j {
                let v = cov[i][i] - k;
                if v <= 0.0 {
                    return None;
                }
                cov[i][i] = v.sqrt();
            } else {
                cov[i][j] = (cov[i][j] - k) / cov[j][j];
            }
        }
    }
    let (mut w, mut b) = (Vec::new(), Vec::new());
    for m in &mu {
        let mut y = m.clone();
        for i in 0..n {
            y[i] = (y[i] - (0..i).map(|k| cov[i][k] * y[k]).sum::<f64>()) / cov[i][i];
        }
        for i in (0..n).rev() {
            y[i] = (y[i] - (i + 1..n).map(|k| cov[k][i] * y[k]).sum::<f64>()) / cov[i][i];
        }
        b.push((-0.5 * y.iter().zip(m).map(|(a, b)| a * b).sum::<f64>()) as f32);
        w.push(y.iter().map(|v| *v as f32).collect());
    }
    Some((w, b))
}
