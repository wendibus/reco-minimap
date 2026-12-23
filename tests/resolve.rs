use reco_minimap::{
    jersey::{reading_evidence, reading_votes, DIGIT_CLASSES},
    resolve::{resolve, Cfg, Dot, Reading},
    team::Team,
};

const SQUADS: [(Team, u8); 8] = [(Team::Home, 4), (Team::Home, 7), (Team::Home, 12), (Team::Home, 14), (Team::Away, 8), (Team::Away, 23), (Team::Away, 24), (Team::Away, 64)];

/// OCR output reading `txt`, each digit with probability `p`.
fn probs(txt: &str, p: f32) -> (Vec<f32>, usize) {
    let mut v = Vec::new();
    for c in txt.bytes() {
        let mut row = vec![(1.0 - p) / 10.0; DIGIT_CLASSES];
        row[(c - b'0') as usize + 1] = p;
        v.extend(row);
        let mut blank = vec![0.0; DIGIT_CLASSES];
        blank[0] = 1.0;
        v.extend(blank);
    }
    (v, txt.len() * 2)
}

fn reading(t: f64, id: u32, txt: &str, p: f32) -> Reading {
    let (v, n) = probs(txt, p);
    let nums: Vec<u8> = SQUADS.iter().map(|s| s.1).collect();
    let ev = reading_evidence(&v, n, &nums);
    Reading { t, id, segment: 0, evidence: SQUADS.iter().zip(ev).map(|(s, e)| (s.0, s.1, e.1)).collect(), sure: None }
}

/// Two home players whose dots meet at t = 10 s and part again.
fn meeting() -> Vec<(f64, Vec<Dot>)> {
    (0..200)
        .map(|i| {
            let t = i as f64 * 0.1;
            let d = ((t - 10.0).abs() as f32).min(8.0);
            let dot = |id, x| Dot { id, segment: 0, team: Team::Home, x, y: 7.0, visible: true };
            (t, vec![dot(1, 14.0 - d), dot(2, 14.0 + d)])
        })
        .collect()
}

#[test]
fn half_legible_readings_do_not_vote() {
    let squad = [4, 7, 12, 14];
    let (v, n) = probs("12", 0.95);
    assert_eq!(reading_votes(&v, n, &squad)[0].0, 12);
    let (v, n) = probs("12", 0.45);
    assert!(reading_votes(&v, n, &squad).is_empty());
    // a single digit: the 4 first, the 14 it may be part of behind it
    let (v, n) = probs("4", 0.95);
    let r = reading_votes(&v, n, &squad);
    assert_eq!((r[0].0, r[1].0, r.len()), (4, 14, 2));
    // nobody wears it: no vote for whoever comes closest
    let (v, n) = probs("35", 0.95);
    assert!(reading_votes(&v, n, &squad).is_empty());
}

#[test]
fn an_unnoticed_swap_in_a_scramble_is_put_right() {
    let f = meeting();
    // the dots swapped players when they met: the readings afterwards are crossed
    let r = [(2.0, 1, "12"), (3.0, 1, "12"), (3.5, 1, "12"), (4.0, 2, "14"), (5.0, 2, "14"), (5.5, 2, "14"), (15.0, 1, "14"), (16.0, 1, "14"), (16.5, 1, "14"), (17.0, 2, "12"), (18.0, 2, "12"), (18.5, 2, "12")].map(|(t, id, n)| reading(t, id, n, 0.95));
    let o = resolve(&f, &r, &SQUADS, &Cfg::default());
    let n = |i: usize, d: usize| o[i][d].map(|x| x.1);
    assert_eq!((n(10, 0), n(10, 1)), (Some(12), Some(14)));
    assert_eq!((n(190, 0), n(190, 1)), (Some(14), Some(12)));
    // a single reading is not enough to show a number
    let one = resolve(&f, &r[..1], &SQUADS, &Cfg::default());
    assert!(one.iter().flatten().all(|x| x.is_none()));
}

