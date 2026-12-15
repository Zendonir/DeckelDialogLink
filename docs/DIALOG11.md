# DECKEL FP2A / DIALOG 11 – bekannte und angenommene Eigenschaften

> **Status:** Bis auf die unten aufgeführten Beobachtungen vom 2026-12-03 wurde keine Kommunikationseigenschaft an einer realen DIALOG 11 geprüft. Maßgeblich sind die Maschinenunterlagen und die Einstellungen an Ihrer Steuerung.

## Beobachtungen an einer realen FP2A (2026-12-03)

An einer FP2A (Maschine 2819-1110, Softwarestand 4.274) wurden folgende Punkte abgelesen bzw. beim ersten Auslesen beobachtet. Die mitgelieferten Profile bleiben trotzdem `unverified`, bis Senden, Einlesen und Nachladebetrieb geprüft sind.

**Softwarestand geändert (Angabe des Benutzers, 05.12.2026):** Die Maschine läuft inzwischen mit **7.07**. Beobachtungen vor dem Wechsel gelten für 4.274. Parametersicherungen aus 4.274 passen nicht zum neuen Stand; die Schreibsperre lehnt sie deshalb ab (gewollt). Für das Schreiben von Parametern zuerst eine neue Sicherung mit 7.07 auslesen.

**Parameternamen:** DeckelLink kennt 938 Parameternamen aus den MP-Deskriptoren der Firmware 7.07 (statische Analyse der EPROMs durch den Benutzer). Sie sind fest eingebaut und werden nur angezeigt. Die Zuordnung ist nicht an der Maschine geprüft (Prüfliste Nr. 56).

**Maschinenparameter mit 7.07 (Emulator-Analyse des Benutzers, Repository „Deckel-Dialog-11-Reverse-Engineering“, Stage 120–145):** Die Firmware liest die Parametereingabe über die NSI (DUART1 Kanal A) zeilenweise. Sie wertet `%` (Gruppe), `M` (Parameter) und `?` (Gruppenende, danach Speichern) aus und beendet die Eingabe bei EOT (0x04). Bei vollem Puffer schaltet die NSI RTS ab; ohne Beachtung gehen Zeichen verloren (`M0110` statt `M01110`). Deshalb verwendet DeckelLink für Maschinenparameter immer RTS/CTS, unabhängig vom gewählten Profil (Entscheidung des Benutzers vom 13.12.2026, nachdem die FP2A beim Schreiben ohne Handshake „8214: Programmformat falsch“ gemeldet hatte). Die Prüfsumme je Gruppe ist die ASCII-Summe von Kopf- und Parameterzeilen ohne Leerzeichen und Zeilenenden. Sie stimmt bei allen 23 Gruppen der 7.07-Sicherung der FP2A mit der Berechnung von DeckelLink überein. Im Emulator wurde der komplette Satz (11 939 Bytes und EOT) mit Ergebnis 0 angenommen. An der realen Maschine ist das Schreiben noch nicht geprüft (Prüfliste Nr. 58).

**Werkzeugseite mit 7.07:** Neu ist das Feld „Verrundungsradius RV“ neben Versatz X/Y/Z (Foto des Benutzers, 05.12.2026). DeckelLink erhält ein `RV` der Steuerung beim Zurückschreiben von `%TT` unverändert. Die Schreibweise in der Datei ist noch nicht geprüft (Prüfliste Nr. 57).

**Wählbare Baudraten (aus dem 7.07-ROM, Wertliste der Datei `MC:IOKONF`, Reverse-Engineering-Repository):** 75, 110, 134, 150, 300, 600, 1200, 1800, 2000, 2400, 4800, 9600, 19200. Datenbits 5–8, Stoppbits 1/1,5/2, Parität keine/gerade/ungerade, Protokoll „--“ oder LSV2. 19200 geht ohne Firmware-Änderung. DeckelLink bietet davon 300, 600, 1200, 2400, 4800, 9600 und 19200 an (Entscheidung des Benutzers vom 15.12.2026), im Profil-Editor und als eigene Baudrate für Maschinenparameter.

