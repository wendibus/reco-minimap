//! reco-minimap: command-line tools around the minimap crate.
//!
//!   reco-minimap calibrate <video> ...   click court landmarks in the browser -> court.json
//!   reco-minimap selfcheck <video> ...   verify the RF-DETR model on your footage (text report)
//!   reco-minimap scales    <video> ...   measure player size vs. distance -> scales.json (for --tile auto)
//!   reco-minimap colors    <video> ...   find the dominant jersey colours -> teams.json
//!   reco-minimap run       <video> ...   panorama video / live feed -> minimap (+ PiP, JSON)

use reco_minimap::{tr, trs};
use std::collections::HashMap;
use std::io::Write;
use std::time::Instant;

use reco_minimap::detect::{nms, plan_tiles, Class, Det, Tile};
use reco_minimap::geom::{Field, Vec2};
use reco_minimap::sport::{SportProfile, BUILTIN_IDS};
use reco_minimap::scenes::{SceneDetector, SceneEvent, SceneKind};
use reco_minimap::tools::i18n;
use reco_minimap::tools::models;
use reco_minimap::tools::progress;
use reco_minimap::tools::ocr::{self, NumberReader};
use reco_minimap::jersey::{ctc_greedy, ctc_roster, parse_number, parse_roster};
use reco_minimap::render::{Renderer, Theme};
use reco_minimap::team::Team;
use reco_minimap::tools::calib::{self, CourtCalib};
use reco_minimap::tools::colors::{hex, kmeans, lab_dist, parse_hex, pick_teams};
use reco_minimap::tools::infer::{Ep, RfDetr, Units};
use reco_minimap::tools::live::{self, Hub};
use reco_minimap::tools::scales::{floor_points, plan_auto, plan_auto_field_roi, plan_auto_roi, Scales};
use reco_minimap::tools::video::{self, Codec, Frame, FrameReader, FrameWriter, VideoInfo};
use reco_minimap::{ball::BallState, Config, FrameState, Minimap};

/// The help text in the current language.
fn help() -> &'static str {
    match i18n::lang() {
        i18n::Lang::De => include_str!("help/de.txt"),
        i18n::Lang::En => include_str!("help/en.txt"),
        i18n::Lang::Fr => include_str!("help/fr.txt"),
        i18n::Lang::Es => include_str!("help/es.txt"),
    }
}

struct Opts {
    flags: HashMap<String, String>,
    pos: Vec<String>,
}

impl Opts {
    fn parse(args: &[String]) -> Self {
        let (mut flags, mut pos) = (HashMap::new(), Vec::new());
        let mut i = 0;
        while i < args.len() {
            if let Some(k) = args[i].strip_prefix("--") {
                if i + 1 < args.len() && !args[i + 1].starts_with("--") {
                    flags.insert(k.to_string(), args[i + 1].clone());
                    i += 1;
                } else {
                    flags.insert(k.to_string(), "true".into());
                }
            } else {
                pos.push(args[i].clone());
            }
            i += 1;
        }
        Self { flags, pos }
    }
    fn s(&self, k: &str) -> Option<&str> {
        self.flags.get(k).map(|s| s.as_str())
    }
    fn f(&self, k: &str, d: f64) -> f64 {
        self.s(k).and_then(|v| v.parse().ok()).unwrap_or(d)
    }
    fn u(&self, k: &str, d: usize) -> usize {
        self.s(k).and_then(|v| v.parse().ok()).unwrap_or(d)
    }
    fn has(&self, k: &str) -> bool {
        self.flags.contains_key(k)
    }
}

fn fail<T>(msg: impl std::fmt::Display) -> T {
    eprintln!("{}", tr!("Fehler: {msg}", "Error: {msg}", "Erreur : {msg}", "Error: {msg}"));
    std::process::exit(1)
}

/// Seconds from "90", "1:30" or "0:01:30".
fn parse_clock(s: &str) -> Option<f64> {
    let parts: Vec<f64> = s.trim().split(':').map(|p| p.trim().parse::<f64>().ok().filter(|v| *v >= 0.0)).collect::<Option<_>>()?;
    match parts.as_slice() {
        [s] => Some(*s),
        [m, s] => Some(m * 60.0 + s),
        [h, m, s] => Some(h * 3600.0 + m * 60.0 + s),
        _ => None,
    }
}

fn clock_opt(o: &Opts, key: &str) -> Option<f64> {
    o.s(key).map(|v| parse_clock(v).unwrap_or_else(|| fail(tr!("--{key} {v}: Sekunden oder min:s oder h:min:s erwartet", "--{key} {v}: expected seconds, min:s or h:min:s", "--{key} {v} : secondes, min:s ou h:min:s attendus", "--{key} {v}: se esperan segundos, min:s o h:min:s"))))
}

/// Start of the section to process (`--start`).
fn t_start(o: &Opts) -> f64 {
    clock_opt(o, "start").unwrap_or(0.0)
}

/// Length of the section: `--duration`, or up to `--end`. `None` = to the end of the video.
fn t_duration(o: &Opts) -> Option<f64> {
    if let Some(d) = clock_opt(o, "duration") {
        return Some(d).filter(|d| *d > 0.0);
    }
    let end = clock_opt(o, "end")?;
    if end <= t_start(o) {
        fail::<()>(trs!("--end muss nach --start liegen", "--end must be after --start", "--end doit être après --start", "--end debe ser posterior a --start"));
    }
    Some(end - t_start(o))
}

/// Wall-clock duration, not a time of day: hours intentionally exceed 24.
/// Round estimates to seconds before splitting so minute carries stay correct.
fn duration_hms(seconds: f64) -> String {
    if !seconds.is_finite() { return "?".into(); }
    let total = seconds.max(0.0).round() as u64;
    format!("{:02}:{:02}:{:02}", total / 3600, (total / 60) % 60, total % 60)
}

#[cfg(test)]
mod duration_tests {
    use super::duration_hms;
    #[test]
    fn duration_handles_boundaries_and_long_runs() {
        for (seconds, expected) in [(0.0,"00:00:00"),(-1.0,"00:00:00"),(59.6,"00:01:00"),(3599.6,"01:00:00"),(33250.0,"09:14:10"),(170304.0,"47:18:24"),(360001.0,"100:00:01")] {
            assert_eq!(duration_hms(seconds), expected);
        }
        assert_eq!(duration_hms(f64::NAN), "?");
        assert_eq!(duration_hms(f64::INFINITY), "?");
    }
}

fn open_info(o: &Opts, input: &str) -> VideoInfo {
    // With --size the source is not probed: ffprobe would consume a one-shot live connection (srt/rtmp listener).
    let mut info = if o.s("size").is_some() {
        VideoInfo { w: 0, h: 0, fps: 25.0, duration: None }
    } else {
        video::probe(input).unwrap_or_else(|e| fail(e))
    };
    if let Some(sz) = o.s("size") {
        let (w, h) = sz.split_once('x').unwrap_or_else(|| fail(trs!("--size erwartet WxH, z.B. 4096x1500", "--size expects WxH, e.g. 4096x1500", "--size attend LxH, p. ex. 4096x1500", "--size espera AnxAl, p. ej. 4096x1500")));
        info.w = w.parse().unwrap_or_else(|_| fail("--size"));
        info.h = h.parse().unwrap_or_else(|_| fail("--size"));
    }
    if let Some(f) = o.s("fps").and_then(|v| v.parse().ok()) {
        info.fps = f;
    }
    info
}

fn plan(o: &Opts, info: &VideoInfo) -> Vec<Tile> {
    let r: Vec<f32> = o.s("roi").map(|s| s.split(',').map(|v| v.trim().parse::<f32>().unwrap_or_else(|_| fail(trs!("--roi: vier Zahlen x0,y0,x1,y1 erwartet", "--roi: four numbers x0,y0,x1,y1 expected", "--roi : quatre nombres x0,y0,x1,y1 attendus", "--roi: se esperan cuatro números x0,y0,x1,y1")))).collect()).unwrap_or_default();
    if o.has("roi") && (r.len() != 4 || r.iter().any(|v| !v.is_finite() || *v < 0.0 || *v > 1.0) || r[2] <= r[0] || r[3] <= r[1]) {
        fail::<()>(trs!("--roi: 0 <= x0 < x1 <= 1 und 0 <= y0 < y1 <= 1 erforderlich", "--roi: 0 <= x0 < x1 <= 1 and 0 <= y0 < y1 <= 1 required", "--roi : 0 <= x0 < x1 <= 1 et 0 <= y0 < y1 <= 1 requis", "--roi: se requiere 0 <= x0 < x1 <= 1 y 0 <= y0 < y1 <= 1"));
    }
    let (x0, y0, x1, y1) = if r.len() == 4 { (r[0], r[1], r[2], r[3]) } else { (0.0, 0.0, 1.0, 1.0) };
    let (w, h) = (info.w as f32, info.h as f32);
    let x = (x0 * w).floor() as u32;
    let y = (y0 * h).floor() as u32;
    let roi = Tile { x, y, w: (x1 * w).ceil() as u32 - x, h: (y1 * h).ceil() as u32 - y };
    if o.s("tile") == Some("auto") {
        let sc = Scales::load(o.s("scales").unwrap_or("scales.json")).unwrap_or_else(|e| fail(e)).for_input(tile_input(o));
        let overlap = o.f("overlap", 0.25) as f32;
        // with a calibration at hand, only tile where the field is (ball detections are used up to 3 m outside)
        let field = o.s("court").filter(|_| !o.has("no-field-mask")).and_then(|c| {
            let (cal, profile) = load_court(c);
            let inv = cal.projector().and_then(|p| p.to_pano_fn())?;
            // columns: where the ball is still used (3 m outside); rows: where players are tracked (1 m)
            Some((floor_points(&inv, &profile.field, 3.0, info.w, info.h), floor_points(&inv, &profile.field, 1.0, info.w, info.h)))
        });
        let tiles = match &field {
            Some((floor, feet)) => plan_auto_field_roi(&sc, info.w, info.h, overlap, roi, floor, Some(feet)),
            None => plan_auto_roi(&sc, info.w, info.h, overlap, roi),
        };
        if tiles.is_empty() {
            fail::<()>(trs!("Keine Auto-Kacheln: scales.json und --roi prüfen", "No auto tiles: check scales.json and --roi", "Aucune tuile automatique : vérifiez scales.json et --roi", "Sin teselas automáticas: revise scales.json y --roi"));
        }
        return tiles;
    }
    // without a size (or `--tile model`) the tiles are as large as the model's input: no scaling up
    let sizes: Vec<u32> = o.s("tile").unwrap_or("model").split(',').filter_map(|v| if v.trim() == "model" { Some(tile_input(o) as u32) } else { v.trim().parse().ok() }).collect();
    let mut all = Vec::new();
    for sz in if sizes.is_empty() { vec![tile_input(o) as u32] } else { sizes } {
        all.extend(plan_tiles(roi, sz, o.f("overlap", 0.25) as f32));
    }
    all
}

fn load_model(o: &Opts) -> RfDetr {
    let path = o.s("model").unwrap_or_else(|| fail(trs!("--model <ordner|.onnx> fehlt", "--model <folder|.onnx> is missing", "--model <dossier|.onnx> manquant", "falta --model <carpeta|.onnx>")));
    // `--model camera` = the general model of `reco camera` (download it with `reco-minimap fetch-model`)
    let camera = reco_minimap::tools::models::camera_dir().to_string_lossy().into_owned();
    let path: &str = if path == "camera" { &camera } else { path };
    let ep = Ep::parse(o.s("ep").unwrap_or("cpu")).unwrap_or_else(|| fail("--ep: cpu | auto | cuda | tensorrt | directml | coreml"));
    if let Some(d) = o.s("device") {
        d.parse::<i32>().unwrap_or_else(|_| fail("--device: 0, 1, ..."));
        std::env::set_var("RECO_MINIMAP_DEVICE", d);
    }
    let mut m = RfDetr::load(path, ep, o.s("units").map(|u| Units::parse(u).unwrap_or_else(|| fail(trs!("--units: all | ane | gpu | cpu", "--units: all | ane | gpu | cpu", "--units : all | ane | gpu | cpu", "--units: all | ane | gpu | cpu")))).unwrap_or(Units::All), o.u("workers", 1)).unwrap_or_else(|e| fail(e));
    // a general COCO model (Reco camera) is less sure of players and balls: lower default thresholds
    GENERAL_MODEL.store(m.arch == reco_minimap::tools::infer::Arch::YoloE2e, std::sync::atomic::Ordering::Relaxed);
    MODEL_INPUT.store(m.size, std::sync::atomic::Ordering::Relaxed);
    // several tiles per call where the model allows it (variable batch dimension); `--batch 1` = off
    match m.with_batch(o.u("batch", 4)) {
        Ok(true) => eprintln!("{}", tr!("Inferenz: {} Kacheln pro Aufruf", "Inference: {} tiles per call", "Inférence : {} tuiles par appel", "Inferencia: {} teselas por llamada", m.batch)),
        Ok(false) => {}
        Err(e) => eprintln!("{}", tr!("Batch-Inferenz nicht möglich ({e}) – eine Kachel pro Aufruf", "Batched inference not possible ({e}) – one tile per call", "Inférence par lots impossible ({e}) – une tuile par appel", "Inferencia por lotes no posible ({e}) – una tesela por llamada")),
    }
    m.cfg.thr_ball = o.f("thr-ball", thr_ball_default() as f64) as f32;
    m.cfg.thr_player = thr_players(o).1;
    m.cfg.thr_referee = o.f("thr-ref", 0.50) as f32;
    eprintln!("{}", tr!("Modell: {} ({}x{}, Klassen {:?}), {} Worker", "Model: {} ({}x{}, classes {:?}), {} worker(s)", "Modèle : {} ({}x{}, classes {:?}), {} worker(s)", "Modelo: {} ({}x{}, clases {:?}), {} worker(s)", m.info.id, m.size, m.size, m.info.classes.iter().zip(&m.cfg.class_map).filter(|(_, c)| c.is_some()).map(|(n, _)| n.as_str()).collect::<Vec<_>>(), m.workers()));
    m
}

/// Player thresholds (low, high): detections from `--thr-player-low` on keep an existing track going,
/// only those from `--thr-player` on may start one. Set both to the same value to turn this off.
fn thr_players(o: &Opts) -> (f32, f32) {
    let general = GENERAL_MODEL.load(std::sync::atomic::Ordering::Relaxed);
    let high = o.f("thr-player", if general { 0.35 } else { 0.60 }) as f32;
    (o.s("thr-player-low").and_then(|v| v.parse::<f32>().ok()).unwrap_or(if general { 0.20 } else { 0.30 }).min(high), high)
}

/// Set once the model is loaded: true for the general model of Reco camera (end-to-end YOLO).
static GENERAL_MODEL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Input side of the loaded model (tiles are planned for it); 512 until a model is loaded.
static MODEL_INPUT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(512);

fn model_input() -> usize {
    MODEL_INPUT.load(std::sync::atomic::Ordering::Relaxed)
}

/// The input size tiles are planned for: the model's, or `--tile-for N` (e.g. 512: smaller tiles,
/// distant players appear larger to the model - slower, sometimes more accurate).
fn tile_input(o: &Opts) -> usize {
    o.s("tile-for").and_then(|v| v.parse().ok()).filter(|v: &usize| (128..=4096).contains(v)).unwrap_or_else(model_input)
}

fn thr_ball_default() -> f32 {
    if GENERAL_MODEL.load(std::sync::atomic::Ordering::Relaxed) { 0.20 } else { 0.30 }
}

/// Tracking configuration for a game. `--referees N` overrides the number of referee slots from the
/// calibration; with 0 nobody is taken for a referee because of an odd shirt colour either, so such
/// a player stays a player.
fn game_config(o: &Opts, profile: &SportProfile, home: [u8; 3], away: [u8; 3]) -> Config {
    let mut profile = profile.clone();
    if o.has("referees") {
        profile.referees = o.u("referees", profile.referees);
    }
    let mut cfg = Config::for_sport(&profile, home, away);
    cfg.referee_from_color = profile.referees > 0;
    // people outside the lines for longer than this are left out (bench, table); 0 = off
    cfg.off_court_s = o.f("off-court", cfg.off_court_s).max(0.0);
    cfg
}

/// Part of a player box that shows the shirt (`--torso top,bottom` as fractions of the box height).
fn torso_band(o: &Opts) -> (f32, f32) {
    let Some(v) = o.s("torso") else {
        return video::TORSO_BAND;
    };
    let p: Vec<f32> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
    if p.len() != 2 || !(0.0..1.0).contains(&p[0]) || !(p[0] < p[1] && p[1] <= 1.0) {
        fail::<()>(trs!("--torso erwartet oben,unten als Bruchteile der Boxhöhe, z.B. 0.18,0.50", "--torso expects top,bottom as fractions of the box height, e.g. 0.18,0.50", "--torso attend haut,bas en fractions de la hauteur de la boîte, p. ex. 0.18,0.50", "--torso espera arriba,abajo como fracciones de la altura del recuadro, p. ej. 0.18,0.50"));
    }
    (p[0], p[1])
}

/// Sport profile from --sport (+ --length/--width/--team-size/--referees for `custom`).
fn profile_from_opts(o: &Opts) -> SportProfile {
    let id = o.s("sport").unwrap_or("basketball");
    let mut p = if id == "custom" {
        SportProfile::custom_rect("custom", o.f("length", 40.0) as f32, o.f("width", 20.0) as f32, o.u("team-size", 5), o.u("referees", 2))
    } else {
        SportProfile::builtin(id).unwrap_or_else(|| fail(tr!("--sport {id}: unbekannt (möglich: {})", "--sport {id}: unknown (available: {})", "--sport {id} : inconnu (possibles : {})", "--sport {id}: desconocido (posibles: {})", BUILTIN_IDS.join(", "))))
    };
    if o.has("team-size") {
        p.team_size = o.u("team-size", p.team_size);
    }
    if o.has("referees") {
        p.referees = o.u("referees", p.referees);
    }
    p
}

fn load_court(path: &str) -> (CourtCalib, SportProfile) {
    let c = CourtCalib::load(path).unwrap_or_else(|e| fail(e));
    let p = c.profile();
    (c, p)
}

fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

