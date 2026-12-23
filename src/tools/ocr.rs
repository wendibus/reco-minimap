//! Jersey-number reading: find the number on a torso crop and read it with a small text-recognition
//! network (PP-OCRv4 recognition model, Apache-2.0, ONNX). Only the *recognition* half is used: the
//! number is located with a simple colour-difference step, so no text detector is needed.
//!
//! The recognition output is kept as per-step probabilities for blank + digits; decoding (free or
//! constrained to a roster) is done by `crate::jersey`.

use crate::{tr, trs};
use std::path::{Path, PathBuf};
use std::process::Command;

use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use ort::value::TensorRef;

use super::video::Frame;
use crate::jersey::DIGIT_CLASSES;
use crate::tracker::BBox;

/// Class index of digit 0..9 in `ch_PP-OCRv4_rec_infer.onnx` (used if the model carries no dictionary).
const FALLBACK_DIGIT_CLASSES: [usize; 10] = [26, 93, 25, 94, 632, 631, 933, 29, 27, 1109];

pub fn default_model_path() -> PathBuf {
    super::infer::cache_dir("ocr").join("rec.onnx")
}

pub struct NumberReader {
    session: Session,
    digit_cls: [usize; 10],
}

/// RGB pixels of a located number (or of the whole torso crop if nothing stood out).
pub struct Crop {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<u8>,
}

pub struct Reading {
    /// `steps` x `DIGIT_CLASSES`, row-major.
    pub probs: Vec<f32>,
    pub steps: usize,
}

impl NumberReader {
    pub fn load(path: &Path) -> Result<Self, String> {
        if !path.exists() {
            return Err(tr!("OCR-Modell nicht gefunden: {} (herunterladen mit `reco-minimap fetch-ocr`)", "Number model not found: {} (download it with `reco-minimap fetch-ocr`)", "Modèle de numéros introuvable : {} (le télécharger avec `reco-minimap fetch-ocr`)", "No se encuentra el modelo de dorsales: {} (descárgalo con `reco-minimap fetch-ocr`)", path.display()));
        }
        super::infer::ensure_ort_runtime()?;
        let session = Session::builder()
            .map_err(|e| e.to_string())?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|e| e.to_string())?
            .commit_from_file(path)
            .map_err(|e| e.to_string())?;
        let mut digit_cls = FALLBACK_DIGIT_CLASSES;
        if let Some(chars) = session.metadata().ok().and_then(|m| m.custom("character")) {
            let lines: Vec<&str> = chars.split('\n').collect();
            for d in 0..10u8 {
                let ch = (b'0' + d) as char;
                if let Some(i) = lines.iter().position(|l| l.chars().count() == 1 && l.starts_with(ch)) {
                    digit_cls[d as usize] = i + 1; // class 0 is the CTC blank
                }
            }
        }
        Ok(Self { session, digit_cls })
    }

    /// Run the recognition on a prepared crop.
    pub fn read(&mut self, crop: &Crop) -> Result<Reading, String> {
        if crop.w < 2 || crop.h < 2 {
            return Err(trs!("Ausschnitt zu klein", "the crop is too small", "la découpe est trop petite", "el recorte es demasiado pequeño").into());
        }
        let nh = 48usize;
        let nw = (((nh as f32) * crop.w as f32 / crop.h as f32).ceil() as usize).clamp(16, 320);
        let mut data = vec![0f32; 3 * nh * nw];
        // bilinear resize; PP-OCR expects BGR order, (x/255 - 0.5) / 0.5
        let sample = |x: f32, y: f32, c: usize| -> f32 {
            let (x, y) = (x.clamp(0.0, crop.w as f32 - 1.0), y.clamp(0.0, crop.h as f32 - 1.0));
            let (x0, y0) = (x.floor() as usize, y.floor() as usize);
            let (x1, y1) = ((x0 + 1).min(crop.w - 1), (y0 + 1).min(crop.h - 1));
            let (fx, fy) = (x - x0 as f32, y - y0 as f32);
            let px = |xx: usize, yy: usize| crop.rgb[(yy * crop.w + xx) * 3 + c] as f32;
            (px(x0, y0) * (1.0 - fx) + px(x1, y0) * fx) * (1.0 - fy) + (px(x0, y1) * (1.0 - fx) + px(x1, y1) * fx) * fy
        };
        for y in 0..nh {
            for x in 0..nw {
                let (sx, sy) = ((x as f32 + 0.5) * crop.w as f32 / nw as f32 - 0.5, (y as f32 + 0.5) * crop.h as f32 / nh as f32 - 0.5);
                for (plane, c) in [2usize, 1, 0].iter().enumerate() {
                    data[plane * nh * nw + y * nw + x] = (sample(sx, sy, *c) / 255.0 - 0.5) / 0.5;
                }
            }
        }
        let input = TensorRef::from_array_view(([1usize, 3, nh, nw], data.as_slice())).map_err(|e| format!("tensor: {e}"))?;
        let outputs = self.session.run(ort::inputs![input]).map_err(|e| format!("ort run: {e}"))?;
        let (shape, out) = outputs[0].try_extract_tensor::<f32>().map_err(|e| format!("extract: {e}"))?;
        let (t, c) = (shape[1] as usize, shape[2] as usize);
        let mut probs = vec![0f32; t * DIGIT_CLASSES];
        for step in 0..t {
            probs[step * DIGIT_CLASSES] = out[step * c];
            for d in 0..10 {
                probs[step * DIGIT_CLASSES + 1 + d] = out[step * c + self.digit_cls[d]];
            }
        }
        Ok(Reading { probs, steps: t })
    }
}