**Maschinenparameter über KD7 „MP Transfer“ (Fotos und Beschreibung des Benutzers vom 13.12.2026):** Schlüsselschalter auf KD, KD7 „MP Transfer“ (Kanal 1, Gerät 1), Gruppen wählen. Auslesen: erst in DeckelLink PARAMETER AUSLESEN, dann an der CNC „Auslesen“ und „Start“. Einlesen: an der CNC „Einlesen“ und „Start“, dann in DeckelLink PARAMETER SCHREIBEN. Die Werte laufen über den Bildschirm; am Ende verschwindet die gelbe Markierung. Danach die Steuerung neu starten und zur Kontrolle erneut auslesen. KD76 „Konfig I/O“ zeigte: Gerät 1 und 2 RS232 4800 7E1, 3 1200 7E1, 4 2400 8N1, 5 4800 7E1, 6 DNC 9600 7E1 LSV2, 7 CASS 300 7E1. Das Werkzeug des Benutzers hat diesen Weg im Emulator Ende zu Ende geprüft (Senden in 64-Byte-Blöcken nur bei CTS, Zeilen mit CR LF, ein EOT am Ende).

**KONFIG I/O (abgelesen):**

| Gerät | Bezeichnung | Baud | Daten | Stopp | Parität | Protokoll |
|---|---|---|---|---|---|---|
| 5 | RS232 | 4800 | 7 | 1 | gerade (EVEN) | keines |
| 6 | DNC | 9600 | 7 | 1 | gerade (EVEN) | LSV2 |
| 7 | CASS | 300 | – | – | – | – |

Das Profil `dialog11_lsv2_7e1` ist deshalb auf 9600 Baud gestellt (Gerät 6). Für Gerät 5 passt `dialog11_7e1_none` (4800 7E1). Mit dem Profil `dialog11_7n1_rtscts` waren die empfangenen Daten zwar lesbar, die Steuerung arbeitet laut KONFIG I/O aber mit gerader Parität – zum Senden das 7E1-Profil verwenden.

**Bedienung an der Steuerung (DATEN-TRANSFER → Auslesen):**

- In der Zeile BEFEHLE ist `%` vorgegeben. `%10` gibt Programm 10 aus.
- `%` allein ergibt die Meldung **5208 Syntaxfehler**.
- `%` löschen und `!!` eingeben gibt **alle** Dateien aus (Programme, Werkzeugdatei, …).

**Dateiaufbau einer Ausgabe (beobachtet):**

- Jede Datei beginnt mit einer Zeile `%Name`, dann folgt der Inhalt, dann eine Zeile `?` und eine Zeile mit der Prüfsumme (4 Hex-Ziffern).
- Ein Programm besteht aus zwei Dateien: Kopf `%10   ( -D11-000028- - - )` und Inhalt `%10*%   ( -D11-000028- - - )` mit den NC-Sätzen.
- Werkzeugdatei: `%TT`, je Werkzeug eine Zeile wie `TT1 I/M:M R4 L160 S0 (3D Taster)`.
- Maschinenparameter: Gruppen `%MPGnn (Name)`, 23 Gruppen.
- Die gesamte Ausgabe endet mit `EOT`. Programme enthalten nicht zwingend `M30`; `EOT` gilt deshalb beim Empfang als vollständiges Ende.
- **Prüfsumme:** 16-Bit-Summe aller Zeichen vom `%` der Kennung bis vor die Zeile `?`, **ohne CR, LF und Leerzeichen**, als 4 Hex-Ziffern. Nachgerechnet an allen 26 Dateien der Ausgaben vom 03.12.2026 (Programm-Vorspann, Programm, Werkzeugdatei, 23 Maschinendaten-Gruppen) – alle stimmen. DeckelLink ergänzt `?` und Prüfsumme beim Erzeugen einer Werkzeugdatei. Ob die Steuerung eine so erzeugte Datei annimmt, ist noch nicht geprüft.
- **Prüfsummen beim Senden (ab 0.10.0-alpha.14):** Die Prüfsumme muss nicht in der Datei stehen. DeckelLink schließt beim Senden über DNC lokal und DNC extern jeden Teil (`%9999`, `%9999*%` …) auf einer Kopie mit `?` und der richtig berechneten Prüfsumme ab. Fehlende Zeilen werden ergänzt, falsche wie `0000` ersetzt. Passt eine vorhandene Prüfsumme (nicht `0000`) nicht zum Inhalt, zeigt die Bestätigung einen Hinweis: Die Datei wurde nach dem Auslesen geändert oder ist beschädigt. Die Originaldatei bleibt unverändert. Einen Kopf mit `+%` statt `*%` ändert DeckelLink nicht, weil unklar ist, was `+%` bedeutet (Prüfliste Nr. 54).

