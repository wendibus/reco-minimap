//! Provisional playing time in observed game-clock seconds, never wall time.
use reco_minimap::{team::Team, SubEvent, SubKind};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Default)]
struct Side {
    five: Vec<u8>,
    seconds: BTreeMap<u8, u32>,
    // slot -> (video time, observed game seconds, outgoing number)
    pending: BTreeMap<u32, (f64, u32, Option<u8>)>,
    review: bool,
}

impl Side {
    fn tick(&mut self, delta: u32) {
        for &n in &self.five {
            *self.seconds.entry(n).or_default() += delta;
        }
    }

    fn change(&mut self, e: &SubEvent, elapsed: u32) {
        if self.five.is_empty() { return; }
        if e.kind == SubKind::Possible {
            if self.pending.insert(e.slot, (e.t, elapsed, e.out_number)).is_some() {
                self.review = true;
            }
            return;
        }
        let Some((at, start, before)) = self.pending.remove(&e.slot) else {
            self.review = true;
            return;
        };
        let (Some(out), Some(incoming)) = (e.out_number, e.in_number) else {
            self.review = true;
            return;
        };
        if !(0.0..=15.0).contains(&(e.t - at)) || before != Some(out)
            || self.five.contains(&incoming) || !self.five.contains(&out) {
            self.review = true;
            return;
        }
        let correction = elapsed - start;
        let old = self.seconds.entry(out).or_default();
        if *old < correction { self.review = true; return; }
        *old -= correction;
        *self.seconds.entry(incoming).or_default() += correction;
        for n in &mut self.five {
            if *n == out { *n = incoming; }
        }
        self.five.sort_unstable();
    }

    fn report(&self) -> Value {
        if self.five.is_empty() { return Value::Null; }
        json!({"on_court":self.five, "seconds":self.seconds,
               "pending":self.pending.len(), "needs_review":self.review || !self.pending.is_empty()})
    }
}

#[derive(Default)]
pub(super) struct Minutes {
    sides: [Side; 2],
    last: Option<(f64, u32)>,
    period: Option<u32>,
    elapsed: u32,
    gaps: u32,
    paused: bool,
    rejected_since: Option<f64>,
}

impl Minutes {
    pub(super) fn seed(&mut self, team: Team, mut ns: Vec<u8>) {
        ns.sort_unstable();
        let side = &mut self.sides[usize::from(team == Team::Away)];
        for &n in &ns { side.seconds.insert(n, 0); }
        side.five = ns;
    }

    pub(super) fn clock(&mut self, t: f64, clock: Option<u32>, period: Option<u32>) {
        let Some(c) = clock.filter(|&c| c <= 600) else { return };
        if self.last.is_some_and(|(at, _)| t <= at) { return; }
        let next = matches!((self.period, period), (Some(a), Some(b)) if b > a);
        self.period = period.or(self.period);
        let Some((at, old)) = self.last.replace((t, c)) else { return };
        if next || c > old {
            // A timeout countdown may temporarily replace the game clock.
            // Resume on a recognised period start or return to the saved clock.
            if next || (old <= 2 && c >= 595) {
                for side in &mut self.sides { side.review = true; }
                self.rejected_since = None;
                self.paused = false;
                return;
            }
            if !self.paused { self.gaps += 1; }
            self.paused = true;
            self.last = Some((t, old));
            return;
        }
        let delta = old - c;
        if t - at > 3.0 || delta as f64 > (t - at).ceil() {
            if !self.paused { self.gaps += 1; }
            let since = *self.rejected_since.get_or_insert(at);
            // Recover after a real gap without billing the missing interval.
            if delta as f64 <= (t - since).ceil() {
                self.rejected_since = None;
                self.paused = false;
            } else {
                self.paused = true;
                self.last = Some((t, old));
            }
            return;
        }
        self.rejected_since = None;
        self.paused = false;
        if delta > 0 {
            self.elapsed += delta;
            for side in &mut self.sides { side.tick(delta); }
        }
    }

    pub(super) fn frame(&mut self, t: f64, events: &[SubEvent]) -> Value {
        for e in events {
            if e.team != Team::Unknown {
                self.sides[usize::from(e.team == Team::Away)].change(e, self.elapsed);
            }
        }
        for side in &mut self.sides {
            let count = side.pending.len();
            side.pending.retain(|_, v| t - v.0 <= 15.0);
            side.review |= side.pending.len() != count;
        }
        json!({"provisional":true, "observed_seconds":self.elapsed, "clock_gaps":self.gaps,
               "clock_available":!self.paused && self.last.is_some_and(|(at, _)| t - at <= 1.5),
               "home":self.sides[0].report(), "away":self.sides[1].report()})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_substitution_moves_only_game_seconds() {
        let mut m = Minutes::default();
        m.seed(Team::Home, vec![4,7,9,11,15]);
        let mut sub = SubEvent { t: 1.0, slot: 2, team: Team::Home,
            out_number: Some(7), in_number: None, kind: SubKind::Possible };
        m.clock(0.0, Some(600), Some(1));
        m.clock(1.0, Some(599), Some(1));
        m.frame(1.0, std::slice::from_ref(&sub));
        m.clock(3.0, Some(599), Some(1));
        m.clock(5.0, Some(597), Some(1));
        sub.kind = SubKind::Confirmed;
        sub.t = 5.0;
        sub.in_number = Some(24);
        let v = m.frame(5.0, &[sub]);
        assert_eq!(v["home"]["seconds"]["7"], 1);
        assert_eq!(v["home"]["seconds"]["24"], 2);
        assert_eq!(m.sides[0].seconds.values().sum::<u32>(), 15);
        assert!(v["away"].is_null());
    }

    #[test]
    fn timeout_gap_and_period_reset_do_not_add_minutes() {
        let mut m = Minutes::default();
        for (t, c) in [(0.,400),(1.,60),(2.,59),(3.,400),(10.,393),(11.,392)] {
            m.clock(t, Some(c), Some(1));
        }
        assert_eq!(m.elapsed, 1);
        m.clock(12., Some(600), Some(2));
        assert_eq!(m.elapsed, 1);
        assert!(m.frame(15., &[])["clock_available"] == false);
    }

    #[test]
    fn possible_only_leaves_five_unchanged() {
        let mut m = Minutes::default();
        m.seed(Team::Away, vec![1,2,3,4,5]);
        m.frame(1., &[SubEvent { t: 1., slot: 8, team: Team::Away,
            out_number: Some(5), in_number: None, kind: SubKind::Possible }]);
        let v = m.frame(17., &[]);
        assert_eq!(v["away"]["on_court"], json!([1,2,3,4,5]));
        assert_eq!(v["away"]["needs_review"], true);
    }
}
