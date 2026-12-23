//! Additional, versioned evidence for detector replay. Cached OCR is applied
//! only to the same visible slot/segment/team AND image box ([`apply`]); changed
//! tracking rejects the evidence instead of silently assigning a number to
//! somebody else. [`apply_by_box`] lets a reading follow the picture it was read
//! from when the tracker or the team colours changed: it goes to whichever track
//! owns exactly that image box now, and is rejected if nobody does.
use super::ocr::Reading;
use crate::{
    jersey::DIGIT_CLASSES,
    team::Team,
    tracker::{Track, TrackState},
    Minimap,
};
use serde_json::{json, Value};

pub use super::models::sha256_hex as sha256;

pub fn team_key(team: Team) -> &'static str {
    match team {
        Team::Home => "home",
        Team::Away => "away",
        Team::Unknown => "unknown",
    }
}

pub fn record(track: &Track, reading: &Reading, quality: f32) -> Value {
    let b = track.bbox.unwrap();
    json!({"id":track.id,"segment":track.segment,"team":team_key(track.team),
        "bbox":[b.cx,b.cy,b.w,b.h],"steps":reading.steps,"probs":reading.probs,"quality":quality})
}

/// What a player looks like, with the image box it was taken from (hexadecimal, to keep the file small).
pub fn record_look(track: &Track, d: &[i8; crate::look::LEN]) -> Value {
    let b = track.bbox.unwrap_or_default();
    json!({"bbox": [b.cx, b.cy, b.w, b.h], "d": d.iter().map(|v| format!("{:02x}", *v as u8)).collect::<String>()})
}

/// Recorded looks go to the tracks that own exactly their image boxes now.
pub fn apply_looks(mm: &mut Minimap, records: &[Value], t: f64) {
    for r in records {
        let Some(b) = r["bbox"].as_array().filter(|b| b.len() == 4).map(|b| b.iter().map(|v| v.as_f64().unwrap_or(f64::NAN)).collect::<Vec<_>>()) else { continue };
        let Some(h) = r["d"].as_str().filter(|h| h.len() == crate::look::LEN * 2 && h.is_ascii()) else { continue };
        let mut d = [0i8; crate::look::LEN];
        if !d.iter_mut().enumerate().all(|(i, o)| u8::from_str_radix(&h[i * 2..i * 2 + 2], 16).map(|v| *o = v as i8).is_ok()) {
            continue;
        }
        let id = mm.tracker().tracks().iter().find(|tr| (tr.last_seen - t).abs() < 1e-6 && tr.bbox.is_some_and(|q| [q.cx, q.cy, q.w, q.h].iter().zip(&b).all(|(x, y)| (*x as f64 - y).abs() <= 1e-5))).map(|tr| tr.id);
        if let Some(id) = id {
            mm.add_look(id, d);
        }
    }
}

/// Returns (applied, rejected). Probabilities are kept, rather than a decoded
/// number, so replay can use a different roster without running the model again.
pub fn apply(mm: &mut Minimap, records: &[Value], t: f64) -> (usize, usize) {
    apply_to(mm, records, t, false)
}

/// Like [`apply`], but a reading whose slot changed goes to the track that owns its exact image box.
pub fn apply_by_box(mm: &mut Minimap, records: &[Value], t: f64) -> (usize, usize) {
    apply_to(mm, records, t, true)
}

fn apply_to(mm: &mut Minimap, records: &[Value], t: f64, by_box: bool) -> (usize, usize) {
    let (mut applied, mut rejected) = (0, 0);
    let mut seen = std::collections::HashSet::new();
    for r in records {
        let valid = (|| {
            let id = u32::try_from(r["id"].as_u64()?).ok()?;
            let seg = u32::try_from(r["segment"].as_u64()?).ok()?;
            if !seen.insert((id, seg)) {
                return None;
            }
            let stored: Vec<f64> = r["bbox"].as_array()?.iter().map(|v| v.as_f64().filter(|x| x.is_finite())).collect::<Option<_>>()?;
            if stored.len() != 4 {
                return None;
            }
            let owns = |tr: &&Track| {
                tr.state == TrackState::Visible
                    && (tr.last_seen - t).abs() < 1e-6
                    && tr.bbox.is_some_and(|b| [b.cx, b.cy, b.w, b.h].iter().zip(&stored).all(|(a, b)| (*a as f64 - b).abs() <= 1e-5))
            };
            let tracks = mm.tracker().tracks();
            let same = |tr: &&Track| tr.id == id && tr.segment == seg && team_key(tr.team) == r["team"].as_str().unwrap_or("");
            let tr = tracks.iter().find(|tr| same(tr) && owns(tr)).or_else(|| tracks.iter().find(|tr| by_box && !tr.referee && owns(tr)))?;
            let id = tr.id;
            let steps = usize::try_from(r["steps"].as_u64()?).ok()?;
            if steps == 0 || steps > 320 {
                return None;
            }
            let values = r["probs"].as_array()?;
            if values.len() != steps * DIGIT_CLASSES {
                return None;
            }
            let probs: Option<Vec<f32>> = values
                .iter()
                .map(|v| {
                    v.as_f64()
                        .filter(|x| x.is_finite() && (0.0..=1.0).contains(x))
                        .map(|x| x as f32)
                })
                .collect();
            Some((id, probs?, steps))
        })();
        if let Some((id, probs, steps)) = valid {
            mm.add_number_probs(id, &probs, steps);
            applied += 1;
        } else {
            rejected += 1;
        }
    }
    (applied, rejected)
}

