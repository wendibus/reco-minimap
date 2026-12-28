# SharksTV – automatische Pausengrafik (experimentell)

Für reco camera dev mit dem Adapter aus dem übergeordneten Verzeichnis. Unterstützt eine gemeinsame FHD-Ausgabe in 8 Bit (1920 × 1080, YUV420P oder NV12) über den FFmpeg-VideoEncoder. Das Bild wird vor dem Kodieren ersetzt. Audio und Zeitstempel bleiben gleich. Die Grafik erscheint in der FHD-Datei und im Stream. Andere Bildgrößen und 10-Bit-Frames bleiben unverändert.

## Einrichtung

Aus dem Stamm von reco-minimap. STITCHER bezeichnet einen lokalen dev-Checkout. Der zweite Installer benötigt bereits den ersten. Beide ändern nur den lokalen Checkout.

```bash
python3 integration/reco-dev/install.py "$STITCHER"
python3 integration/reco-dev/breaks/install_breaks.py "$STITCHER"
(cd "$STITCHER" && cargo build --release -p reco-cli --no-default-features --features autocam,tensorrt-native,gstreamer,profiling)
python3 integration/reco-dev/breaks/test_breaks.py
```

Der Controller benötigt Python 3.10+, Pillow, NumPy und DejaVu Sans Bold. Unter Ubuntu sind dafür python3-pil, python3-numpy und fonts-dejavu-core verfügbar.

## Pro Spiel

1. reco-minimap live gemäß [Anbindung](../README.md) mit --json states.jsonl starten. Für den Controller eine neue Datei pro Spiel verwenden.
2. Im Kamera-Terminal vor dem Start von reco camera die folgenden Zeilen ausführen. Pfad zum selben JSONL und Namen anpassen. Das Arbeitsverzeichnis liegt im RAM. Die Ausgabe des Controllers wird nur bei aktivem Countdown laufend erneuert.

```bash
export RECO_BREAK_CARD="$(mktemp -d /dev/shm/sharkstv.XXXXXX)/pause.i420"
python3 integration/reco-dev/breaks/breaks.py states.jsonl "$RECO_BREAK_CARD" --home "Schapen Sharks" --away "Gast" &
BREAK_PID=$!
```

3. Im selben Terminal RECO_MINIMAP_SOCKET und die beiden Anzeigeregionen konfigurieren und reco camera wie im Adapter-Beispiel starten. Der Controller liest ab Dateiende. Nach dem Spiel den Controller mit `kill "$BREAK_PID"` beenden. Ohne RECO_BREAK_CARD bleibt das normale Kamerabild aktiv.

## Verhalten und Grenzen

* Der Live-Stream wird nicht künstlich verzögert. Die Grafik erscheint erst nach mehreren übereinstimmenden Messungen. Bei der Shotclock muss die Spielzeit stabil stehen und die separate Anzeige von über 25 bis höchstens 60 Sekunden herunterzählen. Für eine Auszeit auf der Hauptanzeige muss diese nach einer stabilen Spielzeit deutlich auf 59 oder 60 springen. Ein normaler Stopp allein löst keine Grafik aus.
* Nach zweimal 0 auf der Spieluhr wird für 35 s auf einen neuen fallenden Pausenzähler gewartet. Erkannt werden 75–120 oder 630–1200 Sekunden. Die Halbzeit wird über das zweite Viertel oder einen langen Countdown erkannt. Ohne erkennbaren Countdown bleibt die Kamera sichtbar. Weder ein bloßer Viertelwechsel noch ein Pfeifton sind hinreichend.
* Rückkehr spätestens bei gemessenen sieben Restsekunden, bei Sprüngen, wieder laufender Spieluhr während eines Shotclock-Timeouts oder bei veralteten Messungen. Eine vorzeitig beendete Auszeit ist erst durch eine sichtbare Änderung erkennbar. Ist der Controller ausgefallen, verfällt die Grafik nach etwa 1,5 s.
* Zwischenstand aus zwei gleichen Anzeigewerten. Viertelergebnisse nur aus verfügbaren Zwischenständen bei Pausenbeginn. Sonst erscheint die Punktedifferenz. Eine Korrektur des Kampfgerichts nach diesem Zeitpunkt kann die Viertelaufteilung verfälschen.
* Bei aktiver Grafik laufen Objekterkennungen im Linux-Quellpfad mit mindestens 180 ms Abstand. Die ursprüngliche Kadenz kann niedriger sein. Stitching, Kameras und Encoding laufen weiter. Der Effekt auf Temperatur und Drop-Rate ist nicht gemessen. Keine automatische Steuerung einer separaten 4K-Aufnahme.
* Vor dem ersten Spiel einen Test mit lokalem Ziel und synchronem Ton durchführen. Bei unzuverlässiger Erkennung ohne RECO_BREAK_CARD starten.
