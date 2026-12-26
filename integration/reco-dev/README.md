# Jetson-Anbindung an reco camera (dev)

Experimentell für zwei Kameras unter Linux. Der Adapter gehört zu reco-minimap. Er wird beim Bauen lokal in einen Checkout von [video-stitcher dev](https://github.com/reco-project/video-stitcher/tree/dev) eingesetzt. Ein unverändertes reco-Binary sendet keine Daten. Der Installer prüft die beiden Einfügestellen und bricht bei unbekannter Struktur ab. Er ändert im Stitcher nur crates/reco-core/src/session/pose.rs und crates/reco-cli/src/main.rs und ergänzt minimap_tx.rs neben pose.rs. Einen separaten sauberen dev-Checkout verwenden.

## Bauen und prüfen

Aus dem Stamm von reco-minimap, mit vorhandener Jetson-Buildumgebung und gesetztem STITCHER-Pfad:

```bash
python3 integration/reco-dev/install.py "$STITCHER"
(cd "$STITCHER" && cargo build --release -p reco-cli --no-default-features --features autocam,tensorrt-native,gstreamer,profiling)
cargo test --features tools
cargo build --release --features tools --bin reco-minimap
python3 integration/reco-dev/smoke.py target/release/reco-minimap
```

Der Test ohne Binärpfad prüft nur den Unix-Socket. Mit Binärpfad prüft er zusätzlich den Live-Empfänger, ein abgeschnittenes Paket, zwei überlappende Spielerdetektionen, einen Ball und die Zahl der lokalen Detektor-Worker. Port 18765 muss frei sein.

## Kalibrierung

- Zwei einzelne court-Dateien auf den ausgerichteten Detektorbildern erstellen. Bei beiden müssen dieselben Feldpunkte dieselben Meterkoordinaten haben. Kamera 0 ist links, 1 rechts. Die Kalibrierung des fertigen Panoramas ist ungeeignet. Boxen im JSON liegen auf einer virtuellen Fläche mit beiden Bildern nebeneinander.
- RECO_CLASSES gibt die Modellklassen für Ball, Spieler, Schiedsrichter an. Die Vorgabe 0,1,2 nur mit einem passenden Modell verwenden. Für eine fehlende Klasse einen unbenutzten Index wie 65535 wählen. Das Modell muss Spieler tatsächlich liefern.
- RECO_BOARD und RECO_SHOT enthalten je Kameraindex,x,y,Breite,Höhe in Pixeln des Detektorbildes. Die unten verwendeten Werte sind Beispiele. Für scoreboard.json auf einer 320 × 128 großen Vorlage kalibrieren. Die obere Fläche 320 × 96 enthält die gestauchte Hauptanzeige. Die Shotclock sitzt ab (0,96) auf 96 × 32. Beide Ausschnitte sind Graustufen. Ein Ausschnitt, der die Bildgrenze überschreitet, entfällt. Das Feld performance.crop_flags zeigt 1 für Hauptanzeige, 2 für Shotclock, 3 für beide.
- Shotclock benötigt einen eigenen shot_clock-Eintrag in scoreboard.json und mindestens 60 Samples. Der Hintergrundleser verwendet bis zu 96 Samples, aktualisiert etwa einmal pro Sekunde und verwirft veraltete Werte. Bei einer Bildlücke über 1,5 s beginnt sein Fenster neu.

## Start

Beide Programme mit gleichem Benutzer ausführen. Im ersten Terminal:

```bash
export RECO_MINIMAP_SOCKET="$(mktemp -d)/frames.sock"
echo "$RECO_MINIMAP_SOCKET"
target/release/reco-minimap live "$RECO_MINIMAP_SOCKET" --reco-feed \
  --court left.json --court-right right.json --teams teams.json \
  --numbers --ocr-model numbers.onnx --scenes --scoreboard scoreboard.json \
  --roster-home 4,7,9,11,15,24 --starters-home 4,7,9,11,15 \
  --roster-away 5,8,10,12,16,20 --starters-away 5,8,10,12,16 \
  --json states.jsonl
```

Im zweiten Terminal denselben ausgegebenen Socketpfad verwenden und die bestehende Kamera-Konfiguration einschließlich Ausgabe, Encoder und Streaming beibehalten. Beispiel:

```bash
export RECO_MINIMAP_SOCKET=/tmp/BEISPIEL/frames.sock
export RECO_CLASSES=0,1,2 RECO_BOARD=0,900,80,480,144 RECO_SHOT=1,800,150,144,48
"$STITCHER/target/release/reco" camera --left-device 0 --right-device 1 \
  -c match.json -o live.mkv --container mkv --model yolo.engine --tracking field
```

Pro Spiel beide Prozesse neu starten und einen neuen Socketpfad verwenden. Für normalen NVMM-Betrieb die Variable RECO_MINIMAP_SOCKET vor dem Start des Stitchers entfernen. Keine Netzwerkübertragung. Der Socket bleibt nach einem Abbruch ggf. liegen.

## Grenzen und Lasttest

- Der Adapter schaltet bei gesetztem Socket auf CPU-lesbares NV12 am Tegra. Das kostet Speicherbandbreite. Kein zusätzlicher Videodecoder und kein zweiter Objektdetektor im Empfänger. Trikot-OCR benötigt weiterhin ein eigenes Modell. Die Bildausschnitte entstehen synchron im Detektorpfad. Nur der Socketversand ist nicht blockierend. Der Sender begrenzt auf 10 Pakete/s, 14 Spielerbilder à 40 × 80 und 48 Detektionen. Die tatsächliche Rate hängt vom Detektorintervall ab. Die Zeitbasis ist die monotone Senderlaufzeit, kein exakter Video-PTS.
- Beim Empfänger zählt nur das jüngste Paket. Zielwerte sind 8 Analysen und 4 Anzeigenmessungen pro Sekunde. Eine Zuordnung innerhalb von 48 cm über beide Kameras ist eine Heuristik. Farbwerte und OCR-Qualität müssen am Originalmaterial geprüft werden. Keine automatische Rückkopplung der Statistik in die Kameraführung.
- Die Warteschlange betrifft ausschließlich zusätzliche Trikotausschnitte unbekannter Spieler. Bis zu 256 Jobs mit je maximal 8192 Byte Bildinhalt, höchstens fünf Minuten. Bei stabiler Uhr und freier Analysekapazität bis zu zwei pro Durchgang mit mindestens 250 ms Abstand. Frische Aufträge haben Vorrang. Bei Spielende verbleibende Jobs sind flüchtig. Ohne stabile Uhr kann der Rückstau verfallen. Die Steuerung misst keine Encoderlast.
- deferred_ocr enthält observed_at, delay_s, id, segment, team und confidence. Diese historischen Hinweise überschreiben keine Live-Zuordnung. Bei stats --json können wiederholte übereinstimmende Lesungen mit mindestens 0,9 Konfidenz in die Aufstellungsschätzung eingehen. Keine direkte Punktevergabe.
- Vor Einsatz vergleichen: gleiche Kameras, Auflösung und Bitrate erst ohne Adapter, dann mit Adapter und schließlich mit OCR. Aufnahme und Stream auf Bildverluste, Tonversatz und Latenz prüfen. tegrastats sowie performance und backlog aus dem JSONL protokollieren. Die Echtzeitfähigkeit unter gemeinsamer Last ist offen.