/// Torso region of a player box (normalized bbox) in pixels of `frame`: the upper-middle part where a number sits.
pub fn torso_rect(frame: &Frame, b: &BBox) -> (i64, i64, i64, i64) {
    let (fw, fh) = (frame.w as f32, frame.h as f32);
    let top = (b.cy - b.h / 2.0) * fh;
    let (x0, x1) = ((b.cx - b.w * 0.34) * fw, (b.cx + b.w * 0.34) * fw);
    let (y0, y1) = (top + b.h * fh * 0.12, top + b.h * fh * 0.52);
    (x0.floor() as i64, y0.floor() as i64, x1.ceil() as i64, y1.ceil() as i64)
}

/// Find the number on a torso crop: the region that differs most from the shirt colour.
/// Falls back to the whole crop if nothing stands out.
pub fn localize(w: usize, h: usize, rgb: &[u8]) -> Crop {
    let whole = || Crop { w, h, rgb: rgb.to_vec() };
    if w < 6 || h < 6 {
        return whole();
    }
    // median colour per channel (subsampled)
    let step = ((w * h) / 4000).max(1);
    let mut ch: [Vec<u8>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    for i in (0..w * h).step_by(step) {
        for c in 0..3 {
            ch[c].push(rgb[i * 3 + c]);
        }
    }
    let med: Vec<f32> = ch.iter_mut().map(|v| { v.sort_unstable(); v[v.len() / 2] as f32 }).collect();
    let dist = |i: usize| -> f32 { ((0..3).map(|c| (rgb[i * 3 + c] as f32 - med[c]).powi(2)).sum::<f32>()).sqrt() };
    let maxd = (0..w * h).map(dist).fold(0.0f32, f32::max);
    let thr = (0.35 * maxd).max(40.0);
    let (mut x0, mut y0, mut x1, mut y1, mut n) = (w, h, 0usize, 0usize, 0usize);
    for y in 0..h {
        for x in 0..w {
            if dist(y * w + x) > thr {
                x0 = x0.min(x);
                x1 = x1.max(x + 1);
                y0 = y0.min(y);
                y1 = y1.max(y + 1);
                n += 1;
            }
        }
    }
    if n < 4 || x1 <= x0 || y1 <= y0 {
        return whole();
    }
    let (px, py) = (((x1 - x0) as f32 * 0.15).max(2.0) as usize, ((y1 - y0) as f32 * 0.25).max(2.0) as usize);
    let (cx0, cy0, cx1, cy1) = (x0.saturating_sub(px), y0.saturating_sub(py), (x1 + px).min(w), (y1 + py).min(h));
    let mut out = Vec::with_capacity((cx1 - cx0) * (cy1 - cy0) * 3);
    for y in cy0..cy1 {
        out.extend_from_slice(&rgb[(y * w + cx0) * 3..(y * w + cx1) * 3]);
    }
    Crop { w: cx1 - cx0, h: cy1 - cy0, rgb: out }
}

/// A window of a crop, as fractions of its width and height.
fn window(c: &Crop, fx0: f32, fy0: f32, fx1: f32, fy1: f32) -> Option<Crop> {
    let (x0, y0) = ((c.w as f32 * fx0) as usize, (c.h as f32 * fy0) as usize);
    let (x1, y1) = (((c.w as f32 * fx1).ceil() as usize).min(c.w), ((c.h as f32 * fy1).ceil() as usize).min(c.h));
    if x1 < x0 + 6 || y1 < y0 + 6 {
        return None;
    }
    let mut rgb = Vec::with_capacity((x1 - x0) * (y1 - y0) * 3);
    for y in y0..y1 {
        rgb.extend_from_slice(&c.rgb[(y * c.w + x0) * 3..(y * c.w + x1) * 3]);
    }
    Some(Crop { w: x1 - x0, h: y1 - y0, rgb })
}

/// Read a torso crop. `thorough`: besides the located number also a few fixed windows of the torso
/// (the colour step sometimes takes in an arm or the shorts and the number gets too small); the
/// reading whose best digit string is most certain wins. Costs up to five reads.
pub fn read_best(reader: &mut NumberReader, torso: &Crop, thorough: bool) -> Result<Reading, String> {
    let first = reader.read(&localize(torso.w, torso.h, &torso.rgb))?;
    if !thorough {
        return Ok(first);
    }
    let score = |r: &Reading| {
        let (s, c) = crate::jersey::ctc_greedy(&r.probs, r.steps);
        if crate::jersey::parse_number(&s).is_some() { c } else { -1.0 }
    };
    let mut best = (score(&first), first);
    for (a, b, c, d) in [(0.15, 0.05, 0.85, 0.75), (0.2, 0.1, 0.8, 0.6), (0.1, 0.0, 0.9, 0.5), (0.25, 0.15, 0.75, 0.55)] {
        if let Some(w) = window(torso, a, b, c, d) {
            if let Ok(r) = reader.read(&w) {
                let sc = score(&r);
                if sc > best.0 {
                    best = (sc, r);
                }
            }
        }
    }
    Ok(best.1)
}

/// How sure an "11" found by [`two_bars`] counts.
const BARS_CONF: f32 = 0.97;

/// The reading of an "11" in the form of the recognition model's output.
pub fn eleven() -> Reading {
    let mut probs = vec![(1.0 - BARS_CONF) / 10.0; 3 * DIGIT_CLASSES];
    for (step, class) in [2usize, 0, 2].into_iter().enumerate() {
        probs[step * DIGIT_CLASSES + class] = BARS_CONF;
    }
    Reading { probs, steps: 3 }
}

/// One upright stroke of a number: top, bottom, width, slope (x per y), centre.
struct Bar {
    y0: f32,
    y1: f32,
    w: f32,
    slope: f32,
    x: f32,
}

/// An "11" on a torso crop ([`torso_rect`]): two upright strokes of the same height and width, close
/// together, and nothing else beside them. The recognition model takes them for no text at all, so
/// a player with this number would never be read. Returns how clear it is (0..1).
/// Needs players of about 120 px.
pub fn two_bars(crop: &Crop) -> Option<f32> {
    // both polarities: numbers are lighter or darker than the shirt
    bars_of(crop, 1.0).or_else(|| bars_of(crop, -1.0))
}

fn bars_of(crop: &Crop, sign: f32) -> Option<f32> {
    const H: usize = 80; // working height
    if crop.h < 48 || crop.w < 12 || crop.rgb.len() != crop.w * crop.h * 3 {
        return None;
    }
    // how far a pixel is from the shirt colour, on the lighter (darker) side of it
    let step = ((crop.w * crop.h) / 4000).max(1);
    let mut med = [0f32; 3];
    for (c, m) in med.iter_mut().enumerate() {
        let mut v: Vec<u8> = (0..crop.w * crop.h).step_by(step).map(|i| crop.rgb[i * 3 + c]).collect();
        let k = v.len() / 2;
        *m = *v.select_nth_unstable(k).1 as f32;
    }
    let base: f32 = med.iter().sum();
    let ink: Vec<f32> = crop
        .rgb
        .chunks_exact(3)
        .map(|p| {
            let light = (p.iter().map(|v| *v as f32).sum::<f32>() - base) * sign;
            if light <= 0.0 { 0.0 } else { p.iter().zip(&med).map(|(v, m)| (*v as f32 - m).powi(2)).sum::<f32>().sqrt() / 3.0 }
        })
        .collect();
    // same size for near and far players
    let k = crop.h as f32 / H as f32;
    let w = ((crop.w as f32 / k).round() as usize).clamp(12, 120);
    let mut v = vec![0f32; w * H];
    let n = (k.ceil() as usize).max(1); // samples per pixel: area mean when shrinking
    for y in 0..H {
        for x in 0..w {
            let mut s = 0.0;
            for j in 0..n {
                for i in 0..n {
                    let fx = ((x as f32 + (i as f32 + 0.5) / n as f32) * crop.w as f32 / w as f32 - 0.5).clamp(0.0, crop.w as f32 - 1.0);
                    let fy = ((y as f32 + (j as f32 + 0.5) / n as f32) * k - 0.5).clamp(0.0, crop.h as f32 - 1.0);
                    let (x0, y0) = (fx as usize, fy as usize);
                    let (x1, y1) = ((x0 + 1).min(crop.w - 1), (y0 + 1).min(crop.h - 1));
                    let (a, b) = (fx - x0 as f32, fy - y0 as f32);
                    let q = |x: usize, y: usize| ink[y * crop.w + x];
                    s += (q(x0, y0) * (1.0 - a) + q(x1, y0) * a) * (1.0 - b) + (q(x0, y1) * (1.0 - a) + q(x1, y1) * a) * b;
                }
            }
            v[y * w + x] = s / (n * n) as f32;
        }
    }
    // the part of the back that carries the number
    let (ya, yb) = (14usize, 72usize);
    let (xa, xb) = (w * 3 / 25, w - w * 3 / 25);
    let (rw, rh) = (xb - xa, yb - ya);
    let r: Vec<f32> = (ya..yb).flat_map(|y| v[y * w + xa..y * w + xb].to_vec()).collect();
    let mut q = r.clone();
    let at = (q.len() - 1) * 99 / 100;
    let top = *q.select_nth_unstable_by(at, |a, b| a.total_cmp(b)).1;
    if top < 18.0 {
        return None;
    }
    // connected ink
    let mut label = vec![0u32; rw * rh];
    let mut bars: Vec<Bar> = Vec::new();
    let mut next = 0;
    for start in 0..rw * rh {
        if label[start] != 0 || r[start] <= 0.5 * top {
            continue;
        }
        next += 1;
        label[start] = next;
        let (mut stack, mut px) = (vec![start], Vec::new());
        while let Some(i) = stack.pop() {
            px.push(i);
            let (x, y) = (i % rw, i / rw);
            let mut go = |j: usize| {
                if label[j] == 0 && r[j] > 0.5 * top {
                    label[j] = next;
                    stack.push(j);
                }
            };
            if x > 0 { go(i - 1) }
            if x + 1 < rw { go(i + 1) }
            if y > 0 { go(i - rw) }
            if y + 1 < rh { go(i + rw) }
        }
        bars.extend(bar(&px, rw));
    }
    let mut best: Option<f32> = None;
    for a in &bars {
        for b in bars.iter().filter(|b| b.x > a.x) {
            let (d, bw, h) = (b.x - a.x, (a.w + b.w) / 2.0, (a.y1 - a.y0 + b.y1 - b.y0) / 2.0 + 1.0);
            let apart = d >= 1.25 * bw && d <= 2.9 * bw + 1.0 && d <= 0.62 * h;
            let alike = (a.y0 - b.y0).abs() <= 0.16 * h + 1.0 && (a.y1 - b.y1).abs() <= 0.16 * h + 1.0 && (a.slope - b.slope).abs() <= 0.16 && a.w.max(b.w) <= 1.6 * a.w.min(b.w);
            if !apart || !alike {
                continue;
            }
            // nothing else at the height of the digits: no 13, 14, 110
            let (y0, y1) = (a.y0.min(b.y0) as usize, a.y1.max(b.y1) as usize + 1);
            let (l, u) = (a.x - bw / 2.0 - 1.5, b.x + bw / 2.0 + 1.5);
            let (lo, hi) = ((l - 0.8 * h).max(0.0) as usize, ((u + 0.8 * h) as usize).min(rw));
            let mut other = 0usize;
            for y in y0 + 2..y1.saturating_sub(2) {
                let sh = a.slope * (y as f32 - y0 as f32 - (y1 - y0) as f32 / 2.0);
                let (from, to) = ((l + sh - 0.5).max(0.0) as usize, (u + sh + 0.5).max(0.0) as usize + 2);
                other += (lo..hi).filter(|x| !(from..to).contains(x) && r[y * rw + x] > 0.38 * top).count();
            }
            let g = (1.0 - 2.5 * other as f32 / (2.0 * bw * h)).max(0.0) * (h / 14.0).min(1.0) * (top / 40.0).min(1.0);
            if g > 0.3 && best.is_none_or(|b| g > b) {
                best = Some(g);
            }
        }
    }
    best
}

/// Is a patch of connected ink a straight upright stroke of even width?
fn bar(px: &[usize], rw: usize) -> Option<Bar> {
    if px.len() < 12 {
        return None;
    }
    let y0 = px.iter().map(|i| i / rw).min()?;
    let y1 = px.iter().map(|i| i / rw).max()?;
    let h = (y1 - y0 + 1) as f32;
    let w = px.len() as f32 / h;
    if !(11.0..=34.0).contains(&h) || w > 6.5 || h / w < 2.6 {
        return None;
    }
    let n = px.len() as f32;
    let (mx, my) = (px.iter().map(|i| (i % rw) as f32).sum::<f32>() / n, px.iter().map(|i| (i / rw) as f32).sum::<f32>() / n);
    let (mut sxy, mut syy) = (0.0, 0.0);
    for i in px {
        let (x, y) = ((i % rw) as f32 - mx, (i / rw) as f32 - my);
        sxy += x * y;
        syy += y * y;
    }
    let slope = sxy / syy.max(1e-6);
    let off = |i: &usize| (i % rw) as f32 - mx - slope * ((i / rw) as f32 - my);
    let spread = (px.iter().map(|i| off(i).powi(2)).sum::<f32>() / n).sqrt();
    if slope.abs() >= 0.35 || spread >= 0.36 * w + 0.35 {
        return None;
    }
    let mut rows = vec![(0f32, 0f32); y1 - y0 + 1];
    for i in px {
        let q = &mut rows[i / rw - y0];
        q.0 += 1.0;
        q.1 += off(i);
    }
    let even = rows[1..rows.len() - 1].iter().all(|q| q.0 > 0.0 && q.0 <= 1.45 * w + 1.0 && (q.1 / q.0).abs() <= 0.28 * w + 0.45);
    even.then(|| Bar { y0: y0 as f32, y1: y1 as f32, w, slope, x: mx + slope * ((y0 + y1) as f32 / 2.0 - my) })
}

/// Download the recognition model (Apache-2.0, from the `rapidocr-onnxruntime` wheel on PyPI) with curl; the wheel is unpacked in Rust (no unzip needed, works on Windows).
pub fn fetch_model(dest: &Path) -> Result<PathBuf, String> {
    let dir = dest.parent().ok_or(trs!("Zielordner", "target folder", "dossier cible", "carpeta de destino"))?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    eprintln!("{}", trs!("Suche das aktuelle OCR-Paket auf PyPI …", "Looking for the current OCR package on PyPI …", "Recherche du paquet OCR actuel sur PyPI …", "Buscando el paquete OCR actual en PyPI …"));
    let meta = Command::new("curl").args(["-fsSL", "https://pypi.org/pypi/rapidocr-onnxruntime/json"]).output().map_err(|e| tr!("curl nicht gefunden: {e}", "curl not found: {e}", "curl introuvable : {e}", "no se encuentra curl: {e}"))?;
    if !meta.status.success() {
        return Err(trs!("PyPI nicht erreichbar (curl fehlgeschlagen)", "PyPI cannot be reached (curl failed)", "PyPI inaccessible (échec de curl)", "No se puede acceder a PyPI (curl ha fallado)").into());
    }
    let v: serde_json::Value = serde_json::from_slice(&meta.stdout).map_err(|e| tr!("PyPI-Antwort: {e}", "PyPI answer: {e}", "Réponse de PyPI : {e}", "Respuesta de PyPI: {e}"))?;
    let url = v["urls"].as_array().and_then(|a| a.iter().find(|u| u["filename"].as_str().map(|f| f.ends_with(".whl")).unwrap_or(false))).and_then(|u| u["url"].as_str()).ok_or(trs!("kein Wheel auf PyPI gefunden", "no wheel found on PyPI", "aucun wheel trouvé sur PyPI", "no se ha encontrado ningún wheel en PyPI"))?.to_string();
    let wheel = dir.join("rapidocr.whl");
    eprintln!("{}", tr!("Lade {url} (ca. 15 MB) …", "Downloading {url} (about 15 MB) …", "Téléchargement de {url} (environ 15 Mo) …", "Descargando {url} (unos 15 MB) …"));
    let st = Command::new("curl").args(["-fL", "--progress-bar", "-o"]).arg(&wheel).arg(&url).status().map_err(|e| e.to_string())?;
    if !st.success() {
        return Err(trs!("Download fehlgeschlagen", "the download failed", "le téléchargement a échoué", "la descarga ha fallado").into());
    }
    let extracted = dir.join("ch_PP-OCRv4_rec_infer.onnx");
    let res = extract_member(&wheel, "ch_PP-OCRv4_rec_infer.onnx", &extracted);
    let _ = std::fs::remove_file(&wheel);
    res?;
    std::fs::rename(&extracted, dest).map_err(|e| e.to_string())?;
    let _ = std::fs::write(dir.join("LICENSE.txt"), "PP-OCRv4 text recognition model (PaddleOCR), ONNX export from the RapidOCR project.\nLicense: Apache-2.0 - https://github.com/RapidAI/RapidOCR , https://github.com/PaddlePaddle/PaddleOCR\n");
    Ok(dest.to_path_buf())
}

/// Extract the first zip member whose name ends in `suffix`.
fn extract_member(zip_path: &Path, suffix: &str, out: &Path) -> Result<(), String> {
    let f = std::fs::File::open(zip_path).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| format!("zip: {e}"))?;
    for i in 0..z.len() {
        let mut m = z.by_index(i).map_err(|e| e.to_string())?;
        if m.name().ends_with(suffix) {
            let mut o = std::fs::File::create(out).map_err(|e| format!("{}: {e}", out.display()))?;
            std::io::copy(&mut m, &mut o).map_err(|e| e.to_string())?;
            return Ok(());
        }
    }
    Err(trs!("Das Erkennungsmodell wurde im Paket nicht gefunden", "The recognition model was not found in the package", "Le modèle de reconnaissance est introuvable dans le paquet", "No se encontró el modelo de reconocimiento en el paquete").into())
}

