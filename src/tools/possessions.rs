//! Possessions of a basketball game: the shot clock says when a new one may begin, the players say
//! at which basket it was played.
//!
//! Every reset of the shot clock (24 or 14) starts a stretch. The end of the court attacked in it
//! follows from where the players were at its end and which way they, and the first of them, had
//! moved (on a fast break most are still far behind). Two stretches at the same end are one
//! possession; when the game clock ran on between them it was a second chance (offensive rebound,
//! or a loose ball won back), otherwise a foul or a ball out of bounds. Which end is whose follows
//! from the baskets of the scoreboard; they also show how well the ends were told apart.

use serde_json::{json, Value};

use crate::sport::SportProfile;
use crate::team::Team;

/// Baskets needed to know who attacks which end, and the share that must fit.
const BASKETS: usize = 8;
const FIT: f64 = 0.8;

/// Between two resets of the shot clock.
#[derive(Clone, Debug)]
struct Stretch {
    period: u32,
    t0: f64,
    t1: f64,
    /// Game clock at the start.
    clock: u16,
    /// Seconds the game clock ran.
    live: usize,
    /// Seconds the clock stood after the start / before the end.
    late: f64,
    stopped: f64,
    /// Evidence for the end with large x (positive) or small x.
    right: f64,
}

fn quantile(v: &[f64], q: f64) -> f64 {
    let p = q * (v.len() - 1) as f64;
    let i = p as usize;
    let b = v[(i + 1).min(v.len() - 1)];
    v[i] + (b - v[i]) * (p - i as f64)
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    Some(quantile(&v, 0.5))
}

/// Per frame: time, median x of the players, middle between the first and the last of them.
fn places(frames: &[Value], length: f64, width: f64) -> Vec<(f64, f64, f64)> {
    frames
        .iter()
        .filter_map(|f| {
            let mut x: Vec<f64> = f["players"]
                .as_array()?
                .iter()
                .filter(|p| p["state"] != "lost" && matches!(p["team"].as_str(), Some("home" | "away")))
                .filter_map(|p| Some((p["x"].as_f64()?, p["y"].as_f64()?)))
                .filter(|(x, y)| (-1.0..=length + 1.0).contains(x) && (0.0..=width).contains(y))
                .map(|p| p.0)
                .collect();
            if x.len() < 5 {
                return None;
            }
            x.sort_by(f64::total_cmp);
            Some((f["t"].as_f64()?, quantile(&x, 0.5), (quantile(&x, 0.08) + quantile(&x, 0.92)) / 2.0))
        })
        .collect()
}

/// The end attacked in every stretch (`true`: large x): the evidence, and that two stretches in a
/// row are more often at different ends.
fn ends(s: &[Stretch]) -> Vec<bool> {
    let mut best: Vec<[f64; 2]> = Vec::with_capacity(s.len());
    let mut from: Vec<[usize; 2]> = Vec::with_capacity(s.len());
    for (i, x) in s.iter().enumerate() {
        let e = [-x.right, x.right];
        let (mut b, mut f) = (e, [0, 0]);
        if let Some(prev) = i.checked_sub(1).map(|k| best[k]) {
            let same = if s[i - 1].period == x.period { 0.6 } else { 0.0 };
            for j in 0..2 {
                let (stay, turn) = (prev[j] - same, prev[1 - j]);
                (b[j], f[j]) = if stay > turn { (stay + e[j], j) } else { (turn + e[j], 1 - j) };
            }
        }
        best.push(b);
        from.push(f);
    }
    let mut out = vec![false; s.len()];
    let mut j = best.last().map_or(0, |b| usize::from(b[1] > b[0]));
    for i in (0..s.len()).rev() {
        out[i] = j == 1;
        j = from[i][j];
    }
    out
}

