//! Who is on the court? While the game clock runs nobody is substituted, so the same players are on
//! the court from one start of the clock to its next stop. One clear look at a number somewhere in
//! such a stretch is enough for all of it.
//!
//! [`phases`] cuts the game at the stops of the clock, [`find`] chooses the most plausible line-up of
//! every stretch together over the whole game: numbers seen often belong to it, every change costs
//! something. Minutes and substitutions follow from it; the minutes of a team add up to the time
//! played times the players on the court.

use crate::team::Team;

/// The clock ran from second `a` to second `b` of the video (without a longer stop).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Phase {
    pub t0: f64,
    pub t1: f64,
    /// Seconds of the game clock played.
    pub played: u32,
    /// Counted from 1.
    pub period: u32,
}

/// Stretches of play from the clock per second of video. Timers that run through (breaks, half
/// time) are not play. A stop of up to `min_stop` seconds may be a misread second.
pub fn phases(t0: f64, clock: &[u16], min_stop: usize) -> Vec<Phase> {
    let mut out = Vec::new();
    let n = clock.len();
    let ran = |i: usize| i + 1 < n && clock[i + 1] < clock[i] && clock[i] - clock[i + 1] <= 2;
    let mut period = 0;
    let mut a = 0;
    while a < n {
        let b = (a + 1..n).find(|&i| clock[i] > clock[i - 1]).unwrap_or(n);
        let moves: Vec<usize> = (a..b.saturating_sub(1)).filter(|&i| ran(i)).collect();
        // a period runs for minutes and stops at every whistle
        if moves.len() >= 120 && (b - a - moves.len()) * 4 >= moves.len() {
            period += 1;
            let (mut s, mut p) = (moves[0], moves[0]);
            let mut push = |s: usize, p: usize| out.push(Phase { t0: t0 + s as f64, t1: t0 + p as f64 + 1.0, played: (clock[s] - clock[p + 1]) as u32, period });
            for &x in &moves[1..] {
                if x - p > min_stop {
                    push(s, p);
                    s = x;
                }
                p = x;
            }
            push(s, p);
        }
        a = b;
    }
    out
}

/// Line-up of one team in every phase.
#[derive(Clone, Debug, Default)]
pub struct Lineups {
    pub phases: Vec<Phase>,
    /// Per phase, sorted.
    pub home: Vec<Vec<u8>>,
    pub away: Vec<Vec<u8>>,
}

/// A numbered player on the court at time `t`; `share` is the time he stands for (s).
#[derive(Clone, Copy, Debug)]
pub struct Sight {
    pub t: f64,
    pub team: Team,
    pub number: u8,
    pub share: f32,
}

/// A number read clearly on the court at time `t`.
#[derive(Clone, Copy, Debug)]
pub struct Read {
    pub t: f64,
    pub team: Team,
    pub number: u8,
}

/// Clear misreadings per minute; more for a one-digit number that is part of another one.
const WRONG: f64 = 0.05;
const WRONG_ONE: f64 = 0.3;

/// A player on the court carries his number for about this share of the time.
const SHOWN: f32 = 0.45;
/// Less than this share of that speaks against him.
const HALF: f32 = 0.3;
const WEIGHT: f32 = 2.0;
const CHANGE: f32 = 3.0;

