# DeckelLink in Rust (Neubau, in Arbeit)

Ziel ist **maximale Programmstabilität**: eine einzelne Windows-`.exe` ohne Python-Laufzeit. Die Kernbibliothek kann nicht unbemerkt abstürzen. Die bisherige Python-Version bleibt nutzbar, bis die Rust-Version gleichwertig ist.

## Stabilitätsregeln (vom Compiler erzwungen)

- `unsafe` ist verboten (`forbid`).
- `unwrap`, `expect`, `panic!`, `todo!`, `unreachable!` und ungeprüfte Indexzugriffe (`a[i]`) sind im Produktionscode verboten (Clippy-Lints `deny`). Jeder Fehler wird als Wert behandelt und mit deutscher Meldung und möglichen Ursachen gemeldet.
- Ganzzahlüberläufe werden auch im Release-Build geprüft (`overflow-checks = true`).
- CI-Gates: `cargo fmt --check`, `cargo clippy -- -D warnings`, Tests unter Linux und Windows.
- **Eigenschaftstests (proptest):** Zufällige Bytes, Profile und Programme dürfen nie zu Abstürzen führen. Senden und Empfangen über die simulierte CNC liefert bitgenau dieselben Daten.
- **Gleichwertigkeitstest mit Python:** `tools/rust_parity.py` vergleicht Prüfung und Aufbereitung beider Versionen über Tausende Zufallsdateien und Profilvarianten. Für Maschinenparameter vergleicht er Struktur, Befunde, Diff-Zählung und Diff-Text sowie die Schreibsperren. Dafür erzeugt er Tausende zufällige und veränderte Parameterdateien. Erkennung des Datenformats und Loopback-Prüfmuster prüft er ebenfalls mit Zufallsdaten. Für LSV2 vergleicht er außerdem 14 Szenarien Byte für Byte: gesendete und empfangene Bytes, Endzustand, Daten und Dauer. Die Szenarien decken NAK, verlorene Quittung, WACK, EOT durch die CNC, Verbindungsabbruch, BCC-Varianten, Start- und Endtelegramme sowie den Empfang mit fehlerhafter Prüfsumme ab. Dieser Test hat bereits einen Meldungsfehler in der Python-Version gefunden: „215 Bytes. Grenze“ statt „215 Bytes, Grenze“.

## Aufbau

```
rust/
  crates/deckellink-core/   Bibliothek ohne GUI
    model.rs, profile.rs    Profile (gleiches JSON-Format; mitgelieferte Profile werden aus
                            src/deckellink/resources/profiles eingebunden - eine Quelle für beide)
    nc/                     Prüfung (analyzer), Aufbereitung (transformer), Bytehilfen (checks)
    clock.rs                Zeitquelle (System, beschleunigt, virtuell für Tests), Abbruch-Token
    transport/              serieller Port (serialport), TCP-Netzwerkadapter, RFC 2217 (rfc2217.rs),
                            Simulator, simulierte LSV2-CNC (lsv2_sim.rs), Loopback
    transfer/               Senden und Empfangen ohne Protokoll, Zustände, Fortschritt;
                            LSV2-Verbindung und Telegramme (lsv2.rs), LSV2-Senden/-Nachladen/-Empfangen
                            (lsv2_transfer.rs)
    parameters/             Maschinenparameter: Dateistruktur (fileformat), Vergleich wie Python-difflib
                            (difflib), Schreibsperren (mod.rs), Lesen/Schreiben (transfer), Archiv (archive)
    storage.rs              SHA-256, exklusives Anlegen, atomares Schreiben (nie still überschreiben)
    appdata.rs              Datenordner, settings.json und Empfangsarchiv (kompatibel zur Python-Version)
    scenarios.rs            Test-CNC-Szenarien (nur für automatische Tests und den Selbsttest)
    library.rs              Bibliotheksformat der Python-Version (nur noch für den Gleichwertigkeitstest)
    runtime.rs              Laufzeitverlauf und lernender Korrekturfaktor der Schätzung
    tooldb.rs               Werkzeugtabelle tools.json, Prüfung, Werkzeugdatei aus Vorlage und Einlesen
                            einer Werkzeugdatei der Steuerung mit derselben Vorlage (Format nicht verifiziert)
    toolmodel.rs            Werkzeugarten
    camcraft.rs             Austausch mit CamCraft (*.camtools): Einlesen, gemessene Längen zurückschreiben
    sim/                    DIALOG-11-Simulator: Syntax, Rechenausdrücke, Geometrie, Interpreter,
                            Zyklen G81-G89, Wiedergabe, Menübaum, Befehlsübersicht
  crates/deckellink-cli/    Kommandozeile
  crates/deckellink-gui/    Oberfläche (egui), Programm deckellink(.exe)
    app.rs                  Zustand und Aktionen (ohne Fenster testbar)
    ui.rs                   Seiten und Dialoge
    worker.rs               Hintergrund-Threads für alle Port-Zugriffe
    logic.rs                Sperren (Gates), Anzeigehilfen, Transportauswahl
```

