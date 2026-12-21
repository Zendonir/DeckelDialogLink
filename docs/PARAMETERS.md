# Maschinenparameter auslesen und schreiben

> **Status:** Nicht an einer realen DIALOG 11 geprüft. Das Format der Parameterdateien, die Bedienung an der Steuerung und der Schutz der Parametereingabe (Schlüsselschalter/Schlüsselzahl) sind **nicht verifiziert**. Alle Tests liefen gegen den Simulator mit einer erkennbar künstlichen Parameterliste (Kennung `SIMULATION`/`SIMULATOR`). Der unten beschriebene Dateiaufbau wurde aus einer echten Parameterausgabe einer FP2A abgeleitet (ab 0.5.1); er ist keine Herstellerspezifikation.

## Grundsatz

DeckelLink behandelt Maschinenparameter ausschließlich als **Datendatei**:

| Vorgang | Wer löst aus? | Was DeckelLink tut |
|---|---|---|
| Auslesen | Bediener startet die **Parameterausgabe an der CNC** | empfängt die Daten (Klartext oder LSV2) und legt sie als Sicherung ab |
| Schreiben | Berechtigte Person **gibt die Parametereingabe an der CNC frei** | sendet eine Parameterdatei in diese Eingabe |

Es werden **keine Fernbefehle** an die Steuerung gesendet (insbesondere keine LSV2-Kommandos zum Lesen/Ändern einzelner Parameter): Deren Verwendung durch die DIALOG 11 ist nicht dokumentiert und würde eine Steuerungseigenschaft erfinden. DeckelLink kann eine Parametereingabe weder freischalten noch erzwingen.

## Auslesen (Sicherung)

1. *Maschinenparameter* → **Parameter auslesen (Sicherung)**.
2. An der CNC die Parameterausgabe starten.
3. Das Ende wird über das Übertragungsende **`EOT` (0x04)** erkannt, das die Steuerung am Dateiende sendet (`receive.end_on_eot`); ersatzweise über **Inaktivität** (Standard 5 s). Ein Programmende (`M30`/`M2`) wird bei Parametern nicht erwartet.
4. Ablage: `<Datenordner>/parameters/PARAM_JJJJMMTT_HHMMSS.par` plus Rohdaten (`parameters/raw/`) und Metadaten (JSON mit SHA-256, Profil, Port, Zeit). Dateien werden nie überschrieben.

Die Daten werden **unverändert** übernommen – nur Nullbytes werden entfernt und Zeilenenden vereinheitlicht. Leerzeichen, Leerzeilen, Tabulatoren, Semikolon- und Kommentarzeilen bleiben erhalten.

## Dateiaufbau (beobachtet, nicht spezifiziert)

```
%MPG00 (KOPF)          Gruppenkopf: %MPGnn (Maschinenparameter) oder %MDGnn
M65000 DIALOG 11       Parameterzeile: M + 5 Ziffern, Leerzeichen, Wert (Wert darf leer sein)
M65002 NRP     4.274   Softwarestände (MPG: M65002–M65030, MDG: M00002–M00030)
M65033 FP 2A           Maschinentyp, M65034 Maschinennummer, M65035 Datum
?                      Gruppenende
5FC0                   Prüfsumme der Gruppe (4 Hex-Ziffern, Verfahren unbekannt)
%MPG03 (SPINDEL)
…
<EOT><CR><LF>          Übertragungsende am Dateiende
```

DeckelLink prüft beim Laden einer Parameterdatei:

| Prüfung | Schwere |
|---|---|
| Zeilen außerhalb einer Gruppe, Zeilen nicht im Format `Mnnnnn Wert` | Fehler |
| Gruppe ohne `?`, Gruppe ohne Prüfsummenzeile | Fehler |
| `%MPG`- und `%MDG`-Gruppen gemischt | Fehler |
| Gruppe mehrfach vorhanden, Kopfgruppe 00 fehlt | Warnung |
| Kein `EOT` am Dateiende | Hinweis |

Mehrfach vorkommende Parameternummern innerhalb einer Gruppe sind zulässig (z. B. Kompensationstabellen). Das Erkennungsmuster der mitgelieferten Profile ist `(?m)^%M[DP]G00 \(KOPF\)` (Datei muss eine Kopfgruppe enthalten).

**Prüfsummen werden nicht berechnet.** Das Verfahren ließ sich aus den vorliegenden Daten nicht ermitteln; DeckelLink erfindet keines.

## Vergleichen

- **Mit aktueller Sicherung vergleichen**: zeilenweiser Vergleich (Zeilenenden werden ignoriert) mit Anzahl geänderter/hinzugefügter/entfernter Zeilen und Diff-Ansicht.