fn median(v: &mut Vec<f32>) -> Option<f32> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    Some(v[v.len() / 2])
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Started from the Finder as the Mac app: serve the interface and stay in the Dock.
    #[cfg(target_os = "macos")]
    if reco_minimap::tools::mac_app::in_bundle() && (args.is_empty() || args[0].starts_with("-psn")) {
        i18n::set_lang(i18n::from_env());
        reco_minimap::tools::mac_app::extend_path();
        match reco_minimap::tools::ui::serve(8788, true, false, true) {
            Ok(url) => reco_minimap::tools::mac_app::run(url),
            Err(e) => fail::<()>(e),
        }
    }
    // Jobs the Mac app starts are this same program: they need ffmpeg from Homebrew too.
    #[cfg(target_os = "macos")]
    if reco_minimap::tools::mac_app::in_bundle() {
        reco_minimap::tools::mac_app::extend_path();
    }
    if args.is_empty() || args[0] == "--help" || args[0] == "-h" || args[0] == "help" {
        // `--help --lang fr` and `help --lang fr` work too
        let lang = args.iter().position(|a| a == "--lang").and_then(|i| args.get(i + 1)).and_then(|l| i18n::Lang::parse(l));
        i18n::set_lang(lang.unwrap_or_else(i18n::from_env));
        print!("{}", help());
        return;
    }
    if matches!(args[0].as_str(), "--version" | "-V" | "version") {
        println!("reco-minimap {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let o = Opts::parse(&args[1..]);
    // language of all messages: --lang, else RECO_MINIMAP_LANG / the system locale, else English
    i18n::set_lang(o.s("lang").and_then(i18n::Lang::parse).unwrap_or_else(i18n::from_env));
    if o.has("hwdec") {
        video::HW_DECODE.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    if args[0] == "fetch-ocr" {
        let dest = o.s("to").map(std::path::PathBuf::from).unwrap_or_else(ocr::default_model_path);
        match ocr::fetch_model(&dest) {
            Ok(p) => println!("{}", tr!("OCR-Modell gespeichert: {}", "Number model saved: {}", "Modèle de numéros enregistré : {}", "Modelo de dorsales guardado: {}", p.display())),
            Err(e) => fail::<()>(e),
        }
        return;
    }
    if args[0] == "fetch-model" {
        // the general model of `reco camera` (YOLO26n, all sports); --from <yolo26n.onnx> uses a copy already on this computer
        match reco_minimap::tools::models::fetch_camera(o.s("from").map(std::path::Path::new)) {
            Ok(m) => println!("{}", tr!("Modell von Reco camera bereit: {}", "Model of Reco camera ready: {}", "Modèle de Reco camera prêt : {}", "Modelo de Reco camera listo: {}", m.dir.display())),
            Err(e) => fail::<()>(e),
        }
        return;
    }
    if args[0] == "update" {
        cmd_update(&o);
        return;
    }
    if args[0] == "ui" {
        let url = reco_minimap::tools::ui::serve(o.u("port", 8788) as u16, !o.has("no-open"), false, !o.has("no-update-check")).unwrap_or_else(|e| fail(e));
        eprintln!("{}", tr!("Oberfläche: {url}\n(Strg+C beendet das Programm; laufende Aufträge werden dabei abgebrochen.)", "Interface: {url}\n(Ctrl+C stops the program; running jobs are cancelled.)", "Interface : {url}\n(Ctrl+C arrête le programme ; les tâches en cours sont annulées.)", "Interfaz: {url}\n(Ctrl+C detiene el programa; las tareas en curso se cancelan.)"));
        loop {
            std::thread::sleep(std::time::Duration::from_secs(3600));
        }
    }
    if args[0] == "board" {
        cmd_board(&o);
        return;
    }
    let input = o.pos.first().cloned().unwrap_or_else(|| fail(trs!("<video> fehlt (siehe --help)", "<video> is missing (see --help)", "<vidéo> manquante (voir --help)", "falta <vídeo> (ver --help)")));
    match args[0].as_str() {
        "calibrate" => cmd_calibrate(&o, &input),
        "court-snap" => cmd_court_snap(&o, &input),
        "scoreboard-calibrate" => cmd_scoreboard_calibrate(&o, &input),
        "scoreboard" => cmd_scoreboard(&o, &input),
        "scoreboard-check" => cmd_scoreboard_check(&o, &input),
        "scorers" => cmd_scorers(&o, &input),
        "score-review" => cmd_score_review(&o, &input),
        "backfill" => {
            // numbers along tracklets and by elimination on the court, for an existing result
            let (_, profile) = load_court(o.s("court").unwrap_or_else(|| fail(trs!("--court court.json fehlt", "--court court.json is missing", "--court court.json manquant", "falta --court court.json"))));
            let n = reco_minimap::tools::backfill::backfill_file(std::path::Path::new(&input), Some((profile.team_size, profile.field.length as f64, profile.field.width as f64))).unwrap_or_else(|e| fail(e));
            println!("{}", tr!("{n} Einträge ergänzt", "{n} entries filled", "{n} entrées complétées", "{n} entradas completadas"));
        }
        "selfcheck" => cmd_selfcheck(&o, &input),
        "scales" => cmd_scales(&o, &input),
        "stats" => cmd_stats(&o, &input),
        "ticker" => cmd_ticker(&o, &input),
        "clip" => cmd_clip(&o, &input),
        "reel" => cmd_reel(&o, &input),
        "review-identities" => {
            let annotations = o.s("annotations").unwrap_or_else(|| fail(trs!("--annotations fehlt", "--annotations is missing", "--annotations manquant", "falta --annotations")));
            let output = o.s("out").unwrap_or_else(|| fail(trs!("--out fehlt", "--out is missing", "--out manquant", "falta --out")));
            let n = reco_minimap::tools::review::run(std::path::Path::new(&input), std::path::Path::new(annotations), std::path::Path::new(output)).unwrap_or_else(|e| fail(e));
            println!("{}", tr!("{n} Bilder geprüft: {output} (Original unverändert)", "{n} frames reviewed: {output} (original unchanged)", "{n} images vérifiées : {output} (original inchangé)", "{n} fotogramas revisados: {output} (original sin cambios)"));
        }
        "import-model" => cmd_import_model(&o, &input),
        "ocr-bench" => cmd_ocr_bench(&o, &input),
        "colors" => cmd_colors(&o, &input),
        "snapshot" => cmd_snapshot(&o, &input),
        "svg" => cmd_svg(&o, &input),
        "run" => cmd_run(&o, &input),
        "replay" => cmd_replay(&o, &input),
        "players" => cmd_players(&o, &input),
        "render" => cmd_render(&o, &input),
        "simulate" => cmd_simulate(&o, &input),
        "clean-plate" => cmd_clean_plate(&o, &input),
        "live" => cmd_live(&o, &input),
        other => fail(tr!("unbekannter Befehl '{other}' (calibrate | selfcheck | colors | run)", "unknown command '{other}' (see --help)", "commande inconnue « {other} » (voir --help)", "comando desconocido '{other}' (ver --help)")),
    }
}

// ---------------------------------------------------------------- tactics board

fn svg_style(o: &Opts) -> reco_minimap::board::SvgStyle {
    let mut st = reco_minimap::board::SvgStyle::default();
    st.width_px = o.f("width", st.width_px as f64) as f32;
    st.numbers = !o.has("no-numbers");
    st.trails = !o.has("no-trails");
    st.stripes = !o.has("no-stripes");
    st
}

/// `snapshot`: cut one moment out of a run (`run --json`) as a board scene (JSON) and/or SVG.
fn cmd_snapshot(o: &Opts, input: &str) {
    let out = o.s("out").unwrap_or("scene.json").to_string();
    snapshot_to(o, input, &out);
}

fn snapshot_to(o: &Opts, input: &str, out: &str) {
    use reco_minimap::tools::board_io::{scene_from_states, scene_to_json, SceneColours};
    let (_, profile) = load_court(o.s("court").unwrap_or_else(|| fail(trs!("--court court.json fehlt", "--court court.json is missing", "--court court.json manquant", "falta --court court.json"))));
    let teams = read_teams(o);
    let at = clock_opt(o, "at").unwrap_or_else(|| fail(trs!("--at fehlt: Zeitpunkt in Sekunden oder min:s (Videozeit)", "--at is missing: the moment in seconds or min:s (video time)", "--at manquant : l'instant en secondes ou min:s (temps de la vidéo)", "falta --at: el momento en segundos o min:s (tiempo del vídeo)")));
    let colours = SceneColours {
        home: o.s("draw-home").and_then(parse_hex).unwrap_or(teams.home),
        away: o.s("draw-away").and_then(parse_hex).unwrap_or(teams.away),
        home_keeper: o.s("draw-home-gk").and_then(parse_hex).or(if reco_minimap::sport::has_keepers(&profile.id) { teams.home_gk } else { None }),
        away_keeper: o.s("draw-away-gk").and_then(parse_hex).or(if reco_minimap::sport::has_keepers(&profile.id) { teams.away_gk } else { None }),
    };
    let scene = scene_from_states(std::path::Path::new(input), at, o.f("trail", 5.0).max(0.0), &profile, colours).unwrap_or_else(|e| fail(e));
    std::fs::write(out, serde_json::to_string_pretty(&scene_to_json(&scene)).unwrap()).unwrap_or_else(|e| fail(format!("{out}: {e}")));
    println!("{}", tr!("Szene bei {:.1} s: {} Spieler, {} Schiedsrichter -> {out}", "Scene at {:.1} s: {} players, {} referees -> {out}", "Scène à {:.1} s : {} joueurs, {} arbitres -> {out}", "Escena en {:.1} s: {} jugadores, {} árbitros -> {out}", scene.t, scene.players.len(), scene.referees.len()));
    if let Some(svg) = o.s("svg") {
        std::fs::write(svg, reco_minimap::board::to_svg(&scene, &svg_style(o))).unwrap_or_else(|e| fail(format!("{svg}: {e}")));
        println!("SVG -> {svg}");
    }
}

/// `board`: open the tactics board on a scene file (made first from a run with `--states`).
fn cmd_board(o: &Opts) {
    use reco_minimap::tools::board_srv;
    let scene = std::path::PathBuf::from(o.pos.first().map(|s| s.as_str()).unwrap_or("scene.json"));
    if let Some(parent) = scene.parent().filter(|p| !p.as_os_str().is_empty()) {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Some(states) = o.s("states") {
        snapshot_to(o, states, &scene.to_string_lossy());
    } else if !scene.exists() {
        fail::<()>(tr!("{} gibt es nicht - mit --states lauf.jsonl --at 12:30 --court court.json eine Szene aus einem Lauf anlegen", "{} does not exist - make a scene from a run with --states run.jsonl --at 12:30 --court court.json", "{} n'existe pas - créer une scène à partir d'un traitement avec --states run.jsonl --at 12:30 --court court.json", "{} no existe: crea una escena desde un procesado con --states run.jsonl --at 12:30 --court court.json", scene.display()));
    }
    if let Some(out) = o.s("export") {
        std::fs::write(out, board_srv::standalone_html()).unwrap_or_else(|e| fail(format!("{out}: {e}")));
        println!("{}", tr!("Board-Seite gespeichert: {out} (öffnet auch ohne Programm; Szene dort mit „Öffnen“ laden)", "Board page saved: {out} (opens without the program; load the scene there with “Open”)", "Page du tableau enregistrée : {out} (s'ouvre sans le programme ; charger la scène avec « Ouvrir »)", "Página de la pizarra guardada: {out} (se abre sin el programa; carga la escena con «Abrir»)"));
        return;
    }
    let opts = board_srv::Options { scene, port: o.u("port", 8790) as u16, lan: o.has("lan"), open: !o.has("no-open"), lang: o.s("lang").map(|s| s.to_string()).unwrap_or_else(|| i18n::lang().code().to_string()) };
    board_srv::run(&opts).unwrap_or_else(|e| fail(e));
}

/// `svg`: draw a board scene file (JSON) as SVG - also for scenes a board app has edited.
fn cmd_svg(o: &Opts, input: &str) {
    let text = std::fs::read_to_string(input).unwrap_or_else(|e| fail(format!("{input}: {e}")));
    let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_else(|e| fail(format!("{input}: {e}")));
    let mut scene = reco_minimap::tools::board_io::scene_step(&v, o.u("step", 1).max(1)).unwrap_or_else(|e| fail(format!("{input}: {e}")));
    if let Some(c) = o.s("draw-home").and_then(parse_hex) { scene.home = c; }
    if let Some(c) = o.s("draw-away").and_then(parse_hex) { scene.away = c; }
    if let Some(c) = o.s("draw-home-gk").and_then(parse_hex) { scene.home_keeper = Some(c); }
    if let Some(c) = o.s("draw-away-gk").and_then(parse_hex) { scene.away_keeper = Some(c); }
    let out = o.s("out").map(|s| s.to_string()).unwrap_or_else(|| std::path::Path::new(input).with_extension("svg").to_string_lossy().into_owned());
    std::fs::write(&out, reco_minimap::board::to_svg(&scene, &svg_style(o))).unwrap_or_else(|e| fail(format!("{out}: {e}")));
    println!("SVG -> {out}");
}

// ---------------------------------------------------------------- update

/// `update`: look for a newer version on GitHub; with `--yes` build and install it.
fn cmd_update(o: &Opts) {
    use reco_minimap::tools::update;
    println!("{}", tr!("Installiert: {}   (Quelle: https://github.com/{})", "Installed: {}   (source: https://github.com/{})", "Installée : {}   (source : https://github.com/{})", "Instalada: {}   (fuente: https://github.com/{})", update::CURRENT, update::REPO));
    let latest = match update::latest() {
        Ok(Some(l)) => l,
        Ok(None) => return println!("{}", trs!("Auf GitHub ist noch keine Version veröffentlicht.", "No version has been published on GitHub yet.", "Aucune version n'est encore publiée sur GitHub.", "Aún no hay ninguna versión publicada en GitHub.")),
        Err(e) => fail(e),
    };
    if !update::is_newer(&latest.version, update::CURRENT) {
        return println!("{}", tr!("Aktuell: die neueste veröffentlichte Version ist {}.", "Up to date: the latest published version is {}.", "À jour : la dernière version publiée est {}.", "Al día: la última versión publicada es {}.", latest.version));
    }
    println!("{}", tr!("Neue Version {} verfügbar: {}", "New version {} available: {}", "Nouvelle version {} disponible : {}", "Nueva versión {} disponible: {}", latest.version, latest.url));
    if o.has("check") {
        return;
    }
    if !o.has("yes") {
        return println!("{}", trs!("Installieren mit:  reco-minimap update --yes   (baut aus dem Quelltext, dauert einige Minuten)", "Install with:  reco-minimap update --yes   (builds from source, takes a few minutes)", "Installer avec :  reco-minimap update --yes   (compile depuis les sources, quelques minutes)", "Instalar con:  reco-minimap update --yes   (compila desde el código fuente, tarda unos minutos)"));
    }
    println!("{}", tr!("Installiere {} …", "Installing {} …", "Installation de {} …", "Instalando {} …", latest.version));
    update::install(&latest).unwrap_or_else(|e| fail(e));
    println!("{}", tr!("Version {} ist installiert. Laufende Programme (z. B. die Oberfläche) bitte neu starten.", "Version {} is installed. Please restart running programs (e.g. the interface).", "La version {} est installée. Veuillez relancer les programmes en cours (p. ex. l'interface).", "La versión {} está instalada. Reinicia los programas en ejecución (p. ej. la interfaz).", latest.version));
}

// ---------------------------------------------------------------- calibrate

fn cmd_calibrate(o: &Opts, input: &str) {
    let info = open_info(o, input);
    let out = o.s("out").unwrap_or("court.json");
    eprintln!("{}", tr!("Panorama {}x{} @ {:.2} fps", "Panorama {}x{} @ {:.2} fps", "Panorama {}x{} à {:.2} i/s", "Panorama {}x{} a {:.2} fps", info.w, info.h, info.fps));
    let profile = profile_from_opts(o);
    eprintln!("{}", tr!("Sportart: {} ({} × {} m)", "Sport: {} ({} × {} m)", "Sport : {} ({} × {} m)", "Deporte: {} ({} × {} m)", profile.id, profile.field.length, profile.field.width));
    // lens: asked for (--lens, --fisheye), else as in the calibration being replaced, else a panorama
    // for very wide pictures (a Reco panorama covers about 180°)
    let lens = match o.s("lens") {
        Some(l) => reco_minimap::lens::LensModel::parse(l),
        None if o.has("fisheye") => Some(reco_minimap::lens::LensModel::Division),
        None => match CourtCalib::load(out) {
            Ok(c) => c.lens.map(|l| l.model),
            Err(_) => (info.w as f64 / info.h.max(1) as f64 >= 2.5).then_some(reco_minimap::lens::LensModel::Cylinder),
        },
    };
    // `--clear-view N`: the hall without players - the median of N moments spread over a video, or of
    // a live picture over N × 2 s (a stream cannot seek)
    let n = o.u("clear-view", 0).min(60) as usize;
    let (plate, original) = if n < 5 {
        (None, None)
    } else if info.duration.is_some_and(|d| d > 60.0) {
        (Some(clean_plate(o, input, &info, n)), None)
    } else {
        let (p, last) = live_plate(input, &info, n);
        (Some(p), Some(last))
    };
    calib::run(input, &info, o.f("time", 5.0), out, !o.has("no-open"), profile, o.s("lang").unwrap_or("de"), lens, plate, original).unwrap_or_else(|e| fail(e));
    eprintln!("{}", tr!("Fertig: {out}", "Done: {out}", "Terminé : {out}", "Listo: {out}"));
}

/// `court-snap <video> --court court.json [--time 5] [--color r,g,b] [--max 12] [--out court.json]`:
/// pull an existing calibration onto the painted lines right next to the drawn ones.
fn cmd_court_snap(o: &Opts, input: &str) {
    let info = open_info(o, input);
    let court = o.s("court").unwrap_or("court.json");
    let color = o.s("color").and_then(|c| {
        let v: Vec<u8> = c.split(',').filter_map(|x| x.trim().parse().ok()).collect();
        (v.len() == 3).then(|| [v[0], v[1], v[2]])
    });
    let max = o.f("max", calib::SNAP_PX as f64) as f32;
    match calib::snap_file(input, &info, o.f("time", 5.0), court, o.s("out"), color, max) {
        Ok((before, after, moved)) => {
            println!("{}", tr!("Linien auf erkannten Linien: {:.0} % → {:.0} %, größte Verschiebung {:.1} px", "Lines on detected lines: {:.0} % → {:.0} %, largest shift {:.1} px", "Lignes sur les lignes détectées : {:.0} % → {:.0} %, plus grand décalage {:.1} px", "Líneas sobre las detectadas: {:.0} % → {:.0} %, mayor desplazamiento {:.1} px", before * 100.0, after * 100.0, moved));
            match o.s("out") {
                Some(out) => println!("{}", tr!("Gespeichert: {out}", "Saved: {out}", "Enregistré : {out}", "Guardado: {out}")),
                None => println!("{}", tr!("Nichts gespeichert (--out angeben).", "Nothing saved (give --out).", "Rien enregistré (indiquer --out).", "No se guardó nada (indica --out).")),
            }
        }
        Err(e) => fail(e),
    }
}

/// `scoreboard-calibrate <video> [--time 60] [--out scoreboard.json]`: find the hall scoreboard and its digit blocks on a local web page.
fn cmd_scoreboard_calibrate(o: &Opts, input: &str) {
    let info = open_info(o, input);
    let out = o.s("out").unwrap_or("scoreboard.json");
    reco_minimap::tools::scoreboard::calibrate(input, &info, o.f("time", 60.0), out, !o.has("no-open"), o.s("lang").unwrap_or("de")).unwrap_or_else(|e| fail(e));
    eprintln!("{}", tr!("Fertig: {out}", "Done: {out}", "Terminé : {out}", "Listo: {out}"));
}

/// `scoreboard <video> --scoreboard scoreboard.json [--start/--duration] [--json readings.jsonl]`: read only the scoreboard
/// (one JSON line per stable change: t, home, away, clock in seconds, period).
fn cmd_scoreboard(o: &Opts, input: &str) {
    let info = open_info(o, input);
    let cfg = reco_minimap::tools::scoreboard::load(o.s("scoreboard").unwrap_or("scoreboard.json")).unwrap_or_else(|e| fail(e));
    let (start, dur) = (t_start(o), t_duration(o));
    let end = dur.map(|d| start + d).or(info.duration);
    let mut prog = progress::Throttle::new(std::time::Duration::from_millis(500));
    let (mut rs, course) = reco_minimap::tools::scoreboard::read_video(input, &info, &cfg, start, dur, |t| {
        prog.report(end.filter(|e| *e > start).map(|e| (t - start) / (e - start)), None, &tr!("Video bei {}", "video at {}", "vidéo à {}", "vídeo en {}", fmt_clock(t)));
    })
    .unwrap_or_else(|e| fail(e));
    // put the clock into a finished result, without analysing the players again
    if let Some(p) = o.s("into") {
        let n = reco_minimap::tools::scoreboard::apply_board_file(std::path::Path::new(p), &course, cfg.home).unwrap_or_else(|e| fail(e));
        if n == 0 {
            eprintln!("{}", trs!("Keine Spieluhr erkannt – {p} bleibt unverändert.", "No game clock found – the result stays as it is.", "Aucune horloge trouvée – le résultat reste inchangé.", "No se encontró reloj – el resultado no cambia.").replace("{p}", p));
        } else {
            eprintln!("{}", tr!("Uhr und Spielstand in {p} eingetragen: {n} Ablesungen", "Clock and score written into {p}: {n} readings", "Horloge et score inscrits dans {p} : {n} lectures", "Reloj y marcador escritos en {p}: {n} lecturas"));
            let turned = settle_columns(o, p, &o.s("court").map(|c| load_court(c).1).unwrap_or_else(SportProfile::basketball));
            if turned {
                rs.iter_mut().for_each(|r| std::mem::swap(&mut r.home, &mut r.away));
            }
        }
    }
    if let Some(m) = reco_minimap::tools::scoreboard::shot_report(&cfg, &course) {
        eprintln!("{m}");
    }
    if let (Some(p), Some(c)) = (o.s("into"), &course.shot) {
        reco_minimap::tools::scoreboard::apply_shot_file(std::path::Path::new(p), c).unwrap_or_else(|e| fail(e));
    }
    // raw readings (two per second, unsure parts empty) -> the course of the game
    if let Some(p) = o.s("raw") {
        let lines: Vec<String> = rs.iter().map(|r| reco_minimap::tools::scoreboard::reading_json(r).to_string()).collect();
        std::fs::write(p, lines.join("\n") + "\n").unwrap_or_else(|e| fail(format!("{p}: {e}")));
    }
    let tl = reco_minimap::scoreboard::timeline::resolve(&rs, &reco_minimap::scoreboard::timeline::TimelineCfg::default());
    let clean = reco_minimap::scoreboard::timeline::changed_readings(&tl);
    let lines: Vec<String> = clean.iter().map(|r| reco_minimap::tools::scoreboard::reading_json(r).to_string()).collect();
    match o.s("json") {
        Some(p) => std::fs::write(p, lines.join("\n") + "\n").unwrap_or_else(|e| fail(format!("{p}: {e}"))),
        None => lines.iter().for_each(|l| println!("{l}")),
    }
    let last = tl.states.last();
    let fmt = |v: Option<u32>| v.map(|v| v.to_string()).unwrap_or_else(|| "–".into());
    let periods = tl.segments.iter().filter(|s| matches!(s.kind, reco_minimap::scoreboard::timeline::SegmentKind::Period(_))).count();
    let breaks = tl.segments.len() - periods;
    eprintln!("{}", tr!("{} Ablesungen, {} Punkteänderungen, {} Viertel, {} Pausen, zuletzt {}:{} (Heim:Gast)", "{} readings, {} score changes, {} periods, {} breaks, last {}:{} (home:away)", "{} lectures, {} changements de score, {} périodes, {} pauses, dernier {}:{} (domicile:visiteurs)", "{} lecturas, {} cambios de marcador, {} periodos, {} descansos, último {}:{} (local:visitante)", rs.len(), tl.changes.len(), periods, breaks, fmt(last.and_then(|l| l.home)), fmt(last.and_then(|l| l.away))));
}

/// `scoreboard-check <readings.jsonl> [--reference report.json] [--json timeline.json]`: fit the course of the game
/// (scores only up, clock only down, periods and breaks) to raw scoreboard readings and compare it with a match report.
fn cmd_scoreboard_check(o: &Opts, input: &str) {
    use reco_minimap::scoreboard::timeline::{self, SegmentKind};
    let text = std::fs::read_to_string(input).unwrap_or_else(|e| fail(format!("{input}: {e}")));
    let raw: Vec<reco_minimap::scoreboard::Reading> = text.lines().filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok()).filter_map(|v| reco_minimap::tools::scoreboard::parse_reading(&v)).collect();
    let tl = timeline::resolve(&raw, &timeline::TimelineCfg::default());
    let clk = |c: Option<u32>| c.map(|c| format!("{}:{:02}", c / 60, c % 60)).unwrap_or_else(|| "–".into());
    for s in &tl.segments {
        let kind = match s.kind {
            SegmentKind::Period(p) => tr!("Viertel {}", "Period {}", "Période {}", "Periodo {}", p),
            SegmentKind::Break => trs!("Pause", "Break", "Pause", "Descanso").to_string(),
        };
        println!("{:>8} – {:>8}  {kind:<10} {} → {}, {}", fmt_clock(s.t0), fmt_clock(s.t1), clk(Some(s.clock0)), clk(Some(s.clock1)), tr!("Uhr stand {:.0} s", "clock stopped {:.0} s", "horloge arrêtée {:.0} s", "reloj parado {:.0} s", s.stopped_s));
    }
    for c in &tl.changes {
        println!("{:>8}  P{} {:>5}  {:>3}:{:<3} (+{} {})", fmt_clock(c.t), c.period.map(|p| p.to_string()).unwrap_or_else(|| "?".into()), clk(c.clock), c.score_home, c.score_away, c.to as i64 - c.from as i64, if c.home { trs!("Heim", "home", "domicile", "local") } else { trs!("Gast", "away", "visiteurs", "visitante") });
    }
    if let Some(p) = o.s("json") {
        let v: Vec<serde_json::Value> = timeline::changed_readings(&tl).iter().map(reco_minimap::tools::scoreboard::reading_json).collect();
        std::fs::write(p, v.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("\n") + "\n").unwrap_or_else(|e| fail(format!("{p}: {e}")));
    }
    if let Some(r) = o.s("reference") {
        let (states, ends) = reco_minimap::tools::scoreboard::load_reference(r).unwrap_or_else(|e| fail(e));
        let c = reco_minimap::tools::scoreboard::compare(&tl, &states, &ends);
        println!();
        for (p, read, want) in &c.period_ends {
            let r = read.map(|(h, a)| format!("{h}:{a}")).unwrap_or_else(|| "–".into());
            println!("{} {p}: {r} ({})  {}", trs!("Ende Viertel", "End of period", "Fin de période", "Fin del periodo"), tr!("Bericht {}:{}", "report {}:{}", "rapport {}:{}", "informe {}:{}", want.0, want.1), if read == &Some(*want) { "✓" } else { "✗" });
        }
        for s in &c.missing {
            println!("{} P{} {} {}:{}", trs!("fehlt:", "missing:", "manquant :", "falta:"), s.period, clk(Some(s.clock)), s.home, s.away);
        }
        for (h, a, p) in &c.extra {
            println!("{} P{} {h}:{a}", trs!("zusätzlich:", "extra:", "en trop :", "de más:"), p.map(|p| p.to_string()).unwrap_or_else(|| "?".into()));
        }
        if o.has("verbose") {
            for (s, d) in &c.found {
                println!("  P{} {} {}:{}  {}", s.period, clk(Some(s.clock)), s.home, s.away, d.map(|d| format!("{d:+} s")).unwrap_or_else(|| "–".into()));
            }
        }
        let diffs: Vec<i64> = c.found.iter().filter_map(|(_, d)| *d).collect();
        let within = diffs.iter().filter(|d| d.abs() <= 3).count();
        println!("{}", tr!("Spielstände aus dem Bericht gefunden: {}/{}, Uhr auf ±3 s: {}/{}", "Report scores found: {}/{}, clock within ±3 s: {}/{}", "Scores du rapport trouvés : {}/{}, horloge à ±3 s : {}/{}", "Marcadores del informe encontrados: {}/{}, reloj a ±3 s: {}/{}", c.found.len(), states.len(), within, diffs.len()));
    }
}

/// Replays a result as if live: frames and board readings in time order through the live scorer;
/// prints who scored, optionally compared with a match report.
/// `score-review <video> --result run.jsonl`: after the game, looks again at the seconds before every
/// basket at a higher frame rate (`--rate`, default 8 per second) to find the shooter: ball holder,
/// shot attempt or nearest the basket, and reads the shooter's number in the same frames. Only these
/// windows are analysed, so the run itself can stay at 2 frames per second.
/// Jersey numbers to offer first for a basket: the scorer's choice and its other candidates, then
/// everybody of the scoring team on the court, nearest a basket first.
fn pick_candidates(e: &reco_minimap::live_score::ScoreEvent, frame: &serde_json::Value, profile: &SportProfile) -> Vec<u64> {
    let team = if e.team == Team::Home { "home" } else { "away" };
    let players: Vec<&serde_json::Value> = frame["players"].as_array().into_iter().flatten().filter(|p| p["team"] == team).collect();
    let mut out: Vec<u64> = e.number.map(|n| n as u64).into_iter().collect();
    for ((id, seg), _) in &e.others {
        if let Some(n) = players.iter().find(|p| p["id"].as_u64() == Some(*id as u64) && p["segment"].as_u64() == Some(*seg as u64)).and_then(|p| p["jersey"].as_u64()) {
            if !out.contains(&n) {
                out.push(n);
            }
        }
    }
    let mut near: Vec<(f32, u64)> = players.iter().filter_map(|p| {
        let n = p["jersey"].as_u64()?;
        let pos = Vec2::new(p["x"].as_f64()? as f32, p["y"].as_f64()? as f32);
        Some((profile.goals.iter().map(|g| g.dist(pos)).fold(f32::MAX, f32::min), n))
    }).collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, n) in near {
        if !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

fn cmd_score_review(o: &Opts, input: &str) {
    use reco_minimap::live_score::{final_events, pick_shooter, reference_scorers, scores_of, ScoreKind, ScorerCfg, Snapshot};
    let result = o.s("result").unwrap_or_else(|| fail(trs!("--result run.jsonl fehlt", "--result run.jsonl is missing", "--result run.jsonl manquant", "falta --result run.jsonl")));
    let text = std::fs::read_to_string(result).unwrap_or_else(|e| fail(format!("{result}: {e}")));
    let frames: Vec<serde_json::Value> = text.lines().filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok()).filter(|v| v["players"].is_array()).collect();
    let readings = reco_minimap::tools::scoreboard::readings_in(&frames);
    let g = SportProfile::basketball().goals;
    let baskets = [g[0], g[1]];
    let events: Vec<_> = final_events(&scores_of(&frames, &readings, baskets)).into_iter().filter(|e| matches!(e.kind, ScoreKind::FreeThrow | ScoreKind::FieldGoal)).collect();
    if events.is_empty() {
        fail::<()>(trs!("keine Körbe im Ergebnis (mit --scoreboard laufen lassen)", "no baskets in the result (run with --scoreboard)", "aucun panier dans le résultat (lancer avec --scoreboard)", "no hay canastas en el resultado (ejecutar con --scoreboard)"));
    }
    // the main run's numbers per tracklet (after backfill) and its frames by time, to name a shooter
    // whose number was not read in the window
    let mut main_numbers: HashMap<(u32, u32), u32> = HashMap::new();
    let main: Vec<Snapshot> = frames.iter().filter_map(Snapshot::from_frame).collect();
    for s in &main {
        for p in &s.players {
            if let Some(n) = p.number {
                main_numbers.insert((p.id, p.segment), n);
            }
        }
    }
    let info = open_info(o, input);
    let rate = o.f("rate", 8.0).max(1.0);
    let every = ((info.fps / rate).round() as u32).max(1);
    let after = o.f("after", 3.0);
    let mut model = load_model(o);
    model.cfg.thr_player = thr_players(o).0;
    let tiles = plan(o, &info);
    let (cal, profile) = load_court(o.s("court").unwrap_or_else(|| fail(trs!("--court court.json fehlt", "--court court.json is missing", "--court court.json manquant", "falta --court court.json"))));
    let teams = read_teams(o);
    let (home, away) = (teams.home, teams.away);
    let shirts: Vec<[u8; 3]> = teams.shirts(o.s("ref-color").and_then(parse_hex), false);
    let torso = torso_band(o);
    let shirt_match = o.has("shirt-match");
    let mut mcfg = game_config(o, &profile, home, away);
    mcfg.referee_rgb = o.s("ref-color").and_then(parse_hex);
    teams.apply(&mut mcfg);
    mcfg.tracker.spawn_conf = { let (low, high) = thr_players(o); if low < high { high } else { 0.0 } };
    let mut numbers = numbers_setup(o, &mut mcfg);
    let report = o.s("reference").map(|p| {
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(p).unwrap_or_else(|e| fail(format!("{p}: {e}")))).unwrap_or_else(|e| fail(format!("{p}: {e}")));
        reference_scorers(&v)
    });
    let cfg = ScorerCfg::default();
    let mut out = o.s("out").map(|p| std::io::BufWriter::new(std::fs::File::create(p).unwrap_or_else(|e| fail(format!("{p}: {e}")))));
    let num = |n: Option<u32>| n.map(|n| format!("#{n}")).unwrap_or_else(|| "?".into());
    let (mut ok, mut wrong, mut unknown, mut compared, mut ok_before) = (0, 0, 0, 0, 0);
    let t0 = Instant::now();
    let mut n_frames = 0usize;
    eprintln!("{}", tr!("Nachschau: {} Körbe, je {:.0} Bilder/s", "Review: {} baskets, {:.0} frames/s each", "Revue : {} paniers, {:.0} images/s chacun", "Revisión: {} canastas, {:.0} imágenes/s cada una", events.len(), info.fps / every as f64));
    for (i, ev) in events.iter().enumerate() {
        let w = if ev.kind == ScoreKind::FreeThrow { cfg.ft_window } else { cfg.fg_window };
        // a second more at the start so the tracker has settled when the window begins
        let start = (ev.t - w.0 - 1.0).max(0.0);
        let mut reader = FrameReader::open(input, &info, start, Some(ev.t + after - start), every).unwrap_or_else(|e| fail(e));
        let projector = cal.projector().unwrap_or_else(|| fail("court.json"));
        let mut mm = Minimap::new(mcfg.clone(), Box::new(projector));
        let mut scenes = SceneDetector::new(profile.clone());
        scenes.direction = direction_opt(o);
        if let Some(nm) = numbers.as_mut() {
            nm.last_reads.clear();
        }
        let mut snaps: Vec<Snapshot> = Vec::new();
        let mut k = 0u64;
        let mut prio: Vec<(u32, u32)> = Vec::new();
        while let Some(frame) = reader.next() {
            let t = start + (k * every as u64) as f64 / info.fps;
            k += 1;
            let mut dets = model.detect(&frame, &tiles).unwrap_or_else(|e| fail(e));
            for d in dets.iter_mut().filter(|d| d.class == Class::Player) {
                d.color = if shirt_match { frame.torso_color_matching(d, torso, &shirts) } else { frame.torso_color_in(d, torso) };
            }
            let state = mm.process(t, &dets);
            if let Some(nm) = numbers.as_mut() {
                read_numbers(nm, &mut mm, &frame, t, &prio);
            }
            let sc = scenes.update(&state);
            if let Some(s) = Snapshot::from_frame(&state_json_with(&state, &sc)) {
                snaps.push(s);
            }
            // from the score on: read the candidates first
            if t >= ev.t && prio.is_empty() {
                let win: Vec<&Snapshot> = snaps.iter().filter(|f| f.t >= ev.t - w.0 && f.t <= ev.t - w.1).collect();
                if let Some((_, ranked)) = pick_shooter(&win, baskets, ev.team, ev.kind, ev.points, ev.t, w, &cfg) {
                    prio = ranked.iter().take(3).map(|r| r.0).collect();
                }
            }
            n_frames += 1;
        }
        let win: Vec<&Snapshot> = snaps.iter().filter(|f| f.t >= ev.t - w.0 && f.t <= ev.t - w.1).collect();
        let picked = pick_shooter(&win, baskets, ev.team, ev.kind, ev.points, ev.t, w, &cfg);
        let mut e = ev.clone();
        e.update = true;
        e.pending = false;
        let mut how = "";
        if let Some((basis, ranked)) = picked.filter(|p| !p.1.is_empty()) {
            let (key, share) = ranked[0];
            e.basis = basis;
            e.confidence = share;
            // the number: last one the window's tracker knows, else the main run's tracklet at the same spot
            let own = snaps.iter().rev().flat_map(|s| s.players.iter()).find(|p| (p.id, p.segment) == key && p.number.is_some()).map(|p| (p.number, p.read));
            if let Some((n, read)) = own {
                e.number = n;
                e.read = read;
                how = "window";
            } else {
                let mut votes: HashMap<(u32, u32), usize> = HashMap::new();
                for s in &win {
                    let Some(me) = s.players.iter().find(|p| (p.id, p.segment) == key) else { continue };
                    let Some(m) = main.iter().filter(|m| (m.t - s.t).abs() <= 0.26).min_by(|a, b| (a.t - s.t).abs().total_cmp(&(b.t - s.t).abs())) else { continue };
                    if let Some(p) = m.players.iter().filter(|p| p.team == ev.team).min_by(|a, b| a.pos.dist(me.pos).total_cmp(&b.pos.dist(me.pos))).filter(|p| p.pos.dist(me.pos) <= 1.5) {
                        *votes.entry((p.id, p.segment)).or_default() += 1;
                    }
                }
                let best = votes.into_iter().max_by_key(|v| v.1).map(|v| v.0);
                e.shooter = best;
                e.number = best.and_then(|b| main_numbers.get(&b).copied());
                e.read = false;
                how = if e.number.is_some() { "run" } else { "" };
            }
            e.others = ranked[1..].iter().take(2).copied().collect();
        }
        let team = if e.team == Team::Home { trs!("Heim", "home", "domicile", "local") } else { trs!("Gast", "away", "visiteurs", "visitante") };
        let mut line = format!("{:>3}/{}  {:>8}  {team:<5} {:+}  {:>3}  {:<16} {:>4} {:<6} {:.0} %   ({} {})", i + 1, events.len(), fmt_clock(e.t), e.points, e.to, e.basis.key(), num(e.number), how, e.confidence * 100.0, trs!("vorher", "before", "avant", "antes"), num(ev.number));
        if let Some(&(want, pts)) = report.as_ref().and_then(|r| r.get(&(e.team, e.to))) {
            if pts as i32 == e.points {
                compared += 1;
                if ev.number.is_some() && ev.number == want {
                    ok_before += 1;
                }
                let mark = match (e.number, want) {
                    (Some(a), Some(b)) if a == b => { ok += 1; "✓" }
                    (None, _) => { unknown += 1; "?" }
                    _ => { wrong += 1; "✗" }
                };
                line += &format!("   {} {} {mark}", trs!("Bericht", "report", "rapport", "informe"), num(want));
            }
        }
        println!("{line}");
        if let Some(w) = out.as_mut() {
            let _ = writeln!(w, "{}", e.to_json());
        }
    }
    let secs = t0.elapsed().as_secs_f64();
    println!("{}", tr!("{n_frames} Bilder in {} ({:.2} Bilder/s)", "{n_frames} frames in {} ({:.2} frames/s)", "{n_frames} images en {} ({:.2} images/s)", "{n_frames} imágenes en {} ({:.2} imágenes/s)", duration_hms(secs), n_frames as f64 / secs.max(0.001)));
    if report.is_some() {
        println!("{}", tr!("Werfer richtig: {}/{} (vorher {}), falsch: {}, ohne Nummer: {}", "Shooter right: {}/{} (before {}), wrong: {}, without number: {}", "Tireur correct : {}/{} (avant {}), faux : {}, sans numéro : {}", "Tirador correcto: {}/{} (antes {}), incorrecto: {}, sin dorsal: {}", ok, compared, ok_before, wrong, unknown));
    }
}

fn cmd_scorers(o: &Opts, input: &str) {
    use reco_minimap::live_score::{reference_scorers, ScoreEvent};
    let text = std::fs::read_to_string(input).unwrap_or_else(|e| fail(format!("{input}: {e}")));
    let frames: Vec<serde_json::Value> = text.lines().filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok()).filter(|v| v["players"].is_array()).collect();
    let mut readings: Vec<reco_minimap::scoreboard::Reading> = match o.s("raw") {
        Some(p) => std::fs::read_to_string(p).unwrap_or_else(|e| fail(format!("{p}: {e}"))).lines().filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok()).filter_map(|v| reco_minimap::tools::scoreboard::parse_reading(&v)).collect(),
        None => reco_minimap::tools::scoreboard::readings_in(&frames),
    };
    readings.sort_by(|a, b| a.t.total_cmp(&b.t));
    let g = SportProfile::basketball().goals;
    let (said, events): (Vec<f64>, Vec<ScoreEvent>) = reco_minimap::live_score::replay(&frames, &readings, [g[0], g[1]], Default::default()).into_iter().unzip();
    // the final state of every score (an update replaces its event)
    let mut last: std::collections::BTreeMap<u32, ScoreEvent> = Default::default();
    for e in &events {
        last.insert(e.sid, e.clone());
    }
    let report = o.s("reference").map(|p| {
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(p).unwrap_or_else(|e| fail(format!("{p}: {e}")))).unwrap_or_else(|e| fail(format!("{p}: {e}")));
        reference_scorers(&v)
    });
    let num = |n: Option<u32>| n.map(|n| format!("#{n}")).unwrap_or_else(|| "?".into());
    let (mut ok, mut wrong, mut unknown, mut compared) = (0, 0, 0, 0);
    let retracted = last.values().filter(|e| e.retracted).count();
    let delays: Vec<f64> = events.iter().zip(&said).filter(|(e, _)| !e.update).map(|(e, t)| t - e.t).collect();
    let named: Vec<f64> = last.values().filter(|e| e.number.is_some() && !e.retracted).filter_map(|e| events.iter().zip(&said).find(|(x, _)| x.sid == e.sid && x.number.is_some()).map(|(x, t)| t - x.t)).collect();
    for e in last.values().filter(|e| !e.retracted) {
        let first = events.iter().find(|x| x.sid == e.sid).unwrap();
        let team = if e.team == reco_minimap::team::Team::Home { trs!("Heim", "home", "domicile", "local") } else { trs!("Gast", "away", "visiteurs", "visitante") };
        let mut line = format!("{:>8}  {team:<5} {:+}  {:>3}  {:<16} {:>4}  {:.0} %", fmt_clock(e.t), e.points, e.to, e.basis.key(), num(e.number), e.confidence * 100.0);
        if first.pending && e.number.is_some() {
            line += &tr!("  (Nummer nachgeliefert)", "  (number delivered later)", "  (numéro livré plus tard)", "  (dorsal entregado después)");
        }
        if let Some(r) = report.as_ref() {
            if let Some(&(want, pts)) = r.get(&(e.team, e.to)) {
                if pts as i32 == e.points {
                    compared += 1;
                    let mark = match (e.number, want) {
                        (Some(a), Some(b)) if a == b => { ok += 1; "✓" }
                        (None, _) => { unknown += 1; "?" }
                        _ => { wrong += 1; "✗" }
                    };
                    line += &format!("   {} {} {mark}", trs!("Bericht", "report", "rapport", "informe"), num(want));
                }
            }
        }
        println!("{line}");
    }
    let median = |v: &[f64]| {
        let mut v = v.to_vec();
        v.sort_by(|a, b| a.total_cmp(b));
        v.get(v.len() / 2).copied().unwrap_or(0.0)
    };
    println!("{}", tr!("{} Punkte-Meldungen, {} zurückgenommen; gemeldet im Median {:.1} s nach der Anzeige, Spieler genannt im Median {:.1} s danach", "{} score reports, {} taken back; reported a median {:.1} s after the board, player named a median {:.1} s after", "{} annonces de points, {} retirées ; annoncées en médiane {:.1} s après le tableau, joueur nommé en médiane {:.1} s après", "{} avisos de puntos, {} retirados; avisados con una mediana de {:.1} s tras el marcador, jugador nombrado con una mediana de {:.1} s después", last.len(), retracted, median(&delays), median(&named)));
    if report.is_some() {
        println!("{}", tr!("Werfer richtig: {}/{}, falsch: {}, ohne Nummer: {}", "Shooter right: {}/{}, wrong: {}, without number: {}", "Tireur correct : {}/{}, faux : {}, sans numéro : {}", "Tirador correcto: {}/{}, incorrecto: {}, sin dorsal: {}", ok, compared, wrong, unknown));
    }
    if let Some(p) = o.s("json") {
        std::fs::write(p, events.iter().map(|e| e.to_json().to_string()).collect::<Vec<_>>().join("\n") + "\n").unwrap_or_else(|e| fail(format!("{p}: {e}")));
    }
}

// ---------------------------------------------------------------- selfcheck