## Oberfläche

`deckellink` (unter Windows `deckellink.exe`) ist bewusst schlank gehalten (Entscheidung des Benutzers vom 03.12.2026): Daten sauber auslesen und einlesen, Maschinenparameter, Werkzeuge (mit CamCraft), Nachladebetrieb, Grafik-Simulator und Debug-Werkzeuge. Einen Simulationsmodus gibt es nicht mehr – das Programm arbeitet immer mit der eingestellten Schnittstelle.

**Seitentasten:**
1. **CNC-Dateien (DNC extern)** – Startseite und Hauptbedienung. Links die Programme der Steuerung, rechts ein Ordner des PCs. Holen, Senden, Kopieren, Umbenennen und Löschen per Knopf, Doppelklick oder Rechtsklick; DeckelLink führt das über DNC extern aus (an der CNC „DNC extern“ wählen). Schreibende Aufträge werden vorher bestätigt, Löschen und Umbenennen nur mit eingetippter Nummer und nach gespeicherter Sicherung; nach dem Senden wird zur Kontrolle zurückgelesen. Außerdem: „Alles sichern“, „Mit PC vergleichen“ (gleich/abweichend/nur Steuerung/nur PC), „Verlauf“ mit Zeilenunterschieden zwischen gespeicherten Fassungen, mehrere angekreuzte Dateien gemeinsam senden, „Struktur“ (Programmstruktur) und „Steuerung freigeben“. Programme zeigen den Kommentar aus ihrem Kopf (z. B. „Bohrplatte“). Rechts gibt es neben „PC (lokal)“ den Reiter „Netzwerk“: einen unter Einstellungen festgelegten Netzwerkordner, mit dem Dateien in beide Richtungen kopiert werden, ohne je etwas zu überschreiben.
2. **Empfangen CNC → PC** – DNC lokal / ohne Protokoll: F1 Empfangen, dann an der CNC die Ausgabe auslösen. Mit „Automatisch empfangen“ (Einstellungen, Standard an) ist DeckelLink auch ohne F1 bereit: Startet der Bediener an der CNC eine Ausgabe, meldet ein Fenster Start, Abschluss oder Abbruch. Eine Parameterausgabe über Gerät 5 wird erkannt, dann wartet DeckelLink mit dem Parameterprofil auf den Neustart der Ausgabe. Will die CNC einlesen, antwortet DeckelLink „nicht bereit“ und bietet an, die Datei zum Senden zu laden. Gesendet wird nur nach Bestätigung. Jede empfangene Datei wird neu gespeichert (nie überschrieben), die Rohbytes zusätzlich unter `raw/`.
3. **Senden PC → CNC** (Einlesen / Nachladen an der CNC) – Datei öffnen, prüfen, mit Bestätigung an die Maschine senden; Nachladebetrieb (nur LSV2-Profil) mit Live-Ansicht und Laufzeit.
4. **Empfangene Dateien** – Empfangsarchiv; jede Datei kann zum Senden geladen werden.
5. **Maschinenparameter** – Auslesen und Schreiben mit allen Schreibsperren.
6. **Werkzeuge** – Werkzeugtabelle, Abgleich mit der Werkzeugtabelle der Steuerung (DNC extern), Vorlage der Werkzeugdatei, Reiter CamCraft.
7. **Terminal / Debug-Mitschnitt** – Test auswählen (frei, Auslesen über Gerät 6, DNC lokal nur zuhören / mit Quittungen, DNC extern nur zuhören, Einlesen über Gerät 6, Parameter über Gerät 6), Schritte an der CNC befolgen, F1 DEBUG STARTEN, F8 STOPP. Es entstehen `raw/Debug_<Test>_<Zeit>.bin` (Rohdaten), `.log.txt` (Zeitablauf mit Steuerzeichen, erkannten LSV2-Telegrammen, Leitungszuständen, Pausen und Zusammenfassung) und `.hex.txt`. DeckelLink sendet dabei höchstens LSV2-Quittungen (DLE 0/DLE 1) – nie Programme, Befehle oder Anforderungen.
8. **Einstellungen** – Schnittstelle (COM-Port, TCP, RFC 2217), Profile (Normalbetrieb und Maschinenparameter), Rohdatenprotokoll.
9. **Protokoll**

