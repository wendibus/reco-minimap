//! `players`: say for every player on the minimap who he is – after a run, over the whole game.
//!
//! Needs the video, the recorded detections with the number readings (`run … --numbers --dets`),
//! both squads and the result to improve (`run … --json`). In short:
//!
//! 1. follow boxes while there is no doubt who is who ([`crate::persons::tracklets`]);
//! 2. the numbers read clearly in this game are the teacher of a small network ([`crate::net`]),
//!    which then recognises the players by number, hair, sleeves, shoes. Three networks, each judges
//!    only minutes it has not learnt from. What came out surely teaches a second round;
//! 3. line-up, looks and ways together decide for the whole game ([`crate::persons::solve`]);
//! 4. check: around every clear reading the pictures are hidden and the reading is asked for. If
//!    too few answers are right, the result stays as it was.
//!
//! No face recognition. The pictures lie in a temporary file that is gone when the program ends;
//! the networks are never written to disk.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::colors::lab_dist;
use super::video::Frame;
use crate::geom::Projector;
use crate::net::{self, Net, Rng, Sample, PIXELS};
use crate::persons::{self, median, Piece, Spot, Trail};
use crate::sport::SportProfile;
use crate::team::Team;
use crate::{tr, trs};

/// Steps of learning per network (64 pictures each) in the two rounds.
const STEPS: [usize; 2] = [2000, 3000];
/// Length of the blocks of the game that are learnt from or judged (s).
const BLOCK: f64 = 90.0;
/// Pictures per player at most, all else would only repeat.
const MOST: usize = 1500;
/// Probability from which a piece gets a number.
const SHOW: f32 = 0.8;
/// Control readings that have to be right, and how many there have to be.
const RIGHT: f64 = 0.75;
const CONTROLS: usize = 30;

pub struct Job<'a> {
    pub dets: &'a Path,
    pub result: &'a Path,
    pub profile: &'a SportProfile,
    pub projector: &'a dyn Projector,
    pub squads: &'a [(Team, u8)],
    /// Shirt colours as set; the clear numbers of the game overrule them.
    pub shirts: ([u8; 3], [u8; 3]),
    pub threads: usize,
    /// 1 = as measured; less for a quick try.
    pub effort: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// Control readings asked for, answered (sure enough), and right.
    pub asked: usize,
    pub answered: usize,
    pub right: usize,
    /// Numbered players per frame of play and team.
    pub shown: [f64; 2],
    /// Line-ups were known.
    pub line_ups: bool,
    /// The result was rewritten.
    pub applied: bool,
}

/// A picture to cut out: frame of the analysis, box.
#[derive(Clone, Copy, Debug)]
pub struct Want {
    pub frame: u32,
    pub t: f64,
    pub cx: f32,
    pub cy: f32,
    pub w: f32,
    pub h: f32,
}

/// Cuts out pictures (sorted by frame) and hands each over with its place in the list.
pub type Cutter<'a> = dyn FnMut(&[Want], &mut dyn FnMut(usize, &[u8]) -> Result<(), String>) -> Result<(), String> + 'a;

/// A box of the panorama as a picture for the network (area average).
pub fn cut(f: &Frame, b: &Want) -> Vec<u8> {
    let (fw, fh) = (f.w as f32, f.h as f32);
    let (x0, y0) = ((b.cx - b.w / 2.0) * fw, (b.cy - b.h / 2.0) * fh);
    let (sx, sy) = (b.w * fw / net::W as f32, b.h * fh / net::H as f32);
    // source pixels and shares for every target pixel
    let spans = |a: f32, s: f32, n: usize, max: usize| -> Vec<Vec<(usize, f32)>> {
        (0..n)
            .map(|i| {
                let (lo, hi) = (a + i as f32 * s, a + (i + 1) as f32 * s);
                let mut v: Vec<(usize, f32)> = (lo.floor() as i64..hi.ceil() as i64).map(|p| (p.clamp(0, max as i64 - 1) as usize, (hi.min(p as f32 + 1.0) - lo.max(p as f32)).max(0.0))).collect();
                let all: f32 = v.iter().map(|x| x.1).sum::<f32>().max(1e-9);
                v.iter_mut().for_each(|x| x.1 /= all);
                v
            })
            .collect()
    };
    let (xs, ys) = (spans(x0, sx, net::W, f.w), spans(y0, sy, net::H, f.h));
    let mut out = Vec::with_capacity(PIXELS);
    for y in &ys {
        for x in &xs {
            let mut c = [0f32; 3];
            for (yy, wy) in y {
                for (xx, wx) in x {
                    let p = &f.rgb[(yy * f.w + xx) * 3..][..3];
                    (0..3).for_each(|k| c[k] += p[k] as f32 * wy * wx);
                }
            }
            out.extend(c.map(|v| v.round().clamp(0.0, 255.0) as u8));
        }
    }
    out
}

/// Pictures on disk for the time of the calculation.
struct Store {
    file: File,
    path: PathBuf,
}

