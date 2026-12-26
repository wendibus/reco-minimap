//! Conservative backfill for a continuous basketball track. No video buffer.
use serde_json::{json, Value};
use std::collections::{BTreeMap, VecDeque};

#[derive(Default)]
struct Trail {
    last: Option<(f64, f64, f64)>,
    // Unidentified frame times and numbers already assigned to teammates.
    gaps: VecDeque<(f64, u128)>,
    prior: Option<u64>,
    run: Option<(f64, usize)>,
}

#[derive(Default)]
pub(super) struct History {
    trails: BTreeMap<(u64, u64, bool), Trail>,
}

fn number(p: &Value) -> Option<u64> {
    p["identity"]["player"]["number"].as_u64().or_else(|| p["jersey"].as_u64()).filter(|n| *n < 100)
}

fn unknown(p: &Value) -> bool {
    p["identity"]["status"] == "unknown" && p["jersey"].is_null()
        && p["identity"]["player"].is_null()
}

impl History {
    pub(super) fn observe(&mut self, frame: &Value) -> Vec<Value> {
        let mut changes = Vec::new();
        let (Some(t), Some(players)) = (frame["t"].as_f64(), frame["players"].as_array()) else {
            self.trails.clear();
            return changes;
        };
        let mut next = BTreeMap::new();
        for p in players {
            let (Some(id), Some(seg), Some(team @ ("home" | "away")), Some(x), Some(y)) =
                (p["id"].as_u64(), p["segment"].as_u64(), p["team"].as_str(), p["x"].as_f64(), p["y"].as_f64())
                else { continue };
            if !matches!(p["state"].as_str(), Some("visible" | "occluded")) || p["identity"]["status"] == "conflict" { continue; }
            let key = (id, seg, team == "home");
            let mut trail = self.trails.remove(&key).unwrap_or_default();
            if let Some((at, px, py)) = trail.last {
                let dt = t - at;
                if dt <= 0.0 || dt > 1.0 || (x-px).hypot(y-py) > 0.6 + 10.0 * dt {
                    trail = Trail::default();
                }
            }
            let mut occupied = 0u128;
            let mut ambiguous = false;
            for other in players {
                if other["id"].as_u64() == Some(id) || other["state"] == "lost" { continue; }
                if other["team"] == team {
                    if let Some(n) = number(other) { occupied |= 1u128 << n; }
                }
                if other["team"] == team || other["team"] == "none" {
                    if let (Some(a), Some(b)) = (other["x"].as_f64(), other["y"].as_f64()) {
                        ambiguous |= (x-a).hypot(y-b) < 0.85;
                    }
                }
            }
            if ambiguous { continue; }
            trail.last = Some((t,x,y));
            while trail.gaps.front().is_some_and(|g| t - g.0 > 20.0) || trail.gaps.len() >= 1200 {
                trail.gaps.pop_front();
            }
            if unknown(p) {
                trail.gaps.push_back((t, occupied));
                trail.run = None;
            } else if let Some(n) = number(p) {
                let direct = p["state"] == "visible" && p["identity"]["status"] == "candidate"
                    && p["identity"]["source"] == "read" && p["identity"]["player"]["team"] == team;
                if !direct || occupied & (1u128 << n) != 0 { continue; }
                if trail.prior.is_some_and(|old| old != n) {
                    trail.gaps.clear();
                    trail.run = None;
                }
                trail.prior = Some(n);
                let (start, count) = trail.run.unwrap_or((t, 0));
                trail.run = Some((start, count+1));
                if count+1 >= 3 && t-start >= 0.8 && !trail.gaps.is_empty() {
                    let blocked = trail.gaps.iter().any(|g| g.1 & (1u128 << n) != 0);
                    if !blocked {
                        changes.push(json!({"type":"identity_backfill","t":t,"id":id,"segment":seg,
                            "team":team,"number":n,"start":trail.gaps[0].0,
                            "end":trail.gaps.back().unwrap().0,"frames":trail.gaps.len(),
                            "source":"later_read","provisional":true}));
                    }
                    trail.gaps.clear();
                }
            } else { continue; }
            next.insert(key, trail);
        }
        // Two later readings must never fill the same teammate number
        // in overlapping historical frames, even if they arrive at different times.
        for change in &changes {
            let home = change["team"] == "home";
            let n = change["number"].as_u64().unwrap();
            let start = change["start"].as_f64().unwrap();
            let end = change["end"].as_f64().unwrap();
            for ((_, _, side), trail) in &mut next {
                if *side == home {
                    for (at, mask) in &mut trail.gaps {
                        if (start..=end).contains(&*at) { *mask |= 1u128 << n; }
                    }
                }
            }
        }
        self.trails = next;
        changes
    }
}

