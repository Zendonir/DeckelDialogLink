# Fehlersuche

In der Rust-Version führt die Seite **6 Fehlerhilfe** mit Fragen Schritt für Schritt durch diese Fälle (geführte Störungssuche) und bietet eine eigene, durchsuchbare Tabelle für Meldungen der Steuerung (Nummer, Text, Ursache, Abhilfe). Die Tabelle startet leer, weil die vorliegenden Unterlagen keine Liste der DIALOG-11-Meldungen enthalten.

Zu jedem Fehler zeigt DeckelLink eine verständliche Meldung mit möglichen Ursachen; die technischen Details sind einklappbar und stehen im Log (*Protokoll → Log-Ordner öffnen*).

## Port lässt sich nicht öffnen
| Meldung | Ursachen / Abhilfe |
|---|---|
| „COMx konnte nicht geöffnet werden – der Anschluss ist belegt." | Anderes Programm (Terminal, DNC-Software, zweite DeckelLink-Instanz) schließen. Adapter ab- und anstecken. |
| „COMx wurde nicht gefunden." | Adapter getrennt oder neue COM-Nummer nach Umstecken → *Einstellungen → Ports suchen*. Treiber im Gerätemanager prüfen. |
| „COMx konnte nicht geöffnet werden." | Treiber fehlt/defekt; Rechte; Port existiert nicht mehr. |

## Netzwerkadapter nicht erreichbar
- IP-Adresse/TCP-Port falsch, Adapter aus oder nicht im selben Netz (Ping testen).
- Adapter nicht im Modus „TCP Server" bzw. „RFC 2217".
- Eine andere Anwendung hält bereits die einzige erlaubte Verbindung.
- Firewall des PCs blockiert ausgehende Verbindungen.
- „Einstellungen passen nicht zur Verbindungsart": TCP-Rohdaten + Profil mit CTS-Prüfung → CTS-Prüfung abschalten (Handshake im Adapter) oder RFC 2217 wählen.

## Senden hängt bzw. „Sendefreigabe (CTS) nicht erteilt"
- An der CNC wurde das Einlesen nicht gestartet.
- Profil mit RTS/CTS, aber Kabel führt CTS nicht → Kabel prüfen oder (nach Verifikation!) Profil ohne Handshake.
- Adapter unterstützt Modemleitungen nicht → *Diagnose → Port zur Diagnose öffnen* und CTS/DSR beobachten.

## Zeitüberschreitung während des Sendens
- Steuerung hält per Handshake an (Speicher voll, Einlesen beendet).
- Falsche Baudrate/Parität: Steuerung verwirft Daten.
- Zeichen-/Paketverzögerung im Profil versuchen, falls die Steuerung langsam einliest (nur nach Rücksprache mit Unterlagen).

## Empfangene Zeichen sind verfälscht
- Bytes > 0x7F oder vereinzelt falsche Zeichen → **Parität** oder Datenbits stimmen nicht (7N1 vs. 7E1).
- Durchgehend unlesbar → **Baudrate** falsch.
- Störungen: geschirmtes, kürzeres Kabel, Masseführung prüfen.

## Empfang endet nicht oder zu früh
- Endet nicht: Endsequenz (Standard `M30`) wird nicht gesendet → Inaktivitätszeit beachten (Standard 5 s) bzw. Empfangsende auf „Endsequenz oder Inaktivität" stellen.
- Endet zu früh: Steuerung macht Pausen > Inaktivitätszeit → Inaktivitäts-Timeout erhöhen.
- „Maximale Empfangsgröße überschritten" → Limit im Profil erhöhen (0 = unbegrenzt, nicht empfohlen).

## LSV2 / Nachladebetrieb
| Meldung | Ursachen / Abhilfe |
|---|---|
| „CNC hat die LSV2-Verbindung nicht angenommen (keine Quittung DLE 0 auf ENQ)" | CNC nicht im Empfangs-/Nachladebetrieb; Steuerung erwartet kein LSV2; Baudrate/Parität falsch. Im Terminal prüfen, ob überhaupt Zeichen zurückkommen. |
| „… nach mehreren Wiederholungen abgebrochen (NAK)" | BCC-Bildung oder Rahmung (transparent/einfach) passt nicht → Profil *Protokoll* ändern; Parität prüfen. |
| „CNC hat ein Telegramm nicht quittiert" | Im Nachladebetrieb: Satz dauert länger als das Quittungs-Timeout → Timeout erhöhen. Sonst: CNC angehalten. |
| „CNC hat die Übertragung beendet: … EOT" | Programm an der Steuerung abgebrochen, Speicher voll, Fehler im Datenstrom. |

Im Terminal erscheinen Steuerzeichen lesbar als `<ENQ>`, `<DLE>`, `<STX>`, `<ETX>`, `<EOT>`, `<NAK>`.