impl Store {
    fn new() -> Result<Self, String> {
        let path = std::env::temp_dir().join(format!("reco-minimap-{}-{:x}.tmp", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)));
        let file = File::options().read(true).write(true).create_new(true).open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        // on Unix the name can go at once: nothing stays behind, not even after a crash
        #[cfg(unix)]
        let _ = std::fs::remove_file(&path);
        Ok(Self { file, path })
    }
    fn put(&mut self, i: usize, im: &[u8]) -> Result<(), String> {
        self.file.seek(SeekFrom::Start((i * PIXELS) as u64)).and_then(|_| self.file.write_all(im)).map_err(|e| tr!("Zwischenspeicher voll oder nicht beschreibbar: {e}", "Temporary storage full or not writable: {e}", "Stockage temporaire plein ou non inscriptible : {e}", "Almacenamiento temporal lleno o sin permiso de escritura: {e}"))
    }
    fn get(&mut self, i: usize, n: usize) -> Result<Vec<u8>, String> {
        let mut v = vec![0u8; n * PIXELS];
        self.file.seek(SeekFrom::Start((i * PIXELS) as u64)).and_then(|_| self.file.read_exact(&mut v)).map_err(|e| e.to_string())?;
        Ok(v)
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Who can be on the court from `t0` to `t1`; players by their place in the squad list + 1.
struct Span {
    t0: f64,
    t1: f64,
    on: Vec<usize>,
}

struct Game {
    times: Vec<f64>,
    rate: f64,
    spots: Vec<Spot>,
    /// Clearly read numbers: spot -> player.
    reads: BTreeMap<usize, usize>,
}

fn load(job: &Job) -> Result<Game, String> {
    let file = File::open(job.dets).map_err(|e| format!("{}: {e}", job.dets.display()))?;
    let mut lines = BufReader::new(file).lines();
    let head: Value = lines.next().and_then(|l| serde_json::from_str(&l.ok()?).ok()).filter(|v: &Value| v["reco_minimap_dets"].is_number()).ok_or_else(|| tr!("{}: keine Erkennungs-Datei (erzeugen mit `run … --dets <datei>`)", "{}: not a detections file (create one with `run … --dets <file>`)", "{} : ce n'est pas un fichier de détections (en créer un avec `run … --dets <fichier>`)", "{}: no es un archivo de detecciones (créalo con `run … --dets <archivo>`)", job.dets.display()))?;
    let rate = head["fps"].as_f64().unwrap_or(25.0) / head["every"].as_f64().unwrap_or(1.0).max(1.0);
    let mut g = Game { times: Vec::new(), rate, spots: Vec::new(), reads: BTreeMap::new() };
    let (l, w) = (job.profile.field.length, job.profile.field.width);
    let tall = 45.0 / head["h"].as_f64().unwrap_or(1080.0) as f32;
    for line in lines {
        let line = line.map_err(|e| e.to_string())?;
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        let Some(t) = v["t"].as_f64() else { continue };
        let frame = g.times.len() as u32;
        g.times.push(t);
        let from = g.spots.len();
        for d in v["d"].as_array().into_iter().flatten() {
            let f = |i: usize| d[i].as_f64().unwrap_or(0.0) as f32;
            let class = d[0].as_u64();
            if !matches!(class, Some(1 | 2)) || f(5) <= tall {
                continue;
            }
            let Some(p) = job.projector.to_court(f(2), f(3) + f(5) / 2.0) else { continue };
            if p.x < -1.5 || p.x > l + 1.5 || p.y < -1.5 || p.y > w + 2.0 {
                continue;
            }
            let color = d[6].as_array().filter(|c| c.len() == 3).map(|c| [0, 1, 2].map(|i| c[i].as_u64().unwrap_or(0).min(255) as u8));
            g.spots.push(Spot { frame, cx: f(2), cy: f(3), w: f(4), h: f(5), x: p.x, y: p.y, color, referee: class == Some(2) });
        }
        for r in v["ocr"].as_array().into_iter().flatten() {
            let Some(who) = clear_number(r, job.squads) else { continue };
            let near = |a: f32, k: usize| (a as f64 - r["bbox"][k].as_f64().unwrap_or(9.0)).abs() < 1e-4;
            if let Some(i) = (from..g.spots.len()).find(|i| near(g.spots[*i].cx, 0) && near(g.spots[*i].cy, 1) && near(g.spots[*i].h, 3)) {
                g.reads.insert(i, who);
            }
        }
    }
    Ok(g)
}

/// The player a recorded reading names beyond doubt.
fn clear_number(r: &Value, squads: &[(Team, u8)]) -> Option<usize> {
    let steps = r["steps"].as_u64()? as usize;
    let probs: Vec<f32> = r["probs"].as_array()?.iter().map(|v| v.as_f64().unwrap_or(0.0) as f32).collect();
    if steps == 0 || probs.len() != steps * crate::jersey::DIGIT_CLASSES {
        return None;
    }
    let (s, conf) = crate::jersey::ctc_read(&probs, steps);
    let n = crate::jersey::parse_number(&s)?;
    if conf < if n > 9 { 0.9 } else { 0.97 } {
        return None;
    }
    let fits: Vec<usize> = (0..squads.len()).filter(|i| squads[*i].1 == n).collect();
    let team = match r["team"].as_str() {
        Some("home") => Some(Team::Home),
        Some("away") => Some(Team::Away),
        _ => None,
    };
    // one digit may be half of the other team's number, a number of both squads needs the team
    let i = if n < 10 || fits.len() > 1 { fits.into_iter().find(|i| Some(squads[*i].0) == team)? } else { *fits.first()? };
    Some(i + 1)
}

/// The shirts as they look in this game and how far a player's shirt may be from them.
struct Shirts {
    team: [[u8; 3]; 2],
    far: f32,
}

impl Shirts {
    fn learn(job: &Job, g: &Game) -> Self {
        let mut c: [Vec<[u8; 3]>; 2] = Default::default();
        for (i, who) in &g.reads {
            if let Some(rgb) = g.spots[*i].color {
                c[(job.squads[who - 1].0 == Team::Away) as usize].push(rgb);
            }
        }
        let set = [job.shirts.0, job.shirts.1];
        let mid = |v: &[[u8; 3]], k: usize| median(v.iter().map(|c| c[k] as f32).collect()) as u8;
        let team = [0, 1].map(|k| if c[k].len() >= 20 { [0, 1, 2].map(|i| mid(&c[k], i)) } else { set[k] });
        let mut d: Vec<f32> = (0..2).flat_map(|k| c[k].iter().map(move |x| lab_dist(*x, team[k])).collect::<Vec<_>>()).collect();
        d.sort_by(|a, b| a.total_cmp(b));
        let usual = d.get(d.len() * 95 / 100).copied().unwrap_or(15.0);
        Self { team, far: (1.4 * usual).clamp(18.0, 45.0) }
    }
    /// Team (0, 1) of a tracklet by its shirt; `Err(true)`: clearly neither, `Err(false)`: no colour.
    fn of(&self, g: &Game, t: &[usize]) -> Result<usize, bool> {
        let c: Vec<[u8; 3]> = t.iter().filter_map(|i| g.spots[*i].color).collect();
        if c.is_empty() {
            return Err(false);
        }
        let m = [0, 1, 2].map(|k| median(c.iter().map(|c| c[k] as f32).collect()) as u8);
        let d = [lab_dist(m, self.team[0]), lab_dist(m, self.team[1])];
        if d[0].min(d[1]) > self.far { Err(true) } else { Ok((d[1] < d[0]) as usize) }
    }
}

/// A tracklet that may be a player on the court.
struct Cand {
    t: Vec<usize>,
    span: usize,
    /// Sits or stands at the bench.
    bench: bool,
}

fn threads(job: &Job) -> usize {
    if job.threads > 0 { job.threads } else { std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4) }
}