fn cmd_selfcheck(o: &Opts, input: &str) {
    let info = open_info(o, input);
    let mut model = load_model(o);
    let tiles = plan(o, &info);
    let samples = o.u("samples", 12).max(1);
    let start = t_start(o);
    let span = t_duration(o).or(info.duration.map(|d| d - start - 1.0)).unwrap_or(60.0).max(1.0);
    eprintln!("{}", tr!("Panorama {}x{}, {} Kachel(n) à {} px, {} Stichproben\n", "Panorama {}x{}, {} tile(s) of {} px, {} samples\n", "Panorama {}x{}, {} tuile(s) de {} px, {} échantillons\n", "Panorama {}x{}, {} tesela(s) de {} px, {} muestras\n", info.w, info.h, tiles.len(), o.u("tile", 512), samples));

    let nc = model.cfg.n_classes;
    let (mut lmin, mut lmax) = (f32::INFINITY, f32::NEG_INFINITY);
    let (mut bmin, mut bmax) = (f32::INFINITY, f32::NEG_INFINITY);
    let mut argmax_hits = vec![0usize; nc];
    let mut best_score = vec![0f32; nc];
    let mut tile_ms = Vec::new();
    let (mut players, mut refs, mut balls) = (Vec::new(), Vec::new(), Vec::new());
    let (mut ball_w, mut ball_h, mut pl_h, mut ball_scores) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut frames_with_ball = 0usize;
    let mut done = 0usize;
    let mut last_frame: Option<Frame> = None;
    // per tile size: (player hits, referee hits, ball hits, player heights in panorama px)
    let mut per_scale: std::collections::BTreeMap<u32, (usize, usize, usize, Vec<f32>)> = Default::default();

    for s in 0..samples {
        if progress::stop_requested() {
            break;
        }
        progress::report(Some(s as f64 / samples as f64), None, &tr!("Stichprobe {} von {}", "sample {} of {}", "échantillon {} sur {}", "muestra {} de {}", s + 1, samples));
        let t = start + span * (s as f64 + 0.5) / samples as f64;
        let frame = match video::grab(input, &info, t) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("  t={t:.1}s: {e}");
                continue;
            }
        };
        let mut dets = Vec::new();
        for tile in &tiles {
            let chw = frame.tile_tensor(tile, model.size, model.norm());
            let t0 = Instant::now();
            let (boxes, logits, nq, ncl) = model.run_raw(&chw).unwrap_or_else(|e| fail(e));
            tile_ms.push(t0.elapsed().as_secs_f32() * 1000.0);
            if ncl != nc {
                fail::<()>(tr!("Modell liefert {ncl} Klassen-Logits, runtime.json nennt {nc}", "The model returns {ncl} class logits, runtime.json lists {nc}", "Le modèle renvoie {ncl} logits de classe, runtime.json en indique {nc}", "El modelo devuelve {ncl} logits de clase, runtime.json indica {nc}"));
            }
            for v in &logits {
                lmin = lmin.min(*v);
                lmax = lmax.max(*v);
            }
            for v in &boxes {
                bmin = bmin.min(*v);
                bmax = bmax.max(*v);
            }
            for q in 0..nq {
                let l = &logits[q * nc..(q + 1) * nc];
                let (ci, mx) = l.iter().enumerate().fold((0, f32::NEG_INFINITY), |a, (i, &v)| if v > a.1 { (i, v) } else { a });
                let sc = sigmoid(mx);
                best_score[ci] = best_score[ci].max(sc);
                if sc >= 0.5 {
                    argmax_hits[ci] += 1;
                }
                if sc >= 0.05 && model.cfg.class_map.get(ci).copied().flatten() == Some(Class::Ball) {
                    ball_scores.push(sc);
                }
            }
            if let Ok(d) = reco_minimap::detect::decode_rfdetr(&boxes, &logits, &model.cfg) {
                let e = per_scale.entry(tile.w.max(tile.h)).or_insert((0, 0, 0, Vec::new()));
                for d in d {
                    let m = reco_minimap::detect::tile_to_pano(&d, tile, frame.w as u32, frame.h as u32);
                    match m.class {
                        Class::Player => {
                            e.0 += 1;
                            e.3.push(m.h * frame.h as f32);
                        }
                        Class::Referee => e.1 += 1,
                        Class::Ball => e.2 += 1,
                    }
                    dets.push(m);
                }
            }
        }
        let dets = nms(dets, 0.5);
        let (np, nr, nb) = (dets.iter().filter(|d| d.class == Class::Player).count(), dets.iter().filter(|d| d.class == Class::Referee).count(), dets.iter().filter(|d| d.class == Class::Ball).count());
        players.push(np as f32);
        refs.push(nr as f32);
        balls.push(nb as f32);
        if nb > 0 {
            frames_with_ball += 1;
        }
        for d in &dets {
            match d.class {
                Class::Ball => {
                    ball_w.push(d.w * frame.w as f32);
                    ball_h.push(d.h * frame.h as f32);
                }
                Class::Player => pl_h.push(d.h * frame.h as f32),
                _ => {}
            }
        }
        if let Some(dir) = o.s("annotate") {
            let _ = std::fs::create_dir_all(dir);
            let mut f = Frame { w: frame.w, h: frame.h, rgb: frame.rgb.clone() };
            draw_dets(&mut f, &dets);
            let p = format!("{dir}/sample_{s:02}_t{:.1}s.png", t);
            if let Err(e) = f.write_png(&p) {
                eprintln!("  annotate: {e}");
            }
        }
        last_frame = Some(frame);
        done += 1;
        eprintln!("{}", tr!("  t={t:6.1}s  Spieler {np:2}  Schiris {nr}  Ball {nb}", "  t={t:6.1}s  players {np:2}  referees {nr}  ball {nb}", "  t={t:6.1}s  joueurs {np:2}  arbitres {nr}  ballon {nb}", "  t={t:6.1}s  jugadores {np:2}  árbitros {nr}  balón {nb}"));
    }
    if done == 0 {
        fail::<()>(trs!("kein Frame lesbar", "no frame could be read", "aucune image lisible", "no se pudo leer ninguna imagen"));
    }

    println!("{}", trs!("\n================ Selbsttest ================", "\n================ Self-check ================", "\n================ Autotest ================", "\n================ Autocomprobación ================"));
    println!("{}", tr!("Inferenz: {:.0} ms/Kachel (Median) -> {:.0} ms/Bild bei {} Kacheln", "Inference: {:.0} ms/tile (median) -> {:.0} ms/frame with {} tiles", "Inférence : {:.0} ms/tuile (médiane) -> {:.0} ms/image avec {} tuiles", "Inferencia: {:.0} ms/tesela (mediana) -> {:.0} ms/imagen con {} teselas", median(&mut tile_ms.clone()).unwrap_or(0.0), median(&mut tile_ms.clone()).unwrap_or(0.0) * tiles.len() as f32, tiles.len()));
    if let Some(f) = &last_frame {
        let mut walls = Vec::new();
        for _ in 0..4 {
            let t0 = Instant::now();
            let _ = model.detect(f, &tiles);
            walls.push(t0.elapsed().as_secs_f32() * 1000.0);
        }
        walls.remove(0); // first call includes warm-up
        println!("{}", tr!("Wandzeit pro Bild mit {} Worker(n): {:.0} ms (alle {} Kacheln, Median)", "Wall time per frame with {} worker(s): {:.0} ms (all {} tiles, median)", "Temps réel par image avec {} worker(s) : {:.0} ms (les {} tuiles, médiane)", "Tiempo real por imagen con {} worker(s): {:.0} ms (las {} teselas, mediana)", model.workers(), median(&mut walls).unwrap_or(0.0), tiles.len()));
    }
    println!("{}", tr!("Logits: {lmin:.1} … {lmax:.1}   Boxen-Werte: {bmin:.3} … {bmax:.3}", "Logits: {lmin:.1} … {lmax:.1}   box values: {bmin:.3} … {bmax:.3}", "Logits : {lmin:.1} … {lmax:.1}   valeurs des boîtes : {bmin:.3} … {bmax:.3}", "Logits: {lmin:.1} … {lmax:.1}   valores de los recuadros: {bmin:.3} … {bmax:.3}"));
    println!("{}", trs!("\nKlassen-Index  (laut runtime.json)   Treffer >=0.5   bester Score", "\nClass index  (from runtime.json)   hits >=0.5   best score", "\nIndice de classe  (selon runtime.json)   détections >=0.5   meilleur score", "\nÍndice de clase  (según runtime.json)   detecciones >=0.5   mejor puntuación"));
    for i in 0..nc {
        // a COCO model has 80 classes: list only those that count here or were seen
        if nc > 8 && model.cfg.class_map.get(i).copied().flatten().is_none() && argmax_hits[i] == 0 {
            continue;
        }
        println!("  [{i}] {:<10}  {:>12}   {:>7.2}", model.info.classes.get(i).map(|s| s.as_str()).unwrap_or("?"), argmax_hits[i], best_score[i]);
    }
    println!("{}", trs!("\nPro Maßstab (Kachelgröße -> Verkleinerung im Modelleingang):", "\nPer scale (tile size -> reduction in the model input):", "\nPar échelle (taille de tuile -> réduction à l'entrée du modèle) :", "\nPor escala (tamaño de tesela -> reducción en la entrada del modelo):"));
    for (sz, (np, nr, nb, hs)) in &per_scale {
        let mut hs = hs.clone();
        let hp = median(&mut hs).unwrap_or(0.0);
        println!("{}", tr!("  Kachel {sz:>5} px (x{:.2}): Spieler-Treffer {np:>4}, Spielerhöhe im Panorama {hp:>4.0} px = im Modelleingang {:>4.0} px; Schiris {nr}, Ball {nb}", "  tile {sz:>5} px (x{:.2}): player hits {np:>4}, player height in the panorama {hp:>4.0} px = in the model input {:>4.0} px; referees {nr}, ball {nb}", "  tuile {sz:>5} px (x{:.2}) : joueurs détectés {np:>4}, hauteur des joueurs dans le panorama {hp:>4.0} px = à l'entrée du modèle {:>4.0} px ; arbitres {nr}, ballon {nb}", "  tesela {sz:>5} px (x{:.2}): jugadores detectados {np:>4}, altura de jugador en el panorama {hp:>4.0} px = en la entrada del modelo {:>4.0} px; árbitros {nr}, balón {nb}", 512.0 / *sz as f32, hp * 512.0 / *sz as f32));
    }
    if let Some((sz, (np, ..))) = per_scale.iter().max_by_key(|(_, v)| v.0) {
        println!("{}", tr!("  -> meiste Spieler bei Kachel {sz} px ({np} Treffer).", "  -> most players with tile {sz} px ({np} hits).", "  -> le plus de joueurs avec la tuile {sz} px ({np} détections).", "  -> más jugadores con la tesela de {sz} px ({np} detecciones)."));
    }
    let mut pl = players.clone();
    let mut rf = refs.clone();
    println!("{}", tr!("\nPro Bild (Median): Spieler {:.0}, Schiris {:.0}; Ball in {:.0}% der Bilder", "\nPer frame (median): players {:.0}, referees {:.0}; ball in {:.0}% of the frames", "\nPar image (médiane) : joueurs {:.0}, arbitres {:.0} ; ballon dans {:.0}% des images", "\nPor imagen (mediana): jugadores {:.0}, árbitros {:.0}; balón en el {:.0}% de las imágenes", median(&mut pl).unwrap_or(0.0), median(&mut rf).unwrap_or(0.0), 100.0 * frames_with_ball as f32 / done as f32));
    if let (Some(w), Some(h)) = (median(&mut ball_w.clone()), median(&mut ball_h.clone())) {
        println!("{}", tr!("Ball-Größe im Panorama (Median): {w:.0} x {h:.0} px", "Ball size in the panorama (median): {w:.0} x {h:.0} px", "Taille du ballon dans le panorama (médiane) : {w:.0} x {h:.0} px", "Tamaño del balón en el panorama (mediana): {w:.0} x {h:.0} px"));
    }
    if let Some(h) = median(&mut pl_h.clone()) {
        println!("{}", tr!("Spielerhöhe im Panorama (Median): {h:.0} px", "Player height in the panorama (median): {h:.0} px", "Hauteur des joueurs dans le panorama (médiane) : {h:.0} px", "Altura de jugador en el panorama (mediana): {h:.0} px"));
    }
    if let Some(m) = median(&mut ball_scores.clone()) {
        println!("{}", tr!("Ball-Scores >= 0.05: Median {m:.2}, {} Kandidaten (Schwelle jetzt {:.2})", "Ball scores >= 0.05: median {m:.2}, {} candidates (threshold now {:.2})", "Scores du ballon >= 0.05 : médiane {m:.2}, {} candidats (seuil actuel {:.2})", "Puntuaciones del balón >= 0.05: mediana {m:.2}, {} candidatos (umbral actual {:.2})", ball_scores.len(), model.cfg.thr_ball));
    }

    println!("{}", trs!("\nBewertung:", "\nAssessment:", "\nÉvaluation :", "\nValoración:"));
    let mut warn = false;
    if bmax > 1.5 {
        println!("{}", tr!("  ! Boxen sind nicht auf 0..1 normalisiert (max {bmax:.1}) – vermutlich Pixel (0..{}); Decoder muss durch die Eingangsgröße teilen.", "  ! Boxes are not normalised to 0..1 (max {bmax:.1}) – probably pixels (0..{}); the decoder must divide by the input size.", "  ! Les boîtes ne sont pas normalisées sur 0..1 (max {bmax:.1}) – sans doute des pixels (0..{}) ; le décodeur doit diviser par la taille d'entrée.", "  ! Los recuadros no están normalizados a 0..1 (máx {bmax:.1}) – probablemente píxeles (0..{}); el decodificador debe dividir por el tamaño de entrada.", model.size));
        warn = true;
    } else if bmin < -0.2 {
        println!("{}", tr!("  ! Boxen haben negative Werte ({bmin:.2}) – ggf. anderes Boxformat (xyxy).", "  ! Boxes have negative values ({bmin:.2}) – possibly another box format (xyxy).", "  ! Les boîtes ont des valeurs négatives ({bmin:.2}) – peut-être un autre format (xyxy).", "  ! Los recuadros tienen valores negativos ({bmin:.2}) – quizá otro formato (xyxy)."));
        warn = true;
    } else {
        println!("{}", trs!("  ok Boxen liegen in 0..1 (cx,cy,w,h plausibel).", "  ok Boxes lie in 0..1 (cx,cy,w,h plausible).", "  ok Les boîtes sont dans 0..1 (cx,cy,w,h plausibles).", "  ok Los recuadros están en 0..1 (cx,cy,w,h plausibles)."));
    }
    let total_hits: usize = argmax_hits.iter().sum();
    if total_hits == 0 {
        println!("{}", trs!("  ! Keine einzige Erkennung >= 0.5: Vorverarbeitung (RGB/ImageNet-Normalisierung), --roi oder Kachelgröße prüfen.", "  ! Not a single detection >= 0.5: check the preprocessing (RGB/ImageNet normalisation), --roi or the tile size.", "  ! Aucune détection >= 0.5 : vérifier le prétraitement (RGB/normalisation ImageNet), --roi ou la taille des tuiles.", "  ! Ninguna detección >= 0.5: revisa el preprocesado (RGB/normalización ImageNet), --roi o el tamaño de tesela."));
        warn = true;
    } else {
        let p_idx = (0..nc).find(|&i| model.cfg.class_map.get(i).copied().flatten() == Some(Class::Player));
        if let Some(pi) = p_idx {
            let max_i = (0..nc).max_by_key(|&i| argmax_hits[i]).unwrap();
            if max_i != pi {
                println!("{}", tr!("  ! Die meisten Treffer liegen auf Index [{max_i}] ('{}'), nicht auf 'player' [{pi}] – Klassenreihenfolge/Offset prüfen.", "  ! Most hits are on index [{max_i}] ('{}'), not on 'player' [{pi}] – check the class order/offset.", "  ! La plupart des détections sont sur l'indice [{max_i}] ('{}'), pas sur 'player' [{pi}] – vérifier l'ordre/le décalage des classes.", "  ! La mayoría de las detecciones están en el índice [{max_i}] ('{}'), no en 'player' [{pi}] – revisa el orden/desplazamiento de las clases.", model.info.classes.get(max_i).map(|s| s.as_str()).unwrap_or("?")));
                warn = true;
            } else {
                println!("{}", trs!("  ok Die meisten Treffer liegen auf 'player'.", "  ok Most hits are on 'player'.", "  ok La plupart des détections sont sur 'player'.", "  ok La mayoría de las detecciones están en 'player'."));
            }
        }
    }
    let mp = median(&mut pl).unwrap_or(0.0);
    if mp < 6.0 || mp > 16.0 {
        println!("{}", tr!("  ? Spieler pro Bild (Median {mp:.0}) weicht von ~10 ab: --thr-player, --roi, Kachelgröße oder Bildausschnitt prüfen.", "  ? Players per frame (median {mp:.0}) is far from the expected number on the field: check --thr-player, --roi, the tile size or the picture area.", "  ? Joueurs par image (médiane {mp:.0}) loin du nombre attendu sur le terrain : vérifier --thr-player, --roi, la taille des tuiles ou le cadrage.", "  ? Jugadores por imagen (mediana {mp:.0}) lejos del número esperado en el campo: revisa --thr-player, --roi, el tamaño de tesela o el encuadre."));
    } else {
        println!("{}", trs!("  ok Spieleranzahl plausibel.", "  ok Number of players plausible.", "  ok Nombre de joueurs plausible.", "  ok Número de jugadores plausible."));
    }
    let rate = frames_with_ball as f32 / done as f32;
    if rate < 0.3 {
        println!("{}", tr!("  ? Ball nur in {:.0}% der Bilder: --thr-ball senken (z.B. 0.2), kleinere --tile / mehr --overlap, oder Ball-Training verbessern.", "  ? Ball in only {:.0}% of the frames: lower --thr-ball (e.g. 0.2), use a smaller --tile / more --overlap, or improve the ball training.", "  ? Ballon dans seulement {:.0}% des images : baisser --thr-ball (p. ex. 0.2), réduire --tile / augmenter --overlap, ou améliorer l'entraînement du ballon.", "  ? Balón solo en el {:.0}% de las imágenes: baja --thr-ball (p. ej. 0.2), usa un --tile menor / más --overlap, o mejora el entrenamiento del balón.", rate * 100.0));
    } else {
        println!("{}", tr!("  ok Ball wird in {:.0}% der Bilder gefunden.", "  ok The ball is found in {:.0}% of the frames.", "  ok Le ballon est trouvé dans {:.0}% des images.", "  ok El balón se encuentra en el {:.0}% de las imágenes.", rate * 100.0));
    }
    if !warn {
        println!("{}", trs!("\nAnnahmen bestätigt – weiter mit: reco-minimap calibrate / colors / run", "\nAssumptions confirmed – continue with: reco-minimap calibrate / colors / run", "\nHypothèses confirmées – continuer avec : reco-minimap calibrate / colors / run", "\nSupuestos confirmados – continúa con: reco-minimap calibrate / colors / run"));
    }
    let _ = std::io::stdout().flush();
}

fn draw_dets(f: &mut Frame, dets: &[Det]) {
    let (fw, fh) = (f.w as f32, f.h as f32);
    for d in dets {
        let (c, th) = match d.class {
            Class::Player => ([0u8, 220, 255], 2),
            Class::Referee => ([255u8, 230, 0], 2),
            Class::Ball => ([255u8, 140, 0], 3),
        };
        let (x0, y0, x1, y1) = (((d.cx - d.w / 2.0) * fw) as i64, ((d.cy - d.h / 2.0) * fh) as i64, ((d.cx + d.w / 2.0) * fw) as i64, ((d.cy + d.h / 2.0) * fh) as i64);
        f.rect(x0, y0, x1, y1, c, th);
    }
}

// ---------------------------------------------------------------- ocr-bench

fn load_rgb(path: &str) -> Option<(usize, usize, Vec<u8>)> {
    let info = video::probe(path).ok()?;
    let mut r = FrameReader::open(path, &info, 0.0, None, 1).ok()?;
    let f = r.next()?;
    Some((f.w, f.h, f.rgb))
}

fn cmd_ocr_bench(o: &Opts, manifest: &str) {
    let model_path = o.s("ocr-model").map(std::path::PathBuf::from).unwrap_or_else(ocr::default_model_path);
    let mut reader = NumberReader::load(&model_path).unwrap_or_else(|e| fail(e));
    let roster = o.s("roster").map(parse_roster).unwrap_or_default();
    let txt = std::fs::read_to_string(manifest).unwrap_or_else(|e| fail(format!("{manifest}: {e}")));
    let mut stats: std::collections::BTreeMap<String, (usize, usize, usize, usize, usize)> = Default::default(); // n, free ok, roster ok, confident, confident ok
    for line in txt.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 2 {
            continue;
        }
        let (path, label) = (f[0], f[1]);
        let group = f.get(2).unwrap_or(&"all").to_string();
        let (w, h, rgb) = match load_rgb(path) { Some(x) => x, None => { eprintln!("{}", tr!("nicht lesbar: {path}", "cannot read: {path}", "illisible : {path}", "no se puede leer: {path}")); continue; } };
        let crop = ocr::Crop { w, h, rgb };
        let e = stats.entry(group).or_default();
        e.0 += 1;
        if let Ok(r) = ocr::read_best(&mut reader, &crop, o.has("thorough")) {
            let (s, _) = ctc_greedy(&r.probs, r.steps);
            if s == label || parse_number(&s).map(|n| n.to_string()) == Some(label.to_string()) { e.1 += 1; }
            if let Some((n, post)) = ctc_roster(&r.probs, r.steps, &roster) {
                if n.to_string() == label { e.2 += 1; }
                if post >= 0.8 { e.3 += 1; if n.to_string() == label { e.4 += 1; } }
            }
        }
    }
    println!("{:<12}{:>6}{:>14}{:>14}{:>26}", trs!("Gruppe", "group", "groupe", "grupo"), "n", trs!("frei richtig", "free, correct", "libre, correct", "libre, correcto"), trs!("Kader richtig", "roster, correct", "effectif, correct", "plantilla, correcto"), trs!("sicher (>=0.8): Anteil/richtig", "confident (>=0.8): share/correct", "sûr (>=0.8) : part/correct", "seguro (>=0.8): parte/correcto"));
    for (g, (n, free, ros, conf, conf_ok)) in &stats {
        let pc = |a: usize, b: usize| if b == 0 { 0.0 } else { 100.0 * a as f32 / b as f32 };
        println!("{:<12}{:>6}{:>13.0}%{:>13.0}%{:>14.0}% / {:.0}%", g, n, pc(*free, *n), pc(*ros, *n), pc(*conf, *n), pc(*conf_ok, *conf));
    }
}

// ---------------------------------------------------------------- import-model

fn cmd_import_model(o: &Opts, input: &str) {
    let to = o.s("to").unwrap_or("models");
    let m = models::import(std::path::Path::new(input), std::path::Path::new(to)).unwrap_or_else(|e| fail(e));
    println!("{}", tr!("Importiert: {} -> {}", "Imported: {} -> {}", "Importé : {} -> {}", "Importado: {} -> {}", m.id, m.dir.display()));
    println!("{}", tr!("  Sportart im Modell: {}", "  Sport in the model: {}", "  Sport du modèle : {}", "  Deporte del modelo: {}", m.sport.as_deref().unwrap_or(trs!("(nicht angegeben)", "(not stated)", "(non indiqué)", "(no indicado)"))));
    println!("{}", tr!("  Klassen: {:?}, Eingabe {}x{}, {:.0} MB", "  Classes: {:?}, input {}x{}, {:.0} MB", "  Classes : {:?}, entrée {}x{}, {:.0} Mo", "  Clases: {:?}, entrada {}x{}, {:.0} MB", m.classes, m.input_size, m.input_size, m.size_mb));
    println!("{}", tr!("  Prüfsumme: {}", "  Checksum: {}", "  Somme de contrôle : {}", "  Suma de comprobación: {}", match m.sha { models::Sha::Ok => trs!("stimmt", "matches", "correcte", "correcta"), models::Sha::Bad => trs!("STIMMT NICHT", "DOES NOT MATCH", "NE CORRESPOND PAS", "NO COINCIDE"), models::Sha::None => trs!("keine vorhanden", "none present", "aucune", "ninguna") }));
}

// ---------------------------------------------------------------- stats

fn pct(v: &mut Vec<f64>, p: f64) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[((v.len() - 1) as f64 * p).round() as usize]
}

/// Cuts highlight clips around moments: `clip VIDEO --at 12.5,80 [--before 6] [--after 4] --out DIR`.
/// Re-encodes (H.264) so every clip starts exactly at its moment; one file per moment.
fn cmd_clip(o: &Opts, input: &str) {
    let at: Vec<f64> = o.s("at").unwrap_or_else(|| fail(trs!("--at fehlt", "--at is missing", "--at manquant", "falta --at"))).split(',').filter_map(|x| parse_clock(x.trim())).collect();
    let (before, after) = (o.f("before", 6.0).max(0.0), o.f("after", 4.0).max(0.5));
    let dir = std::path::PathBuf::from(o.s("out").unwrap_or("clips"));
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| fail(format!("{}: {e}", dir.display())));
    let stem = std::path::Path::new(input).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "clip".into());
    for (i, t) in at.iter().enumerate() {
        if progress::stop_requested() {
            break;
        }
        progress::report(Some(i as f64 / at.len() as f64), None, &tr!("Clip {} von {}", "clip {} of {}", "clip {} sur {}", "clip {} de {}", i + 1, at.len()));
        let start = (t - before).max(0.0);
        let out = dir.join(format!("{stem}-{}.mp4", fmt_clock(*t).replace(':', "m")));
        let st = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-ss", &format!("{start:.3}"), "-i", input, "-t", &format!("{:.3}", t - start + after), "-c:v", "libx264", "-preset", "veryfast", "-crf", "20", "-c:a", "aac", "-movflags", "+faststart"])
            .arg(&out)
            .status()
            .unwrap_or_else(|e| fail(format!("ffmpeg: {e}")));
        if !st.success() {
            fail::<()>(tr!("ffmpeg konnte den Clip bei {} nicht schneiden", "ffmpeg could not cut the clip at {}", "ffmpeg n'a pas pu couper le clip à {}", "ffmpeg no pudo cortar el clip en {}", fmt_clock(*t)));
        }
        println!("{}", out.display());
    }
    progress::report(Some(1.0), None, "");
}

/// Several moments of a game joined into one video each (`--plan plan.json` or `--at t1,t2 --label X`).
fn cmd_reel(o: &Opts, input: &str) {
    use reco_minimap::tools::reel;
    let (before, after) = (o.f("before", 6.0), o.f("after", 4.0));
    let reels = match (o.s("plan"), o.s("at")) {
        (Some(p), _) => {
            let txt = std::fs::read_to_string(p).unwrap_or_else(|e| fail(format!("{p}: {e}")));
            let v: serde_json::Value = serde_json::from_str(&txt).unwrap_or_else(|e| fail(format!("{p}: {e}")));
            reel::parse_plan(&v, before, after).unwrap_or_else(|e| fail(e))
        }
        (None, Some(at)) => {
            let moments = at.split(',').filter_map(|x| parse_clock(x.trim())).map(|t| reel::Moment { t, before, after }).collect();
            vec![reel::Reel { label: o.s("label").unwrap_or("Video").to_string(), moments }]
        }
        _ => fail(trs!("--plan oder --at fehlt", "--plan or --at is missing", "--plan ou --at manquant", "falta --plan o --at")),
    };
    if reels.is_empty() {
        fail::<()>(trs!("kein Moment gewählt", "no moment chosen", "aucun moment choisi", "ningún momento elegido"));
    }
    let info = video::probe(input).unwrap_or_else(|e| fail(e));
    let dir = std::path::PathBuf::from(o.s("out").unwrap_or("videos"));
    for f in reel::make_all(input, &reels, &dir, info.duration).unwrap_or_else(|e| fail(e)) {
        println!("{}", f.display());
    }
}

/// `stats --report`: shooters, misses, fouls, minutes and substitutions from the official match report.
fn add_match_report(r: &mut serde_json::Value, path: &str, frames: &[serde_json::Value], profile: &SportProfile) {
    use reco_minimap::tools::match_report::{apply, Report};
    if profile.id != "basketball" || profile.goals.len() != 2 {
        fail::<()>(trs!("--report gibt es nur für Basketball", "--report is for basketball only", "--report n'existe que pour le basket", "--report solo existe para baloncesto"));
    }
    let txt = std::fs::read_to_string(path).unwrap_or_else(|e| fail(format!("{path}: {e}")));
    let rep = Report::parse(&txt).unwrap_or_else(|e| fail(format!("{path}: {e}")));
    let n = apply(r, &rep, frames, [profile.goals[0], profile.goals[1]]);
    let all = rep.events.len();
    eprintln!("{}", tr!("Spielbericht: {all} Ereignisse, {n} davon im Video verortet", "Match report: {all} events, {n} of them located in the video", "Feuille de match : {all} événements, dont {n} situés dans la vidéo", "Acta del partido: {all} acciones, {n} de ellas localizadas en el vídeo"));
    for (i, what) in rep.problems() {
        let e = &rep.events[i];
        eprintln!("{}", tr!("  passt nicht (Viertel {}, {}): {what}", "  does not fit (period {}, {}): {what}", "  incohérent (période {}, {}) : {what}", "  no encaja (periodo {}, {}): {what}", e.period, e.clock.map(|c| format!("{}:{:02}", c / 60, c % 60)).unwrap_or("?".into())));
    }
}