/// Cheap crop ranking, not a calibrated readability probability. Flat or tiny
/// crops cannot carry useful digit evidence. Spatial edges favour sharper crops.
pub fn crop_quality(crop: &Crop) -> f32 {
    if crop.w<6 || crop.h<6 || crop.rgb.len()!=crop.w*crop.h*3 { return 0.0; }
    let step=(crop.w.max(crop.h)/48).max(1);
    let luma=|x:usize,y:usize| { let i=(y*crop.w+x)*3; (crop.rgb[i] as f32*0.299+crop.rgb[i+1] as f32*0.587+crop.rgb[i+2] as f32*0.114)/255.0 };
    let (mut sum,mut sum2,mut edges,mut count)=(0.0,0.0,0.0,0.0);
    for y in (0..crop.h-step).step_by(step) {
        for x in (0..crop.w-step).step_by(step) {
            let a=luma(x,y);
            sum+=a;sum2+=a*a;
            edges+=(a-luma(x+step,y)).abs()+(a-luma(x,y+step)).abs();
            count+=1.0;
        }
    }
    let contrast=(sum2/count-(sum/count).powi(2)).max(0.0).sqrt();
    if contrast<0.01 {0.0} else {(contrast+edges/count)*crop.h.min(128) as f32}
}

#[cfg(test)]
mod bars_tests {
    use super::*;