// Replay the same checks from the stored observations instead of trusting
// external events. Only mutate the in-memory copy used for the report.
pub(super) fn resolve(frames: &mut [Value]) -> usize {
    let mut history = History::default();
    let mut filled = 0;
    for i in 0..frames.len() {
        for change in history.observe(&frames[i]) {
            let start = change["start"].as_f64().unwrap();
            let end = change["end"].as_f64().unwrap();
            for frame in frames[..i].iter_mut().rev() {
                let Some(t) = frame["t"].as_f64() else { break };
                if t < start { break; }
                if t > end { continue; }
                for p in frame["players"].as_array_mut().into_iter().flatten() {
                    if p["id"] == change["id"] && p["segment"] == change["segment"]
                        && p["team"] == change["team"] && unknown(p) {
                        p["jersey"] = change["number"].clone();
                        p["identity"] = json!({"status":"inferred","source":"later_read",
                            "player":{"team":change["team"],"number":change["number"]}});
                        filled += 1;
                    }
                }
            }
        }
    }
    filled
}

#[cfg(test)]
mod tests {
    use super::*;
    fn frame(t: f64, n: Option<u64>) -> Value {
        let ident = match n {
            None => json!({"status":"unknown","player":null}),
            Some(k) => json!({"status":"candidate","source":"read","player":{"team":"home","number":k}}),
        };
        json!({"t":t,"players":[{"id":1,"segment":3,"team":"home","state":"visible",
            "x":2.0,"y":3.0,"jersey":n,"identity":ident}]})
    }
    fn sequence() -> Vec<Value> {
        (0..7).map(|i| frame(i as f64 * 0.5, (i >= 4).then_some(12))).collect()
    }
    #[test]
    fn fills_unknown_only_after_stability() {
        let mut frames = sequence();
        frames[1]["players"][0]["state"] = json!("occluded");
        let mut h = History::default();
        for f in &frames[..6] { assert!(h.observe(f).is_empty()); }
        let patches = h.observe(&frames[6]);
        assert_eq!(patches[0]["frames"], 4);
        assert_eq!(resolve(&mut frames), 4);
        assert_eq!(frames[1]["players"][0]["identity"]["source"], "later_read");
        assert_eq!(frames[4]["players"][0]["identity"]["source"], "read");
        assert_eq!(resolve(&mut frames), 0);
    }
    #[test]
    fn segment_conflict_crossing_and_manual_are_boundaries() {
        for case in 0..5 {
            let mut f = sequence();
            match case {
                0 => f[3]["players"][0]["segment"] = json!(4),
                1 => f[3]["players"][0]["identity"]["status"] = json!("conflict"),
                2 => f[3]["players"].as_array_mut().unwrap().push(json!({"id":2,"team":"home","x":2.1,"y":3})),
                3 => f[3]["players"][0]["identity"]["status"] = json!("manual"),
                _ => f[3]["players"][0]["team"] = json!("away"),
            }
            assert_eq!(resolve(&mut f), 0);
        }
    }
    #[test]
    fn teammate_number_and_contradiction_block_backfill() {
        let mut f = sequence();
        f[1]["players"].as_array_mut().unwrap().push(json!({"id":2,"team":"home","jersey":12,"x":9,"y":3}));
        assert_eq!(resolve(&mut f), 0);
        let mut f = sequence();
        f[0] = frame(0.0, Some(7));
        assert_eq!(resolve(&mut f), 0);
    }
    #[test]
    fn delayed_teammate_cannot_reuse_filled_number() {
        let mut f: Vec<_> = (0..10).map(|i| {
            let t = i as f64 * 0.5;
            let mut a = frame(t, (i >= 4).then_some(12));
            let mut b = frame(t, (i >= 7).then_some(12))["players"][0].clone();
            b["id"] = json!(2);
            b["x"] = json!(8.0);
            if i >= 7 { a["players"] = json!([]); }
            a["players"].as_array_mut().unwrap().push(b);
            a
        }).collect();
        assert_eq!(resolve(&mut f), 4);
        assert!(f[1]["players"][1]["jersey"].is_null());
    }

    #[test]
    fn never_reaches_further_back_than_twenty_seconds() {
        let mut f: Vec<_> = (0..=23).map(|i| frame(i as f64, (i >= 21).then_some(12))).collect();
        assert_eq!(resolve(&mut f), 18);
        assert!(f[2]["players"][0]["jersey"].is_null());
        assert_eq!(f[3]["players"][0]["jersey"], 12);
    }
}
