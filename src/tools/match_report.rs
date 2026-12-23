//! The official match report (play-by-play) next to the video: the report knows who scored, missed,
//! fouled and came on, the video knows when and where it can be seen. The clock of the report is kept
//! by hand on a tablet and drifts from the hall clock (up to two minutes on the game measured), so the
//! two are matched through the score.
//!
//! Format: `reco-minimap-reference-events-v1` (JSON) or plain text, one event per line:
//! ```text
//! start home 4 9 12 14 15
//! 1 9:22 home 15 ft_missed
//! 1 9:08 home 4 2pt
//! 1 5:39 home 13 in
//! ```
//! Kinds: `2pt 3pt ft_made ft_missed foul fouled in out timeout`; clock `?` when unknown.

use std::collections::{BTreeMap, HashMap};

use serde_json::{json, Value};

use crate::geom::Vec2;
use crate::team::Team;

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub period: u32,
    /// Seconds left on the clock of the report.
    pub clock: Option<u32>,
    pub team: Team,
    pub number: Option<u8>,
    pub kind: String,
    /// Score after it.
    pub home: u32,
    pub away: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub home: Vec<u8>,
    pub away: Vec<u8>,
    pub events: Vec<Event>,
}

fn points(kind: &str) -> u32 {
    match kind {
        "ft_made" => 1,
        "2pt" => 2,
        "3pt" => 3,
        _ => 0,
    }
}

fn side(s: &str) -> Option<Team> {
    match s {
        "home" | "h" | "heim" => Some(Team::Home),
        "away" | "a" | "gast" => Some(Team::Away),
        _ => None,
    }
}

fn key(t: Team) -> &'static str {
    if t == Team::Away { "away" } else { "home" }
}

fn clock(s: &str) -> Option<u32> {
    let (m, s) = s.split_once(':')?;
    Some(m.trim().parse::<u32>().ok()? * 60 + s.trim().parse::<u32>().ok().filter(|s| *s < 60)?)
}

const KINDS: [&str; 9] = ["2pt", "3pt", "ft_made", "ft_missed", "foul", "fouled", "in", "out", "timeout"];

impl Report {
    pub fn parse(txt: &str) -> Result<Report, String> {
        if txt.trim_start().starts_with('{') { Self::from_json(txt) } else { Self::from_lines(txt) }
    }

    fn from_json(txt: &str) -> Result<Report, String> {
        let v: Value = serde_json::from_str(txt).map_err(|e| e.to_string())?;
        let five = |k: &str| v["starters"][k].as_array().into_iter().flatten().filter_map(|n| n.as_u64()).map(|n| n as u8).collect::<Vec<u8>>();
        let mut r = Report { home: five("home"), away: five("away"), events: Vec::new() };
        for (i, e) in v["events"].as_array().ok_or("no events")?.iter().enumerate() {
            let e = (|| {
                let a = e.as_array().filter(|a| a.len() >= 7)?;
                Some(Event {
                    period: a[0].as_u64()? as u32,
                    clock: a[1].as_str().and_then(clock),
                    team: side(a[2].as_str()?)?,
                    number: a[3].as_u64().filter(|n| *n < 100).map(|n| n as u8),
                    kind: a[4].as_str()?.to_string(),
                    home: a[5].as_u64()? as u32,
                    away: a[6].as_u64()? as u32,
                })
            })()
            .ok_or_else(|| format!("events[{i}]"))?;
            r.events.push(e);
        }
        Ok(r)
    }

    fn from_lines(txt: &str) -> Result<Report, String> {
        let mut r = Report::default();
        let (mut home, mut away) = (0, 0);
        for (i, line) in txt.lines().enumerate() {
            let w: Vec<&str> = line.split('#').next().unwrap_or("").split_whitespace().collect();
            let bad = || format!("line {}: {line}", i + 1);
            match w.as_slice() {
                [] => {}
                ["start", team, n @ ..] => {
                    let n: Vec<u8> = n.iter().map(|n| n.parse().map_err(|_| bad())).collect::<Result<_, _>>()?;
                    if side(team).ok_or_else(bad)? == Team::Home { r.home = n } else { r.away = n }
                }
                [p, c, team, n, kind] => {
                    let team = side(team).ok_or_else(bad)?;
                    if !KINDS.contains(kind) || (*c != "?" && clock(c).is_none()) {
                        return Err(bad());
                    }
                    if team == Team::Home { home += points(kind) } else { away += points(kind) }
                    let number = if *n == "-" { None } else { Some(n.parse().map_err(|_| bad())?) };
                    r.events.push(Event { period: p.parse().map_err(|_| bad())?, clock: clock(c), team, number, kind: kind.to_string(), home, away });
                }
                _ => return Err(bad()),
            }
        }
        if r.events.is_empty() { Err("no events".into()) } else { Ok(r) }
    }