**LSV2 über Gerät 6 (Debug-Mitschnitt 12:43):**

```
CNC → PC  ENQ
PC → CNC  DLE 0
CNC → PC  DLE STX "RDPP  %10" DLE ETX 31
PC → CNC  DLE 1
CNC → PC  EOT
```

- Rahmung **transparent** (`DLE STX … DLE ETX`) und **BCC = XOR über den Text und ETX** sind damit bestätigt (`0x31`).
- Jedes Telegramm ist ein eigener Austausch `ENQ` … `EOT`; die Steuerung beginnt im DNC-Betrieb (auch bei „Auslesen“ über Gerät 6) mit einem DNC-Telegramm `RDPP` + Kennung, so wie im Steuerungshandbuch 3 beschrieben.
- Ohne Antwort wiederholt die Steuerung `ENQ` alle ca. **3,1 s**, nach 4 Versuchen folgt `EOT` und die Meldung **8103 LSV2-Fehler** (passt zu T_A = 3 s und 3 Wiederholungen aus HB3). Auf `DLE 1` folgt `EOT`; danach wartet die Steuerung auf die DNC-Antwort `PTPP` des Rechners und meldet ohne sie ebenfalls 8103.
- **DNC extern:** Die Steuerung sendet nichts von sich aus, sie wartet auf den Rechner (Mitschnitt 12:49 leer).