## Schreiben – Schutzmechanismen

> **Baudrate (Entscheidung des Benutzers vom 15.12.2026):** Unter *Einstellungen → Profil Maschinenparameter* lässt sich die Baudrate für Parameter wählen: 300, 600, 1200, 2400, 4800, 9600 oder 19200 (oder „wie Profil“). Sie muss zu KD76 „Konfig I/O“ an der Steuerung passen (KD7 MP Transfer: Kanal 1, Gerät 1). Der Handshake ist fest RTS/CTS und lässt sich nicht ändern.

> **DTR und schrittweises Senden:** Für Parameter setzt DeckelLink DTR immer an, wie NC-Link und das KD7-Werkzeug des Benutzers (seit alpha.17). Ob die Steuerung CTS nur bei DTR freigibt, ist nicht geprüft (Prüfliste Nr. 62). Seit alpha.18 prüft DeckelLink CTS vor jedem Block zu 4 Bytes und sendet nie schneller als die Leitung. Grund: Die Schnittstellenkarte nimmt RTS erst bei 1000 von 1024 Zeichen im Empfangspuffer zurück. Im Emulator mit der Originalfirmware liefen bis zu 8 nachgeschobene Zeichen durch, ab 16 brach das Einlesen ab. USB-Adapter, die bei CTS nicht sofort anhalten, verursachen so 8214 (Prüfliste Nr. 63).

> **Handshake (Entscheidung des Benutzers vom 13.12.2026):** Maschinenparameter werden **immer mit RTS/CTS** gelesen und geschrieben, in Rust und Python, unabhängig vom gewählten Profil (Baudrate, Datenformat und Anschluss kommen weiter aus dem Profil; XON/XOFF wird abgeschaltet). Grund: Die Steuerung legt die Parameter in Paketen ab und schaltet währenddessen RTS ab. Ohne Handshake gehen Zeichen verloren, die Steuerung meldet „8214: Programmformat falsch" (beobachtet an der FP2A am 13.12.2026 mit dem Profil „4800 7E1 ohne Handshake"). Das Kabel muss RTS/CTS durchverbinden. Bei TCP-Rohdaten muss der Adapter den Handshake übernehmen.

> **Rust-Version (ab 0.10.0-alpha.15, Entscheidung des Benutzers vom 08.12.2026 „ein Fenster“):** Es gibt keine Profilfreigabe, keine Freischaltung pro Sitzung und keinen getippten Satz mehr. F3 öffnet **ein** Fenster mit dem Vergleich zur Sicherung (geänderte Zeilen mit Parameternamen), ein Klick auf PARAMETER SCHREIBEN sendet. Als Sicherung zählt die in dieser Sitzung ausgelesene oder die neueste vollständige gespeicherte Sicherung derselben Maschine, gleich wie alt. Prüfsummen und das Übertragungsende EOT ergänzt DeckelLink auf einer Kopie selbst (die Formel stimmt mit allen 23 Gruppen der 7.07-Sicherung überein); dadurch lassen sich Werte auch von Hand ändern – direkt in der Parameterliste mit „Ändern“ (die geänderte Fassung wird als neue Datei unter `parameters/bearbeitet` gespeichert). Die Kontrolle durch erneutes Auslesen bleibt.
>
> **Ohne Sicherung und mit externen Dateien (Entscheidung des Benutzers vom 08.12.2026):** Es muss vorher nichts ausgelesen sein. Jede Datei kann gewählt werden (auch per Ziehen auf die Seite), die Dateiart ist egal (`.par`, `.TAP`, `.txt` …). DeckelLink prüft nur grob den Inhalt: mindestens ein Gruppenkopf `%…` und eine Parameterzeile `M` + 5 Ziffern, 7-Bit-Text ohne Steuerzeichen. Abweichende Einzelzeilen, fehlende Kopfgruppe oder ein anderes Erkennungsmuster sind nur Hinweise. Ohne Sicherung zeigt das Fenster „kein Vergleich, kein Rückweg“; gibt es eine Sicherung derselben Maschine, erscheinen Vergleich und Abweichungen bei Softwarestand oder Maschinennummer als Hinweis. Kommandozeile: `param-write DATEI --port COM3 --ohne-sicherung`.
>
> Die folgende Liste beschreibt die eingefrorene Python-Version.

Die Schaltfläche **Parameter an Maschine schreiben …** (Python-Version) wird nur aktiv, wenn **alle** Bedingungen erfüllt sind:

