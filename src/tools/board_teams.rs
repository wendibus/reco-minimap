//! Which column of the scoreboard belongs to which team? Halls differ (many put the guests on the
//! left), and a wrong setting turns the result around and gives every basket to the wrong team.
//! The players show it: the defenders stand between the ball and their basket, so right before a
//! basket the team that scores is farther away from it than the other one. At a free throw it is
//! simpler: the shooter stands alone at the line.

use serde_json::{json, Value};

use crate::geom::Vec2;
use crate::live_score::{self, Basis};

/// Baskets that speak for the columns as set and for swapped ones.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Columns {
    pub as_set: usize,
    pub swapped: usize,
}

impl Columns {
    /// Clearly the wrong way round: enough baskets and far more than chance would give
    /// (three standard deviations).
    pub fn wrong(&self) -> bool {
        let n = self.as_set + self.swapped;
        n >= 20 && self.swapped as f64 - n as f64 / 2.0 >= 1.5 * (n as f64).sqrt()
    }
}

/// Compares every basket on the board with where the teams stood right before it.
pub fn columns(frames: &[Value], baskets: [Vec2; 2]) -> Columns {
    let raw = super::scoreboard::readings_in(frames);
    let (len, wid) = ((baskets[0].x + baskets[1].x) as f64, 2.0 * baskets[0].y as f64);
    let mut c = Columns::default();
    for e in live_score::scores_of(frames, &raw, baskets).iter().filter(|e| (1..=3).contains(&e.points)) {
        if e.points == 1 {
            // whose player was at the free-throw line (clearly)?
            if let Some(home) = at_the_line(frames, e.t, baskets) {
                if home == (e.team == crate::team::Team::Home) {
                    c.as_set += 1;
                } else {
                    c.swapped += 1;
                }
            }
            continue;
        }
        let i0 = frames.partition_point(|f| f["t"].as_f64().unwrap_or(0.0) < e.t - 7.0);
        let i1 = frames.partition_point(|f| f["t"].as_f64().unwrap_or(0.0) < e.t - 1.5);
        let (mut sum, mut n) = ([0.0f64; 2], 0usize);
        for f in &frames[i0..i1.max(i0)] {
            let mut at: [Vec<(f64, f64)>; 2] = Default::default();
            for p in f["players"].as_array().into_iter().flatten().filter(|p| p["state"] == "visible") {
                let (Some(x), Some(y)) = (p["x"].as_f64(), p["y"].as_f64()) else { continue };
                let k = match p["team"].as_str() {
                    Some("home") => 0,
                    Some("away") => 1,
                    _ => continue,
                };
                if x > 0.0 && x < len && y > 0.0 && y < wid {
                    at[k].push((x, y));
                }
            }
            if at.iter().any(|a| a.len() < 3) {
                continue;
            }
            let m = at.iter().flatten().map(|p| p.0).sum::<f64>() / (at[0].len() + at[1].len()) as f64;
            let b = baskets[usize::from((m > len / 2.0) == (baskets[1].x > baskets[0].x))];
            for k in 0..2 {
                sum[k] += at[k].iter().map(|p| (p.0 - b.x as f64).hypot(p.1 - b.y as f64)).sum::<f64>() / at[k].len() as f64;
            }
            n += 1;
        }
        let d = (sum[0] - sum[1]) / n.max(1) as f64;
        if n < 8 || d.abs() < 0.5 {
            continue; // too few players seen, or a fast break: says nothing
        }
        if (d > 0.0) == (e.team == crate::team::Team::Home) {
            c.as_set += 1;
        } else {
            c.swapped += 1;
        }
    }
    c
}

/// Free throw on the board at `t`: did a home player (`true`) stand at the line before it? `None`
/// when neither team clearly did.
fn at_the_line(frames: &[Value], t: f64, baskets: [Vec2; 2]) -> Option<bool> {
    let i0 = frames.partition_point(|f| f["t"].as_f64().unwrap_or(0.0) < t - 10.0);
    let i1 = frames.partition_point(|f| f["t"].as_f64().unwrap_or(0.0) < t - 2.0);
    let fr = &frames[i0..i1.max(i0)];
    let spot = free_throw_spot(fr, baskets)?;
    let mut v = [0.0f64; 2];
    for f in fr {
        let mut best = [0.0f64; 2];
        for p in f["players"].as_array().into_iter().flatten().filter(|p| p["state"] != "lost") {
            let (Some(x), Some(y)) = (p["x"].as_f64(), p["y"].as_f64()) else { continue };
            let k = match p["team"].as_str() {
                Some("home") => 0,
                Some("away") => 1,
                _ => continue,
            };
            best[k] = best[k].max((-(x - spot.0).powi(2) / 2.0 - (y - spot.1).powi(2) / 2.0).exp());
        }
        v[0] += best[0];
        v[1] += best[1];
    }
    // of the seconds before, a good part with somebody right there
    let (lo, hi) = (v[0].min(v[1]), v[0].max(v[1]));
    (hi >= 0.1 * fr.len() as f64 && hi >= 3.0 && hi >= 2.0 * lo).then_some(v[0] > v[1])
}