    /// A torso with upright strokes (x, width) from row 40 to 66 of 109, slanted by `slope`.
    fn torso(strokes: &[(f32, f32)], slope: f32, shirt: [u8; 3], ink: [u8; 3], extra: &[(usize, usize, usize, usize)]) -> Crop {
        let (w, h) = (90usize, 109usize);
        let mut rgb: Vec<u8> = shirt.iter().copied().cycle().take(w * h * 3).collect();
        for y in 0..h {
            for x in 0..w {
                let xx = x as f32 - slope * (y as f32 - 53.0);
                let on = (40..67).contains(&y) && strokes.iter().any(|s| (xx - s.0).abs() <= s.1 / 2.0);
                if on || extra.iter().any(|e| (e.0..e.2).contains(&x) && (e.1..e.3).contains(&y)) {
                    rgb[(y * w + x) * 3..][..3].copy_from_slice(&ink);
                }
            }
        }
        Crop { w, h, rgb }
    }
    const BLUE: [u8; 3] = [40, 50, 120];
    const WHITE: [u8; 3] = [230, 230, 235];

    #[test]
    fn two_strokes_are_an_eleven_one_or_three_are_not() {
        assert!(two_bars(&torso(&[(40.0, 5.0), (49.0, 5.0)], 0.0, BLUE, WHITE, &[])).is_some());
        assert!(two_bars(&torso(&[(40.0, 5.0), (49.0, 5.0)], 0.15, BLUE, WHITE, &[])).is_some());
        assert!(two_bars(&torso(&[(40.0, 5.0), (49.0, 5.0)], 0.0, WHITE, BLUE, &[])).is_some());
        assert!(two_bars(&torso(&[(44.0, 5.0)], 0.0, BLUE, WHITE, &[])).is_none());
        assert!(two_bars(&torso(&[(36.0, 5.0), (45.0, 5.0), (54.0, 5.0)], 0.0, BLUE, WHITE, &[])).is_none());
        assert!(two_bars(&torso(&[(25.0, 5.0), (60.0, 5.0)], 0.0, BLUE, WHITE, &[])).is_none(), "too far apart");
        assert!(two_bars(&torso(&[], 0.0, BLUE, WHITE, &[])).is_none());
    }

    #[test]
    fn a_fourteen_or_a_seventeen_is_no_eleven() {
        // the 4: upright stroke with a cross bar and an arm
        assert!(two_bars(&torso(&[(38.0, 5.0), (54.0, 4.0)], 0.0, BLUE, WHITE, &[(44, 56, 59, 60), (44, 44, 48, 60)])).is_none());
        // the 7: a bar on top
        assert!(two_bars(&torso(&[(38.0, 5.0), (52.0, 5.0)], 0.0, BLUE, WHITE, &[(43, 40, 55, 45)])).is_none());
    }

    #[test]
    fn it_reads_as_eleven() {
        let r = eleven();
        let (s, c) = crate::jersey::ctc_read(&r.probs, r.steps);
        assert!(s == "11" && c > 0.9, "{s} {c}");
    }
}