/// Everything from the detections to the improved result. `say` gets progress 0..1 and a line; `false` stops.
pub fn run(job: &Job, cutter: &mut Cutter, say: &mut dyn FnMut(f64, &str) -> bool) -> Result<Report, String> {
    let stopped = || trs!("abgebrochen", "cancelled", "annulé", "cancelado").to_string();
    if job.squads.len() < 4 || job.squads.len() > 60 {
        return Err(trs!("beide Kader werden gebraucht (--roster-home und --roster-away)", "both squads are needed (--roster-home and --roster-away)", "les deux effectifs sont nécessaires (--roster-home et --roster-away)", "se necesitan ambas plantillas (--roster-home y --roster-away)").to_string());
    }
    let g = load(job)?;
    let mut frames = super::backfill::read_frames(job.result)?;
    let step = 1.0 / g.rate;
    if frames.len() != g.times.len() || frames.iter().zip(&g.times).any(|(f, t)| (f["t"].as_f64().unwrap_or(-9.0) - t).abs() > step / 2.0) {
        return Err(trs!("Ergebnis und Erkennungs-Datei gehören nicht zum selben Lauf", "the result and the detections file are not from the same run", "le résultat et le fichier de détections ne proviennent pas du même traitement", "el resultado y el archivo de detecciones no son del mismo proceso").to_string());
    }
    if g.reads.len() < 2 * CONTROLS {
        return Err(tr!("nur {} klar gelesene Nummern – zu wenig, um die Spieler zu lernen", "only {} clearly read numbers – too few to learn the players", "seulement {} numéros lus clairement – trop peu pour apprendre les joueurs", "solo {} dorsales leídos con claridad: muy pocos para aprender a los jugadores", g.reads.len()));
    }
    let nth = |team: Team, n: u8| job.squads.iter().position(|s| *s == (team, n)).map(|i| i + 1);
    let ups = (job.profile.id == "basketball").then(|| super::stats_players::line_ups(&frames)).flatten().filter(|l| l.home.len() == l.phases.len() && l.away.len() == l.phases.len());
    let spans: Vec<Span> = match &ups {
        Some(l) => l.phases.iter().zip(l.home.iter().zip(&l.away)).map(|(p, (h, a))| Span { t0: p.t0, t1: p.t1, on: h.iter().filter_map(|n| nth(Team::Home, *n)).chain(a.iter().filter_map(|n| nth(Team::Away, *n))).collect() }).collect(),
        None => vec![Span { t0: g.times[0], t1: g.times[g.times.len() - 1], on: (1..=job.squads.len()).collect() }],
    };
    let none = job.squads.len();
    let shirts = Shirts::learn(job, &g);
    let (length, width) = (job.profile.field.length, job.profile.field.width);
    // the side with the benches is the far one: there the feet are higher up in the picture
    let far_is_zero = {
        let mean = |low: bool| median(g.spots.iter().filter(|s| (s.y < width / 2.0) == low).map(|s| s.cy + s.h / 2.0).collect());
        mean(true) <= mean(false)
    };
    let from_far = |y: f32| if far_is_zero { y } else { width - y };

    let tracks = persons::tracklets(&g.spots);
    let least = (g.rate / 2.0).round().max(2.0) as usize;
    let long = |t: &[usize]| t.len() as f64 / g.rate;
    let mut cands: Vec<Cand> = Vec::new();
    let mut loose: Vec<usize> = Vec::new();
    for t in &tracks {
        let (a, b) = (g.times[g.spots[t[0]].frame as usize], g.times[g.spots[t[t.len() - 1]].frame as usize]);
        // the stretch of play it belongs to, or lies at most 2.5 s beside
        let mut q = spans.partition_point(|s| s.t0 <= (a + b) / 2.0).saturating_sub(1);
        if a > spans[q].t1 + 2.5 {
            q += 1;
            if spans.get(q).is_none_or(|s| b < s.t0 - 2.5) {
                continue;
            }
        } else if b < spans[q].t0 - 2.5 {
            continue;
        }
        let of = |f: &dyn Fn(&Spot) -> f32| t.iter().map(|i| f(&g.spots[*i])).collect::<Vec<f32>>();
        let (xs, ys) = (of(&|s| s.x), of(&|s| from_far(s.y)));
        let (x, y) = (median(xs.clone()), median(ys.clone()));
        if x < -0.8 || x > length + 0.8 || y < -0.1 || y > width + 1.0 {
            continue;
        }
        if t.len() < least {
            loose.extend(t);
            continue;
        }
        let spread = |v: &[f32]| {
            let m = v.iter().sum::<f32>() / v.len() as f32;
            (v.iter().map(|x| (x - m).powi(2)).sum::<f32>() / v.len() as f32).sqrt()
        };
        let bench = (y < 0.9 && long(t) > 1.5 && spread(&xs).max(spread(&ys)) < 0.25) || y < 0.25;
        cands.push(Cand { t: t.clone(), span: q, bench });
    }
    cands.sort_by_key(|c| g.spots[c.t[0]].frame);
    if cands.is_empty() {
        return Err(trs!("keine Spieler auf dem Feld gefunden", "no players found on the court", "aucun joueur trouvé sur le terrain", "no se han encontrado jugadores en el campo").to_string());
    }

    // ------------------------------------------------ which pictures?
    let gap = (g.rate / 2.0).round().max(1.0) as usize;
    let thin = |t: &[usize], gap: usize| -> Vec<usize> {
        let gap = gap.min((t.len() / 3).max(1));
        t.iter().copied().skip(gap / 2).step_by(gap).collect()
    };
    let mut wanted: Vec<usize> = cands.iter().flat_map(|c| thin(&c.t, gap)).chain(loose.iter().copied()).collect();
    // teachers from the whole video: tracklets with a clear number; and people beside the court
    let mut known: Vec<(Vec<usize>, usize)> = Vec::new();
    let inside = |s: &Spot| s.x > -0.8 && s.x < length + 0.8 && from_far(s.y) > -0.1 && from_far(s.y) < width + 1.0;
    for t in &tracks {
        let mut n: HashMap<usize, usize> = HashMap::new();
        t.iter().filter_map(|i| g.reads.get(i)).for_each(|w| *n.entry(*w).or_default() += 1);
        if let Some((who, k)) = n.iter().max_by_key(|x| (x.1, x.0)) {
            let team = (job.squads[who - 1].0 == Team::Away) as usize;
            if *k * 5 >= n.values().sum::<usize>() * 4 && shirts.of(&g, t) == Ok(team) {
                let mut v = thin(t, gap);
                v.extend(t.iter().filter(|i| g.reads.contains_key(i)));
                v.sort_unstable();
                v.dedup();
                known.push((v, who - 1));
            }
        } else if g.spots[t[t.len() / 2]].referee || (long(t) > 0.8 && inside(&g.spots[t[t.len() / 2]]) && shirts.of(&g, t) == Err(true)) {
            known.push((thin(t, gap), none));
        } else if from_far(g.spots[t[t.len() / 2]].y) < -0.1 && long(t) > 5.0 {
            known.push((thin(t, 13 * gap), none));
        }
    }
    wanted.extend(known.iter().flat_map(|k| k.0.iter().copied()));
    wanted.sort_unstable();
    wanted.dedup();
    let place: HashMap<usize, usize> = wanted.iter().enumerate().map(|(k, i)| (*i, k)).collect();
    let list: Vec<Want> = wanted.iter().map(|i| { let s = &g.spots[*i]; Want { frame: s.frame, t: g.times[s.frame as usize], cx: s.cx, cy: s.cy, w: s.w, h: s.h } }).collect();
    let mut store = Store::new()?;
    let mut done = 0usize;
    let mut have = vec![false; list.len()];
    let text = trs!("Bilder der Spieler werden ausgeschnitten …", "Cutting out pictures of the players …", "Découpage des images des joueurs …", "Recortando imágenes de los jugadores …");
    cutter(&list, &mut |k, im| {
        store.put(k, im)?;
        have[k] = true;
        done += 1;
        if done % 500 == 0 && !say(0.25 * done as f64 / list.len() as f64, text) {
            return Err(stopped());
        }
        Ok(())
    })?;
    if done * 10 < list.len() * 9 {
        return Err(tr!("nur {done} von {} Bildern im Video gefunden – passt das Video zur Erkennungs-Datei?", "only {done} of {} pictures found in the video – does the video belong to the detections file?", "seulement {done} images sur {} trouvées dans la vidéo – correspond-elle au fichier de détections ?", "solo {done} de {} imágenes encontradas en el vídeo: ¿corresponde al archivo de detecciones?", list.len()));
    }

    // ------------------------------------------------ learn, decide, learn from that, decide
    let n = threads(job);
    let fold = |k: usize| (list[k].t / BLOCK) as usize % 3;
    let mut like: Vec<Vec<f32>> = Vec::new();
    let mut posts: Vec<Vec<f32>> = Vec::new();
    // pictures (by place) with their class and whether the number was read on them
    let mut lessons: BTreeMap<usize, (usize, bool)> = known.iter().flat_map(|(v, c)| v.iter().map(|i| (place[i], (*c, g.reads.contains_key(i)))).collect::<Vec<_>>()).collect();
    let mut rng = Rng::new(17);
    for (round, steps) in STEPS.iter().enumerate() {
        let steps = ((*steps as f64 * job.effort) as usize).max(50);
        // not too many of one player
        let mut by: Vec<Vec<(usize, bool)>> = vec![Vec::new(); none + 1];
        lessons.iter().filter(|(k, _)| have[**k]).for_each(|(k, (c, hard))| by[*c].push((*k, *hard)));
        for v in by.iter_mut() {
            while v.len() > MOST {
                let i = rng.below(v.len());
                // readings are worth more than their surroundings
                if !v[i].1 || rng.unit() < 0.1 {
                    v.swap_remove(i);
                }
            }
            v.sort_unstable();
        }
        let mut chosen: Vec<(usize, usize, bool)> = by.iter().enumerate().flat_map(|(c, v)| v.iter().map(move |(k, h)| (*k, c, *h))).collect();
        chosen.sort_unstable();
        let mut images = Vec::with_capacity(chosen.len() * PIXELS);
        for c in &chosen {
            images.extend(store.get(c.0, 1)?);
        }
        let mut nets: Vec<Net> = Vec::new();
        let base = 0.25 + 0.35 * round as f64;
        for f in 0..3 {
            let mut count = vec![0usize; none + 1];
            chosen.iter().filter(|c| fold(c.0) != f).for_each(|c| count[c.1] += 1);
            let s: Vec<Sample> = chosen.iter().enumerate().filter(|(_, c)| fold(c.0) != f).map(|(i, c)| Sample { image: i, class: c.1, weight: if c.2 { 2.0 } else { 1.0 } / (count[c.1] as f32 + 50.0).sqrt() }).collect();
            let label = tr!("Die Spieler dieses Spiels werden gelernt (Runde {}, Teil {}) …", "Learning the players of this game (round {}, part {}) …", "Apprentissage des joueurs de ce match (tour {}, partie {}) …", "Aprendiendo a los jugadores de este partido (ronda {}, parte {}) …", round + 1, f + 1);
            let net = net::train(&images, &s, none + 1, steps, 100 * round as u64 + f as u64, n, &mut |k| k % 20 != 0 || say(base + 0.09 * (f as f64 + k as f64 / steps as f64), &label)).ok_or_else(stopped)?;
            nets.push(net);
        }
        drop(images);
        // every picture is judged by the network that did not learn from its minutes
        like = Vec::with_capacity(list.len());
        const PART: usize = 4096;
        for a in (0..list.len()).step_by(PART) {
            let m = PART.min(list.len() - a);
            // the end of the file may be missing if the last pictures are
            let m = m - (a..a + m).rev().take_while(|k| !have[*k]).count();
            if m == 0 {
                like.resize(list.len().min(a + PART), Vec::new());
                continue;
            }
            let im = store.get(a, m)?;
            let mut part: Vec<Vec<f32>> = vec![Vec::new(); m];
            for (f, net) in nets.iter().enumerate() {
                let own: Vec<usize> = (0..m).filter(|k| have[a + k] && fold(a + k) == f).collect();
                let sub: Vec<u8> = own.iter().flat_map(|k| im[k * PIXELS..(k + 1) * PIXELS].iter().copied()).collect();
                for (k, p) in own.into_iter().zip(net.predict(&sub, n)) {
                    part[k] = p.into_iter().map(f32::exp).collect();
                }
            }
            like.extend(part);
            like.resize(list.len().min(a + PART), Vec::new());
            if !say(base + 0.27 + 0.05 * a as f64 / list.len() as f64, trs!("Bilder werden beurteilt …", "Judging the pictures …", "Évaluation des images …", "Evaluando las imágenes …")) {
                return Err(stopped());
            }
        }
        posts = decide(job, &g, &cands, &spans, &like, &place, true, if round == 0 { 1 } else { 3 });
        if round == 0 {
            // what is sure now teaches the second round
            let mut next: BTreeMap<usize, (usize, bool)> = BTreeMap::new();
            for (c, p) in cands.iter().zip(&posts) {
                let (k, sure) = best(p);
                let shirt = shirts.of(&g, &c.t);
                let class = if shirt == Err(true) && c.t.len() > least {
                    none
                } else if k > 0 && sure > 0.96 && !c.bench && shirt == Ok((job.squads[k - 1].0 == Team::Away) as usize) {
                    k - 1
                } else {
                    continue;
                };
                c.t.iter().filter_map(|i| place.get(i)).for_each(|i| { next.insert(*i, (class, false)); });
            }
            for (v, c) in &known {
                for i in v.iter().filter(|i| have[place[*i]]) {
                    let e = next.entry(place[i]).or_insert((*c, false));
                    if e.0 == *c {
                        e.1 = g.reads.contains_key(i);
                    }
                }
            }
            lessons = next;
        }
    }

    // ------------------------------------------------ would it have known the readings?
    let mut rep = Report { line_ups: ups.is_some(), ..Report::default() };
    let hidden: Vec<Vec<f32>> = {
        let mut like = like.clone();
        for c in &cands {
            let read: Vec<u32> = c.t.iter().filter(|i| g.reads.contains_key(i)).map(|i| g.spots[*i].frame).collect();
            for i in &c.t {
                if read.iter().any(|f| f.abs_diff(g.spots[*i].frame) as f64 <= g.rate) {
                    if let Some(k) = place.get(i) {
                        like[*k].clear();
                    }
                }
            }
        }
        decide(job, &g, &cands, &spans, &like, &place, false, 2)
    };
    for (c, p) in cands.iter().zip(&hidden) {
        let (k, sure) = best(p);
        let s = &spans[c.span];
        for i in &c.t {
            let t = g.times[g.spots[*i].frame as usize];
            let Some(who) = g.reads.get(i).filter(|w| s.on.contains(w) && s.t0 <= t && t <= s.t1) else { continue };
            rep.asked += 1;
            if k > 0 && sure >= SHOW {
                rep.answered += 1;
                rep.right += (k == *who) as usize;
            }
        }
    }
    if rep.answered < CONTROLS || (rep.right as f64) < RIGHT * rep.answered as f64 {
        return Ok(rep);
    }
    say(0.97, trs!("Ergebnis wird geschrieben …", "Writing the result …", "Écriture du résultat …", "Escribiendo el resultado …"));
    let who = arrange(job, &g, &cands, &spans, &posts, &like, &place, &from_far, &shirts);
    rep.shown = write(job, &g, &mut frames, &spans, &who, ups.is_some());
    if let Some(l) = &ups {
        // the numbers follow from the line-ups: they must not be evidence for them again
        frames[0]["line_ups"] = l.phases.iter().zip(l.home.iter().zip(&l.away)).map(|(p, (h, a))| json!({"t0": p.t0, "t1": p.t1, "home": h, "away": a})).collect();
    }
    frames[0]["players_check"] = json!({"asked": rep.asked, "answered": rep.answered, "right": rep.right});
    super::backfill::write_frames(job.result, &frames)?;
    rep.applied = true;
    Ok(rep)
}