**DNC-Protokoll laut Steuerungshandbuch 3** (Zusammenfassung aus PR #1): Auslesen, DNC lokal: Steuerung `RDPP`+Kennung → PC `PTPP`+Kennung → Steuerung `M_RT` → PC `T_NB` → Steuerung `R_PP`+Daten … `T_FD`. Einlesen, DNC lokal: Steuerung `TDPP`+Kennung → PC `PRPP`+Kennung (nicht bereit: `TDPPF`) → Steuerung `M_RR` → PC `R_PP`+Daten → Steuerung `T_NB` … → PC `T_FD`. Unbekannte Funktionen werden mit angehängtem `F` zurückgesendet; Abbruch mit `T_BD`. DeckelLink setzt seit 0.10.0-alpha.4 den Ablauf **Auslesen, DNC lokal** als Debug-Test um. **Beobachtet 13:17 (0.10.0-alpha.4):** Die Steuerung hat `PTPP  %10` (Kennung aus `RDPP` unverändert wiederholt) angenommen und mit dem Telegramm `M RT` geantwortet. Der Unterstrich in den Kennungen des Handbuchs steht also für ein **Leerzeichen** (`M_RT` = `M RT`, `T_NB` = `T NB`, `R_PP` = `R PP`, `T_FD` = `T FD`). Ab 0.10.0-alpha.5 sendet DeckelLink die Kennungen mit Leerzeichen. Noch zu prüfen: `T NB` trägt keinen weiteren Text, `R PP` enthält den Dateitext unverändert.

**Genaue Abläufe laut Steuerungshandbuch 3, Abschnitt 2 (vom Benutzer bereitgestellt):** Zeichenerklärung: `_` = ein Leerzeichen, `__` = zwei Leerzeichen, `##` = Kennung, `....` = Daten, `fn` = Fehlernummer.
- **Auslesen, DNC lokal (2-5):** Steuerung `RDPP__##` → PC `PTPP##` (nicht bereit: `RDPPF_`) → Steuerung `M_RT__` (nicht bereit: `PTPPF_fn`) → PC `T_NB` (nicht bereit/Speicher voll: `T_BD`) → Steuerung `R_PP....` (Anfang/unvollständig; danach wieder PC `T_NB`) | `T_FD` (vollständig) | `T_BD fn` (Handabbruch oder Fehler) | `T_WA fn` (Unterbrechung durch die Steuerung; der PC wartet). Bei „!!“ wird jedes Programm als eigener Auftrag mit vollständigem Protokoll ausgegeben.
- **Einlesen, DNC lokal (2-4):** Steuerung `TDPP__##` → PC `PRPP##` (nicht bereit: `TDPPF_`) → Steuerung `M_RR__` (nicht bereit: `PRPPF_fn`) → PC `R_PP....` | `T_FD` | `T_BD` → Steuerung `T_NB` | `T_BD fn` | `T_WA`. „%“, „%!“, „%%!“ und „!!“ sind nicht zulässig.
- **Nachladen (2-6):** wie Einlesen; bei vollem Speicher sendet die Steuerung `T_WA`, bei wieder freiem Speicher `T_NB`.
- **Unbekannte Funktion (Abschnitt 1):** die ersten 4 Zeichen werden mit angehängtem `F` als Telegramm zurückgesendet.
- **LSV2 (Kapitel 3):** höchstens 126 Zeichen je Telegramm, 3 Wiederholungen; T_A 3 s, T_B 3 s, T_R 24 s, T_GZ 30 s.

DeckelLink 0.10.0-alpha.6 setzt **Auslesen** danach um (Debug-Test): `T WA` → warten, mehrere Programme bei „!!“ (je Programm eine Datei), Einlesen-Anforderung → `TDPPF ` (nicht bereit), unbekannte Funktion → erste 4 Zeichen + `F`. Annahme: Nach `T FD` wartet DeckelLink 30 s (T_GZ) auf eine weitere Anforderung. Ab 0.10.0-alpha.7 laufen Senden (Einlesen), Nachladen, Empfangen (Auslesen) und Maschinenparameter mit einem LSV2-Profil im normalen Betrieb nach diesen Abläufen. Datenblöcke beim Einlesen: höchstens 126 Zeichen Telegrammtext (`R PP` + 122 Datenzeichen), möglichst nach einem Zeilenende getrennt. Annahmen, an der FP2A noch zu prüfen: nach `T FD` des PCs folgt keine weitere Antwort der CNC; der Dateitext wird unverändert (mit `%`-Kopf, `?` und Prüfsumme) übertragen; Wartezeit nach `T WA` beim Einlesen 120 s, beim Nachladen laut Profil (`drip_feed_ack_timeout_ms`).

## Schnittstelle

Die DIALOG 11 besitzt eine serielle V.24/RS-232-Schnittstelle zur Programmübertragung. Steckerform, Pinbelegung und konkrete Parameter hängen von Ausstattung, Softwarestand und Maschinenparametern ab und sind hier **nicht** festgelegt (siehe [CABLE.md](CABLE.md)).

### Angaben aus dem DECKEL-Trainingshandbuch (Modul 14 „Daten-Transfer", 1989)

Die folgenden Punkte stammen aus den Schulungsunterlagen. Sie beschreiben die Bedienung an der Steuerung, nicht die Einstellungen einer bestimmten Maschine:

- Die Schnittstelle lässt sich in der Unterbetriebsart **KONFIG I/O** für bis zu **7 Übertragungspartner** einstellen: Gerätenummer, Kanal, Bezeichnung, **Baudrate bis maximal 19200**, Datenbreite, Stoppbits, Parität, gegebenenfalls Übertragungsprotokoll und Partnerbezeichnung. Die Werte müssen im Partnergerät (also im DeckelLink-Profil) identisch eingestellt sein.
- Ein- und Auslesen erfolgt in der Hilfsbetriebsart **DATEN-TRANSFER** (Hauptbetriebsart 3). Im Eingabefeld werden das Gerät und Filter gewählt (welche zugehörigen Dateien nicht übertragen werden), in der BEFEHLE-Zeile die Programmnummer. Gestartet wird mit der **START**-Taste an der Steuerung.
- Übertragen werden Haupt- und Makroprogramme mit zugehörigen Dateien (Unterprogramme, Werkzeug- und Parameterdateien). Beim Einlesen wird das Programm unter der Nummer gespeichert, unter der es im Sendesystem archiviert war.
- **Werkzeugzeile (beobachtet 2026-12-04, Werkzeugseite der Steuerung verglichen):** `T2 I/M:M R2 L110.112 (FRAESER) FE20 FEU200 FZ300 FZU200 S3000 X1 Y2 Z3` in der Werkzeugtabelle eines Programms (`%10*T`), `TT1 I/M:M R4 L160 S0 (3D Taster)` in der globalen Tabelle `%TT`. Die Steuerung zeigt dafür an:

  | Wort | Anzeige an der Steuerung | Bedeutung (Angabe des Benutzers 04.12.2026) | Einheit |
  |---|---|---|---|
  | `T2` / `TT1` | Werkzeug | Werkzeugnummer | |
  | `I/M:M` | M/I | metrisch (M) oder Inch (I) | |
  | `( … )` | Kommentar | Werkzeugbeschreibung, höchstens 60 Zeichen | Text |
  | `R` | Radius | Werkzeugradius, nicht Durchmesser | mm |
  | `L` | Laenge | Werkzeuglängenkorrektur | mm |
  | `FE` | F-Ebene | Fräsvorschub in der Arbeitsebene | mm/min |
  | `FEU` | F-Ebene/U | Fräsvorschub pro Umdrehung | mm/U |
  | `FZ` | F-Zustellung | Zustellvorschub | mm/min |
  | `FZU` | F-Zustellung/U | Zustellvorschub pro Umdrehung | mm/U |
  | `S` | Drehzahl | Spindeldrehzahl | U/min |
  | `X` `Y` `Z` | Versatz | Werkzeugversatz | mm |

  In der globalen Tabelle `%TT` hat die Steuerung bei `TT1` nur `I/M`, `R`, `L` und `S` ausgegeben; vermutlich lässt sie Werte weg, die 0 sind. Seit 0.10.0-alpha.13 schreibt DeckelLink alle Werte in dieser Reihenfolge. `I/M`, `R`, `L` und `S` schreibt es immer, die übrigen nur, wenn sie nicht 0 sind oder die Zeile der Steuerung sie schon enthielt. Ob die Steuerung `FE` … `Z` in `%TT` annimmt, ist noch nicht geprüft. Das Zurücklesen nach dem Schreiben vergleicht alle Werte.
- **Beobachtet an der FP2A (2026-12-04):** Makroprogramme heißen `%%<n>` (z. B. `%%1   ( -D11-000050-____F_-10.10.27-MAKRO BOHREN)` im Inhaltsverzeichnis). Eine Programmdatei enthält Kopf `%10`, lokale Werkzeugtabelle `%10*T`, Parameter `%10*P`, Hauptteil `%10*%` und Unterprogramme `%10*1`, `%10*2` …; bei Makros entsprechend `%%1*%`, `%%1*1`. Jeder Teil endet mit `?` und seiner Prüfsumme. Mit Filter `%*` gibt DNC lokal Auslesen außerdem die globalen P-Parameter `%PP` aus (`PP1  = 22 [PARAM TEST]`).
- **Parallelbetrieb:** Die Steuerung kann im Hintergrund (Hauptbetriebsart 3) ein- oder auslesen, während sie in Hauptbetriebsart 2 ein Programm abarbeitet.
- **Nachladebetrieb:** Nachladefunktion aktivieren (F3), EINLESEN wählen (F1) und starten (F8), dann in Hauptbetriebsart 2 das Programm anwählen (F5) und mit Zyklus-Start abarbeiten. Abgearbeitete Teile werden im Speicher gelöscht und „ratenweise" nachgeladen. Das deckt sich mit dem Grundsatz von DeckelLink: Der Start erfolgt immer an der CNC.
- **DNC-Betrieb** (z. B. mit einem Programmierplatz): „DNC lokal" (Initiative beim Bediener an der Steuerung) und „DNC extern" (Initiative beim Rechner, Zugriff auf den Programmspeicher). Seit 0.10.0-alpha.9 bietet DeckelLink DNC extern mit den vier Aufträgen des Handbuchs an (Inhaltsverzeichnis, holen, senden, löschen mit Sicherung; siehe [SAFETY.md](SAFETY.md)). **Beobachtet am 03.12.2026 (0.10.0-alpha.9):** Das Inhaltsverzeichnis (`PTCD`) funktioniert; es enthält eine Zeile je Programm, z. B. `%10   ( -D11-000028- - - )`. Holen mit `PTPP  %10` (Kennung wie bei DNC lokal) lehnt die Steuerung mit `PTPPF 101` ab; Sicherung, Umbenennen und Löschen haben deshalb nichts verändert. Seit 0.10.0-alpha.10 sucht DeckelLink die Schreibweise beim Holen selbst (`PTPP%10`, `PTPP  %10`, `PTPP%10   `, `PTPP10`; nur Lesen) und verwendet die angenommene für alle weiteren Aufträge der Sitzung. Unter „Details für die Fehlersuche“ lässt sie sich auch fest wählen. **Beobachtet mit 0.10.0-alpha.10:** `PTPP%10` (ohne Leerzeichen) wird angenommen. Folgt ein Auftrag aber unmittelbar auf den vorigen, beantwortet die Steuerung die vorige Anforderung noch einmal. Seit 0.10.0-alpha.11 wartet DeckelLink deshalb vor jeder Anforderung eine Pause (Standard 2 s) und beendet ungefragte Ausgaben mit `T BD`.

Das verwendete Übertragungsprotokoll (z. B. LSV2) und die konkreten Werte nennt das Handbuch nicht. Diese Punkte bleiben deshalb in der [Verifikations-Checkliste](VERIFICATION_CHECKLIST.md) offen.

## Widersprüchliche Angaben zu Datenformat und Handshake

Öffentlich verfügbare Angaben (Foren, Erfahrungsberichte, Konfigurationen von DNC-Programmen) widersprechen sich. Häufig genannt werden u. a.:

| Variante | Baud | Daten | Parität | Stopp | Handshake | DeckelLink-Profil |
|---|---|---|---|---|---|---|
| A | 4800 | 7 | keine | 1 | RTS/CTS (Hardware) | `dialog11_7n1_rtscts` |
| B | 4800 | 7 | gerade (Even) | 1 | keiner | `dialog11_7e1_none` |

DeckelLink behauptet **keine universell richtige Einstellung**. Beide Profile sind `unverified`. Sie sind Ausgangspunkte für die Inbetriebnahme; jede Abweichung (z. B. andere Baudrate, Odd-Parität, 2 Stoppbits, XON/XOFF) kann im Profil-Editor eingestellt werden.

Hinweis zur Fehlersuche: Eine falsche Parität zeigt sich typischerweise als vereinzelt oder durchgehend verfälschte Zeichen (DeckelLink meldet empfangene Bytes > 0x7F als möglichen Paritäts-/Datenbitfehler). Ein falscher Handshake zeigt sich als hängende Übertragung (CTS-Timeout) oder als Datenverlust bei längeren Programmen.

## Zeichensatz und Zeilenende

- Standard: 7-Bit-ASCII, Zeilenende CRLF (0x0D 0x0A).
- Umlaute und Steuerzeichen werden vor dem Senden als Fehler gemeldet.
- Ob die Steuerung Tabulatoren, Semikolonzeilen oder Kommentare in runden Klammern akzeptiert, ist **nicht verifiziert**; das Verhalten ist im Profil konfigurierbar.

## Programmende M30 / M2

`M30,M2` ist im Profil als **konfigurierbares** Programmende hinterlegt (mehrere Alternativen durch Komma getrennt; `M2` erkennt auch `M02`). Dass die FP2A ein Programm nach `M2` oder `M30` beendet, geht aus dem PLC-Programm einer realen Maschine hervor. Es dient
- der Prüfung („Programmende fehlt", „Daten nach Programmende"),
- der Enderkennung beim Empfang.

DeckelLink ergänzt ein Programmende niemals automatisch. Ein Ergänzen (immer die erste Alternative, also `M30`) ist nur möglich, wenn das Profil es erlaubt **und** der Benutzer es für die einzelne Übertragung ausdrücklich bestätigt. Welche Zeichen die Steuerung nach `M30` erwartet oder sendet, ist ein offener Prüfpunkt.

## Übertragungsende EOT

Dateien, die die DIALOG 11 ausgibt, enden mit dem Zeichen `EOT` (0x04) und CRLF (beobachtet an einer FP2A). DeckelLink
- akzeptiert `EOT` am Dateiende (Hinweis statt Fehler) und sendet es standardmäßig mit (`transfer.send_eot_trailer`); ein `EOT` mitten in der Datei bleibt ein Fehler,
- beendet den Empfang bei `EOT` (`receive.end_on_eot`) und übernimmt ein direkt auf `M30`/`M2` folgendes `EOT` in die Rohdaten.

## Startsequenz / M82

In einigen Quellen wird `M82` im Zusammenhang mit der Datenübertragung der DIALOG 11 erwähnt. Dessen Bedeutung und Notwendigkeit ist **unbestätigt**. Die Startsequenz im Profil ist daher standardmäßig **leer**; `M82` wird nur gesendet, wenn es ausdrücklich als Startsequenz eingetragen wird – dann erscheint eine Warnung.

## LSV2-Protokoll und NC-Nachladebetrieb

Für den NC-Nachladebetrieb (Abarbeiten, während die Sätze übertragen werden) wird das LSV2-Protokoll gefordert. DeckelLink implementiert dafür das **öffentliche DIN-66019- / ISO-1745-Basisverfahren**, auf dem LSV2 über V.24 aufsetzt:

| Element | Umsetzung in DeckelLink | Status |
|---|---|---|
| Verbindungsaufbau | PC sendet `ENQ` (wiederholt alle 2 s), CNC antwortet `DLE 0` | Annahme |
| Telegramm | `DLE STX` Text `DLE ETX` BCC, DLE im Text verdoppelt (alternativ `STX … ETX`) | Annahme, umschaltbar |
| Prüfzeichen | XOR über Text + ETX (alternativ über alle Zeichen nach STX, oder kein BCC) | Annahme, umschaltbar |
| Quittungen | abwechselnd `DLE 1` / `DLE 0`, `NAK` = Wiederholung, `DLE ;` (WACK) = warten | Annahme |
| Fehlende Quittung | PC fragt mit `ENQ` nach, CNC wiederholt letzte Quittung (keine Doppeltelegramme) | Annahme |
| Ende | `EOT` (beide Richtungen), `DLE <` (RVI) = Unterbrechung | Annahme |
| Telegramminhalt | standardmäßig eine NC-Zeile inkl. CRLF je Telegramm | Annahme, konfigurierbar |
| Start-/Endtelegramme | standardmäßig keine | konfigurierbar |

**Nicht** nachgebildet sind die anwendungsspezifischen LSV2-Kommandos (Dateioperationen, Login usw.), da deren Verwendung durch die DIALOG 11 nicht dokumentiert vorliegt. Falls die Steuerung einen Programmkopf-Telegramm erwartet, kann er als Starttelegramm (z. B. `%{name}`) eingetragen werden.

**Nachladebetrieb:** Die CNC bestimmt das Tempo – DeckelLink sendet das nächste Telegramm erst nach der Quittung der Steuerung. Das Quittungs-Timeout im Nachladebetrieb ist daher lang (Standard 10 min, 0 = unbegrenzt). DeckelLink startet die Bearbeitung nicht; der Programmstart erfolgt ausschließlich an der CNC. Siehe [SAFETY.md](SAFETY.md).

Mitgeliefertes Profil: `dialog11_lsv2_7e1` – *DIALOG 11 – LSV2 4800 7E1 (Nachladebetrieb)*, **nicht verifiziert**.

## Programmnamen

Das Format von Programmnummern/-namen im Datenstrom ist nicht verifiziert. Empfangene Programme heißen daher standardmäßig `RECEIVED_JJJJMMTT_HHMMSS.nc`. Ein regulärer Ausdruck (`receive.program_name_pattern`) kann nach Verifikation im Profil hinterlegt werden.

## Noch zu verifizieren

Siehe die vollständige Liste in [VERIFICATION_CHECKLIST.md](VERIFICATION_CHECKLIST.md).

**Beobachtet 03.12.2026 mit 0.10.0-alpha.7 (Gerät 6, DNC lokal):** Auslesen `%10` vollständig: Anforderung `RDPP  %10`, Antwort `M RT  ` (mit zwei Leerzeichen), Datenblöcke `R PP` mit 80/39/62/1 Zeichen, Ende `T FD`. Die Daten enthalten den Dateitext unverändert, einschließlich des abschließenden EOT-Zeichens (0x04). Werkzeugtabelle: `RDPP  %TT`. Maschinenparameter: `RDPP  %MPG?`, Blöcke zu 120 Zeichen. Die Steuerung kann mehrere Telegramme in einer LSV2-Verbindung senden (letzter Datenblock und `T FD` zusammen); die Quittungen wechseln dann zwischen `DLE 1` und `DLE 0`. Bei „!!“ beginnt nach `T FD` sofort die nächste Anforderung; ist die Schnittstelle dann geschlossen, meldet die Steuerung einen LSV2-Fehler.

**Beobachtet 03.12.2026 mit 0.10.0-alpha.8 (Einlesen, Gerät 6):** `TDPP  %99` → `PRPP  %99` → `M RR  ` → erster Block `R PP` (111 Zeichen, Datei mit Kopf `%10`) → Steuerung `T BD000`, Meldung 8215 „Syntaxfehler im eingelesenen Dateinamen“. Vermutung: Die Nummer im Dateikopf muss zur angeforderten Nummer passen. Ab 0.10.0-alpha.9 ändert DeckelLink beim Senden alle Kopfzeilen (`%10`, `%10*T`, `%10*P`, `%10*%`) auf die angeforderte Nummer und berechnet die Prüfsumme jedes Teils neu (16-Bit-Summe der Zeichen ab `%` bis vor die `?`-Zeile ohne CR/LF/Leerzeichen, 4 Hex-Ziffern; an ausgegebenen Dateien bestätigt). Nur Programmnummern werden umnummeriert; die Originaldatei bleibt unverändert, eine Datei mit falscher Prüfsumme wird abgelehnt (`TDPPF `). Noch an der FP2A zu prüfen.