fn cmd_stats(o: &Opts, path: &str) {
    if o.has("json") {
        // machine-readable statistics per sport (the charts in the interface)
        let profile = o.s("court").map(|p| load_court(p).1).unwrap_or_else(SportProfile::basketball);
        let txt = std::fs::read_to_string(path).unwrap_or_else(|e| fail(format!("{path}: {e}")));
        let mut frames: Vec<serde_json::Value> = txt.lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
        let filled = (profile.id == "basketball").then(|| (basketball_history::resolve(&mut frames), deferred_numbers::restore(&mut frames)));
        let mut r = reco_minimap::tools::stats::report_with(&profile, &frames, direction_opt(o));
        if let Some((count, deferred)) = filled {
            r["identity_backfill"] = serde_json::json!({"player_frames":count,"window_seconds":20,"deferred_lineup_votes":deferred});
        }
        if let Some(p) = o.s("report") {
            add_match_report(&mut r, p, &frames, &profile);
        }
        match o.s("json").filter(|v| !v.is_empty() && *v != "true") {
            Some(out) => std::fs::write(out, serde_json::to_string_pretty(&r).unwrap()).unwrap_or_else(|e| fail(format!("{out}: {e}"))),
            None => println!("{}", serde_json::to_string_pretty(&r).unwrap()),
        }
        return;
    }
    let field = o.s("court").map(|p| load_court(p).1.field).unwrap_or(Field::basketball());
    use std::collections::{HashMap, HashSet};
    let txt = std::fs::read_to_string(path).unwrap_or_else(|e| fail(format!("{path}: {e}")));
    let frames: Vec<serde_json::Value> = txt.lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
    if frames.len() < 2 {
        fail::<()>(trs!("zu wenige Bilder in der Datei", "too few frames in the file", "trop peu d'images dans le fichier", "muy pocas imágenes en el archivo"));
    }
    let n = frames.len();
    let (t0, t1) = (frames[0]["t"].as_f64().unwrap_or(0.0), frames[n - 1]["t"].as_f64().unwrap_or(0.0));
    let (mut home_n, mut away_n, mut ref_n) = (Vec::new(), Vec::new(), Vec::new());
    let (mut f55, mut f2) = (0usize, 0usize);
    let mut ids: HashMap<&str, HashSet<u64>> = HashMap::new();
    let mut prev: HashMap<u64, (f64, f64, f64)> = HashMap::new();
    let (mut speeds, mut vis_frac) = (Vec::new(), Vec::new());
    let (mut outside, mut jumps) = (0usize, 0usize);
    let mut ball_states: HashMap<String, usize> = HashMap::new();
    let (mut switches, mut flights, mut last_holder, mut last_state) = (0usize, 0usize, None::<u64>, String::new());
    for f in &frames {
        let t = f["t"].as_f64().unwrap_or(0.0);
        let (mut h, mut a, mut vis, mut tot) = (0, 0, 0, 0);
        for p in f["players"].as_array().into_iter().flatten() {
            let id = p["id"].as_u64().unwrap_or(0);
            let team = match p["team"].as_str() { Some("home") => { h += 1; "home" } _ => { a += 1; "away" } };
            ids.entry(team).or_default().insert(id);
            tot += 1;
            if p["state"].as_str() == Some("visible") {
                vis += 1;
            }
            let (x, y) = (p["x"].as_f64().unwrap_or(0.0), p["y"].as_f64().unwrap_or(0.0));
            if !field.contains(reco_minimap::geom::Vec2::new(x as f32, y as f32), 1.5) {
                outside += 1;
            }
            if let Some((pt, px, py)) = prev.get(&id) {
                let dt = (t - pt).max(1e-3);
                let sp = ((x - px).powi(2) + (y - py).powi(2)).sqrt() / dt;
                speeds.push(sp);
                if sp >= 11.0 {
                    jumps += 1;
                }
            }
            prev.insert(id, (t, x, y));
        }
        if h == 5 && a == 5 {
            f55 += 1;
        }
        let r = f["referees"].as_array().map(|r| r.len()).unwrap_or(0);
        if r == 2 {
            f2 += 1;
        }
        home_n.push(h as f64);
        away_n.push(a as f64);
        ref_n.push(r as f64);
        if tot > 0 {
            vis_frac.push(vis as f64 / tot as f64);
        }
        let b = &f["ball"];
        let st = b["state"].as_str().unwrap_or("unknown").to_string();
        *ball_states.entry(st.clone()).or_default() += 1;
        if st == "flight" && last_state != "flight" {
            flights += 1;
        }
        let holder = if st == "held" { b["holder"].as_u64() } else { None };
        if holder.is_some() && last_holder.is_some() && holder != last_holder {
            switches += 1;
        }
        if holder.is_some() {
            last_holder = holder;
        }
        last_state = st;
    }
    let mean = |v: &Vec<f64>| v.iter().sum::<f64>() / v.len().max(1) as f64;
    println!("{}", trs!("================ Lauf-Report ================", "================ Run report ================", "================ Rapport de traitement ================", "================ Informe del proceso ================"));
    println!("{}", tr!("{n} Bilder, {:.1} s ({:.1} Bilder/s Ausgabe)", "{n} frames, {:.1} s ({:.1} frames/s output)", "{n} images, {:.1} s ({:.1} images/s en sortie)", "{n} imágenes, {:.1} s ({:.1} imágenes/s de salida)", t1 - t0, n as f64 / (t1 - t0).max(1e-6)));
    println!("{}", tr!("\nSlots: Heim im Mittel {:.1}, Gast {:.1}; genau 5+5 in {:.0}% der Bilder; 2 Schiris in {:.0}% (Schiris im Mittel {:.1})", "\nSlots: home {:.1} on average, away {:.1}; exactly 5+5 in {:.0}% of the frames; 2 referees in {:.0}% (referees {:.1} on average)", "\nPlaces : domicile {:.1} en moyenne, visiteurs {:.1} ; exactement 5+5 dans {:.0}% des images ; 2 arbitres dans {:.0}% (arbitres {:.1} en moyenne)", "\nPuestos: local {:.1} de media, visitante {:.1}; exactamente 5+5 en el {:.0}% de las imágenes; 2 árbitros en el {:.0}% (árbitros {:.1} de media)", mean(&home_n), mean(&away_n), 100.0 * f55 as f64 / n as f64, 100.0 * f2 as f64 / n as f64, mean(&ref_n)));
    println!("{}", tr!("Verschiedene Spieler-IDs: Heim {}, Gast {} (ideal 5 + 5; mehr = Slots werden neu vergeben)", "Distinct player IDs: home {}, away {} (ideal 5 + 5; more = slots are being re-assigned)", "Identifiants de joueurs distincts : domicile {}, visiteurs {} (idéal 5 + 5 ; davantage = des places sont réattribuées)", "IDs de jugador distintos: local {}, visitante {} (ideal 5 + 5; más = los puestos se reasignan)", ids.get("home").map(|s| s.len()).unwrap_or(0), ids.get("away").map(|s| s.len()).unwrap_or(0)));
    println!("{}", tr!("Sichtbar (nicht verdeckt/verloren): {:.0}% der Spieler-Einträge", "Visible (not hidden/lost): {:.0}% of the player entries", "Visibles (ni masqués ni perdus) : {:.0}% des entrées de joueurs", "Visibles (ni ocultos ni perdidos): {:.0}% de las entradas de jugador", 100.0 * mean(&vis_frac)));
    let mut sp = speeds.clone();
    println!("{}", tr!("Geschwindigkeit der Punkte: Median {:.1} m/s, 99% {:.1} m/s, max {:.1} m/s; Schritte an der Tempogrenze (>= 11 m/s): {jumps} von {} ({:.1}%); außerhalb des Felds: {outside}", "Speed of the dots: median {:.1} m/s, 99% {:.1} m/s, max {:.1} m/s; steps at the speed limit (>= 11 m/s): {jumps} of {} ({:.1}%); outside the field: {outside}", "Vitesse des points : médiane {:.1} m/s, 99% {:.1} m/s, max {:.1} m/s ; pas à la vitesse limite (>= 11 m/s) : {jumps} sur {} ({:.1}%) ; hors du terrain : {outside}", "Velocidad de los puntos: mediana {:.1} m/s, 99% {:.1} m/s, máx {:.1} m/s; pasos en el límite de velocidad (>= 11 m/s): {jumps} de {} ({:.1}%); fuera del campo: {outside}", pct(&mut sp, 0.5), pct(&mut sp, 0.99), pct(&mut sp, 1.0), speeds.len(), 100.0 * jumps as f64 / speeds.len().max(1) as f64));
    let tot: usize = ball_states.values().sum();
    let g = |k: &str| 100.0 * *ball_states.get(k).unwrap_or(&0) as f64 / tot as f64;
    println!("{}", tr!("Ball: gehalten {:.0}%, Flug {:.0}%, frei {:.0}%, unbekannt {:.0}%; {flights} Flugphasen, {switches} Ballhalter-Wechsel", "Ball: held {:.0}%, in flight {:.0}%, loose {:.0}%, unknown {:.0}%; {flights} flight phases, {switches} changes of ball holder", "Ballon : tenu {:.0}%, en vol {:.0}%, libre {:.0}%, inconnu {:.0}% ; {flights} phases de vol, {switches} changements de porteur", "Balón: retenido {:.0}%, en vuelo {:.0}%, suelto {:.0}%, desconocido {:.0}%; {flights} fases de vuelo, {switches} cambios de poseedor", g("held"), g("flight"), g("loose"), g("unknown")));
    let mut sub_lines = Vec::new();
    for f in &frames {
        for e in f["events"].as_array().into_iter().flatten().filter(|e| e["type"] == "sub") {
            let n = |k: &str| e[k].as_u64().map(|x| format!("#{x}")).unwrap_or_else(|| "?".into());
            sub_lines.push(format!("  {} {} {}: {} -> {}", fmt_clock(e["t"].as_f64().unwrap_or(0.0)), if e["kind"] == "confirmed" { trs!("Wechsel", "substitution", "changement", "cambio") } else { trs!("möglicher Wechsel", "possible substitution", "changement possible", "posible cambio") }, e["team"].as_str().unwrap_or(""), n("out"), n("in")));
        }
    }
    let mut scene_lines = Vec::new();
    for f in &frames {
        for e in f["events"].as_array().into_iter().flatten().filter(|e| e["type"] == "scene") {
            scene_lines.push(tr!("  {} {} {} {} (Sicherheit {:.2}){}", "  {} {} {} {} (confidence {:.2}){}", "  {} {} {} {} (confiance {:.2}){}", "  {} {} {} {} (confianza {:.2}){}", fmt_clock(e["t"].as_f64().unwrap_or(0.0)), e["kind"].as_str().unwrap_or(""), e["team"].as_str().unwrap_or(""), e["side"].as_str().unwrap_or(""), e["confidence"].as_f64().unwrap_or(0.0), if e["borderline"] == true { trs!(" knapp an der Linie", " close to the line", " près de la ligne", " cerca de la línea") } else { "" }));
        }
    }
    if !scene_lines.is_empty() {
        println!("{}", tr!("Situationen: {} Einträge\n{}", "Situations: {} entries\n{}", "Situations : {} entrées\n{}", "Situaciones: {} entradas\n{}", scene_lines.len(), scene_lines.join("\n")));
    }
    println!("{}", tr!("Wechsel: {} Einträge{}", "Substitutions: {} entries{}", "Changements : {} entrées{}", "Cambios: {} entradas{}", sub_lines.len(), if sub_lines.is_empty() { String::new() } else { format!("\n{}", sub_lines.join("\n")) }));
    println!("{}", trs!("\nBewertung:", "\nAssessment:", "\nÉvaluation :", "\nValoración:"));
    let ok = |c: bool, m: &str| println!("  {} {m}", if c { "ok" } else { "!" });
    ok(f55 as f64 / n as f64 > 0.6, trs!("5+5 Spieler meist vollständig", "5+5 players mostly complete", "5+5 joueurs le plus souvent au complet", "5+5 jugadores casi siempre completos"));
    ok(ids.get("home").map(|s| s.len()).unwrap_or(0) <= 8 && ids.get("away").map(|s| s.len()).unwrap_or(0) <= 8, trs!("wenig Slot-Wechsel (IDs <= 8 je Team)", "few slot changes (IDs <= 8 per team)", "peu de changements de place (identifiants <= 8 par équipe)", "pocos cambios de puesto (IDs <= 8 por equipo)"));
    ok((jumps as f64) < 0.03 * speeds.len().max(1) as f64, trs!("wenige Schritte an der Tempogrenze (< 3%)", "few steps at the speed limit (< 3%)", "peu de pas à la vitesse limite (< 3%)", "pocos pasos en el límite de velocidad (< 3%)"));
    ok(f2 as f64 / n as f64 > 0.5, trs!("Schiris meist erkannt", "referees mostly found", "arbitres le plus souvent trouvés", "árbitros casi siempre detectados"));
    ok(g("unknown") < 40.0, trs!("Ball seltener als 40% unbekannt", "ball unknown less than 40% of the time", "ballon inconnu moins de 40% du temps", "balón desconocido menos del 40% del tiempo"));
}

// ---------------------------------------------------------------- scales

fn cmd_scales(o: &Opts, input: &str) {
    let info = open_info(o, input);
    let mut model = load_model(o);
    let mut o2 = Opts { flags: o.flags.clone(), pos: o.pos.clone() };
    if o.s("tile").is_none() || o.s("tile") == Some("auto") {
        o2.flags.insert("tile".into(), "512,768,1024,1536".into());
    }
    let tiles = plan(&o2, &info);
    let target = o.f("target-px", 28.0) as f32;
    let court = o.s("court").map(|p| CourtCalib::load(p).unwrap_or_else(|e| fail(e)));
    let field = court.as_ref().map(|c| c.profile().field).unwrap_or(Field::basketball());
    let projector = court.as_ref().and_then(|c| c.projector());
    eprintln!("{}", tr!("Messe Spielerhöhe über {} Kacheln (4 Maßstäbe) …", "Measuring player height over {} tiles (4 scales) …", "Mesure de la hauteur des joueurs sur {} tuiles (4 échelles) …", "Midiendo la altura de los jugadores en {} teselas (4 escalas) …", tiles.len()));
    let mut pts: Vec<(f32, f32)> = Vec::new();
    let samples_v = sample_frames(o, input, &info);
    let n_samples = samples_v.len();
    for (i, frame) in samples_v.iter().enumerate() {
        if progress::stop_requested() {
            break;
        }
        progress::report(Some(i as f64 / n_samples.max(1) as f64), None, &tr!("Stichprobe {} von {}", "sample {} of {}", "échantillon {} sur {}", "muestra {} de {}", i + 1, n_samples));
        let dets = model.detect(frame, &tiles).unwrap_or_else(|e| fail(e));
        for d in dets.iter().filter(|d| d.class == Class::Player && d.conf >= 0.6) {
            let (u, v) = d.foot();
            if let Some(p) = &projector {
                use reco_minimap::geom::Projector;
                if !p.to_court(u, v).map(|c| field.contains(c, 0.5)).unwrap_or(false) {
                    continue;
                }
            }
            pts.push((v * frame.h as f32, d.h * frame.h as f32));
        }
        eprint!("{}", tr!("\r  Stichprobe {}…  {} Messpunkte", "\r  sample {}…  {} measurements", "\r  échantillon {}…  {} mesures", "\r  muestra {}…  {} mediciones", i + 1, pts.len()));
    }
    eprintln!();
    if pts.len() < 20 {
        fail::<()>(tr!("nur {} Messpunkte – mehr --samples oder --court weglassen", "only {} measurements – use more --samples or leave out --court", "seulement {} mesures – augmenter --samples ou retirer --court", "solo {} mediciones – usa más --samples o quita --court", pts.len()));
    }
    // y range: court corners if known, else detection extents (3rd..99th percentile)
    let (mut y_min, mut y_max) = if let Some(c) = &court {
        let (lo, hi) = c.points.iter().fold((f32::MAX, f32::MIN), |a, p| (a.0.min(p.pano.y), a.1.max(p.pano.y)));
        (lo * info.h as f32, hi * info.h as f32)
    } else {
        let mut ys: Vec<f32> = pts.iter().map(|p| p.0).collect();
        ys.sort_by(|a, b| a.partial_cmp(b).unwrap());
        (ys[ys.len() * 3 / 100], ys[(ys.len() * 99 / 100).min(ys.len() - 1)])
    };
    y_min = (y_min - 0.02 * info.h as f32).max(0.0);
    y_max = (y_max + 0.02 * info.h as f32).min(info.h as f32);
    let sc = Scales::fit(&pts, y_min, y_max, target).unwrap_or_else(|| fail(trs!("Anpassung fehlgeschlagen", "the fit failed", "l'ajustement a échoué", "el ajuste ha fallado")));
    println!("{}", tr!("\nSpielerhöhe im Panorama h(y) = {:.1} + {:.4}*y   ({} Messpunkte)", "\nPlayer height in the panorama h(y) = {:.1} + {:.4}*y   ({} measurements)", "\nHauteur des joueurs dans le panorama h(y) = {:.1} + {:.4}*y   ({} mesures)", "\nAltura de jugador en el panorama h(y) = {:.1} + {:.4}*y   ({} mediciones)", sc.a, sc.b, sc.n));
    println!("{}", tr!("Feld-Bereich y = {:.0} … {:.0} px; Ziel: Spieler {:.0} px hoch im Modelleingang", "Field rows y = {:.0} … {:.0} px; target: players {:.0} px tall in the model input", "Lignes du terrain y = {:.0} … {:.0} px ; cible : joueurs de {:.0} px de haut à l'entrée du modèle", "Filas del campo y = {:.0} … {:.0} px; objetivo: jugadores de {:.0} px de alto en la entrada del modelo", sc.y_min, sc.y_max, sc.target_px));
    for k in 0..=4 {
        let y = sc.y_min + (sc.y_max - sc.y_min) * k as f32 / 4.0;
        println!("{}", tr!("  y={y:>5.0}: Spieler ~{:>3.0} px -> Kachel {:>4.0} px", "  y={y:>5.0}: players ~{:>3.0} px -> tile {:>4.0} px", "  y={y:>5.0} : joueurs ~{:>3.0} px -> tuile {:>4.0} px", "  y={y:>5.0}: jugadores ~{:>3.0} px -> tesela {:>4.0} px", sc.height_at(y), sc.tile_at(y)));
    }
    let auto = plan_auto(&sc, info.w, info.h, o.f("overlap", 0.25) as f32);
    println!("{}", tr!("\n--tile auto = {} Kacheln pro Bild (statt {} im Raster).", "\n--tile auto = {} tiles per frame (instead of {} in the grid).", "\n--tile auto = {} tuiles par image (au lieu de {} en grille).", "\n--tile auto = {} teselas por imagen (en lugar de {} en la cuadrícula).", auto.len(), tiles.len()));
    let out = o.s("out").unwrap_or("scales.json");
    std::fs::write(out, serde_json::to_string_pretty(&sc.to_json()).unwrap()).unwrap_or_else(|e| fail(e));
    println!("{}", tr!("gespeichert: {out}  ->  danach z.B. `selfcheck … --tile auto`", "saved: {out}  ->  next e.g. `selfcheck … --tile auto`", "enregistré : {out}  ->  ensuite p. ex. `selfcheck … --tile auto`", "guardado: {out}  ->  después p. ej. `selfcheck … --tile auto`"));
}

// ---------------------------------------------------------------- colors

fn sample_frames(o: &Opts, input: &str, info: &VideoInfo) -> Vec<Frame> {
    let n = o.u("samples", 20).max(1);
    let start = t_start(o);
    let span = t_duration(o).or(info.duration.map(|d| d - start - 1.0)).unwrap_or(60.0).max(1.0);
    (0..n).filter_map(|s| video::grab(input, info, start + span * (s as f64 + 0.5) / n as f64).ok()).collect()
}

fn cmd_colors(o: &Opts, input: &str) {
    let info = open_info(o, input);
    let mut model = load_model(o);
    let tiles = plan(o, &info);
    let court_loaded = o.s("court").map(|p| load_court(p));
    let field = court_loaded.as_ref().map(|c| c.1.field).unwrap_or(Field::basketball());
    let projector = court_loaded.as_ref().map(|c| c.0.projector().unwrap_or_else(|| fail(trs!("court.json: Homographie nicht lösbar", "court.json: the homography cannot be solved", "court.json : l'homographie ne peut pas être résolue", "court.json: no se puede resolver la homografía"))));
    if projector.is_none() {
        eprintln!("{}", trs!("Hinweis: ohne --court werden auch Zuschauer/Bank mitgezählt. Besser erst `calibrate` und dann --court court.json.", "Note: without --court, spectators and the bench are counted too. Better run `calibrate` first and then pass --court court.json.", "Remarque : sans --court, les spectateurs et le banc sont aussi comptés. Mieux vaut lancer `calibrate` puis passer --court court.json.", "Nota: sin --court también se cuentan espectadores y banquillo. Mejor ejecuta antes `calibrate` y pasa --court court.json."));
    }
    let mut samples: Vec<[u8; 3]> = Vec::new();
    let mut located: Vec<reco_minimap::tools::colors::PlayerSample> = Vec::new();
    let samples_v = sample_frames(o, input, &info);
    let n_samples = samples_v.len();
    for (i, frame) in samples_v.iter().enumerate() {
        if progress::stop_requested() {
            break;
        }
        progress::report(Some(i as f64 / n_samples.max(1) as f64), None, &tr!("Stichprobe {} von {}", "sample {} of {}", "échantillon {} sur {}", "muestra {} de {}", i + 1, n_samples));
        let dets = model.detect(frame, &tiles).unwrap_or_else(|e| fail(e));
        for d in dets.iter().filter(|d| d.class == Class::Player) {
            let mut at = None;
            if let Some(p) = &projector {
                use reco_minimap::geom::Projector;
                let (u, v) = d.foot();
                match p.to_court(u, v) {
                    Some(c) if field.contains(c, 0.3) => at = Some(c),
                    _ => continue,
                }
            }
            if let Some(c) = frame.torso_color_in(d, torso_band(o)) {
                samples.push(c);
                if let Some(pos) = at {
                    located.push(reco_minimap::tools::colors::PlayerSample { frame: i, pos, rgb: c });
                }
            }
        }
        eprint!("{}", tr!("\r  Stichprobe {}…  {} Farbproben", "\r  sample {}…  {} colour samples", "\r  échantillon {}…  {} échantillons de couleur", "\r  muestra {}…  {} muestras de color", i + 1, samples.len()));
    }
    eprintln!();
    use std::io::IsTerminal;
    let tty = std::io::stdout().is_terminal();
    let swatch = |c: [u8; 3]| if tty { format!("\x1b[48;2;{};{};{}m      \x1b[0m  ", c[0], c[1], c[2]) } else { String::new() };
    if samples.len() < 6 {
        fail::<()>(trs!("zu wenige Farbproben – andere --samples/--roi oder --thr-player senken", "too few colour samples – change --samples/--roi or lower --thr-player", "trop peu d'échantillons de couleur – changer --samples/--roi ou baisser --thr-player", "muy pocas muestras de color – cambia --samples/--roi o baja --thr-player"));
    }
    let clusters = kmeans(&samples, 3);
    println!("{}", tr!("\nHäufigste Farbgruppen (Anteil an {} Proben):", "\nMost frequent colour groups (share of {} samples):", "\nGroupes de couleur les plus fréquents (part de {} échantillons) :", "\nGrupos de color más frecuentes (parte de {} muestras):", samples.len()));
    for (i, c) in clusters.iter().enumerate() {
        println!("  {}  {}{}   {:.0}%", i + 1, swatch(c.rgb), hex(c.rgb), 100.0 * c.count as f32 / samples.len() as f32);
    }
    let (ca, cb, dist) = pick_teams(&samples).unwrap_or_else(|| fail(trs!("zu wenige Farbproben für zwei Teams", "too few colour samples for two teams", "trop peu d'échantillons de couleur pour deux équipes", "muy pocas muestras de color para dos equipos")));
    println!("{}", trs!("\nZwei Teams (Zweiteilung, gleiche Farbe bei unterschiedlichem Licht bleibt ein Team):", "\nTwo teams (split in two; the same colour in different light stays one team):", "\nDeux équipes (partage en deux ; une même couleur sous des éclairages différents reste une équipe) :", "\nDos equipos (división en dos; el mismo color con distinta luz sigue siendo un equipo):"));
    println!("{}", tr!("  A: {}{}  ({} Proben)    B: {}{}  ({} Proben)    Abstand {:.0}", "  A: {}{}  ({} samples)    B: {}{}  ({} samples)    distance {:.0}", "  A : {}{}  ({} échantillons)    B : {}{}  ({} échantillons)    distance {:.0}", "  A: {}{}  ({} muestras)    B: {}{}  ({} muestras)    distancia {:.0}", swatch(ca.rgb), hex(ca.rgb), ca.count, swatch(cb.rgb), hex(cb.rgb), cb.count, dist));
    if dist < 10.0 {
        fail::<()>(tr!("die zwei Teams sind farblich praktisch nicht unterscheidbar (Abstand {dist:.0}); in der Oberfläche die Farben von Hand setzen", "the two teams can hardly be told apart by colour (distance {dist:.0}); set the colours by hand in the interface", "les deux équipes sont presque impossibles à distinguer par la couleur (distance {dist:.0}) ; régler les couleurs à la main dans l'interface", "los dos equipos apenas se distinguen por el color (distancia {dist:.0}); ajusta los colores a mano en la interfaz"));
    }
    if dist < 22.0 {
        println!("{}", tr!("  ! Die Farben sind sich ähnlich (Abstand {dist:.0}) – bitte prüfen und bei Bedarf von Hand anpassen.", "  ! The colours are similar (distance {dist:.0}) – please check and adjust by hand if needed.", "  ! Les couleurs sont proches (distance {dist:.0}) – à vérifier et à ajuster à la main si besoin.", "  ! Los colores se parecen (distancia {dist:.0}) – revísalos y ajústalos a mano si hace falta."));
    }
    let (a, b) = (ca.rgb, cb.rgb);
    let (home, away) = match o.s("home-hint").and_then(parse_hex) {
        Some(h) => if lab_dist(a, h) <= lab_dist(b, h) { (a, b) } else { (b, a) },
        None => (a, b),
    };
    let out = o.s("out").unwrap_or("teams.json");
    let mut v = serde_json::json!({"home": hex(home), "away": hex(away)});
    let keeper_sport = court_loaded.as_ref().map(|c| reco_minimap::sport::has_keepers(&c.1.id)).unwrap_or(false);
    if keeper_sport && !o.has("no-gk") {
        let pick = reco_minimap::tools::colors::pick_keepers(&located, home, away, &field);
        if pick.home.is_none() && pick.away.is_none() {
            println!("{}", trs!("\nTorwarttrikots: keine abweichende Farbe im Torraum gefunden (Torleute tragen vermutlich Teamfarbe, oder zu wenige Proben – mehr --samples). Von Hand setzen: --home-gk / --away-gk oder in der Oberfläche.", "\nGoalkeeper shirts: no deviating colour found in the goal areas (keepers probably wear the team colour, or too few samples – raise --samples). Set by hand: --home-gk / --away-gk or in the interface.", "\nMaillots de gardien : aucune couleur différente trouvée dans les surfaces (les gardiens portent sans doute la couleur de l'équipe, ou trop peu d'échantillons – augmenter --samples). À régler à la main : --home-gk / --away-gk ou dans l'interface.", "\nCamisetas de portero: no se encontró ningún color distinto en las áreas (probablemente llevan el color del equipo, o hay pocas muestras – sube --samples). A mano: --home-gk / --away-gk o en la interfaz."));
        } else {
            if let Some(c) = &pick.home {
                v["home_gk"] = serde_json::json!(hex(c.rgb));
                println!("{}", tr!("\nTorwart Heim: {}{}", "\nGoalkeeper home: {}{}", "\nGardien domicile : {}{}", "\nPortero local: {}{}", swatch(c.rgb), hex(c.rgb)));
            }
            if let Some(c) = &pick.away {
                v["away_gk"] = serde_json::json!(hex(c.rgb));
                println!("{}", tr!("Torwart Gast: {}{}", "Goalkeeper away: {}{}", "Gardien visiteurs : {}{}", "Portero visitante: {}{}", swatch(c.rgb), hex(c.rgb)));
            }
            if !pick.confident {
                println!("{}", trs!("  ! Welcher Torwart zu welchem Team gehört, ist unsicher – bitte prüfen und bei Bedarf tauschen (Oberfläche: Torwartfarben tauschen, Kommandozeile: --gk-swap beim Start).", "  ! Which keeper belongs to which team is uncertain – please check and swap if needed (interface: swap goalkeeper colours; command line: --gk-swap when starting).", "  ! L'attribution des gardiens aux équipes est incertaine – vérifier et échanger si besoin (interface : échanger les couleurs des gardiens ; ligne de commande : --gk-swap au lancement).", "  ! No es seguro qué portero es de qué equipo – revísalo y cámbialo si hace falta (interfaz: intercambiar colores de porteros; línea de comandos: --gk-swap al iniciar)."));
            }
        }
    }
    std::fs::write(out, serde_json::to_string_pretty(&v).unwrap()).unwrap_or_else(|e| fail(e));
    println!("{}", tr!("\nHeim {}  /  Gast {}  -> {out}", "\nHome {}  /  away {}  -> {out}", "\nDomicile {}  /  visiteurs {}  -> {out}", "\nLocal {}  /  visitante {}  -> {out}", hex(home), hex(away)));
    if o.s("home-hint").is_none() {
        println!("{}", tr!("(Heim/Gast sind nach Häufigkeit zugeordnet. Mit --home-hint #rrggbb festlegen, welche Farbe 'Heim' ist, oder in {out} tauschen.)", "(Home/away are assigned by frequency. Use --home-hint #rrggbb to say which colour is 'home', or swap them in {out}.)", "(Domicile/visiteurs sont attribués selon la fréquence. Utiliser --home-hint #rrggbb pour indiquer la couleur « domicile », ou les échanger dans {out}.)", "(Local/visitante se asignan por frecuencia. Usa --home-hint #rrggbb para indicar qué color es 'local', o intercámbialos en {out}.)"));
    }
}

// ---------------------------------------------------------------- numbers + events

struct Numbers {
    reader: NumberReader,
    bars: Bars,
    min_h: f32,
    max_reads: usize,
    last_reads: HashMap<(u32,u32),f64>,
    tries: usize,
    accepted: usize,
    /// Heights (px in the OCR source) of the players seen, to judge whether the source is big enough.
    heights: Vec<f32>,
}

/// The "11", which the recognition model does not see (`ocr::two_bars`), for teams that have one.
#[derive(Default)]
struct Bars {
    home: bool,
    away: bool,
    /// When a slot was last found (or tried, live).
    last: HashMap<(u32, u32), f64>,
}

impl Bars {
    fn new(c: &Config) -> Self {
        Bars { home: c.roster_home.contains(&11), away: c.roster_away.contains(&11), last: HashMap::new() }
    }

    /// Slots that show an "11" now. The same picture is not reported again for half a second;
    /// `sparing`: not looked at again either (live).
    fn look(&mut self, mm: &Minimap, src: &Frame, t: f64, sparing: bool) -> Vec<(u32, u32, f32)> {
        if !self.home && !self.away {
            return Vec::new();
        }
        self.last.retain(|_, at| t >= *at && t - *at < 0.5);
        let mut found = Vec::new();
        for tr in mm.tracker().tracks().iter().filter(|x| !x.referee && x.state == reco_minimap::tracker::TrackState::Visible && (x.last_seen - t).abs() < 1e-6) {
            let has = match tr.team { Team::Home => self.home, Team::Away => self.away, Team::Unknown => true };
            let Some(bb) = tr.bbox.filter(|_| has && !self.last.contains_key(&(tr.id, tr.segment))) else { continue };
            let (x0, y0, x1, y1) = ocr::torso_rect(src, &bb);
            let (w, h, rgb) = src.crop_rgb(x0, y0, x1, y1);
            let crop = ocr::Crop { w, h, rgb };
            let hit = ocr::two_bars(&crop).is_some();
            if hit || sparing {
                self.last.insert((tr.id, tr.segment), t);
            }
            if hit {
                found.push((tr.id, tr.segment, ocr::crop_quality(&crop)));
            }
        }
        found
    }
}

/// `--numbers`: load the OCR model and the roster options into the config. Returns the reader if enabled.
fn numbers_setup(o: &Opts, mcfg: &mut Config) -> Option<Numbers> {
    mcfg.roster_home = o.s("roster-home").map(parse_roster).unwrap_or_default();
    mcfg.roster_away = o.s("roster-away").map(parse_roster).unwrap_or_default();
    // goalkeepers are marked in the roster: "1g, 4, 5, 12tw"
    mcfg.keepers_home = o.s("roster-home").map(reco_minimap::jersey::parse_roster_keepers).unwrap_or_default();
    mcfg.keepers_away = o.s("roster-away").map(reco_minimap::jersey::parse_roster_keepers).unwrap_or_default();
    if !o.has("numbers") {
        return None;
    }
    let path = o.s("ocr-model").map(std::path::PathBuf::from).unwrap_or_else(ocr::default_model_path);
    let reader = NumberReader::load(&path).unwrap_or_else(|e| fail(e));
    eprintln!("{}", tr!("Trikotnummern: an (Kader Heim {:?}, Gast {:?}; leer = freie Erkennung)", "Jersey numbers: on (roster home {:?}, away {:?}; empty = free reading)", "Numéros de maillot : activés (effectif domicile {:?}, visiteurs {:?} ; vide = lecture libre)", "Dorsales: activados (plantilla local {:?}, visitante {:?}; vacío = lectura libre)", mcfg.roster_home, mcfg.roster_away));
    Some(Numbers { reader, bars: Bars::new(mcfg), min_h: o.f("ocr-min-h", 45.0) as f32, max_reads: o.u("ocr-max", 4), last_reads: HashMap::new(), tries: 0, accepted: 0, heights: Vec::new() })
}

/// Try to read numbers of the players seen in this frame. `src` is the frame to crop from (a higher-resolution
/// version of the panorama if available; bbox coordinates are normalized, so resolution does not matter).
/// `prio`: tracklets read first and as often as possible (e.g. the candidates of a score).
fn read_numbers(nm: &mut Numbers, mm: &mut Minimap, src: &Frame, t: f64, prio: &[(u32, u32)]) -> Vec<serde_json::Value> {
    // an "11" is found without the model: one reading per slot and frame, so it is not read again
    let mut records=Vec::new();
    for (id,segment,quality) in nm.bars.look(mm,src,t,false) {
        let reading=ocr::eleven();
        if let Some(tr)=mm.tracker().tracks().iter().find(|tr|tr.id==id && tr.segment==segment) {
            records.push(reco_minimap::tools::cache::record(tr,&reading,quality));
        }
        nm.last_reads.insert((id,segment),t);
        nm.tries+=1;
        if mm.add_number_probs(id,&reading.probs,reading.steps).is_some() {nm.accepted+=1;}
    }
    let elevens=records.len();
    let mut cands=Vec::new();
    nm.last_reads.retain(|_,at|t>=*at && t-*at<30.0);
    for tr in mm.tracker().tracks().iter().filter(|x|!x.referee && x.state==reco_minimap::tracker::TrackState::Visible && (x.last_seen-t).abs()<1e-6) {
        let Some(bb)=tr.bbox else {continue};
        let height=bb.h*src.h as f32;
        if nm.heights.len()<5000 {nm.heights.push(height);}
        if height<nm.min_h {continue;}
        if records[..elevens].iter().any(|r|r["id"]==tr.id && r["segment"]==tr.segment) {continue;}
        let first=prio.contains(&(tr.id,tr.segment));
        let interval=if first {0.0} else if tr.confirmed.is_some_and(|n|tr.jersey.score_of(n)>=8.0) {2.0} else if tr.confirmed.is_some() {0.8} else {0.25};
        if nm.last_reads.get(&(tr.id,tr.segment)).is_some_and(|at|t-*at<interval) {continue;}
        let (x0,y0,x1,y1)=ocr::torso_rect(src,&bb);
        let (w,h,rgb)=src.crop_rgb(x0,y0,x1,y1);
        let crop=ocr::Crop{w,h,rgb};
        let quality=ocr::crop_quality(&crop);
        if quality>0.0 {cands.push((tr.id,tr.segment,tr.confirmed.is_some() && !first,quality,crop));}
    }
    cands.sort_by(|a,b|(!prio.contains(&(a.0,a.1))).cmp(&!prio.contains(&(b.0,b.1))).then(a.2.cmp(&b.2)).then(b.3.total_cmp(&a.3)).then(a.0.cmp(&b.0)));
    for (id,segment,_,quality,crop) in cands.into_iter().take(nm.max_reads) {
        nm.last_reads.insert((id,segment),t);
        nm.tries+=1;
        // several windows of the torso, the most certain reading wins (see `ocr::read_best`)
        if let Ok(reading)=ocr::read_best(&mut nm.reader,&crop,true) {
            if let Some(tr)=mm.tracker().tracks().iter().find(|tr|tr.id==id && tr.segment==segment) {
                records.push(reco_minimap::tools::cache::record(tr,&reading,quality));
            }
            if mm.add_number_probs(id,&reading.probs,reading.steps).is_some() {nm.accepted+=1;}
        }
    }
    records
}

/// One log line per live score report.
fn log_scores(ev: &[reco_minimap::live_score::ScoreEvent]) {
    for e in ev {
        let team = team_name(e.team);
        let who = e.number.map(|n| format!("#{n}")).unwrap_or_else(|| trs!("?", "?", "?", "?").to_string());
        if e.retracted {
            eprintln!("\n  {}", tr!("{} zurückgenommen: {} {:+}", "{} taken back: {} {:+}", "{} retiré : {} {:+}", "{} retirado: {} {:+}", fmt_clock(e.t), team, e.points));
        } else if e.update {
            eprintln!("\n  {}", tr!("{} {} {:+}: Spieler {}", "{} {} {:+}: player {}", "{} {} {:+} : joueur {}", "{} {} {:+}: jugador {}", fmt_clock(e.t), team, e.points, who));
        } else {
            eprintln!("\n  {}", tr!("{} {} {:+} ({}:{}), Spieler {} ({:.0} %)", "{} {} {:+} ({}:{}), player {} ({:.0} %)", "{} {} {:+} ({}:{}), joueur {} ({:.0} %)", "{} {} {:+} ({}:{}), jugador {} ({:.0} %)", fmt_clock(e.t), team, e.points, e.from, e.to, who, e.confidence * 100.0));
        }
    }
}

fn scene_json(e: &SceneEvent) -> serde_json::Value {
    serde_json::json!({"type": "scene", "kind": e.kind.key(), "team": match e.team { Some(Team::Home) => "home", Some(Team::Away) => "away", _ => "none" },
        "side": e.side.map(|c| c.to_string()), "x": (e.pos.x * 100.0).round() / 100.0, "y": (e.pos.y * 100.0).round() / 100.0,
        "confidence": (e.confidence * 100.0).round() / 100.0, "borderline": e.borderline, "actor": e.actor, "t": (e.t * 1000.0).round() / 1000.0,
        "started_at":e.started_at,"evidence":e.evidence,"phase":if e.kind==SceneKind::FreeThrow && e.evidence.contains(&"ball_release_towards_basket") {"attempt"} else if matches!(e.kind,SceneKind::ShotTwo|SceneKind::ShotThree) {"attempt"} else {"formation"},
        "related_substitutions":e.related_substitutions.iter().map(|sub|serde_json::json!({"t":sub.t,"slot":sub.slot,"team":match sub.team {Team::Home=>"home",Team::Away=>"away",Team::Unknown=>"unknown"},"status":match sub.kind {reco_minimap::SubKind::Possible=>"possible",reco_minimap::SubKind::Confirmed=>"confirmed"},"out_number":sub.out_number,"in_number":sub.in_number})).collect::<Vec<_>>()})
}