/// The line-ups of both teams from the clear readings (`reads`) and the numbers the players carried
/// otherwise (`seen`). Every player is read at his own rate – some turn their back to the camera
/// all the time – so that a long silence of somebody who is read often means he is off. The rates
/// are found together with the line-ups in a few rounds. A team with fewer players in the squad than places, or too many
/// possible line-ups (large squads with many places), stays empty.
pub fn find(phases: &[Phase], seen: &[Sight], reads: &[Read], squads: &[(Team, u8)], places: usize) -> Lineups {
    let one = |team: Team| -> Vec<Vec<u8>> {
        let mut squad: Vec<u8> = squads.iter().filter(|s| s.0 == team).map(|s| s.1).collect();
        squad.sort_unstable();
        squad.dedup();
        if squad.len() < places || places == 0 || squad.len() > 20 || phases.is_empty() {
            return Vec::new();
        }
        let all: Vec<u32> = (0u32..1 << squad.len()).filter(|m| m.count_ones() as usize == places).collect();
        if all.len() > 20_000 {
            return Vec::new();
        }
        let mut time = vec![vec![0f32; squad.len()]; phases.len()];
        for s in seen.iter().filter(|s| s.team == team) {
            let k = phases.partition_point(|p| p.t1 <= s.t);
            if let (Some(p), Some(i)) = (phases.get(k), squad.iter().position(|n| *n == s.number)) {
                if s.t >= p.t0 {
                    time[k][i] += s.share;
                }
            }
        }
        // readings: neighbouring frames show the same picture, one per two seconds counts
        let mut count = vec![vec![0f64; squad.len()]; phases.len()];
        let mut last = vec![f64::MIN; squad.len()];
        for r in reads.iter().filter(|r| r.team == team) {
            let k = phases.partition_point(|p| p.t1 <= r.t);
            if let (Some(p), Some(i)) = (phases.get(k), squad.iter().position(|n| *n == r.number)) {
                if r.t >= p.t0 && r.t - last[i] >= 2.0 {
                    last[i] = r.t;
                    count[k][i] += 1.0;
                }
            }
        }
        let min: Vec<f64> = phases.iter().map(|p| (p.t1 - p.t0).max(1.0) / 60.0).collect();
        let all_min: f64 = min.iter().sum();
        // a lone digit is often what is left of a half-hidden two-digit number, two digits hardly ever err
        let wrong: Vec<f64> = squad.iter().map(|n| if *n < 10 { WRONG_ONE } else { WRONG }).collect();
        let mut rate: Vec<f64> = (0..squad.len()).map(|i| (count.iter().map(|c| c[i]).sum::<f64>() / all_min * squad.len() as f64 / places as f64).max(0.1)).collect();
        let sum = |m: u32, e: &[f32]| e.iter().enumerate().filter(|(i, _)| m >> i & 1 == 1).map(|(_, v)| v).sum::<f32>();
        let mut way: Vec<usize> = Vec::new();
        for _ in 0..4 {
        let ev: Vec<Vec<f32>> = (0..phases.len())
            .map(|k| {
                let d = (min[k] * 60.0) as f32;
                (0..squad.len())
                    .map(|i| {
                        let on = rate[i].max(1.5 * wrong[i]);
                        let read = (count[k][i] * (on / wrong[i]).ln()).min(12.0) - 0.7 * (on - wrong[i]) * min[k];
                        read as f32 + WEIGHT * ((time[k][i] / d / SHOWN).min(1.3) - HALF) * (1.0 - (-d / 15.0).exp())
                    })
                    .collect()
            })
            .collect();
        let mut d: Vec<f32> = all.iter().map(|m| sum(*m, &ev[0])).collect();
        let mut back: Vec<Vec<u32>> = Vec::new();
        for k in 1..phases.len() {
            // the break between two periods is the usual moment to change more than one
            let c = if phases[k].period != phases[k - 1].period { 0.4 * CHANGE } else { CHANGE };
            // best predecessor: through the changes of one player at a time (cost adds up)
            let mut best: std::collections::HashMap<u32, (f32, u32)> = all.iter().enumerate().map(|(i, m)| (*m, (d[i], i as u32))).collect();
            for _ in 0..places {
                let mut next = best.clone();
                let mut any = false;
                for (m, (v, from)) in &best {
                    for o in (0..squad.len()).filter(|o| m >> o & 1 == 1) {
                        for i in (0..squad.len()).filter(|i| m >> i & 1 == 0) {
                            let q = m & !(1 << o) | 1 << i;
                            if let Some(x) = next.get_mut(&q) {
                                if v - c > x.0 {
                                    *x = (v - c, *from);
                                    any = true;
                                }
                            }
                        }
                    }
                }
                best = next;
                if !any {
                    break;
                }
            }
            d = all.iter().map(|m| best[m].0 + sum(*m, &ev[k])).collect();
            back.push(all.iter().map(|m| best[m].1).collect());
        }
        let mut at = (0..all.len()).max_by(|a, b| d[*a].total_cmp(&d[*b])).unwrap_or(0);
        way = vec![at];
        for b in back.iter().rev() {
            at = b[at] as usize;
            way.push(at);
        }
        way.reverse();
        for i in 0..squad.len() {
            let (mut c, mut m) = (1.0, 1.0);
            for (k, w) in way.iter().enumerate().filter(|(_, w)| all[**w] >> i & 1 == 1) {
                let _ = w;
                c += count[k][i];
                m += min[k];
            }
            rate[i] = (c / m).max(0.1);
        }
        }
        way.into_iter().map(|i| squad.iter().enumerate().filter(|(k, _)| all[i] >> k & 1 == 1).map(|(_, n)| *n).collect()).collect()
    };
    Lineups { phases: phases.to_vec(), home: one(Team::Home), away: one(Team::Away) }
}

impl Lineups {
    pub fn is_empty(&self) -> bool {
        self.home.is_empty() && self.away.is_empty()
    }

    fn of(&self, team: Team) -> &[Vec<u8>] {
        match team {
            Team::Home => &self.home,
            Team::Away => &self.away,
            Team::Unknown => &[],
        }
    }

