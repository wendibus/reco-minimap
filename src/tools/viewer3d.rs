//! Data for the 3D viewer (alpha): what a result file holds, and the frames of one time window.
//!
//! A whole game is far too much for one page, so the page asks for windows of at most
//! [`MAX_SPAN`] seconds. Nothing is estimated here: the page draws what the file says and marks
//! what it adds itself (ball height, limb movement).

use super::board_io::quick_t;
use super::calib::CourtCalib;
use crate::trs;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

/// Sports the alpha offers. Others need their own goals, surface and a look at their ball states.
pub const SPORTS: &[&str] = &["basketball", "futsal", "football"];
/// Longest window of one request in seconds.
pub const MAX_SPAN: f64 = 180.0;

fn open(dir: &Path, file: &str) -> Result<BufReader<std::fs::File>, String> {
    let path = if Path::new(file).is_absolute() { PathBuf::from(file) } else { dir.join(file) };
    if !file.ends_with(".jsonl") || file.ends_with(".dets.jsonl") {
        return Err(trs!("Das ist keine Ergebnisdatei (.jsonl)", "This is not a result file (.jsonl)", "Ce n'est pas un fichier de résultat (.jsonl)", "No es un archivo de resultados (.jsonl)").into());
    }
    std::fs::File::open(&path).map(|f| BufReader::with_capacity(1 << 18, f)).map_err(|e| format!("{}: {e}", path.display()))
}

/// Lines of a result file with their frame time. Damaged lines (a run that was cut off) are skipped.
fn timed(r: BufReader<std::fs::File>) -> impl Iterator<Item = (f64, String)> {
    r.split(b'\n').map_while(Result::ok).filter_map(|b| {
        let l = String::from_utf8(b).ok()?;
        let t = quick_t(&l).or_else(|| serde_json::from_str::<Value>(&l).ok()?["t"].as_f64())?;
        t.is_finite().then_some((t, l))
    })
}

fn pick(v: &Value, keys: &[&str]) -> Value {
    Value::Object(keys.iter().filter(|k| !v[**k].is_null()).map(|k| (k.to_string(), v[*k].clone())).collect())
}