fn best(p: &[f32]) -> (usize, f32) {
    p.iter().copied().enumerate().fold((0, 0.0), |m, (i, v)| if v > m.1 { (i, v) } else { m })
}

/// All pieces of the game together. `read`: the clear readings speak, too.
#[allow(clippy::too_many_arguments)]
fn decide(job: &Job, g: &Game, cands: &[Cand], spans: &[Span], like: &[Vec<f32>], place: &HashMap<usize, usize>, read: bool, chains: usize) -> Vec<Vec<f32>> {
    let s = job.squads.len();
    let floor = 0.06 / (s + 1) as f32;
    let pieces: Vec<Piece> = cands
        .iter()
        .map(|c| {
            let mut e = vec![0f32; s + 1];
            let seen: Vec<&Vec<f32>> = c.t.iter().filter_map(|i| place.get(i)).map(|k| &like[*k]).filter(|v| !v.is_empty()).collect();
            if !seen.is_empty() {
                for v in &seen {
                    e.iter_mut().zip(v.iter()).for_each(|(e, p)| *e += (p * 0.94 + floor).ln());
                }
                // pictures of the same moment repeat each other
                let w = (2.1 * c.t.len() as f32 / g.rate as f32).min(8.0) / seen.len() as f32;
                e.iter_mut().for_each(|e| *e *= w);
            }
            if read {
                c.t.iter().filter_map(|i| g.reads.get(i)).for_each(|w| e[w - 1] += 2.5);
            }
            let on = &spans[c.span].on;
            let cost = std::iter::once(1.5 - e[s]).chain((0..s).map(|k| if on.contains(&(k + 1)) { 0.0 } else { 5.0 } - e[k])).collect();
            let t = |i: usize| g.times[g.spots[i].frame as usize];
            Piece { t0: t(c.t[0]), t1: t(c.t[c.t.len() - 1]), from: persons::end_of(&g.spots, &c.t, false), to: persons::end_of(&g.spots, &c.t, true), cost }
        })
        .collect();
    persons::solve(&pieces, chains, 170)
}