    /// What does not fit together in the report itself: (index of the event, what).
    pub fn problems(&self) -> Vec<(usize, String)> {
        let mut out = Vec::new();
        let mut on = [self.home.clone(), self.away.clone()];
        let known = on.iter().all(|o| o.len() == 5);
        let (mut h, mut a) = (0, 0);
        for (i, e) in self.events.iter().enumerate() {
            let p = points(&e.kind);
            if e.team == Team::Home { h += p } else { a += p }
            if (h, a) != (e.home, e.away) {
                out.push((i, format!("score {}:{} instead of {h}:{a}", e.home, e.away)));
                (h, a) = (e.home, e.away);
            }
            let Some(n) = e.number.filter(|_| known) else { continue };
            let five = &mut on[usize::from(e.team == Team::Away)];
            match e.kind.as_str() {
                "in" if five.contains(&n) => out.push((i, format!("#{n} is on the court already"))),
                "in" => five.push(n),
                "out" if !five.contains(&n) => out.push((i, format!("#{n} was not on the court"))),
                "out" => five.retain(|x| *x != n),
                k if !five.contains(&n) => out.push((i, format!("#{n} is not on the court ({k})"))),
                _ => {}
            }
            if p > 0 && on.iter().any(|o| o.len() != 5) {
                out.push((i, format!("{} and {} players on the court", on[0].len(), on[1].len())));
            }
        }
        out
    }
}

/// Times of the events of a report in the video.
pub struct Times {
    /// Per event: video time (s), and whether it was seen on the board (else: from the clock).
    pub at: Vec<Option<(f64, bool)>>,
    /// Per period: (clock of the report, clock of the hall) where the score fits both.
    pub anchors: BTreeMap<u32, Vec<(u32, u32)>>,
}

/// `hall`: (video time, period, clock) once per second; `seen`: when the board first showed a
/// team's score.
pub fn align(r: &Report, hall: &[(f64, u32, u32)], seen: &HashMap<(Team, u32), f64>) -> Times {
    let at_time = |t: f64| hall.get(hall.partition_point(|h| h.0 <= t).checked_sub(1)?);
    let board = |e: &Event| {
        let t = *seen.get(&(e.team, if e.team == Team::Home { e.home } else { e.away }))?;
        // a moment earlier: the board changes after the basket, maybe after the period
        at_time(t).filter(|h| points(&e.kind) > 0 && h.1 == e.period).map(|h| (t, h.2))
    };
    let mut late = vec![false; r.events.len()];
    let mut anchors: BTreeMap<u32, Vec<(u32, u32)>> = BTreeMap::new();
    let periods: std::collections::BTreeSet<u32> = r.events.iter().map(|e| e.period).collect();
    for p in periods {
        let pts: Vec<(usize, i64, i64)> = r.events.iter().enumerate().filter(|(_, e)| e.period == p).filter_map(|(i, e)| Some((i, e.clock? as i64, board(e)?.1 as i64))).collect();
        let list = anchors.entry(p).or_default();
        list.push((600, 600));
        for (k, (i, c, h)) in pts.iter().enumerate() {
            // baskets put on the board late (several at once, a minute later) stand out from their neighbours
            let mut near: Vec<i64> = pts[k.saturating_sub(3)..(k + 4).min(pts.len())].iter().map(|q| q.1 - q.2).collect();
            near.sort_unstable();
            if (c - h - near[near.len() / 2]).abs() > 25 && c - h > near[near.len() / 2] {
                late[*i] = true;
            } else if list.last().is_none_or(|l| (*c as u32) < l.0 && (*h as u32) <= l.1) {
                list.push((*c as u32, *h as u32));
            }
        }
    }
    // clock of the report -> clock of the hall -> first moment the hall clock showed it
    let from_clock = |p: u32, c: u32| -> Option<f64> {
        let a = anchors.get(&p)?;
        let k = a.partition_point(|x| x.0 > c);
        let h = match (k.checked_sub(1).map(|k| a[k]), a.get(k)) {
            (Some(x), Some(y)) if x.0 > y.0 => y.1 as f64 + (c - y.0) as f64 / (x.0 - y.0) as f64 * (x.1 as f64 - y.1 as f64),
            (_, Some(y)) => y.1 as f64 + c as f64 - y.0 as f64,
            (Some(x), None) => x.1 as f64 * c as f64 / x.0.max(1) as f64,
            _ => return None,
        };
        hall.iter().find(|q| q.1 == p && q.2 as f64 <= h.round()).map(|q| q.0)
    };
    let mut at: Vec<Option<(f64, bool)>> = r.events.iter().enumerate().map(|(i, e)| board(e).filter(|_| !late[i]).map(|b| (b.0, true)).or_else(|| Some((from_clock(e.period, e.clock?)?, false)))).collect();
    // in the order of the report
    let mut last = f64::MIN;
    for t in at.iter_mut().flatten() {
        t.0 = t.0.max(last);
        last = t.0;
    }
    Times { at, anchors }
}

