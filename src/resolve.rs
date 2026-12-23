//! Who is who, for the whole game at once (video only; live there is no future to look at).
//!
//! The tracker's slots are not persons: in a scramble two dots can swap players without anybody
//! noticing. Voting along a slot then mixes two people. Here the numbers of **all** players on the
//! court are decided together, as the most likely story over time (beam search):
//!
//! * one number is carried by one player at a time,
//! * two players may exchange their numbers where their dots came close to each other,
//! * a number may be replaced by another one of the squad: hard during continuous tracking,
//!   easy where a slot was lost and picked up again,
//! * every reading speaks for and against numbers by how reliable readings of its confidence are,
//! * the shirt colour (team of the slot) counts, but a clearly read number can overrule it.

use crate::team::Team;
use std::collections::HashMap;

/// One number reading with its evidence (log-likelihood ratio) for every number of both squads.
#[derive(Clone, Debug)]
pub struct Reading {
    pub t: f64,
    pub id: u32,
    pub segment: u32,
    pub evidence: Vec<(Team, u8, f32)>,
    /// The number, when it was read clearly and only one player can carry it (teaches [`crate::look`]).
    pub sure: Option<(Team, u8)>,
}

/// One player dot of a frame.
#[derive(Clone, Copy, Debug)]
pub struct Dot {
    pub id: u32,
    pub segment: u32,
    pub team: Team,
    pub x: f32,
    pub y: f32,
    /// Seen in this frame (not only estimated).
    pub visible: bool,
}

#[derive(Clone, Debug)]
pub struct Cfg {
    /// Alternatives followed at the same time.
    pub beam: usize,
    /// Two dots closer than this (m) may have swapped players.
    pub swap_dist: f32,
    /// Cost of a swap (same team / other team).
    pub swap: f32,
    pub swap_cross: f32,
    /// Cost of another person in a slot: while tracked, after a short gap, after the slot was lost.
    pub change: f32,
    pub change_gap: f32,
    pub change_lost: f32,
    /// Extra cost for a number that was not on the court lately (a substitution).
    pub bench: f32,
    pub bench_after: f64,
    /// Cost per second of a number of the other team than the shirt colour says.
    pub colour: f32,
    /// Weight of a reading (neighbouring frames show the same picture and repeat the same mistake).
    pub reading: f32,
    /// Seconds a number is carried back before its first reading in a slot.
    pub before: f64,
    /// Evidence a stretch needs before its number is shown.
    pub show: f32,
}

impl Default for Cfg {
    fn default() -> Self {
        Self { beam: 150, swap_dist: 2.5, swap: 3.0, swap_cross: 5.0, change: 8.0, change_gap: 8.0, change_lost: 3.0, bench: 2.0, bench_after: 90.0, colour: 0.8, reading: 0.7, before: 6.0, show: 2.0 }
    }
}

const NONE: u8 = 255;

#[derive(Clone)]
struct Node {
    /// Index into the squad list per slot.
    state: Vec<u8>,
    cost: f32,
    /// Last change in the history arena.
    hist: u32,
}

struct Hist {
    prev: u32,
    frame: u32,
    slot: u16,
    who: u8,
}