/// `baskets`: time on the board, team (field goals only). `points`: final score home, away.
pub fn possessions(profile: &SportProfile, frames: &[Value], baskets: &[(f64, Team)], points: [i64; 2]) -> Value {
    if profile.id != "basketball" {
        return Value::Null;
    }
    let resets: Vec<f64> = frames.iter().flat_map(|f| f["events"].as_array().into_iter().flatten()).filter(|e| e["type"] == "shot_clock" && e["what"] == "reset").filter_map(|e| e["t"].as_f64()).collect();
    let Some((c0, clock, play)) = super::stats_players::game_clock(frames).filter(|_| resets.len() >= 20) else { return Value::Null };
    let (length, width) = (profile.field.length as f64, profile.field.width as f64);
    let at = places(frames, length, width);
    let within = |a: f64, b: f64| &at[at.partition_point(|p| p.0 < a)..at.partition_point(|p| p.0 <= b)];
    let mid = |a: f64, b: f64| median(within(a, b).iter().map(|p| p.2).collect());
    let mean = |a: f64, b: f64| median(within(a, b).iter().map(|p| p.1).collect());

    let mut st: Vec<Stretch> = Vec::new();
    for period in 1..=play.iter().map(|p| p.period).max().unwrap_or(0) {
        let mine: Vec<_> = play.iter().filter(|p| p.period == period).collect();
        let (a, b) = (mine[0].t0, mine[mine.len() - 1].t1);
        let mut cuts = vec![a];
        cuts.extend(resets.iter().copied().filter(|t| *t > a && *t < b));
        cuts.push(b);
        for w in cuts.windows(2) {
            let (t0, t1) = (w[0], w[1]);
            let live: Vec<usize> = ((t0 - c0).ceil().max(0.0) as usize..((t1 - c0).ceil().max(0.0) as usize).min(clock.len().saturating_sub(1))).filter(|&i| clock[i] > clock[i + 1] && clock[i] - clock[i + 1] <= 2).collect();
            let (Some(first), Some(last)) = (live.first(), live.last()) else { continue };
            // a reset put right (24, then 14) is no stretch of its own
            if live.len() < 2 {
                continue;
            }
            let (first, last) = (c0 + *first as f64, c0 + *last as f64);
            let from = first.min(t1 - 2.0).max(t0);
            let end = median(live[live.len().saturating_sub(4)..].iter().filter_map(|&i| mean(c0 + i as f64 - 0.7, c0 + i as f64 + 0.7)).collect());
            let moved = |f: &dyn Fn(f64, f64) -> Option<f64>| Some(f(t1 - 0.7, t1 + 0.9)? - f(from - 0.5, from + 0.7)?);
            let way = (moved(&mid).unwrap_or(0.0) + moved(&mean).unwrap_or(0.0)) / 2.0;
            let right = (end.map_or(0.0, |x| x - length / 2.0) / 3.0 + way / 2.0).clamp(-3.0, 3.0);
            st.push(Stretch { period, t0, t1, clock: clock[((t0 - c0).max(0.0) as usize).min(clock.len() - 1)], live: live.len(), late: first - t0, stopped: t1 - last, right });
        }
    }
    let right = ends(&st);

    // a basket belongs to the last stretch that ended around the change on the board
    let mut taken = vec![false; st.len()];
    let mut scored: Vec<(usize, Team)> = Vec::new();
    for (t, team) in baskets.iter().filter(|b| b.1 != Team::Unknown) {
        if let Some(i) = (0..st.len()).rev().find(|&i| !taken[i] && (t - 8.0..=t + 1.5).contains(&st[i].t1)) {
            taken[i] = true;
            scored.push((i, *team));
        }
    }
    // ends change at half time
    let team_at = |i: usize, home_right_first: bool| if right[i] == (home_right_first == (st[i].period <= 2)) { Team::Home } else { Team::Away };
    let fits = |h: bool| scored.iter().filter(|(i, t)| team_at(*i, h) == *t).count();
    let first = fits(true) >= fits(false);
    let (fit, of) = (fits(first), scored.len());
    let check = json!({"fit": fit, "of": of});
    if of < BASKETS || (fit as f64) < FIT * of as f64 {
        return json!({"supported": false, "baskets": check});
    }

    struct Possession {
        team: Team,
        period: u32,
        clock: u16,
        t0: f64,
        t1: f64,
        live: usize,
        second: usize,
    }
    let mut list: Vec<Possession> = Vec::new();
    for (i, s) in st.iter().enumerate() {
        let team = team_at(i, first);
        match list.last_mut().filter(|p| p.team == team && p.period == s.period) {
            Some(p) => {
                let ran_on = st[i - 1].stopped <= 2.5 && s.late <= 2.5;
                // resets in quick succession belong to one scramble under the basket
                if ran_on && (st[i - 1].live > 3 || p.second == 0) {
                    p.second += 1;
                }
                p.t1 = s.t1;
                p.live += s.live;
            }
            None => list.push(Possession { team, period: s.period, clock: s.clock, t0: s.t0, t1: s.t1, live: s.live, second: 0 }),
        }
    }
    let r = |x: f64, k: f64| (x * k).round() / k;
    let sum = |team: Team, points: i64| {
        let mine: Vec<&Possession> = list.iter().filter(|p| p.team == team).collect();
        let n = mine.len().max(1) as f64;
        json!({"count": mine.len(), "seconds": r(mine.iter().map(|p| p.live).sum::<usize>() as f64 / n, 10.0),
            "second_chances": mine.iter().map(|p| p.second).sum::<usize>(), "points": points, "points_per_possession": r(points as f64 / n, 100.0)})
    };
    let key = |t: Team| if t == Team::Home { "home" } else { "away" };
    json!({
        "supported": true,
        "home": sum(Team::Home, points[0]),
        "away": sum(Team::Away, points[1]),
        "home_start": if first { "r" } else { "l" },
        "baskets": check,
        "list": list.iter().map(|p| json!({"t0": r(p.t0, 10.0), "t1": r(p.t1, 10.0), "team": key(p.team), "period": p.period, "clock": p.clock, "seconds": p.live, "second_chances": p.second})).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two periods of play. Home attacks large x first; possessions of 15 s, a basket for home in
    /// every one of its own. `stay`: possessions that go on after 15 s with the clock running.
    fn game(stay: &[usize]) -> (Vec<Value>, Vec<(f64, Team)>) {
        let (mut frames, mut baskets) = (Vec::new(), Vec::new());
        let mut t = 0.0;
        for period in 1..=4u32 {
            let (mut clock, mut right, mut k, mut left, mut home) = (600i32, true, 0usize, 15, true);
            while clock > 0 {
                // a stop every two minutes
                let stands = if clock % 120 == 60 { 40 } else { 1 };
                for i in 0..stands {
                    let mut ev = vec![json!({"type": "scoreboard", "t": t, "clock": clock})];
                    if i == stands - 1 {
                        if left == 0 {
                            left = 15;
                            ev.push(json!({"type": "shot_clock", "what": "reset", "to": 24, "t": t}));
                            let again = period == 1 && stay.contains(&k);
                            if !again {
                                if home {
                                    baskets.push((t + 2.0, Team::Home));
                                }
                                home = !home;
                                right = !right;
                            }
                            k += 1;
                        }
                        left -= 1;
                    }
                    // the way across takes five seconds
                    let far = (left as f64 - 9.0).max(0.0) / 5.0 * 16.0;
                    let end = if right == (period <= 2) { 22.0 - far } else { 6.0 + far };
                    let players: Vec<Value> = (0..10).map(|n| json!({"team": if n < 5 { "home" } else { "away" }, "state": "visible", "x": end + n as f64 * 0.4 - 2.0, "y": 7.0})).collect();
                    frames.push(json!({"t": t, "players": players, "events": ev}));
                    t += 1.0;
                }
                clock -= 1;
            }
            for i in 0..60 {
                frames.push(json!({"t": t, "players": [], "events": [{"type": "scoreboard", "t": t, "clock": 120 - i}]}));
                t += 1.0;
            }
        }
        (frames, baskets)
    }

    #[test]
    fn possessions_alternate_and_second_chances_do_not_count_twice() {
        let bb = SportProfile::basketball();
        let (f, b) = game(&[]);
        let v = possessions(&bb, &f, &b, [80, 40]);
        assert_eq!((v["supported"].as_bool(), v["home_start"].as_str()), (Some(true), Some("r")), "{v}");
        let (h, a) = (v["home"]["count"].as_i64().unwrap(), v["away"]["count"].as_i64().unwrap());
        assert_eq!((h, a), (80, 80), "{}", v["list"]);
        assert_eq!(v["home"]["points_per_possession"], 1.0);
        let (f, b) = game(&[4, 10]);
        let w = possessions(&bb, &f, &b, [80, 40]);
        assert_eq!(w["home"]["second_chances"].as_i64().unwrap() + w["away"]["second_chances"].as_i64().unwrap(), 2);
        assert_eq!(w["home"]["count"].as_i64().unwrap() + w["away"]["count"].as_i64().unwrap(), 158);
    }

    #[test]
    fn without_baskets_that_fit_nobody_is_named() {
        let bb = SportProfile::basketball();
        let (f, b) = game(&[]);
        let mixed: Vec<(f64, Team)> = b.iter().enumerate().map(|(i, x)| (x.0, if i % 2 == 0 { Team::Home } else { Team::Away })).collect();
        assert_eq!(possessions(&bb, &f, &mixed, [80, 40])["supported"], false);
        assert_eq!(possessions(&bb, &f, &b[..3], [80, 40])["supported"], false);
        assert!(possessions(&bb, &[], &b, [0, 0]).is_null());
    }
}