/// Replaces the electronic box score, playing times and substitutions of the statistics by those of
/// the report, with their times in the video. Returns how many events were found in it.
pub fn apply(stats: &mut Value, r: &Report, frames: &[Value], baskets: [Vec2; 2]) -> usize {
    let raw = super::scoreboard::readings_in(frames);
    let scores = crate::live_score::scores_of(frames, &raw, baskets);
    let mut seen: HashMap<(Team, u32), f64> = HashMap::new();
    for e in scores.iter().filter(|e| e.points > 0) {
        seen.entry((e.team, e.to)).or_insert(e.t);
    }
    let phases = super::stats_players::line_ups(frames).map(|l| l.phases).unwrap_or_default();
    let hall: Vec<(f64, u32, u32)> = raw
        .iter()
        .filter_map(|q| {
            let k = phases.partition_point(|p| p.t0 <= q.t);
            Some((q.t, phases.get(k.checked_sub(1)?)?.period, q.clock?))
        })
        .collect();
    let times = align(r, &hall, &seen);

    #[derive(Default, Clone, Copy)]
    struct Line {
        made: [i64; 3],
        missed_ft: i64,
        fouls: i64,
        pts_for: i64,
        pts_against: i64,
        secs: i64,
    }
    let mut lines: BTreeMap<(&str, u8), Line> = BTreeMap::new();
    let mut on = [r.home.clone(), r.away.clone()];
    let known = on.iter().all(|o| o.len() == 5);
    for (k, five) in ["home", "away"].iter().zip(&on) {
        five.iter().for_each(|n| { lines.entry((*k, *n)).or_default(); });
    }
    let (mut period, mut left) = (1u32, 600i64);
    let mut run = |lines: &mut BTreeMap<(&'static str, u8), Line>, on: &[Vec<u8>; 2], p: u32, c: Option<u32>| {
        let mut add = |s: i64| for (k, five) in ["home", "away"].into_iter().zip(on) {
            five.iter().for_each(|n| lines.entry((k, *n)).or_default().secs += s);
        };
        while period < p {
            add(left);
            period += 1;
            left = 600;
        }
        if let Some(c) = c.map(|c| (c as i64).min(left)) {
            add(left - c);
            left = c;
        }
    };
    let (mut made, mut other) = (Vec::new(), Vec::new());
    let mut subs: BTreeMap<&str, Vec<(u32, Option<u32>, Option<f64>, Vec<u8>, Vec<u8>)>> = BTreeMap::new();
    let at = |i: usize| times.at[i].map(|t| (t.0 * 10.0).round() / 10.0);
    for (i, e) in r.events.iter().enumerate() {
        if known {
            run(&mut lines, &on, e.period, e.clock);
        }
        let (k, p) = (key(e.team), points(&e.kind));
        if let Some(n) = e.number {
            let l = lines.entry((k, n)).or_default();
            match e.kind.as_str() {
                "ft_missed" => l.missed_ft += 1,
                "foul" => l.fouls += 1,
                _ if p > 0 => l.made[p as usize - 1] += 1,
                _ => {}
            }
        }
        if p > 0 {
            for (s, five) in ["home", "away"].into_iter().zip(&on).filter(|_| known) {
                for n in five {
                    let l = lines.entry((s, *n)).or_default();
                    *(if s == k { &mut l.pts_for } else { &mut l.pts_against }) += p as i64;
                }
            }
            made.push(json!({"t": at(i), "team": k, "points": p, "to": if e.team == Team::Home { e.home } else { e.away }, "kind": match p { 1 => "free_throw", 2 => "shot2", _ => "shot3" },
                "number": e.number, "auto": null, "checked": true, "candidates": e.number.into_iter().collect::<Vec<u8>>(), "basis": "report", "on_board": times.at[i].is_some_and(|t| t.1), "period": e.period, "report_clock": e.clock}));
        } else if e.kind == "in" || e.kind == "out" {
            let n = e.number.unwrap_or(0);
            let list = subs.entry(k).or_default();
            if list.last().is_none_or(|s| (s.0, s.1) != (e.period, e.clock)) {
                list.push((e.period, e.clock, at(i), Vec::new(), Vec::new()));
            }
            if let Some(s) = list.last_mut() {
                if e.kind == "out" { s.3.push(n) } else { s.4.push(n) }
            }
            let five = &mut on[usize::from(e.team == Team::Away)];
            five.retain(|x| *x != n);
            if e.kind == "in" { five.push(n) }
        } else {
            other.push(json!({"t": at(i), "team": k, "kind": e.kind, "number": e.number, "period": e.period, "report_clock": e.clock}));
        }
    }
    if known {
        let last = r.events.last().map(|e| e.period).unwrap_or(4);
        run(&mut lines, &on, last, Some(0));
    }
    let list = |team: &str| {
        let mut v: Vec<Value> = lines
            .iter()
            .filter(|((t, _), _)| *t == team)
            .map(|((_, n), l)| {
                json!({"number": n, "points": l.made[0] + 2 * l.made[1] + 3 * l.made[2], "ft": l.made[0], "two": l.made[1], "three": l.made[2],
                    "missed": {"ft": l.missed_ft, "two": 0, "three": 0}, "fouls": l.fouls, "seconds": l.secs,
                    "on_court": {"for": l.pts_for, "against": l.pts_against, "plus_minus": l.pts_for - l.pts_against}})
            })
            .collect();
        v.sort_by_key(|j| (-j["points"].as_i64().unwrap_or(0), -j["seconds"].as_i64().unwrap_or(0)));
        v
    };
    let end = r.events.last().map(|e| (e.home, e.away)).unwrap_or_default();
    let none = json!({"points": 0, "ft": 0, "two": 0, "three": 0, "missed": {"ft": 0, "two": 0, "three": 0}, "on_court": {"for": 0, "against": 0, "plus_minus": 0}});
    let count = made.len();
    let (home, away) = (list("home"), list("away"));
    if known && stats["players"].is_object() {
        let whole: i64 = home.iter().map(|p| p["seconds"].as_i64().unwrap_or(0)).sum::<i64>() / 5;
        for (k, v) in [("home", &home), ("away", &away)] {
            let mut v: Vec<Value> = v.iter().map(|p| json!({"number": p["number"], "seconds": p["seconds"], "share": (p["seconds"].as_f64().unwrap_or(0.0) / whole.max(1) as f64 * 1000.0).round() / 1000.0, "inferred_share": 0.0})).collect();
            v.sort_by_key(|p| -p["seconds"].as_i64().unwrap_or(0));
            stats["players"][k] = json!(v);
            stats["players"]["without_number"][k] = json!(0.0);
            stats["players"]["substitutions"][k] = subs.get(k).into_iter().flatten().map(|s| json!({"t": s.2, "period": s.0, "report_clock": s.1, "out": s.3, "in": s.4})).collect();
        }
        stats["players"]["game_seconds"] = json!(whole);
        stats["players"]["source"] = json!("report");
    }
    stats["box_score"] = json!({
        "electronic": false, "source": "report", "home": home, "away": away,
        "without_number": {"home": none, "away": none}, "team_only": {"home": 0, "away": 0},
        "points": {"home": end.0, "away": end.1}, "attempts_seen": 0, "scores": count, "made": made, "other": other,
        "clock_anchors": times.anchors, "problems": r.problems().into_iter().map(|(i, s)| json!({"event": i, "period": r.events[i].period, "clock": r.events[i].clock, "what": s})).collect::<Vec<_>>(),
    });
    times.at.iter().filter(|t| t.is_some()).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TXT: &str = "start home 4 5 6 7 8\nstart away 1 2 3 10 11\n\
        1 9:00 home 4 2pt\n1 8:00 away 10 3pt   # from the corner\n1 7:00 home 5 fouled\n1 7:00 home 9 in\n1 7:00 home 5 out\n\
        1 7:00 home 4 ft_made\n1 7:00 home 4 ft_missed\n1 5:00 away 1 2pt\n1 4:00 home 9 2pt\n2 9:00 home - timeout\n2 8:00 home 9 3pt\n";

    #[test]
    fn a_report_is_read_from_lines_and_json_alike() {
        let r = Report::parse(TXT).unwrap();
        assert_eq!((r.events.len(), r.events[10].home, r.events[10].away), (11, 8, 5));
        assert!(r.problems().is_empty(), "{:?}", r.problems());
        let ev: Vec<Value> = r.events.iter().map(|e| json!([e.period, e.clock.map(|c| format!("{}:{:02}", c / 60, c % 60)), key(e.team), e.number, e.kind, e.home, e.away])).collect();
        assert_eq!(Report::parse(&json!({"starters": {"home": r.home, "away": r.away}, "events": ev}).to_string()).unwrap(), r);
        assert!(Report::parse("1 9:00 home 4 dunk").unwrap_err().contains("line 1"));
    }

    #[test]
    fn contradictions_are_named() {
        let r = Report::parse("start home 4 5 6 7 8\nstart away 1 2 3 10 11\n1 9:00 home 9 2pt\n1 8:00 home 5 in\n").unwrap();
        assert_eq!(r.problems().iter().map(|p| p.0).collect::<Vec<_>>(), [0, 1]);
    }

    #[test]
    fn the_score_ties_the_two_clocks_together() {
        let r = Report::parse(TXT).unwrap();
        // the hall clock runs 1 s per second from t = 100; the report is 20 s behind from the third minute on
        let hall: Vec<(f64, u32, u32)> = (0..600).map(|i| (100.0 + i as f64, 1, 600 - i)).chain((0..600).map(|i| (800.0 + i as f64, 2, 600 - i))).collect();
        let seen: HashMap<(Team, u32), f64> = [((Team::Home, 2), 160.0), ((Team::Away, 3), 240.0), ((Team::Home, 3), 300.0), ((Team::Away, 5), 420.0), ((Team::Home, 5), 480.0), ((Team::Home, 8), 920.0)].into();
        let t = align(&r, &hall, &seen);
        assert_eq!(t.at[0], Some((160.0, true)));
        let sub = t.at[3].unwrap();
        assert!((sub.0 - 300.0).abs() <= 1.0 && !sub.1, "{sub:?}");
        assert!(t.at.windows(2).all(|w| w[0].unwrap().0 <= w[1].unwrap().0));
    }

    #[test]
    fn baskets_put_on_the_board_late_do_not_bend_the_clock() {
        let txt: String = (1..9).map(|k| format!("1 {}:00 home 4 2pt\n", 10 - k)).collect();
        let r = Report::parse(&txt).unwrap();
        let hall: Vec<(f64, u32, u32)> = (0..600).map(|i| (i as f64, 1, 600 - i)).collect();
        // the fourth basket (after 240 s) appears only at 290 s
        let seen: HashMap<(Team, u32), f64> = (1..9u32).map(|k| ((Team::Home, 2 * k), if k == 4 { 290.0 } else { 60.0 * k as f64 })).collect();
        let t = align(&r, &hall, &seen);
        assert_eq!((t.at[3], t.at[4]), (Some((240.0, false)), Some((300.0, true))));
    }
}