/// The free-throw spot at the end of the court where the players of these frames are.
pub fn free_throw_spot(frames: &[Value], baskets: [Vec2; 2]) -> Option<(f64, f64)> {
    let (bl, br) = (baskets[0].x.min(baskets[1].x) as f64, baskets[0].x.max(baskets[1].x) as f64);
    let xs: Vec<f64> = frames.iter().flat_map(|f| f["players"].as_array().into_iter().flatten()).filter_map(|p| p["x"].as_f64()).filter(|x| *x > 0.0 && *x < bl + br).collect();
    if xs.is_empty() {
        return None;
    }
    let off = live_score::ScorerCfg::default().ft_offset as f64;
    let left = xs.iter().sum::<f64>() / (xs.len() as f64) < (bl + br) / 2.0;
    Some((if left { bl + off } else { br - off }, baskets[0].y as f64))
}

/// Home and away of every board reading exchanged.
pub fn swap(frames: &mut [Value]) {
    for e in frames.iter_mut().flat_map(|f| f["events"].as_array_mut().into_iter().flatten()).filter(|e| e["type"] == "scoreboard") {
        let (h, a) = (e["home"].take(), e["away"].take());
        e["home"] = a;
        e["away"] = h;
    }
}

/// The score events of a result again from its (corrected) board readings. A result with shooters
/// picked by hand keeps its events, one without any stays without.
fn renew_scores(frames: &mut [Value], baskets: [Vec2; 2]) -> bool {
    let old: Vec<_> = frames.iter().flat_map(|f| f["events"].as_array().into_iter().flatten()).filter_map(live_score::parse_event).collect();
    if old.is_empty() || old.iter().any(|e| e.basis == Basis::Manual) {
        return false;
    }
    let new = live_score::replay(frames, &super::scoreboard::readings_in(frames), baskets, Default::default());
    let mut k = 0;
    for f in frames.iter_mut() {
        let t = f["t"].as_f64().unwrap_or(0.0);
        let Some(ev) = f["events"].as_array_mut() else { continue };
        ev.retain(|e| e["type"] != "score");
        while k < new.len() && new[k].0 <= t {
            ev.push(json!(new[k].1.to_json()));
            k += 1;
        }
    }
    true
}

/// Checks the columns of a finished result, exchanges them when they are clearly the wrong way
/// round (unless `keep`) and brings its score events in line with the board.
pub fn settle_file(path: &std::path::Path, baskets: [Vec2; 2], keep: bool) -> Result<Columns, String> {
    let err = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let txt = std::fs::read_to_string(path).map_err(|e| err(&e))?;
    let mut frames = txt.lines().filter(|l| !l.trim().is_empty()).map(serde_json::from_str).collect::<Result<Vec<Value>, _>>().map_err(|e| err(&e))?;
    drop(txt);
    // the events carried by the result may stem from an older reading: judge by the board itself
    let had = renew_scores(&mut frames, baskets);
    let c = columns(&frames, baskets);
    let turn = c.wrong() && !keep;
    if turn {
        swap(&mut frames);
        renew_scores(&mut frames, baskets);
    }
    if turn || had {
        let mut out = String::new();
        for f in &frames {
            out.push_str(&f.to_string());
            out.push('\n');
        }
        let tmp = path.with_extension("jsonl.tmp");
        std::fs::write(&tmp, out).map_err(|e| err(&e))?;
        std::fs::rename(&tmp, path).map_err(|e| err(&e))?;
    }
    Ok(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Thirty baskets of the home team at the right basket; the board shows them in `col`.
    fn game(col: &str) -> Vec<Value> {
        let mut n = 0;
        (0..1300)
            .map(|i| {
                let t = i as f64 * 0.5;
                if i > 0 && i % 40 == 0 {
                    n += 2;
                }
                let p = |id: u64, team: &str, x: f64, y: f64| json!({"id": id, "segment": 0, "team": team, "state": "visible", "x": x, "y": y});
                let pl: Vec<Value> = (0..4).flat_map(|k| [p(k, "home", 19.0, 3.0 + 3.0 * k as f64), p(k + 5, "away", 22.5, 4.0 + 2.0 * k as f64)]).collect();
                let (h, a) = if col == "home" { (n, 0) } else { (0, n) };
                json!({"t": t, "players": pl, "events": [{"type": "scoreboard", "t": t, "home": h, "away": a, "clock": 600 - (i / 2) % 600, "period": 1}]})
            })
            .collect()
    }

    const B: [Vec2; 2] = [Vec2 { x: 1.575, y: 7.5 }, Vec2 { x: 26.425, y: 7.5 }];

    #[test]
    fn the_defence_tells_whose_basket_it_was() {
        let c = columns(&game("home"), B);
        assert!(c.as_set >= 20 && c.swapped == 0 && !c.wrong(), "{c:?}");
        let mut g = game("away");
        let c = columns(&g, B);
        assert!(c.as_set == 0 && c.wrong(), "{c:?}");
        swap(&mut g);
        assert!(!columns(&g, B).wrong());
    }

    #[test]
    fn a_few_baskets_or_a_close_vote_change_nothing() {
        assert!(!Columns { as_set: 0, swapped: 12 }.wrong());
        assert!(!Columns { as_set: 22, swapped: 33 }.wrong());
        assert!(Columns { as_set: 15, swapped: 40 }.wrong());
    }
}
