# Verifikations-Checkliste DECKEL FP2A / DIALOG 11

Erste Punkte wurden am 2026-12-03 an einer FP2A abgelesen bzw. beim Auslesen beobachtet (siehe [DIALOG11.md](DIALOG11.md)); alle anderen sind offen. Bitte Ergebnisse mit Datum, Maschinennummer, Steuerungs-/Softwarestand und Prüfer eintragen.

| # | Punkt | Annahme / Standard in DeckelLink | Profilfeld | Ergebnis an realer FP2A |
|---|---|---|---|---|
| 1 | Tatsächliche Baudrate | 4800 (beide Profile); laut Trainingshandbuch an der Steuerung bis 19200 einstellbar (KONFIG I/O) | `serial.baud_rate` | **abgelesen 2026-12-03:** Gerät 5 RS232 4800, Gerät 6 DNC 9600 (KONFIG I/O) |
| 2 | Datenbits | 7 | `serial.data_bits` | **abgelesen 2026-12-03:** 7 (Gerät 5 und 6) |
| 3 | Parität | Profil A: keine · Profil B: gerade | `serial.parity` | **abgelesen 2026-12-03:** gerade (EVEN) → Profil B / C |
| 4 | Stoppbits | 1 | `serial.stop_bits` | **abgelesen 2026-12-03:** 1 |
| 5 | Handshake | A: RTS/CTS · B: keiner | `serial.rts_cts`, `xon_xoff`, `dsr_dtr` | offen |
| 6 | RTS/CTS-Verhalten (wann setzt die CNC CTS? hält sie den Sender an?) | A: CTS vor Sendebeginn erforderlich, max. 30 s Wartezeit | `serial.require_cts_before_send`, `handshake_timeout_ms`, `initial_rts` | offen |
| 7 | DTR/DSR-Verhalten | DTR initial aus, DSR nicht erforderlich | `serial.initial_dtr`, `require_dsr_before_send` | offen |
| 8 | Genaue Steckerart an der Maschine | unbekannt | – | offen |
| 9 | Kabelbelegung | unbekannt – keine Belegung vorgegeben | – | offen |
| 10 | Programmkopf (Zeichen vor dem Programm, z. B. `%`, Leader, Nullbytes) | keiner; Nullbytes werden entfernt | `transfer.program_start`, `strip_null_bytes` | **beobachtet 2026-12-03 (Ausgabe):** jede Datei beginnt mit `%Name`, endet mit `?` und 4-stelliger Prüfsumme (Verfahren bestätigt, siehe DIALOG11.md). Beim Einlesen offen |
| 11 | Verwendung von M82 | nicht verwendet (Startsequenz leer) | `transfer.program_start` | offen |
| 12 | Programmende | `M30,M2` (laut PLC-Programm einer FP2A) | `transfer.program_end`, `receive.end_sequence` | teilweise (Quelle PLC) |
| 13 | Notwendige Zeichen nach M30 (CRLF? weitere?) | CRLF, danach `EOT` CRLF am Dateiende (in Parameterausgabe beobachtet); Nachlaufzeit 500 ms | `transfer.line_ending`, `transfer.send_eot_trailer`, `receive.end_on_eot`, `receive.end_grace_ms` | teilweise (EOT bei Parametern beobachtet, bei NC-Programmen offen) |
| 14 | Maximale Zeilenlänge | Warnung ab 120 Zeichen | `transfer.max_line_length` | offen |
| 15 | Maximale Programmgröße | Warnung ab 500 000 Bytes; Empfangslimit 2 000 000 Bytes | `transfer.max_program_bytes`, `receive.max_receive_bytes` | offen |
| 16 | Dateinamen-/Programmnummernformat | nicht ausgewertet → `RECEIVED_<Zeit>.nc` | `receive.program_name_pattern` | teilweise: Ausgabe enthält `%10` (Kopf) und `%10*%` (Inhalt); Bedienung `%10` = Programm 10, `!!` = alles, `%` allein = Fehler 5208. Einlesen `%99` einer Datei mit Kopf `%10` → 8215; DeckelLink passt die Kopfzeilen jetzt an die Anforderung an und berechnet die Prüfsummen neu (Prüfsumme an der FP2A bestätigt für Ausgaben, Einlesen mit angepasster Nummer noch zu prüfen) |
| 17 | Verhalten bei Sonderzeichen (Tab, `;`, Kommentare in Klammern, Kleinbuchstaben) | Tabs → Leerzeichen; `;`-Zeilen und Kommentare werden beibehalten (Warnung) | `transfer.tab_handling`, `skip_semicolon_lines`, `comment_handling` | offen |
| 18 | Verhalten beim Empfang (Startbedienung an CNC, Pausen, Ende) | Ende per M30 + Zeilenende oder 5 s Inaktivität; Wartezeit auf erste Daten 120 s | `receive.*` | offen |
| 19 | Verhalten beim Senden (Einlesebereitschaft, notwendige Start-/Endverzögerung, Zeichenverzögerung) | 1000 ms Start-/Endverzögerung, keine Zeichen-/Paketverzögerung | `transfer.start_delay_ms`, `end_delay_ms`, `character_delay_ms`, `packet_*` | offen |
| 20 | Möglichkeit oder Unmöglichkeit von Drip-Feed (Nachladebetrieb) | über LSV2 implementiert, CNC-gesteuert über Quittungen; Nachladebetrieb laut Trainingshandbuch vorhanden (F3/F1/F8, Start in Betriebsart 2) | `protocol.*` | teilweise (Funktion dokumentiert, Protokoll offen) |
| 21 | Zeilenende, das die CNC beim Senden ausgibt | CRLF erwartet, andere werden normalisiert | `receive.normalize_line_endings` | offen |
| 22 | Kommentarzeichen der Steuerung | `(` … `)` | `transfer.comment_open/close` | offen |
| 23 | Unterstützt die DIALOG 11 LSV2 / DIN 66019 überhaupt, und in welchen Betriebsarten? | ja (Annahme, Profil C) | `protocol.mode` | teilweise: KONFIG I/O zeigt Protokoll LSV2 für Gerät 6; Betrieb offen |
| 24 | Schnittstellenparameter im LSV2-Betrieb | 9600 7E1, kein Handshake | `serial.*` (Profil C) | teilweise: 9600 7E1 1 Stoppbit, Protokoll LSV2 für Gerät 6 DNC abgelesen 2026-12-03; Handshake offen |
| 25 | Wer baut die Verbindung auf (ENQ vom PC oder Anforderung der CNC)? | PC sendet ENQ, alle 2 s, max. 120 s | `protocol.enq_interval_ms`, `link_timeout_ms` | **beobachtet 2026-12-03:** DNC lokal / Auslesen über Gerät 6 – die CNC beginnt mit `ENQ` (alle ca. 3,1 s, 4 Versuche, dann `EOT` + 8103); DNC extern – die CNC sendet nichts |
| 26 | Rahmung: transparent (`DLE STX/DLE ETX`) oder einfach (`STX/ETX`) | transparent | `protocol.transparent` | **bestätigt 2026-12-03:** transparent `DLE STX … DLE ETX` |
| 27 | Bildung des BCC | XOR über Text + ETX | `protocol.bcc_mode` | **bestätigt 2026-12-03:** XOR über Text + ETX (Telegramm `RDPP  %10`, BCC `0x31`) |
| 28 | Quittungsfolge (DLE 0/DLE 1), Verhalten bei NAK, WACK, RVI | wie DIN 66019 Basisverfahren | – | offen |
| 29 | Inhalt eines Telegramms (eine Zeile? mit CRLF? maximale Länge?) | 1 Zeile inkl. CRLF, max. 256 Zeichen | `protocol.lines_per_telegram`, `include_line_ending`, `max_telegram_length` | teilweise: Telegramm `RDPP  %10` (DNC-Protokoll laut HB3), je Telegramm ein eigener Austausch `ENQ` … `EOT`; laut HB3 Kapitel 3 max. 126 Zeichen je Telegramm |
| 30 | Programmkopf / Start- und Endtelegramme im LSV2-Betrieb | keine | `protocol.start_telegrams`, `end_telegrams` | offen |
| 31 | Maximale Zeit zwischen zwei Satzanforderungen im Nachladebetrieb | 10 min | `protocol.drip_feed_ack_timeout_ms` | offen |
| 32 | Verhalten der CNC bei Abbruch (EOT vom PC, EOT von der CNC) und bei Unterbrechung der Datenzufuhr | PC sendet EOT bei Abbruch | `protocol.send_eot_on_cancel` | offen |
| 33 | Programmausgabe der CNC per LSV2 (Empfang) | ENQ von der CNC, Ende mit EOT | – | teilweise: beginnt mit DNC-Telegramm `RDPP`+Kennung; Antwort `PTPP` nötig, Steuerung antwortet `M RT` (beobachtet); `T WA`, mehrere Programme bei „!!“ und 30 s Wartezeit auf weitere Anforderungen nach HB3 umgesetzt (0.10.0-alpha.6), an der FP2A noch ungeprüft; ab 0.10.0-alpha.7 im normalen Empfang (**Auslesen bestätigt 03.12.2026**: `%10`, `%TT`, Parameter `%MPG?`; mehrere Telegramme je Verbindung möglich), Einlesen/Nachladen (`TDPP` → `PRPP` → `M RR` → `R PP` … `T FD`) nach HB3 umgesetzt, ungeprüft |
| 34 | Kann die DIALOG 11 Maschinenparameter über V.24 ausgeben bzw. einlesen? Bedienfolge an der Steuerung | angenommen: ja, vom Bediener ausgelöst | – | **Ausgabe beobachtet 2026-12-03:** vollständig empfangen (23 Gruppen `%MPGnn`, Ende EOT); Einlesen offen |
| 35 | Format der Parameterdatei (Kopf, Kennung, Zeilenaufbau, Ende) | `%MPGnn`/`%MDGnn (NAME)`, `Mnnnnn Wert`, `?` + 4-Hex-Prüfsumme, `EOT` – aus echter Ausgabe abgeleitet | `parameters.identification_pattern` | teilweise (Datei beobachtet, Einlesen offen) |
| 36 | Ende der Parameterausgabe | `EOT`, ersatzweise Inaktivität 5 s | `receive.end_on_eot`, `parameters.inactivity_timeout_ms` | teilweise (EOT in Datei beobachtet) |
| 37 | Schutz der Parametereingabe (Schlüsselschalter, Schlüsselzahl, Betriebsart) | muss an der CNC freigegeben werden | – | offen |
| 38 | Akzeptiert die Steuerung eine vollständige Parameterdatei oder nur Teilmengen? | vollständige Datei | – | offen |
| 39 | Verhalten der Steuerung bei fehlerhafter oder abgebrochener Parametereingabe | unbekannt | – | offen |
| 40 | DNC extern: Schreibweise der Kennung beim Holen/Senden/Löschen | `PTPP%10` (ohne Leerzeichen), Suche weiterer Schreibweisen beim Holen bleibt als Rückfall | CNC-Dateien → Details für die Fehlersuche (`dnc_extern::IdentStyle`) | **beobachtet 2026-12-03:** `PTPP  %10` → `PTPPF 101`; `PTPP%10`, `PTPP%TT` und `PRPP%20` angenommen (`M RT` / `M RR`). `R CL%10` noch nicht sauber beobachtet |
| 47 | DNC extern: Pause zwischen zwei Aufträgen | 2 s vor jeder Anforderung; übrig gebliebene Telegramme werden verworfen, ungefragte Ausgaben mit `T BD` beendet | Details für die Fehlersuche (`ExternOptions::pause_s`) | **beobachtet 2026-12-03 (alpha.10):** ohne Pause beantwortet die Steuerung die vorige Anforderung noch einmal (`M RT` auf `R CL%10`, `PRPPF 005` auf `PTPP%20`, einmal `0x04` vor dem nächsten Telegramm). Ob 2 s reichen und ob `T BD` die hängende Steuerung freigibt (statt Neustart), ist offen |
| 41 | DNC extern: Format des Inhaltsverzeichnisses (`R CD`) und der Programmstruktur (`R PD`) | Text wird unverändert angezeigt, `%`-Namen werden herausgesucht | – | **beobachtet 2026-12-03:** `PTCD` → `M RT`, ein `R CD`-Block `%10   ( -D11-000028- - - )` + CRLF CRLF, dann `T FD` (eine Zeile je Programm). Programmstruktur `R PD` offen (Knopf „Struktur“, Rohdaten unter `raw/Programmstruktur_*`) |
| 42 | DNC extern: Antwort auf Löschen (`M OK` / `R CLF`) | laut Handbuch | – | **beobachtet 2026-12-04:** `R CL%20`, `R CL%30` und `R CL%TT` → `M OK`, Programme danach nicht mehr im Inhaltsverzeichnis; mit 2 s Pause liefen Löschen, Kopieren und Umbenennen sauber |
| 43 | Programmnummer beim Einlesen an Anforderung anpassen (`%10` → `%99`, Prüfsummen neu) | Kopfzeilen + Prüfsummen geändert, Original unverändert | – | offen |
| 44 | DNC extern: Kontrolle durch Zurücklesen – Vergleich ohne führende/folgende Zeilenenden und ohne Endezeichen 0x04 | gleich = identisch | `dnc_extern::core_content` | offen |
| 45 | DNC extern: Darf beim Senden das von der Steuerung ausgegebene Endezeichen 0x04 mitgesendet werden (Kopieren sendet die Datei, wie sie geholt wurde)? | wird mitgesendet | – | offen |
| 46 | Werkzeugtabelle `%TT`: Bedeutung von `I/M:M` und `S0`; nimmt die Steuerung eine geänderte Tabelle an? | Felder bleiben unverändert, nur R, L, Name | `toolsync::merged_file` | **teilweise beobachtet 2026-12-04:** `PRPP%TT` bei vorhandener Tabelle → `PRPPF 005`; nach `R CL%TT` → `M OK` wurde die neue Tabelle angenommen (`M RR`, 48 Zeichen), zurückgelesen kamen 54 Zeichen – Inhalt nicht gespeichert. Ab alpha.13 werden gesendete und zurückgelesene Tabelle gespeichert und Werkzeug für Werkzeug verglichen (`toolsync::table_differences`); offen |
| 48 | Makroprogramme: Kennung `%%<n>` | als `%1` geführt, `PTPP%%1`; nur Lesen (holen, sichern, vergleichen), Senden/Löschen/Kopieren gesperrt | `dnc_extern::is_macro`, `check_name` | **beobachtet 2026-12-04:** Inhaltsverzeichnis `%%1   ( -D11-000050-____F_-10.10.27-MAKRO BOHREN)`; DNC lokal Auslesen `RDPP  %%1`, Datei mit `%%1`, `%%1*%` (Hauptteil), `%%1*1` (Unterprogramm). `PTPP%%1` über DNC extern noch nicht geprüft |
| 49 | Unterprogramme | Teil der Programmdatei (`%10*1`, `%10*2`, …), werden mit dem Programm geholt und gesendet | – | **beobachtet 2026-12-04:** `%10*1   ( - -000018- - - )` in der Datei von %10 |
| 50 | Globale P-Parameter `%PP` | beim Auslesen „%*“ über DNC lokal als eigene Datei `P-Parameter_…` gespeichert; über DNC extern nicht angefordert (nicht im Inhaltsverzeichnis) | `appdata::d11_label` | **beobachtet 2026-12-04:** `RDPP  %PP`, Inhalt `PP1  = 22 [PARAM TEST]` |
| 52 | Werkzeugzeile: Bedeutung von `I/M:`, Einheit von FE/FZ, Bedeutung von FEU/FZU („/U“) | Anzeige mit den Bezeichnungen der Werkzeugseite; DeckelLink schreibt nur R, L, Name | `toolsync::TOOL_FIELDS` | **teilweise beobachtet 2026-12-04:** Zuordnung Wort ↔ Anzeige an der Steuerung (Werkzeug, M/I, Kommentar, Radius, Laenge, F-Ebene, F-Ebene/U, F-Zustellung, F-Zustellung/U, Drehzahl, Versatz X/Y/Z); Einheiten offen |
| 51 | Empfangsbereitschaft: Daten fremder Einstellungen (Parameterausgabe über Gerät 5) | ab 16 Bytes ohne LSV2-Rahmen gilt die Ausgabe als fremd; nach 2 s Ruhe wartet DeckelLink 3 min mit dem Parameterprofil, der Bediener startet die Ausgabe neu; `TDPP` ohne bestätigte Sendung → `TDPPF ` | `dnc_transfer::FOREIGN_MIN_BYTES`, `standby_app` | offen |
| 40 | Gleiche Schnittstellenparameter/Protokoll wie für NC-Programme? | ja (gleiches Profil) | `serial.*`, `protocol.*` | offen |
| 44 | Format der Werkzeugdatei der DIALOG 11 (Ein-/Ausgabe über Daten-Transfer) | unbekannt – nur unverändertes Zurücksenden empfangener Dateien bzw. Vorlage (unverifiziert) | Vorlage in der Werkzeugverwaltung | offen |
| 42 | Prüfsummenverfahren der Parametergruppen | wie bei Programmen (Summe ohne CR/LF/Leerzeichen); DeckelLink prüft damit ausgelesene und gewählte Dateien, berechnet aber nie neue Prüfsummen für das Schreiben | `fileformat::check_checksums` | **bestätigt 2026-12-03** an allen 23 Gruppen einer Ausgabe über Gerät 5 (4800 Baud); ob die Steuerung eine geänderte Gruppe mit neuer Prüfsumme annimmt, ist offen |
| 43 | Lehnt die Steuerung Parameterdateien eines anderen Softwarestands ab bzw. ist das gefährlich? | Schreiben nur bei gleichem Softwarestand und gleicher Maschinennummer wie die Sicherung | – | offen |
| 41 | Betrieb über RS-232/Ethernet-Adapter: Modell, Modus (TCP-Server/RFC 2217), Adapter-Einstellungen, Handshake im Adapter | nur gegen lokalen TCP-Testserver geprüft | Einstellungen → Verbindungsart | offen |

## Protokoll der Verifikation

| Datum | Maschine / Steuerungsstand | Profil | Geprüfte Punkte | Ergebnis | Prüfer |
|---|---|---|---|---|---|
| – | – | – | – | – | – |