fn scene_name(kind: SceneKind, sport: &str) -> &'static str {
    match (kind, sport) {
        (SceneKind::TipOff, _) => trs!("Sprungball/Startball", "tip-off", "entre-deux", "salto inicial"),
        (SceneKind::Kickoff, "handball") => trs!("Anwurf", "throw-off", "engagement", "saque de centro"),
        (SceneKind::Kickoff, "hockey") => trs!("Anspiel (Mitte)", "centre pass", "engagement", "saque central"),
        (SceneKind::Kickoff, "lacrosse") => trs!("Face-off", "face-off", "mise au jeu (face-off)", "saque neutral (face-off)"),
        (SceneKind::Kickoff, _) => trs!("Anstoß", "kick-off", "coup d'envoi", "saque inicial"),
        (SceneKind::FreeThrow, _) => trs!("Freiwurf", "free throw", "lancer franc", "tiro libre"),
        (SceneKind::ThrowIn, "basketball") => trs!("Einwurf (Inbound)", "throw-in (inbound)", "remise en jeu", "saque de banda"),
        (SceneKind::ThrowIn, "futsal") => trs!("Einkick", "kick-in", "rentrée au pied", "saque de banda con el pie"),
        (SceneKind::ThrowIn, _) => trs!("Einwurf", "throw-in", "touche", "saque de banda"),
        (SceneKind::Corner, _) => trs!("Ecke", "corner", "corner", "córner"),
        (SceneKind::Penalty, "hockey") => trs!("Siebenmeter", "penalty stroke", "penalty stroke", "penalti"),
        (SceneKind::Penalty, _) => trs!("Elfmeter/Strafstoß", "penalty", "penalty", "penalti"),
        (SceneKind::SevenMeter, _) => trs!("7-Meter", "7 m throw", "jet de 7 m", "lanzamiento de 7 m"),
        (SceneKind::ShotTwo, _) => trs!("Wurfversuch 2 Punkte", "2-point attempt", "tir à 2 points", "tiro de 2 puntos"),
        (SceneKind::ShotThree, _) => trs!("Wurfversuch 3 Punkte", "3-point attempt", "tir à 3 points", "tiro de 3 puntos"),
    }
}

fn log_scenes(sc: &[SceneEvent], sport: &str) {
    for e in sc {
        let side = match e.side { Some('l') => trs!(" links", " left", " à gauche", " izquierda"), Some('r') => trs!(" rechts", " right", " à droite", " derecha"), _ => "" };
        let team = match e.team { Some(t) => format!(" ({})", team_name(t)), None => String::new() };
        eprintln!("{}", tr!("\n  SITUATION {}{}{} bei {}  (Sicherheit {:.2}{})", "\n  SITUATION {}{}{} at {}  (confidence {:.2}{})", "\n  SITUATION {}{}{} à {}  (confiance {:.2}{})", "\n  SITUACIÓN {}{}{} en {}  (confianza {:.2}{})", scene_label(e, sport), side, team, fmt_clock(e.t), e.confidence, if e.borderline { trs!(", knapp an der Linie", ", close to the line", ", près de la ligne", ", cerca de la línea") } else { "" }));
    }
}

fn scene_label(e:&SceneEvent,sport:&str)-> &'static str {
    if e.kind==SceneKind::FreeThrow {
        if e.evidence.contains(&"ball_release_towards_basket") { trs!("Freiwurfversuch", "free-throw attempt", "tentative de lancer franc", "intento de tiro libre") } else { trs!("Freiwurfaufstellung", "free-throw line-up", "alignement de lancer franc", "formación de tiro libre") }
    } else {scene_name(e.kind,sport)}
}

fn fmt_clock(t: f64) -> String {
    let s = t.max(0.0).round() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

fn team_name(t: Team) -> &'static str {
    match t { Team::Home => trs!("Heim", "home", "domicile", "local"), Team::Away => trs!("Gast", "away", "visiteurs", "visitante"), Team::Unknown => "?" }
}

fn log_events(events: &[reco_minimap::SubEvent]) {
    let num = |n: Option<u8>| n.map(|x| format!("#{x}")).unwrap_or_else(|| "?".into());
    for e in events {
        match e.kind {
            reco_minimap::SubKind::Confirmed => eprintln!("{}", tr!("\n  WECHSEL {} bei {}: {} -> {} (Platz {})", "\n  SUBSTITUTION {} at {}: {} -> {} (slot {})", "\n  CHANGEMENT {} à {} : {} -> {} (place {})", "\n  CAMBIO {} en {}: {} -> {} (puesto {})", team_name(e.team), fmt_clock(e.t), num(e.out_number), num(e.in_number), e.slot)),
            reco_minimap::SubKind::Possible => eprintln!("{}", tr!("\n  möglicher Wechsel {} bei {}: {} verlässt das Feld, jemand kommt am Rand (Platz {})", "\n  possible substitution {} at {}: {} leaves the field, someone enters at the sideline (slot {})", "\n  changement possible {} à {} : {} quitte le terrain, quelqu'un entre par la touche (place {})", "\n  posible cambio {} en {}: {} sale del campo, alguien entra por la banda (puesto {})", team_name(e.team), fmt_clock(e.t), num(e.out_number), e.slot)),
        }
    }
}

fn numbers_summary(nm: &Numbers, mm: &Minimap) {
    let tr = mm.tracker().tracks();
    let known = |team: Team| tr.iter().filter(|x| !x.referee && x.team == team && x.confirmed.is_some()).count();
    let list = |team: Team| tr.iter().filter(|x| !x.referee && x.team == team).map(|x| x.confirmed.map(|n| format!("#{n}")).unwrap_or_else(|| "?".into())).collect::<Vec<_>>().join(" ");
    eprintln!("{}", tr!("Trikotnummern: {} Leseversuche, {} angenommen; bestätigt Heim {} / Gast {} ({} | {})", "Jersey numbers: {} reading attempts, {} accepted; confirmed home {} / away {} ({} | {})", "Numéros de maillot : {} tentatives de lecture, {} acceptées ; confirmés domicile {} / visiteurs {} ({} | {})", "Dorsales: {} intentos de lectura, {} aceptados; confirmados local {} / visitante {} ({} | {})", nm.tries, nm.accepted, known(Team::Home), known(Team::Away), list(Team::Home), list(Team::Away)));
    let mut hs = nm.heights.clone();
    if let Some(med) = median(&mut hs) {
        let q75 = { hs.sort_by(|a, b| a.partial_cmp(b).unwrap()); hs[(hs.len() * 3 / 4).min(hs.len() - 1)] };
        eprintln!("{}", tr!("Spielerhöhe in der Nummern-Quelle: Median {med:.0} px, obere 25 % ab {q75:.0} px -> Ziffern etwa {:.0} px bzw. {:.0} px hoch (lesbar ab ca. 10 px)", "Player height in the number source: median {med:.0} px, top 25 % from {q75:.0} px -> digits about {:.0} px and {:.0} px tall (readable from about 10 px)", "Hauteur des joueurs dans la source des numéros : médiane {med:.0} px, les 25 % les plus grands à partir de {q75:.0} px -> chiffres d'environ {:.0} px et {:.0} px de haut (lisibles à partir d'environ 10 px)", "Altura de jugador en la fuente de dorsales: mediana {med:.0} px, 25 % superior desde {q75:.0} px -> cifras de unos {:.0} px y {:.0} px de alto (legibles desde unos 10 px)", med * 0.12, q75 * 0.12));
        if q75 * 0.12 < 9.0 {
            eprintln!("{}", trs!("  ! Auch die nahen Spieler sind für Nummern zu klein: ein höher aufgelöstes Panorama mit --hires verwenden (Spieler ab ca. 80 px Höhe).", "  ! Even the near players are too small for numbers: use a higher-resolution panorama with --hires (players of about 80 px or more).", "  ! Même les joueurs proches sont trop petits pour les numéros : utiliser un panorama de plus haute résolution avec --hires (joueurs d'environ 80 px ou plus).", "  ! Incluso los jugadores cercanos son demasiado pequeños para los dorsales: usa un panorama de mayor resolución con --hires (jugadores de unos 80 px o más)."));
        } else if med * 0.12 < 9.0 {
            eprintln!("{}", trs!("  ! Nur die nahen Spieler sind groß genug; Nummern der entfernten Spieler kommen nur, wenn sie nah an der Kamera vorbeilaufen (oder mit --hires).", "  ! Only the near players are large enough; numbers of far players only come when they pass close to the camera (or with --hires).", "  ! Seuls les joueurs proches sont assez grands ; les numéros des joueurs éloignés n'apparaissent que lorsqu'ils passent près de la caméra (ou avec --hires).", "  ! Solo los jugadores cercanos son lo bastante grandes; los dorsales de los lejanos solo salen cuando pasan cerca de la cámara (o con --hires)."));
        }
    }
    let ev = mm.events_log();
    eprintln!("{}", tr!("Wechsel: {} bestätigt, {} möglich", "Substitutions: {} confirmed, {} possible", "Changements : {} confirmés, {} possibles", "Cambios: {} confirmados, {} posibles", ev.iter().filter(|e| e.kind == reco_minimap::SubKind::Confirmed).count(), ev.iter().filter(|e| e.kind == reco_minimap::SubKind::Possible).count()));
}

// ---------------------------------------------------------------- live

struct Latest {
    slot: std::sync::Mutex<Option<(Instant, Frame, Option<reco_feed::Batch>)>>,
    cv: std::sync::Condvar,
    eof: std::sync::atomic::AtomicBool,
    dropped: std::sync::atomic::AtomicU64,
}

fn cmd_live(o: &Opts, input: &str) {
    use reco_minimap::tools::async_ocr::{BackgroundOcr, Identity, Job};
    use std::sync::atomic::Ordering;
    use std::sync::Arc;
    // Secondary analytics only: reco camera owns stitching, framing and encoding.
    let feed = o.has("reco-feed");
    let shared = feed || o.has("jetson-shared");
    let analysis_hz = o.f("analysis-fps", 8.0);
    let board_hz = o.f("board-fps", if shared { 4.0 } else { 2.0 });
    if shared && (!(1.0..=60.0).contains(&analysis_hz) || !(1.0..=analysis_hz).contains(&board_hz)) {
        fail::<()>("--jetson-shared: 1 <= --board-fps <= --analysis-fps <= 60");
    }
    let mut last_analysis: Option<Instant> = None;
    let mut next_board = f64::NEG_INFINITY;
    let mut load_ratio = 0.0f64;
    let mut limited = false;
    let info = if feed { VideoInfo{w:320,h:128,fps:analysis_hz,duration:None} } else {open_info(o, input)};
    if info.w == 0 {
        fail::<()>(trs!("--size WxH angeben, z.B. --size 1920x1080 (Live-Quellen werden nicht vorab geprüft)", "pass --size WxH, e.g. --size 1920x1080 (live sources are not probed beforehand)", "indiquer --size LxH, p. ex. --size 1920x1080 (les sources en direct ne sont pas analysées au préalable)", "indica --size AnxAl, p. ej. --size 1920x1080 (las fuentes en directo no se analizan antes)"));
    }
    let mut model = (!feed).then(|| load_model(o));
    if let Some(m) = &mut model { m.cfg.thr_player = thr_players(o).0; }
    let tiles = if feed {Vec::new()} else {plan(o,&info)};
    let (cal, profile) = load_court(o.s("court").unwrap_or_else(|| fail(trs!("--court court.json fehlt", "--court court.json is missing", "--court court.json manquant", "falta --court court.json"))));
    let projector = cal.projector().unwrap_or_else(|| fail(trs!("court.json: Homographie nicht lösbar", "court.json: the homography cannot be solved", "court.json : l'homographie ne peut pas être résolue", "court.json: no se puede resolver la homografía")));
    let projector = reco_feed::Dual(projector, feed.then(|| {
        let (right, sport) = load_court(o.s("court-right").unwrap_or_else(||fail("--court-right required")));
        if sport.id != profile.id { fail::<()>("camera sports differ"); }
        right.projector().unwrap_or_else(||fail("invalid right calibration"))
    }));
    let teams = read_teams(o);
    let (home, away) = (teams.home, teams.away);
    // shirt colours the torso sample may snap to (teams, and the referees' if given)
    let shirts: Vec<[u8; 3]> = teams.shirts(o.s("ref-color").and_then(parse_hex), reco_minimap::sport::has_keepers(&profile.id));
    let torso = torso_band(o);
    let shirt_match = o.has("shirt-match");
    let mut mcfg = game_config(o, &profile, home, away);
    mcfg.referee_rgb = o.s("ref-color").and_then(parse_hex);
    teams.apply(&mut mcfg);
    mcfg.tracker.spawn_conf = { let (low, high) = thr_players(o); if low < high { high } else { 0.0 } };
    let mut bars = Bars::default();
    let mut numbers = numbers_setup(o, &mut mcfg).map(|mut nm| { bars = std::mem::take(&mut nm.bars); nm }).map(|nm| BackgroundOcr::new(nm.reader,nm.min_h,nm.max_reads));
    // `--scoreboard`: the hall scoreboard; with basketball also who scored. A file or a network stream
    // gets its own small ffmpeg stream of the board region (as `run`): every frame of the board, not only
    // the few analysed ones. A camera can be opened once only, there the analysed frames are read.
    let board_cfg = o.s("scoreboard").map(|p| reco_minimap::tools::scoreboard::load(p).unwrap_or_else(|e| fail(e)));
    let mut shot_reader = board_cfg.as_ref().filter(|_|feed)
        .and_then(|cfg|cfg.shot_clock.clone().map(|shot| reco_feed::Shot::new(shot,cfg.frame)));
    let own_stream = !shared && !o.has("board-in-frames") && (std::path::Path::new(input).is_file() || ["http://", "https://", "rtsp://", "rtmp://", "srt://", "udp://"].iter().any(|p| input.starts_with(p)));
    let mut board_stream = board_cfg.as_ref().filter(|_| own_stream).and_then(|cfg| match reco_minimap::tools::scoreboard::Stream::start(input, &info, cfg, t_start(o), t_duration(o)) {
        Ok(s) => Some(s),
        Err(e) => { eprintln!("{}", tr!("Anzeigetafel: eigener Strom nicht möglich ({e}), lese aus den analysierten Bildern", "Scoreboard: no stream of its own ({e}), reading the analysed frames", "Tableau d'affichage : pas de flux propre ({e}), lecture des images analysées", "Marcador: sin flujo propio ({e}), se leen las imágenes analizadas")); None }
    });
    let mut board = board_cfg.as_ref().filter(|_| board_stream.is_none()).map(|cfg| reco_minimap::tools::scoreboard::FrameBoard::new(cfg, info.w as usize, info.h as usize, board_hz));
    let mut scorer = board_cfg.as_ref().filter(|_| profile.id == "basketball" && profile.goals.len() == 2).map(|_| reco_minimap::live_score::LiveScorer::broadcast([profile.goals[0], profile.goals[1]]));
    let mut scenes = o.has("scenes").then(|| { let mut d = SceneDetector::new(profile.clone()); d.direction = direction_opt(o); d });
    let pick_roster = (mcfg.roster_home.iter().map(|&n| n as u64).collect::<Vec<_>>(), mcfg.roster_away.iter().map(|&n| n as u64).collect::<Vec<_>>());
    let mut mm = Minimap::new(mcfg, Box::new(projector));
    let mut minutes = basketball_minutes::Minutes::default();
    let mut identity_history = basketball_history::History::default();
    for (flag, team) in [("starters-home", Team::Home), ("starters-away", Team::Away)] {
        if let Some(raw) = o.s(flag) {
            let starters = raw.split(',').map(|s| s.trim().parse::<u8>()).collect::<Result<Vec<_>, _>>();
            if profile.id != "basketball" || !o.has("numbers") ||
                !starters.as_ref().is_ok_and(|ns| ns.len() == 5 && mm.seed_starters(team, ns)) {
                fail::<()>(format!("--{flag}: basketball, --numbers, 5 distinct roster numbers (e.g. 4,7,9,11,15)"));
            }
            if let Ok(ns) = starters { minutes.seed(team, ns); }
        }
    }

    let draw_home = o.s("draw-home").and_then(parse_hex).unwrap_or(home);
    let draw_away = o.s("draw-away").and_then(parse_hex).unwrap_or(away);
    let ticker = ticker_cfg(o, &profile.id);
    let ticker_mode = ticker.names.clone();
    let ticker_mode = ticker_mode.as_str();
    let mut live_score: Option<reco_minimap::tools::overlay::Score> = None;
    let mut last_clock_seen: Option<f64> = None;
    if scorer.is_some() { mm.guard_live_substitutions(); }
    // scoreboard and watermark of the `/scoreboard` page (`--overlay '<json>'`, completed by the interface)
    let overlay_cfg: serde_json::Value = o.s("overlay").and_then(|j| serde_json::from_str(j).ok()).unwrap_or(serde_json::Value::Null);
    let hub = Hub::with_ticker(serde_json::json!({"home": hex(draw_home), "away": hex(draw_away), "referee": "#000000", "hide_referees": o.has("hide-referees"), "ball": "#ff8c00", "floor": "#262c34", "linecolor": "#e1e4e8",
        "overlay": overlay_cfg, "sport": profile.id, "numbers": o.has("numbers"), "field": [profile.field.length, profile.field.width], "lines": profile.lines.iter().map(|pl| pl.iter().map(|p| [(p.x * 100.0).round() / 100.0, (p.y * 100.0).round() / 100.0]).collect::<Vec<_>>()).collect::<Vec<_>>()}).to_string(), Some(ticker));
    // copies of the public feed for a web site: a folder and/or an upload (static files only, no code on the receiving side)
    let sink = reco_minimap::tools::ticker_pub::Sink {
        dir: o.s("ticker-export").map(std::path::PathBuf::from),
        push: o.s("ticker-push").map(|s| s.to_string()),
        method: o.s("ticker-push-method").unwrap_or("PUT").to_ascii_uppercase(),
        key: o.s("ticker-key").map(|s| s.to_string()),
    };
    if !matches!(sink.method.as_str(), "PUT" | "POST") {
        fail::<()>("--ticker-push-method: PUT | POST");
    }
    reco_minimap::tools::ticker_pub::check(&sink).unwrap_or_else(|e| fail(e));
    let host = o.s("host").unwrap_or("127.0.0.1").to_string();
    // `--pick-key K`: phone page to name the shooter of every basket (needs the scoreboard)
    let picking = match o.s("pick-key") {
        Some(k) if scorer.is_some() => hub.enable_picks(k, pick_roster.0.clone(), pick_roster.1.clone()) || fail(trs!("--pick-key: mindestens 16 Buchstaben/Ziffern", "--pick-key: at least 16 letters/digits", "--pick-key : au moins 16 lettres/chiffres", "--pick-key: al menos 16 letras/cifras")),
        Some(_) => { eprintln!("{}", trs!("Hinweis: Werfer am Handy wählen geht nur bei Basketball mit Anzeigetafel.", "Note: naming shooters on a phone needs basketball with a scoreboard.", "Remarque : choisir les tireurs sur le téléphone nécessite le basket avec tableau d'affichage.", "Nota: elegir tiradores en el móvil requiere baloncesto con marcador.")); false }
        None => false,
    };
    let addr = live::shown_addr(&live::serve(hub.clone(), &host, o.u("port", 8765) as u16).unwrap_or_else(|e| fail(e)));
    eprintln!("{}", tr!("\nLive-Overlay: http://{addr}/", "\nLive overlay: http://{addr}/", "\nIncrustation en direct : http://{addr}/", "\nSuperposición en directo: http://{addr}/"));
    eprintln!("{}", trs!("  OBS: Quelle hinzufügen -> Browser -> URL oben, Breite 1400 / Höhe 800 (oder passend), Hintergrund bleibt transparent.", "  OBS: add a source -> Browser -> the URL above, width 1400 / height 800 (or as needed); the background stays transparent.", "  OBS : ajouter une source -> Navigateur -> l'URL ci-dessus, largeur 1400 / hauteur 800 (ou selon besoin) ; le fond reste transparent.", "  OBS: añade una fuente -> Navegador -> la URL de arriba, ancho 1400 / alto 800 (o lo que convenga); el fondo queda transparente."));
    eprintln!("{}", tr!("Live-Ticker: http://{addr}/ticker   (Anzeige: {})", "Live ticker: http://{addr}/ticker   (shows: {})", "Fil en direct : http://{addr}/ticker   (affiche : {})", "Resumen en directo: http://{addr}/ticker   (muestra: {})", match ticker_mode { "names" => trs!("Namen", "names", "noms", "nombres"), "both" => trs!("Nummern und Namen", "numbers and names", "numéros et noms", "números y nombres"), _ => trs!("nur Nummern", "numbers only", "numéros seulement", "solo números") }));
    if sink.dir.is_some() || sink.push.is_some() {
        reco_minimap::tools::ticker_pub::spawn(hub.clone(), sink.clone());
        if let Some(d) = &sink.dir {
            eprintln!("{}", tr!("  Ticker für die Webseite: Dateien in {} (index.html zeigt die Einbettung; der Ordner kommt unverändert auf den Webspace, ticker.json wird laufend aktualisiert)", "  Ticker for your web site: files in {} (index.html shows how to embed; put the folder on your web space as it is, ticker.json is kept up to date)", "  Fil pour votre site : fichiers dans {} (index.html montre l'intégration ; placez le dossier tel quel sur votre hébergement, ticker.json est mis à jour en continu)", "  Resumen para tu web: archivos en {} (index.html muestra cómo incrustarlo; sube la carpeta tal cual a tu alojamiento, ticker.json se mantiene al día)", d.display()));
        }
        if let Some(u) = &sink.push {
            if u.to_ascii_lowercase().starts_with("ftp://") {
                eprintln!("{}", trs!("  ! ftp:// sendet das Passwort unverschlüsselt – besser sftp:// oder ftps://, wenn der Webspace es anbietet.", "  ! ftp:// sends the password unencrypted – use sftp:// or ftps:// if your web space offers it.", "  ! ftp:// envoie le mot de passe en clair – préférez sftp:// ou ftps:// si votre hébergement le propose.", "  ! ftp:// envía la contraseña sin cifrar; usa sftp:// o ftps:// si tu alojamiento lo ofrece."));
            }
            eprintln!("{}", tr!("  Ticker-Upload (curl, {}): {}", "  Ticker upload (curl, {}): {}", "  Envoi du fil (curl, {}) : {}", "  Subida del resumen (curl, {}): {}", sink.method, reco_minimap::tools::ticker_pub::mask_url(u)));
        }
    }
    if o.has("ticker-approve") {
        eprintln!("{}", tr!("  Manuelle Freigabe: Ereignisse erscheinen erst im Ticker, wenn du sie freigibst: http://127.0.0.1:{}/ticker/admin (nur auf diesem Rechner erreichbar)", "  Manual release: events only appear in the ticker once you release them: http://127.0.0.1:{}/ticker/admin (reachable from this computer only)", "  Validation manuelle : les événements n'apparaissent dans le fil qu'une fois validés : http://127.0.0.1:{}/ticker/admin (accessible depuis cet ordinateur uniquement)", "  Aprobación manual: los eventos solo aparecen en el resumen cuando los apruebas: http://127.0.0.1:{}/ticker/admin (solo accesible desde este ordenador)", addr.rsplit(':').next().unwrap_or("8765")));
    }
    if host == "127.0.0.1" {
        eprintln!("{}", trs!("  Von anderen Geräten erreichbar mit --host 0.0.0.0 (dann sehen alle im Netz auch die Overlay- und Positionsdaten).", "  Reachable from other devices with --host 0.0.0.0 (everyone on the network then also sees the overlay and position data).", "  Accessible depuis d'autres appareils avec --host 0.0.0.0 (tout le réseau voit alors aussi l'overlay et les positions).", "  Accesible desde otros dispositivos con --host 0.0.0.0 (entonces toda la red ve también la superposición y las posiciones)."));
    }
    eprintln!("{}", tr!("  Zum Testen im Browser: http://{addr}/?floor=1&debug=1      Daten: http://{addr}/state.json\n", "  To test in a browser: http://{addr}/?floor=1&debug=1      data: http://{addr}/state.json\n", "  Pour tester dans un navigateur : http://{addr}/?floor=1&debug=1      données : http://{addr}/state.json\n", "  Para probar en un navegador: http://{addr}/?floor=1&debug=1      datos: http://{addr}/state.json\n"));

    let mut jsonl = o.s("json").map(|p| std::io::BufWriter::new(std::fs::File::create(p).unwrap_or_else(|e| fail(format!("{p}: {e}")))));
    let reader = (!feed).then(|| FrameReader::open_with(input, &info, t_start(o), t_duration(o), 1, true, o.has("realtime"), &o.s("in-args").map(|a| a.split_whitespace().map(|x| x.to_string()).collect::<Vec<_>>()).unwrap_or_default()).unwrap_or_else(|e| fail(e)));
    // Set the clock before the producer starts, so its first arrival never
    // precedes the origin. Queue capacity remains exactly one newest frame.
    let t0 = Instant::now();
    let latest = Arc::new(Latest { slot: Default::default(), cv: Default::default(), eof: Default::default(), dropped: Default::default() });
    if let Some(reader) = reader {
        let latest = latest.clone();
        std::thread::spawn(move || {
            let mut reader = reader;
            while let Some(f) = reader.next() {
                let mut g = latest.slot.lock().unwrap();
                if g.replace((Instant::now(), f, None)).is_some() {
                    latest.dropped.fetch_add(1, Ordering::Relaxed); // detector too slow: keep only the newest frame
                }
                latest.cv.notify_one();
            }
            latest.eof.store(true, Ordering::SeqCst);
            latest.cv.notify_all();
        });
    } else { reco_feed::listen(input, projector, latest.clone()); }

    let mut search = reco_minimap::search::MotionSearch::new(o.f("sweep-secs",2.0));
    let mut backlog = deferred_numbers::Backlog::default();
    let mut deferred_batch = false;
    let mut last_deferred = f64::NEG_INFINITY;
    let mut last_ocr = f64::NEG_INFINITY;
    let (mut ocr_applied,mut ocr_stale,mut ocr_errors)=(0usize,0usize,0usize);
    let ocr_interval = o.f("ocr-secs",2.0);
    if !ocr_interval.is_finite() || ocr_interval < 0.0 { fail::<()>(trs!("--ocr-secs muss endlich und >= 0 sein", "--ocr-secs must be finite and >= 0", "--ocr-secs doit être fini et >= 0", "--ocr-secs debe ser finito y >= 0")); }
    let (mut n, mut last_report, mut sum_age) = (0u64, Instant::now(), 0f32);
    loop {
        if progress::stop_requested() {
            eprintln!("{}", trs!("\nLive-Modus beendet.", "\nLive mode stopped.", "\nMode direct arrêté.", "\nModo en directo detenido."));
            return;
        }
        // Sleep before taking the latest slot, never while holding its mutex.
        if shared {
            if let Some(last) = last_analysis {
                let remaining = 1.0 / analysis_hz - last.elapsed().as_secs_f64();
                if remaining > 0.0 { std::thread::sleep(std::time::Duration::from_secs_f64(remaining)); }
            }
        }
        let (arrival, mut frame, mut batch) = {
            let mut g = latest.slot.lock().unwrap();
            loop {
                if let Some(x) = g.take() {
                    break x;
                }
                if latest.eof.load(Ordering::SeqCst) {
                    eprintln!("{}", trs!("\nQuelle beendet.", "\nThe source has ended.", "\nLa source est terminée.", "\nLa fuente ha terminado."));
                    return;
                }
                g = latest.cv.wait_timeout(g, std::time::Duration::from_millis(500)).unwrap().0;
            }
        };
        let started = Instant::now();
        last_analysis = Some(started);
        let t = batch.as_ref().map(|b|b.t).unwrap_or_else(||arrival.duration_since(t0).as_secs_f64());
        let selection = if feed { reco_minimap::search::SearchPlan {indices:vec![],full_sweep:false,recovery_tiles:0,coasting_targets:0} } else if shared || o.has("adaptive-live") {
            search.select(t, &tiles, info.w, info.h, o.u("ball-search-tiles",4))
        } else {
            reco_minimap::search::SearchPlan { indices:(0..tiles.len()).collect(), full_sweep:true, recovery_tiles:0, coasting_targets:0 }
        };
        let full_sweep=selection.full_sweep;
        let recovery_tiles=selection.recovery_tiles;
        let indices=selection.indices;
        let selected: Vec<_> = indices.iter().map(|&i|tiles[i]).collect();
        let inference_start = Instant::now();
        let mut dets = match &mut batch {
            Some(b) => std::mem::take(&mut b.dets),
            None => model.as_mut().unwrap().detect(&frame, &selected).unwrap_or_else(|e| fail(e)),
        };
        let inference_ms = inference_start.elapsed().as_secs_f64()*1000.0;
        if !feed && (shared || o.has("adaptive-live")) { search.observe(t,&dets); }
        for d in dets.iter_mut().filter(|d| !feed && d.class == Class::Player) {
            d.color = if shirt_match { frame.torso_color_matching(d, torso, &shirts) } else { frame.torso_color_in(d, torso) };
        }
        // Apply completed OCR before building this frame's public identity state.
        // No mutable tracker references are sent to the worker.
        let mut deferred_events = Vec::new();
        if let Some(result)=numbers.as_mut().and_then(|nm|nm.poll()) {
            ocr_errors+=result.errors;
            let historical = std::mem::take(&mut deferred_batch);
            for (key,reading) in result.readings {
                if historical {
                    let roster=mm.roster_for_track(key.team,false);
                    if !roster.is_empty() {
                        if let Some((n,confidence))=ctc_roster(&reading.probs,reading.steps,&roster) {
                            deferred_events.push(serde_json::json!({"type":"deferred_ocr","t":t,
                                "observed_at":key.observed_at,"delay_s":t-key.observed_at,
                                "id":key.id,"segment":key.segment,"number":n,"confidence":confidence,
                                "team":if key.team==Team::Home {"home"} else {"away"},"provisional":true}));
                        }
                    }
                    continue;
                }
                if mm.tracker().tracks().iter().any(|tr|key.matches(tr,t)) {
                    if mm.add_number_probs(key.id,&reading.probs,reading.steps).is_some() { ocr_applied+=1; }
                } else { ocr_stale+=1; }
            }
        }
        let board_readings: Vec<reco_minimap::scoreboard::Reading> = match board_stream.as_mut() {
            Some(bs) => bs.take_until(t_start(o) + t).into_iter().map(|mut r| { r.t -= t_start(o); r }).collect(),
            None if batch.as_ref().is_some_and(|b| b.flags & 1 == 0) => Vec::new(),
            None if shared && t + 1e-6 < next_board => Vec::new(),
            None => {
                if shared {
                    let step = 1.0 / board_hz;
                    next_board = if next_board < t - step { t + step } else { next_board + step };
                }
                board.as_mut().and_then(|b| b.push(&frame, t)).into_iter().collect()
            }
        };
        for r in &board_readings {
            backlog.note(r.t,r.clock);
            mm.observe_game_clock(r.t, r.clock);
            minutes.clock(r.t, r.clock, r.period);
            if r.clock.is_some() { last_clock_seen = Some(r.t); }
        }
        let state = mm.process(t, &dets);
        if !feed && numbers.is_some() {
            for (id, _, _) in bars.look(&mm, &frame, t, true) {
                let r = ocr::eleven();
                if mm.add_number_probs(id, &r.probs, r.steps).is_some() { ocr_applied += 1; }
            }
        }
        if let Some(nm) = numbers.as_mut() {
            backlog.expire(t);
            let catchup = feed && !limited && backlog.paused(t);
            let interval = if limited { ocr_interval.max(4.0) } else { ocr_interval };
            if nm.ready() && t-last_ocr >= interval {
                let mut candidates: Vec<_>=mm.tracker().tracks().iter().filter(|tr|!tr.referee && tr.state==reco_minimap::tracker::TrackState::Visible && (tr.last_seen-t).abs()<1e-6)
                    .filter_map(|tr|tr.bbox.map(|bb|(tr,bb))).filter(|(_,bb)|match &batch { Some(b)=>b.crop(bb).is_some_and(|(_,h)|h>=nm.min_h), None=>bb.h*frame.h as f32>=nm.min_h }).collect();
                // the candidates of a recent score first, then tracks without a number, larger first
                let prio=scorer.as_ref().map(|s|s.priority()).unwrap_or_default();
                candidates.sort_by(|(a,ab),(b,bb)|(!prio.contains(&(a.id,a.segment))).cmp(&!prio.contains(&(b.id,b.segment))).then(a.confirmed.is_some().cmp(&b.confirmed.is_some())).then(bb.h.total_cmp(&ab.h)));
                let cap = if limited { 1 } else if shared { 3 } else { nm.max_reads };
                let limit=nm.max_reads.min(cap);
                let mut jobs: Vec<_>=candidates.into_iter().take(if feed {14} else {limit}).filter_map(|(tr,bb)| {
                    let (image, rect) = match &batch {
                        Some(b) => (b.crop(&bb)?.0, reco_minimap::tracker::BBox{cx:0.5,cy:0.5,w:1.,h:1.}),
                        None => (&frame,bb),
                    };
                    let (x0,y0,x1,y1)=ocr::torso_rect(image,&rect);
                    let (w,h,rgb)=image.crop_rgb(x0,y0,x1,y1);
                    (w>=6 && h>=6).then_some(Job{identity:Identity{id:tr.id,segment:tr.segment,team:tr.team,observed_at:t},crop:ocr::Crop{w,h,rgb},thorough:prio.contains(&(tr.id,tr.segment))})
                }).collect();
                if jobs.len()>limit {
                    for j in jobs.drain(limit..) {
                        if !backlog.paused(t) && mm.tracker().tracks().iter().any(|tr|tr.id==j.identity.id && tr.confirmed.is_none()) {
                            backlog.keep(j);
                        }
                    }
                }
                if nm.submit(jobs) { last_ocr=t; }
            }
            if catchup && nm.ready() && t-last_deferred>=0.25 && backlog.len()>0 {
                let jobs=backlog.pop(nm.max_reads.min(2));
                deferred_batch=nm.submit(jobs);
                if deferred_batch { last_deferred=t; }
            }
        }
        log_events(&state.events);
        let sc = scenes.as_mut().map(|d| d.update(&state)).unwrap_or_default();
        log_scenes(&sc, &profile.id);
        // the stream's readings carry video time: the start plus the time since the live run began
        // (back to live time, like every other event of the run)
        let board_reading = board_readings.last().copied();
        if let Some(d) = scenes.as_mut().and_then(|s| s.direction.as_mut()) {
            board_readings.iter().for_each(|r| d.note_period(r.period, r.t));
        }
        let shot = shot_reader.as_mut().filter(|_|batch.as_ref().is_some_and(|b|b.flags & 2 != 0))
            .and_then(|reader|reader.push(t,&frame));
        frame.rgb = Vec::new(); // free the big buffer early
        let age_ms = arrival.elapsed().as_secs_f64() * 1000.0;
        let mut v = state_json_with(&state, &sc);
        if feed {
            v["backlog"]=serde_json::json!({"queued":backlog.len(),"dropped":backlog.dropped,
                "clock_stopped":backlog.paused(t),"processing":deferred_batch});
            if let Some(events)=v["events"].as_array_mut() {events.extend(deferred_events);}
        }
        if profile.id == "basketball" && numbers.is_some() {
            let patches = identity_history.observe(&v);
            if let Some(events) = v["events"].as_array_mut() {
                events.extend(patches);
            }
        }
        if scorer.is_some() {
            v["live_minutes"] = minutes.frame(t, &state.events);
        }
        v["age_ms"] = serde_json::json!((age_ms * 10.0).round() / 10.0);
        v["ocr"] = serde_json::json!({"background":numbers.is_some(),"pending":numbers.as_ref().map(|n|!n.ready()).unwrap_or(false),"applied":ocr_applied,"stale":ocr_stale,"errors":ocr_errors});
        v["performance"] = serde_json::json!({"tiles":selected.len(),"total_tiles":tiles.len(),"full_sweep":full_sweep,"inference_ms":inference_ms,"dropped_frames":latest.dropped.load(Ordering::Relaxed),"queue_capacity":1,"age_scope":"decoded_frame_to_result","recovery_tiles":recovery_tiles,"workers":model.as_ref().map(|m|m.workers()).unwrap_or(0),"reco_feed":feed,"crop_flags":batch.as_ref().map(|b|b.flags),
            "detected_players":dets.iter().filter(|d|d.class==Class::Player).count(),"coasting_targets":selection.coasting_targets,"detected_balls":dets.iter().filter(|d|d.class==Class::Ball).count()});
        if let Some(r) = board_reading.as_ref() {
            v["scoreboard"] = reco_minimap::tools::scoreboard::reading_json(r);
        }
        if feed {
            if let Some((at,value)) = shot {
                v["shot_clock"] = serde_json::json!({"t":at,"value":value});
            }
            for r in &board_readings {
                let mut event = reco_minimap::tools::scoreboard::reading_json(r);
                if shot_reader.is_some() {
                    event["shot_clock"] = serde_json::json!(shot.and_then(|(_,n)| n));
                    event["shot_clock_t"] = serde_json::json!(shot.map(|(at,_)|at));
                }
                if let Some(events) = v["events"].as_array_mut() { events.push(event); }
            }
        }
        // what the `/scoreboard` page shows: the scorer's score (or the board's), period and clock
        for r in &board_readings {
            let s = live_score.get_or_insert_with(Default::default);
            if scorer.is_none() {
                s.home = r.home.unwrap_or(s.home);
                s.away = r.away.unwrap_or(s.away);
            }
            s.period = r.period.or(s.period);
            s.clock = r.clock;
        }
        if let Some(sc) = scorer.as_mut() {
            let mut ev = reco_minimap::live_score::Snapshot::from_frame(&v).map(|snap| sc.push_frame(snap)).unwrap_or_default();
            for r in &board_readings {
                ev.extend(sc.push_reading(r));
            }
            log_scores(&ev);
            let s = live_score.get_or_insert_with(Default::default);
            if last_clock_seen.is_none_or(|last| t - last > 1.5) { s.clock = None; }
            // Late shooter updates refer to a past score, even after another basket.
            let (home_score, away_score) = sc.score();
            s.home = home_score.unwrap_or(s.home);
            s.away = away_score.unwrap_or(s.away);
            if picking {
                for e in &ev {
                    hub.offer_pick(&e.to_json(), pick_candidates(e, &v, &profile));
                }
            }
            if let Some(a) = v["events"].as_array_mut() {
                a.extend(ev.iter().map(|e| e.to_json()));
            }
        }
        if picking {
            // shooters named on the phone: into the result file and the ticker with this frame
            let manual = hub.take_manual();
            if !manual.is_empty() {
                for m in &manual {
                    eprintln!("\n  {}", tr!("{} Werfer gewählt: {}", "{} shooter picked: {}", "{} tireur choisi : {}", "{} tirador elegido: {}", fmt_clock(m["t"].as_f64().unwrap_or(0.0)), m["number"].as_u64().map(|n| format!("#{n}")).unwrap_or_else(|| "?".into())));
                }
                if let Some(a) = v["events"].as_array_mut() {
                    a.extend(manual);
                }
            }
        }
        if let Some(s) = live_score {
            v["score"] = serde_json::json!({"home": s.home, "away": s.away, "period": s.period, "clock": s.clock});
        }
        if shared {
            v["performance"]["shared"] = serde_json::json!({
                "analysis_fps_limit":analysis_hz, "board_fps_limit":board_hz,
                "previous_work_ratio":load_ratio, "ocr_limited":limited
            });
        }
        let line = v.to_string();
        if let Some(j) = jsonl.as_mut() {
            let _ = writeln!(j, "{line}");
            let _ = j.flush(); // live log: keep it readable while running
        }
        if let Some(ev) = v["events"].as_array() {
            hub.push_events(ev);
            if let (Some(p), false) = (o.s("ticker-json"), ev.is_empty()) {
                let _ = std::fs::write(p, hub.ticker_json(0));
            }
        }
        hub.publish(line);
        if shared {
            // Local analysis wall time only. This is not GPU or encoder telemetry.
            load_ratio = 0.8 * load_ratio + 0.2 * started.elapsed().as_secs_f64() * analysis_hz;
            if load_ratio > 0.85 { limited = true; }
            if load_ratio < 0.60 { limited = false; }
        }
        n += 1;
        sum_age += age_ms as f32;
        if last_report.elapsed().as_secs_f32() > 3.0 {
            let el = last_report.elapsed().as_secs_f32();
            eprint!("{}", tr!("\r  {:.1} Updates/s · Latenz Bild->Ergebnis {:.0} ms · verworfene Bilder {} · {} Spieler, {} Schiris   ", "\r  {:.1} updates/s · latency frame->result {:.0} ms · dropped frames {} · {} players, {} referees   ", "\r  {:.1} mises à jour/s · latence image->résultat {:.0} ms · images ignorées {} · {} joueurs, {} arbitres   ", "\r  {:.1} actualizaciones/s · latencia imagen->resultado {:.0} ms · imágenes descartadas {} · {} jugadores, {} árbitros   ", n as f32 / el, sum_age / n.max(1) as f32, latest.dropped.load(Ordering::Relaxed), state.players.len(), state.referees.len()));
            last_report = Instant::now();
            n = 0;
            sum_age = 0.0;
        }
    }
}

