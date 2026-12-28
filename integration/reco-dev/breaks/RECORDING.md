# Synchronisierte Kameraaufzeichnung für SharksTV

Experimentell auf dem Linux-Zweig von reco camera dev. Die beiden ursprünglichen Kameraperspektiven werden vor dem Stitching als verlustbehaftete MJPEG-Spuren gespeichert. Das sind keine RAW-Sensordaten. Die Aufnahme benutzt die vom Kameratreiber gelieferte Auflösung. 3840 × 2160 bei 30 fps muss in der Kamera konfiguriert sein.

## Einrichtung

Aus reco-minimap mit STITCHER als Pfad zum lokalen dev-Checkout. Der Installer ergänzt eine Abzweigung in reco-core sowie einen GStreamer-Worker in reco-io und dessen Start/Ende in reco-cli. Eine erneute Installation auf derselben Version ist möglich.

```bash
python3 integration/reco-dev/install.py "$STITCHER"
python3 integration/reco-dev/breaks/install_breaks.py "$STITCHER"
python3 integration/reco-dev/breaks/install_pairs.py "$STITCHER"
(cd "$STITCHER" && cargo build --release -p reco-cli --no-default-features --features autocam,tensorrt-native,gstreamer,profiling)
gst-inspect-1.0 nvvidconv
gst-inspect-1.0 nvjpegenc
(cd integration/reco-dev/breaks && python3 -m unittest test_pairs test_breaks)
```

Der vorhandene Adapter aktiviert CPU-lesbares NV12, wenn RECO_MINIMAP_SOCKET gesetzt ist. Die Kamera muss tatsächlich zweimal gleich großes NV12 liefern. Der Hardwarepfad nutzt nvvidconv, NVMM I420 und nvjpegenc. Nur für lokale Funktionstests schaltet RECO_PAIR_SOFTWARE_TEST=1 auf videoconvert und jpegenc um. Für den Jetson diese Variable vollständig entfernen.

## Pro Spiel

Zuerst [reco-minimap live](../README.md) mit --json states.jsonl, --scenes, --reco-feed und kalibrierter Anzeigentafel starten. Im Kamera-Terminal vor dem Start des Controllers und des Stitchers die folgenden Variablen setzen. RECO_MINIMAP_SOCKET, RECO_CLASSES, RECO_BOARD und RECO_SHOT wie im Adapter einrichten.

```bash
export RECO_BREAK_CARD="$(mktemp -d /dev/shm/sharkstv.XXXXXX)/pause.i420"
export RECO_PAIR_CONTROL="$(dirname "$RECO_BREAK_CARD")/record.mode"
export RECO_PAIR_DIR="/mnt/nvme/sharks-$(date +%Y%m%d-%H%M%S)"
export RECO_PAIR_QUALITY=85
python3 integration/reco-dev/breaks/breaks.py states.jsonl "$RECO_BREAK_CARD" --home 'Schapen Sharks' --away 'Gast' &
BREAK_PID=$!
```

SSD-Pfad vorher prüfen. Der übergeordnete Ordner muss existieren. Das Spielverzeichnis muss neu sein. Danach im selben Terminal wie bisher reco camera starten. Für eine reine FHD-Produktion RECO_PAIR_DIR entfernen. Nach Ende des Kameraprozesses:

```bash
kill "$BREAK_PID"
python3 integration/reco-dev/breaks/verify_pairs.py "$RECO_PAIR_DIR"
```

## Umschaltung und Grenzen

* Laufende Spielzeit, fehlende Uhr und fehlendes Steuersignal führen zur Aufnahme. Drei Sekunden nach dem letzten Uhrwechsel wechselt der Controller in hold. Die JPEG-Kodierung läuft dabei weiter, die SSD erhält zunächst keine Bilder. Beim Wiedereinstieg werden bis zu drei Sekunden oder 160 MiB Vorlauf geschrieben. Das Schreiben des Vorlaufs kann neu eintreffende Bildpaare kosten.
* Erkannte Freiwurfszenen halten die Aufnahme 18 Sekunden aktiv. Nicht erkannte Freiwürfe können fehlen. Bei erkannten Wechseln während gestoppter Uhr werden bis zu fünf Paare pro Sekunde für acht Sekunden gespeichert. Der Controller verwendet bei normalen Unterbrechungen den Wert der Anzeigetafel, daher ist die OCR-Verzögerung zu berücksichtigen.
* Eine erkannte Pausengrafik stoppt die JPEG-Verarbeitung und leert den Vorlauf. Die Aufnahme startet mit der Rückkehr zur Kamera und bleibt mindestens zehn Sekunden aktiv. Bei einer verkürzten Auszeit kann der Anfang fehlen. Ein zweisekündiger Ausfall des Steuersignals führt zur Daueraufnahme. Die FHD-Kodierung und das Stitching laufen durchgehend weiter.
* Zwei Paare dürfen auf den Worker warten. Bei Überlast werden beide Bilder verworfen. Die Paarung stammt vom Stitcher, ohne zusätzliche Korrektur des Sensorversatzes. Fehler im Worker beenden nur die Zusatzaufnahme. Der freie Platz wird alle drei Sekunden mit df geprüft. Unter 16 GiB endet die Zusatzaufnahme, um Spielraum für FHD zu lassen. Das ist keine Garantie gegen eine volle SSD.
* left.mjpg und right.mjpg enthalten die Bilder in derselben Reihenfolge. pairs.jsonl ist maßgeblich für die Wiedergabe. seq enthält die Eingangsnummer, elapsed_us die Zeit seit Start des Aufnahmemoduls, pts_us die optionale Quellzeit und capture_us die verfügbaren Sensorzeitstempel. offset und bytes nennen die Byteposition und Länge pro Kamera. Nach einem Schreibabbruch sind nur vollständig indizierte und lesbare Paare verwendbar. Die Prüfung kontrolliert JPEG-Grenzen, Index und Restdaten, nicht die Bildqualität. Ein normaler MJPEG-Player kennt die Zeitlücken nicht.
* Vor Halleneinsatz auf dem Nano mit gleichzeitigem FHD-Stream testen. Dropped-Paare im Terminal, Temperatur, SSD-Verbrauch, FHD-Stabilität sowie Zeitversatz der Kameras prüfen. Diese Erweiterung ist noch nicht auf Jetson-Hardware validiert.