/// A dot of the new minimap.
struct Dot {
    /// Index of the team (0 home, 1 away) and the player (0: unknown).
    team: usize,
    who: usize,
    /// Number of the piece or section.
    key: usize,
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    seen: bool,
}

/// The dots of every frame of play.
#[allow(clippy::too_many_arguments)]
fn arrange(job: &Job, g: &Game, cands: &[Cand], spans: &[Span], posts: &[Vec<f32>], like: &[Vec<f32>], place: &HashMap<usize, usize>, from_far: &dyn Fn(f32) -> f32, shirts: &Shirts) -> Vec<Vec<Dot>> {
    let team_of = |k: usize| (job.squads[k - 1].0 == Team::Away) as usize;
    let mut out: Vec<Vec<Dot>> = (0..g.times.len()).map(|_| Vec::new()).collect();
    let span_of = |f: u32| {
        let t = g.times[f as usize];
        spans[..spans.partition_point(|s| s.t0 <= t)].last().filter(|s| t <= s.t1)
    };
    // surest pieces first: a player is at one place at a time
    let mut order: Vec<(usize, usize, f32)> = cands.iter().zip(posts).enumerate().filter(|(_, (c, _))| !c.bench).map(|(i, (_, p))| { let (k, v) = best(p); (i, k, v) }).filter(|x| x.1 > 0 && x.2 >= SHOW).collect();
    let named: std::collections::HashSet<usize> = order.iter().map(|o| o.0).collect();
    order.sort_by(|a, b| (b.2 * cands[b.0].t.len() as f32).total_cmp(&(a.2 * cands[a.0].t.len() as f32)).then(a.0.cmp(&b.0)));
    let mut trails: BTreeMap<usize, Trail> = BTreeMap::new();
    let mut used = vec![false; g.spots.len()];
    cands.iter().filter(|c| c.bench).flat_map(|c| &c.t).for_each(|i| used[*i] = true);
    for (i, k, _) in &order {
        let trail = trails.entry(*k).or_default();
        for j in &cands[*i].t {
            trail.entry(g.spots[*j].frame).or_insert_with(|| { used[*j] = true; (*j, true) });
        }
    }
    // the pictures of a piece speak for all of its spots
    let mut looks: HashMap<usize, Vec<f32>> = HashMap::new();
    for c in cands {
        let v: Vec<&Vec<f32>> = c.t.iter().filter_map(|i| place.get(i)).map(|k| &like[*k]).filter(|v| !v.is_empty()).collect();
        if let Some(f) = v.first() {
            let m: Vec<f32> = (0..f.len()).map(|k| v.iter().map(|p| p[k]).sum::<f32>() / v.len() as f32).collect();
            c.t.iter().for_each(|i| { looks.insert(*i, m.clone()); });
        }
    }
    let alike = |i: usize, k: usize| place.get(&i).map(|p| &like[*p]).filter(|v| !v.is_empty()).or_else(|| looks.get(&i)).map(|v| v[k - 1]);
    persons::fill(&g.spots, g.rate, &mut trails, &mut used, &|f| span_of(f).map(|s| s.on.as_slice()), &alike, (job.profile.field.length, job.profile.field.width));
    let mut add = |line: &[persons::Point], team: usize, who: usize, key: usize, max: usize| {
        for (n, p) in line.iter().enumerate() {
            let Some(s) = span_of(p.frame) else { continue };
            let here = &mut out[p.frame as usize];
            if who > 0 {
                if !s.on.contains(&who) {
                    continue;
                }
            } else if p.x < -0.3 || p.x > job.profile.field.length + 0.3 || from_far(p.y) < 0.0 || from_far(p.y) > job.profile.field.width + 0.4 || here.iter().filter(|d| d.team == team).count() >= max || here.iter().any(|d| (d.x - p.x).hypot(d.y - p.y) <= 0.8) {
                continue;
            }
            let (a, b) = (line[n.saturating_sub(1)], line[(n + 1).min(line.len() - 1)]);
            let dt = ((b.frame - a.frame).max(1) as f64 / g.rate) as f32;
            here.push(Dot { team, who, key, x: p.x, y: p.y, vx: (b.x - a.x) / dt, vy: (b.y - a.y) / dt, seen: p.seen });
        }
    };
    for (k, trail) in &trails {
        let at: Vec<(u32, f32, f32)> = trail.iter().map(|(f, s)| (*f, g.spots[s.0].x, g.spots[s.0].y)).collect();
        for (n, l) in persons::lines(&at, g.rate).iter().enumerate() {
            add(l, team_of(*k), *k, n, 0);
        }
    }
    // everybody else on the court stays a dot without a number, longest pieces first
    let mut rest: Vec<usize> = (0..cands.len()).filter(|i| !named.contains(i) && !cands[*i].bench).collect();
    rest.sort_by_key(|i| (std::cmp::Reverse(cands[*i].t.len()), *i));
    let size = job.squads.len();
    for i in rest {
        let t = &cands[i].t;
        if t.iter().filter(|j| used[**j]).count() * 5 > t.len() * 2 || t.iter().any(|j| g.spots[*j].referee) {
            continue;
        }
        let Some(v) = looks.get(&t[0]) else { continue };
        let sum = |k: usize| (0..size).filter(|i| team_of(i + 1) == k).map(|i| v[i]).sum::<f32>();
        if v[size] > 0.4 || shirts.of(g, t) == Err(true) {
            continue;
        }
        let team = (sum(1) > sum(0)) as usize;
        let at: Vec<(u32, f32, f32)> = t.iter().map(|j| (g.spots[*j].frame, g.spots[*j].x, g.spots[*j].y)).collect();
        for l in persons::lines(&at, g.rate) {
            add(&l, team, 0, i, job.profile.team_size);
        }
    }
    out
}