**Hilfsfunktionen:** GRAFIK (DIALOG-11-Grafik-Simulator, rein offline), DIAGNOSE (Loopback-Test, Datenformat mitlesen, Diagnosepaket), INBETRIEBN. (Inbetriebnahme-Assistent), HILFE (eingebaute Anleitungen).

Die Kopfleiste zeigt die eingestellte Schnittstelle grün, oder orange „KEINE SCHNITTSTELLE“, solange keine gewählt ist – dann ist jede Übertragung gesperrt.

**Sicherheitsregeln (unverändert):**
- Gesendet wird erst nach einem Bestätigungsfenster unmittelbar vor der Übertragung (Datei, Profil, Schnittstelle, Aufbereitung, Warnungen). Ein Klick genügt; Warnungen werden dort angezeigt, aber nicht mehr extra abgehakt.
- Der Nachladebetrieb ist nur mit einem LSV2-Profil möglich; DeckelLink startet nie die Bearbeitung.
- Alle Port-Zugriffe laufen in einem Hintergrund-Thread; „Abbrechen“ wirkt sofort.
- Maschinenparameter: jede Datei, deren Inhalt grob wie Parameter aussieht, auch ohne vorherige Sicherung; ein Fenster (mit Vergleich, falls eine Sicherung derselben Maschine da ist), ein Klick; Prüfsummen und EOT ergänzt DeckelLink; danach Kontrolle durch erneutes Auslesen.
- Originaldateien werden nie verändert, nichts wird still überschrieben.

Bedienung: Softkeys F1–F8 (auch über die Tasten F1–F8), Esc bricht ab, Strg+1…8 wählt eine Seite, Strg+O öffnet eine Datei, Strg+Plus/Minus/0 ändern die Schriftgröße. Eine Datei auf das Fenster ziehen lädt sie (gesendet wird nichts).

**Windows-Installer** `installer/deckellink-rust.iss` (siehe `docs/INSTALLATION.md`), Selbsttest `deckellink --smoke-test` (arbeitet mit einer eingebauten Test-CNC, öffnet keinen Port).

Release: Workflow `.github/workflows/rust-release.yml` (Tag `rust-v<Version>` = Version in `rust/Cargo.toml`) baut Installer, portables ZIP und Prüfsummen und veröffentlicht ein Vorabrelease.

Tests:
- `tests/flows.rs` prüft die Abläufe ohne Fenster: Jedes Bild wird mit egui gezeichnet, die Aktionen sind dieselben wie bei den Schaltflächen.
- Geprüft werden Senden mit und ohne Bestätigung, Abbruch, Empfang ohne Überschreiben, Mitschnitt, Nachladebetrieb, alle Parameter-Schreibsperren, Sperre ohne Schnittstelle und der CamCraft-Austausch. Dafür ersetzt eine eingebaute Test-CNC die Schnittstelle; in der Oberfläche ist sie nicht erreichbar.

Unter Linux braucht das Fenster zur Laufzeit `libxkbcommon-x11`. Unter Windows sind keine zusätzlichen Bibliotheken nötig.

## Kommandozeile (Etappen 1 bis 3)

```
deckellink-cli profiles
deckellink-cli check TEIL.nc [--profile dialog11_7e1_none]
deckellink-cli prepare TEIL.nc TEIL_transfer.nc
deckellink-cli ports
deckellink-cli send TEIL.nc --sim
deckellink-cli send TEIL.nc --port COM3 --profile dialog11_7n1_rtscts
deckellink-cli receive NEU.nc --port COM3
deckellink-cli send TEIL.nc --tcp 192.168.0.50:4001
deckellink-cli send TEIL.nc --rfc2217 192.168.0.50:4001
deckellink-cli send TEIL.nc --sim --profile dialog11_lsv2_7e1 --drip
deckellink-cli receive NEU.nc --sim --profile dialog11_lsv2_7e1
deckellink-cli param-check PARAM.par
deckellink-cli param-diff ALT.par NEU.par
deckellink-cli param-read --port COM3 --archiv D:\DeckelLink
deckellink-cli param-write NEU.par --port COM3 --archiv D:\DeckelLink
```