1. Das Profil erlaubt das Schreiben (`parameters.allow_write`, Reiter *Maschinenparameter* im Profil-Editor). **Standard: aus** – auch in allen mitgelieferten Profilen. Das Ändern erzeugt eine Profilkopie.
2. Die Schreibfunktion ist **für diese Sitzung freigeschaltet** (Checkbox + Warnhinweis). Die Freischaltung wird nicht gespeichert und endet beim Beenden.
3. Es gibt eine **aktuelle Sicherung**: in dieser Sitzung mit demselben Profil und Anschluss ausgelesen, vollständig, höchstens `parameters.max_backup_age_min` (Standard 60) Minuten alt.
4. Eine Parameterdatei ist gewählt (aus dem Archiv oder extern), sie hat **keine Prüffehler** (7-Bit-ASCII, keine Steuerzeichen, optional Erkennungsmuster `parameters.identification_pattern`).
5. Die Datei **unterscheidet sich** von der aktuellen Sicherung (sonst gibt es nichts zu schreiben).
6. **Gleiche Maschine und Software:** Dateiformat (MPG/MDG), alle Softwarestände der Kopfgruppe und die Maschinennummer stimmen mit der aktuellen Sicherung überein. Dateien ohne Kopfgruppe werden nicht geschrieben.
7. **Keine geänderte Gruppe mit alter Prüfsumme:** Wurde der Inhalt einer Gruppe gegenüber der Sicherung geändert, ihre Prüfsumme aber nicht, ist das Schreiben gesperrt – die Steuerung würde die Gruppe verwerfen. Praktisch bedeutet das: Schreiben Sie nur Dateien, die von der Steuerung selbst ausgegeben wurden (z. B. eine ältere Sicherung zurückspielen). Werte von Hand zu ändern ist nur sinnvoll, wenn die passende Prüfsumme bekannt ist.
8. COM-Port gewählt bzw. Simulator aktiv, kein anderer Vorgang läuft.

Danach folgt ein Bestätigungsdialog mit Diff, Warnhinweis, Pflicht-Checkbox („Parametereingabe an der CNC durch eine berechtigte Person freigegeben …") und der **getippten Bestätigung `PARAMETER SCHREIBEN`**.

Geschrieben wird immer als Speicherübertragung (nie im Nachladebetrieb), byteweise wie gelesen einschließlich des abschließenden `EOT` (bei LSV2 ersetzt das Protokoll-`EOT` das Datei-`EOT`). Jeder Schreibvorgang wird mit Dateiname, SHA-256, Sicherung und Anzahl der Änderungen im Log protokolliert (ohne Parameterinhalte).

## Was DeckelLink vor dem Schreiben an der Kopie macht (Rust)

Wie das im Emulator geprüfte Übertragungswerkzeug des Benutzers (Reverse-Engineering-Repository, `d11.mp_receive.prepare_send`):

- Alles vor dem ersten `%` und alles nach dem ersten EOT wird weggelassen, NUL-Zeichen und Leerzeilen ebenfalls. Jede Zeile endet mit CR LF, am Ende steht genau ein EOT. Das Bestätigungsfenster nennt, was entfernt wurde.
- Fehlende oder falsche Prüfsummen werden ergänzt bzw. korrigiert, **außer** in einer Gruppe, deren Prüfsumme nicht stimmt **und** die Zeilen enthält, die keine Parameterzeilen sind (z. B. `105204 0` statt `M05204 0`). Das ist das Bild verlorener oder verfälschter Zeichen bei der Übertragung. Eine solche Datei wird nicht geschrieben („Datei vermutlich bei der Übertragung beschädigt“); bitte erneut auslesen. Eine neue Prüfsumme würde den Schaden verdecken und verfälschte Werte in die Steuerung bringen.

## Nach dem Schreiben – Kontrolle

Wenn die gelbe Markierung in KD7 weg ist: Steuerung neu starten, dann erneut auslesen (KD7 Auslesen, Start). DeckelLink vergleicht automatisch mit der geschriebenen Datei.

Nach dem Senden ist die bisherige Sicherung ungültig. Lesen Sie die Parameter **erneut aus**: DeckelLink vergleicht automatisch die ausgelesenen mit den geschriebenen Daten und meldet „stimmen überein" oder „ABWEICHUNG" mit Diff. Die Maschine erst verfahren, wenn die Kontrolle passt und die Parameter nach Herstellervorgaben geprüft sind.

## Offene Prüfpunkte

Siehe [VERIFICATION_CHECKLIST.md](VERIFICATION_CHECKLIST.md), Punkte 34–40.