// ---------------------------------------------------------------- run

/// Shirt colours of both teams and, optionally, of their goalkeepers (`home_gk` / `away_gk` in teams.json,
/// or `--home-gk` / `--away-gk`; `--no-gk` ignores them, `--gk-swap` exchanges the two keeper colours).
#[derive(Clone, Copy, Debug)]
struct Teams {
    home: [u8; 3],
    away: [u8; 3],
    home_gk: Option<[u8; 3]>,
    away_gk: Option<[u8; 3]>,
}

impl Teams {
    /// Keeper colours only count in sports with a keeper kit; elsewhere (basketball, volleyball ...) they are ignored with a note.
    fn apply(&self, cfg: &mut Config) {
        if cfg.keepers_enabled {
            cfg.home_gk_rgb = self.home_gk;
            cfg.away_gk_rgb = self.away_gk;
        } else if self.home_gk.is_some() || self.away_gk.is_some() {
            eprintln!("{}", trs!("Hinweis: Torwartfarben werden ignoriert – diese Sportart hat keine abweichenden Torwart-Trikots.", "Note: goalkeeper colours are ignored – this sport has no separate goalkeeper kits.", "Remarque : les couleurs de gardien sont ignorées – ce sport n'a pas de maillots de gardien distincts.", "Nota: se ignoran los colores de portero: este deporte no tiene camisetas de portero distintas."));
        }
    }
    /// Colours a torso sample may snap to with `--shirt-match`.
    fn shirts(&self, referee: Option<[u8; 3]>, keepers: bool) -> Vec<[u8; 3]> {
        let (hg, ag) = if keepers { (self.home_gk, self.away_gk) } else { (None, None) };
        [Some(self.home), Some(self.away), hg, ag, referee].into_iter().flatten().collect()
    }
}

fn read_teams(o: &Opts) -> Teams {
    let mut t = None;
    if let (Some(h), Some(a)) = (o.s("home").and_then(parse_hex), o.s("away").and_then(parse_hex)) {
        t = Some(Teams { home: h, away: a, home_gk: None, away_gk: None });
    } else if let Some(p) = o.s("teams") {
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(p).unwrap_or_else(|e| fail(format!("{p}: {e}")))).unwrap_or_else(|e| fail(format!("{p}: {e}")));
        if let (Some(h), Some(a)) = (v["home"].as_str().and_then(parse_hex), v["away"].as_str().and_then(parse_hex)) {
            t = Some(Teams { home: h, away: a, home_gk: v["home_gk"].as_str().and_then(parse_hex), away_gk: v["away_gk"].as_str().and_then(parse_hex) });
        }
    }
    let mut t = t.unwrap_or_else(|| {
        fail(trs!("Trikotfarben fehlen: --teams teams.json oder --home #rrggbb --away #rrggbb (Farben ermitteln: `reco-minimap colors`)", "Shirt colours are missing: --teams teams.json or --home #rrggbb --away #rrggbb (detect them with `reco-minimap colors`)", "Couleurs de maillot manquantes : --teams teams.json ou --home #rrggbb --away #rrggbb (les détecter avec `reco-minimap colors`)", "Faltan los colores de camiseta: --teams teams.json o --home #rrggbb --away #rrggbb (detéctalos con `reco-minimap colors`)"))
    });
    if let Some(c) = o.s("home-gk").and_then(parse_hex) {
        t.home_gk = Some(c);
    }
    if let Some(c) = o.s("away-gk").and_then(parse_hex) {
        t.away_gk = Some(c);
    }
    if o.has("no-gk") {
        t.home_gk = None;
        t.away_gk = None;
    }
    if o.has("gk-swap") {
        std::mem::swap(&mut t.home_gk, &mut t.away_gk);
    }
    t
}

fn ball_json(s: &FrameState) -> serde_json::Value {
    let (state, tr) = match s.ball.state {
        BallState::Held { track } => ("held", Some(track)),
        BallState::InFlight => ("flight", None),
        BallState::Loose => ("loose", None),
        BallState::Unknown => ("unknown", None),
    };
    serde_json::json!({"state": state, "holder": tr, "x": s.ball.pos.map(|p| p.x), "y": s.ball.pos.map(|p| p.y), "vx": s.ball.vel.map(|v| v.x), "vy": s.ball.vel.map(|v| v.y)})
}

fn state_json_with(s: &FrameState, scenes: &[SceneEvent]) -> serde_json::Value {
    let agent = |a: &reco_minimap::AgentOut| {
        serde_json::json!({"id": a.id, "segment": a.segment,
            "identity": {"status": a.identity.status.key(), "source": a.identity.source, "player": a.identity.player.map(|p| serde_json::json!({"team": match p.team { Team::Home => "home", Team::Away => "away", Team::Unknown => "none" }, "number": p.number}))},
            "team": match a.team { Team::Home => "home", Team::Away => "away", Team::Unknown => "none" },
            "x": (a.pos.x * 100.0).round() / 100.0, "y": (a.pos.y * 100.0).round() / 100.0, "vx": (a.vel.x * 100.0).round() / 100.0, "vy": (a.vel.y * 100.0).round() / 100.0, "state": format!("{:?}", a.state).to_lowercase(), "alpha": (a.alpha * 100.0).round() / 100.0, "jersey": a.jersey, "keeper": a.keeper})
    };
    serde_json::json!({"t": (s.t * 1000.0).round() / 1000.0, "players": s.players.iter().map(agent).collect::<Vec<_>>(), "referees": s.referees.iter().map(agent).collect::<Vec<_>>(), "ball": ball_json(s),
        "events": s.events.iter().map(|e| serde_json::json!({"type": "sub", "kind": if e.kind == reco_minimap::SubKind::Confirmed { "confirmed" } else { "possible" }, "team": match e.team { Team::Home => "home", Team::Away => "away", Team::Unknown => "none" }, "slot": e.slot, "out": e.out_number, "in": e.in_number, "t": (e.t * 1000.0).round() / 1000.0})).chain(scenes.iter().map(scene_json)).collect::<Vec<_>>()})
}

/// What the live ticker may show and the team names (`live`, and `run --ticker-json` / `ticker` for a simulation).
/// `--home-attacks l|r` (end the home team attacks at the start) and `--switch-at mm:ss` or
/// `--switch-period N` (ends change when period N starts on the scoreboard).
fn direction_opt(o: &Opts) -> Option<reco_minimap::direction::Direction> {
    let switch = match o.s("switch-period") {
        Some(p) => format!("period:{p}"),
        None => o.s("switch-at").unwrap_or("").to_string(),
    };
    o.s("home-attacks").and_then(|h| reco_minimap::direction::Direction::parse(h, &switch))
}

fn ticker_cfg(o: &Opts, sport: &str) -> reco_minimap::tools::live::TickerCfg {
    // live ticker: what the public page may show (names only when the operator allows them)
    let ticker_mode = match o.s("ticker-names") {
        None => "numbers",
        Some(m) => reco_minimap::tools::live::TickerCfg::parse_mode(m).unwrap_or_else(|| fail(tr!("--ticker-names: '{m}' ist unbekannt (numbers | names | both)", "--ticker-names: '{m}' is unknown (numbers | names | both)", "--ticker-names : « {m} » est inconnu (numbers | names | both)", "--ticker-names: '{m}' es desconocido (numbers | names | both)"))),
    };
    reco_minimap::tools::live::TickerCfg {
        names: ticker_mode.to_string(),
        home_name: o.s("home-name").unwrap_or("").to_string(),
        away_name: o.s("away-name").unwrap_or("").to_string(),
        home_players: o.s("roster-home").map(reco_minimap::jersey::parse_roster_names).unwrap_or_default(),
        away_players: o.s("roster-away").map(reco_minimap::jersey::parse_roster_names).unwrap_or_default(),
        sport: sport.to_string(),
        approve: o.has("ticker-approve"),
    }
}

/// `reco-minimap ticker out/game.jsonl [--out FILE] [--export DIR]`: the live ticker this result would have
/// produced, as liveticker.json (format of the live hub's /ticker.json) with a summary of how it would have done.
fn cmd_ticker(o: &Opts, input: &str) {
    let sport = o.s("court").map(|c| load_court(c).1.id).unwrap_or_else(|| "basketball".into());
    let sim = reco_minimap::tools::ticker_sim::from_jsonl(std::path::Path::new(input), ticker_cfg(o, &sport), direction_opt(o)).unwrap_or_else(|e| fail(e));
    let out = o.s("out").map(std::path::PathBuf::from).unwrap_or_else(|| reco_minimap::tools::ticker_sim::default_path(std::path::Path::new(input)));
    sim.write(&out, input, o.s("export").map(std::path::Path::new)).unwrap_or_else(|e| fail(e));
    eprintln!("{}", sim.summary_line());
    println!("{}", out.display());
}

