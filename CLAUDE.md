# CLAUDE.md – Projektregeln für DeckelLink

Diese Regeln gelten dauerhaft für alle Änderungen in diesem Repository.

## Sprache
- Benutzeroberfläche: **Deutsch**.
- Code, Bezeichner, technische Kommentare, Log-Meldungen: **Englisch**.
- Benutzerdokumentation (`README.md`, `docs/`): **Deutsch**.

## Technik
- Python **3.12+**, PySide6, pyserial, platformdirs. Keine Web-/Cloud-Komponenten. Netzwerk nur als ausgehende Verbindung zu einem RS-232/Ethernet-Adapter im lokalen Maschinennetz (TCP-Rohdaten oder RFC 2217); DeckelLink öffnet keine eingehenden Ports.
- Vollständige Typannotationen für alle öffentlichen Funktionen; `mypy` läuft im Strict-Modus.
- Die GUI spricht nie direkt mit pyserial – nur über `deckellink.transport.base.Transport`.
- **Keine blockierenden Operationen im GUI-Thread.** Port-I/O läuft in `gui/workers.py` (QThread + Worker); Worker greifen nie auf Widgets zu, sondern senden Signale.
- Zeit immer über `deckellink.clock.Clock` (testbar mit `FakeClock`).

## Sicherheit (nicht verhandelbar)
- **Kein automatischer Maschinenstart**, keine Ausführungs- oder Steuerbefehle, keine Achs- oder Modusfunktionen.
- Kein automatisches Senden beim Programmstart oder nach Dateiauswahl; Bestätigung unmittelbar vor jedem Transfer (ein Klick im Bestätigungsfenster; Warnungen werden dort gezeigt, aber nicht extra abgehakt – Entscheidung des Benutzers vom 2026-12-08: „ohne tausende Meldungen und Haken“).
- **Originaldateien niemals verändern.** Transformationen erzeugen separate Daten.
- **Keine stillen Dateiüberschreibungen** (`storage/files.py`: `write_new_file`, `unique_path`; vor Ersetzen Backup).
- Rust-Oberfläche: kein Simulationsmodus (Entscheidung des Benutzers vom 2026-12-03); die eingebaute Test-CNC ist nur für automatische Tests und den Selbsttest da und darf in der Oberfläche nicht erreichbar sein. Ohne eingestellte Schnittstelle ist jede Übertragung gesperrt.
- DNC extern (Entscheidungen des Benutzers vom 2026-12-03, Hauptbedienung „CNC-Dateien“): nur die vier Datenaufträge aus Steuerungshandbuch 3 (Inhaltsverzeichnis, Programm holen, Programm senden, Programm löschen) und daraus zusammengesetzte Abläufe (Kopieren, Umbenennen, Werkzeugtabelle ersetzen). Lesen startet per Klick; alles, was die Steuerung verändert, wird unmittelbar vorher bestätigt. Löschen nur einzelner Programmnummern, nach getippter Bestätigung und erst nach vollständig gespeicherter Sicherung; Umbenennen löscht die alte Nummer erst, wenn die neue zurückgelesen und identisch ist. `%TT` wird nur im Ablauf „Werkzeugtabelle ersetzen“ gelöscht (ein Klick im Bestätigungsfenster, Sicherung, bei Fehler Sicherung zurückschreiben; Entscheidung des Benutzers vom 2026-12-08: kein getipptes TT mehr, Umbenennen ebenfalls ohne Tippen). Keine Start-/Steuerbefehle, keine Maschinenparameter über DNC extern.
- **Keine NC-Dateiinhalte in Standardlogs.** Rohdatenprotokoll nur nach expliziter Aktivierung.