/// Exchange the players of the result. Returns how many carry a number (home, away) per frame of play.
fn write(job: &Job, g: &Game, frames: &mut [Value], spans: &[Span], who: &[Vec<Dot>], ups: bool) -> [f64; 2] {
    const KEYS: [&str; 2] = ["home", "away"];
    let r2 = |v: f32| (v as f64 * 100.0).round() / 100.0;
    let play = |t: f64| spans[..spans.partition_point(|s| s.t0 <= t)].last().is_some_and(|s| t <= s.t1);
    // where the old dots were: events and the ball name them
    let old: Vec<Vec<(u64, String, f64, f64)>> = frames.iter().map(|f| f["players"].as_array().into_iter().flatten().filter_map(|p| Some((p["id"].as_u64()?, p["team"].as_str().unwrap_or("").to_string(), p["x"].as_f64()?, p["y"].as_f64()?))).collect()).collect();
    // slots that carried a clear reading lately, for the time between two stretches of play
    let mut read_at: HashMap<(u64, u64), Vec<(f64, u64)>> = HashMap::new();
    for f in frames.iter() {
        let t = f["t"].as_f64().unwrap_or(0.0);
        for p in f["players"].as_array().into_iter().flatten() {
            if let (Some(n), true) = (p["read"]["number"].as_u64(), p["read"]["team"] == p["team"]) {
                read_at.entry((p["id"].as_u64().unwrap_or(0), p["segment"].as_u64().unwrap_or(0))).or_default().push((t, n));
            }
        }
    }
    // whoever the tracker saw and nobody here explains stays on the map, without a number
    let kept: Vec<Vec<u64>> = frames
        .iter()
        .enumerate()
        .map(|(i, f)| {
            if !play(g.times[i]) {
                return Vec::new();
            }
            let mut n = [0, 1].map(|k| who[i].iter().filter(|d| d.team == k).count());
            let mut v = Vec::new();
            for p in f["players"].as_array().into_iter().flatten().filter(|p| p["state"] == "visible") {
                let (Some(slot), Some(x), Some(y), Some(k)) = (p["id"].as_u64(), p["x"].as_f64(), p["y"].as_f64(), KEYS.iter().position(|k| p["team"] == *k)) else { continue };
                let (l, w) = (job.profile.field.length as f64, job.profile.field.width as f64);
                if n[k] < job.profile.team_size && x > 0.2 && x < l - 0.2 && y > 0.5 && y < w - 0.2 && who[i].iter().all(|d| (d.x as f64 - x).hypot(d.y as f64 - y) > 1.2) {
                    n[k] += 1;
                    v.push(slot);
                }
            }
            v
        })
        .collect();
    const KEPT: u64 = 100_000;
    let id = |d: &Dot| if d.who > 0 { d.who as u64 } else { 1000 + d.key as u64 };
    // the new dot in the place of an old one
    let new_id = |i: usize, slot: u64| -> Option<u64> {
        if kept[i].contains(&slot) {
            return Some(KEPT + slot);
        }
        let (_, team, x, y) = old[i].iter().find(|o| o.0 == slot)?;
        who[i].iter().filter(|d| KEYS[d.team] == team).map(|d| ((d.x as f64 - x).hypot(d.y as f64 - y), d)).filter(|x| x.0 < 1.5).min_by(|a, b| a.0.total_cmp(&b.0)).map(|x| id(x.1))
    };
    let at = |t: f64| g.times.partition_point(|x| *x < t - 0.5 / g.rate).min(g.times.len() - 1);
    let (mut shown, mut n) = ([0usize; 2], 0usize);
    for (i, f) in frames.iter_mut().enumerate() {
        let t = g.times[i];
        for e in f["events"].as_array_mut().into_iter().flatten() {
            let j = e["t"].as_f64().map_or(i, at);
            if !play(g.times[j]) {
                continue;
            }
            for k in ["actor", "slot"] {
                if let Some(s) = e[k].as_u64() {
                    e[k] = json!(new_id(j, s));
                }
            }
        }
        if !play(t) {
            // no telling who is who here, except where a number was read a moment ago
            if ups {
                for p in f["players"].as_array_mut().into_iter().flatten() {
                    let key = (p["id"].as_u64().unwrap_or(0), p["segment"].as_u64().unwrap_or(0));
                    let own = p["jersey"].as_u64();
                    if own.is_some() && p["identity"]["status"] != "manual" && !read_at.get(&key).is_some_and(|v| v.iter().any(|r| (r.0 - t).abs() <= 3.0 && Some(r.1) == own)) {
                        p["identity"] = json!({"status": "unknown", "player": null, "source": null});
                        p["jersey"] = Value::Null;
                    }
                }
            }
            continue;
        }
        n += 1;
        // clear readings stay with the frame: they are the evidence for the line-ups
        let mut reads: Vec<Value> = f["reads"].as_array().cloned().unwrap_or_default();
        reads.extend(f["players"].as_array().into_iter().flatten().filter(|p| p["read"].is_object()).map(|p| json!({"team": p["read"]["team"], "number": p["read"]["number"], "x": p["x"], "y": p["y"]})));
        if !reads.is_empty() {
            f["reads"] = json!(reads);
        }
        if f["ball"]["state"] == "held" {
            match f["ball"]["holder"].as_u64().and_then(|h| new_id(i, h)) {
                Some(h) => f["ball"]["holder"] = json!(h),
                None => {
                    f["ball"]["holder"] = Value::Null;
                    f["ball"]["state"] = json!("unknown");
                }
            }
        }
        let stay: Vec<Value> = f["players"].as_array().into_iter().flatten().filter(|p| p["id"].as_u64().is_some_and(|s| kept[i].contains(&s))).cloned().collect();
        let mut now: Vec<Value> = who[i]
            .iter()
            .map(|d| {
                let number = (d.who > 0).then(|| job.squads[d.who - 1].1);
                shown[d.team] += number.is_some() as usize;
                json!({"id": id(d), "segment": if d.who > 0 { d.key } else { 0 }, "team": KEYS[d.team],
                    "identity": match number { Some(n) => json!({"status": "candidate", "source": "players", "player": {"team": KEYS[d.team], "number": n}}), None => json!({"status": "unknown", "source": null, "player": null}) },
                    "x": r2(d.x), "y": r2(d.y), "vx": r2(d.vx), "vy": r2(d.vy), "state": if d.seen { "visible" } else { "occluded" }, "alpha": if d.seen { 1.0 } else { 0.75 }, "jersey": number, "keeper": false})
            })
            .collect();
        now.extend(stay.into_iter().map(|mut p| {
            p["id"] = json!(KEPT + p["id"].as_u64().unwrap_or(0));
            p["identity"] = json!({"status": "unknown", "source": null, "player": null});
            p["jersey"] = Value::Null;
            if let Some(o) = p.as_object_mut() {
                o.remove("read");
            }
            p
        }));
        f["players"] = json!(now);
    }
    shown.map(|s| s as f64 / n.max(1) as f64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::{HomographyProjector, Vec2};

    fn court() -> HomographyProjector {
        let p = |x: f32, y: f32| Vec2::new(x, y);
        HomographyProjector::calibrate(&[p(0.0, 0.0), p(1.0, 0.0), p(1.0, 1.0), p(0.0, 1.0)], &[p(0.0, 0.0), p(28.0, 0.0), p(28.0, 15.0), p(0.0, 15.0)]).unwrap()
    }

    #[test]
    fn a_picture_is_cut_where_the_box_is() {
        // red block at x 100..148, y 50..178 on black: exactly one picture, no scaling
        let (w, h) = (300, 200);
        let mut rgb = vec![0u8; w * h * 3];
        for y in 50..178 {
            for x in 100..148 {
                rgb[(y * w + x) * 3] = 200;
            }
        }
        let f = Frame { w, h, rgb };
        let b = |x0: f32, y0: f32, bw: f32, bh: f32| Want { frame: 0, t: 0.0, cx: (x0 + bw / 2.0) / 300.0, cy: (y0 + bh / 2.0) / 200.0, w: bw / 300.0, h: bh / 200.0 };
        let im = cut(&f, &b(100.0, 50.0, 48.0, 128.0));
        assert_eq!(im.len(), PIXELS);
        assert!(im.chunks(3).all(|p| p[0] >= 199 && p[1] == 0));
        // twice as wide, and over the edge of the picture: still the right size
        let im = cut(&f, &b(76.0, 50.0, 96.0, 128.0));
        assert!(im[0] == 0 && im[24 * 3] >= 199);
        assert_eq!(cut(&f, &b(280.0, 150.0, 60.0, 90.0)).len(), PIXELS);
    }

    #[test]
    fn only_a_number_that_names_one_player_is_a_clear_reading() {
        let sq = [(Team::Home, 7u8), (Team::Home, 12), (Team::Away, 7), (Team::Away, 30)];
        let read = |digits: &[usize], p: f64, team: &str| {
            let mut v = vec![0.0; digits.len() * 2 * crate::jersey::DIGIT_CLASSES];
            for (i, d) in digits.iter().enumerate() {
                v[i * 2 * crate::jersey::DIGIT_CLASSES + d + 1] = p;
                v[(i * 2 + 1) * crate::jersey::DIGIT_CLASSES] = 1.0;
                v[i * 2 * crate::jersey::DIGIT_CLASSES] = 1.0 - p;
            }
            json!({"steps": digits.len() * 2, "probs": v, "team": team})
        };
        assert_eq!(clear_number(&read(&[1, 2], 0.95, "away"), &sq), Some(2)); // the number says more than the shirt
        assert_eq!(clear_number(&read(&[1, 2], 0.8, "home"), &sq), None); // not clear
        assert_eq!(clear_number(&read(&[7], 0.99, "away"), &sq), Some(3)); // both have a 7
        assert_eq!(clear_number(&read(&[7], 0.99, "unknown"), &sq), None);
        assert_eq!(clear_number(&read(&[4, 4], 0.99, "home"), &sq), None); // nobody's
    }

    #[test]
    fn the_result_gets_numbers_and_nobody_is_lost() {
        let profile = SportProfile::basketball();
        let projector = court();
        let squads = [(Team::Home, 4u8), (Team::Home, 9), (Team::Away, 3), (Team::Away, 8)];
        let job = Job { dets: Path::new(""), result: Path::new(""), profile: &profile, projector: &projector, squads: &squads, shirts: ([0; 3], [255; 3]), threads: 1, effort: 1.0 };
        let old = |id: u64, team: &str, x: f64, n: Option<u64>| json!({"id": id, "segment": 2, "team": team, "x": x, "y": 7.0, "state": "visible", "jersey": n, "identity": {"status": "candidate"}, "read": {"team": team, "number": 9}});
        let mut frames: Vec<Value> = (0..3).map(|i| json!({"t": i as f64 * 0.1, "ball": {"state": "held", "holder": 5}, "events": [{"type": "scene", "t": i as f64 * 0.1, "actor": 6}],
            "players": [old(5, "home", 5.0, Some(4)), old(6, "away", 12.0, Some(3)), old(7, "away", 20.0, None)]})).collect();
        let g = Game { times: vec![0.0, 0.1, 0.2], rate: 10.0, spots: Vec::new(), reads: BTreeMap::new() };
        let dot = |team: usize, who: usize, x: f32| Dot { team, who, key: 1, x, y: 7.0, vx: 0.0, vy: 0.0, seen: true };
        // the last frame is not in play
        let spans = [Span { t0: 0.0, t1: 0.15, on: vec![1, 2, 3, 4] }];
        let who = vec![vec![dot(0, 2, 5.1), dot(1, 0, 12.2)], vec![dot(0, 2, 5.1)], Vec::new()];
        let shown = write(&job, &g, &mut frames, &spans, &who, true);
        assert_eq!(shown, [1.0, 0.0]);
        let f = &frames[0];
        assert_eq!(f["players"].as_array().unwrap().len(), 3);
        assert_eq!((f["players"][0]["jersey"].clone(), f["players"][0]["identity"]["source"].clone()), (json!(9), json!("players")));
        assert_eq!(f["ball"]["holder"], f["players"][0]["id"]);
        assert_eq!(f["events"][0]["actor"], f["players"][1]["id"]);
        assert_eq!(f["reads"].as_array().unwrap().len(), 3);
        // slot 7 was not explained by anybody: he stays, without a number
        assert_eq!((f["players"][2]["id"].clone(), f["players"][2]["jersey"].clone()), (json!(100_007), Value::Null));
        // the actor of the second frame is such a dot
        assert_eq!(frames[1]["events"][0]["actor"], json!(100_006));
        // outside play a number stays only where the same one was read just before
        assert_eq!((frames[2]["players"][0]["jersey"].clone(), frames[2]["players"][0]["id"].clone()), (Value::Null, json!(5)));
    }
}