fn colour(v: &Value) -> Option<&str> {
    v.as_str().filter(|c| c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Field, goals, colours, time span and events of a result.
pub fn info(dir: &Path, file: &str) -> Result<Value, String> {
    let profile = CourtCalib::load(&dir.join("court.json").to_string_lossy()).map(|c| c.profile()).map_err(|e| e.to_string())?;
    if !SPORTS.contains(&profile.id.as_str()) {
        return Err(trs!("Die Alpha des 3D-Viewers kann bisher Basketball, Futsal und Fußball.", "The alpha of the 3D viewer supports basketball, futsal and football so far.", "L'alpha du visualiseur 3D prend en charge le basket, le futsal et le football pour l'instant.", "La alfa del visor 3D admite por ahora baloncesto, futsal y fútbol.").into());
    }
    let (mut n, mut t0, mut t1, mut pose) = (0usize, f64::INFINITY, f64::NEG_INFINITY, false);
    let mut events: Vec<Value> = Vec::new();
    for (t, l) in timed(open(dir, file)?) {
        n += 1;
        t0 = t0.min(t);
        t1 = t1.max(t);
        pose = pose || l.contains("\"pose\":[[");
        // only lines that carry events are worth parsing here
        if l.contains("\"type\":") {
            let Ok(v) = serde_json::from_str::<Value>(&l) else { continue };
            for e in v["events"].as_array().into_iter().flatten() {
                if matches!(e["type"].as_str(), Some("scene" | "score" | "sub")) && e["retracted"].as_bool() != Some(true) {
                    let mut e = pick(e, &["t", "type", "kind", "phase", "team", "side", "number", "actor_number", "points", "in", "out"]);
                    if e["t"].as_f64().is_none() {
                        e["t"] = json!(t);
                    }
                    events.push(e);
                }
            }
        }
    }
    if n < 2 {
        return Err(trs!("zu wenige Bilder in der Datei", "too few frames in the file", "trop peu d'images dans le fichier", "muy pocas imágenes en el archivo").into());
    }
    events.sort_by(|a, b| a["t"].as_f64().unwrap_or(0.0).total_cmp(&b["t"].as_f64().unwrap_or(0.0)));
    let rd = |name: &str| std::fs::read_to_string(dir.join(name)).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).unwrap_or(Value::Null);
    let (teams, project) = (rd("teams.json"), rd("project.json"));
    // the colours the minimap is drawn with, then the detected shirts
    let c = |draw: &str, shirt: &str, or: &str| colour(&project["colors"][draw]).or(colour(&teams[shirt])).unwrap_or(or).to_string();
    Ok(json!({
        "sport": profile.id, "field": [profile.field.length, profile.field.width],
        "lines": profile.lines.iter().map(|l| l.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>()).collect::<Vec<_>>(),
        "goals": profile.goals.iter().map(|g| [g.x, g.y]).collect::<Vec<_>>(),
        "colors": {"home": c("draw_home", "home", "#ffffff"), "away": c("draw_away", "away", "#2f6bff"), "ref": colour(&project["colors"]["ref_color"]).unwrap_or("#000000"),
                   "home_gk": colour(&teams["home_gk"]), "away_gk": colour(&teams["away_gk"])},
        "names": {"home": project["live"]["home_name"].as_str().map(str::trim).unwrap_or(""), "away": project["live"]["away_name"].as_str().map(str::trim).unwrap_or("")},
        "frames": n, "t0": t0, "t1": t1, "pose": pose, "events": events,
    }))
}

/// The frames from `from` to `to` (video seconds), reduced to what the viewer draws.
pub fn frames(dir: &Path, file: &str, from: f64, to: f64) -> Result<Value, String> {
    let to = to.min(from + MAX_SPAN);
    let agent = |p: &Value| pick(p, &["id", "segment", "team", "jersey", "keeper", "x", "y", "z", "state", "pose"]);
    let list = |v: &Value| v.as_array().into_iter().flatten().map(agent).collect::<Vec<_>>();
    let rows: Vec<Value> = timed(open(dir, file)?)
        .skip_while(|(t, _)| *t < from)
        .take_while(|(t, _)| *t <= to)
        .filter_map(|(t, l)| {
            let v: Value = serde_json::from_str(&l).ok()?;
            Some(json!({"t": t, "players": list(&v["players"]), "referees": list(&v["referees"]), "ball": pick(&v["ball"], &["state", "holder", "x", "y", "z"])}))
        })
        .collect();
    Ok(json!({"from": from, "to": to, "rows": rows}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(name: &str, sport: &str, court: [f64; 2]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("reco-viewer3d-{name}-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("out")).unwrap();
        let (l, w) = (court[0], court[1]);
        let points: Vec<Value> = [("corner_fl", 0.0, 0.0), ("corner_fr", l, 0.0), ("corner_nr", l, w), ("corner_nl", 0.0, w)].iter().map(|(n, x, y)| json!({"name": n, "pano": [0.1 + 0.8 * x / l, 0.3 + 0.6 * y / w], "court": [x, y]})).collect();
        std::fs::write(dir.join("court.json"), json!({"version": 2, "pano_w": 1920, "pano_h": 600, "rms_m": 0.1, "sport": sport, "court_m": court, "team_size": 5, "referees": 2, "points": points}).to_string()).unwrap();
        let mut out = String::new();
        for i in 0..400 {
            let t = 10.0 + i as f64;
            let events = if i == 5 { json!([{"type": "scene", "kind": "corner", "team": "home", "t": t}, {"type": "scoreboard", "t": t, "clock": 9}, {"type": "score", "team": "away", "points": 1, "t": t, "retracted": true}]) } else { json!([]) };
            out += &json!({"t": t, "players": [{"id": 1, "segment": 0, "team": "home", "x": 3.0, "y": 4.0, "identity": {"status": "unknown"}, "jersey": null}], "referees": [], "ball": {"state": "unknown"}, "events": events}).to_string();
            out.push('\n');
        }
        out += "{\"ball\":{\"state\""; // a run that was cut off
        std::fs::write(dir.join("out/a.jsonl"), out).unwrap();
        dir
    }

    #[test]
    fn info_reports_field_span_events_and_colours() {
        let dir = project("info", "futsal", [40.0, 20.0]);
        std::fs::write(dir.join("teams.json"), r##"{"home":"#112233","away":"red","home_gk":"#1ea03c"}"##).unwrap();
        let v = info(&dir, "out/a.jsonl").unwrap();
        assert_eq!((v["sport"].as_str(), v["frames"].as_u64(), v["t0"].as_f64(), v["t1"].as_f64()), (Some("futsal"), Some(400), Some(10.0), Some(409.0)));
        assert_eq!(v["field"], json!([40.0, 20.0]));
        assert_eq!(v["goals"].as_array().unwrap().len(), 2);
        // scoreboard readings and baskets taken back are not listed
        assert_eq!(v["events"], json!([{"type": "scene", "kind": "corner", "team": "home", "t": 15.0}]));
        assert_eq!((v["colors"]["home"].as_str(), v["colors"]["away"].as_str(), v["colors"]["home_gk"].as_str(), v["colors"]["away_gk"].as_str()), (Some("#112233"), Some("#2f6bff"), Some("#1ea03c"), None));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn windows_are_limited_and_reduced() {
        let dir = project("window", "football", [105.0, 68.0]);
        let v = frames(&dir, "out/a.jsonl", 20.0, 9999.0).unwrap();
        let rows = v["rows"].as_array().unwrap();
        assert_eq!((rows.len(), rows[0]["t"].as_f64()), (181, Some(20.0)));
        assert!(rows[0]["players"][0].get("identity").is_none() && rows[0]["players"][0]["x"] == 3.0);
        assert!(frames(&dir, "court.json", 0.0, 1.0).is_err(), "only result files are read");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn other_sports_are_refused_for_now() {
        let dir = project("sport", "handball", [40.0, 20.0]);
        assert!(info(&dir, "out/a.jsonl").is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