#[test]
fn one_misreading_does_not_change_a_player_out_in_the_open() {
    let f = meeting();
    let mut r: Vec<Reading> = [1.0, 2.0, 3.0, 5.0, 6.0].iter().map(|&t| reading(t, 1, "12", 0.95)).collect();
    r.insert(3, reading(4.0, 1, "14", 0.85));
    let o = resolve(&f, &r, &SQUADS, &Cfg::default());
    assert!((5..80).all(|i| o[i][0] == Some((Team::Home, 12))));
}

#[test]
fn a_number_is_on_one_player_at_a_time_and_nothing_is_guessed() {
    let f = meeting();
    let r = [reading(2.0, 1, "12", 0.95), reading(2.5, 1, "12", 0.95), reading(3.0, 2, "12", 0.85)];
    let o = resolve(&f, &r, &SQUADS, &Cfg::default());
    assert!(o.iter().all(|x| x[0].is_none() || x[0] != x[1]));
    let none = resolve(&f, &[], &SQUADS, &Cfg::default());
    assert!(none.iter().flatten().all(|x| x.is_none()));
    assert!(resolve(&f, &r, &[], &Cfg::default()).iter().flatten().all(|x| x.is_none()));
}

#[cfg(feature = "tools")]
#[test]
fn numbers_expose_a_wrong_shirt_colour() {
    use reco_minimap::tools::cache::shirt_check;
    use serde_json::json;
    let frame = |txt: &str, rgb: [u8; 3]| {
        let (v, n) = probs(txt, 0.96);
        json!({"t": 0.0, "d": [[1, 0.9, 0.5, 0.5, 0.02, 0.2, rgb]], "ocr": [{"id": 1, "segment": 0, "team": "home", "bbox": [0.5, 0.5, 0.02, 0.2], "steps": n, "probs": v}]})
    };
    let (navy, black, brown) = ([36, 41, 65], [34, 32, 32], [87, 59, 63]);
    let frames: Vec<_> = (0..60).map(|i| if i % 2 == 0 { frame("12", navy) } else { frame("23", black) }).collect();
    let c = shirt_check(frames.iter().cloned(), [38, 36, 52], brown, &[4, 12], &[8, 23]).unwrap();
    assert!(c.wrong(), "{c:?}");
    assert_eq!((c.home, c.away), (navy, black));
    assert!(!shirt_check(frames.iter().cloned(), navy, black, &[4, 12], &[8, 23]).unwrap().wrong());
    // the same numbers in both squads say nothing, and neither do a few readings
    assert!(shirt_check(frames.iter().cloned(), navy, brown, &[12, 23], &[12, 23]).is_none());
    assert!(shirt_check(frames.iter().take(10).cloned(), navy, brown, &[4, 12], &[8, 23]).is_none());
}

#[cfg(feature = "tools")]
#[test]
fn a_reading_follows_its_picture_when_the_slot_changed() {
    use reco_minimap::{detect::{Class, Det}, geom::{Projector, Vec2}, tools::cache, Config, Minimap};
    struct P;
    impl Projector for P {
        fn to_court(&self, u: f32, v: f32) -> Option<Vec2> {
            Some(Vec2::new(u * 28.0, v * 15.0))
        }
    }
    let mut mm = Minimap::new(Config::new([255, 0, 0], [0, 0, 255]), Box::new(P));
    let mut d = Det::new(Class::Player, 0.9, 0.4, 0.5, 0.1, 0.2);
    d.color = Some([255, 0, 0]);
    mm.process(0.0, &[d.clone()]);
    mm.process(0.1, &[d]);
    let (v, n) = probs("12", 0.95);
    let rec = |bbox: [f32; 4]| serde_json::json!({"id": 77, "segment": 5, "team": "away", "bbox": bbox, "steps": n, "probs": v});
    assert_eq!(cache::apply(&mut mm, &[rec([0.4, 0.5, 0.1, 0.2])], 0.1), (0, 1));
    assert_eq!(cache::apply_by_box(&mut mm, &[rec([0.4, 0.5, 0.1, 0.2])], 0.1), (1, 0));
    assert_eq!(cache::apply_by_box(&mut mm, &[rec([0.41, 0.5, 0.1, 0.2])], 0.1), (0, 1));
}
