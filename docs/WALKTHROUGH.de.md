# Anleitung: von zwei Kameravideos zur Minimap

Diese Anleitung führt dich von „Ich habe ein Panoramavideo“ bis zu „Ich habe ein Minimap-Video“. Sie folgt den sieben Schritten der Oberfläche. Beim ersten Mal brauchst du etwa 30 Minuten; bei späteren Spielen sind es wenige Minuten Klicken plus Rechenzeit.

<p><img src="media/demo-pip.webp" alt="Ergebnis" width="58%"> <img src="media/demo-minimap.webp" alt="Ergebnis" width="40%"></p>

**So sieht das Ergebnis aus:** die ersten acht Sekunden eines animierten Testvideos (rote Katzen gegen blaue Erdmännchen). Links das Kontrollvideo mit Boxen und eingeblendeter Minimap, rechts die Minimap allein. Als Video: [Kontrollvideo (MP4)](media/demo-pip.mp4) · [Minimap (MP4)](media/demo-minimap.mp4). Alle Bilder dieser Anleitung stammen aus diesem Testprojekt.

**Das brauchst du vorher**

* Das installierte Programm, siehe [Installation](#installation) unten.
* Ein **Panoramavideo des ganzen Spielfelds** – das gestitchte Bild aus Reco, **nicht** der KI-Bildausschnitt. Hast du nur ein linkes und ein rechtes Video, stitche sie zuerst mit Reco. Für die Minimap reicht ein Export mit 1920×1080; für Trikotnummern brauchst du einen größeren (siehe Schritt 4).
* Ein **Erkennungsmodell** – musst du nicht mitbringen: Ohne eigenes nimmt das Programm das allgemeine Modell von **Reco camera** (in Schritt 1 einmal laden, 10,4 MB). Genauer, vor allem beim Ball, ist ein in **Reco Trainer** für deine Sportart trainiertes Modell (Ordner mit `runtime.json`, `model-card.json` und einer `.onnx`-Datei).
* Optional: die Rückennummern beider Kader, wenn Nummern auf den Scheiben stehen sollen.

Oberfläche starten:

```bash
reco-minimap ui
```

Der Browser öffnet `http://127.0.0.1:8788/`. Oben rechts wählst du die Sprache (Deutsch · English · Français · Español); die Meldungen des Programms im Protokoll folgen dieser Wahl. Oben stehen auch der **Projektordner** – dort liegt alles zu einer Halle oder Saison. Standard ist `~/reco-minimap-projekte/standard`; mit *Durchsuchen …* wählst du einen anderen.

> Tipp: Nimm pro Halle und Kameraposition einen eigenen Projektordner. Die Kalibrierung hängt davon ab, wo die Kamera steht.

## Installation

| | |
|---|---|
| Rust | stabile Toolchain (gebaut und getestet mit **1.91**) |
| ffmpeg + ffprobe | im `PATH` (`brew install ffmpeg`) |
| ONNX Runtime | dynamische Bibliothek **1.24 oder neuer** |
| Ein Erkennungsmodell | Standard: das Modell von Reco camera (lädt die Oberfläche in Schritt 1); besser: ein RF-DETR-Export aus Reco Trainer für deine Sportart |

**macOS**

```bash
brew install ffmpeg
python3 -m venv ~/ortvenv
~/ortvenv/bin/pip install onnxruntime
find ~/ortvenv -name "libonnxruntime*.dylib"
export ORT_DYLIB_PATH="<der angezeigte Pfad>"
cargo install --path . --features tools,coreml
```

Die Bibliothek aus dem Python-Paket enthält CoreML, die von Homebrew nicht. Trage die Zeile `export ORT_DYLIB_PATH=…` in `~/.zshrc` ein, damit sie in neuen Terminalfenstern gilt.

**Linux**

```bash
sudo apt install ffmpeg
python3 -m venv ~/ortvenv && ~/ortvenv/bin/pip install onnxruntime
export ORT_DYLIB_PATH=$(find ~/ortvenv -name "libonnxruntime.so*" | head -1)
cargo install --path . --features tools
```

Getestet auf macOS (Apple Silicon); die Tests laufen unter Linux; Windows ist ungetestet.

## So ist die Bedienung gedacht

Die Arbeit teilt sich in zwei Teile: **einmal einrichten**, dann **pro Spiel verarbeiten**.

**Einmal pro Halle und Kameraposition** (Schritte 1 bis 3)

1. Sportart wählen und das Modell festlegen: das Standardmodell von Reco camera oder ein importiertes aus Reco Trainer.
2. Ein Panoramavideo aus dieser Halle wählen.
3. Kalibrieren: Feldpunkte anklicken, Spielergrößen messen, Trikotfarben festlegen.

Das Ergebnis liegt im Projektordner (`court.json`, `scales.json`, `teams.json`) und gilt, solange die Kamera am selben Platz steht und das Panorama gleich exportiert wird. Ändert sich eines davon, wiederholst du Schritt 3.

**Pro Spiel** (Schritte 2, 3c, 4 und 6)

1. Das neue Video wählen (Schritt 2).
2. Die Trikotfarben neu ermitteln oder von Hand setzen, wenn andere Teams spielen (Schritt 3c).
3. Einen **kurzen Probelauf** von 20 bis 60 Sekunden mit dem Kontrollvideo machen und ansehen (Schritt 4).
4. Passt es, das ganze Spiel in Abschnitten verarbeiten.
5. Die Zahlen in Schritt 6 ansehen, wenn dir etwas seltsam vorkommt.

**Was das Programm selbst entscheidet und was du vorgibst**

* Es findet Spieler, Schiedsrichter und Ball, verfolgt sie und hält pro Team eine feste Zahl von Plätzen. Ein verdeckter Spieler bleibt an seiner geschätzten Position, statt zu verschwinden.
* Du gibst vor: wo das Feld liegt, welche Farben die Teams tragen und welchen Zeitraum es verarbeiten soll. Diese drei Angaben entscheiden über die Qualität; alles andere hat brauchbare Standardwerte.
* Das Kontrollvideo (*Panorama mit Boxen und Minimap*) ist dein Prüfwerkzeug. Sieh es dir beim ersten Abschnitt an, bevor du ein ganzes Spiel rechnen lässt.

**Aufbau der Seite.** Links stehen der Projektordner, die Sportart und die sieben Schritte, rechts der gewählte Schritt. Oben schaltet **💬 Hinweise** die Erklärungen an oder aus, die erscheinen, wenn die Maus kurz auf einer Taste ruht; daneben wählst du die Sprache.

**Lange Vorgänge** (Verarbeiten, Spielergrößen, Trikotfarben, Modelltest, Clips) zeigen ein eigenes Fenster mit Fortschrittsbalken, verstrichener und geschätzter Restzeit. *–* verkleinert es zu einem Chip unten rechts; die Arbeit läuft weiter. *Abbrechen* fragt, was mit dem Ergebnis geschehen soll: **Anhalten, Ergebnis behalten** schließt die Dateien sauber ab – sie enthalten alles bis zum Abbruch und lassen sich abspielen –, **Abbrechen und löschen** entfernt die Dateien dieses Laufs.

**Unten auf der Seite** lässt sich das Protokoll aufklappen. Es zeigt jeden Befehl, den die Oberfläche ausführt, und dessen Ausgabe. Alles, was die Oberfläche kann, geht auch auf der Kommandozeile; einige Feineinstellungen gibt es nur dort (`reco-minimap --help`).

**Neue Versionen** meldet die Oberfläche oben mit einem blauen Hinweis, siehe [Aktualisieren](#aktualisieren).

---

## Schritt 1 · Sportart & Modell

1. **Sportart wählen.** Die Liste entspricht Reco Trainer. Die graue Zeile darunter zeigt Feldgröße, Spieler pro Team und Schiedsrichter-Plätze. Für eine Sportart, die nicht in der Liste steht, wähle *Andere Sportart (Rechteckfeld)* und trage Länge, Breite, Spielerzahl und Schiedsrichter ein.
2. **Modell wählen.** Ohne eigene Wahl nutzt das Programm das **Modell von Reco camera** (*Reco camera (YOLO26n)*, markiert mit *Standard* und *alle Sportarten*). Es ist dasselbe allgemeine Modell, mit dem Reco camera die KI-Kamera führt: Es erkennt Personen und Bälle in jeder Sportart ohne Training, kennt aber keine Schiedsrichter – die findet das Programm über die Trikotfarbe (Schritt 3c).
   * Beim ersten Mal steht dort *Modell laden*: Es lädt das Modell einmal für alle Projekte (10,4 MB) und prüft die Prüfsumme.
   * Darunter steht **Reco-Trainer-Modelle für** deine Sportart: wie viele du schon importiert hast und was der Modell-Hub von Reco Trainer für diese Sportart anbietet. Ist ein passendes Modell importiert, wählst du es mit einem Klick (*… verwenden*). Ein für die Sportart trainiertes Modell findet Ball und Schiedsrichter meist deutlich besser.
   * Laden direkt aus dem Modell-Hub kommt später; bis dahin lädst du ein Modell in Reco Trainer, exportierst es und importierst es hier.
3. **Modell importieren.** Klicke *Ordner wählen und importieren …* und wähle den Ordner aus Reco Trainer (oder *.onnx-Datei wählen und importieren …* für eine einzelne Datei). Du kannst auch einen Pfad eintippen und *Pfad importieren* drücken.
   * Das Programm prüft die Prüfsumme der Gewichte. *Prüfsumme stimmt* ist das Ziel; eine beschädigte Datei wird abgelehnt.
   * Es zeigt Klassen (bei Reco-Trainer-Modellen z. B. `ball, player, referee, ignore`, beim Standardmodell `person, sports ball`), Eingabegröße und die Sportart, für die das Modell trainiert wurde. Nennt das Modell eine Sportart, wird sie für dich gewählt. Weicht sie von deiner Wahl ab, erscheint ein roter Hinweis.
4. **Modell prüfen** (braucht ein Video aus Schritt 2, du kannst also später zurückkommen): *Modell am Video prüfen* lässt das Modell auf ein paar Bildern laufen und schreibt einen Bericht ins Protokoll unten. Darauf achten:
   * *Spieler pro Bild (Median)* nahe der Spielerzahl auf dem Feld (10 beim Basketball). Deutlich weniger heißt: Das Modell übersieht Spieler in dieser Größe – mach trotzdem weiter, Schritt 3 verbessert das.
   * `Wandzeit pro Bild` ist die Zeit pro Bild. Auf einem M4 Pro mit CoreML sind es einige hundert Millisekunden.
   * Es zeigt, ob die Annahmen über die Modellausgabe stimmen („Boxen liegen in 0..1“, „die meisten Treffer liegen auf ‚player‘“).

![Schritt 1](img/de/step1.webp)
*Schritt 1: Sportart gewählt, Modell importiert, Prüfsumme stimmt.*

## Schritt 2 · Video

Wähle das **Panoramavideo** (*Durchsuchen …* oder Pfad einfügen). Das Programm liest Größe, Bildrate und Länge und zeigt sie grün an, z. B. `1920×1080, 25 Bilder/s, 20:00 min`. Eine rote Meldung heißt: Die Datei war nicht lesbar – prüfe, ob `ffmpeg` installiert ist.

![Schritt 2](img/de/step2.webp)
*Schritt 2: Das Video ist gelesen – Größe, Bildrate und Länge stehen grün darunter.*

## Schritt 3 · Kalibrierung

Die Kalibrierung bringt dem Programm bei, wo das Spielfeld im Bild liegt. Hier passieren drei Dinge, in dieser Reihenfolge.

![Schritt 3 im Überblick](img/de/step3.webp)
*Schritt 3 im Überblick: Kalibrierung (15 Punkte, Fehler 0,30 m), gemessene Spielergrößen und die Trikotfarben.*

### 3a · Spielfeld kalibrieren

1. Stelle *Zeitpunkt im Video* auf einen Moment, in dem das **ganze Feld sichtbar** und nicht von Personen verdeckt ist (z. B. Auszeit oder Warm-up).
2. Klicke *Kalibrierung starten*. Die Kalibrierseite öffnet sich direkt in der Oberfläche mit diesem Bild (*Schließen ohne Speichern* verlässt sie).
3. **Klicke die Punkte in der Reihenfolge der Liste rechts an** (Ecken, Mittellinie, Mittelpunkt, Zonen-/Strafraum-Ecken …). Die Liste ist in deiner Sprache.
   * „hinten“ und „vorn“ bezeichnen die beiden Seitenlinien (hinten = weiter von der Kamera weg), „links/rechts“ wie im Bild.
   * Du musst nicht alles anklicken. Nicht sichtbare Punkte überspringst du mit der **Leertaste**.
   * Rechts über der Liste zeigt ein **kleines Feld von oben**, wo der gerade verlangte Punkt liegt: Er **blinkt orange**. Schon gesetzte Punkte sind grün, offene grau. Die Kamera steht in dieser Zeichnung unten, „hinten“ ist oben.
   * Mausrad = Zoom, Ziehen = Verschieben, **Rücktaste** = letzten Punkt entfernen, **F** = ganzes Bild. Das kleine Fenster oben rechts vergrößert die Stelle unter dem Mauszeiger.
4. Ab dem 4. Punkt erscheint ein **grünes Feld** über dem Bild, und die Seite zeigt den **Fehler in Metern**. Ergänze Punkte, bis die grünen Linien auf den echten Linien liegen. Ziel: **8 oder mehr Punkte, über das ganze Feld verteilt**, Fehler **unter 0,5 m** (grün). Punkte an verschiedenen Stellen sind wichtiger als hochgenaues Klicken.
5. Klicke *Speichern*. In der Oberfläche steht danach z. B. `15 Punkte, Fehler 0.21 m`.

![Die Kalibrierseite](img/de/calibration.webp)
*Die Kalibrierseite: neun Punkte gesetzt, die grünen Linien liegen auf dem Feld. Rechts blinkt in der kleinen Feldskizze Punkt 10, der als Nächstes dran ist; die Lupe oben zeigt die Stelle unter dem Mauszeiger.*

> Ein Fehler von 0,00 m nach genau vier Punkten sagt nichts – vier Punkte passen immer exakt. Beurteile die grünen Linien und nimm mehr Punkte.

Hat deine Halle kein Standardmaß, klicke nur die vier Ecken (und den Mittelpunkt); die übrigen Punkte setzen ein Standardfeld voraus.

**Automatisch:** Statt jeden Punkt zu klicken, kann die Seite das Feld selbst suchen. Unter *Automatisch* ankreuzen, **welche Ecken außerhalb des Bildes liegen** (bei einem Panorama von der Seitenlinie meist die beiden vorderen), dann *Feld automatisch finden* klicken. Die Seite sucht die Spielfeldlinien, legt das Feld darauf (wenige Sekunden; mit Fisheye auch die Verzeichnung) und setzt die gefundenen Punkte. Die Ecken-Angabe ist wichtig: Ohne sie kann ein zu kleines Feld scheinbar passen. Danach die grünen Linien prüfen; einzelne Punkte, die danebenliegen, von Hand neu setzen – ein erneuter Klick verfeinert von den aktuellen Punkten aus. *Erkannte Linien zeigen* färbt, was die Suche als Linie zählt (am besten klappt es mit freiem Feld und gut sichtbaren Linien).

**Objektiv:** wählst du auf der Kalibrierseite (oder vorher im Feld *Objektiv*). **Panorama (z. B. Reco)** ist für breite Rundumbilder, deren gerade Linien sich zu den Seiten biegen – bei sehr breiten Bildern ist es vorgewählt. **Fisheye** ist für eine Kamera mit gebogenem Bild, z. B. ein Vollfeld. In beiden Fällen berechnet die Seite die Biegung aus deinen Punkten mit; dafür braucht sie mindestens 6 Punkte – besser 10 oder mehr, bis an die Bildränder verteilt. Verarbeitung, Kacheln und Statistik nutzen die entzerrte Zuordnung automatisch.

**An Linien einschnappen:** Liegen die grünen Linien fast richtig, aber nicht genau, zieht *An Linien einschnappen* sie auf die echten Spielfeldlinien direkt daneben – höchstens ein paar Pixel weit, damit keine Linie einer anderen Sportart zieht – und verschiebt deine Punkte mit. Die Meldung zeigt, wie viel der Linien vorher und nachher auf erkannten Linien liegen. In Hallen mit mehreren Sportarten vorher die Linienfarbe wählen. ⌘Z macht es rückgängig. Eine gespeicherte Kalibrierung lässt sich auch per Befehl nachschärfen: `reco-minimap court-snap video.mp4 --court court.json --out court.json`.

**Hallen mit Linien mehrerer Sportarten:** *Linienfarbe wählen* klicken und dann eine Linie deiner Sportart (vorher hineinzoomen) – dann zählen nur Linien dieser Farbe, dunkle wie helle. Mit *Linien ausschließen* entfernt ein Klick auf eine magenta Linie dieses Stück, Ziehen radiert unter dem Pinsel: alles wegnehmen, was nicht zu deinem Feld gehört (andere Sportarten, Spieler, Wand), dann *Feld automatisch finden*.

**Von Hand korrigieren:** Gesetzte Punkte lassen sich mit der Maus anfassen und verschieben. Blaue Rauten am Bildrand zeigen, wo eine Feldlinie das Bild verlässt – zieh eine auf die echte Linie, dann zählt die Stelle als zusätzlicher Punkt (hilfreich, wenn die Ecken außerhalb liegen). **⌘Z** macht rückgängig, **⇧⌘Z** wiederholt (Windows: Strg+Z, Strg+Y) – für Punkte, das Ergebnis der Automatik, ausgeschlossene Linien, Linienfarbe und Objektiv.

### 3b · Spielergrößen messen

Klicke *Messen*. Das Programm schaut sich etwa ein Dutzend Bilder an und lernt, wie groß ein Spieler in jeder Bildzeile erscheint. Später wird jeder Bildstreifen mit der passenden Kachelgröße durchsucht (`--tile auto`): Die Erkennung wird besser und etwa doppelt so schnell. Es braucht die Kalibrierung aus 3a. Einmal pro Kameraposition.

### 3c · Trikotfarben

1. Klicke *Farben ermitteln*. Das Programm sammelt die Trikotfarben der Spieler auf dem Feld und teilt sie in zwei Teams. Im Protokoll siehst du die gefundenen Farbgruppen.
2. Stelle die Farben ein:
   * **Heim / Gast (Erkennung)** – die Farben, wie die Kamera sie sieht. Sie werden automatisch gesetzt; mit *Tauschen* drehst du Heim und Gast um, falls sie vertauscht sind. Schlägt es fehl („Teams nicht unterscheidbar“), wähle die zwei Farben von Hand mit den Farbfeldern.
   * **Torwart-Trikots** (Fußball, Futsal, Handball, Hockey, Lacrosse) – tragen die Torleute eine andere Farbe als ihr Team, setze den Haken bei *Torwart-Trikots*. *Farben ermitteln* schlägt die Torwartfarben aus dem Torraum vor; ist unsicher, welcher Torwart zu welchem Team gehört, steht das im Protokoll – dann *Torwartfarben tauschen*. Ohne diese Angabe hält das Programm einen Torwart im anderen Trikot für einen Schiedsrichter oder übersieht ihn. Bei Basketball und anderen Sportarten ohne Torwart-Trikots erscheint die Option nicht. Auf der Minimap werden Torleute gestreift gezeichnet.
   * **Heim / Gast (Darstellung)** – die Farben, in denen die Scheiben gezeichnet werden. Nimm, was gut aussieht, z. B. Weiß und ein helles Blau. Eine sehr dunkle Farbe ist auf der dunklen Minimap schlecht zu sehen.
   * **Schiedsrichter-Farbe** – die Trikotfarbe der Schiedsrichter (meist Schwarz oder Gelb). Damit findet das Programm Schiedsrichter auch dann, wenn das Modell sie nicht erkennt.
3. **Figuren und Trikots** (nur bei Bedarf ändern):
   * **Trikot-Bereich oben / unten** – welcher Teil der Spieler-Box das Trikot zeigt, als Anteil der Boxhöhe von oben. Für Menschen passt der Standard 0,18 bis 0,5. Bei Figuren mit anderen Proportionen (Maskottchen, Animationen) anpassen und danach *Farben ermitteln* erneut ausführen.
   * **Farbprobe an die Trikotfarben anlehnen** – hilft bei kräftigen, klar verschiedenen Farben (Rot gegen Blau) und wenn Flächen des Spielfelds in einer Teamfarbe gestrichen sind. Bei Hell gegen Dunkel ausgeschaltet lassen: Dort ordnet es mehr Spieler falsch zu.
   * **Spiel ohne Schiedsrichter** – dann wird niemand wegen einer unpassenden Trikotfarbe für einen Schiedsrichter gehalten.

![Trikotfarben und Figuren](img/de/step3-colours.webp)
*Trikotfarben und Figuren: Für die Zeichentrickfiguren des Testvideos liegt der Trikot-Bereich tiefer (0,3 bis 0,65), und die Farbprobe lehnt sich an Rot und Blau an.*

### 3d · Spielrichtung

Bei Sportarten mit Toren oder Körben (Basketball, Fußball, Futsal, Handball, Hockey, Lacrosse): **Heim spielt zu Beginn auf** *links* oder *rechts* (wie in der Minikarte), dazu bei Bedarf **Seitenwechsel bei** als Videozeit, z. B. `20:00`. Würfe, Freiwürfe, Ecken, Elfmeter und 7-Meter zählen dann für das Team, das auf dieses Tor spielt – auch wenn beim Werfer die Trikotfarbe falsch erkannt wurde. Bei *Automatisch schätzen* leitet die Statistik die Richtung aus den Würfen ab und wendet sie nur an, wenn sie eindeutig ist (mindestens 6 Versuche, 70 % passen). Schritt 7 zeigt unter dem Wurfbild, welche Richtung gilt und wie viele Versuche umgeteilt wurden.

### 3e · Anzeigetafel (Basketball, optional)

Ist die Anzeigetafel der Halle im Panorama zu sehen, kann der Spielstand von ihr abgelesen werden. **Anzeigetafel kalibrieren** öffnet eine Seite mit einem Bild zur gewählten Videozeit: die vier Ecken der Tafel anklicken, die Ziffernfelder vorschlagen lassen (Punkte links und rechts, Spieluhr, Viertel – alle lassen sich verschieben), wählen, ob die Heimpunkte links oder rechts stehen, und speichern. Die Felder liegen in `scoreboard.json` im Projekt; beim Verarbeiten wird die Tafel mitgelesen (Option *Anzeigetafel mitlesen*).

## Schritt 4 · Verarbeiten

1. **Abschnitte.** Jede Zeile ist ein Lauf: *Name*, *Start* und *Ende* als `min:s` (oder `h:min:s` oder reine Sekunden). Ein leeres Ende heißt bis zum Schluss des Videos; so lässt sich auch nur ein Teil einer langen Aufnahme auswerten. Ein Spiel in Viertel zu teilen ist sicherer – ein Abbruch kostet ein Viertel, nicht das ganze Spiel. *Abschnitt hinzufügen* fügt eine Zeile hinzu.
2. **Ausgaben** (Häkchen setzen):
   * *Minimap-Video* – die Minimap auf dunklem Hintergrund.
   * *Overlay mit Transparenz (.mov)* – die Minimap mit durchsichtigem Hintergrund, zum Einblenden in einem Schnittprogramm oder OBS. *Dunkle Unterlage im Overlay* (0–1) fügt eine halbtransparente dunkle Fläche hinzu, damit sie auf hellem Bild lesbar bleibt; 0,6 ist ein guter Anfang.
   * *Panorama mit Boxen und Minimap (zur Kontrolle)* – dein Panorama mit Erkennungsboxen und der Minimap in der Ecke. Nutze das, um beim ersten Abschnitt die **Qualität zu prüfen**.
   * *Daten (.jsonl)* – ein Eintrag pro Bild mit allen Positionen ([Format](../README.md#output-formats)).
   * *Erkennungsdaten für Neuauswertung (.dets.jsonl)* – speichert Erkennungen und Nummern-Lesungen; `reco-minimap replay` wertet das Spiel damit in Sekunden mit anderen Farben, Schwellen oder Kader neu aus, ohne Modell. Dazu eine Zeitmessung (`.metrics.json`).
   * *Spieler über das ganze Spiel zuordnen (nach dem Lauf, dauert zusätzlich)* – Verbindet drei Dinge: wer laut Aufstellung auf dem Feld steht, Nummer und Aussehen (Haare, Ärmel, Schuhe – gelernt nur aus diesem Spiel, ohne Gesichtserkennung) und wohin jemand zwischen zwei Bildern gelaufen sein kann. Braucht „Trikotnummern lesen“, beide Kader und die Ergebnisdatei; am besten mit Anzeigetafel. Prüft sich selbst und ändert nichts, wenn es zu unsicher ist.
3. **Erkennung bei jedem N-ten Bild.** 5 ist ein guter Anfang: Die Erkennung läuft bei jedem 5. Bild, das Minimap-Video wird auf volle Bildrate interpoliert und wirkt trotzdem flüssig. Höher ist schneller, niedriger genauer.
   **Schneller oder genauer:** *Adaptive Kacheln* sucht nur um die Spieler des vorigen Bildes und macht jede Sekunde einen vollen Durchlauf – schneller, wenn die Spieler auf wenige Kacheln verteilt sind. *Genauer für weit entfernte Spieler* nimmt kleinere Kacheln, das Modell sieht entfernte Spieler dadurch größer; der Lauf dauert länger. Standard sind Kacheln passend zur Eingabegröße des Modells.
4. **Deckkraft nicht erkannter Spieler.** 1 lässt einen verdeckten Spieler voll sichtbar an seiner geschätzten Position; kleinere Werte lassen ihn verblassen.
5. **Rechner.** *automatisch* wählt auf einem Mac CoreML. Lass *CoreML* auf `all`.
6. Klicke **Starten**. Ein Fenster zeigt den Fortschritt (bei mehreren Abschnitten auch, welcher gerade läuft) und am Ende die erzeugten Dateien. *Abbrechen* fragt, ob du das bisher Verarbeitete behalten oder löschen willst.

**Wo sind meine Dateien?** In `<Projektordner>/out/`, benannt nach dem Abschnitt (`abschnitt1.mp4`, `abschnitt1.mov`, `abschnitt1_pip.mp4`, `abschnitt1.jsonl`). Die Liste unter den Einstellungen zeigt die neuesten Dateien mit *Im Ordner zeigen*.

**Mach zuerst einen kurzen Lauf.** Nimm einen Abschnitt von 20–60 Sekunden mit Häkchen bei *Panorama mit Boxen und Minimap*. Öffne `…_pip.mp4` und prüfe:

* Sitzen die Scheiben auf den richtigen Personen und an den richtigen Stellen im Feld? Wenn nicht, braucht die Kalibrierung mehr oder besser verteilte Punkte (Schritt 3a).
* Gibt es Phantom-Scheiben oder springende Scheiben? Ein paar Sprünge sind normal; viele deuten auf eine schlechte Kalibrierung oder zu ähnliche Farben hin.
* Sind die Schiedsrichter markiert? Wenn nicht, prüfe die Schiedsrichter-Farbe (Schritt 3c).

Danach verarbeitest du das ganze Spiel.

![Schritt 4](img/de/step4.webp)
*Schritt 4: ein Abschnitt (0:00 bis 0:08), alle vier Ausgaben gewählt. Unten im Protokoll die Zusammenfassung des Laufs.*

![Die fertigen Dateien unter dem Start-Knopf](img/de/step4-results.webp)
*Die fertigen Dateien unter dem Start-Knopf: Der Dateiname öffnet die Datei, *Im Ordner zeigen* markiert sie im Finder, der Ordnerpfad öffnet den Ergebnisordner.*

### Trikotnummern (optional)

In Schritt 4 gibt es den Abschnitt *Trikotnummern lesen und anzeigen*.

1. Klicke einmalig *Modell laden* (etwa 11 MB). Der Status wechselt zu „Nummern-Modell vorhanden“.
2. Trage unter **2 · Video › Mannschaften** die Teamnamen und die **Kadernummern** beider Teams ein, mit Komma getrennt (`4,7,10,12,23`). Die Erkennung wählt dann nur unter diesen Nummern – deutlich zuverlässiger. Bei Fußball, Handball, Hockey u. ä. markierst du die Torleute mit `g` oder `tw` hinter der Nummer (`1g,4,7,12tw`): Ist die Torwartfarbe gesetzt (Schritt 3c), wird die Nummer eines Torwarts nur unter den Torleuten gesucht, die aller anderen nur unter den Feldspielern.
3. Setze das Häkchen bei *Trikotnummern lesen und anzeigen* und lass einen Abschnitt laufen.
4. **Die Größe entscheidet.** Eine Nummer ist ab etwa 10 px Ziffernhöhe lesbar, das heißt Spieler mit etwa **80 px Höhe**. Am Ende des Laufs steht im Protokoll, wie groß Spieler in deinem Video sind und ob das reicht. Wenn nicht, exportiere mit Reco eine größere Version desselben Panoramas (gleiche Zeitachse, gleiche Bildrate) und trage sie bei *Höher aufgelöstes Panorama für die Nummern* ein. Die Erkennung läuft weiter im kleineren Video.
5. Nummern erscheinen auf den Scheiben, sobald sie bestätigt sind. Spieler, deren Rücken nie sichtbar ist, bleiben ohne Nummer.
6. **Gelesen oder erschlossen.** Wie ein Mensch schließt das Programm auch: Ist nur eine „4“ zu sehen und gibt es im Kader eine 34, aber keine 4, ist es die 34. Eine Nummer gehört zur selben Zeit nur einem Spieler – ist ein Mitspieler eindeutig die 4, wird der halb gelesene die nächstwahrscheinliche Nummer. Und sind von fünf Spielern auf dem Feld vier bekannt und die Aufstellung bekannt, ist der fünfte die übrige Nummer. Nach dem Lauf werden Nummern entlang jeder durchgehend verfolgten Spur ergänzt – auch für die Zeit vor dem ersten Lesen. Erschlossene Nummern sind in den Daten (`"status": "inferred"`), im Review und in der Spielzeit-Statistik als *erschlossen* markiert.

**Wechsel** erscheinen im Protokoll (`WECHSEL Heim bei 12:34: #7 -> #12` für einen bestätigten Wechsel, „möglicher Wechsel“, wenn jemand das Feld verließ und jemand am Rand hereinkam, die Nummern aber unbekannt sind), in `events` der Datendatei und in Schritt 6.

### Spielsituationen (optional)

Setze das Häkchen *Spielsituationen erkennen* (in Schritt 4, auch in Schritt 5 vorhanden). Das Programm erkennt dann die **Aufstellungen bei Spielunterbrechungen** und im Basketball **Wurfversuche**:

* Basketball: Sprungball/Startball, Freiwurf, Einwurf (Inbound), 2er- und 3er-Versuch, Wechsel.
* Fußball: Anstoß, Elfmeter, Ecke, Einwurf, Wechsel.
* Handball: Anwurf, 7-Meter, Einwurf, Wechsel.
* Futsal, Hockey, Rugby, Lacrosse: siehe den [Katalog je Sportart](SZENARIEN.de.md).

Was du erwarten kannst:

* Eine Situation wird gemeldet, wenn die Aufstellung kurz bestanden hat – z. B. ein Spieler an der Freiwurflinie, drei in der Zone, alle anderen stehen still. Im Protokoll steht dann z. B. `SITUATION Freiwurf links (Heim) bei 12:34 (Sicherheit 0.85)`.
* **Prüfe es zuerst an einem kurzen Abschnitt** und vergleiche mit dem Video. Die Schwellen sind erste Schätzungen; ein Einwurf kann gemeldet werden, wenn ein Spieler einfach an der Linie steht, und eine Situation wird verpasst, wenn viele Spieler nicht erkannt werden.
* **2er- und 3er-Versuche** brauchen den Ball, der beim Abwurf gefunden wird. Sie sagen dir die Art des Versuchs, nicht ob er getroffen hat. Der Hinweis „knapp an der Linie“ heißt: Der Positionsfehler ist so groß wie der Abstand zur 3-Punkte-Linie.
* Die Szenen stehen in der Datendatei als Ereignisse mit `"type": "scene"` und in Schritt 6.

## Schritt 5 · Live (optional)

Der Live-Modus liefert eine transparente Overlay-Seite für OBS, während das Video läuft. Gedacht für Streams; für die Nachbearbeitung nimm das `.mov`-Overlay aus Schritt 4.

1. *Quelle*: eine Datei oder eine Stream-Adresse (`srt://…`, `rtmp://…`, `udp://…`). Für einen ersten Test wähle eine Videodatei und setze das Häkchen *Datei in Echtzeit abspielen*.
2. Trage *Größe* (z. B. `1920x1080`) und *Bilder/s* ein. Den Port (8765) lässt du, außer er ist belegt.
3. Klicke *Live starten*. Die Seite zeigt die Overlay-Adresse, z. B. `http://127.0.0.1:8765/`.
4. **In OBS:** Quelle *Browser* hinzufügen, Adresse einfügen, Breite 1400 und Höhe 800. Der Hintergrund bleibt transparent.
5. Öffne die Adresse mit `?floor=1&debug=1` in einem normalen Browser, um ohne OBS zu testen (dunkler Boden, Statuszeile).
6. *Stoppen* beendet es.

Der Live-Modus braucht dasselbe ganze Panorama, auf dem du kalibriert hast, nicht den KI-Bildausschnitt.

![Schritt 5 während eines Live-Laufs](img/de/step5.webp)
*Schritt 5 während eines Live-Laufs: Unter *Overlay-Adresse* stehen die Adresse für OBS und ein Test-Link.*

![Live-Overlay](img/overlay.webp)
*Das Live-Overlay mit `?floor=1` (dunkler Boden zum Testen); in OBS ist der Hintergrund durchsichtig. Der orange Ring zeigt, wer den Ball hat.*

### Werfer am Handy wählen (Basketball)

Bei Basketball mit kalibrierter Anzeigetafel (Schritt 3) kann eine Person am Spielfeldrand nach jedem Korb mit einem Tipp den Werfer nennen – viel sicherer als die automatische Zuordnung am weit entfernten Korb.

1. Hake *Werfer am Handy wählen* und *Für andere Geräte im Netzwerk erreichbar* an und starte Live.
2. Unter *Link fürs Handy* steht eine Adresse mit einem geheimen Schlüssel. Schicke sie nur der Person, die die Werfer wählt (zum Beispiel per AirDrop oder Nachricht); das Handy muss im selben WLAN sein.
3. Meldet die Anzeigetafel Punkte, erscheint auf dem Handy eine Karte: Mannschaft, Zweier/Dreier/Freiwurf, Spielstand und Spieluhr. Oben stehen die Vorschläge des Programms, darunter der ganze Kader und *unbekannt*. Ein Tipp genügt.
4. Der Ticker meldet den Korb sofort und ergänzt den Werfer, sobald er gewählt ist („2 Punkte durch #8“). Beim zweiten Freiwurf steht der Werfer des ersten vorne. Mit *ändern* lässt sich eine Wahl korrigieren.

Die Wahl landet auch in der Ergebnisdatei und zählt in der Statistik wie eine Prüfung im Reiter *Körbe*. *Neuen Link erzeugen* macht den alten Link ab dem nächsten Start ungültig.

## Schritt 6 · Auswertung

Schritt 6 und 7 arbeiten beide mit den Datendateien (`.jsonl`) aus `out/`, schauen aber auf Verschiedenes: **Schritt 6 prüft die Erkennung** – wie zuverlässig Spieler, Schiedsrichter und Ball verfolgt wurden. **Schritt 7 zeigt das Spiel** – Versuche, Ballbesitz und wo sich die Teams aufgehalten haben. Sieh dir Schritt 6 zuerst an: Sind die Werte dort schlecht, sind auch die Zahlen in Schritt 7 unsicher.

### Bericht zur Erkennung

Wähle unter *Auswertung* eine `.jsonl`-Datei und klicke *Auswerten*. Der Bericht erscheint im Fortschrittsfenster und im Protokoll und beantwortet:

| Zeile | So sieht es gut aus |
|---|---|
| `genau 5+5 in …% der Bilder` (Basketball) | über 70 % |
| `Verschiedene Spieler-IDs: Heim …, Gast …` | höchstens etwa 8 je Team (mehr heißt: Plätze werden oft neu vergeben) |
| `Sichtbar …%` | über 85 % |
| `Schritte an der Tempogrenze` | unter 3 % |
| `2 Schiris in …%` | hoch, wenn Schiedsrichter auf dem Feld stehen |
| `Ball: gehalten / Flug / frei / unbekannt` | der Anteil „unbekannt“ zeigt, wie oft der Ball nicht gefunden wurde; mit einem schwachen Ballmodell kann er hoch sein |
| `Wechsel: …` | die Liste der Wechsel mit Zeit und Nummern |
| `Situationen: …` | jede erkannte Situation mit Zeit, Team und Sicherheit – vergleiche einige mit dem Video |

![Schritt 6](img/de/step6.webp)
*Schritt 6: der Bericht zur Datendatei im Protokoll.*

### Taktikboard

Unter *Taktikboard* hältst du ein Ergebnis an einem *Zeitpunkt* an (z. B. `12:30`) und öffnest diesen Moment als Taktiktafel: Alle Spieler und der Ball stehen dort, wo sie zu diesem Zeitpunkt waren, *Laufweg (s)* zeichnet die letzten Sekunden ihrer Wege ein. Auf der Tafel kannst du Spieler verschieben, zeichnen und speichern; ein gespeichertes Board desselben Zeitpunkts öffnet sich wieder so, wie du es verlassen hast. Mehr dazu in [Taktiktafel-Szenen](../README.md#tactics-board-scenes).


### 3D-Viewer (Alpha)

*3D-Viewer öffnen* zeigt das gewählte Ergebnis als 3D-Szene, auf Wunsch ab dem Zeitpunkt, der beim Taktikboard eingestellt ist. Es gibt ihn vorerst nur für Basketball, Futsal und Fußball. Mit Maus oder Finger drehst du die Ansicht, ein Klick auf ein Ereignis springt zwei Sekunden davor.

Das **Spielvideo** läuft auf Wunsch synchron mit: *Video klein* (verschieben und Größe ändern möglich), *Nebeneinander* oder *Übereinander*. Ist es das falsche, wählst du mit *Video wählen …* ein anderes. Der Browser muss das Format abspielen können, am sichersten ist H.264 als MP4.

Die Positionen stammen aus dem Ergebnis, **Lauf- und Armbewegungen sind nur Darstellung**. Im Basketball ist die Ballhöhe geschätzt, und jeder erkannte Wurf fliegt zum Ring, auch ein Fehlwurf. Im Futsal und Fußball liegt der Ball immer am Boden; bei hohen Bällen weicht seine Position ab.

## Schritt 7 · Statistik

Wähle oben eine `.jsonl`-Datei aus `out/`. Die Statistik richtet sich nach der Sportart aus der Kalibrierung (`court.json`) und braucht diese Kalibrierung. Gezählt werden **Versuche** – ob ein Wurf oder Schuss traf, sieht die Erkennung nicht. Jeder Punkt, jedes Feld und jeder Balken zeigt seine genauen Werte, wenn die Maus darauf ruht.

### Kennzahlen

Die Kacheln oben zeigen Versuche je Team, **Ballbesitz** (Anteil der Zeit, in der ein Spieler des Teams den Ball hält), *Ball gesehen* (in wie viel Prozent der Bilder der Ball gefunden wurde) und die Dauer mit Start- und Endzeit im Video. Ist *Ball gesehen* niedrig, sind Ballbesitz und Versuche lückenhaft.

### Wurfbild / Schussbild

Im Basketball heißt die Karte *Wurfbild*, in Fußball, Futsal, Handball, Hockey und Lacrosse *Schussbild*. Jeder Versuch steht an seinem Ort auf dem Feld, in der Teamfarbe; die Form zeigt die Art (Kreis 2 Punkte bzw. Schuss, Raute 3 Punkte, Dreieck Freiwurf bzw. 7 m). *Beide / Heim / Gast* filtert, *Tabelle* zeigt dieselben Versuche als Liste mit Zeit, Team, Art, Zone und Entfernung.

* **Basketball:** Die Würfe stammen aus der Situationserkennung – sie muss beim Verarbeiten (Schritt 4) an gewesen sein.
* **Torsportarten:** Als Versuch gilt ein schneller Ballflug, der in Schussweite beginnt und auf ein Tor zielt.

### Versuche nach Zone

Links eine Heatmap der Versuche: Das Feld ist in Felder von etwa 2 × 2 m geteilt, je dunkler ein Feld, desto mehr Versuche kamen von dort. Rechts der Anteil jeder Zone als Balken mit Anzahl (Basketball: Korbnähe, Zone, Mitteldistanz, Ecke 3er, 3er oben, Freiwurf; Fußball: Torraum, Strafraum, außerhalb; Handball: 6 m, Außen, Rückraum, 7 m; Futsal, Hockey und Lacrosse nach Entfernung). Der Filter *Beide / Heim / Gast* gilt auch hier.

### Versuche je Zeitabschnitt

Das Video wird in gleich lange Abschnitte geteilt (Basketball, Hockey, Lacrosse und American Football vier, Volleyball fünf, sonst zwei); Balken je Team und darunter die Differenz Heim – Gast je Abschnitt. Das Programm kennt keine Spieluhr: Unterbrechungen zählen mit, und ein Abschnitt ist nicht dasselbe wie ein Viertel oder eine Halbzeit, wenn das Video nicht genau ein Spielabschnitt ist.

### Ballbesitz und Ball im Feld

Ein Balken teilt die Zeit mit Ballbesitz auf Heim und Gast auf. Bei Feldsportarten zeigt *Ball im Feld*, wie lange der Ball im linken Drittel, in der Mitte und im rechten Drittel war – „links“ und „rechts“ wie im Kamerabild.

### Heatmap der Positionen

Die Karte *Positionen* ist eine Heatmap: Sie zeigt, wo sich ein Team oder der Ball während des Videos aufgehalten hat.

![Schritt 7 – Heatmap](img/de/step7-heat.webp)
*Schritt 7: Heatmap der Positionen, oben die Wahl Heim / Gast / Ball.*

* **Umschalten:** *Heim*, *Gast* oder *Ball* wählt, wessen Positionen gezeigt werden. Teams erscheinen in der Akzentfarbe, der Ball in Orange.
* **So entsteht sie:** Das Feld ist der Länge nach in 24 Felder geteilt, quer passend zum Seitenverhältnis. Für jedes Bild zählt jedes Feld, wie viele Spieler des Teams darin standen (bzw. ob der Ball darin lag). Gezählt werden nur **sichtbare** Spieler mit Teamzuordnung – geschätzte Positionen verdeckter Spieler, Schiedsrichter und Spieler ohne Teamfarbe zählen nicht mit. Der Ball zählt nur in Bildern, in denen er gefunden wurde.
* **So liest du sie:** Je kräftiger ein Feld, desto mehr Zeit; das kräftigste Feld ist das meistbesuchte, die übrigen sind daran gemessen. Leere Felder bleiben frei. Ruht die Maus auf einem Feld, siehst du dessen Anteil an allen gezählten Positionen in Prozent.
* **Wofür:** Wo verteidigt ein Team, wie hoch steht es, über welche Seite greift es an, wo hält sich der Ball am längsten auf? Vergleiche *Heim* und *Gast* im selben Abschnitt, oder zwei Abschnitte desselben Teams (z. B. erste und zweite Halbzeit als eigene Dateien).
* **Grenzen:** Spieler weit weg von der Kamera werden seltener erkannt, die ferne Seite erscheint deshalb oft blasser. Wechselnde Seiten zur Halbzeit vermischen sich, wenn beide Halbzeiten in einer Datei liegen. Positionen außerhalb des Felds zählen nicht.

### Teamform

Die Karte *Teamform* zeigt, wie breit und wie tief jedes Team steht. Sie rechnet nur mit den Positionen der Spieler und braucht deshalb keine Tor- oder Wurferkennung.

![Schritt 7 – Teamform](img/de/step7-shape.webp)
*Schritt 7: Teamform, oben der Verlauf der Breite, unten die durchschnittliche Aufstellung mit Ball in Abschnitt 1.*

* **Breite und Tiefe:** Die *Breite* misst quer zum Feld vom äußersten Spieler auf der einen Seite bis zu dem auf der anderen, die *Tiefe* längs zum Feld. Sind 7 oder mehr Spieler eines Teams sichtbar, bleibt bei der Tiefe der Spieler weg, der am weitesten vom Team entfernt steht (meist der Torwart). Ein Bild zählt nur, wenn mindestens 3 Spieler des Teams sichtbar sind.
* **Mit Ball / gegen den Ball:** Oben stehen für jedes Team die Durchschnittswerte, getrennt nach Ballbesitz. Ballbesitz heißt: Das Team des Spielers, der den Ball zuletzt hatte. Ohne Ballbesitz-Erkennung (z. B. in Sportarten, in denen das Programm keinen Ballführer bestimmt) gibt es nur *Alle*.
* **Verlauf:** Breite oder Tiefe über die Zeit, als gleitender Mittelwert, damit der Trend sichtbar wird. Ruht die Maus auf dem Diagramm, siehst du die Werte beider Teams zu diesem Zeitpunkt.
* **Durchschnittliche Aufstellung:** Für jeden Zeitabschnitt und wahlweise *Mit Ball*, *Gegen den Ball* oder *Alle* zeigt das Feld die mittlere Position jedes Spielerplatzes, den Teamschwerpunkt (+) und ein Rechteck aus mittlerer Breite und Tiefe. Plätze, die in weniger als einem Fünftel des Abschnitts sichtbar waren, fehlen.
* **Wofür:** Steht ein Team in Abschnitt 3 enger als am Anfang? Wie weit zieht es sich gegen den Ball zusammen, wie weit macht es das Feld mit Ball breit?
* **Grenzen:** Die Werte gelten für das Team, nicht für einzelne Spieler: Ohne Trikotnummern können zwei Spielerplätze die Person tauschen, und die durchschnittliche Aufstellung verwischt dann. Spieler weit weg von der Kamera werden seltener erkannt, was die Breite unterschätzen kann.

### Spielstand (geschätzt)

Ob ein Wurf oder Schuss traf, sieht die Erkennung nicht direkt. Sie erkennt aber, wie das Spiel danach weitergeht: Beim **Basketball** wirft nach einem Korb das andere Team innerhalb weniger Sekunden von der Grundlinie unter diesem Korb ein. Bei **Fußball, Futsal, Handball, Hockey und Lacrosse** stößt nach einem Tor das andere Team an (Anwurf, Anspiel, Face-off). Daraus schätzt die Karte den Spielstand und listet jeden Treffer mit Zeit, Team, Punkten und *wahrscheinlich* oder *möglich*. Freiwürfe werden nicht mitgezählt; bei Volleyball, Rugby und American Football ist keine Schätzung möglich. Prüfe die Treffer über die Clips – und stelle in Schritt 3 die Spielrichtung ein, dann stimmen die Teams zuverlässiger.

### Spielstand von der Anzeigetafel (Basketball)

Mit kalibrierter Anzeigetafel wird der Spielstand abgelesen statt geschätzt: Die Karte zeigt Stand, Viertel und jede Änderung mit Zeit, Team und Punkten. Jedes +1/+2/+3 wird dem passenden Wurfversuch kurz davor zugeordnet (Freiwurf für +1, 2er-Versuch für +2, 3er-Versuch für +3, gleiches Team, bis 20 s vorher). Der Werfer dieses Versuchs bekommt die Punkte – mit Wahrscheinlichkeit und ob seine Trikotnummer an ihm **gelesen** oder entlang der Spur **erschlossen** wurde. Ohne passenden Versuch gehen die Punkte nur ans Team. *Punkte je Spieler* zählt sie zusammen. Die Tafel zeigt Änderungen etwa ein bis zwei Sekunden später; das wird berücksichtigt. Korrekturen an der Tafel (Stand geht zurück) heben die letzte Zuordnung auf.

### Spielerstatistik (Basketball mit Anzeigetafel)

Je Team eine Tabelle, eine Zeile je Rückennummer: **Minuten** auf dem Feld, **Punkte** mit getroffenen **Dreiern, Zweiern und Freiwürfen**, **Fehlwürfe** (3/2/FW) und **+/−**: die Punkte des Teams minus die des Gegners, solange der Spieler auf dem Feld war (beim Darüberfahren der Stand dieser Zeit). Die Punkte kommen von der Anzeigetafel; der Werfer wird wie live ermittelt: ein +1 geht an den Spieler, der allein an der Freiwurflinie steht, ein +2/+3 an den erkannten Wurfversuch, sonst an den Spieler des punktenden Teams, der davor am nächsten am Korb war. Fehlwürfe sind nur die erkannten Versuche, nach denen keine Punkte kamen – meist weniger als in Wirklichkeit; ohne erkannten Versuch steht dort –. Punkte, deren Werfer keine lesbare Nummer hatte, stehen unter *ohne erkannte Nummer*.

**Alles hier ist elektronisch ermittelt und kann Fehler enthalten** – das steht auch auf der Karte. Es ersetzt keinen offiziellen Spielberichtsbogen.

### Spielzeit je Spieler

Zeit auf dem Feld je Rückennummer, getrennt nach Heim und Gast, mit Anteil an der Videodauer. Jede durchgehend verfolgte Spur zählt für die Nummer, die auf ihr am häufigsten gelesen wurde; Spuren ohne gelesene Nummer stehen unter *ohne erkannte Nummer*. Dafür muss beim Verarbeiten *Trikotnummern lesen und anzeigen* an sein. Namen kommen aus dem Kader in Schritt 4 (`7:Anna`).

### Reiter und Videos

Die Statistik ist in Reiter aufgeteilt: **Überblick** (Kennzahlen, Spielstand, Viertel), **Spieler** (Spielerstatistik), **Körbe** (Werfer prüfen, nur Basketball mit Anzeigetafel), **Würfe** (Wurfkarte, Zonen), **Team** (Ballbesitz, Heatmap, Formation) und **Videos**. Der zuletzt gewählte Reiter wird gemerkt.

Unter **Videos** werden mehrere Momente automatisch zu einem Video zusammengefügt, sich überschneidende Momente verschmelzen. Wähle *Highlights (alle Körbe)*, *Alles von Heim* / *Gast* oder *Je Spieler Heim* / *Gast (getrennt)* – letzteres erzeugt je Rückennummer ein Video aus den Körben, die Anzeigetafel und Nummernerkennung zugeordnet haben (elektronisch ermittelt, kann Fehler enthalten). Die Dateien landen in `out/videos/` als `Jahr.Monat.Tag_Name.mp4`, z. B. `2026.11.15_Spieler13.mp4`; bei einem zweiten Spiel am selben Tag kommt `_2` dahinter. Das Datum stammt aus der Aufnahmezeit des Videos, sonst aus dem Dateidatum.

### Körbe prüfen

Welcher Spieler einen Korb erzielt hat, ermittelt das Programm elektronisch – bei weit entfernten Körben ist das oft unsicher. Im Reiter **Körbe** prüfst du jeden Korb in wenigen Sekunden: Links stehen alle Körbe mit Zeit, Team, Punkten, Spielstand und dem zugeordneten Werfer (✓ = geprüft). Rechts laufen die letzten 6,5 Sekunden vor dem Korb in einer Schleife, vergrößert auf den Bereich um den Korb (Pause und Schieberegler zum Anhalten). Darunter stehen die **Vorschläge** des Programms und der ganze **Kader** der Mannschaft als Knöpfe; ein Klick wählt den Werfer und springt zum nächsten ungeprüften Korb. *Vorschlag übernehmen* bestätigt die Wahl des Programms, *unbekannt* lässt den Korb ohne Werfer, *Prüfung zurücknehmen* stellt die elektronische Zuordnung wieder her.

Deine Auswahl wird im Projekt gespeichert (Mannschaft und Spielstand nach dem Korb) und gilt sofort für Punkte je Spieler, Box-Score und die Spieler-Videos – auch nach einer neuen Auswertung desselben Spiels. Dafür muss das Video aus Schritt 2 noch am selben Ort liegen.

### Schlüsselmomente und Clips

Die Liste zeigt Versuche, Spielsituationen und bestätigte Wechsel mit Zeit, Team und Zone. Hake Momente an (*Alle* wählt alle) und klicke *Clips schneiden*: Für jeden entsteht in `out/clips/` ein kurzer Clip aus dem Video, 6 s vor bis 4 s nach dem Moment. *Clips zeigen* öffnet den Ordner. Dafür muss das Video aus Schritt 2 noch am selben Ort liegen.

### Live-Ticker-Simulation

Was hätte der Live-Ticker bei diesem Video gemeldet? Die Karte zeigt Einträge, Einträge pro 10 Minuten, bestätigte und mögliche Wechsel, Spielsituationen und die längste Pause. *Liveticker simulieren* erzeugt die Datei `liveticker.json` (oder du hakst in Schritt 4 gleich die Ausgabe *Liveticker-Datei* an), *Ticker ansehen* zeigt die Seite so, wie Zuschauer sie gesehen hätten. So weißt du vor einem Spiel, ob sich der Ticker lohnt. Teamnamen und Anzeige (Nummern/Namen) kommen aus Schritt 5.

---

## Aktualisieren

**Was ist neu:** Nach einem Update zeigt die Oberfläche einmal, was sich geändert hat; später zeigt ein Klick auf die Versionsnummer neben dem Namen es wieder. In der Mac-App steht unter *Reco Minimap → Über Reco Minimap*, was die installierte Version Neues bringt.

**Mac-App:** Beim Start fragt die App, wenn eine neue Version erschienen ist: *Version … ist verfügbar. Jetzt installieren?* Sie lädt das Update, prüft dessen Signatur, wechselt und startet sich neu; deine Projekte bleiben, wie sie sind. Läuft gerade ein Vorgang, wartet das Update. Von Hand: Menü *Reco Minimap → Nach Updates suchen …*.

**Windows- und Linux-Zip:** die neue Zip-Datei von der Release-Seite laden und entpacken.

**Selbst gebaut (cargo):** so wie unten beschrieben.

Beim Start fragt die Oberfläche einmal bei GitHub nach, ob es eine neuere Version gibt. Dabei wird nur die Anfrage selbst gesendet, keine Videos, Bilder oder Projektdaten.

* Gibt es eine, erscheint oben ein **blauer Hinweis** mit der Versionsnummer, einem Link *Was ist neu?* und dem Knopf *Jetzt installieren*.
* *Jetzt installieren* lädt den Quelltext dieser Version und baut das Programm neu. Das dauert einige Minuten und braucht dieselbe Rust-Installation, mit der du das Programm installiert hast. Den Fortschritt siehst du im Protokoll.
* Danach das Programm im Terminal mit **Strg+C** beenden und neu starten.

Auf der Kommandozeile: `reco-minimap update` zeigt, ob es etwas Neues gibt; `reco-minimap update --yes` installiert es. Die Prüfung beim Start schaltest du mit `reco-minimap ui --no-update-check` ab.

## Ergebnisse verwenden

**Minimap mit ffmpeg in ein Spielvideo einblenden** (`abschnitt1.mov` über `spiel.mp4`, unten rechts, 480 px breit):

```bash
ffmpeg -i spiel.mp4 -i out/abschnitt1.mov \
  -filter_complex "[1:v]scale=480:-1[m];[0:v][m]overlay=W-w-30:H-h-30:format=auto" \
  -c:v libx264 -crf 18 -pix_fmt yuv420p -c:a copy spiel_mit_minimap.mp4
```

Das Overlay beginnt zur Startzeit des Abschnitts; nimm `-ss` beim Spielvideo, wenn dein Abschnitt nicht bei null begann. Für ganze Spiele in mehreren Abschnitten erledigt `scripts/run_game.sh` Verarbeitung und Einblenden.

**Die Daten** (`.jsonl`) nutzt du in eigenen Auswertungen; das Format steht im [README](../README.md#output-formats).

---

## Wenn etwas nicht klappt

| Meldung oder Symptom | Was tun |
|---|---|
| *ONNX Runtime library not found* / roter Balken oben | `ORT_DYLIB_PATH` auf die `libonnxruntime…dylib` setzen (Version 1.24 oder neuer) und `reco-minimap ui` aus demselben Terminal starten. Siehe [Install](../README.md#install). |
| *CoreML provider is not included* | Die Bibliothek aus dem Python-Paket nehmen (`pip install onnxruntime`), nicht die von Homebrew – oder *Rechner* auf `CPU` stellen. |
| *ffmpeg not found* | `brew install ffmpeg` |
| *Durchsuchen …* tut nichts | Die Dateidialoge brauchen macOS (oder `zenity` unter Linux). Füge stattdessen den Pfad ein. |
| `zsh: command not found: #…` | Zeilen, die mit `#` beginnen, nicht ins Terminal einfügen – zsh behandelt sie dort nicht als Kommentar. |
| *Farben ermitteln* schlägt fehl | Kalibrierung prüfen (nur Spieler innerhalb des kalibrierten Felds zählen) und die Farben von Hand setzen. |
| Wenige Spieler erkannt | *Messen* (3b) ausführen. Das Programm folgt einem Spieler schon mit unsicheren Erkennungen (ab 0,30), startet einen Punkt aber erst bei einer sicheren (ab 0,60); ist das Modell auf deinem Material durchgehend unsicher, senke `--thr-player` auf der Kommandozeile (z. B. 0,5). Ein kleines oder unscharfes Bild begrenzt das Modell. |
| Ball selten erkannt (Standardmodell) | Das allgemeine Modell von Reco camera ist beim Ball unsicherer. Ein in Reco Trainer für die Sportart trainiertes Modell importieren und in Schritt 1 wählen. Mit dem Standardmodell gelten niedrigere Schwellen (Spieler ab 0,35, Ball ab 0,20). |
| *Modell laden* schlägt fehl | Es braucht einmal eine Verbindung zu GitHub. Hast du `yolo26n.onnx` schon (z. B. aus Reco camera): `reco-minimap fetch-model --from /pfad/zu/yolo26n.onnx`. |
| Teamfarben falsch oder Scheiben in der falschen Farbe | Farben in 3c von Hand setzen. Bei kräftigen Farben oder farbigen Feldflächen *Farbprobe an die Trikotfarben anlehnen* einschalten. |
| Zwei „Schiedsrichter“, obwohl keine da sind | *Spiel ohne Schiedsrichter* in 3c einschalten. |
| Scheiben an falscher Stelle | Neu kalibrieren, mit mehr Punkten über das ganze Feld; das grüne Feld muss auf den echten Linien liegen. |
| Schiedsrichter fehlen | Schiedsrichter-Trikotfarbe setzen (3c). |
| Sehr langsam | *Erkennung bei jedem N-ten Bild* mit höherem N; *Rechner* auf CoreML; *Messen* ausführen, damit weniger Kacheln nötig sind. |
| Nummern bleiben leer | Ist das Nummern-Modell installiert? Sind die Spieler groß genug (Zusammenfassung am Ende eines Laufs)? Hast du die Kader eingetragen? |
| Port belegt | Mit `reco-minimap ui --port 8800` starten. |

Hängst du fest? Schau ins Protokoll (unten auf der Seite): Es zeigt den genauen Befehl (`$ reco-minimap …`). Den kannst du in ein Terminal kopieren und bekommst dieselbe Ausgabe mit mehr Details.
