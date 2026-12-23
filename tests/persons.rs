#![cfg(feature = "tools")]
//! Tracklets, the joint assignment, gaps and lines of `persons`.
use reco_minimap::persons::*;
use std::collections::BTreeMap;

fn spot(frame: u32, x: f32, y: f32) -> Spot {
    Spot { frame, cx: x / 28.0, cy: 0.5 + y / 60.0, w: 0.03, h: 0.2, x, y, color: None, referee: false }
}

#[test]
fn a_tracklet_ends_where_two_boxes_cannot_be_told_apart() {
    // two people walk towards each other, cross, and part
    let mut s = Vec::new();
    for f in 0..40u32 {
        s.push(spot(f, 5.0 + 0.2 * f as f32, 7.0));
        s.push(spot(f, 13.0 - 0.2 * f as f32, 7.0));
    }
    let t = tracklets(&s);
    assert!(t.len() >= 4, "{}", t.len());
    for x in &t {
        // even places are the first person, odd ones the second: never both in one piece
        assert!(x.iter().all(|i| i % 2 == x[0] % 2));
    }
    assert_eq!(t.iter().map(|x| x.len()).sum::<usize>(), s.len());
}

#[test]
fn a_missing_frame_ends_a_tracklet() {
    let s: Vec<Spot> = (0..10).filter(|f| *f != 5).map(|f| spot(f, 4.0, 4.0)).collect();
    assert_eq!(tracklets(&s).iter().map(|t| t.len()).collect::<Vec<_>>(), vec![5, 4]);
}

fn piece(t0: f64, t1: f64, x: f32, cost: [f32; 3]) -> Piece {
    Piece { t0, t1, from: (x, 7.0), to: (x, 7.0), cost: cost.to_vec() }
}

fn best(m: &[f32]) -> usize {
    (0..m.len()).max_by(|a, b| m[*a].total_cmp(&m[*b])).unwrap()
}

#[test]
fn the_way_and_the_other_player_decide_where_the_picture_does_not() {
    // player 1 on the left, player 2 on the right; in the middle nothing is known from the pictures
    let p = vec![
        piece(0.0, 2.0, 5.0, [6.0, -3.0, 3.0]),
        piece(0.0, 2.0, 22.0, [6.0, 3.0, -3.0]),
        piece(2.3, 4.0, 5.2, [6.0, 0.0, 0.0]),
        piece(2.3, 4.0, 21.8, [6.0, 0.0, 0.0]),
        piece(4.3, 6.0, 5.3, [6.0, -3.0, 3.0]),
        piece(4.3, 6.0, 22.1, [6.0, 3.0, -3.0]),
    ];
    let m = solve(&p, 2, 200);
    assert_eq!(m.iter().map(|m| best(m)).collect::<Vec<_>>(), vec![1, 2, 1, 2, 1, 2]);
    assert!(m[2][1] > 0.8 && m[3][2] > 0.8, "{:?}", m);
    assert_eq!(m, solve(&p, 2, 200)); // the same every time
}

#[test]
fn nobody_is_at_two_places_at_once() {
    let p = vec![piece(0.0, 5.0, 5.0, [1.0, -6.0, 5.0]), piece(0.0, 5.0, 20.0, [1.0, -2.0, 5.0])];
    let m = solve(&p, 2, 200);
    assert_eq!((best(&m[0]), best(&m[1])), (1, 0));
}

#[test]
fn a_gap_is_closed_by_whoever_stands_on_the_way() {
    let mut s = Vec::new();
    let mut trail = Trail::new();
    let mut used = Vec::new();
    for f in 0..20u32 {
        if !(8..12).contains(&f) {
            trail.insert(f, (s.len(), true));
        }
        used.push(!(8..12).contains(&f));
        s.push(spot(f, 5.0 + 0.3 * f as f32, 7.0));
        used.push(false);
        s.push(spot(f, 24.0, 3.0)); // somebody else, far away
    }
    let mut trails = BTreeMap::from([(1usize, trail)]);
    let n = fill(&s, 6.0, &mut trails, &mut used, &|_| Some(&[1]), &|_, _| None, (28.0, 15.0));
    assert_eq!(n, 4);
    assert!((8..12).all(|f| trails[&1][&f] == (f as usize * 2, false)));
}

#[test]
fn lines_are_cut_at_impossible_jumps_and_long_gaps() {
    let mut at: Vec<(u32, f32, f32)> = (0..10).map(|f| (f, 5.0, 5.0)).collect();
    at.extend((10..20).map(|f| (f, 20.0, 5.0)));
    at.extend((60..70).filter(|f| *f != 64).map(|f| (f, 20.0, 5.0)));
    let l = lines(&at, 6.0);
    assert_eq!(l.iter().map(|l| l.len()).collect::<Vec<_>>(), vec![10, 10, 10]);
    assert!(l[2].iter().all(|p| p.seen == (p.frame != 64)));
    assert!(l.iter().flatten().all(|p| (p.y - 5.0).abs() < 1e-3));
}