/// The number of every dot: `result[frame][dot]` = squad number, or `None` where nothing speaks for one.
/// `squads`: all players of both teams.
pub fn resolve(frames: &[(f64, Vec<Dot>)], readings: &[Reading], squads: &[(Team, u8)], cfg: &Cfg) -> Vec<Vec<Option<(Team, u8)>>> {
    let mut out: Vec<Vec<Option<(Team, u8)>>> = frames.iter().map(|f| vec![None; f.1.len()]).collect();
    if squads.is_empty() || squads.len() >= NONE as usize || frames.is_empty() {
        return out;
    }
    // slots by id; readings by frame
    let mut slot_of: HashMap<u32, usize> = HashMap::new();
    for (_, dots) in frames {
        for d in dots {
            let n = slot_of.len();
            slot_of.entry(d.id).or_insert(n);
        }
    }
    let ns = slot_of.len();
    let mut by_frame: Vec<Vec<(usize, Vec<f32>)>> = vec![Vec::new(); frames.len()];
    for r in readings {
        let i = frames.partition_point(|f| f.0 < r.t - 1e-6);
        let Some(&s) = slot_of.get(&r.id) else { continue };
        if i < frames.len() {
            by_frame[i].push((s, squads.iter().map(|q| r.evidence.iter().find(|e| (e.0, e.1) == *q).map(|e| e.2 * cfg.reading).unwrap_or(0.0)).collect()));
        }
    }
    let mut hist: Vec<Hist> = Vec::new();
    let mut beam = vec![Node { state: vec![NONE; ns], cost: 0.0, hist: u32::MAX }];
    // per slot: last frame seen, segment; per person: last time on the court (best story)
    let mut last: Vec<Option<(f64, u32)>> = vec![None; ns];
    let mut on_court = vec![f64::NEG_INFINITY; squads.len()];
    let mut near: HashMap<(usize, usize), f64> = HashMap::new();
    let mut prev_t = frames[0].0;
    for (fi, (t, dots)) in frames.iter().enumerate() {
        let dt = (t - prev_t).clamp(0.0, 1.0) as f32;
        prev_t = *t;
        let slots: Vec<usize> = dots.iter().map(|d| slot_of[&d.id]).collect();
        let mut present = vec![false; ns];
        slots.iter().for_each(|&s| present[s] = true);
        // slots that are gone free their number
        for n in beam.iter_mut() {
            for s in 0..ns {
                if !present[s] {
                    n.state[s] = NONE;
                }
            }
        }
        // where may the story change in this frame?
        let mut free_cost = vec![f32::INFINITY; ns];
        for (d, &s) in dots.iter().zip(&slots) {
            let c = match last[s] {
                None => cfg.change_lost,
                Some((_, seg)) if seg != d.segment => cfg.change_lost,
                Some((seen, _)) if d.visible && t - seen > 0.5 => cfg.change_gap,
                _ => f32::INFINITY,
            };
            free_cost[s] = c;
            if d.visible || last[s].is_none() {
                last[s] = Some((*t, d.segment));
            }
        }
        let evidence = &by_frame[fi];
        for (s, _) in evidence {
            free_cost[*s] = free_cost[*s].min(cfg.change);
        }
        // swaps: offered when the dots part again (once per meeting) and when a reading arrives soon after
        let mut swaps: Vec<(usize, usize, f32)> = Vec::new();
        for i in 0..dots.len() {
            for j in i + 1..dots.len() {
                let (a, b) = (dots[i], dots[j]);
                let d = ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt();
                let k = (slots[i].min(slots[j]), slots[i].max(slots[j]));
                let cost = if a.team == b.team { cfg.swap } else { cfg.swap_cross };
                if d < cfg.swap_dist {
                    let first = near.insert(k, *t).is_none();
                    if first {
                        swaps.push((k.0, k.1, cost));
                    }
                } else if near.remove(&k).is_some() {
                    swaps.push((k.0, k.1, cost));
                }
                if near.contains_key(&k) && evidence.iter().any(|e| e.0 == k.0 || e.0 == k.1) && !swaps.iter().any(|s| (s.0, s.1) == k) {
                    swaps.push((k.0, k.1, cost));
                }
            }
        }
        // 1. swaps
        for (a, b, c) in swaps {
            let n = beam.len();
            for i in 0..n {
                let x = &beam[i];
                if x.state[a] == x.state[b] {
                    continue;
                }
                let mut y = x.clone();
                y.state.swap(a, b);
                y.cost += c;
                y.hist = push(&mut hist, y.hist, fi, a, y.state[a]);
                y.hist = push(&mut hist, y.hist, fi, b, y.state[b]);
                beam.push(y);
            }
            prune(&mut beam, cfg.beam);
        }
        // 2. another person in a slot
        for (d, &s) in dots.iter().zip(&slots) {
            if !free_cost[s].is_finite() {
                continue;
            }
            let ev = evidence.iter().find(|e| e.0 == s);
            let n = beam.len();
            for i in 0..n {
                let x = beam[i].clone();
                for (w, q) in squads.iter().enumerate() {
                    let w8 = w as u8;
                    if x.state[s] == w8 || x.state.contains(&w8) {
                        continue;
                    }
                    if free_cost[s] >= cfg.change && ev.is_none_or(|e| e.1[w] <= 0.0) {
                        continue; // in the middle of a track only a reading can bring a new number up
                    }
                    let mut y = x.clone();
                    let first = x.state[s] == NONE;
                    y.cost += if first { cfg.change_lost.min(free_cost[s]) } else { free_cost[s] };
                    if t - on_court[w] > cfg.bench_after {
                        y.cost += cfg.bench;
                    }
                    if q.0 != d.team && d.team != Team::Unknown {
                        y.cost += cfg.colour;
                    }
                    y.state[s] = w8;
                    y.hist = push(&mut hist, y.hist, fi, s, w8);
                    beam.push(y);
                }
            }
            prune(&mut beam, cfg.beam);
        }
        // 3. what speaks for or against it
        for n in beam.iter_mut() {
            for (d, &s) in dots.iter().zip(&slots) {
                let w = n.state[s];
                if w != NONE && d.team != Team::Unknown && squads[w as usize].0 != d.team {
                    n.cost += cfg.colour * dt;
                }
            }
            for (s, e) in evidence {
                let w = n.state[*s];
                if w != NONE {
                    n.cost -= e[w as usize];
                }
            }
        }
        prune(&mut beam, cfg.beam);
        let base = beam[0].cost;
        beam.iter_mut().for_each(|n| n.cost -= base);
        for &w in beam[0].state.iter().filter(|w| **w != NONE) {
            on_court[w as usize] = *t;
        }
    }
    // best story backwards -> changes per slot
    let mut changes: Vec<(usize, usize, u8)> = Vec::new();
    let mut h = beam[0].hist;
    while h != u32::MAX {
        let x = &hist[h as usize];
        changes.push((x.frame as usize, x.slot as usize, x.who));
        h = x.prev;
    }
    changes.reverse();
    // stretches (slot, person): shown when their own readings support them
    struct Stretch {
        who: u8,
        dots: Vec<(usize, usize)>,
        /// Dots of the slot before its first number: the same player, if nobody else had the number.
        before: Vec<(usize, usize)>,
        support: f32,
    }
    let mut cur = vec![NONE; ns];
    let mut open: Vec<Option<Stretch>> = (0..ns).map(|_| None).collect();
    let mut done: Vec<Stretch> = Vec::new();
    let mut ci = 0;
    let mut blank: Vec<(u32, Vec<(usize, usize)>)> = vec![(0, Vec::new()); ns];
    for (fi, (_, dots)) in frames.iter().enumerate() {
        let mut present = vec![false; ns];
        dots.iter().for_each(|d| present[slot_of[&d.id]] = true);
        for s in 0..ns {
            if !present[s] {
                cur[s] = NONE;
                blank[s].1.clear();
            }
        }
        let was = cur.clone();
        while ci < changes.len() && changes[ci].0 == fi {
            cur[changes[ci].1] = changes[ci].2;
            ci += 1;
        }
        for s in 0..ns {
            if open[s].as_ref().is_some_and(|o| o.who != cur[s]) {
                done.extend(open[s].take());
            }
        }
        for (di, d) in dots.iter().enumerate() {
            let s = slot_of[&d.id];
            if blank[s].0 != d.segment {
                blank[s] = (d.segment, Vec::new());
            }
            if cur[s] == NONE {
                blank[s].1.push((fi, di));
                continue;
            }
            let b = std::mem::take(&mut blank[s].1);
            let o = open[s].get_or_insert_with(|| Stretch { who: cur[s], dots: Vec::new(), before: if was.contains(&cur[s]) { Vec::new() } else { b }, support: 0.0 });
            o.dots.push((fi, di));
        }
        for (s, e) in &by_frame[fi] {
            if let Some(o) = open[*s].as_mut() {
                o.support += e[o.who as usize];
            }
        }
    }
    done.extend(open.into_iter().flatten());
    done.retain(|s| s.support >= cfg.show);
    for s in &done {
        for &(f, d) in &s.dots {
            out[f][d] = Some(squads[s.who as usize]);
        }
    }
    done.sort_by(|a, b| b.support.total_cmp(&a.support));
    for s in &done {
        let who = Some(squads[s.who as usize]);
        // a few seconds backwards (further back it is usually another player), until somebody else carries the number
        for &(f, d) in s.before.iter().rev() {
            if out[f].contains(&who) || frames[s.dots[0].0].0 - frames[f].0 > cfg.before {
                break;
            }
            out[f][d] = who;
        }
    }
    out
}

fn push(h: &mut Vec<Hist>, prev: u32, frame: usize, slot: usize, who: u8) -> u32 {
    h.push(Hist { prev, frame: frame as u32, slot: slot as u16, who });
    (h.len() - 1) as u32
}

/// Same state: only the cheapest story survives; then the best `k`.
fn prune(beam: &mut Vec<Node>, k: usize) {
    if beam.len() < 2 {
        return;
    }
    beam.sort_by(|a, b| a.cost.total_cmp(&b.cost));
    let mut seen: std::collections::HashSet<Vec<u8>> = std::collections::HashSet::with_capacity(k * 2);
    let limit = beam[0].cost + 25.0;
    let mut kept = Vec::with_capacity(k);
    for n in beam.drain(..) {
        if kept.len() >= k || n.cost > limit {
            break;
        }
        if seen.insert(n.state.clone()) {
            kept.push(n);
        }
    }
    *beam = kept;
}