/// Shirt colours as the numbers themselves tell them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShirtCheck {
    pub home: [u8; 3],
    pub away: [u8; 3],
    /// Clearly read numbers that belong to one squad only (home, away).
    pub samples: (usize, usize),
    /// Share of them the colours in use, and the measured ones, put into the right team.
    pub now: f32,
    pub measured: f32,
}

impl ShirtCheck {
    /// The colours in use are clearly wrong and the measured ones clearly better.
    pub fn wrong(&self) -> bool {
        self.now < 0.85 && self.measured >= 0.9 && self.measured - self.now >= 0.1
    }
}

/// Check the team colours against the numbers: a clearly read two-digit number that only one squad
/// has says which team the player is in, whatever the colour. `None` with fewer than 20 of them per
/// team. `frames`: recorded frames (`d` detections, `ocr` readings). Worn colours are taken per half
/// of the samples and judged on the other half.
pub fn shirt_check(frames: impl Iterator<Item = Value>, home: [u8; 3], away: [u8; 3], squad_home: &[u8], squad_away: &[u8]) -> Option<ShirtCheck> {
    let mut s: Vec<(bool, [u8; 3])> = Vec::new();
    for fr in frames {
        for r in fr["ocr"].as_array().into_iter().flatten() {
            let probs: Vec<f32> = r["probs"].as_array().into_iter().flatten().filter_map(|v| v.as_f64()).map(|v| v as f32).collect();
            let steps = r["steps"].as_u64().unwrap_or(0) as usize;
            if steps == 0 || probs.len() != steps * DIGIT_CLASSES {
                continue;
            }
            let (txt, conf) = crate::jersey::ctc_read(&probs, steps);
            let Some(n) = crate::jersey::parse_number(&txt).filter(|n| *n > 9 && conf >= 0.9) else { continue };
            let is_home = match (squad_home.contains(&n), squad_away.contains(&n)) {
                (true, false) => true,
                (false, true) => false,
                _ => continue,
            };
            let near = |a: &Value, b: &Value| matches!((a.as_f64(), b.as_f64()), (Some(a), Some(b)) if (a - b).abs() < 1e-5);
            let det = fr["d"].as_array().into_iter().flatten().find(|d| (0..4).all(|i| near(&d[i + 2], &r["bbox"][i])));
            if let Some(c) = det.and_then(|d| d[6].as_array()).filter(|c| c.len() == 3) {
                let ch = |i: usize| c[i].as_u64().unwrap_or(0).min(255) as u8;
                s.push((is_home, [ch(0), ch(1), ch(2)]));
            }
        }
    }
    let count = |h: bool| s.iter().filter(|x| x.0 == h).count();
    let samples = (count(true), count(false));
    if samples.0 < 20 || samples.1 < 20 {
        return None;
    }
    let median = |v: &[(bool, [u8; 3])], h: bool| {
        let mut c = [0u8; 3];
        for (i, o) in c.iter_mut().enumerate() {
            let mut x: Vec<u8> = v.iter().filter(|x| x.0 == h).map(|x| x.1[i]).collect();
            x.sort_unstable();
            *o = x.get(x.len() / 2).copied().unwrap_or(0);
        }
        c
    };
    // both teams count the same, however many numbers were read of each
    let right = |v: &[(bool, [u8; 3])], h: [u8; 3], a: [u8; 3]| {
        let share = |home: bool| {
            let t: Vec<bool> = v.iter().filter(|x| x.0 == home).map(|x| (super::colors::lab_dist(x.1, h) < super::colors::lab_dist(x.1, a)) == home).collect();
            t.iter().filter(|x| **x).count() as f32 / t.len().max(1) as f32
        };
        (share(true) + share(false)) / 2.0
    };
    let (first, second) = s.split_at(s.len() / 2);
    let cross = (right(second, median(first, true), median(first, false)) + right(first, median(second, true), median(second, false))) / 2.0;
    Some(ShirtCheck { home: median(&s, true), away: median(&s, false), samples, now: right(&s, home, away), measured: cross })
}