Mit einem LSV2-Profil wird an einer realen Schnittstelle nach dem DNC-Protokoll (DNC lokal, Steuerungshandbuch 3) übertragen: DeckelLink wartet auf die Anforderung der CNC (`TDPP` beim Einlesen/Nachladen, `RDPP` beim Auslesen). `--drip` startet den Nachladebetrieb. Er ist nur mit LSV2-Profil möglich, und die CNC bestimmt das Tempo: Das nächste Telegramm geht erst nach ihrer Quittung hinaus. DeckelLink startet die Bearbeitung nie. Die LSV2-Einzelheiten bleiben unverifiziert, bis sie an der FP2A geprüft sind (siehe `docs/VERIFICATION_CHECKLIST.md`).

**Maschinenparameter** werden nur als Datei übertragen. Zum Auslesen startet man die Ausgabe an der CNC. Geschrieben wird nur in eine Parametereingabe, die an der CNC freigegeben ist. Fernbefehle gibt es nicht. `param-write` läuft so ab:

1. Prüfsummen und EOT werden auf einer Kopie ergänzt (die Datei selbst bleibt unverändert).
2. Im selben Aufruf wird eine Sicherung ausgelesen und ins Archiv gelegt – mit `--ohne-sicherung` entfällt das.
3. Der Inhalt wird grob geprüft (Gruppenkopf, Parameterzeilen, 7-Bit-Text); die Dateiart ist egal.
4. Der Vergleich mit der Sicherung und Hinweise (z. B. andere Maschinennummer) werden angezeigt; vor dem Senden einmal `j` eingeben.
5. Danach werden die Parameter zur Kontrolle erneut ausgelesen und mit der geschriebenen Datei verglichen.

Die Option `--freischalten` wird für alte Aufrufe noch angenommen, ist aber nicht mehr nötig.

Das Parameterformat bleibt unverifiziert.

Senden an einen realen Port (`--port`, `--tcp`, `--rfc2217`) beginnt erst, wenn unmittelbar vorher `SENDEN` eingetippt wurde. Dateien werden nie überschrieben.

## Bauen

```
cd rust
cargo test --all
cargo build --release      # target/release/deckellink(.exe) und deckellink-cli(.exe)
```

## Etappen

| Etappe | Inhalt | Stand |
|---|---|---|
| 1 | Profile, NC-Prüfung/-Aufbereitung, Ports (seriell, TCP), Simulator, Senden/Empfangen, CLI, CI, Gleichwertigkeitstest | **fertig** |
| 2 | LSV2-Protokoll und Nachladebetrieb, simulierte LSV2-CNC, RFC 2217; Gleichwertigkeit auf Byte-Ebene (14 LSV2-Szenarien) | **fertig** |
| 3 | Maschinenparameter (Dateistruktur, Vergleich, Archiv, Schreibsperren, Kontrolle); Gleichwertigkeit für Zufalls-Parameterdateien inkl. Diff-Texten | **fertig** |
| 4 | Oberfläche (egui) mit allen Seiten, Profileditor, Diagnose (Loopback, Formaterkennung, Diagnosepaket), Aufzeichnung abspielen, Inbetriebnahme-Assistent, Hilfe | **fertig** |
| 5 | DIALOG-11-Simulator mit Grafik und Steuerungsmenüs; Gleichwertigkeit für das Demoprogramm und Zufallsprogramme (Bahnen, Meldungen, Zustände, Parameter) | **fertig** |
| 6 | Programm- und Werkzeugverwaltung, Windows-Installer mit Selbsttest; Gleichwertigkeit für Werkzeugaufrufe, Dateiart, Metadaten und Werkzeugdatei-Vorlage | **fertig** |

Mit Etappe 6 hat die Rust-Version den vollen Funktionsumfang der Python-Version. Bis zur Prüfung an der FP2A und der Freigabe durch den Anwender bleibt die Python-Version die Referenz.
