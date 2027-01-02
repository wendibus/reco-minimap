# reco-minimap

**Turn a sports panorama video into a top-down minimap** – players in their shirt colours, referees, the ball, jersey numbers and substitutions – with a browser-based interface, program messages and guides in English, German, French and Spanish.

<img src="docs/media/demo-pip.webp" alt="Check video with boxes and the minimap inset" width="62%"> <img src="docs/media/demo-minimap.webp" alt="Minimap" width="36%">

*Eight seconds of an animated test video, processed with the interface; the [walkthrough](docs/WALKTHROUGH.md) shows every step with screenshots (also in [German](docs/WALKTHROUGH.de.md), [French](docs/WALKTHROUGH.fr.md) and [Spanish](docs/WALKTHROUGH.es.md)).*

It is built to work with panoramas from [Reco](https://github.com/reco-project/video-stitcher) (two cameras stitched into one wide picture) and with detection models trained in **Reco Trainer**, but it works on any full-field panorama video plus an RF-DETR ONNX model with the same output layout. Without a trained model it uses the general model of `reco camera` (YOLO26n).

Everything runs locally. No video, frame or model leaves your computer. The only network use is the optional number-model download and the update check, which asks GitHub for the latest version number (switch it off with `--no-update-check`).

![Supported field layouts](docs/img/sports.png)

| | |
|---|---|
| **Sports** | Football, futsal, basketball, handball, hockey (field), rugby, lacrosse, American football, volleyball, plus a free rectangular field for anything else |
| **Output** | Minimap video, overlay with transparency (for OBS or editing), panorama with detection boxes and minimap, JSON data per frame |
| **Live** | Browser overlay for OBS plus a JSON event stream |
| **Jersey numbers** | Optional OCR on the player's back, constrained to your squad list, with substitution detection |
| **Game situations** | Optional recognition of tip-off, free throw, throw-in, kick-off, corner, penalty, 7 m throw and basketball 2/3-point attempts, from formations on the field ([per sport](docs/SCENARIOS.md)) |
| **Models** | Works out of the box with the general model of Reco camera (YOLO26n, every sport); step 1 shows the Reco Trainer models for the chosen sport and switches to one with a click ([Models](#models-from-reco-trainer)) |
| **Statistics** | Per-sport shot charts, attempts by zone, attempts per time section, possession, ball position, heat maps, team shape (width, depth, average line-up) and key moments with one-click clips ([Statistics](#statistics)) |
| **Interface** | `reco-minimap ui` – seven steps from model import to statistics, with hover hints that can be switched off, a progress window that can stop a job (keeping or deleting what it wrote), with a notice when a newer version is available; the header shows the installed version and opens the built-in guide in your language (`reco-minimap --version` on the command line) |

> **Status:** the pipeline, interface, calibration, tracking and live mode are tested end to end. Detection quality with a real Reco Trainer model was checked on basketball footage only; the other sports are supported by their field geometry. Jersey-number reading and the player assignment have been measured on synthetic digits and one real game (see [Jersey numbers](#jersey-numbers-and-substitutions)). Details in [Known limitations](#known-limitations).

---

## Contents

1. [How it works](#how-it-works)
2. [Install](#install)
3. [Quick start](#quick-start)
4. [Shirt colours and goalkeepers](#shirt-colours-and-goalkeepers)
5. [Tactics board scenes](#tactics-board-scenes) (with the [3D viewer](#3d-viewer-alpha))
6. [Sports](#sports)
7. [Models from Reco Trainer](#models-from-reco-trainer)
8. [Jersey numbers and substitutions](#jersey-numbers-and-substitutions)
9. [Game situations (scenes)](#game-situations-scenes)
10. [Statistics](#statistics)
11. [Live mode and OBS](#live-mode-and-obs) (with the [live ticker](#live-ticker))
12. [Command-line reference](#command-line-reference)
13. [Output formats](#output-formats)
14. [Project folder](#project-folder)
15. [Performance](#performance)
16. [Known limitations](#known-limitations)
17. [Use as a Rust library](#use-as-a-rust-library)
18. [Development](#development)
19. [License and credits](#license-and-credits)

Step-by-step guides: [Walkthrough (English)](docs/WALKTHROUGH.md) · [Anleitung (Deutsch)](docs/WALKTHROUGH.de.md) · [Guide (Français)](docs/WALKTHROUGH.fr.md) · [Guía (Español)](docs/WALKTHROUGH.es.md) · Game situations per sport: [Scenarios (English)](docs/SCENARIOS.md) · [Szenarien (Deutsch)](docs/SZENARIEN.de.md) · [Scénarios (Français)](docs/SCENARIOS.fr.md) · [Escenarios (Español)](docs/SCENARIOS.es.md)

---

## How it works

```
panorama video ──► tiles (sized by distance) ──► RF-DETR detector (ONNX Runtime, CoreML on Mac)
                                                          │
        field calibration (click landmarks) ──► homography panorama → field metres
                                                          │
         team colours ──► tracker: Kalman filter + Hungarian matching, fixed player slots,
                          plausible motion when a player is hidden, ball state machine
                                                          │
              (optional) number reader ──► jersey votes ──► substitutions
                                                          │
                  renderer ──► minimap video / transparent overlay / panorama + minimap / JSON / live overlay
```

* **Tiling.** A panorama is much wider than the detector's 512 px input, and players far from the camera are small. `reco-minimap scales` measures how tall players appear at each image row and `--tile auto` then cuts each band with the tile size that makes a player about 28 px tall for the model. With a calibration the bands cover the field from the far to the near sideline and only span the part of the picture where the field is, so stands and ceiling are not searched. All depth bands are covered (there is no band limit any more), and `--roi` also restricts `--tile auto`; see [tiling fix and benchmark (German)](docs/TILING_FIX.de.md).
* **Calibration.** You click known field points (corners, centre, penalty-area corners …) once per camera position; a small top-down field shows which one is asked for. The program fits a homography from panorama pixels to field metres and shows the field lines over the picture so you can judge the fit; it reports the error in metres.
* **Two confidence levels.** Only confident player detections start a dot or bring back a lost one; weaker ones are used to keep following a player who is already tracked.
* **Tracking.** Each team has a fixed number of slots (5 for basketball, 11 for football …). Both teams are matched in one step: the shirt colour decides between candidates, but a detection right where a player is expected stays his even if one colour sample disagrees. A hidden player keeps moving with damped velocity and cannot leave the field; a returning player re-takes his slot instead of creating a sixth dot.
* **Ball.** States *held*, *in flight*, *loose* and *unknown*. For hand-control sports, a ball hidden in hands stays *held* for a configurable grace period (default 1.5 seconds), then becomes *unknown*. Other sports do not infer individual possession from body-box overlap. Detections far from the tracked ball are ignored unless they are clearly confident; a ball that does not move for 3 s (a spare ball beside the court) is ignored.
* **Smooth video.** Detection can run on every Nth frame (`--every N`); the minimap video is still written at the full frame rate by interpolating between detections.

## Install

### Requirements

| | |
|---|---|
| Rust | stable toolchain, built and tested with **1.91** |
| ffmpeg + ffprobe | on your `PATH` (`brew install ffmpeg`) |
| ONNX Runtime | shared library **1.24 or newer** (see below) |
| A detection model | optional: by default the model of Reco camera (YOLO26n, downloaded in step 1 or with `reco-minimap fetch-model`); better for the ball: an RF-DETR export from Reco Trainer for your sport |

Tested on macOS (Apple silicon, M4 Pro). The test suite runs on Linux. **Windows and the NVIDIA (CUDA / TensorRT) and DirectML paths are implemented but not yet tested on real hardware** - reports welcome.

### macOS

```bash
brew install ffmpeg

# ONNX Runtime with the CoreML provider: take the library from the Python wheel.
# (The Homebrew onnxruntime package does not include CoreML.)
python3 -m venv ~/ortvenv
~/ortvenv/bin/pip install onnxruntime
find ~/ortvenv -name "libonnxruntime*.dylib"            # note the path

export ORT_DYLIB_PATH="$HOME/ortvenv/lib/python3.14/site-packages/onnxruntime/capi/libonnxruntime.1.30.0.dylib"

# build and install
cargo install --path . --features tools,coreml
reco-minimap --help
```

Put the `export ORT_DYLIB_PATH=…` line into `~/.zshrc` so it survives new terminal windows. If the variable is missing, the program tells you instead of hanging.

If you cannot use CoreML, build with `--features tools` and pass `--ep cpu` (about 9× slower on an M4 Pro).

### macOS app

**Reco Minimap.app** is a small signed launcher (Swift, in `mac/`), built the same way as Reco Trainer's. It shows the interface in its own window and runs the Rust program (the *payload*: `reco-minimap` plus ONNX Runtime with CoreML) in the background. Payloads live in `~/Library/Application Support/Reco Minimap/payloads/<version>/`, the log in `~/Library/Logs/Reco Minimap/reco-minimap.log`. Quitting the app stops every job.

Updates come as signed payloads from the GitHub releases (`Reco.Minimap.Payload.<version>.zip` plus `.sig`, Ed25519). At start the app asks *Version … is available. Install now?* (or use *Reco Minimap → Check for Updates…*); it waits while a job is running, checks the signature, switches over and restarts. A payload with a missing or wrong signature is never used; projects are not touched.

```bash
swift mac/tools/payload-signing.swift keygen   # once: key in ~/.reco-minimap/payload-signing.key,
                                               # paste the printed public key into mac/Sources/LauncherCore/PayloadKey.swift
export RECO_ORT_DYLIB="$HOME/ortvenv/lib/python3.14/site-packages/onnxruntime/capi/libonnxruntime.1.30.0.dylib"
export RECO_SIGN_IDENTITY="Developer ID Application: …"   # leave out for an ad-hoc signature (this Mac only)
mac/scripts/build-payload.sh                   # signed payload from the Rust build
mac/scripts/package-app.sh                     # mac/dist/Reco Minimap.app with the payload seeded inside
mac/scripts/package-dmg.sh                     # disk image
RECO_NOTARY_PROFILE="…" mac/scripts/notarize.sh   # notarize with Apple and staple
mac/scripts/release-payload.sh                 # payload zip + .sig for a GitHub release
mac/scripts/run-mac.sh                         # build and start the launcher for development
```

ffmpeg and ffprobe are not inside the app; install them with `brew install ffmpeg`. On the command line the payload's `bin/reco-minimap` works as before.

### Windows and Linux zips

`scripts/package-platform.sh` (and the workflow `.github/workflows/platform-zips.yml`, run by hand or on a `v*` tag) builds a zip per platform with the program, ONNX Runtime and a start script: **Start Reco Minimap.bat** on Windows, `start-reco-minimap.sh` on Linux. Unpack, install ffmpeg, double-click the start script; the interface opens in the browser. The included ONNX Runtime runs on the CPU; for CUDA or DirectML put a GPU build next to the program as described below.

### Linux

```bash
sudo apt install ffmpeg
python3 -m venv ~/ortvenv && ~/ortvenv/bin/pip install onnxruntime
export ORT_DYLIB_PATH=$(find ~/ortvenv -name "libonnxruntime.so*" | head -1)
cargo install --path . --features tools
```

**NVIDIA GPU (CUDA):** install the GPU build instead (`pip install onnxruntime-gpu`), plus CUDA 12.x and cuDNN 9 (the pip route `pip install nvidia-cudnn-cu12 nvidia-cuda-runtime-cu12` also works if you add their `lib` folders to `LD_LIBRARY_PATH`). Then run with `--ep cuda` (or `--ep auto`). `--ep tensorrt` is faster still, but needs TensorRT 10 and builds an engine on the first start (a few minutes, cached in `~/.cache/reco-minimap/tensorrt`). No extra cargo feature is needed: the provider is picked at run time.

### Windows

```powershell
winget install Gyan.FFmpeg
winget install Rustlang.Rustup
```

Download an ONNX Runtime build from <https://github.com/microsoft/onnxruntime/releases>, unpack it, and tell the program where `onnxruntime.dll` is (version 1.24 or newer):

| GPU | Download | Run with |
|---|---|---|
| NVIDIA | `onnxruntime-win-x64-gpu-<version>.zip` + CUDA 12.x and cuDNN 9 on `PATH` | `--ep cuda` |
| Any DirectX 12 GPU (NVIDIA, AMD, Intel) | NuGet package `Microsoft.ML.OnnxRuntime.DirectML` (a `.nupkg` is a zip; take `runtimes\win-x64\native\onnxruntime.dll`) | `--ep directml` |
| none | `onnxruntime-win-x64-<version>.zip` | `--ep cpu` |

```powershell
setx ORT_DYLIB_PATH "C:\onnxruntime\lib\onnxruntime.dll"
cargo install --path . --features tools
reco-minimap --help
```

(Open a new PowerShell window after `setx`. Alternatively copy `onnxruntime.dll` next to `reco-minimap.exe`; it is found there automatically.) `reco-minimap ui` uses the standard Windows file dialogs. To process a whole game in sections, use `scripts\run_game.ps1`.

### Choosing the compute device

| `--ep` | Platform | Notes |
|---|---|---|
| `cpu` | all | default |
| `auto` | all | CUDA, then DirectML (Windows) or CoreML (macOS, if built with the `coreml` feature), otherwise CPU - it prints what it chose |
| `cuda` | Linux, Windows | NVIDIA, CUDA 12 + cuDNN 9; fails with an explanation if the runtime lacks the provider |
| `tensorrt` | Linux, Windows | NVIDIA, fastest, slow first start |
| `directml` | Windows | any DirectX 12 GPU |
| `coreml` | macOS | build with `--features tools,coreml`; `--units` selects GPU/ANE |

`--device N` picks the GPU if you have more than one. Explicit choices never fall back silently: if the provider is missing you get an error, not a slow CPU run.

### Optional: number model

```bash
reco-minimap fetch-ocr        # one-time download, about 11 MB
```

## Quick start

```bash
reco-minimap ui               # opens http://127.0.0.1:8788/
```

1. **Sport & model** – pick the sport; the model of Reco camera is used by default (*Download model* once). For your sport, import the folder exported by Reco Trainer – step 1 shows which ones exist.
2. **Video** – choose the full panorama (not the AI-cropped view).
3. **Calibration** – click the field landmarks, measure player sizes, detect shirt colours.
4. **Process** – choose segments and outputs, press *Start*.
5. **Live** (optional) – start the browser overlay for OBS.
6. **Evaluation** – numbers about a finished run.
7. **Statistics** – shot chart, zones, time sections, possession and key moments; cut clips of chosen moments.

Every button explains itself when the mouse rests on it (*💬 Hints* in the header turns that off). Long jobs show a progress window with remaining time; *Cancel* either stops and keeps what was written so far – the files are closed properly and play – or deletes the files of that run.

Results land in `<project folder>/out/` (default project folder: `~/reco-minimap-projekte/standard`).

New here? The [walkthrough](docs/WALKTHROUGH.md) explains how the program is meant to be used: set up once per venue, then process each game, starting with a short trial run.

### Updating

```bash
reco-minimap update           # is there a newer version on GitHub?
reco-minimap update --yes     # build and install it (needs the Rust toolchain; takes a few minutes)
```

The interface runs the same check when it starts and shows a notice with an *Install now* button. Nothing is installed without that click or `--yes`. Restart the program afterwards.

## Shirt colours and goalkeepers

`colors` (or *Detect colours* in the interface) finds the two team colours and writes `teams.json`. In football, futsal, handball, hockey and lacrosse the goalkeepers usually wear a different colour. Declare it, otherwise a keeper in a green shirt is neither "home" nor "away" and is taken for a referee:

```json
{ "home": "#ffffff", "away": "#2f6bff", "home_gk": "#1ea03c", "away_gk": "#ffcc00" }
```

* `colors --court court.json` also looks for the keepers: players in the goal areas whose colour belongs to neither team. It assigns each keeper to the team whose outfield players stand on his side of the pitch in the same frame (so it does not matter that teams change ends at half-time). If that evidence is thin it says so - then swap the two with `--gk-swap`, or with *Swap goalkeeper colours* in the interface.
* By hand: `--home-gk #hex --away-gk #hex`. `--no-gk` ignores stored keeper colours. Either keeper may be left out if only one team has a keeper kit.
* A keeper is counted as a member of his team (the fifth, sixth ... player slot) and drawn in the team colour **with diagonal stripes** (stripe colour: black or white, whichever contrasts; set it with `--draw-home-gk` / `--draw-away-gk`, or `--no-stripes` for plain dots). The browser overlay for OBS stripes them too.
* **Only where it makes sense:** the options exist for football, futsal, handball, hockey and lacrosse. In basketball, volleyball, rugby, American football and custom pitches the interface does not show them, `colors` does not look for keepers, and keeper colours or `g` marks found in an old `teams.json` or squad list are ignored (with a note).
* If a keeper's kit is almost the same colour as the referee's (both black, say), the program cannot tell them apart by colour; use a different `--ref-color` or let the model's referee class decide.

## Tactics board scenes

For a tactics board ("what if" from a paused moment) `reco-minimap snapshot` cuts one moment out of a run and writes a **scene file** (JSON: field lines in metres, players with team, number, keeper flag and trail, referees, ball) and, if you like, an **SVG** drawing of it. `reco-minimap svg` redraws a scene file, for example after a board app has moved the players. Format and SVG structure: [docs/BOARD.md](docs/BOARD.md).

`reco-minimap board` opens the **tactics board** in the browser (also in the interface, step 6 · Evaluation): pause a run at a moment, drag players and the ball, draw arrows and freehand lines, add **steps** to play a "what if" line (the players glide from step to step), swap ends, change numbers and keepers, then save the scene or export SVG/PNG. It is a web page, so it works the same on a laptop, an iPad or an Android tablet; Apple Pencil and touch are supported. For a tablet on the same Wi-Fi start it with `--lan` and open the printed link on the tablet (the link carries a secret key; use it only on networks you trust). `--export board.html` writes the page as a single file that opens without the program (load a scene there with *Open*).

```bash
reco-minimap board scene.json --states game.jsonl --at 12:34 --court court.json --teams teams.json
```

With `--states` a new scene is cut from the run (overwriting `scene.json`); without it an existing scene is opened as you saved it.

```bash
reco-minimap run game.mp4 --model … --court court.json --teams teams.json --json game.jsonl
reco-minimap snapshot game.jsonl --court court.json --teams teams.json --at 12:34 --trail 5 --out scene.json --svg scene.svg
```

### 3D viewer (alpha)

Step 6 · Evaluation opens a finished result (`.jsonl`) as a 3D scene in the browser: four cameras (stand, from above, behind the basket or goal, following the ball), slow motion and single frames, trails of the last 3 s, the events of the run, nearest opponent, distance to the basket or goal and running speed. A whole game works, the page loads it in windows. It runs locally and needs no internet; `court.json` must be in the project.

**Game video in sync:** small in the picture (drag it, change its size), side by side or one above the other at equal size. While playing the video is the clock and the scene follows. The video is the one recorded in `<name>.dets.jsonl`, otherwise the project's current video (the viewer then asks you to check that it belongs to the result); *Choose video …* takes another one. It must be a format the browser plays: H.264 in MP4 works everywhere, HEVC depends on browser and computer.

**Alpha:** offered for `basketball`, `futsal` and `football` only, and tried on synthetic recordings only. Know what is measured and what is not:

* **Positions, numbers, teams and events** come from the result. Pale figures are occluded or lost, their position is an estimate. Holes of more than 1.5 s stay empty.
* **Running and arm movements** are illustration. The run does not detect poses.
* **Ball height** is not in the result. In basketball a flight is drawn as a parabola between release and arrival, and every detected shot goes to the rim, a miss too. In futsal and football the ball always stays on the ground, so high balls are displaced.

Other programs may add optional fields to the JSON lines, and the viewer then uses them: `ball.z` (height in metres), `z` of a player (height of the feet in a jump) and `pose` of a player – 17 joints in COCO order as `[dx, dy, dz, confidence]` in metres from the middle of the hips along the field axes, `dz` upwards, `null` for a joint that was not found.

## Sports

Profiles carry the field size, line markings, calibration landmarks, team size, referee slots and speed limits. Dimensions are the common international standards; real venues often differ slightly, and calibration scales the corners to your field.

| id | Sport | Field (m) | Players per team | Referee slots |
|---|---|---|---|---|
| `football` | Football (soccer) | 105 × 68 | 11 | 3 |
| `futsal` | Futsal | 40 × 20 | 5 | 2 |
| `basketball` | Basketball (FIBA) | 28 × 15 | 5 | 2 |
| `handball` | Handball | 40 × 20 | 7 | 2 |
| `hockey` | Hockey (field) | 91.4 × 55 | 11 | 2 |
| `rugby` | Rugby union (incl. 2 × 10 m in-goal) | 120 × 70 | 15 | 3 |
| `lacrosse` | Lacrosse, men's field | 100.6 × 54.9 | 10 | 3 |
| `american_football` | American football (incl. end zones) | 109.7 × 48.8 | 11 | 7 |
| `volleyball` | Volleyball | 18 × 9 | 6 | 2 |
| `custom` | Any other sport: rectangle with halfway line and centre circle | you set it | you set it | you set it |

Ice hockey is not included yet. A new sport needs one function in [`src/sport.rs`](src/sport.rs) (lines and landmarks) and its name in `scripts/gen_i18n.py`.

## Models from Reco Trainer

**Default: the model of Reco camera.** Without a choice, reco-minimap uses the general detection model that `reco camera` uses for its AI camera (Ultralytics YOLO26n, COCO classes *person* and *sports ball*, AGPL-3.0, from the [video-stitcher release](https://github.com/reco-project/video-stitcher/releases)). It works for every sport without training, but knows no referees (they are found by shirt colour) and finds the ball less reliably than a model trained for the sport. Step 1 downloads it once for all projects (10.4 MB, checksum checked); on the command line:

```bash
reco-minimap fetch-model                       # or: --from /path/to/yolo26n.onnx (a copy already on this computer)
reco-minimap run game.mp4 --model camera …
```

For the chosen sport, step 1 also shows which Reco Trainer models are imported and which ones the public model hub of Reco Trainer lists (loading from the hub comes later). A model trained for the sport is usually better and is one click away.

A Reco Trainer export is a folder with `runtime.json`, `model-card.json` and an `.onnx` file. In the interface choose *Choose folder and import …*; on the command line:

```bash
reco-minimap import-model /path/to/export --to ~/reco-minimap-projekte/standard/models
```

The import

* verifies the SHA-256 of the weights against `model-card.json` / `runtime.json` and **refuses a damaged file**,
* reads sport, classes and input size,
* copies the model into the project (an existing import is never overwritten),
* selects the sport automatically when the model names one (`soccer`, `fussball`, `field_hockey` … are recognised).

A bare `.onnx` file works too; a `runtime.json` with the default classes is generated.

**Expected model layout** (`rf-detr-imagenet-v1`): input `input` `[1,3,512,512]` (RGB, ImageNet normalisation), outputs `dets [1,300,4]` (normalised `cx cy w h`) and `labels [1,300,N]` (class logits, sigmoid). Classes are taken from `runtime.json` (`ball`, `player`, `referee`, `ignore`; `goalkeeper` counts as player, `puck` as ball).

## Jersey numbers and substitutions

```bash
reco-minimap fetch-ocr
reco-minimap run pano.mp4 --model … --court court.json --teams teams.json \
    --numbers --roster-home 4,7,10,12,23 --roster-away 3,6,8,15,9 [--hires pano_large.mp4]
```

* **Goalkeepers:** in sports with a keeper kit (football, futsal, handball, hockey, lacrosse) mark them in the squad with `g`, `gk` or `tw` behind the number: `--roster-home 1g,4,7,10,12gk`. Once the keeper colour is set (see *Shirt colours and goalkeepers*), a keeper's number is chosen only among the keepers and everyone else's only among the outfield players. That removes the commonest mix-up (keeper vs. outfield) and makes the keepers' numbers almost certain. Without a keeper colour the marks have no effect. The JSON output carries `"keeper": true` for these players.
* The number is searched in the upper torso crop (the region that differs most from the shirt colour) and read by the PP-OCRv4 recognition network. **With a squad list the reader only chooses among those numbers**, which is far more reliable than free reading.
* Readings are collected as votes per player slot. Only readings that are more often right than wrong vote (measured: 94 % right from a confidence of 0.9, about half at 0.6, worthless below 0.5). A number is shown after about two clear readings and stays until someone else's evidence wins; uncertain reads stay empty instead of guessing.
* **The whole game at once (video, both squads given).** A slot is not a person: in a scramble two dots can swap players unnoticed. After a video run (`--json`) and in `replay` the numbers of all players are therefore decided together over the whole game: one number per player at a time, numbers may change hands only where two dots came close or a slot was lost, every reading counts by its reliability. `identity.source` is then `game`. What no reading supports stays without a number. Measured on one real game (panorama 3840 x 1040, control readings withheld from the program): right in 74-76 % of the numbers shown across gaps of up to 10 s and 84-85 % across gaps of up to 2 s, against 25-33 % before; about one in five player entries carries a number by the readings alone. That is **not** enough for exact playing times.
* **Looks (video, both squads given).** Shoes, socks, tights, sleeves, hair and height tell team-mates apart while no number can be seen. The clear number readings of the same game teach which look is whose (`src/look.rs`; no faces, no network, nothing kept beyond the game; the descriptions are part of the `--dets` file). On the same game about 48 % instead of 21 % of the player entries carried a number, right in 72-79 % of the control cases (program from outside; 78-79 % in the cross-validation). A third of the picture was covered in the video used for this, so it is likely to be a little better in practice.
* **Who is who over the whole game (`run … --players`, or `players` for a finished result).** Three things decide together, as a person watching would do it: *who can be on the court* (the line-up between two stops of the clock), *number and looks* (a small network of 0.7 million values learns the players of this one game from its clearly read numbers – number, hair, sleeves, shoes) and *where somebody can have got to* between two pictures. `src/persons.rs` follows boxes only while there is no doubt, deals out the players over all of these pieces at once and closes gaps from the position before and after; `src/net.rs` is the network, plain Rust on the processor, no model file and no weights from elsewhere. What stays doubtful is a dot without a number.
  * **No face recognition, nothing is kept.** The pictures of the players lie in a temporary file that is gone when the program ends, the networks are never written to disk.
  * **It checks itself.** Around every clear reading the pictures are hidden and the reading is asked for. With fewer than 75 % right, or too few readings, the result stays as it was. The outcome is printed and stored as `players_check` in the first line of the result.
  * **Measured on one real game**, on which the rules were also set: 679 hidden readings asked for, 376 answered, 343 of them right (91 %); during play 3.8 (home) and 4.0 (away) of five players carried a number. Another hall, other cameras and other shirts are **not tested yet**.
  * **What it needs:** `--json`, `--numbers`, both squads, players large enough for some clear numbers (at least 60 in the video), best a scoreboard with a readable clock. Without it anybody of the squad is possible at any time (untested). Between two stretches of play the line-up is unknown: there the dots carry no number.
  * **The detector sets the limit.** A player it does not find cannot be named. Good labels – every player, also half hidden ones, and referees as a class of their own – help more than anything here.
  * **Time:** 64 minutes for a game of 91 minutes on two processor cores; more cores share the learning (up to eight).
* **Shirt colours are checked by the numbers.** A clearly read number that only one squad has tells the team. If the colours set disagree, the run warns and names the measured ones; `replay` uses them right away (`--keep-colors` keeps yours).
* **The "11".** The recognition model sees no text in two thin strokes, so an 11 was never read (0 readings in a whole game). `ocr::two_bars` looks for exactly that – two upright strokes of equal height close together, nothing beside them – on every visible player of about 120 px or more, if a squad has an 11. Checked against the official report of one game: of 190 such readings while the clock ran, 188 fell into minutes the player was on the court. Tried on light numbers on a blue shirt only.
* **Shot clock (`src/scoreboard/shot.rs`).** A display near the camera that people walk past. Every frame is compared with all values 0–60 and a dark display along the segments; the course of the whole video then follows the rules (one less per second, reset to 24 or 14, a time-out counts from 60). The calibration is corrected on the video, the drift of the camera followed minute by minute. A frame with somebody in front says nothing, more than two seconds of it are reported as unknown, and a place where nothing counts down gives no result instead of a guess. Measured on one game: 97 of 99 hand-read frames right, two without a number, none wrong; the display is visible in about 95 % of the frames; all four time-outs of the official report found, none too many. One hall, one camera position; not available for live sources.
* **Possessions (`src/tools/possessions.rs`).** Each reset of the shot clock begins a stretch; the end attacked follows from where the players are at its end and which way they and the first of them moved, so that fast breaks count too. Stretches in a row at the same end are one possession: with the game clock running in between it had a second chance, otherwise there was a foul or a ball out. Which end is whose follows from the field goals on the scoreboard; fewer than 8 of them, or less than 80 % that fit, and nothing is reported. Measured on one game, on which the rules were also set: 39 of 41 baskets at the right end (the other two were put on the board late), 24 of 24 randomly chosen stretches right on the video, 8 second chances looked at: 7 rebounds, one ball that went out. A steal that is lost again before anybody crosses the court is not seen. `stats` lists them under `possessions`.
* **Line-ups and minutes (basketball, scoreboard read).** Nobody is substituted while the game clock runs, so one clear look at a number anywhere between two stops is enough for the whole stretch (`src/lineups.rs`). The statistics choose the most plausible five of every stretch over the whole game and take minutes, substitutions and plus/minus from them. Compared with the official match report of one game: the right player for 96-98 % of the playing time (home, nine players; guessing: 56 %) and 99 % (away, six players; guessing: 83 %). Minutes per player were off by about a minute on average (home up to a minute and a half), by up to about four minutes for single players. A player whose number is never read gets only the minutes nobody else can have played.
* **Deduction.** The numbers of a team are assigned jointly every frame (Hungarian method over players × squad numbers), so the inferences a person would make come out of the same step: a partly visible number counts for every squad number it fits (a lone "4" with a 34 but no 4 in the squad is the 34); one number belongs to one player at a time (if a teammate is clearly the 4, the half-read one gets the runner-up); and with all players of a team on the field, a known line-up and all but one identified, the last one is the remaining number. Deduced numbers carry `"status": "inferred"`. Without both squads, numbers are propagated along each continuous trail after a video run, backwards too (`--no-backfill` turns either step off).
* Players with a well-established number are re-read less often; the reads go to the players still unknown.
* `--hires` reads numbers from a higher-resolution export of the same panorama (same timeline); detection keeps using the smaller video.

**Resolution decides.** Measured on synthetic digits with rotation, blur, fabric folds and heavy compression:

| digit height | correct, free reading | correct, with 14-number squad |
|---|---|---|
| 6 px | 25 % | 43 % |
| 8 px | 83 % | 90 % |
| 10 px | 92 % | 92 % |
| 12 px and up | 95–100 % | 100 % |

Confident reads (≥ 0.8) were 100 % correct from 8 px up. A back number is roughly 12 % of the player's height, so you need players of about **80 px or more**. At the end of every run the program prints how tall players are in your source and whether that is enough. Real jerseys are harder than synthetic ones, so treat these numbers as optimistic.

**Substitutions** are reported when

1. the confirmed number of a slot changes (`#7 → #12`), or
2. a player was last tracked within 1.5 m of a sideline (the long sides), was gone for at least 3 s, and someone appears within 2 m of a sideline – a *possible* substitution; if the same number comes back, nothing is confirmed. Players hidden in a crowd or under the basket, and moments when several slots drop out at once, are not reported; a slot reports at most once in 20 s.

They appear in the log, in `events` of every JSON record, in `reco-minimap stats` and as a banner in the live overlay.

## Game situations (scenes)

```bash
reco-minimap run pano.mp4 … --scenes          # also: live … --scenes, or the checkbox in the interface
```

Dead-ball formations are easy to see from tracked positions: players stand in characteristic places and hardly move. reco-minimap recognises, per sport:

| Sport | Recognised |
|---|---|
| Basketball | tip-off · free throw · throw-in (inbound) · substitution · 2- and 3-point attempts (needs the ball) |
| Football | kick-off · penalty · corner · throw-in · substitution |
| Futsal | kick-off · kick-in · corner · penalty · substitution |
| Handball | throw-off · 7 m throw · throw-in · substitution |
| Hockey (field) | centre pass · penalty stroke · substitution |
| Rugby · Lacrosse | kick-off · face-off |

Each scene must hold for 1–2 s before it fires, and fires once per formation. Events carry team, side, position and a confidence; they appear in the log, in `events` of the JSON records (`"type": "scene"`), in `stats` and as a banner in the live overlay.

* **2/3-point attempts** fire when the ball leaves the shooter's hands towards a basket and are classified by the release position; they are flagged `borderline` within the position error of the arc. Whether the shot went in is **not** detected.
* The full catalogue, including what is feasible but not implemented (timeouts, free-kick walls, scrums, snap formations …) and what is not possible from positions, is in **[docs/SCENARIOS.md](docs/SCENARIOS.md)**.
* **Verified on constructed formations only** – positive cases and the look-alikes that must not fire. Expect to tune thresholds on real games.

**Playing direction.** The team of an attempt is the team of the player who last held the ball, so a misread shirt colour gives the attempt to the wrong team. If you know which end the home team attacks at the start, set it: in the interface in step 3 (*Playing direction*), on the command line with `--home-attacks l|r` and, if the video contains it, `--switch-at mm:ss` for the change of ends. Shots, free throws, corners, penalties and 7 m throws then count for the team attacking that end. Without a setting, `stats` estimates the direction from the attempts themselves (also a change of ends) and applies it only when at least 6 attempts give a clear majority (70 %); step 7 shows the direction, where it came from and how many attempts it moved.

## Statistics

Step 7 of the interface, or on the command line:

```bash
reco-minimap stats out/game.jsonl --court court.json --json out/game.stats.json
reco-minimap clip game.mp4 --at 312.4,1290 --before 6 --after 4 --out out/clips
reco-minimap reel game.mp4 --at 312.4,1290,1305 --label Highlights --out out/videos
```

The statistics count **attempts**; whether a shot went in is not visible to the detection directly. The **score is estimated** from how play restarts after a score, and every scoring event lists its evidence so you can check it in a clip.

| Part | What it shows |
|---|---|
| Key figures | attempts per team, possession, how often the ball was found, duration |
| Shot chart | every attempt at its place (basketball: from game situations, so they must be on while processing; goal sports: a fast ball flight that starts within range and points at a goal), shaped by kind, as chart or table |
| Attempts by zone | density on the field and the share of each zone (per sport: e.g. restricted area / paint / mid-range / corner 3 / above-the-break 3 in basketball, goal area / penalty area / outside in football, 6 m / wing / back court / 7 m in handball) |
| Time sections | attempts in equal parts of the video (4 in basketball, hockey, lacrosse and American football, 5 in volleyball, otherwise 2) with the home – away difference; there is no game clock |
| Possession, thirds | share of time each team holds the ball; for field sports the share of the ball in each third |
| Positions | heat maps of home, away and the ball |
| Team shape | width and depth of each team, with and without the ball, over time, and the average line-up per time section (from positions only) |
| Score (estimated) | basketball: a 2- or 3-point attempt followed within 10 s by an inbound of the other team from the end line under that basket (free throws are not counted); football, futsal, handball, hockey, lacrosse: a kick-off / throw-off / centre pass / face-off by the other team shortly after an attempt (not at the start of the video or after the change of ends). *likely* when both teams fit, *possible* otherwise. Volleyball, rugby and American football: not possible from positions |
| Score from the scoreboard | basketball with `run --scoreboard`: the score read from the hall's board in the panorama; every +1/+2/+3 goes to the fitting attempt just before it, the shooter with a probability and whether the number was read or inferred, otherwise the team only; *points per player* |
| Playing time per player | time on the field per jersey number and team; every continuously tracked trail counts for the number read most often on it (needs *Read and show jersey numbers*); names from the squad of step 4 |
| Player statistics | basketball with a scoreboard: per jersey number minutes, points, made 3PT/2PT/FT, misses (detected attempts only) and +/− (team points for minus against while on the court); the shooter as in live mode; marked as determined electronically and possibly wrong **Shots from the field carry no name**: checked against an official report the choice was right for 8 of 46 baskets and wrong for 21, so it is only kept as `guess`. **Free throws** are named when a number was read at the line, about 8 of 20, hardly ever wrongly; missed ones are not counted reliably. For shooters, misses and fouls use the match report: `stats --report`. |
| Key moments | attempts, game situations, confirmed substitutions; tick them and cut short clips into `out/clips/`, or join the selection into one video |
| Videos | several moments joined into one video: highlights, everything of home or away, or one video per player (`YYYY.MM.DD_Player13.mp4`, a second game that day gets `_2`) into `out/videos/` |

## Live mode and OBS

```bash
reco-minimap live <source> --model … --court court.json --teams teams.json \
    --size 1920x1080 --fps 25 [--numbers …]
```

`<source>` is anything ffmpeg can read: a file (use `--realtime` to play it at native speed), `srt://…`, `rtmp://…`, `udp://…`, a growing file (`file:live.mkv --in-args '-follow 1'`), a capture device.

* **OBS:** add a *Browser* source with `http://127.0.0.1:8765/`, width 1400, height 800. The background is transparent.
* Detection runs as fast as it can (about 2–3 updates per second on an M4 Pro); the page predicts player movement from position and velocity and draws at the browser's frame rate.
* Data for other programs: `/events` (server-sent events) and `/state.json`.
* URL parameters: `?floor=1` dark floor for testing, `?lead=0.2` predict further ahead (negative = less, to match the stream delay), `?minalpha=1`, `?debug=1`.
* Use `--host 0.0.0.0` to reach it from another computer. This also makes the overlay and position data (`/state.json`) visible to everyone on that network.

### Live ticker

**Full guide with a picture and installation steps: [Live ticker (English)](docs/TICKER.md) · [Live-Ticker (Deutsch)](docs/TICKER.de.md) · [Fil en direct (Français)](docs/TICKER.fr.md) · [Resumen en directo (Español)](docs/TICKER.es.md).**

![How the live ticker works](docs/img/ticker-flow.en.svg)

While `live` runs, **`http://127.0.0.1:8765/ticker`** is a text feed for phones and browsers: substitutions and (with `--scenes`) game situations such as kick-off, throw-in, corner, penalty, free throw and shot attempts, newest first, with the video time. It works for every sport, in German, English, French and Spanish (the viewer picks the language on the page, `?lang=fr` presets it). The *Share* button hands the link to the phone's share sheet. For other devices on your Wi-Fi start with `--host 0.0.0.0` and send `http://<this-computer>:8765/ticker` (in the interface: *Reachable from other devices on the network*, the link is shown ready to copy).

**Names or numbers:** `--ticker-names numbers|names|both` (default `numbers`). Names come from the squad lists, written after the number with `:` or `=`: `--roster-home "7:Anna Müller, 12:Ben, 1g:Tom"` (the keeper mark still works; names may contain spaces, not commas). With `numbers` the names are **never sent** to any device, which is the safe setting for youth teams; with `names` or `both` the page gets a switch (Numbers · Names · Both) so each viewer can reduce it, and `?show=numbers` presets a link. A number without a name is shown as `#7`. `--home-name` / `--away-name` set the team names in the header.

**Manual release:** with `--ticker-approve` (in the interface: *Manual release*) detected events first wait in a queue. Open **`http://127.0.0.1:8765/ticker/admin`** on the same computer: each entry has *Release* or *Discard*, *Release all* publishes the queue, and a published entry can be *taken back* (viewers' pages drop it on their next refresh). The switch *Manual release* turns the queue on and off during the match. The audience only ever sees released entries. The release page works only from this computer (connection, `Host`, `Origin` and a marker header are checked), shows names even when the public page is set to numbers, and is not available over `--host 0.0.0.0` from other devices. The queue keeps the latest 200 waiting entries.

**Simulate it on a video (`liveticker.json`):** to see before a game how good or bad the ticker would be, let it run on a recorded video. `run … --ticker-json out/game.liveticker.json` (in the interface: output *Live ticker file* in step 4) writes everything the live ticker would have published, in the format of the live hub's `ticker.json`, plus a `simulation` block: entries, entries per 10 minutes, confirmed and possible substitutions, game situations by kind, and the longest silence. For a result that already exists: `reco-minimap ticker out/game.jsonl [--out FILE] [--export DIR]` (`--export` adds the static ticker page). Step 7 shows the numbers and opens the ticker page as viewers would have seen it. `live … --ticker-json FILE` keeps the same file current during a live game.

**On your own web site:** `--ticker-export <folder>` writes the ticker as **static files** (`ticker.json`, `ticker.html`, `ticker.js`, `index.html` with copy-paste snippets, `.htaccess`) and keeps `ticker.json` current. Put the folder on any web space (SFTP, Nextcloud, Cloudflare Pages, GitHub Pages ...), or let the program upload it for you with `--ticker-push` (uses `curl`; the password in an address is never printed, special characters in it are written percent-encoded, e.g. `@` as `%40`):

* **Your web space's FTP/SFTP access (simplest, nothing to install on the server):** `--ticker-push sftp://user:password@server/htdocs/ticker/ticker.json` (also `ftps://`; plain `ftp://` works but sends the password unencrypted). The program overwrites that one file in place - it uploads under a temporary name and renames, so a visitor never reads a half-written file - and creates missing folders. Upload the other files from the export folder once.
* **WebDAV (Nextcloud ...), S3/R2 or a Cloudflare Worker:** `--ticker-push https://…/ticker.json [--ticker-key TOKEN] [--ticker-push-method PUT|POST]`; `https://user:pass@host/…` is basic authentication.

A script running in a visitor's browser cannot write files on your server; that is why the program does the sending and the page only reads. Then embed it:

```html
<!-- anywhere: an iframe (options: lang, show, theme, max) -->
<iframe src="https://example.org/ticker/ticker.html?embed=1&lang=de" style="width:100%;height:480px;border:0"></iframe>
<!-- or the widget: plain JavaScript in a shadow root, takes your page's font, colours via CSS variables -->
<script src="https://example.org/ticker/ticker.js" data-feed="https://example.org/ticker/ticker.json" data-lang="de" data-max="20"></script>
```

There is no code to install on the web server, so there is nothing to hack there. Only released entries and, with `numbers`, no names ever reach those files; the hub, the positions and the release page stay on your computer. If the page and the files are on different domains the files' server must allow cross-origin reads of `ticker.json` (the supplied `.htaccess` does that for Apache; an iframe needs nothing). The widget shows *offline* when the sender stops (it writes a heartbeat every 10 s).

The feed is built from automatic detection (jersey numbers need `--numbers`, and a *possible* substitution is marked unconfirmed), so it can be wrong or late; it keeps the last 600 entries and a phone that joins late catches up. Open it from outside your network only through a tunnel or server you control: the hub itself has no login.

Opt-in `--adaptive-live` selects tiles near recent observations between full
searches (`--sweep-secs 2`). Four rotating recovery tiles per update also search
away from known players (`--ball-search-tiles 4`, `0` disables this). Live OCR
runs in a bounded background worker (`--ocr-secs 2`), rejecting stale/reused-track
results. `--workers 2` enables parallel model sessions; worker count is also
selectable in the UI. The JSON `performance` object reports
tile counts, inference time and dropped frames; `?debug=1` displays the counters.
This prioritizes fresh updates, **not exhaustive frame processing**. Latency is
measured from decoded-frame arrival, not from the camera. Adaptive search can
miss fast objects between sweeps; it remains experimental and does not affect
`run`. See [implementation and limitations](docs/ADAPTIVE_LIVE.de.md).

Important: the minimap needs the **same full panorama you calibrated on**. The AI-panned view that `reco camera` writes is a moving crop and cannot be used.

## Command-line reference

| Command | Purpose |
|---|---|
| `ui` | Browser interface (`--port 8788`, `--no-open`, `--no-update-check`) |
| `calibrate <video>` | Click field landmarks → `court.json` (`--sport`, `--time`, `--lang`; custom: `--length --width --team-size --referees`; `--lens fisheye|panorama|none` also estimates the lens distortion – `panorama` for wide all-round pictures as from Reco (default for very wide pictures), `fisheye` for a curved picture; the page can also find the field automatically from its painted lines once you tick which corners are outside the picture, pick the line colour and strike out lines of other sports. Started from the interface, the page opens inside it) |
| `selfcheck <video> --model …` | Run the model on sample frames and report players per frame, ball hits, speed (`--annotate dir` writes marked PNGs) |
| `scales <video> --model …` | Measure player size per image row → `scales.json` for `--tile auto` |
| `colors <video> --model … [--court court.json]` | Detect the two shirt colours (and, with `--court`, the goalkeepers' for football, futsal, handball, hockey, lacrosse) → `teams.json` |
| `run <video> --model …` | Process a video → minimap / overlay / panorama+minimap / JSON |
| `live <source> --model … [--ticker-names numbers\|names\|both] [--home-name …] [--away-name …] [--ticker-approve] [--ticker-export dir] [--ticker-push url] [--host 0.0.0.0]` | Live overlay, data stream and the text ticker at `/ticker` |
| `replay <detections.jsonl> --court … --teams …` | Re-run tracking, ball and game situations from recorded detections (`run … --dets file`), without the video: seconds instead of minutes. Byte-identical to the run it was recorded from; use it to compare `--thr-player`, team colours or tracker changes |
| `players <video> --dets d.jsonl --into result.jsonl --court … --teams … [--minimap out.mp4]` | Who is who over the whole game (see [Jersey numbers](#jersey-numbers-and-substitutions)), for a finished result; `run … --players` does it right after the run. `--threads N`, `--effort 0.5` (shorter learning) |
| `stats <states.jsonl>` | Numbers about a run: slots, jumps, ball states, substitutions |
| `stats <states.jsonl> --json out.json --court court.json --report report.json` | Basketball: shooters, free-throw misses, fouls, minutes, substitutions and plus/minus from the official match report, each with its time in the video. The clocks are matched through the score (the report is kept by hand and drifts by up to two minutes). Contradictions within the report are listed. Format: JSON `reco-minimap-reference-events-v1` or one event per line, e.g. `1 9:08 home 4 2pt` (`src/tools/match_report.rs`). In the interface: put the file into the project folder as `report.json` or `report.txt` |
| `ticker <states.jsonl> [--out FILE] [--export DIR]` | The live ticker this result would have produced (`liveticker.json` with a summary) |
| `scoreboard-calibrate <video> [--time 60] [--out scoreboard.json]` | Locate the scoreboard in the panorama (basketball) → `scoreboard.json`; `run … --scoreboard scoreboard.json` reads it while processing |
| `scoreboard <video> [--scoreboard f] [--json out.jsonl]` | Read score, game clock, periods and breaks from the board; game logic (scores only go up by 1–3, the clock only runs down, a break timer runs without stops) bridges misreads and hidden stretches; `--raw` keeps the raw readings |
| `scoreboard <video> --scoreboard f --into result.jsonl` | Write the game clock of the whole video into a finished result, without analysing the players again. The clock is the most plausible course through all frames (`src/scoreboard/clock.rs`): digits that light one after the other, a drifting board and a roughly drawn clock frame are handled. Measured on one hall: 71 of 73 times read by eye within a second. Videos under about six minutes are read with the calibration as drawn The score is read the same way (157 of 159 control values right). Afterwards the columns are checked: the defenders stand nearer the basket and the shooter alone at the free-throw line, so a board set up with home and away the wrong way round is noticed and the result corrected (`--keep-columns` keeps your setting). |
| `shot_clock` in `scoreboard.json` | Optional second display: `{"corners": [[x,y] × 4], "gap_ratio": 0.45}`, the corners of the block of both digits (top left, top right, bottom right, bottom left; slanted as the digits are), set in step 1 of `scoreboard-calibrate`. `run` and `scoreboard … --into` then add `shot_clock` to every scoreboard event and `{"type": "shot_clock", "what": "timeout" \| "expired" \| "reset" \| "show" \| "hidden"}` (`show` with the `value` of every change); `stats` sums them up under `shot_clock`. The score graphic (`render`, `simulate`) then shows the shot clock; `"shot_clock": false` in the overlay's `scoreboard` hides it. |
| `scoreboard-check <raw.jsonl> [--reference report.json]` | Course of the game from raw readings; with a match report (play-by-play JSON) a comparison: period scores, missing / extra scores, clock differences |
| `scorers <result.jsonl> [--raw raw.jsonl] [--reference report.json]` | Replays a result as if live: every score change on the board with its shooter (free throw: the player alone at the line; field goal: the shot attempt, else the player nearest the basket), the delay behind the board, and with a match report how many shooters were right |
| `import-model <path> --to <dir>` | Verify and copy a Reco Trainer model |
| `fetch-ocr` | Download the number-reading model |
| `fetch-model` | Download the model of Reco camera (default model, all sports) |
| `update` | Look for a newer version on GitHub (`--check` only reports, `--yes` builds and installs it) |
| `ocr-bench <manifest.tsv>` | Measure the number reader on your own crops |

Common options (see `reco-minimap --help` for all):

| Option | Meaning |
|---|---|
| `--tile auto` / `512` / `512,1024` | Tile sizes; `auto` needs `scales.json` |
| `--every N` | Detect on every Nth frame (output stays at full frame rate) |
| `--start T` with `--end T` or `--duration T` | Process only a section of a longer video. `T` is seconds, `min:s` or `h:min:s`, e.g. `--start 12:30 --end 22:30`. Also applies to `selfcheck`, `scales` and `colors` |
| `--dets f.jsonl` | Record the detections of `run` for `replay` (record with a low `--thr-player`, e.g. 0.3, to compare thresholds later) |
| `--ep cpu\|auto\|cuda\|tensorrt\|directml\|coreml`, `--device N`, `--units all\|gpu\|ane\|cpu` | Execution provider and GPU number (see *Choosing the compute device*; `--units` is CoreML only: on M-series `all` ≈ `gpu`, the Neural Engine did not help for this model) |
| `--scenes` | Recognise game situations (throw-in, free throw, kick-off, penalty, corner, 7 m, 2/3-point attempts …) |
| `--home-attacks l\|r`, `--switch-at mm:ss` | Playing direction: the end home attacks at the start and the change of ends. Attempts and set pieces then count for the attacking team (also `stats`, `ticker`) |
| `--numbers --roster-home … --roster-away … --hires …` | Read jersey numbers and detect substitutions |
| `--thr-player 0.60 --thr-ball 0.30 --thr-ref 0.50` | Detection thresholds (defaults shown) |
| `--thr-player-low 0.30` | (`run`, `live`, `replay`) Player detections between this value and `--thr-player` keep an existing dot going but never start one. A model that is unsure in a crowd then still follows the players, without its false positives becoming players. Set it equal to `--thr-player` to turn this off |
| `--roi x0,y0,x1,y1` | Search only a band of the panorama (fractions) |
| `--minimap f.mp4 --alpha f.mov --pip f.mp4 --json f.jsonl` | Outputs of `run` (`--alpha-bg 0.6` adds a dark backing) |
| `--draw-home #fff --draw-away #2f6bff --ref-color #000` | Display colours, referee shirt colour |
| `snapshot <states.jsonl> --court … --teams … --at 12:34 [--trail 5] [--out scene.json] [--svg scene.svg]` | Cut one moment out of a run as a tactics-board scene (JSON) and/or SVG |
| `board [scene.json] [--states … --at … --court …] [--port N] [--lan] [--export board.html]` | Open the tactics board in the browser (move players, arrows, steps, save, SVG/PNG) |
| `svg <scene.json> [--step N] [--out x.svg]` | Draw a scene file as SVG (`--no-numbers`, `--no-trails`, `--no-stripes`, `--width`, `--draw-*`) |
| `--draw-home-gk #hex --draw-away-gk #hex`, `--no-stripes` | Stripe colour of the goalkeepers in the minimap; plain dots |
| `--home-gk #hex --away-gk #hex`, `--no-gk`, `--gk-swap` | Goalkeeper shirt colours, ignore them, exchange the two keepers' teams |
| `--roster-home 1g,4,7,12gk` | In a squad list, `g` / `gk` / `tw` behind a number marks a goalkeeper |
| `--min-alpha 1` | Keep undetected players fully opaque (default 0.8) |
| `--lang de\|en\|fr\|es` | Language of all messages (default: `RECO_MINIMAP_LANG`, else the system language, else English) |
| `--torso 0.18,0.50` | Part of a player box (top, bottom as shares of its height) that shows the shirt; adjust for figures with other proportions (`colors`, `run`, `live`) |
| `--shirt-match` | Take the torso colour from the pixels that match a known shirt colour. Helps with strong, distinct colours and with court areas painted in a team colour; leave off for light against dark |
| `--referees N` | Number of referee slots (default from the calibration); `0` for a game without referees |
| `--no-field-mask` | With `--tile auto`: tile the full picture width and only the measured rows instead of following the calibrated field |

> Interface, program messages and `--help` are available in German, English, French and Spanish. `--lang de|en|fr|es` selects the language of the messages; without it the program follows `RECO_MINIMAP_LANG`, then the system language, then English. The interface passes its own language to every job it starts.

`scripts/run_game.sh` processes a whole game in segments (for example quarters) and can composite the minimap into a broadcast video with ffmpeg.

## Output formats

`--json` writes one JSON object per processed frame (JSON lines). Coordinates are metres in field space: `x` along the length from the left, `y` along the width from the far sideline.

```json
{
  "t": 2.9,
  "players": [
    {"id": 1, "team": "home", "x": 8.0, "y": 3.0, "vx": 0.0, "vy": 0.0,
     "state": "visible", "alpha": 1.0, "jersey": 7}
  ],
  "referees": [
    {"id": 8, "team": "none", "x": 13.0, "y": 7.9, "vx": 0.0, "vy": 0.0,
     "state": "visible", "alpha": 1.0, "jersey": null}
  ],
  "ball": {"state": "held", "holder": 3, "x": 12.0, "y": 9.2, "vx": 0.0, "vy": 0.0},
  "events": [
    {"type": "sub", "kind": "confirmed", "team": "home", "slot": 3, "out": 7, "in": 12, "t": 512.34}
  ]
}
```

* `id` is a **slot**, not a person. Pair it with `segment` to identify a continuous tracking section. `identity.status` is `unknown`, `candidate` (read), `inferred` (deduced) or `conflict`; `identity.source` says how: `read`, `exclusion`, `lineup`, `tracklet` (filled in along the trail after the run) `game` (settled over the whole game) or `players` (assigned by `--players`); `identity.player` contains a provisional `{team, number}` key or `null`. `state` is `visible`, `occluded` or `lost` (position then is an estimate).
* After `--players`: during play `id` **is** a person (numbered from 1 in the order of both squads; from 1000 a dot without a number, from 100000 one taken over from the live tracker), `reads` keeps the clear readings of a frame, and the first line carries `line_ups` and `players_check`.
* `ball.state`: `held` (with `holder`), `flight`, `loose`, `unknown`.
* `events.kind`: `confirmed` (fresh number differs after re-entry; still a heuristic) or `possible` (leave and re-enter at a sideline). An OCR correction without re-entry no longer emits a substitution.
* Live records additionally carry `age_ms` (time from camera frame to result).

## Project folder

```
<project>/
  project.json     settings of the interface
  court.json       calibration (sport, field size, landmark pairs, error)
  scales.json      player size by image row
  teams.json       detected shirt colours
  models/          imported models
  out/             results
```

## Performance

Measured on a Mac with an M4 Pro, 2560×1440 panorama, RF-DETR small, one minute of basketball at every 10th frame:

| | |
|---|---|
| Per tile | CoreML ≈ 20 ms (CPU ≈ 207 ms, measured earlier on 1920×1080) |
| Tiles per frame | 15 with `--tile auto` and a calibration; 23 without the calibration (full picture width) |
| Per processed frame | ≈ 306 ms, of which more than 95 % is inference |
| Throughput | ≈ 3.2 processed frames per second → a 10-minute quarter at 60 fps and `--every 10` takes about 19 minutes |
| Parallel model sessions | no gain (the accelerator works one tile at a time) |

Lower cost with `--every N` and by keeping the calibration current, so that only the field is searched.

Since 0.15:

* **Tiles match the model.** The tile size follows the model's input (`--tile model`, also inside `--tile auto`). Before, the 1280-pixel camera model received tiles planned for a 512-pixel input – upscaled, with about six times the work per frame. `--tile-for 512` (in the interface: *More accurate for distant players*) brings back the smaller tiles for distant players, at that cost.
* **Adaptive tiles for videos:** `--adaptive` searches only where the players and the ball are about to be (their image motion is predicted; briefly hidden ones are kept for up to a second, the ball for 0.4 s), plus two rotating search tiles and a full sweep every `--full-every` seconds (default 1). It pays when the players occupy few of the tiles.
* **Batches:** a model exported with a variable (or fixed > 1) batch dimension gets several tiles per call (`--batch N`, default 4). The camera model has a fixed batch of 1 and runs as before.
* **Output videos** are encoded by VideoToolbox on a Mac where the size allows (up to 4096 px); libx264 needs about eight cores for a panorama-sized video, which the detection can use instead. `--vcodec libx264` keeps the old encoder.
* **Re-evaluation without the model (0.16):** `run --dets file.dets.jsonl` stores the detections and, with `--numbers`, the raw number readings (probabilities, so a different squad still works). `replay` applies them only to the same track, segment, team and box – if tracking turned out differently, the reading is rejected rather than given to someone else. The recording's thresholds and squads apply unless given otherwise. `--metrics file.json` writes the timings of a run.
* **Hardware decoding** (`--hwdec`) is off by default: software decoding of a 5760×1920 panorama runs at about 500 frames/s, far from being the bottleneck, and VideoToolbox does not decode H.264 wider than 4096 px. `replay` re-runs everything after the detector from recorded detections in well under a second per minute of video.

## Known limitations

* **Referees and ball** are the weakest detections with the model we tested. Referees are therefore also found by shirt colour (`--ref-color`); the ball is tracked with hysteresis and stays *unknown* when unsure. Better training data (balls of 12–15 px, referees) improves this more than any code change.
* **A flying ball** is projected onto the floor, so its dot is displaced.
* **Calibration** is a planar homography. Strongly curved stitches grow errors towards the edges; the page shows the error in metres.
* **Jersey numbers** are measured on synthetic digits and one real game and need large players (see above). Substitutions rely on numbers or on leaving and re-entering at a sideline; with neither, a swap on the field cannot be told.
* **Team colours** come from one colour sample per player. Automatic colour detection assumes people in shirts; for unusual figures or kits set the colours by hand. A player in front of court paint in the other team's colour can be assigned to the wrong team (`--shirt-match` reduces this for strong colours).
* **The detector decides.** On the footage we measured, about 4 of 10 players per frame reach the 0.60 confidence and about 8 reach 0.30. Tracking follows players on the weaker detections; in a scramble the live tracker swaps players unnoticed (on one game after about five seconds on average). `--players` repairs that for videos, not live.
* **Updates** build from source with `cargo`, so they need the Rust toolchain and a few minutes. No signed binaries are published.
* **Game situations** are rule-based and verified on constructed formations only. Ball-dependent ones (2/3-point attempts) fire only when the ball is tracked at the right moment, and whether a shot scored is not detected. Throw-ins can false-trigger when a player happens to stand still at the line during play.
* **Detection of other sports** was not tested with trained models; the field geometry is.
* Live input from real SRT/RTMP sources and the Neural Engine path are untested; a growing `.mkv` follows with a latency set by the muxer's cluster length.
* This README is in English only. The walkthrough and the scenario catalogue exist in all four languages and include the installation steps.

## Use as a Rust library

The core (`reco_minimap`, no dependencies) takes detections and gives you tracked state; the tools (`--features tools`) add video I/O, ONNX inference, the interface and the commands.

```rust
use reco_minimap::{Config, Minimap};
use reco_minimap::detect::{Class, Det};
use reco_minimap::geom::{HomographyProjector, Vec2};
use reco_minimap::sport::SportProfile;

let profile = SportProfile::football();
let projector = HomographyProjector::calibrate(&panorama_points, &field_points).unwrap();
let mut minimap = Minimap::new(Config::for_sport(&profile, home_rgb, away_rgb), Box::new(projector));

// detections in normalised panorama coordinates (cx, cy, w, h)
let state = minimap.process(t_seconds, &detections);
for p in &state.players { /* p.id, p.team, p.pos (metres), p.jersey */ }
```

Implement `geom::Projector` on top of your own panorama projection if a plain homography is not accurate enough.

## Development

```bash
cargo test --features tools              # core, tools, number decoding, substitutions, game situations, statistics, progress
python3 scripts/gen_i18n.py              # regenerate src/tools/i18n.js (all keys in all 4 languages)
                                         # program messages: tr!/trs! carry de, en, fr, es at the call site (src/tools/i18n.rs)
python3 scripts/make_test_assets.py      # synthetic panorama + stand-in ONNX for smoke tests
python3 scripts/coreml_probe.py <model>  # CoreML partitions and per-unit timing
cd web && npm ci && npm run build        # React interface -> src/tools/webui/ (committed, embedded in the binary)
cd web && npm run dev                    # live reload against a running `reco-minimap ui` on port 8788
node --test scripts/viewer3d_test.js     # core of the 3D viewer (ball flights, holes, times)
node scripts/ui_test.mjs <url> <project> # headless Chrome: 7 steps x 4 languages, hints, no untranslated keys
cd mac && swift test                     # launcher tests (payload store, signatures, update planning)
cargo run --example sports_sheet /tmp    # draw all field layouts
```

Layout: `src/` core library (geometry, sport profiles, detection decoding, tracker, ball, numbers, game situations, renderer); `src/tools/` video I/O, inference, calibration page, interface server, progress protocol, statistics, live hub, number reader; `web/` the React interface; `mac/` the macOS launcher; `src/bin/reco-minimap.rs` commands.

## License and credits

* reco-minimap is released under the **GNU AGPL-3.0**, the same license as the Reco workspace it is designed to join (see [LICENSE](LICENSE)).
* The number-reading model is the **PP-OCRv4** recognition network from [PaddleOCR](https://github.com/PaddlePaddle/PaddleOCR), ONNX export from [RapidOCR](https://github.com/RapidAI/RapidOCR), **Apache-2.0**. It is downloaded on request, not bundled.
* Detection models come from [Reco Trainer](https://reco.cam); check that you have the rights to the training material before sharing weights.
* The default model is **YOLO26n** by [Ultralytics](https://github.com/ultralytics/ultralytics) (**AGPL-3.0**), in the export that [Reco camera](https://github.com/reco-project/video-stitcher) publishes. It is downloaded on request, not bundled.
* The network for the player assignment is trained on your computer; the matrix products come from the [`matrixmultiply`](https://github.com/bluss/matrixmultiply) crate (MIT / Apache-2.0).
* The 3D viewer uses [three.js](https://threejs.org) r147 (**MIT**), bundled in `src/tools/vendor/` with its license.
* Built on [ONNX Runtime](https://onnxruntime.ai) through the [`ort`](https://github.com/pykeio/ort) crate and [ffmpeg](https://ffmpeg.org).

## Architecture update

Sport-specific scene and possession policies are now explicit and separate from
field geometry. Unsupported sports no longer inherit throw-in events or hand
possession; unseen hand possession expires after a configurable timeout (1.5 s
by default). See [architecture and migration notes (German)](docs/ARCHITECTURE.de.md)
for implemented boundaries, compatibility and the remaining roadmap.

Identity output now separates reusable tracking slots (`id`), continuous segments
(`segment`) and provisional team/number candidates (`identity`). Re-acquired slots
require fresh OCR evidence; duplicate teammate numbers are reported as conflicts
instead of being displayed as certain identities. These are candidates, not full
person re-identification. See the migration notes above for Rust API additions.

Offline roster names and segment/time-scoped manual corrections are available via
`review-identities states.jsonl --annotations review.json --out reviewed.jsonl`.
The source stays unchanged and is verified by SHA-256. See
[identity review instructions (German)](docs/IDENTITY_REVIEW.de.md). This currently
updates JSONL without re-rendering videos. The **Review** link in the browser UI
now opens a local video/map player, event navigation and roster/correction editor.
It exports the same annotation document for the CLI; see the instructions above
for browser limits, time alignment and saving your edits.