fn cmd_run(o: &Opts, input: &str) {
    let total_started=Instant::now();
    let info = open_info(o, input);
    progress::report(None, None, trs!("Modell wird geladen …", "Loading the model …", "Chargement du modèle …", "Cargando el modelo …"));
    let mut model = load_model(o);
    model.cfg.thr_player = thr_players(o).0;
    let tiles = plan(o, &info);
    let (cal, profile) = load_court(o.s("court").unwrap_or_else(|| fail(trs!("--court court.json fehlt (erst `reco-minimap calibrate`)", "--court court.json is missing (run `reco-minimap calibrate` first)", "--court court.json manquant (lancer d'abord `reco-minimap calibrate`)", "falta --court court.json (ejecuta antes `reco-minimap calibrate`)"))));
    if cal.pano_w > 0 && cal.pano_h > 0 {
        let (a, b) = (cal.pano_w as f32 / cal.pano_h as f32, info.w as f32 / info.h as f32);
        if (a - b).abs() / a > 0.02 {
            eprintln!("{}", tr!("Warnung: court.json wurde für {}x{} erstellt, das Video ist {}x{} (anderes Seitenverhältnis) – neu kalibrieren!", "Warning: court.json was made for {}x{}, the video is {}x{} (different aspect ratio) – calibrate again!", "Attention : court.json a été créé pour {}x{}, la vidéo fait {}x{} (autre rapport d'aspect) – recalibrer !", "Aviso: court.json se creó para {}x{}, el vídeo es {}x{} (otra relación de aspecto) – ¡vuelve a calibrar!", cal.pano_w, cal.pano_h, info.w, info.h));
        }
    }
    let projector = cal.projector().unwrap_or_else(|| fail(trs!("court.json: Homographie nicht lösbar", "court.json: the homography cannot be solved", "court.json : l'homographie ne peut pas être résolue", "court.json: no se puede resolver la homografía")));
    let teams = read_teams(o);
    let (home, away) = (teams.home, teams.away);
    // shirt colours the torso sample may snap to (teams, and the referees' if given)
    let shirts: Vec<[u8; 3]> = teams.shirts(o.s("ref-color").and_then(parse_hex), reco_minimap::sport::has_keepers(&profile.id));
    let torso = torso_band(o);
    let shirt_match = o.has("shirt-match");
    eprintln!("{}", tr!("Heim {}  Gast {}  | Kalibrierfehler {:.2} m", "Home {}  away {}  | calibration error {:.2} m", "Domicile {}  visiteurs {}  | erreur de calibrage {:.2} m", "Local {}  visitante {}  | error de calibración {:.2} m", hex(home), hex(away), cal.rms_m));

    let every = o.u("every", 1).max(1);
    let out_fps = info.fps / every as f64;
    // minimap/alpha are rendered at the full source rate by interpolating between detections
    let smooth = every > 1 && !o.has("no-smooth");
    let map_fps = if smooth { info.fps } else { out_fps };
    let ppm = o.s("scale").and_then(|v| v.parse().ok()).unwrap_or_else(|| Renderer::default_px_per_m(&profile));
    let draw_home = o.s("draw-home").and_then(parse_hex).unwrap_or(home);
    let draw_away = o.s("draw-away").and_then(parse_hex).unwrap_or(away);
    let mut theme = Theme { px_per_m: ppm, home: draw_home, away: draw_away, min_alpha: o.f("min-alpha", 0.8) as f32, show_numbers: o.has("numbers"), keeper_stripes: !o.has("no-stripes"), home_keeper: o.s("draw-home-gk").and_then(parse_hex), away_keeper: o.s("draw-away-gk").and_then(parse_hex), show_referees: !o.has("hide-referees"), ..Theme::default() };
    let mut mcfg = game_config(o, &profile, home, away);
    mcfg.referee_rgb = o.s("ref-color").and_then(parse_hex);
    teams.apply(&mut mcfg);
    mcfg.tracker.spawn_conf = { let (low, high) = thr_players(o); if low < high { high } else { 0.0 } };
    let mut numbers = numbers_setup(o, &mut mcfg);
    let mut scenes = o.has("scenes").then(|| { let mut d = SceneDetector::new(profile.clone()); d.direction = direction_opt(o); d });
    let mut scene_log: Vec<SceneEvent> = Vec::new();
    let classifier = {
        let c = reco_minimap::team::TeamClassifier::new(home, away).with_keepers(if mcfg.keepers_enabled { teams.home_gk } else { None }, if mcfg.keepers_enabled { teams.away_gk } else { None });
        match mcfg.referee_rgb { Some(r) => c.with_referee(r), None => c }
    };
    mcfg.keep_readings = !o.has("no-backfill");
    let squads = squads_of(&mcfg);
    if o.has("players") && (o.s("json").is_none() || numbers.is_none() || squads.is_empty()) {
        fail::<()>(trs!("--players braucht --json, --numbers und beide Kader (--roster-home, --roster-away)", "--players needs --json, --numbers and both squads (--roster-home, --roster-away)", "--players a besoin de --json, --numbers et des deux effectifs (--roster-home, --roster-away)", "--players necesita --json, --numbers y ambas plantillas (--roster-home, --roster-away)"));
    }
    // the detections are needed for `--players`, whether they are to be kept or not
    let dets_path: Option<String> = o.s("dets").map(str::to_string).or_else(|| o.s("json").filter(|_| o.has("players")).map(|j| format!("{j}.dets.tmp")));
    let mut mm = Minimap::new(mcfg, Box::new(projector));
    let (mut n_player, mut n_ref, mut n_ball, mut n_unknown, mut n_refcolor) = (0usize, 0usize, 0usize, 0usize, 0usize);

    let codec = Codec::H264(o.s("vcodec").unwrap_or("auto").to_string());
    let (mut w_min, mut w_alpha, mut w_pip, mut jsonl) = (None, None, None, None);
    let r_min_theme = theme.clone();
    let r_min = Renderer::with_profile(theme.clone(), profile.clone());
    if let Some(p) = o.s("minimap") {
        let (w, h) = r_min.size();
        w_min = Some(FrameWriter::open(p, w, h, map_fps, true, &codec).unwrap_or_else(|e| fail(e)));
    }
    let mut r_alpha = None;
    if let Some(p) = o.s("alpha") {
        let mut t2 = theme.clone();
        t2.background_alpha = (o.f("alpha-bg", 0.0).clamp(0.0, 1.0) * 255.0) as u8;
        let r = Renderer::with_profile(t2, profile.clone());
        let (w, h) = r.size();
        w_alpha = Some(FrameWriter::open(p, w, h, map_fps, true, &Codec::ProRes4444).unwrap_or_else(|e| fail(e)));
        r_alpha = Some(r);
    }
    let mut r_pip = None;
    if let Some(p) = o.s("pip") {
        let frac = o.f("pip-width", 0.28) as f32;
        let kf = (profile.field.length / 28.0).sqrt().max(0.8);
        theme.px_per_m = (frac * info.w as f32 / (profile.field.length + 2.0 * theme.pad_m * kf)).max(1.0);
        theme.background_alpha = 215;
        r_pip = Some(Renderer::with_profile(theme.clone(), profile.clone()));
        w_pip = Some(FrameWriter::open(p, info.w as usize, info.h as usize, out_fps, false, &codec).unwrap_or_else(|e| fail(e)));
    }
    // scoreboard and watermark in the panorama video (`--overlay '<json>'`)
    let pip_overlay = o.s("overlay").filter(|_| w_pip.is_some()).map(|j| {
        let v: serde_json::Value = serde_json::from_str(j).unwrap_or_else(|e| fail(format!("--overlay: {e}")));
        reco_minimap::tools::overlay::Overlay::from_json(&v, [o.s("home-name").unwrap_or(""), o.s("away-name").unwrap_or("")], [draw_home, draw_away])
    });
    let mut pip_score: Option<reco_minimap::tools::overlay::Score> = None;
    let mut last_t = 0.0f64;
    if let Some(p) = o.s("json") {
        jsonl = Some(std::io::BufWriter::new(std::fs::File::create(p).unwrap_or_else(|e| fail(format!("{p}: {e}")))));
    }
    let mut dets_out = dets_path.as_deref().map(|p| std::io::BufWriter::new(std::fs::File::create(p).unwrap_or_else(|e| fail(format!("{p}: {e}")))));
    // what a live ticker would have shown for this video (liveticker.json)
    let mut tsim = o.s("ticker-json").map(|_| reco_minimap::tools::ticker_sim::TickerSim::new(ticker_cfg(o, &profile.id)));
    if w_min.is_none() && w_alpha.is_none() && w_pip.is_none() && jsonl.is_none() && dets_out.is_none() && tsim.is_none() {
        fail::<()>(trs!("kein Ausgang gewählt: --minimap, --alpha, --pip, --json und/oder --dets", "no output chosen: --minimap, --alpha, --pip, --json and/or --dets", "aucune sortie choisie : --minimap, --alpha, --pip, --json et/ou --dets", "no se ha elegido ninguna salida: --minimap, --alpha, --pip, --json y/o --dets"));
    }
    if let Some(w) = dets_out.as_mut() {
        let model_hash=reco_minimap::tools::cache::sha256(&model.info.onnx).unwrap_or_else(|e|fail(e));
        let ocr_hash=numbers.as_ref().map(|_|reco_minimap::tools::cache::sha256(&o.s("ocr-model").map(std::path::PathBuf::from).unwrap_or_else(ocr::default_model_path)).unwrap_or_else(|e|fail(e)));
        let head = serde_json::json!({"reco_minimap_dets": 1, "video": input, "w": info.w, "h": info.h, "fps": info.fps, "every": every, "start": t_start(o), "evidence_schema":1,
            "model":{"sha256":model_hash,"input_size":model.size,"batch":model.batch},
            "search":{"adaptive":o.has("adaptive"),"full_every":o.f("full-every",1.0),"ball_search_tiles":o.u("ball-search-tiles",2),"tiles":tiles.iter().map(|t|[t.x,t.y,t.w,t.h]).collect::<Vec<_>>()},
            "config":{"roster_home":o.s("roster-home"),"roster_away":o.s("roster-away")},
            "ocr":{"sha256":ocr_hash,"enabled":numbers.is_some(),"min_h":numbers.as_ref().map(|n|n.min_h),"max_reads":numbers.as_ref().map(|n|n.max_reads)},
            "thr": {"ball": model.cfg.thr_ball, "player": model.cfg.thr_player, "player_high":thr_players(o).1, "referee": model.cfg.thr_referee}});
        let _ = writeln!(w, "{head}");
    }

    let mut reader = FrameReader::open(input, &info, t_start(o), t_duration(o), every as u32).unwrap_or_else(|e| fail(e));
    // `--scoreboard scoreboard.json`: read the hall scoreboard alongside, from its own stream of the board region
    let mut board = o.s("scoreboard").filter(|_| jsonl.is_some() || tsim.is_some()).map(|p| {
        let cfg = reco_minimap::tools::scoreboard::load(p).unwrap_or_else(|e| fail(e));
        if profile.id != "basketball" {
            eprintln!("{}", trs!("Hinweis: Die Anzeigetafel wird gelesen, die Zuordnung der Punkte zu Würfen gibt es nur für Basketball.", "Note: the scoreboard is read; matching points to attempts exists for basketball only.", "Remarque : le tableau d'affichage est lu ; l'attribution des points aux tirs n'existe que pour le basket.", "Nota: se lee el marcador; la asignación de puntos a tiros solo existe para baloncesto."));
        }
        reco_minimap::tools::scoreboard::Stream::start(input, &info, &cfg, t_start(o), t_duration(o)).unwrap_or_else(|e| fail(e))
    });
    // basketball with a scoreboard: who scored, live (buffer of the last seconds + board changes)
    let mut scorer = board.as_ref().filter(|_| profile.id == "basketball" && profile.goals.len() == 2).map(|_| reco_minimap::live_score::LiveScorer::new([profile.goals[0], profile.goals[1]], Default::default()));
    let mut n_scores = 0usize;
    let mut n_board = 0usize;
    // all raw readings of the board, for the course of the game at the end
    let mut board_raw: Vec<reco_minimap::scoreboard::Reading> = Vec::new();
    let mut look_at: HashMap<u32, f64> = HashMap::new();
    let board_home = o.s("scoreboard").and_then(|p| reco_minimap::tools::scoreboard::load(p).ok()).map(|c| c.home).unwrap_or(reco_minimap::scoreboard::HomeSide::Left);
    let mut board_course = reco_minimap::scoreboard::clock::BoardCourse::default();
    // every frame line is written one frame late, so readings that arrive later still find their frame
    let mut held: Option<serde_json::Value> = None;
    fn emit_frame(v: serde_json::Value, tsim: &mut Option<reco_minimap::tools::ticker_sim::TickerSim>, jsonl: &mut Option<std::io::BufWriter<std::fs::File>>) {
        if let Some(ts) = tsim.as_mut() {
            ts.add_frame(&v);
        }
        if let Some(j) = jsonl.as_mut() {
            let _ = writeln!(j, "{v}");
        }
    }
    fn attach_board(v: &mut serde_json::Value, rs: Vec<reco_minimap::scoreboard::Reading>, n: &mut usize, all: &mut Vec<reco_minimap::scoreboard::Reading>) {
        if let Some(ev) = v["events"].as_array_mut() {
            *n += rs.len();
            all.extend(rs.iter().copied());
            ev.extend(rs.iter().map(reco_minimap::tools::scoreboard::reading_json));
        }
    }
    // optional second, higher-resolution version of the same panorama for reading numbers
    let mut hires = o.s("hires").map(|p| {
        let hi = video::probe(p).unwrap_or_else(|e| fail(format!("--hires: {e}")));
        eprintln!("{}", tr!("Nummern aus {} ({}x{}), Erkennung aus dem kleineren Panorama", "Numbers from {} ({}x{}), detection from the smaller panorama", "Numéros depuis {} ({}x{}), détection sur le panorama plus petit", "Dorsales desde {} ({}x{}), detección en el panorama más pequeño", p, hi.w, hi.h));
        FrameReader::open(p, &hi, t_start(o), t_duration(o), every as u32).unwrap_or_else(|e| fail(e))
    });
    let t_start = t_start(o);
    let (mut idx, mut done) = (0u64, 0u64);
    let t0 = Instant::now();
    let mut last_report = Instant::now();
    eprintln!("{}", tr!("Verarbeite {}x{}, {} Kacheln/Bild, jedes {}. Bild …  (Strg+C beendet; Datei wird dann evtl. unvollständig)", "Processing {}x{}, {} tiles/frame, every {}. frame …  (Ctrl+C stops; the file may then be incomplete)", "Traitement de {}x{}, {} tuiles/image, une image sur {} …  (Ctrl+C arrête ; le fichier peut alors être incomplet)", "Procesando {}x{}, {} teselas/imagen, una de cada {} imágenes …  (Ctrl+C detiene; el archivo puede quedar incompleto)", info.w, info.h, tiles.len(), every));
    let mut prev_state: Option<FrameState> = None;
    let (mut d_decode, mut d_track, mut d_out) = (std::time::Duration::ZERO, std::time::Duration::ZERO, std::time::Duration::ZERO);
    let end_t = t_duration(o).map(|d| t_start + d).or(info.duration);
    let mut prog = progress::Throttle::new(std::time::Duration::from_millis(500));
    let mut stopped = false;
    // `--adaptive`: only the tiles around the people and the ball of the previous frame, plus a few
    // rotating tiles for the rest of the picture and a full sweep every `--full-every` seconds
    let adaptive = o.has("adaptive");
    let mut search = reco_minimap::search::MotionSearch::new(o.f("full-every", 1.0));
    let mut tiles_run = 0usize;
    let mut d_ocr=std::time::Duration::ZERO;
    loop {
        if progress::stop_requested() {
            stopped = true;
            break;
        }
        let td = Instant::now();
        let mut frame = match reader.next() {
            Some(f) => f,
            None => break,
        };
        d_decode += td.elapsed();
        let this = idx * every as u64; // ffmpeg only delivers every Nth frame
        idx += 1;
        let t = t_start + this as f64 / info.fps;
        last_t = t;
        let selection=if adaptive {
            search.select(t,&tiles,info.w,info.h,o.u("ball-search-tiles",2))
        } else {reco_minimap::search::SearchPlan{indices:(0..tiles.len()).collect(),full_sweep:true,recovery_tiles:0,coasting_targets:0}};
        let selection_stats=(selection.indices.len(),selection.full_sweep,selection.recovery_tiles,selection.coasting_targets);
        let chosen:Vec<_>=selection.indices.iter().map(|&i|tiles[i]).collect();
        let mut dets = model.detect(&frame, &chosen).unwrap_or_else(|e| fail(e));
        tiles_run += chosen.len();
        if adaptive {
            search.observe(t, &dets);
        }
        for d in dets.iter_mut().filter(|d| d.class == Class::Player) {
            d.color = if shirt_match { frame.torso_color_matching(d, torso, &shirts) } else { frame.torso_color_in(d, torso) };
            n_player += 1;
            if classifier.classify(d.color) == Team::Unknown {
                n_unknown += 1;
            }
            if d.color.map(|c| classifier.is_referee_colored(c)).unwrap_or(false) {
                n_refcolor += 1;
            }
        }
        n_ref += dets.iter().filter(|d| d.class == Class::Referee).count();
        n_ball += dets.iter().filter(|d| d.class == Class::Ball).count();
        let tt = Instant::now();
        let state = mm.process(t, &dets);
        let ocr_start=Instant::now();
        let readings=if let Some(nm) = numbers.as_mut() {
            let hf = hires.as_mut().and_then(|r| r.next());
            read_numbers(nm, &mut mm, hf.as_ref().unwrap_or(&frame), t, &scorer.as_ref().map(|s| s.priority()).unwrap_or_default())
        } else {Vec::new()};
        let ocr_time=ocr_start.elapsed();
        d_ocr+=ocr_time;
        let looks = if numbers.is_some() && !squads.is_empty() { see_players(&mut mm, &frame, t, &readings, &mut look_at) } else { Vec::new() };
        if let Some(w) = dets_out.as_mut() {
            let mut row=dets_json(t,&dets);
            row["ocr"]=serde_json::json!(readings);
            if !looks.is_empty() {
                row["look"]=serde_json::json!(looks);
            }
            writeln!(w,"{row}").unwrap_or_else(|e|fail(e));
        }
        log_events(&state.events);
        let sc = scenes.as_mut().map(|d| d.update(&state)).unwrap_or_default();
        log_scenes(&sc, &profile.id);
        scene_log.extend(sc.iter().cloned());
        d_track += tt.elapsed().saturating_sub(ocr_time);
        let to = Instant::now();
        // in-between frames (interpolated), then the detected one
        if smooth {
            if let Some(prev) = &prev_state {
                for j in 1..every {
                    let mid = prev.lerp(&state, j as f32 / every as f32);
                    if let Some(w) = w_min.as_mut() {
                        w.write(&r_min.render(&mid).rgba).unwrap_or_else(|e| fail(e));
                    }
                    if let (Some(w), Some(r)) = (w_alpha.as_mut(), r_alpha.as_ref()) {
                        w.write(&r.render(&mid).rgba).unwrap_or_else(|e| fail(e));
                    }
                }
            }
        }
        if let Some(w) = w_min.as_mut() {
            w.write(&r_min.render(&state).rgba).unwrap_or_else(|e| fail(e));
        }
        if let (Some(w), Some(r)) = (w_alpha.as_mut(), r_alpha.as_ref()) {
            w.write(&r.render(&state).rgba).unwrap_or_else(|e| fail(e));
        }
        if let (Some(w), Some(r)) = (w_pip.as_mut(), r_pip.as_ref()) {
            draw_dets(&mut frame, &dets);
            let c = r.render(&state);
            let (ox, oy) = (frame.w.saturating_sub(c.w + 24), frame.h.saturating_sub(c.h + 24));
            frame.blit(&c, ox, oy);
            if let Some(ov) = pip_overlay.as_ref() {
                ov.draw(&mut frame, pip_score.filter(|_| scorer.is_some()));
            }
            w.write(&frame.rgb).unwrap_or_else(|e| fail(e));
        }
        if jsonl.is_some() || tsim.is_some() {
            let mut fj = state_json_with(&state, &sc);
            fj["performance"]=serde_json::json!({"tiles":selection_stats.0,"total_tiles":tiles.len(),"full_sweep":selection_stats.1,"recovery_tiles":selection_stats.2,"coasting_targets":selection_stats.3,"ocr_ms":ocr_time.as_secs_f64()*1000.0});
            if let Some(b) = board.as_mut() {
                let rs = b.take_until(t);
                // `--switch-period`: the ends change once the board shows that period
                if let Some(d) = scenes.as_mut().and_then(|s| s.direction.as_mut()) {
                    rs.iter().for_each(|r| d.note_period(r.period, r.t));
                }
                if let Some(sc) = scorer.as_mut() {
                    let mut ev = reco_minimap::live_score::Snapshot::from_frame(&fj).map(|snap| sc.push_frame(snap)).unwrap_or_default();
                    for r in &rs {
                        ev.extend(sc.push_reading(r));
                    }
                    log_scores(&ev);
                    // the score the panorama video shows
                    let ps = pip_score.get_or_insert_with(Default::default);
                    for e in ev.iter().filter(|e| !e.retracted) {
                        match e.team {
                            Team::Home => ps.home = e.to,
                            Team::Away => ps.away = e.to,
                            Team::Unknown => {}
                        }
                    }
                    for r in &rs {
                        ps.period = r.period.or(ps.period);
                        ps.clock = r.clock;
                    }
                    n_scores += ev.iter().filter(|e| !e.update).count();
                    if let Some(a) = fj["events"].as_array_mut() {
                        a.extend(ev.iter().map(|e| e.to_json()));
                    }
                }
                attach_board(&mut fj, rs, &mut n_board, &mut board_raw);
            }
            if let Some(prev) = held.replace(fj) {
                emit_frame(prev, &mut tsim, &mut jsonl);
            }
        }
        prev_state = Some(state.clone());
        d_out += to.elapsed();
        done += 1;
        if let Some(e) = end_t.filter(|e| *e > t_start) {
            prog.report(Some((t - t_start) / (e - t_start)), None, &tr!("Video bei {}", "video at {}", "vidéo à {}", "vídeo en {}", fmt_clock(t)));
        } else {
            prog.report(None, None, &tr!("Video bei {}", "video at {}", "vidéo à {}", "vídeo en {}", fmt_clock(t)));
        }
        if last_report.elapsed().as_secs_f32() > 2.0 {
            last_report = Instant::now();
            let el = t0.elapsed().as_secs_f32();
            let fps = done as f32 / el;
            let speed = fps * every as f32 / info.fps as f32; // source seconds per wall second
            let end = t_duration(o).map(|d| t_start + d).or(info.duration);
            let eta = end.map(|d| tr!("  Rest ~{}", "  ~{} left", "  reste ~{}", "  quedan ~{}", duration_hms((d - t).max(0.0) / speed.max(0.001) as f64))).unwrap_or_else(|| trs!("  Rest unbekannt", "  time left unknown", "  reste inconnu", "  resto desconocido").into());
            eprint!("{}", tr!("\r  t={t:7.1}s  {fps:4.1} Bilder/s (Quelle {:.1}/s){eta}   ", "\r  t={t:7.1}s  {fps:4.1} frames/s (source {:.1}/s){eta}   ", "\r  t={t:7.1}s  {fps:4.1} images/s (source {:.1}/s){eta}   ", "\r  t={t:7.1}s  {fps:4.1} imágenes/s (fuente {:.1}/s){eta}   ", info.fps / every as f64));
        }
    }
    if let Some(mut last) = held.take() {
        if let Some(b) = board.take() {
            let tl = last["t"].as_f64().unwrap_or(0.0);
            let (rest, course) = b.finish_until(tl);
            attach_board(&mut last, rest, &mut n_board, &mut board_raw);
            reco_minimap::tools::scoreboard::apply_board(&mut board_raw, &course, board_home);
            if let Some(m) = o.s("scoreboard").and_then(|p| reco_minimap::tools::scoreboard::load(p).ok()).and_then(|c| reco_minimap::tools::scoreboard::shot_report(&c, &course)) {
                eprintln!("\n{m}");
            }
            board_course = course;
        }
        emit_frame(last, &mut tsim, &mut jsonl);
    }
    if scorer.is_some() {
        eprintln!("{}", tr!("\nLive-Werfer: {} Punkte-Meldungen", "\nLive scorers: {} score reports", "\nTireurs en direct : {} annonces de points", "\nTiradores en directo: {} avisos de puntos", n_scores));
    }
    if o.s("scoreboard").is_some() {
        let fmt = |v: Option<u32>| v.map(|v| v.to_string()).unwrap_or_else(|| "–".into());
        let tl = reco_minimap::scoreboard::timeline::resolve(&board_raw, &Default::default());
        match tl.states.iter().rev().find(|s| s.home.is_some() || s.away.is_some()) {
            Some(r) => {
                let periods = tl.segments.iter().filter(|s| matches!(s.kind, reco_minimap::scoreboard::timeline::SegmentKind::Period(_))).count();
                eprintln!("{}", tr!("\nAnzeigetafel: {n_board} Ablesungen, {} Punkteänderungen, {} Viertel, Stand {}:{} (Heim:Gast)", "\nScoreboard: {n_board} readings, {} score changes, {} periods, score {}:{} (home:away)", "\nTableau d'affichage : {n_board} lectures, {} changements de score, {} périodes, score {}:{} (domicile:visiteurs)", "\nMarcador: {n_board} lecturas, {} cambios de marcador, {} periodos, resultado {}:{} (local:visitante)", tl.changes.len(), periods, fmt(r.home), fmt(r.away)));
            }
            None => eprintln!("{}", trs!("\nAnzeigetafel: nichts gelesen – Kalibrierung prüfen (Schritt 3).", "\nScoreboard: nothing read – check the calibration (step 3).", "\nTableau d'affichage : rien lu – vérifiez le calibrage (étape 3).", "\nMarcador: no se leyó nada; revisa la calibración (paso 3).")),
        }
    }
    if stopped {
        eprintln!("{}", tr!("\nAbgebrochen bei {} – die Dateien enthalten alles bis hierhin.", "\nStopped at {} – the files contain everything up to here.", "\nArrêté à {} – les fichiers contiennent tout jusqu'ici.", "\nDetenido en {} – los archivos contienen todo hasta aquí.", fmt_clock(t_start + idx.saturating_sub(1) as f64 * every as f64 / info.fps)));
    }
    eprintln!("{}", tr!("\n{done} Bilder in {} ({:.2} Bilder/s).", "\n{done} frames in {} ({:.2} frames/s).", "\n{done} images en {} ({:.2} images/s).", "\n{done} imágenes en {} ({:.2} imágenes/s).", duration_hms(t0.elapsed().as_secs_f64()), done as f32 / t0.elapsed().as_secs_f32().max(0.001)));
    let per = |d: std::time::Duration| d.as_secs_f32() * 1000.0 / done.max(1) as f32;
    if adaptive {
        eprintln!("{}", tr!("Adaptive Kacheln: im Mittel {:.1} von {} Kacheln pro Bild", "Adaptive tiles: on average {:.1} of {} tiles per frame", "Tuiles adaptatives : en moyenne {:.1} sur {} tuiles par image", "Teselas adaptativas: de media {:.1} de {} teselas por imagen", tiles_run as f32 / done.max(1) as f32, tiles.len()));
    }
    eprintln!("{}", tr!("Zeit pro Bild (ms): Decode {:.0}, Kachel-Vorverarbeitung {:.0}, Inferenz {:.0}, Tracking {:.0}, Rendern/Schreiben {:.0}", "Time per frame (ms): decode {:.0}, tile preprocessing {:.0}, inference {:.0}, tracking {:.0}, render/write {:.0}", "Temps par image (ms) : décodage {:.0}, prétraitement des tuiles {:.0}, inférence {:.0}, suivi {:.0}, rendu/écriture {:.0}", "Tiempo por imagen (ms): decodificación {:.0}, preprocesado de teselas {:.0}, inferencia {:.0}, seguimiento {:.0}, render/escritura {:.0}", per(d_decode), per(model.t_prep), per(model.t_infer), per(d_track), per(d_out)));
    let ts = mm.tracker().team_stats;
    eprintln!("{}", tr!("Team-Zuordnung: {} Erkennungen trotz anderer Trikotfarbe über die Position zugeordnet, {} Teamwechsel eines Tracks", "Team assignment: {} detections assigned by position despite another shirt colour, {} team changes of a track", "Attribution des équipes : {} détections attribuées par la position malgré une autre couleur de maillot, {} changements d'équipe d'une piste", "Asignación de equipo: {} detecciones asignadas por posición pese a otro color de camiseta, {} cambios de equipo de una pista", ts.cross_matches, ts.flips));
    if let Some(nm) = numbers.as_ref() {
        numbers_summary(nm, &mm);
    }
    if scenes.is_some() {
        let mut counts: std::collections::BTreeMap<&str, usize> = Default::default();
        for e in &scene_log {
            *counts.entry(scene_label(e, &profile.id)).or_default() += 1;
        }
        eprintln!("{}", tr!("Situationen: {}", "Situations: {}", "Situations : {}", "Situaciones: {}", if counts.is_empty() { trs!("keine erkannt", "none found", "aucune détectée", "ninguna detectada").to_string() } else { counts.iter().map(|(k, v)| format!("{k} {v}×")).collect::<Vec<_>>().join(", ") }));
    }
    eprintln!("{}", tr!("Erkennungen gesamt: Spieler {n_player} (davon {n_unknown} ohne Teamfarbe, {n_refcolor} in Schiri-Farbe), Schiri-Klasse {n_ref}, Ball {n_ball} (≈{:.1} pro Bild)", "Detections in total: players {n_player} ({n_unknown} of them without a team colour, {n_refcolor} in the referee colour), referee class {n_ref}, ball {n_ball} (≈{:.1} per frame)", "Détections au total : joueurs {n_player} (dont {n_unknown} sans couleur d'équipe, {n_refcolor} à la couleur des arbitres), classe arbitre {n_ref}, ballon {n_ball} (≈{:.1} par image)", "Detecciones en total: jugadores {n_player} ({n_unknown} sin color de equipo, {n_refcolor} con el color de árbitro), clase árbitro {n_ref}, balón {n_ball} (≈{:.1} por imagen)", n_ball as f32 / done.max(1) as f32));
    // hold the last state for the frames after the final detection
    if smooth {
        if let Some(last) = &prev_state {
            for _ in 1..every {
                if let Some(w) = w_min.as_mut() {
                    w.write(&r_min.render(last).rgba).unwrap_or_else(|e| fail(e));
                }
                if let (Some(w), Some(r)) = (w_alpha.as_mut(), r_alpha.as_ref()) {
                    w.write(&r.render(last).rgba).unwrap_or_else(|e| fail(e));
                }
            }
        }
    }
    for w in [w_min, w_alpha, w_pip].into_iter().flatten() {
        w.finish().unwrap_or_else(|e| fail(e));
    }
    // the sound of the source under the panorama video
    if let (true, Some(p)) = (o.has("audio"), o.s("pip")) {
        if let Err(e) = reco_minimap::tools::render_video::add_audio(p, input, t_start, (last_t - t_start).max(0.0) + 1.0 / info.fps) {
            eprintln!("{e}");
        }
    }
    if let Some(mut j) = jsonl {
        let _ = j.flush();
        drop(j);
        if let Some(p) = o.s("json") {
            if let Err(e) = reco_minimap::tools::scoreboard::apply_board_file(std::path::Path::new(p), &board_course, board_home) {
                eprintln!("{e}");
            }
            if let Some(c) = &board_course.shot {
                if let Err(e) = reco_minimap::tools::scoreboard::apply_shot_file(std::path::Path::new(p), c) {
                    eprintln!("{e}");
                }
            }
        }
        // a video can look back: numbers along whole tracklets
        if numbers.is_some() && !o.has("no-backfill") {
            if let Some(p) = o.s("json") {
                match settle_numbers(p, &mm, &squads, &profile) {
                    Ok(()) => {}
                    Err(e) => eprintln!("{}", tr!("Nummern-Ergänzung übersprungen: {e}", "Number propagation skipped: {e}", "Propagation des numéros ignorée : {e}", "Propagación de dorsales omitida: {e}")),
                }
            }
        }
    }
    if let (Some(p), true) = (o.s("json"), o.s("scoreboard").is_some()) {
        settle_columns(o, p, &profile);
    }
    if let Some(mut w) = dets_out {
        let _ = w.flush();
        drop(w);
        // the numbers read tell which team a player is in: were the shirt colours right?
        if let Some(text) = dets_path.as_deref().filter(|_| numbers.is_some()).and_then(|p| std::fs::read_to_string(p).ok()) {
            let of = |t| squads.iter().filter(|s| s.0 == t).map(|s| s.1).collect::<Vec<u8>>();
            if let Some(c) = shirt_check_file(&text, home, away, &of(reco_minimap::team::Team::Home), &of(reco_minimap::team::Team::Away)) {
                say_shirt_check(&c, home, away, false);
            }
        }
    }
    if let (true, Some(d), Some(j)) = (o.has("players"), dets_path.as_deref(), o.s("json")) {
        let applied = settle_players(o, input, d, j, &profile, &cal, &squads, (home, away), (&info, every as u32, t_start, t_duration(o)));
        if o.s("dets").is_none() {
            let _ = std::fs::remove_file(d);
        }
        if applied {
            // the minimaps drawn during the run still show the numbers of the live vote
            let mut outs = Vec::new();
            if let Some(p) = o.s("minimap") {
                outs.push((p, Renderer::with_profile(r_min_theme.clone(), profile.clone()), &codec));
            }
            let prores = Codec::ProRes4444;
            if let Some(p) = o.s("alpha") {
                let mut th = r_min_theme.clone();
                th.background_alpha = (o.f("alpha-bg", 0.0).clamp(0.0, 1.0) * 255.0) as u8;
                outs.push((p, Renderer::with_profile(th, profile.clone()), &prores));
            }
            redraw_minimaps(j, outs, map_fps, if smooth { every as u32 } else { 1 });
            if o.s("pip").is_some() {
                eprintln!("{}", tr!("Hinweis: Das Panorama-Video zeigt noch die Nummern von vorher. Neu erstellen: reco-minimap render {j} --video … --pip …", "Note: the panorama video still shows the earlier numbers. To make it again: reco-minimap render {j} --video … --pip …", "Remarque : la vidéo panoramique montre encore les anciens numéros. La refaire : reco-minimap render {j} --video … --pip …", "Nota: el vídeo panorámico aún muestra los dorsales anteriores. Para rehacerlo: reco-minimap render {j} --video … --pip …"));
            }
        }
    }
    if let (Some(ts), Some(p)) = (tsim, o.s("ticker-json")) {
        ts.write(std::path::Path::new(p), input, o.s("ticker-export").map(std::path::Path::new)).unwrap_or_else(|e| fail(e));
        eprintln!("{}
  -> {p}", ts.summary_line());
    }
    let _ = Vec2::default();
    if numbers.is_some() {
        eprintln!("{}", tr!("Nummernlesen: {:.1} ms pro Bild", "Number reading: {:.1} ms per frame", "Lecture des numéros : {:.1} ms par image", "Lectura de dorsales: {:.1} ms por imagen", per(d_ocr)));
    }
    if let Some(path)=o.s("metrics") {
        let metrics=serde_json::json!({"schema":1,"frames":done,"source_start":t_start,"source_end":t_start+done as f64*every as f64/info.fps,"wall_seconds":total_started.elapsed().as_secs_f64(),"analysis_seconds":t0.elapsed().as_secs_f64(),"initialization_seconds":t0.duration_since(total_started).as_secs_f64(),"decode_seconds":d_decode.as_secs_f64(),"preprocess_seconds":model.t_prep.as_secs_f64(),"inference_seconds":model.t_infer.as_secs_f64(),"tracking_seconds":d_track.as_secs_f64(),"ocr_seconds":d_ocr.as_secs_f64(),"output_seconds":d_out.as_secs_f64(),"tiles":tiles_run,"adaptive":adaptive,"workers":model.workers(),"batch":model.batch});
        std::fs::write(path,serde_json::to_string_pretty(&metrics).unwrap()).unwrap_or_else(|e|fail(e));
    }

}

// ---------------------------------------------------------------- record + replay

/// One line of a detections file: `{"t": seconds, "d": [[class, conf, cx, cy, w, h, [r,g,b] | null], ...]}`
/// (class 0 ball, 1 player, 2 referee; box in normalized panorama coordinates; torso colour as sampled).
fn dets_json(t: f64, dets: &[Det]) -> serde_json::Value {
    // shortest decimal that reads back as the same f32: a replay then reproduces the run exactly
    let r = |v: f32| v.to_string().parse::<f64>().unwrap_or(v as f64);
    let rows: Vec<serde_json::Value> = dets
        .iter()
        .map(|d| {
            let c = match d.class { Class::Ball => 0, Class::Player => 1, Class::Referee => 2 };
            serde_json::json!([c, r(d.conf), r(d.cx), r(d.cy), r(d.w), r(d.h), d.color])
        })
        .collect();
    serde_json::json!({"t": t, "d": rows})
}

fn dets_from_json(v: &serde_json::Value) -> Option<(f64, Vec<Det>)> {
    let t = v["t"].as_f64()?;
    let mut out = Vec::new();
    for row in v["d"].as_array()? {
        let f = |i: usize| row[i].as_f64().map(|x| x as f32);
        let class = match row[0].as_u64()? { 0 => Class::Ball, 1 => Class::Player, 2 => Class::Referee, _ => return None };
        let mut d = Det::new(class, f(1)?, f(2)?, f(3)?, f(4)?, f(5)?);
        if let Some(c) = row[6].as_array().filter(|c| c.len() == 3) {
            d.color = Some([c[0].as_u64()? as u8, c[1].as_u64()? as u8, c[2].as_u64()? as u8]);
        }
        out.push(d);
    }
    Some((t, out))
}

/// Keep what the players in view look like: twice a second, and whenever a number was read (the
/// numbers teach which look is whose). Returns the records for the detections file.
fn see_players(mm: &mut Minimap, frame: &reco_minimap::tools::video::Frame, t: f64, readings: &[serde_json::Value], last: &mut HashMap<u32, f64>) -> Vec<serde_json::Value> {
    let read: Vec<u64> = readings.iter().filter_map(|r| r["id"].as_u64()).collect();
    let due: Vec<(u32, reco_minimap::tracker::BBox)> = mm
        .tracker()
        .tracks()
        .iter()
        .filter(|tr| !tr.referee && (tr.last_seen - t).abs() < 1e-6)
        .filter(|tr| read.contains(&(tr.id as u64)) || last.get(&tr.id).is_none_or(|l| t - l >= 0.5 || t < *l))
        .filter_map(|tr| Some((tr.id, tr.bbox?)))
        .collect();
    let (w, h) = (frame.w as f32, frame.h as f32);
    let mut out = Vec::new();
    for (id, b) in due {
        // a little narrower than the box: less floor, fewer neighbours
        let (hw, hh) = (0.375 * b.w * w, 0.5 * b.h * h);
        let (cw, ch, rgb) = frame.crop_rgb((b.cx * w - hw) as i64, (b.cy * h - hh + 2.0) as i64, (b.cx * w + hw) as i64, (b.cy * h + hh - 2.0) as i64);
        let Some(d) = reco_minimap::look::describe(cw, ch, &rgb) else { continue };
        last.insert(id, t);
        mm.add_look(id, d);
        if let Some(tr) = mm.tracker().tracks().iter().find(|x| x.id == id) {
            out.push(reco_minimap::tools::cache::record_look(tr, &d));
        }
    }
    out
}

/// All players of both squads, or nothing unless both squad lists are known.
fn squads_of(c: &Config) -> Vec<(reco_minimap::team::Team, u8)> {
    use reco_minimap::team::Team;
    if c.roster_home.is_empty() || c.roster_away.is_empty() {
        return Vec::new();
    }
    c.roster_home.iter().map(|n| (Team::Home, *n)).chain(c.roster_away.iter().map(|n| (Team::Away, *n))).collect()
}

/// Numbers of a finished video: with both squads known, decided for the whole game at once;
/// otherwise carried along each tracklet.
fn settle_numbers(path: &str, mm: &Minimap, squads: &[(reco_minimap::team::Team, u8)], profile: &SportProfile) -> Result<(), String> {
    use reco_minimap::tools::backfill;
    let p = std::path::Path::new(path);
    if squads.is_empty() {
        let n = backfill::backfill_file(p, Some((profile.team_size, profile.field.length as f64, profile.field.width as f64)))?;
        if n > 0 {
            eprintln!("{}", tr!("Nummern entlang der Spuren ergänzt: {n} Einträge", "Numbers propagated along tracklets: {n} entries", "Numéros propagés le long des pistes : {n} entrées", "Dorsales propagados a lo largo de las pistas: {n} entradas"));
        }
        return Ok(());
    }
    // numbers read, plus what the players look like (learnt from the clear numbers of this game)
    let mut evidence = mm.readings().to_vec();
    evidence.extend(reco_minimap::look::readings(mm.looks(), mm.readings()));
    evidence.sort_by(|a, b| a.t.total_cmp(&b.t));
    let (n, all) = backfill::resolve_file(p, &evidence, squads)?;
    let pc = 100.0 * n as f64 / all.max(1) as f64;
    eprintln!("{}", tr!("Nummern über das ganze Spiel aufgelöst: {pc:.0} % der Spieler-Einträge belegt, der Rest bleibt offen", "Numbers settled over the whole game: {pc:.0} % of the player entries backed by readings, the rest stays open", "Numéros résolus sur tout le match : {pc:.0} % des entrées de joueurs confirmées, le reste demeure ouvert", "Dorsales resueltos en todo el partido: {pc:.0} % de las entradas de jugadores confirmadas, el resto queda abierto"));
    Ok(())
}

fn shirt_check_file(text: &str, home: [u8; 3], away: [u8; 3], squad_home: &[u8], squad_away: &[u8]) -> Option<reco_minimap::tools::cache::ShirtCheck> {
    if squad_home.is_empty() || squad_away.is_empty() {
        return None;
    }
    let frames = text.lines().skip(1).filter(|l| l.contains("\"probs\"")).filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok());
    reco_minimap::tools::cache::shirt_check(frames, home, away, squad_home, squad_away)
}

/// Basketball: do the columns of the scoreboard belong to the teams as set? Corrects the result (`true`: exchanged).
fn settle_columns(o: &Opts, path: &str, profile: &SportProfile) -> bool {
    if profile.id != "basketball" || profile.goals.len() != 2 {
        return false;
    }
    let keep = o.has("keep-columns");
    match reco_minimap::tools::board_teams::settle_file(std::path::Path::new(path), [profile.goals[0], profile.goals[1]], keep) {
        Ok(c) if c.wrong() => {
            let (n, all) = (c.swapped, c.swapped + c.as_set);
            eprintln!("{}", tr!("ACHTUNG Anzeigetafel: Bei {n} von {all} Körben standen die Teams so, als gehörten die beiden Punktespalten andersherum.", "WARNING scoreboard: before {n} of {all} baskets the teams stood as if the two score columns were the other way round.", "ATTENTION tableau d'affichage : avant {n} paniers sur {all}, les équipes étaient placées comme si les deux colonnes de points étaient inversées.", "ATENCIÓN marcador: antes de {n} de {all} canastas los equipos estaban colocados como si las dos columnas de puntos estuvieran al revés."));
            eprintln!("{}", if keep {
                trs!("Die Einstellung bleibt (--keep-columns). Bitte in der Kalibrierung der Tafel prüfen, auf welcher Seite Heim steht.", "The setting stays (--keep-columns). Please check in the board calibration which side is home.", "Le réglage est conservé (--keep-columns). Vérifiez dans le calibrage du tableau de quel côté se trouve le domicile.", "El ajuste se mantiene (--keep-columns). Comprueba en la calibración del marcador en qué lado está el local.")
            } else {
                trs!("Heim und Gast sind im Ergebnis getauscht (--keep-columns behält die Einstellung). Bitte auch in der Kalibrierung der Tafel ändern.", "Home and away are exchanged in the result (--keep-columns keeps the setting). Please change it in the board calibration, too.", "Domicile et extérieur sont échangés dans le résultat (--keep-columns garde le réglage). Modifiez-le aussi dans le calibrage du tableau.", "Local y visitante se han intercambiado en el resultado (--keep-columns mantiene el ajuste). Cámbialo también en la calibración del marcador.")
            });
            !keep
        }
        Ok(_) => false,
        Err(e) => {
            eprintln!("{e}");
            false
        }
    }
}

fn say_shirt_check(c: &reco_minimap::tools::cache::ShirtCheck, home: [u8; 3], away: [u8; 3], fixed: bool) {
    if !c.wrong() {
        return;
    }
    use reco_minimap::tools::colors::hex;
    let (now, new, h0, a0, h, a) = (c.now * 100.0, c.measured * 100.0, hex(home), hex(away), hex(c.home), hex(c.away));
    eprintln!("{}", tr!("ACHTUNG Trikotfarben: {h0} / {a0} passen nur bei {now:.0} % der sicher gelesenen Nummern zum Team, gemessen sind {h} / {a} ({new:.0} %).", "WARNING shirt colours: {h0} / {a0} match the team for only {now:.0} % of the clearly read numbers; measured are {h} / {a} ({new:.0} %).", "ATTENTION couleurs des maillots : {h0} / {a0} ne correspondent à l'équipe que pour {now:.0} % des numéros lus clairement ; mesurées : {h} / {a} ({new:.0} %).", "ATENCIÓN colores de camiseta: {h0} / {a0} coinciden con el equipo solo en el {now:.0} % de los dorsales leídos con claridad; medidos: {h} / {a} ({new:.0} %)."));
    if fixed {
        eprintln!("{}", trs!("Es wird mit den gemessenen Farben gerechnet (--keep-colors behält die eingestellten).", "The measured colours are used (--keep-colors keeps the ones set).", "Les couleurs mesurées sont utilisées (--keep-colors garde celles réglées).", "Se usan los colores medidos (--keep-colors mantiene los configurados)."));
    } else {
        eprintln!("{}", trs!("Farben im Projekt korrigieren und die Auswertung mit `replay` neu rechnen (ohne Video, Sekunden).", "Correct the colours in the project and compute the result again with `replay` (no video, seconds).", "Corriger les couleurs dans le projet et recalculer avec `replay` (sans vidéo, quelques secondes).", "Corrige los colores en el proyecto y vuelve a calcular con `replay` (sin vídeo, segundos)."));
    }
}

/// Tracking, ball and situations from recorded detections: everything after the detector, without the video.
/// Thresholds can only be raised above the ones used while recording, so record with low ones to compare.
/// `render result.jsonl --video V [--track out.mp4] [--pip out.mp4]`: new videos from a finished
/// analysis - autotrack (16:9, follows the play) and/or the panorama with the minimap - with the
/// scoreboard and watermark of `--overlay '<json>'` and the sound of the source with `--audio`.
fn cmd_render(o: &Opts, result: &str) {
    use reco_minimap::tools::render_video as rv;
    let video = o.s("video").unwrap_or_else(|| fail(trs!("--video fehlt (das Quellvideo der Analyse)", "--video is missing (the source video of the analysis)", "--video manquant (la vidéo source de l'analyse)", "falta --video (el vídeo de origen del análisis)")));
    let (track, pip) = (o.s("track"), o.s("pip"));
    if track.is_none() && pip.is_none() {
        fail::<()>(trs!("kein Ausgang gewählt: --track und/oder --pip", "no output chosen: --track and/or --pip", "aucune sortie choisie : --track et/ou --pip", "no se ha elegido ninguna salida: --track y/o --pip"));
    }
    let info = video::probe(video).unwrap_or_else(|e| fail(e));
    let (cal, profile) = load_court(o.s("court").unwrap_or_else(|| fail(trs!("--court court.json fehlt", "--court court.json is missing", "--court court.json manquant", "falta --court court.json"))));
    let projector = cal.projector().unwrap_or_else(|| fail(trs!("court.json: Homographie nicht lösbar", "court.json: the homography cannot be solved", "court.json : l'homographie ne peut pas être résolue", "court.json: no se puede resolver la homografía")));
    let teams = read_teams(o);
    let (home, away) = (o.s("draw-home").and_then(parse_hex).unwrap_or(teams.home), o.s("draw-away").and_then(parse_hex).unwrap_or(teams.away));
    let theme = Theme { px_per_m: Renderer::default_px_per_m(&profile), home, away, min_alpha: o.f("min-alpha", 0.8) as f32, show_numbers: o.has("numbers"), keeper_stripes: !o.has("no-stripes"), home_keeper: o.s("draw-home-gk").and_then(parse_hex), away_keeper: o.s("draw-away-gk").and_then(parse_hex), show_referees: !o.has("hide-referees"), ..Theme::default() };
    let ov: serde_json::Value = o.s("overlay").map(|j| serde_json::from_str(j).unwrap_or_else(|e| fail(format!("--overlay: {e}")))).unwrap_or(serde_json::json!({}));
    let overlay = reco_minimap::tools::overlay::Overlay::from_json(&ov, ["", ""], [home, away]);
    if overlay.scoreboard.is_some() && !reco_minimap::tools::overlay::has_font() {
        eprintln!("{}", trs!("Hinweis: keine Systemschrift gefunden – das Scoreboard zeigt nur Ziffern (RECO_FONT=<datei.ttf> setzt eine Schrift).", "Note: no system font found – the scoreboard shows digits only (RECO_FONT=<file.ttf> sets a font).", "Remarque : aucune police système trouvée – le tableau n'affiche que les chiffres (RECO_FONT=<fichier.ttf> définit une police).", "Nota: no se encontró ninguna fuente del sistema; el marcador solo muestra cifras (RECO_FONT=<archivo.ttf> define una fuente)."));
    }
    // baskets confirmed in a live replay: they make the score of the scoreboard
    let manual = std::fs::read_to_string(rv::baskets_path(std::path::Path::new(result))).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .map(|v| (v["events"].as_array().cloned().unwrap_or_default(), v["replace"].as_bool() == Some(true)))
        .filter(|m| !m.0.is_empty());
    let size = o.s("track-size").and_then(|s| s.split_once('x')).and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))).unwrap_or((1920, 1080));
    let p = rv::Params {
        result, video, info: &info, profile, projector: Box::new(projector), theme, overlay, manual, track, pip, track_size: size,
        zoom: o.f("zoom", 0.8) as f32, minimap: !o.has("no-minimap"), audio: o.has("audio"), codec: Codec::H264(o.s("vcodec").unwrap_or("auto").to_string()),
        span: clock_opt(o, "start").map(|a| (a, t_duration(o).map(|d| a + d).unwrap_or(f64::MAX))),
    };
    let mut ticker = progress::Throttle::new(std::time::Duration::from_millis(500));
    match rv::render(p, |f, m| ticker.report(Some(f), None, m)) {
        Ok(outs) => {
            progress::report(Some(1.0), None, "");
            for p in outs {
                println!("{}", tr!("Video: {p}", "video: {p}", "vidéo : {p}", "vídeo: {p}"));
            }
        }
        Err(e) => fail(e),
    }
}

