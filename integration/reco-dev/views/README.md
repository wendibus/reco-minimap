# Court Replay für reco.cam dev

[demo.html](demo.html) herunterladen und lokal öffnen. Drei künstliche Ansichten ohne Video zeigen Mitte, links und rechts. Mit „+1 Bild“ wechseln. Türkis zeigt den Ausschnitt, Weiß die Spielfeldgrenze, Orange die Körbe. Die Panoramaansicht ist ein schematisches Kugelpanorama ohne Fotohintergrund.

## Vor dem Spiel

1. Kameras und Stitcher-Kalibrierung fixieren. In Minimap für jedes unveränderte Einzelkamerabild eine eigene Court-Datei erzeugen. Beide brauchen dasselbe Koordinatensystem in Metern. Mindestens vier gut verteilte Bodenpunkte insgesamt, besser sechs oder mehr je Kamera, auch an den Außenlinien. Beispiel eines Eintrags in points ist `{"pano":[0.25,0.6],"court":[14,0]}`. pano ist hier relativ zum jeweiligen Quellbild, Ursprung oben links. court_m ist standardmäßig [28,15]. Keine erhöhten Ringpunkte als Bodenpunkte verwenden.
2. In diesem Ordner den Adapter auf eine lokale Arbeitskopie von video-stitcher dev anwenden und die Kamera-CLI wie gewohnt neu bauen. Experimentell, vor dem Spiel am Gerät testen.

```sh
python3 install_view.py /pfad/zu/video-stitcher
export RECO_COURT_LEFT=/daten/links.json
export RECO_COURT_RIGHT=/daten/rechts.json
export RECO_VIEW_LOG=/daten/test.jsonl
```

3. Kamera im selben Terminal wie gewohnt starten. Kurzen Test mit beiden Körben aufnehmen, sauber stoppen, unten auswerten. Vor der Spielaufnahme RECO_VIEW_LOG auf einen neuen Dateinamen setzen. Vorhandene Dateien werden geschützt. Ohne RECO_VIEW_LOG ist der Logger aus.
4. Ringmitten und bei Bedarf Brettmitten im Testvideo einzeln markieren und Kalibrierung sichern. Bei identischer Geometrie und identischen Kopfdaten lässt sich landmarks.json im Spiel laden. Zeitversatz danach erneut prüfen. Bei verschobener Kamera neu kalibrieren.

## Lokal auf dem Mac

```sh
python3 -m pip install numpy
python3 prepare.py /daten/test.jsonl test.html
open test.html
```

HTML und Video bleiben lokal. Passende perspektivische Aufnahme in 16:9 öffnen, ohne zusätzlichen Beschnitt oder Balken. Den Zeitversatz an einem Schwenk prüfen. Bei geschnittenen Pausen jeden zusammenhängenden Abschnitt separat synchronisieren. Ein globaler Versatz korrigiert keine Zeitsprünge. Pausengrafiken, Masken und Verdeckungen werden geometrisch nicht erkannt. PTS haben Vorrang, ersatzweise dient die Bildrate als Zeitbasis. Ausgabeindikatoren des Renderers garantieren keine Aufnahme durch den Encoder.

Bodenpunkte an den Füßen messen. Die Entfernungen beziehen sich auf die nominellen Korbpositionen, 1,575 m von der Grundlinie, mittig, Ringhöhe 3,05 m. Manuelle Marken korrigieren die Bildprojektion. Keine automatische Korberkennung. Die gemeinsame optische Mitte ist eine Näherung für das Kamerapaar. Fehler an unabhängigen Linienpunkten und an der Naht prüfen. Der RMS-Wert beschreibt nur die verwendeten Referenzen.

## Daten

Das Rohlog enthält einmalig Rig, Court und Referenzstrahlen, dann Renderpose nach Schwenkbegrenzung, Aufnahmezeiten, Quellindex und vorhandene Ball- und Spielertracks. Track-IDs sind keine Trikotnummern. Die Warteschlange fasst 120 Einträge. Bei Überlast gehen Messungen verloren, damit die Kamera nicht auf den Dateischreiber wartet. Konsole auf Verluste prüfen. Rohlog für spätere Analyse aufheben.

Der HTML-Export als JSONL enthält zuerst Kalibrierung, Marken und Zeitversatz. Danach pro Messung frame, source, t in Sekunden, yaw und pitch in Radiant, vfov in Grad, flags (1 übersprungen, 2 nicht ausgeliefert), court_polygon in Metern, floor_to_uv als homogene 3×3-Matrix, rings und boards in normierten Bildkoordinaten, corner_rays und panorama_uv. Reihenfolge oben links, oben rechts, unten rechts, unten links, bei panorama_uv zusätzlich Bildmitte. Kugelpanorama 360° × 180°, Geradeausrichtung bei (0.5,0.5). Kanten sind gekrümmt. Das ist kein Pixelindex für die beiden verzerrten Rohbilder.

Tests mit Python und NumPy sowie Node ab 18 aus diesem Ordner ausführen. check.cjs nur mit der mitgelieferten Demo verwenden.

```sh
python3 -m unittest test_view.Test.test_fit test_view.Test.test_reject
node check.cjs demo.html
# Optional mit installiertem Playwright und Chromium
python3 test_view.py
```
