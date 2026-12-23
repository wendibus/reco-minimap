//! The clock of a whole video on a small multiplexed board: a single frame shows only some digits.
use reco_minimap::scoreboard::{clock::ClockReader, Config, DetectCfg, FieldCfg, HomeSide};

const W: usize = 96;
const H: usize = 48;
const SEG: [&str; 10] = ["abcdef", "bc", "abged", "abgcd", "fgbc", "afgcd", "afgedc", "abc", "abcdefg", "abcdfg"];

fn cfg(rect: [f64; 4], gap: f64, colon: f64) -> Config {
    let f = |x: f64| FieldCfg { rect: [x, 32.0, 11.0, 10.0], digits: 2, gap_ratio: 0.4, slant: 0.0, colon: 0.0 };
    Config { frame: [W as u32, H as u32], board: None, detect: DetectCfg::default(), left_score: f(20.0), right_score: f(60.0), clock: FieldCfg { rect, digits: 4, gap_ratio: gap, slant: 0.0, colon }, period: None, home: HomeSide::Left, time: None, shot_clock: None }
}

fn draw(img: &mut [f32], x: f32, y: f32, d: usize, lvl: f32) {
    let (w, h) = (4.0f32, 9.0f32);
    for s in SEG[d].bytes() {
        let (x0, y0, x1, y1) = match s {
            b'a' => (0.5, 0.0, w - 0.5, 0.0),
            b'b' => (w, 0.7, w, h / 2.0 - 0.7),
            b'c' => (w, h / 2.0 + 0.7, w, h - 0.7),
            b'd' => (0.5, h, w - 0.5, h),
            b'e' => (0.0, h / 2.0 + 0.7, 0.0, h - 0.7),
            b'f' => (0.0, 0.7, 0.0, h / 2.0 - 0.7),
            _ => (0.5, h / 2.0, w - 0.5, h / 2.0),
        };
        for py in 0..H {
            for px in 0..W {
                let (fx, fy) = (px as f32 - x - x0, py as f32 - y - y0);
                let (vx, vy) = (x1 - x0, y1 - y0);
                let u = ((fx * vx + fy * vy) / (vx * vx + vy * vy)).clamp(0.0, 1.0);
                let d2 = (fx - u * vx).powi(2) + (fy - u * vy).powi(2);
                let v = lvl * (-d2 / 1.6).exp();
                let o = &mut img[py * W + px];
                *o = o.max(v);
            }
        }
    }
}

/// Clock value of the made-up game at second `s`: runs, stands 20 s now and then, new period from 0:00.
fn truth(start: usize, s: usize) -> usize {
    let mut c = start;
    for i in 1..=s {
        if i % 60 < 40 {
            c = if c == 0 { 600 } else { c - 1 };
        }
    }
    c
}

fn play(c: &Config, secs: usize, tune: bool) -> (usize, usize) {
    let mut r = ClockReader::new(c, W, H, [0, 0, W, H]).unwrap();
    let mut seed = 9u64;
    let mut rnd = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as f32 / (1u64 << 31) as f32
    };
    let val: Vec<usize> = (0..secs).map(|s| truth(if secs < 200 { 525 } else { 95 }, s)).collect();
    for f in 0..secs * 6 {
        let mut img = vec![0f32; W * H];
        let v = val[f / 6];
        let ds = [(v / 600, 26.0), (v / 60 % 10, 32.5), (v % 60 / 10, 42.0), (v % 10, 48.5)];
        // every frame another part of the digits, sometimes only the score row
        for (i, (d, x)) in ds.iter().enumerate() {
            if !(i == 0 && *d == 0) && rnd() < 0.45 {
                draw(&mut img, *x, 14.0, *d, 150.0);
            }
        }
        if rnd() < 0.5 {
            draw(&mut img, 26.0, 32.0, 3, 150.0);
        }
        let px: Vec<u8> = img.iter().flat_map(|v| [(30.0 + v + 8.0 * rnd()) as u8; 3]).collect();
        r.push(f as f64 / 6.0, &px);
    }
    if tune {
        let (a, b) = r.tune();
        assert!(b >= a);
    }
    let k = r.finish();
    ((5..secs - 5).filter(|&s| k.at(s as f64 + 0.5).is_some_and(|x| x.abs_diff(val[s] as u32) <= 1)).count(), secs - 10)
}

#[test]
fn the_course_is_read_although_no_frame_shows_the_whole_clock() {
    // centre lines 4 x 9 at 26 / 32.5 / 42 / 48.5: outer boxes 4.9 wide, pitch 6.5, colon gap 3
    let (ok, n) = play(&cfg([25.55, 13.2, 27.4, 10.5], 0.33, 0.61), 300, false);
    assert!(ok * 100 >= n * 92, "{ok}/{n}");
}

#[test]
#[ignore = "slow: cargo test --release --features tools -- --ignored"]
fn a_roughly_drawn_clock_frame_is_put_right() {
    // no colon gap and a frame that is too wide on the right (the dot beside the clock inside)
    let c = cfg([24.5, 13.0, 34.0, 11.0], 0.25, 0.0);
    // three minutes are little to learn the layout from (a game has forty): far better, not perfect
    let (as_drawn, n) = play(&c, 180, false);
    let (ok, _) = play(&c, 180, true);
    assert!(ok * 100 >= n * 40 && ok > 3 * as_drawn, "{as_drawn} -> {ok}/{n}");
}

#[test]
fn a_dark_board_gives_no_clock() {
    let c = cfg([25.55, 13.2, 27.4, 10.5], 0.33, 0.61);
    let mut r = ClockReader::new(&c, W, H, [0, 0, W, H]).unwrap();
    for f in 0..900 {
        r.push(f as f64 / 6.0, &vec![40 + (f % 3) as u8; W * H * 3]);
    }
    assert!(r.finish().values.is_empty());
    let mut three = c.clone();
    three.clock.digits = 2;
    assert!(ClockReader::new(&three, W, H, [0, 0, W, H]).is_none());
}