fn cmd_simulate(o: &Opts, result: &str) {
    use reco_minimap::tools::{live, simulate as sim};
    let (_cal, profile) = load_court(o.s("court").unwrap_or_else(|| fail(trs!("--court court.json fehlt", "--court court.json is missing", "--court court.json manquant", "falta --court court.json"))));
    let teams = read_teams(o);
    let (home, away) = (o.s("draw-home").and_then(parse_hex).unwrap_or(teams.home), o.s("draw-away").and_then(parse_hex).unwrap_or(teams.away));
    let overlay_cfg: serde_json::Value = o.s("overlay").and_then(|j| serde_json::from_str(j).ok()).unwrap_or(serde_json::Value::Null);
    let ticker = ticker_cfg(o, &profile.id);
    let hub = live::Hub::with_ticker(serde_json::json!({"home": hex(home), "away": hex(away), "referee": "#000000", "hide_referees": o.has("hide-referees"), "ball": "#ff8c00", "floor": "#262c34", "linecolor": "#e1e4e8",
        "overlay": overlay_cfg, "sport": profile.id, "numbers": o.has("numbers"), "replay": true, "field": [profile.field.length, profile.field.width], "lines": profile.lines.iter().map(|pl| pl.iter().map(|p| [(p.x * 100.0).round() / 100.0, (p.y * 100.0).round() / 100.0]).collect::<Vec<_>>()).collect::<Vec<_>>()}).to_string(), Some(ticker));
    let roster = |k: &str| o.s(k).map(parse_roster).unwrap_or_default().iter().map(|&n| n as u64).collect::<Vec<_>>();
    if let Some(k) = o.s("pick-key") {
        if !hub.enable_picks(k, roster("roster-home"), roster("roster-away")) {
            fail::<()>(trs!("--pick-key: mindestens 16 Buchstaben/Ziffern", "--pick-key: at least 16 letters/digits", "--pick-key : au moins 16 lettres/chiffres", "--pick-key: al menos 16 letras/cifras"));
        }
    }
    let host = o.s("host").unwrap_or("127.0.0.1").to_string();
    let addr = live::shown_addr(&live::serve(hub.clone(), &host, o.u("port", 8765) as u16).unwrap_or_else(|e| fail(e)));
    eprintln!("{}", tr!("\nNachspielen: http://{addr}/  ·  Scoreboard (OBS): http://{addr}/scoreboard  ·  Ticker: http://{addr}/ticker", "\nReplay: http://{addr}/  ·  scoreboard (OBS): http://{addr}/scoreboard  ·  ticker: http://{addr}/ticker", "\nRejeu : http://{addr}/  ·  tableau (OBS) : http://{addr}/scoreboard  ·  fil : http://{addr}/ticker", "\nRepetición: http://{addr}/  ·  marcador (OBS): http://{addr}/scoreboard  ·  resumen: http://{addr}/ticker"));
    if let Some(k) = o.s("pick-key") {
        eprintln!("{}", tr!("Handy: http://{addr}/pick?key={k}", "Phone: http://{addr}/pick?key={k}", "Téléphone : http://{addr}/pick?key={k}", "Móvil: http://{addr}/pick?key={k}"));
    }
    let mode = match o.s("mode").unwrap_or("auto") {
        "board" => Some(sim::Mode::Board),
        "attempts" => Some(sim::Mode::Attempts),
        _ => None,
    };
    let p = sim::Params { result, goals: profile.goals.clone(), speed: o.f("speed", 1.0), from: clock_opt(o, "from"), mode, baskets: reco_minimap::tools::render_video::baskets_path(std::path::Path::new(result)) };
    let mut ticker = progress::Throttle::new(std::time::Duration::from_millis(500));
    match sim::run(hub, p, |f, m| ticker.report(Some(f), None, m)) {
        Ok(n) => {
            progress::report(Some(1.0), None, "");
            println!("{}", tr!("{n} Körbe bestätigt", "{n} baskets confirmed", "{n} paniers confirmés", "{n} canastas confirmadas"));
        }
        Err(e) => fail(e),
    }
}

/// `clean-plate <video> [--frames 25] [--model DIR] --out plate.png`: the empty hall - the median of
/// moments spread over the video (players found by the model are left out).
fn cmd_clean_plate(o: &Opts, input: &str) {
    let info = open_info(o, input);
    let out = o.s("out").unwrap_or_else(|| fail(trs!("--out plate.png fehlt", "--out plate.png is missing", "--out plate.png manquant", "falta --out plate.png")));
    let n = o.u("frames", 25).clamp(5, 60) as usize;
    let t0 = Instant::now();
    let plate = clean_plate(o, input, &info, n);
    std::fs::write(out, plate.png().unwrap_or_else(|e| fail(e))).unwrap_or_else(|e| fail(format!("{out}: {e}")));
    eprintln!("{}", tr!("Freie Sicht aus {n} Bildern in {:.0} s: {out}", "Clear view from {n} frames in {:.0} s: {out}", "Vue dégagée à partir de {n} images en {:.0} s : {out}", "Vista despejada de {n} imágenes en {:.0} s: {out}", t0.elapsed().as_secs_f64()));
}

/// A clear view from a live picture: one frame every 2 s, `n` of them, then the median (and the
/// newest frame as the original).
fn live_plate(input: &str, info: &video::VideoInfo, n: usize) -> (video::Frame, video::Frame) {
    if info.w == 0 {
        fail::<()>(trs!("--size WxH angeben, z.B. --size 1920x1080 (Live-Quellen werden nicht vorab geprüft)", "pass --size WxH, e.g. --size 1920x1080 (live sources are not probed beforehand)", "indiquer --size LxH, p. ex. --size 1920x1080 (les sources en direct ne sont pas analysées au préalable)", "indica --size AnxAl, p. ej. --size 1920x1080 (las fuentes en directo no se analizan antes)"));
    }
    let every = (info.fps * 2.0).round().max(1.0) as u32;
    let mut reader = video::FrameReader::open(input, info, 0.0, None, every).unwrap_or_else(|e| fail(e));
    let mut frames = Vec::with_capacity(n);
    while frames.len() < n {
        if progress::stop_requested() && frames.len() >= 5 {
            break;
        }
        let Some(f) = reader.next() else { break };
        frames.push(f);
        let k = frames.len();
        progress::report(Some(k as f64 / n as f64), None, &tr!("Live-Bild wird freier: {k} von {n} (noch ~{} s)", "Clearing the live picture: {k} of {n} (~{} s left)", "Image en direct dégagée : {k} sur {n} (~{} s restantes)", "Despejando la imagen en directo: {k} de {n} (quedan ~{} s)", (n - k) * 2));
    }
    if frames.len() < 3 {
        fail::<()>(trs!("zu wenige Bilder von der Live-Quelle", "too few frames from the live source", "trop peu d'images de la source en direct", "muy pocas imágenes de la fuente en directo"));
    }
    let plate = video::median_plate(&frames, None);
    (plate, frames.pop().unwrap())
}

/// The pixels of `f` covered by people (players, referees - anyone the model finds), with a margin
/// and the shadow at the feet.
fn player_mask(model: &mut RfDetr, tiles: &[reco_minimap::detect::Tile], f: &video::Frame) -> Vec<bool> {
    let mut m = vec![false; f.w * f.h];
    let dets = model.detect(f, tiles).unwrap_or_default();
    for d in dets.iter().filter(|d| d.class != Class::Ball) {
        let (mx, my) = (d.w * 0.15 + 2.0, d.h * 0.08 + 2.0);
        let x0 = (d.cx - d.w / 2.0 - mx).max(0.0) as usize;
        let x1 = ((d.cx + d.w / 2.0 + mx) as usize).min(f.w);
        let y0 = (d.cy - d.h / 2.0 - my).max(0.0) as usize;
        let y1 = ((d.cy + d.h / 2.0 + my + d.h * 0.08) as usize).min(f.h);
        for y in y0..y1 {
            m[y * f.w + x0.min(x1)..y * f.w + x1].fill(true);
        }
    }
    m
}

/// The clear view of `input` from `n` moments (with the model's player boxes left out when
/// `--model` is given), reporting progress.
fn clean_plate(o: &Opts, input: &str, info: &video::VideoInfo, n: usize) -> video::Frame {
    let times = video::plate_times(info, n);
    let done = std::sync::atomic::AtomicUsize::new(0);
    let frames = std::thread::scope(|sc| {
        let h = sc.spawn(|| video::grab_many(input, info, &times, &done));
        let mut prog = progress::Throttle::new(std::time::Duration::from_millis(400));
        while !h.is_finished() {
            let k = done.load(std::sync::atomic::Ordering::SeqCst);
            prog.report(Some(k as f64 / n as f64 * 0.8), None, &tr!("Freie Sicht: Bild {k} von {n}", "Clear view: frame {k} of {n}", "Vue dégagée : image {k} sur {n}", "Vista despejada: imagen {k} de {n}"));
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        h.join().unwrap()
    }).unwrap_or_else(|e| fail(e));
    let masks: Option<Vec<Vec<bool>>> = o.s("model").map(|_| {
        let mut model = load_model(o);
        let tiles = plan(o, info);
        frames.iter().enumerate().map(|(k, f)| {
            progress::report(Some(0.8 + 0.15 * k as f64 / frames.len() as f64), None, &tr!("Freie Sicht: Spieler ausblenden {}/{}", "Clear view: hiding players {}/{}", "Vue dégagée : masquer les joueurs {}/{}", "Vista despejada: ocultando jugadores {}/{}", k + 1, frames.len()));
            player_mask(&mut model, &tiles, f)
        }).collect()
    });
    progress::report(Some(0.95), None, trs!("Freie Sicht: Median", "Clear view: median", "Vue dégagée : médiane", "Vista despejada: mediana"));
    video::median_plate(&frames, masks.as_deref())
}

/// `players <video> --dets d.jsonl --into result.jsonl --court … --teams … --roster-home … --roster-away …`:
/// who is who on the minimap, for a finished result ([`reco_minimap::tools::players`]).
fn cmd_players(o: &Opts, input: &str) {
    let missing = |k: &str| fail::<&str>(tr!("{k} fehlt", "{k} is missing", "{k} manquant", "falta {k}"));
    let dets = o.s("dets").unwrap_or_else(|| missing("--dets"));
    let result = o.s("into").unwrap_or_else(|| missing("--into"));
    let (cal, profile) = load_court(o.s("court").unwrap_or_else(|| missing("--court court.json")));
    let head: serde_json::Value = std::fs::File::open(dets).ok().and_then(|f| std::io::BufRead::lines(std::io::BufReader::new(f)).next()?.ok()).and_then(|l| serde_json::from_str(&l).ok()).unwrap_or_default();
    let info = open_info(o, input);
    let teams = read_teams(o);
    let squad = |k: &str, h: &str| o.s(k).or_else(|| head["config"][h].as_str()).map(parse_roster).unwrap_or_default();
    let squads: Vec<(Team, u8)> = squad("roster-home", "roster_home").into_iter().map(|n| (Team::Home, n)).chain(squad("roster-away", "roster_away").into_iter().map(|n| (Team::Away, n))).collect();
    let every = head["every"].as_u64().unwrap_or(1).max(1) as u32;
    if settle_players(o, input, dets, result, &profile, &cal, &squads, (teams.home, teams.away), (&info, every, head["start"].as_f64().unwrap_or(0.0), None)) {
        if let Some(p) = o.s("minimap") {
            let theme = Theme { px_per_m: o.s("scale").and_then(|v| v.parse().ok()).unwrap_or_else(|| Renderer::default_px_per_m(&profile)), home: o.s("draw-home").and_then(parse_hex).unwrap_or(teams.home), away: o.s("draw-away").and_then(parse_hex).unwrap_or(teams.away), min_alpha: o.f("min-alpha", 0.8) as f32, show_numbers: true, show_referees: !o.has("hide-referees"), ..Theme::default() };
            let codec = Codec::H264(o.s("vcodec").unwrap_or("auto").to_string());
            redraw_minimaps(result, vec![(p, Renderer::with_profile(theme, profile.clone()), &codec)], info.fps, every);
        }
    } else {
        std::process::exit(2);
    }
}

/// Runs the assignment and says what came of it; `true` if the result was improved.
#[allow(clippy::too_many_arguments)]
fn settle_players(o: &Opts, input: &str, dets: &str, result: &str, profile: &SportProfile, cal: &CourtCalib, squads: &[(Team, u8)], shirts: ([u8; 3], [u8; 3]), (info, every, start, duration): (&VideoInfo, u32, f64, Option<f64>)) -> bool {
    use reco_minimap::tools::players;
    let Some(projector) = cal.projector() else { return false };
    let t0 = Instant::now();
    let job = players::Job { dets: std::path::Path::new(dets), result: std::path::Path::new(result), profile, projector: &projector, squads, shirts, threads: o.u("threads", 0), effort: o.f("effort", 1.0).clamp(0.01, 3.0) };
    let mut cutter = |list: &[players::Want], put: &mut dyn FnMut(usize, &[u8]) -> Result<(), String>| -> Result<(), String> {
        let mut reader = FrameReader::open(input, info, start, duration, every)?;
        let (mut frame, mut k) = (0u32, 0usize);
        while k < list.len() {
            let Some(f) = reader.next() else { break };
            let n = list[k..].partition_point(|w| w.frame <= frame);
            for (i, w) in list[k..k + n].iter().enumerate() {
                put(k + i, &players::cut(&f, w))?;
            }
            k += n;
            frame += 1;
        }
        Ok(())
    };
    let mut ticker = progress::Throttle::new(std::time::Duration::from_millis(500));
    let mut last = String::new();
    let rep = players::run(&job, &mut cutter, &mut |p, m| {
        ticker.report(Some(p), None, m);
        if m != last {
            last = m.to_string();
            eprintln!("{m}");
        }
        !progress::stop_requested()
    });
    match rep {
        Ok(r) => {
            let right = 100.0 * r.right as f64 / r.answered.max(1) as f64;
            if !r.line_ups {
                eprintln!("{}", trs!("Ohne gelesene Spieluhr sind die Aufstellungen unbekannt: Jeder aus dem Kader kommt jederzeit in Frage.", "Without a game clock the line-ups are unknown: everybody in the squad is possible at any time.", "Sans horloge lue, les compositions sont inconnues : tout l'effectif est possible à tout moment.", "Sin reloj de juego leído, las alineaciones se desconocen: cualquiera de la plantilla es posible en todo momento."));
            }
            eprintln!("{}", tr!("Kontrolle an {} verdeckten Nummern-Lesungen: {} beantwortet, davon {right:.0} % richtig ({:.0} s)", "Check on {} hidden number readings: {} answered, {right:.0} % of them right ({:.0} s)", "Contrôle sur {} lectures de numéros masquées : {} réponses, dont {right:.0} % justes ({:.0} s)", "Control con {} lecturas de dorsales ocultas: {} respondidas, {right:.0} % correctas ({:.0} s)", r.asked, r.answered, t0.elapsed().as_secs_f64()));
            if r.applied {
                eprintln!("{}", tr!("Im laufenden Spiel tragen im Mittel {:.1} (Heim) und {:.1} (Gast) Spieler eine Nummer.", "During play {:.1} (home) and {:.1} (away) players carry a number on average.", "En jeu, {:.1} (domicile) et {:.1} (extérieur) joueurs portent un numéro en moyenne.", "Durante el juego llevan dorsal de media {:.1} (local) y {:.1} (visitante) jugadores.", r.shown[0], r.shown[1]));
            } else {
                eprintln!("{}", trs!("Das ist zu unsicher – das Ergebnis bleibt, wie es war.", "That is too uncertain – the result stays as it was.", "C'est trop incertain – le résultat reste inchangé.", "Es demasiado inseguro: el resultado queda como estaba."));
            }
            r.applied
        }
        Err(e) => {
            eprintln!("{}", tr!("Spieler-Zuordnung übersprungen: {e}", "Player assignment skipped: {e}", "Attribution des joueurs ignorée : {e}", "Asignación de jugadores omitida: {e}"));
            false
        }
    }
}

/// Minimap videos anew from a result.
fn redraw_minimaps(result: &str, outs: Vec<(&str, Renderer, &Codec)>, fps: f64, steps: u32) {
    if outs.is_empty() {
        return;
    }
    let mut w: Vec<(Renderer, FrameWriter)> = outs
        .into_iter()
        .map(|(p, r, codec)| {
            let (a, b) = r.size();
            let f = FrameWriter::open(p, a, b, fps, true, codec).unwrap_or_else(|e| fail(e));
            (r, f)
        })
        .collect();
    let text = trs!("Minimap wird neu gezeichnet …", "Drawing the minimap again …", "La minimap est redessinée …", "Dibujando de nuevo el minimapa …");
    let mut ticker = progress::Throttle::new(std::time::Duration::from_millis(500));
    reco_minimap::tools::render_video::minimap(result, &mut w, steps, |p| ticker.report(Some(p), None, text)).unwrap_or_else(|e| fail(e));
    for (_, f) in w {
        f.finish().unwrap_or_else(|e| fail(e));
    }
}

fn cmd_replay(o: &Opts, path: &str) {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| fail(format!("{path}: {e}")));
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let head: serde_json::Value = lines.next().and_then(|l| serde_json::from_str(l).ok()).filter(|v: &serde_json::Value| v["reco_minimap_dets"].as_u64() == Some(1)).unwrap_or_else(|| fail(tr!("{path}: keine Erkennungs-Datei (erzeugen mit `run … --dets <datei>`)", "{path}: not a detections file (create one with `run … --dets <file>`)", "{path} : ce n'est pas un fichier de détections (en créer un avec `run … --dets <fichier>`)", "{path}: no es un archivo de detecciones (créalo con `run … --dets <archivo>`)")));
    if head["evidence_schema"].as_u64().unwrap_or(0)>1 {fail::<()>(trs!("Erkennungs-Datei aus einer neueren Version – bitte Reco Minimap aktualisieren", "Detections file from a newer version – please update Reco Minimap", "Fichier de détections d'une version plus récente – mettre à jour Reco Minimap", "Archivo de detecciones de una versión más reciente: actualiza Reco Minimap"));}
    let rate = head["fps"].as_f64().unwrap_or(25.0) / head["every"].as_f64().unwrap_or(1.0).max(1.0);
    let rec = |k: &str| head["thr"][k].as_f64().unwrap_or(0.0) as f32;
    let thr_ball=o.s("thr-ball").map(|_|o.f("thr-ball",rec("ball") as f64) as f32).unwrap_or(rec("ball"));
    let high=o.s("thr-player").map(|_|thr_players(o).1).unwrap_or(head["thr"]["player_high"].as_f64().map(|n|n as f32).unwrap_or(thr_players(o).1));
    let low=o.s("thr-player-low").or(o.s("thr-player")).and_then(|s|s.parse::<f32>().ok()).unwrap_or(rec("player")).min(high);
    let thr_player=low;
    let thr_ref=o.f("thr-ref",rec("referee") as f64) as f32;
    for (name, want, have) in [("--thr-ball", thr_ball, rec("ball")), ("--thr-player(-low)", thr_player, rec("player")), ("--thr-ref", thr_ref, rec("referee"))] {
        if want < have - 1e-6 {
            eprintln!("{}", tr!("Hinweis: {name} {want} liegt unter der Aufnahme-Schwelle {have}; es gilt {have}.", "Note: {name} {want} is below the recording threshold {have}; {have} applies.", "Remarque : {name} {want} est sous le seuil d'enregistrement {have} ; {have} s'applique.", "Nota: {name} {want} está por debajo del umbral de grabación {have}; se aplica {have}."));
        }
    }
    let (cal, profile) = load_court(o.s("court").unwrap_or_else(|| fail(trs!("--court court.json fehlt", "--court court.json is missing", "--court court.json manquant", "falta --court court.json"))));
    let projector = cal.projector().unwrap_or_else(|| fail(trs!("court.json: Homographie nicht lösbar", "court.json: the homography cannot be solved", "court.json : l'homographie ne peut pas être résolue", "court.json: no se puede resolver la homografía")));
    let teams = read_teams(o);
    let (mut home, mut away) = (teams.home, teams.away);
    let squad = |k: &str, h: &str| o.s(k).or_else(|| head["config"][h].as_str()).map(parse_roster).unwrap_or_default();
    if let Some(c) = shirt_check_file(&text, home, away, &squad("roster-home", "roster_home"), &squad("roster-away", "roster_away")) {
        say_shirt_check(&c, home, away, !o.has("keep-colors"));
        if c.wrong() && !o.has("keep-colors") {
            (home, away) = (c.home, c.away);
        }
    }
    let mut mcfg = game_config(o, &profile, home, away);
    mcfg.referee_rgb = o.s("ref-color").and_then(parse_hex);
    teams.apply(&mut mcfg);
    let home_roster=o.s("roster-home").or_else(||head["config"]["roster_home"].as_str());
    let away_roster=o.s("roster-away").or_else(||head["config"]["roster_away"].as_str());
    mcfg.roster_home=home_roster.map(parse_roster).unwrap_or_default();
    mcfg.roster_away=away_roster.map(parse_roster).unwrap_or_default();
    mcfg.keepers_home=home_roster.map(reco_minimap::jersey::parse_roster_keepers).unwrap_or_default();
    mcfg.keepers_away=away_roster.map(reco_minimap::jersey::parse_roster_keepers).unwrap_or_default();

    mcfg.tracker.spawn_conf=if low<high {high} else {0.0};
    mcfg.keep_readings = !o.has("no-backfill");
    let squads = squads_of(&mcfg);
    let mut scenes = o.has("scenes").then(|| { let mut d = SceneDetector::new(profile.clone()); d.direction = direction_opt(o); d });
    let mut mm = Minimap::new(mcfg, Box::new(projector));
    let mut jsonl = o.s("json").map(|p| std::io::BufWriter::new(std::fs::File::create(p).unwrap_or_else(|e| fail(format!("{p}: {e}")))));
    let theme = Theme { px_per_m: o.s("scale").and_then(|v| v.parse().ok()).unwrap_or_else(|| Renderer::default_px_per_m(&profile)), home: o.s("draw-home").and_then(parse_hex).unwrap_or(home), away: o.s("draw-away").and_then(parse_hex).unwrap_or(away), min_alpha: o.f("min-alpha", 0.8) as f32, keeper_stripes: !o.has("no-stripes"), home_keeper: o.s("draw-home-gk").and_then(parse_hex), away_keeper: o.s("draw-away-gk").and_then(parse_hex), show_referees: !o.has("hide-referees"), ..Theme::default() };
    let renderer = Renderer::with_profile(theme, profile.clone());
    let mut w_min = o.s("minimap").map(|p| {
        let (w, h) = renderer.size();
        FrameWriter::open(p, w, h, rate, true, &Codec::H264(o.s("vcodec").unwrap_or("auto").to_string())).unwrap_or_else(|e| fail(e))
    });
    let (from, to) = (clock_opt(o, "start"), t_duration(o).map(|d| t_start(o) + d));
    let t0 = Instant::now();
    let (mut n, mut n_scene) = (0u64, 0usize);
    let mut replay_ocr=(0usize,0usize);
    for line in lines {
        let cached:serde_json::Value=serde_json::from_str(line).unwrap_or_else(|e|fail(e));
        let (t, mut dets) = dets_from_json(&cached).unwrap_or_else(|| fail(tr!("{path}: Zeile {} unlesbar", "{path}: line {} cannot be read", "{path} : ligne {} illisible", "{path}: la línea {} no se puede leer", n + 2)));
        if from.map(|f| t < f).unwrap_or(false) || to.map(|e| t >= e).unwrap_or(false) {
            continue;
        }
        dets.retain(|d| d.conf >= match d.class { Class::Ball => thr_ball, Class::Player => thr_player, Class::Referee => thr_ref });
        let state = mm.process(t, &dets);
        if let Some(records)=cached["ocr"].as_array() {
            let (applied,rejected)=reco_minimap::tools::cache::apply_by_box(&mut mm,records,t);
            replay_ocr.0+=applied; replay_ocr.1+=rejected;
        }
        if let Some(looks) = cached["look"].as_array() {
            reco_minimap::tools::cache::apply_looks(&mut mm, looks, t);
        }
        log_events(&state.events);
        let sc = scenes.as_mut().map(|d| d.update(&state)).unwrap_or_default();
        log_scenes(&sc, &profile.id);
        n_scene += sc.len();
        if let Some(j) = jsonl.as_mut() {
            let _ = writeln!(j, "{}", state_json_with(&state, &sc));
        }
        if let Some(w) = w_min.as_mut() {
            w.write(&renderer.render(&state).rgba).unwrap_or_else(|e| fail(e));
        }
        n += 1;
    }
    if let Some(w) = w_min {
        w.finish().unwrap_or_else(|e| fail(e));
    }
    if let Some(mut j) = jsonl {
        j.flush().unwrap_or_else(|e|fail(e));
        drop(j);
        if head["ocr"]["enabled"].as_bool()==Some(true) && !o.has("no-backfill") {
            if let Some(path)=o.s("json") {
                settle_numbers(path, &mm, &squads, &profile).unwrap_or_else(|e|fail(e));
            }
        }
    }
    let ts = mm.tracker().team_stats;
    if replay_ocr != (0, 0) {
        eprintln!("{}", tr!("Gespeicherte Nummern-Lesungen: {} übernommen, {} verworfen (Spur passt nicht mehr)", "Stored number readings: {} applied, {} rejected (track no longer matches)", "Lectures de numéros enregistrées : {} appliquées, {} rejetées (la piste ne correspond plus)", "Lecturas de dorsales guardadas: {} aplicadas, {} rechazadas (la pista ya no coincide)", replay_ocr.0, replay_ocr.1));
    }
    eprintln!("{}", tr!("{n} Bilder in {:.2} s wiedergegeben ({:.1} Bilder/s in der Aufnahme).", "{n} frames replayed in {:.2} s ({:.1} frames/s in the recording).", "{n} images rejouées en {:.2} s ({:.1} images/s dans l'enregistrement).", "{n} imágenes reproducidas en {:.2} s ({:.1} imágenes/s en la grabación).", t0.elapsed().as_secs_f32(), rate));
    eprintln!("{}", tr!("Team-Zuordnung: {} Erkennungen trotz anderer Trikotfarbe über die Position zugeordnet, {} Teamwechsel eines Tracks", "Team assignment: {} detections assigned by position despite another shirt colour, {} team changes of a track", "Attribution des équipes : {} détections attribuées par la position malgré une autre couleur de maillot, {} changements d'équipe d'une piste", "Asignación de equipo: {} detecciones asignadas por posición pese a otro color de camiseta, {} cambios de equipo de una pista", ts.cross_matches, ts.flips));
    if scenes.is_some() {
        eprintln!("{}", tr!("Situationen: {n_scene}", "Situations: {n_scene}", "Situations : {n_scene}", "Situaciones: {n_scene}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_eleven_is_found_on_its_slot_and_not_reported_twice_at_once() {
        struct Flat;
        impl reco_minimap::geom::Projector for Flat {
            fn to_court(&self, u: f32, v: f32) -> Option<Vec2> {
                Some(Vec2::new(u * 28.0, v * 15.0))
            }
        }
        // a blue shirt with two white strokes at x = 1000, a plain one at x = 2000
        let (w, h) = (3000usize, 1000usize);
        let mut rgb: Vec<u8> = [40u8, 50, 120].into_iter().cycle().take(w * h * 3).collect();
        for y in 390..420 {
            for x in (993..998).chain(1003..1008) {
                rgb[(y * w + x) * 3..][..3].fill(230);
            }
        }
        let frame = Frame { w, h, rgb };
        let det = |x: f32| {
            let mut d = Det::new(Class::Player, 0.9, x / w as f32, 0.45, 100.0 / w as f32, 0.25);
            d.color = Some([40, 50, 120]);
            d
        };
        let mut cfg = Config::new([40, 50, 120], [200, 40, 40]);
        cfg.roster_home = vec![4, 11];
        cfg.roster_away = vec![3, 8];
        let mut bars = Bars::new(&cfg);
        assert!(bars.home && !bars.away);
        let mut mm = Minimap::new(cfg, Box::new(Flat));
        let mut t = 0.0;
        for _ in 0..12 {
            t += 0.1;
            mm.process(t, &[det(1000.0), det(2000.0)]);
        }
        let f = bars.look(&mm, &frame, t, false);
        assert_eq!(f.len(), 1);
        let x = mm.tracker().tracks().iter().find(|q| q.id == f[0].0).and_then(|q| q.bbox).map(|b| b.cx * w as f32).unwrap();
        assert!((x - 1000.0).abs() < 5.0, "{x}");
        assert!(bars.look(&mm, &frame, t, false).is_empty(), "the same picture again");
        for _ in 0..6 {
            t += 0.1;
            mm.process(t, &[det(1000.0), det(2000.0)]);
        }
        assert_eq!(bars.look(&mm, &frame, t, false).len(), 1);
    }

    #[test]
    fn clock_times() {
        assert_eq!(parse_clock("90"), Some(90.0));
        assert_eq!(parse_clock("1:30"), Some(90.0));
        assert_eq!(parse_clock("0:12:30.5"), Some(750.5));
        assert_eq!(parse_clock("1:02:03"), Some(3723.0));
        assert_eq!(parse_clock("abc"), None);
        assert_eq!(parse_clock("1:2:3:4"), None);
        assert_eq!(parse_clock("-5"), None);
        let o = Opts::parse(&["--start".into(), "12:30".into(), "--end".into(), "22:30".into()]);
        assert_eq!((t_start(&o), t_duration(&o)), (750.0, Some(600.0)));
        let o = Opts::parse(&["--start".into(), "60".into()]);
        assert_eq!((t_start(&o), t_duration(&o)), (60.0, None));
    }

    #[test]
    fn detections_survive_recording() {
        let mut p = Det::new(Class::Player, 0.8123, 1.0 / 3.0, 0.4 + f32::EPSILON, 0.01, 0.09);
        p.color = Some([12, 200, 7]);
        let dets = vec![p, Det::new(Class::Ball, 0.31, 0.25, 0.75, 0.004, 0.007), Det::new(Class::Referee, 0.6, 0.1, 0.2, 0.01, 0.08)];
        let line = dets_json(12.3456, &dets).to_string();
        let (t, back) = dets_from_json(&serde_json::from_str(&line).unwrap()).unwrap();
        assert_eq!(t, 12.3456);
        assert_eq!(back.len(), 3);
        for (a, b) in dets.iter().zip(&back) {
            assert_eq!((a.class, a.color), (b.class, b.color));
            assert_eq!((a.conf, a.cx, a.cy, a.w, a.h), (b.conf, b.cx, b.cy, b.w, b.h));
        }
    }
}

#[path = "basketball/minutes.rs"]
mod basketball_minutes;

#[path = "basketball/history.rs"]
mod basketball_history;

#[path = "basketball/reco_feed.rs"]
mod reco_feed;

#[path = "basketball/deferred.rs"]
mod deferred_numbers;