    /// Line-up at `t`; while the clock stands `None` (players may be changing).
    pub fn at(&self, team: Team, t: f64) -> Option<&[u8]> {
        let k = self.phases.partition_point(|p| p.t1 <= t);
        self.phases.get(k).filter(|p| t >= p.t0)?;
        self.of(team).get(k).map(|v| v.as_slice())
    }

    /// Line-ups before and after a standing clock, or the current one: who can be on the court at `t`.
    pub fn around(&self, team: Team, t: f64) -> Option<Vec<u8>> {
        let l = self.of(team);
        if l.is_empty() {
            return None;
        }
        let k = self.phases.partition_point(|p| p.t1 <= t).min(l.len() - 1);
        let mut v = l[k].clone();
        if k > 0 && t < self.phases[k].t0 {
            v.extend(l[k - 1].iter().copied().filter(|n| !l[k].contains(n)));
        }
        Some(v)
    }

    /// The line-up that was playing at `t` or last before it (free throws: while the clock stands).
    pub fn last(&self, team: Team, t: f64) -> Option<&[u8]> {
        let k = self.phases.partition_point(|p| p.t0 <= t);
        self.of(team).get(k.checked_sub(1)?).map(|v| v.as_slice())
    }

    /// Seconds of the game clock per number.
    pub fn played(&self, team: Team) -> Vec<(u8, u32)> {
        let mut m: std::collections::BTreeMap<u8, u32> = Default::default();
        for (p, l) in self.phases.iter().zip(self.of(team)) {
            l.iter().for_each(|n| *m.entry(*n).or_default() += p.played);
        }
        m.into_iter().collect()
    }

    /// Changes from one phase to the next: start of the phase, who went off, who came on.
    pub fn changes(&self, team: Team) -> Vec<(f64, Vec<u8>, Vec<u8>)> {
        let l = self.of(team);
        (1..l.len())
            .filter(|&k| l[k] != l[k - 1])
            .map(|k| (self.phases[k].t0, l[k - 1].iter().copied().filter(|n| !l[k].contains(n)).collect(), l[k].iter().copied().filter(|n| !l[k - 1].contains(n)).collect()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Four periods with a stop after every minute.
    fn clock() -> Vec<u16> {
        let mut v = Vec::new();
        for _ in 0..4 {
            for m in 0..10u16 {
                v.extend((0..60).map(|s| 600 - m * 60 - s));
                v.extend(std::iter::repeat_n(600 - m * 60 - 60, 20));
            }
        }
        v
    }

    #[test]
    fn play_is_cut_at_the_stops_of_the_clock() {
        let p = phases(100.0, &clock(), 5);
        assert_eq!((p.len(), p[0].period, p[39].period), (40, 1, 4));
        assert_eq!(p.iter().map(|p| p.played).sum::<u32>(), 2400);
        assert_eq!(p[0].t0, 100.0);
        // a timer that runs through without a stop is no play
        assert!(phases(0.0, &(0..700).map(|i| 900 - i).collect::<Vec<u16>>(), 5).is_empty());
    }

    #[test]
    fn substitutions_and_a_player_never_read_are_found() {
        let ph = phases(0.0, &clock(), 5);
        let squad: Vec<(Team, u8)> = [4, 5, 6, 7, 8, 9, 11].map(|n| (Team::Home, n)).to_vec();
        // 9 replaces 8 after ten minutes; 11, whose number nobody can read, replaces 4 after twenty
        let on = |k: usize| -> Vec<u8> { vec![if k < 20 { 4 } else { 11 }, 5, 6, 7, if k < 10 { 8 } else { 9 }] };
        let mut reads = Vec::new();
        for (k, p) in ph.iter().enumerate() {
            for n in on(k).into_iter().filter(|n| *n != 11) {
                reads.extend((0..3).map(|i| Read { t: p.t0 + 5.0 + 15.0 * i as f64, team: Team::Home, number: n }));
            }
        }
        let l = find(&ph, &[], &reads, &squad, 5);
        for k in 0..40 {
            let mut w = on(k);
            w.sort_unstable();
            assert_eq!(l.home[k], w, "phase {k}");
        }
        assert!(l.away.is_empty());
        let c = l.changes(Team::Home);
        assert_eq!((c.len(), &c[0].1, &c[0].2), (2, &vec![8], &vec![9]));
        assert_eq!(l.played(Team::Home).iter().map(|p| p.1).sum::<u32>(), 5 * 2400);
        // while the clock stands both the old and the new player may be at the line
        let v = l.around(Team::Home, ph[10].t0 - 5.0).unwrap();
        assert!(v.contains(&8) && v.contains(&9));
    }
}
