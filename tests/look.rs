use reco_minimap::{
    look::{describe, readings, Seen, LEN},
    resolve::Reading,
    team::Team,
};

/// A figure 24 x 96: dark hair, skin, navy shirt and shorts, legs, socks and shoes in the given colours.
fn figure(socks: [u8; 3], shoes: [u8; 3], light: f32, seed: u32) -> Vec<u8> {
    let mut r = seed.wrapping_mul(2654435761) | 1;
    let mut out = Vec::new();
    for y in 0..96 {
        for x in 0..24 {
            let c: [u8; 3] = match y {
                0..=7 => [40, 32, 30],
                8..=15 => [170, 130, 110],
                16..=59 => [36, 41, 80],
                60..=71 => [165, 125, 105],
                72..=87 => socks,
                _ => shoes,
            };
            let c = if (4..20).contains(&x) { c } else { [190, 160, 110] };
            r ^= r << 13;
            r ^= r >> 17;
            r ^= r << 5;
            let n = (r % 21) as f32 - 10.0;
            out.extend(c.map(|v| (v as f32 * light + n).clamp(0.0, 255.0) as u8));
        }
    }
    out
}

const WHITE: [u8; 3] = [220, 220, 215];
const BLACK: [u8; 3] = [25, 25, 28];
const CORAL: [u8; 3] = [230, 90, 80];

#[test]
fn a_description_needs_a_picture_and_ignores_the_light() {
    assert!(describe(2, 96, &[0; 600]).is_none());
    assert!(describe(24, 96, &[0; 10]).is_none());
    let a = describe(24, 96, &figure(WHITE, CORAL, 1.0, 1)).unwrap();
    let b = describe(24, 96, &figure(WHITE, CORAL, 0.8, 2)).unwrap();
    let c = describe(24, 96, &figure(BLACK, WHITE, 1.0, 3)).unwrap();
    let d = |x: &[i8; LEN], y: &[i8; LEN]| x.iter().zip(y).map(|(a, b)| (*a as f32 - *b as f32).powi(2)).sum::<f32>();
    assert!(d(&a, &b) < 0.5 * d(&a, &c));
}

fn game(alike: bool) -> (Vec<Seen>, Vec<Reading>) {
    let (mut seen, mut read) = (Vec::new(), Vec::new());
    for i in 0..1500u32 {
        let t = i as f64 * 0.5;
        for (id, n) in [(1u32, 7u8), (2, 12), (3, 15)] {
            let (so, sh) = if alike { (WHITE, WHITE) } else { match n { 7 => (WHITE, WHITE), 12 => (BLACK, WHITE), _ => (WHITE, CORAL) } };
            let d = describe(24, 96, &figure(so, sh, 0.8 + 0.1 * (i % 5) as f32, i * 3 + id)).unwrap();
            seen.push(Seen { t, id, segment: 0, team: Team::Home, foot: 0.6, h: 0.2, d });
            if i % 19 == id {
                read.push(Reading { t, id, segment: 0, evidence: vec![(Team::Home, n, 2.0)], sure: Some((Team::Home, n)) });
            }
        }
    }
    (seen, read)
}

#[test]
fn socks_and_shoes_tell_team_mates_apart() {
    let (seen, read) = game(false);
    let r = readings(&seen, &read);
    assert!(!r.is_empty());
    let right = r.iter().filter(|x| {
        let want = [7, 12, 15][x.id as usize - 1];
        x.evidence.iter().max_by(|a, b| a.2.total_cmp(&b.2)).map(|e| e.1) == Some(want)
    });
    assert!(right.count() as f32 > 0.95 * r.len() as f32);
    assert!(r.windows(2).all(|w| w[0].t <= w[1].t));
}

#[test]
fn players_who_look_alike_are_not_told_apart() {
    let (seen, read) = game(true);
    assert!(readings(&seen, &read).is_empty());
    // and without numbers there is no teacher
    assert!(readings(&game(false).0, &[]).is_empty());
}