## Maschinenparameter
- „Schreiben gesperrt: …" nennt alle fehlenden Voraussetzungen (Profilfreigabe, Sitzungsfreischaltung, aktuelle Sicherung, Prüffehler, keine Änderungen).
- **Steuerung meldet „8214: Programmformat falsch" beim Einlesen der Parameter:** 8214 ist die Sammelmeldung der Steuerung für „Einlesen auf der Schnittstellenkarte abgebrochen“ (Firmware-Analyse 7.07: NPP-Ergebnis 0x659). Die eigentliche Ursache meldet die Karte kurz davor: 8101 (mehr als 5 Paritäts-, Rahmen- oder Überlauffehler, also falsche Baudrate oder Parität), 8105 (Übertragungsfehler), 8106 (Prüfsumme einer Gruppe falsch), 8209–8213 (Syntaxfehler im Gruppenkopf oder in einer MP-Zeile) oder eine Zeile mit mehr als 400 Zeichen. Häufigste Ursache sind verlorene Zeichen: Die Karte nimmt RTS erst zurück, wenn ihr Empfangspuffer fast voll ist, und verträgt danach nur wenige weitere Zeichen. Viele USB-RS-232-Adapter senden aus ihrem Puffer deutlich mehr nach. DeckelLink sendet Maschinenparameter deshalb **immer mit RTS/CTS** (Entscheidung des Benutzers vom 13.12.2026) und ab alpha.18 außerdem schrittweise: CTS wird vor jedem Block zu 4 Bytes geprüft, und DeckelLink sendet nie schneller als die Leitung. Das Kabel muss RTS und CTS durchverbinden; sonst bricht DeckelLink mit „Sendefreigabe (CTS) nicht erteilt“ ab. Außerdem müssen Baudrate und Parität zu KONFIG I/O passen (KD7 Gerät 1: 4800 7E1); ein Profil mit 7N1 erzeugt an der Steuerung Paritätsfehler. Zum Testen eine von der Steuerung ausgegebene Datei verwenden.
- **„Zeitüberschreitung bei der Übertragung“ beim Parameterschreiben:** Die Statuszeile nennt, wie viele Bytes gesendet wurden. *0 Bytes:* Die Steuerung hat nie CTS gegeben – an der CNC eine alte Meldung (z. B. 8214) quittieren, KD7 „Einlesen“ und „Start“ drücken, dann erst schreiben. Bleibt es bei 0 Bytes, führt das Kabel RTS der Steuerung nicht auf CTS am PC: Seite *Diagnose*, Port öffnen und CTS beobachten, während an der CNC Einlesen/Start gedrückt wird. *Mitten in der Datei:* Die Steuerung hat den Empfang mit einer Meldung beendet; die genannte Gruppe/Zeile und die Meldung an der CNC zeigen die Ursache. Danach immer neu auslesen und vergleichen.
- Bei **TCP-Rohdaten** sieht DeckelLink CTS nicht: Der Hardware-Handshake muss dann im Adapter eingestellt sein.
- „Keine Parameter empfangen": Parameterausgabe an der CNC nicht gestartet oder Wartezeit (`parameters.first_byte_timeout_ms`) zu kurz.
- Kontrolle meldet „ABWEICHUNG": Steuerung hat die Datei nicht oder nur teilweise übernommen – Parameter an der CNC prüfen, Maschine nicht verfahren.

## Loopback-Test schlägt fehl
- TX und RX nicht gebrückt; falscher COM-Port; Port belegt.
- Bei RTS/CTS-Profil zusätzlich RTS–CTS brücken.
- TTL-Adapter statt RS-232 (kein echter Pegel).
- „Teilweise bestanden": Wackelkontakt, Störung, ungeeigneter Adapter.

## Prüfung meldet Fehler
- „Zeichen … nicht darstellbar": Umlaute/Sonderzeichen entfernen (Datei im Editor ändern – DeckelLink verändert keine Originale).
- „Unzulässige Steuerzeichen": Datei aus einem Editor speichern, der reinen Text erzeugt.
- „Tabulatoren … abgelehnt": Profiloption *Tabulatoren* auf „durch Leerzeichen ersetzen".

## Profil ungültig
Die fehlerhaften Felder werden unter *Einstellungen* angezeigt; DeckelLink verwendet dann ein sicheres Standardprofil. Profildateien liegen im Ordner `profiles/` des Datenverzeichnisses.

## „DeckelLink läuft bereits"
Es darf nur eine Instanz pro Datenordner laufen. Das vorhandene Fenster verwenden (ggf. in der Taskleiste). Nach einem Absturz wird die verwaiste Sperre beim nächsten Start automatisch entfernt.

## Unerwarteter Fehler
Die Meldung enthält technische Details. Bitte *Diagnose → Diagnosepaket exportieren* und den Fehler melden. Prüfen Sie nach einem Fehler während einer Übertragung den Zustand an der CNC.

## Anwendung startet nicht (portable Version)
- ZIP vollständig entpacken (nicht aus dem ZIP heraus starten).
- `DeckelLink.exe --smoke-test --smoke-report bericht.json` ausführen und Bericht prüfen.
- Logs: `%LOCALAPPDATA%\DeckelLink\Logs\deckellink.log`.

## Diagnosepaket
*Diagnose → Diagnosepaket exportieren*: Logs, anonymisierte Einstellungen, Profil, Systeminfo, letztes Ergebnis. Pfade werden standardmäßig maskiert, NC-Dateien und Rohdaten nur auf ausdrücklichen Wunsch.