## DIALOG 11
- **Keine erfundenen DIALOG-11-Protokolleigenschaften.** Unbekanntes bleibt konfigurierbar, mit konservativem Standard, gekennzeichnet im Code und in `docs/VERIFICATION_CHECKLIST.md`.
- M30 nur als konfigurierbares Programmende; M82 nie ohne Profileinstellung.
- Nachladebetrieb nur über LSV2 und nur CNC-gesteuert (nächstes Telegramm erst nach Quittung); DeckelLink startet nie die Bearbeitung. LSV2-Details (Rahmung, BCC, Telegramminhalt) bleiben konfigurierbar und unverifiziert, bis an der FP2A geprüft.
- Maschinenparameter nur als Datei: Auslesen nach Ausgabe an der CNC, Schreiben nur in eine an der CNC freigegebene Parametereingabe. Keine Fernbefehle zum Lesen/Ändern von Parametern. Rust (Entscheidungen des Benutzers vom 2026-12-08, „ein Fenster“ und „auch ohne Sicherung, auch externe Dateien, nur grobe Inhaltsprüfung“): Schreiben braucht eine Datei, deren Inhalt grob wie Parameter aussieht (Gruppenkopf `%…`, Zeilen `Mnnnnn …`, 7-Bit-Text, keine Steuerzeichen; Dateiart egal) und genau eine Bestätigung im Fenster. Eine Sicherung ist freiwillig: Gibt es eine derselben Maschine, zeigt das Fenster den Vergleich und Abweichungen bei Softwarestand/Maschinennummer als Hinweis. Prüfsummen und EOT ergänzt DeckelLink auf einer Kopie; die Originaldatei bleibt unverändert. Bestätigung unmittelbar vor dem Schreiben und die grobe Inhaltsprüfung bleiben Pflicht. Die Python-Version behält ihre alten Sperren. Prüfsummen einer Gruppe, die bei der Übertragung beschädigt aussieht (falsche Prüfsumme und Zeilen, die keine Parameterzeilen sind), werden nie neu berechnet; solche Dateien werden nicht geschrieben. Maschinenparameter immer mit Hardware-Handshake RTS/CTS lesen und schreiben, unabhängig vom Profil und nicht abschaltbar (Entscheidungen des Benutzers vom 2026-12-13 und 2026-12-15, nach Meldung 8214 „Programmformat falsch“ beim Schreiben ohne Handshake; Rust und Python). Die Baudrate für Parameter ist in Rust wählbar, nur 300, 600, 1200, 2400, 4800, 9600 oder 19200 (Entscheidung vom 2026-12-15); dieselbe Liste bietet der Profil-Editor.
- Mitgelieferte Profile (`src/deckellink/resources/profiles/`) bleiben `unverified`, bis eine Prüfung an der realen FP2A dokumentiert ist.

## Rust-Neubau (`rust/`)
- Vom Benutzer freigegeben (2026-11-26): schrittweiser Neubau in Rust für maximale Stabilität; die Python-Version bleibt bis zur Gleichwertigkeit bestehen. Alle Sicherheitsregeln oben gelten unverändert auch für Rust.
- Vom Benutzer entschieden (2026-11-28): **Neue Funktionen nur noch in Rust.** Die Python-Version ist eingefroren und bleibt Referenz für den gemeinsamen Kern (NC-Prüfung, Übertragung, LSV2, Parameter, Diagnose, Simulator, Programmverwaltung). Fehlerkorrekturen im gemeinsamen Kern weiterhin in beiden Versionen.
- Vom Benutzer entschieden (2026-12-03): **Nur das Wesentliche.** Programme sauber auslesen und einlesen, Maschinenparameter, Werkzeuge (Werkzeugtabelle, Werkzeugdatei, CamCraft-Austausch), Nachladebetrieb, Grafik-Simulator sowie Debug-Werkzeuge (Mitschnitt aller empfangenen Daten, Terminal, Diagnose). Programmverwaltung, 3D-Werkzeuge, Halter, Standzeit, Schnittdaten, Einrichteblatt, Fehlerhilfe und Datensicherung wurden entfernt. Anleitungen des Benutzers sollen später in die Hilfe kommen.
- Kernbibliothek ohne `unsafe`, ohne `unwrap`/`expect`/`panic`/ungeprüfte Indizes (Workspace-Lints); Fehler als Werte mit deutscher Meldung.
- Mitgelieferte Profile nur in `src/deckellink/resources/profiles/` pflegen (Rust bindet sie ein).
- Der gemeinsame Kern muss mit Python übereinstimmen: `python tools/rust_parity.py` (nach `cargo build --release`) muss 0 Abweichungen melden.
- Vor Abschluss: `cd rust && cargo fmt --all --check && cargo clippy --all-targets -- -D warnings && cargo test --all`.

## Qualität – vor jedem Abschluss ausführen
```bash
export QT_QPA_PLATFORM=offscreen   # headless
ruff check src tests
ruff format --check src tests
mypy
pytest --cov=deckellink
```
- Tests nach relevanten Änderungen ausführen; keine echten COM-Ports in automatisierten Tests.
- Keine Platzhalter (TODO, FIXME, `pass` als Implementierung).
