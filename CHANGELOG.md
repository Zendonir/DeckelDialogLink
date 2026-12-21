# Changelog

Format nach [Keep a Changelog](https://keepachangelog.com/de/1.1.0/), Versionierung nach [SemVer](https://semver.org/lang/de/).

## [Unveröffentlicht]

### Behoben
- Maschinenparameter schreiben (KD7 „Einlesen“) brach an der Steuerung mit 8214 „Programmformat falsch“ ab. Ursache laut Firmware-Analyse 7.07: Die Schnittstellenkarte nimmt RTS erst zurück, wenn ihr Empfangspuffer fast voll ist, und verträgt danach nur wenige weitere Zeichen. DeckelLink hat bisher alle Daten auf einmal an Windows übergeben, und USB-Adapter senden nach dem Stoppsignal oft deutlich mehr nach. Jetzt prüft DeckelLink CTS vor jedem Block zu 4 Bytes selbst und sendet nie schneller als die Leitung (Rust und Python). Im Emulator mit der Originalfirmware lief das KD7-Einlesen mit bis zu 8 nachgeschobenen Zeichen fehlerfrei, mit 16 und mehr brach es ab; DeckelLink lässt jetzt höchstens 5 Zeichen unterwegs.
- Fehlerhilfe: 8214 ist die Sammelmeldung für „Einlesen abgebrochen“. Die Fehlerhilfe nennt jetzt die Meldungen, die die Schnittstellenkarte kurz davor zeigt (8101, 8105, 8106, 8209–8213).

## [Rust 0.10.0-alpha.17] – 2026-12-15

### Geändert – Vergleich mit NC-Link (OneCNC)
- **Parameter mit DTR an:** NC-Link (Windows-Programm, Einstellung laut Forenberichten 9600 7E1, RTS/CTS an, XON/XOFF und DTR/DSR aus) lässt wie jedes Windows-Programm DTR eingeschaltet, ebenso das KD7-Werkzeug des Benutzers. DeckelLink hatte DTR ausgeschaltet (Profilwert `initial_dtr: false`). Möglicherweise gibt die Steuerung CTS nur bei anliegendem DTR frei – das würde erklären, warum beim Schreiben mit RTS/CTS nichts ankam. Für Maschinenparameter ist DTR jetzt immer an (Rust und Python).
- **Parameter in 64-Byte-Blöcken** wie das KD7-Werkzeug des Benutzers, damit beim Abschalten von CTS wenig im Puffer steht.

### Neu
- **Baudrate für Maschinenparameter wählbar** (Entscheidung des Benutzers vom 15.12.2026): Einstellungen → Profil Maschinenparameter, Auswahl 300, 600, 1200, 2400, 4800, 9600, 19200 oder „wie Profil“. Der Handshake bleibt fest RTS/CTS und ist nicht änderbar. Der Profil-Editor bietet dieselben sieben Baudraten an.

### Behoben
- **Abgebrochenes Parameterschreiben sagt, wo es stehen blieb:** „0 von … Bytes – die Steuerung hat nie die Sendefreigabe (CTS) gegeben“ (CNC nicht in KD7 Einlesen/Start oder CTS-Leitung fehlt) oder Gruppe und Zeile, bei der die Steuerung angehalten hat. Das Protokoll vermerkt Bytes und Schnittstelleneinstellung. Beim Parameterschreiben wartet DeckelLink bis zu 60 s auf CTS (wie das KD7-Werkzeug des Benutzers), weil die Steuerung beim Speichern pausiert (Rust und Python).

## [Rust 0.10.0-alpha.16] – 2026-12-15

### Neu – Erkenntnisse aus dem Reverse-Engineering-Repository (Stand 15.12.2026)
- **Parameterdatei wird gesendet wie mit dem im Emulator geprüften Werkzeug des Benutzers:** Vor dem ersten `%` und nach dem EOT wird nichts mitgeschickt, NUL-Zeichen und Leerzeilen entfallen, jede Zeile endet mit CR LF, am Ende genau ein EOT (auf einer Kopie). Zeichen vor dem Gruppenkopf konnten die Steuerung ebenfalls zu „8214: Programmformat falsch“ bringen.
- **Beschädigte Parameterdateien werden nicht geschrieben:** Stimmt die Prüfsumme einer Gruppe nicht und enthält sie Zeilen, die keine Parameterzeilen sind (z. B. `105204 0`), sieht das nach Übertragungsfehlern aus. DeckelLink berechnet dafür keine neue Prüfsumme und sperrt das Schreiben mit der Bitte, neu auszulesen. Von Hand geänderte Werte werden wie bisher ergänzt.
- **Baudraten der Steuerung im Profil-Editor:** genau die Werte aus der KONFIG-I/O-Liste des 7.07-ROM (75 bis 19200, auch 1800 und 2000); 38400 kann die DIALOG 11 nicht und wird nicht mehr angeboten.
- **Bedienschritte für KD7 „MP Transfer“** auf der Parameterseite, im Bestätigungsfenster und in der Kommandozeile: Auslesen erst am PC, dann an der CNC Auslesen und Start; Schreiben erst an der CNC Einlesen und Start, dann am PC; danach Steuerung neu starten und zur Kontrolle auslesen.

### Behoben
- **Maschinenparameter immer mit Handshake RTS/CTS** (Entscheidung des Benutzers vom 13.12.2026): Beim Schreiben über das Profil „4800 7E1 ohne Handshake“ meldete die FP2A „8214: Programmformat falsch“. Die Steuerung schaltet RTS ab, während sie die Parameter speichert; ohne Handshake gingen Zeichen verloren. DeckelLink liest und schreibt Parameter jetzt immer mit RTS/CTS (und ohne XON/XOFF), Baudrate und Datenformat kommen weiter aus dem Profil. Das Protokoll vermerkt, wenn das gewählte Profil anders eingestellt ist. Gilt für Oberfläche, Kommandozeile und die Python-Version. Das Kabel muss RTS und CTS durchverbinden.
- Doku: `docs/DIALOG11.md` behauptete, das Parameterprofil verwende bereits RTS/CTS; das stimmte für 7E1 nicht.

## [Rust 0.10.0-alpha.15] – 2026-12-08

### Geändert – weniger Meldungen und Haken (Entscheidung des Benutzers vom 08.12.2026)
- **Maschinenparameter schreiben mit einem Fenster:** Keine Profilfreigabe, keine Freischaltung pro Sitzung, kein getippter Satz „PARAMETER SCHREIBEN“ mehr. F3 zeigt die geänderten Zeilen mit Parameternamen, ein Klick schreibt. Zum Vergleich dient die Sicherung dieser Sitzung oder die neueste gespeicherte Sicherung derselben Maschine, egal wie alt. Eine Sicherung ist freiwillig (siehe unten).
- **Prüfsummen und EOT in Parameterdateien ergänzt DeckelLink selbst** (auf einer Kopie). Damit lassen sich Werte von Hand ändern, ohne die Prüfsumme auszurechnen.
- **Programme senden:** Warnungen werden im Bestätigungsfenster angezeigt, müssen aber nicht mehr abgehakt werden. Beim Nachladebetrieb entfällt der Pflichthaken. Ein Klick auf STARTEN genügt.
- **CNC-Dateien:** Werkzeugtabelle schreiben und Umbenennen ohne Eintippen. Sicherung, Rücklesen und Rückschreiben bei Fehlern bleiben automatisch. Löschen verlangt weiter die getippte Nummer.
- **Automatischer Empfang:** Erfolgsmeldungen schließen sich nach 6 s von selbst. Probleme bleiben stehen, bis man sie schließt.
- **Parameter auch ohne Sicherung und aus externen Dateien schreiben:** Es muss vorher nichts ausgelesen sein. Jede Datei kann gewählt werden, auch per Ziehen auf die Seite, die Dateiart ist egal. DeckelLink prüft nur grob den Inhalt (Gruppenkopf `%…`, Parameterzeilen `M` + 5 Ziffern, 7-Bit-Text). Fehlende Kopfgruppe, abweichende Einzelzeilen, andere Maschinennummer oder anderer Softwarestand erscheinen nur als Hinweis im Bestätigungsfenster. Ohne Sicherung steht dort „kein Vergleich, kein Rückweg“.
- Kommandozeile: `param-write` braucht kein `--freischalten` mehr, vor dem Senden genügt `j`. Mit `--ohne-sicherung` wird vorher nichts ausgelesen.

### Neu
- **Parameterwert direkt ändern:** In der Parameterliste „Ändern“ anklicken, Wert eintippen, „Übernehmen“. DeckelLink speichert die geänderte Fassung als neue Datei unter `parameters/bearbeitet` (nichts wird überschrieben) und wählt sie zum Schreiben.
- **Hinweise aus der Firmware-Analyse (NPP 7.07) beim Senden:** Zahlen mit mehr als 7 Vor- oder 6 Nachkommastellen, Kleinbuchstaben, „;“, „@“ und Tabulatoren außerhalb von Klammern bzw. Anführungszeichen werden als Hinweis gemeldet. Laut Analyse nimmt die Steuerung das nicht an. Die Hinweise blockieren nichts.
- **Verrundungsradius `RV` (Software 7.07):** Seit dem Update zeigt die Werkzeugseite der Steuerung zusätzlich „Verrundungsradius RV“ (Foto vom 05.12.2026). DeckelLink zeigt `RV` in der Werkzeugzeile und in der Erklärung der Werte mit Namen. Beim Schreiben der Werkzeugtabelle bleibt ein `RV` der Steuerung unverändert erhalten. DeckelLink ändert den Wert nicht und hält ihn nicht für den Radius `R`. Wie die Steuerung `RV` in `%TT` schreibt, ist noch nicht geprüft (Prüfliste Nr. 57).

## [Rust 0.10.0-alpha.14] – 2026-12-05

### Neu
- **Parameternamen:** Die Seite „Maschinenparameter“ zeigt zu jeder Parameternummer den Namen (938 Namen, Software 7.07). Im Vergleich steht der Name hinter jeder geänderten Zeile. Neu ist die Liste „Parameter der Sicherung“ mit Suche nach Nummer oder Name. Die Namen stammen aus der Firmware-Analyse des Benutzers und sind fest eingebaut, ohne Abhängigkeit vom Emulator. Die Zuordnung ist an der Maschine noch nicht bestätigt (Prüfliste Nr. 56). Die Namen dienen nur der Anzeige, Daten und Schreibsperren bleiben unverändert.
- **Prüfsummen rechnet DeckelLink selbst:** Beim Senden (DNC lokal, Nachladebetrieb und DNC extern) schließt DeckelLink jeden Programmteil mit `?` und der Prüfsumme ab, so wie die Steuerung sie berechnet. In der eigenen Datei muss also keine Prüfsumme stehen, auch `?` am Ende darf fehlen. Falsche Werte wie `0000` werden ersetzt. Das passiert auf einer Kopie, die Originaldatei bleibt unverändert. Die Bestätigung zeigt, was ergänzt wird. Passte eine echte Prüfsumme nicht zum Inhalt, steht dort zusätzlich ein Hinweis (Datei geändert oder beschädigt). Die Berechnung stimmt mit allen Sicherungen der FP2A überein.
- **Anforderung der CNC direkt bestätigen:** Startet man an der CNC Einlesen oder Nachladebetrieb (`TDPP`), während DeckelLink empfangsbereit ist, antwortet DeckelLink nicht mehr sofort „nicht bereit“. Es hält die Anforderung kurz fest, lädt die passende Datei (die geladene, wenn sie dieselbe Nummer hat, sonst die neueste gespeicherte Fassung) und öffnet sofort das Fenster „Übertragung bestätigen“ mit einem Countdown von 20 s. Dort wählt man Einlesen oder Nachladebetrieb und bestätigt Warnungen direkt. Erst der Klick auf STARTEN sendet. ABBRUCH, Ablauf der Zeit oder keine passende Datei: Die CNC bekommt „nicht bereit“ (`TDPPF`), ein Fenster sagt warum. Ob die FP2A 20 s auf die Antwort wartet, ist noch zu prüfen (Prüfliste Nr. 53).
- **Fortschritt bei DNC extern:** Beim Senden zeigt die Seite „CNC-Dateien“ jetzt einen Fortschrittsbalken mit Bytes, Zeile, Laufzeit und geschätzter Restzeit. Beim Holen zeigt sie die empfangenen Bytes. Bisher stand dort nur „Läuft“.

### Beobachtet an der FP2A (0.10.0-alpha.13, Nachladetest %7998)
- Die Steuerung hat eine selbst erstellte Datei mit Kopf `%7998 (M-D11-000000- -04.12.26-NACHLADETEST)` angenommen und den Kommentar im Verzeichnis angezeigt.
- Beim Nachladen sank der freie Programmspeicher bis auf etwa 10 KB. Die Steuerung puffert also so viel, wie Platz ist.
- Bei G90 versteht die DIALOG 11 die Kreismittelpunkte I/J absolut, bezogen auf den Programmnullpunkt. Fehlermeldung bei inkrementell gemeinten Werten: „Radiusabweichung zu groß“. Der Grafik-Simulator von DeckelLink rechnet bereits so.
- `G40` im ersten Satz ohne vorherige Bahnkorrektur führte zu „Bahn-Anfang fehlt N1“.
- Zweiter Versuch mit %9999: DeckelLink liefert im Nachladebetrieb Daten (24,5 KB in 47 s, Pakete `R PP` mit bis zu 110 Zeichen). Ein Stopp an der Maschine kommt bei DeckelLink an.

### Auswertung der Protokolle vom 04.12.2026 (Probleme.zip)
- Beide Läufe mit `Dialog11_7998_Nachladetest_DNC_1MB_korrigiert.nc` haben funktioniert: 340 KB in 14 min bzw. 12 KB bis zum Abbruch, jeder Block mit `T NB` quittiert.
- Alle sechs Läufe mit den Dateien `…_V2.nc` endeten nach 2 bis 95 s mit `T BD000` von der Steuerung: Die CNC hat die Übertragung selbst beendet. Diese Dateien haben die Prüfsumme `0000` und `+%` statt `*%` im Kopf des NC-Teils. Die Steuerung selbst schreibt immer `*%` und echte Prüfsummen.
- `%9999` (866 Bytes, ebenfalls `+%` und `0000`) wurde über DNC extern vollständig gesendet, jeder Block quittiert, stand danach aber nicht im Inhaltsverzeichnis. Die Steuerung hat das Programm nach dem Ende verworfen.
- `%7998` ist nicht verschwunden, sondern wurde zweimal über „CNC-Dateien → Löschen“ gelöscht (10:49 und 11:09). Beide Sicherungen liegen in `backups/dnc_extern/`.

### Behoben
- **ABBRUCH im Nachladebetrieb reagierte erst nach 2 Minuten oder gar nicht:** Nach dem Abbruch wartete DeckelLink bis zu 120 s (Profilwert Verbindungs-Timeout) darauf, `T BD` an die Steuerung loszuwerden. Ein zweiter Klick half nicht. Am 04.12. kam `T BD` so erst nach 2 min an, beim dritten Lauf wurde das Programm vorher beendet. Jetzt versucht DeckelLink das höchstens 10 s lang. Klappt es nicht, steht im Protokoll, dass die Übertragung an der Steuerung beendet werden muss.
- **Spätes `T BD000` der Steuerung:** Kam die Abbruchmeldung der CNC erst an, als DeckelLink schon wieder empfangsbereit war, antwortete DeckelLink mit `T BDF` („unbekannte Funktion“). Meldungen mit `T` gehören zu einer Übertragung und werden jetzt nur protokolliert, nicht beantwortet.
- DNC extern: Das Protokoll nannte beim Ausprobieren der Schreibweise immer `%10` (z. B. „Schreibweise „PTPP%10“ abgelehnt“), auch wenn `%9999` angefordert war. Jetzt steht dort die echte Nummer.
- Während eine Übertragung läuft, stand darunter in Orange „GESPERRT: Ein anderer Vorgang läuft“. Das sah nach einem Fehler aus. Jetzt steht dort neutral, dass weitere Aufträge erst nach dem Ende oder nach ABBRUCH möglich sind.
- **Nachladebetrieb, Steuerung blieb in der Übertragung hängen:** Endete der Nachladebetrieb durch eine Zeitüberschreitung oder einen Protokollfehler, beendete DeckelLink die Übertragung bisher nur bei sich selbst. Die Steuerung wartete weiter auf Daten. Typischer Fall: Der Speicher ist voll (`T WA`), die Maschine arbeitet nicht ab, und nach 10 Minuten (Quittungs-Timeout Nachladebetrieb) gibt DeckelLink auf. Jetzt sendet DeckelLink wie beim Abbruch per Knopf `T BD` an die Steuerung. Die Meldung sagt dann auch, dass die CNC nach „Speicher voll“ nicht weitergemacht hat. Das gilt ebenso für Senden und für DNC extern.

## [Rust 0.10.0-alpha.13] – 2026-12-04

### Beobachtet an der FP2A (0.10.0-alpha.12)
- **DNC extern läuft mit 2 s Pause sauber:** Inhaltsverzeichnis, Alles sichern, Löschen (`R CL%20` → `M OK`), Senden, Kopieren (%10 → %40) und Umbenennen (%30 → %50) jeweils mit Kontrolle durch Zurücklesen. Die Steuerung blieb nicht hängen.
- **Makroprogramme** heißen `%%1` usw. und stehen im Inhaltsverzeichnis. Unterprogramme sind Teile der Programmdatei (`%10*1`, `%%1*1`). DNC lokal Auslesen mit `%*` liefert außerdem die P-Parameter `%PP`.
- **Maschinenparameter** über Gerät 5: 23 von 23 Gruppen mit richtiger Prüfsumme.
- **Werkzeugtabelle schreiben:** Die Steuerung überschreibt `%TT` nicht (`PRPPF 005`). Nach dem Löschen nahm sie die neue Tabelle an, zurückgelesen sah sie aber anders aus als gesendet.
- Startet man an der CNC Einlesen oder eine Parameterausgabe, ohne dass DeckelLink wartet, meldet die Steuerung `8103 LSV2-Fehler`.

### Neu (Rust)
- **Automatisch empfangen (Empfangsbereitschaft):** Solange nichts anderes läuft, wartet DeckelLink im Hintergrund an der Schnittstelle. Im Kopf steht dann „● empfangsbereit“. Abschaltbar unter Einstellungen.
  - **CNC gibt aus** (DNC lokal, Auslesen, auch mehrere Programme mit `!!` oder `%*`): Das Fenster „Empfang gestartet – Übertragung läuft“ zeigt die Bytes und hat einen Abbruch-Knopf. Danach kommt „Empfang abgeschlossen“ mit der Liste der Dateien, bei einem Abbruch die Meldung „Empfang abgebrochen“.
  - **CNC will einlesen:** DeckelLink sendet nie ohne Bestätigung und antwortet daher „nicht bereit“ (`TDPPF`). Ein Fenster meldet „CNC fordert %10 an“ und bietet an, die neueste gespeicherte Fassung auf der Seite „Senden PC → CNC“ zu laden. Danach senden, bestätigen und an der CNC Einlesen erneut starten.
  - **Parameterausgabe erkannt:** Kommen Daten mit anderen Schnittstelleneinstellungen an (Gerät 5, 4800 Baud), wartet DeckelLink, bis die Leitung ruhig ist. Danach ist es 3 Minuten mit dem Parameterprofil bereit, und ein Fenster bittet, die Ausgabe an der CNC neu zu starten. Start, Abschluss mit Prüfsummen („23 von 23 Gruppen in Ordnung“) und Abbruch werden gemeldet. Der erste Durchgang selbst ist nicht lesbar, weil Gerät 5 und 6 verschiedene Einstellungen haben.
  - Jeder andere Auftrag gibt die Schnittstelle vorher frei. Ist der Port belegt oder fehlt er, versucht es DeckelLink nach 30 s erneut und meldet das nur einmal im Protokoll.
- **Kommentare anzeigen:** Den Kommentar, den man an der Steuerung im Programmkopf einträgt, zeigt DeckelLink jetzt an. Beispiel: `%10   ( -D11-0000D8-__E___-12.12.27-Bohrplatte)` erscheint links als „%10  Bohrplatte  12.12.27“ statt „Programm 10“. Fährt man mit der Maus darüber, sieht man Kommentar, Datum, Größe und Kennzeichen. Rechts in den PC- und Netzwerk-Listen steht der Kommentar aus dem Dateikopf.
- **Werkzeugwerte erklärt:** Auf der Seite „Werkzeuge“ unter „Abgleich mit der Steuerung“ zeigt DeckelLink je Werkzeug Radius, Länge, Drehzahl, F-Ebene und F-Zustellung. Fährt man mit der Maus darüber, sieht man alle Werte mit den Bezeichnungen der Werkzeugseite der Steuerung (M/I, Kommentar, Radius, Länge, F-Ebene, F-Ebene/U, F-Zustellung, F-Zustellung/U, Drehzahl, Versatz X/Y/Z). Eine Erklärung der Kürzel steht direkt darüber. Die Einheiten stammen aus deiner Angabe: FE und FZ in mm/min, FEU und FZU in mm/U, S in U/min, R, L und Versatz in mm.
- **Alle Werkzeugwerte schreiben:** Die Werkzeugtabelle in DeckelLink hat jetzt alle Felder der Werkzeugseite: M/I, F-Ebene, F-Ebene/U, F-Zustellung, F-Zustellung/U, Drehzahl und Versatz X/Y/Z. „CNC → DeckelLink übernehmen“ übernimmt alle Werte. „In CNC schreiben“ schreibt alle Werte, zum Beispiel `TT2 I/M:M R2 L110.112 FE20 FEU200 FZ300 FZU200 S3000 X1 Y2 Z3 (FRAESER)`. Werte, die 0 sind, lässt DeckelLink weg, so wie die Steuerung es tut. Der Abgleich zeigt vorher jede Abweichung, auch bei Vorschub, Drehzahl und Versatz. Das Zurücklesen danach vergleicht alle Werte. Ob die Steuerung alle Felder in `%TT` annimmt, ist noch an der FP2A zu prüfen.
- **Netzwerkordner:** Unter Einstellungen lässt sich ein Netzwerkordner festlegen, z. B. `\\server\cnc` oder `N:\CNC`. DeckelLink arbeitet weiter lokal. Auf der Seite „CNC-Dateien“ gibt es rechts den Reiter „Netzwerk“, darüber werden Dateien kopiert:
  - in beide Richtungen: „→ Angekreuzte ins Netzwerk“, „→ Ganzen Ordner ins Netzwerk“ (als Unterordner, z. B. eine Komplettsicherung), „← Angekreuzte auf den PC“ und „← Alle auf den PC“;
  - es wird nie etwas überschrieben: Gleiche Dateien werden übersprungen, geänderte bekommen einen neuen Namen (`_001`);
  - Auflisten und Kopieren laufen im Hintergrund, ein nicht erreichbares Netzlaufwerk blockiert die Oberfläche nicht;
  - an die Steuerung wird nur von lokalen Dateien gesendet.
- **Makroprogramme bei DNC extern:** `%%1` wird im Inhaltsverzeichnis angezeigt und lässt sich holen, sichern („Alles sichern“), vergleichen und im Verlauf ansehen. Senden, Kopieren, Umbenennen und Löschen von Makros bleiben gesperrt, bis das an der FP2A geprüft ist.

### Korrigiert (Rust)
- **Empfangene Dateien:** `%%1` wird als `Makro_1_…` gespeichert (bisher fälschlich `Programm_1_…`), `%PP` als `P-Parameter_…`.
- **„Angekreuzte senden“:** Die Felder für die Programmnummer waren auf ein Zeichen zusammengedrückt. Sie sind jetzt breit, und ein eingetipptes `%60` wird als 60 verstanden.
- **Werkzeugtabelle schreiben:** Weicht die zurückgelesene Tabelle ab, speichert DeckelLink gesendete und zurückgelesene Tabelle unter `backups/dnc_extern/` (`Werkzeugtabelle_gesendet_…`, `Werkzeugtabelle_zurueckgelesen_…`). Verglichen wird Werkzeug für Werkzeug (Nummer, R, L, Name). Formatiert die Steuerung nur anders, gilt das Schreiben als geprüft. Sonst steht im Ergebnis genau, was abweicht, z. B. „T2 fehlt in der Steuerung“.

## [Rust 0.10.0-alpha.12] – 2026-12-03

### Neu (Rust), Seite „CNC-Dateien“
- **Mit PC vergleichen:** holt alle Programme und die Werkzeugtabelle (nur Lesen, als Sicherung unter `backups/CNC_Sicherung_<Zeit>/`) und vergleicht sie mit dem PC-Ordner rechts. Beide Listen zeigen danach farbig *gleich*, *abweichend*, *nur Steuerung* oder *nur PC*. Verglichen wird der Programmtext ohne die Leerzeilen und das Endezeichen, die die Steuerung um die Datei setzt.
- **Verlauf / Unterschiede** (Knopf „Verlauf“ oder Rechtsklick auf ein Programm, links oder rechts): listet alle gespeicherten Fassungen eines Programms aus dem PC-Ordner, den empfangenen Dateien, den Sicherungen vor Änderungen und den Komplettsicherungen, neueste zuerst. Gleiche Fassungen hintereinander erscheinen nur einmal. Zwei Fassungen wählen → Zeilenunterschiede (rot entfernt, grün neu). Es wird nur gelesen.
- **Mehrere Dateien senden:** Dateien rechts ankreuzen → „Angekreuzte senden“. Eine Bestätigung mit Liste und Programmnummer je Datei (aus dem Dateikopf, änderbar). Danach wird jede Datei geprüft, an die Nummer angepasst, gesendet und zur Kontrolle zurückgelesen. Vorhandene Nummern überschreibt die Steuerung nicht; das wird je Datei gemeldet. Die Originaldateien bleiben unverändert.

## [Rust 0.10.0-alpha.11] – 2026-12-03

### Beobachtet an der FP2A (0.10.0-alpha.10)
- **Holen funktioniert:** Die Steuerung nimmt `PTPP%10` und `PTPP%TT` an (Kennung ohne Leerzeichen); Inhaltsverzeichnis und Werkzeugtabelle werden sauber gelesen. `PRPP%20` wurde angenommen (`M RR`), %20 liegt jetzt in der Steuerung.
- **Aufträge direkt hintereinander gehen schief:** Folgt eine Anforderung unmittelbar auf das Ende der vorigen (Sicherung holen → senden, senden → zurücklesen, holen → löschen), beantwortet die Steuerung die vorige Anforderung noch einmal: `M RT` auf `R CL%10`, `PRPPF 005` auf `PTPP%20`. Einmal stand das Endezeichen 0x04 der vorigen Ausgabe vor dem nächsten Telegramm. Danach hing die Steuerung in einer Ausgabe, und die nächsten Inhaltsverzeichnisse bekamen Programmdaten. Die Sicherheitsregeln haben gegriffen: Nichts wurde gelöscht, %10 und die Werkzeugtabelle sind unverändert, Sicherungen liegen vor.

### Korrigiert (Rust)
- **Pause vor jedem Auftrag bei DNC extern** (Standard 2 s, unter „Details für die Fehlersuche“ einstellbar). Übrig gebliebene Telegramme werden verworfen.
- Beginnt die Steuerung eine Ausgabe, die nicht angefordert wurde (z. B. `M RT` auf ein Löschen), beendet DeckelLink sie sofort mit `T BD`, statt sie hängen zu lassen. Sendet sie trotzdem weiter, nimmt DeckelLink den Rest mit `T NB` ab und verwirft ihn, bis `T FD` kommt.
- **Knopf „Steuerung freigeben“** (CNC-Dateien, neben „Aktualisieren“): Hängt die Steuerung in einer Übertragung, z. B. weil das Inhaltsverzeichnis Programmdaten zeigt, beendet DeckelLink sie wie oben beschrieben. Am 03.12.2026 musste die Steuerung in diesem Zustand neu gestartet werden. Am Speicher der Steuerung wird dabei nichts verändert.

### Neu (Rust)
- **„Alles sichern“** (CNC-Dateien): liest das Inhaltsverzeichnis und holt jedes Programm sowie die Werkzeugtabelle `%TT` einzeln in einen neuen Ordner `backups/CNC_Sicherung_<Zeit>/` (`Programm_10.nc`, `Werkzeugtabelle.nc`, …). Das ist nur Lesen, niemand muss an der Steuerung „!!“ eingeben. Fehlgeschlagene Programme werden einzeln gemeldet, die übrigen trotzdem gesichert. Der Ordner wird danach rechts angezeigt.
- **„Programmstruktur anzeigen“** (Knopf „Struktur“ und Rechtsklick auf ein Programm): fordert `PTPD`+Kennung an und zeigt die Antwort, z. B. welche Teile (Unterprogramme, Werkzeug-, Parameterdatei) zu einem Programm gehören. Die Rohdaten werden wie beim Inhaltsverzeichnis unter `raw/` mitgeschrieben, das Format ist noch unbekannt.

## [Rust 0.10.0-alpha.10] – 2026-12-03

### Beobachtet an der FP2A (0.10.0-alpha.9)
- **DNC extern, Inhaltsverzeichnis funktioniert:** `PTCD` → `M RT` → ein Block `R CD` mit `%10   ( -D11-000028- - - )`, dann `T FD`.
- **DNC extern, Holen abgelehnt:** `PTPP  %10` → `PTPPF 101`. Weil die Sicherung nicht geholt werden konnte, haben Umbenennen und Löschen wie vorgesehen nichts verändert.
- **Maschinenparameter über Gerät 5 (4800 Baud) vollständig:** 11 786 Bytes, 23 Gruppen, EOT am Ende. Alle 23 Gruppen-Prüfsummen stimmen mit dem Verfahren der Programme überein.

### Korrigiert/Neu (Rust)
- **DNC extern, Schreibweise der Kennung:** Beim Holen probiert DeckelLink nacheinander `PTPP%10`, `PTPP  %10`, `PTPP%10   ` und `PTPP10`, solange die Steuerung mit `PTPPF` ablehnt. Das ist nur Lesen, es wird nichts verändert. Die angenommene Schreibweise wird protokolliert und für alle weiteren Aufträge der Sitzung verwendet (Senden, Löschen, Kopieren, Umbenennen). Sie lässt sich unter „Details für die Fehlersuche“ auch fest wählen.
- **Prüfsummen der Maschinenparameter:** Beim Auslesen und beim Wählen einer Parameterdatei prüft DeckelLink jede Gruppe („23 von 23 Gruppen in Ordnung“). Eine ausgelesene Datei mit falscher Prüfsumme gilt als beschädigt und nicht als gültige Sicherung. DeckelLink berechnet für das Schreiben weiterhin keine Prüfsummen.
- Die Beispielparameter der eingebauten Test-CNC haben jetzt richtige Prüfsummen (Python und Rust).

## [Rust 0.10.0-alpha.9] – 2026-12-03

### Neu (Rust)
- **Programmnummer live anpassen:** Fordert die CNC beim Einlesen eine andere Nummer an, als im Dateikopf steht (z. B. `TDPP  %99`, Datei `%10`), ändert DeckelLink beim Senden alle Kopfzeilen (`%10`, `%10*T`, `%10*P`, `%10*%` → `%99…`) und berechnet die Prüfsummen neu. Das geschieht an einer Kopie; die Originaldatei bleibt unverändert. Stimmt schon eine Prüfsumme der Originaldatei nicht, oder passt die Anforderung nicht zu einer Programmnummer (z. B. `%TT`), lehnt DeckelLink mit `TDPPF ` ab. Das Protokoll zeigt „Programmnummer %10 → %99 angepasst“.
- **CNC-Dateien – Hauptbedienung über DNC extern** (neue Startseite, Seite 1): Dateimanager mit der Steuerung links und einem PC-Ordner rechts. Holen (Doppelklick), Senden, Kopieren, Umbenennen und Löschen per Knopf, Softkey oder Rechtsklick – DeckelLink führt das als DNC-extern-Aufträge aus und liest das Verzeichnis danach neu. Kopieren und Umbenennen passen Kopf und Prüfsummen an und lesen das Ergebnis zur Kontrolle zurück; Umbenennen löscht die alte Nummer erst danach. Telegramme und Rohtext nur unter „Details für die Fehlersuche“. Die übrigen Seiten rücken eine Nummer weiter (Einstellungen = 8).
- **Inhaltsverzeichnis wird mitgeschrieben:** Jedes Lesen des Inhaltsverzeichnisses (auch ein fehlgeschlagenes) speichert die Rohdaten unter `raw/Inhaltsverzeichnis_<Zeit>.raw` und eine lesbare Datei `.txt` mit allen Schritten, Text und Hex-Ansicht – das Format ist an der FP2A noch unbekannt. Als Datenkennung des Verzeichnisses wird jede `R`-Kennung angenommen (nicht nur `R CD`).
- **Werkzeugabgleich mit der Steuerung** (Werkzeuge → „Abgleich mit der Steuerung“): `%TT` lesen und vergleichen (gleich / abweichend / nur Steuerung / nur DeckelLink), Werte der Steuerung übernehmen oder die Tabelle von DeckelLink in die Steuerung schreiben (Sicherung, getippte Bestätigung TT, Wiederherstellung bei Fehler, Kontrolle). Unbekannte Felder der Steuerung (`I/M:M`, `S0`) bleiben unverändert.
- **DNC extern** (erste Fassung): Steht die CNC auf „DNC extern“, löst DeckelLink einzelne Aufträge aus: Inhaltsverzeichnis holen (`PTCD`, Programmstruktur `PTPD`), Programm holen (`PTPP`), geladene Datei senden (`PRPP`, Nummer wird angepasst, vorhandene Programme überschreibt die CNC nicht) und Programm löschen (`R CL`). Jeder Auftrag wird vorher bestätigt; Löschen nur nach Eintippen der Nummer und erst, wenn eine vollständige Sicherung unter `backups/dnc_extern/` gespeichert ist. Keine Start- oder Steuerbefehle, keine Maschinenparameter über DNC extern. Kennungsformat und Inhaltsverzeichnis sind an der FP2A noch zu prüfen.
- **Werkzeugtabelle übernehmen:** Eine empfangene Werkzeugtabelle (`%TT`, z. B. `TT1 I/M:M R4 L160 S0 (3D Taster)`) wird sofort mit der Werkzeugtabelle von DeckelLink verglichen (Werkzeuge → CamCraft, Schritt 3). „In Werkzeugtabelle übernehmen“ legt neue Werkzeuge mit Nummer, Name, Länge und Ø = 2·R an und aktualisiert vorhandene; gespeichert wird mit F4 (mit Sicherung).
- **Empfangene Dateien sinnvoll benannt:** `Programm_10_<Datum_Zeit>.nc`, `Werkzeugtabelle_<…>.nc` statt `RECEIVED_<…>.nc` (Name aus dem Dateikopf; nie überschrieben).
- **Eigenes Profil für Maschinenparameter** (Einstellungen → „Profil Maschinenparameter“): Programme laufen z. B. über Gerät 6 (DNC), Parameter über Gerät 5 (RS232 ohne Protokoll). Standard: wie Normalbetrieb.

### Geändert (Rust)
- Funktionen aus Sicht des PCs benannt: **Senden PC → CNC** (bisher „Einlesen / Nachladen“) und **Empfangen CNC → PC** (bisher „Auslesen“). Auf der Seite „Empfangen“ führt F7 zur Seite „Senden“.

### Beobachtet an der FP2A (0.10.0-alpha.8, Gerät 6)
- „!!“ (alle Programme) funktioniert.
- Einlesen `%99` einer Datei mit Kopf `%10`: Ablauf bis zum ersten Datenblock korrekt, dann bricht die CNC mit `T BD000` und Meldung 8215 „Syntaxfehler im eingelesenen Dateinamen“ ab. Ursache vermutlich die abweichende Nummer im Dateikopf → jetzt live angepasst (noch an der FP2A zu prüfen).
- Maschinenparameter über Gerät 6 enthalten weiterhin Störungen (fehlender letzter Teilblock). Empfehlung: Parameter über Gerät 5 mit dem neuen Parameterprofil.

## [Rust 0.10.0-alpha.8] – 2026-12-03

### Korrigiert (Rust): Erkenntnisse aus den Tests an der FP2A vom 03.12.2026
- **Letzter Block fehlte:** Die Steuerung schickt den letzten Datenblock und `T FD` manchmal in **einer** LSV2-Verbindung. DeckelLink hat davon nur `T FD` behalten; bei den Maschinenparametern fehlten deshalb die letzten 26 Bytes (`M45119 0`, `?`, Prüfsumme `B8B4`). Jetzt werden alle Telegramme einer Verbindung verarbeitet, und die Quittungen wechseln wie bei LSV2 vorgesehen zwischen `DLE 1` und `DLE 0`.
- **„!!“ (alle Programme):** Nach jedem Programm bleibt die Schnittstelle offen, und DeckelLink wartet 30 s auf die nächste Anforderung der Steuerung. Bisher wurde die Schnittstelle nach dem ersten Programm geschlossen, und die Steuerung meldete einen LSV2-Fehler. Jedes Programm wird als eigene Datei gespeichert.
- Die DNC-Schritte erscheinen live im Protokoll (bisher erst am Ende).

### Bestätigt an der FP2A (0.10.0-alpha.7, Gerät 6)
- Auslesen `%10` vollständig (182 Bytes, mit `%10*T`, `%10*P`, `%10*%` und Prüfsummen), Werkzeugtabelle `%TT` vollständig.
- Maschinenparameter: Anforderung `RDPP  %MPG?`, Blöcke zu 120 Zeichen, Inhalt bis auf den fehlenden letzten Block identisch mit der Ausgabe über Gerät 5.

## [Rust 0.10.0-alpha.7] – 2026-12-03

### Neu (Rust): DNC lokal im normalen Betrieb (Steuerungshandbuch 3)
Mit dem Profil „DIALOG 11 – DNC/LSV2 9600 7E1 (Gerät 6)“ laufen alle Übertragungen jetzt nach dem DNC-Protokoll. Den Anstoß gibt immer der Bediener an der CNC.
- **Senden = Einlesen in die CNC:** Datei laden, SENDEN bestätigen. DeckelLink wartet auf die Anforderung der CNC (`TDPP`), antwortet mit `PRPP`, sendet die Daten nach `M RR` in Blöcken von höchstens 126 Zeichen (je Block `R PP`, Quittung `T NB` der CNC) und schließt mit `T FD`. Die bestätigte Datei wird genau einmal übertragen.
- **Nachladen:** wie Einlesen; meldet die CNC `T WA` (Speicher voll), wartet DeckelLink auf ihr nächstes `T NB`. DeckelLink startet nie die Bearbeitung.
- **Empfangen = Auslesen:** `RDPP` → `PTPP`, je Block `T NB`, Ende `T FD`. F6 DNC-EMPFANG nimmt mehrere Programme nacheinander an (z. B. „!!“).
- **Maschinenparameter** über Gerät 6 laufen ebenso nach diesem Ablauf (Schreibsperren unverändert).
- Abbruch am PC während Einlesen/Nachladen sendet `T BD` (Abbruch durch Rechner). Jeder Protokollschritt steht im Protokoll (ohne Programminhalt).
- Eine falsche Anforderung (z. B. Auslesen, während DeckelLink zum Einlesen bereit ist) wird mit `RDPPF ` bzw. `TDPPF ` (nicht bereit) beantwortet.
- Noch an der FP2A zu prüfen: Einlesen und Nachladen über Gerät 6 (das Auslesen ist bis `M RT` beobachtet).

## [Rust 0.10.0-alpha.6] – 2026-12-03

### Geändert (Rust): DNC lokal Auslesen genau nach Steuerungshandbuch 3
- „!!“: Jedes Programm kommt als eigener Auftrag (`RDPP` … `T FD`); DeckelLink nimmt alle nacheinander an und speichert sie einzeln (`….nc`, `…_2.nc`, …). Nach `T FD` wartet DeckelLink 30 s auf eine weitere Anforderung; F8 STOPP beendet früher und behält die empfangenen Programme.
- `T WA` (Unterbrechung durch die Steuerung) bricht nicht mehr ab; DeckelLink wartet auf die Fortsetzung.
- Einlesen-Anforderung (`TDPP`) wird wie im Handbuch mit `TDPPF ` (nicht bereit) beantwortet, unbekannte Funktionen mit ihren ersten 4 Zeichen plus `F`.
- Abläufe Einlesen, Auslesen und Nachladen aus dem Handbuch in `docs/DIALOG11.md` festgehalten.

## [Rust 0.10.0-alpha.5] – 2026-12-03

### Korrigiert (Rust)
- DNC lokal Auslesen: Die Kennungen werden mit Leerzeichen statt Unterstrich verglichen und gesendet (`M RT`, `T NB`, `R PP`, `T FD`, `T BD`). An der FP2A beobachtet: Die Steuerung hat `PTPP  %10` angenommen und mit `M RT` geantwortet; 0.10.0-alpha.4 erwartete `M_RT` und hat deshalb abgebrochen.
- Zusammenfassung des DNC-Debug-Tests ohne irreführende Zeilen zu LSV2-Telegrammen.

## [Rust 0.10.0-alpha.4] – 2026-12-03

### Neu (Rust)
- **Debug-Test „DNC lokal: Programm auslesen (Ablauf nach Handbuch 3)“:** DeckelLink antwortet auf `RDPP` mit `PTPP`, fordert jeden Block mit `T_NB` an und speichert die `R_PP`-Daten als `Debug_dnc_auslesen_<Zeit>.nc`. Jeder Schritt und jedes Byte steht in der `.log.txt`. Nur Richtung CNC → PC; ein Einlesen-Wunsch der CNC (`TDPP`) wird mit `TDPPF` abgelehnt.
- **Werkzeugdatei mit Prüfsumme:** Beim Erzeugen nach dem beobachteten Format ergänzt DeckelLink `?` und die Prüfsumme (16-Bit-Summe aller Zeichen ohne CR, LF und Leerzeichen – an allen 26 Dateien der Ausgaben vom 03.12.2026 nachgerechnet).

### Erkenntnisse aus den Mitschnitten vom 03.12.2026
- LSV2 über Gerät 6: transparente Rahmung und BCC = XOR über Text + ETX bestätigt; die Steuerung beginnt mit dem DNC-Telegramm `RDPP  %10` und wiederholt `ENQ` alle ca. 3,1 s (4 Versuche, dann 8103 LSV2-Fehler).
- DNC extern: die Steuerung sendet nichts von sich aus.
- Dokumentation in `docs/DIALOG11.md` und der Verifikations-Checkliste ergänzt.

## [Rust 0.10.0-alpha.3] – 2026-12-03

### Neu (Rust): erweiterter Debug-Mitschnitt
- Seite 6 **Terminal / Debug-Mitschnitt** mit geführten Tests für die FP2A: freier Mitschnitt, Auslesen über Gerät 6 (LSV2), DNC lokal – nur zuhören, DNC lokal – mit Quittungen, DNC extern – nur zuhören, Einlesen über Gerät 6 – nur zuhören, Maschinenparameter über Gerät 6. Jeder Test zeigt die Bedienschritte an der CNC.
- Je Mitschnitt drei neue Dateien im Ordner `raw`: `Debug_<Test>_<Zeit>.bin` (Rohdaten), `.log.txt` (Zeitachse in Sekunden, RX/TX, Hex und lesbare Steuerzeichen, erkannte LSV2-Telegramme mit BCC-Prüfung, Leitungszustände CTS/DSR/DCD/RI, Pausen, Profil- und Schnittstellenangaben, Zusammenfassung mit Hinweisen) und `.hex.txt`.
- Im Modus „mit Quittungen“ sendet DeckelLink nur `DLE 0`/`DLE 1` – keine Programme, Befehle oder Anforderungen (siehe `docs/SAFETY.md`).

## [Rust 0.10.0-alpha.2] – 2026-12-03

### Neu (Rust)
- **DNC-Empfang** (Seite 1, F6): Mit einem LSV2-Profil wartet DeckelLink dauerhaft auf Übertragungen der CNC (an der FP2A Gerät 6 DNC) und speichert jede empfangene Datei. Nach jeder Übertragung geht der Empfang sofort wieder auf Bereitschaft; F6 oder F8 beendet ihn. Anforderungen der CNC („DNC lokal“, Programm vom PC holen) werden noch **nicht** beantwortet – dafür wird zuerst ein Mitschnitt an der Maschine gebraucht.
- **Bedienhinweis auf der Seite Auslesen:** DATEN-TRANSFER → Auslesen, Gerät 5 (4800 7E1) oder 6 (DNC 9600 7E1 LSV2), BEFEHLE `%10` = Programm 10, `!!` = alles, `%` allein = Fehler 5208.
- **Werkzeugdatei:** Schaltfläche „Beobachtetes Format eintragen“ (`%TT` / `TT{T} I/M:M R{R} L{L} S0 ({NAME})`). Die Prüfsumme am Dateiende (`?` + 4 Zeichen) ist unbekannt und wird nicht erzeugt; der Bestätigungsdialog weist darauf hin.

### Geändert (Rust und Python)
- Empfang: Endet die Übertragung mit `EOT`, gilt sie als vollständig, auch ohne `M30` (Ausgaben der FP2A enthalten nicht immer `M30`).
- Profil `dialog11_lsv2_7e1`: 9600 Baud (KONFIG I/O Gerät 6 DNC, an der FP2A abgelesen). Bleibt `unverified`.
- Dokumentation: Beobachtungen vom 03.12.2026 in `docs/DIALOG11.md` und der Verifikations-Checkliste (Schnittstellenparameter, Dateiaufbau `%Name` … `?` Prüfsumme, `EOT`, Werkzeug- und Parameterdatei).

## [Rust 0.10.0-alpha.1] – 2026-12-03

### Geändert (Rust): schlank auf das Wesentliche
- **Kein Simulationsmodus mehr.** DeckelLink arbeitet immer mit der eingestellten Schnittstelle. Die Kopfleiste zeigt sie grün an oder orange „KEINE SCHNITTSTELLE“; ohne Schnittstelle ist jede Übertragung gesperrt. Die Option `--simulate` entfällt. (Eine eingebaute Test-CNC gibt es nur noch für die automatischen Tests und den Selbsttest.)
- **Neue Seitentasten:** 1 Auslesen (CNC → PC, Startseite), 2 Einlesen / Nachladen, 3 Empfangene Dateien, 4 Maschinenparameter, 5 Werkzeuge, 6 Terminal / Mitschnitt, 7 Einstellungen, 8 Protokoll; Hilfsfunktionen Grafik, Diagnose, Inbetriebnahme, Hilfe.
- **Neu: Mitschnitt** (Seite 6, F1): öffnet die Schnittstelle mit dem aktiven Profil und schreibt jedes empfangene Byte sofort in eine neue Datei `raw/Mitschnitt_<Zeit>.bin`, dazu eine lesbare Hex-Ansicht `.hex.txt`. Es wird nichts gesendet; F8 stoppt, F4 öffnet den Ordner. Zum Herausfinden, was die Steuerung wirklich schickt.
- **Werkzeuge:** schlichte Werkzeugtabelle (Liste und Eingabemaske), Vorlage der Werkzeugdatei, Reiter CamCraft. „Werkzeugdatei erzeugen“ legt die Datei im Export-Ordner an und lädt sie zum Senden (mit Warnhinweis im Bestätigungsdialog).
- **Entfernt:** Programmverwaltung (Suche, Freigabe, Einrichteblatt, Versionsvergleich), 3D-Werkzeugdarstellung, SK40-Halter, Standzeit, Schnittdaten-Rechner, Fehlerhilfe/Steuerungsmeldungen, Datensicherung als ZIP. Vorhandene Dateien dieser Funktionen im Datenordner bleiben unangetastet liegen.
- Hilfe: eigene Anleitung „Werkzeuge und CamCraft“ (`docs/TOOLS.md`).

## [Rust 0.9.0-alpha.6] – 2026-12-02

### Neu (Rust): Werkzeugaustausch mit CamCraft
- **Einlesen:** Werkzeugseite → Reiter „CamCraft“ → CamCraft-Export (`*.camtools`) wählen.
  - Übernommen werden Nummer (Zahl vor „|“ im Namen), Bezeichnung, Art, Ø, Schneidenlänge, Auskragung, Schaft-Ø, Schneiden, F/S, Schneidstoff und Bemerkungen (Artikelnummer, Hersteller, Notizen).
  - Der SK40-Halter wird zugeordnet, wenn er erkennbar ist (z. B. „SK40 Weldon 16 mm“ → SK40-WD16).
  - Vorschau mit „neu / ändert / unverändert“; gemessene Längen L, Halter und Standzeitdaten vorhandener Werkzeuge bleiben erhalten.
  - Die CamCraft-Datei wird nicht verändert; eine Kopie liegt im Datenordner (`camcraft/`) für das Zurückschreiben.
- **An die DIALOG 11:** wie bisher über die Werkzeugdatei-Vorlage (Format der Steuerung nicht verifiziert – Vorlage nach einer echten, von der Steuerung ausgegebenen Datei einrichten).
- **Gemessene Längen zurück:** eine von der Steuerung ausgegebene und empfangene Werkzeugdatei wird mit dem Zeilenmuster der Vorlage gelesen ({T}, {L}, {R}, {D}); Vergleich bisher → gemessen, dann Übernahme in die Werkzeugtabelle (optional auch R).
- **Zurück nach CamCraft:** schreibt eine NEUE CamCraft-Datei (nie überschreibend), in der nur die gemessenen Längen (optional Ø) eingetragen sind; alles andere bleibt wie exportiert.
  - Länge als Halter-Auskragung `holder.projection` = L − Messlänge `holder.gauge_len` (Standard) oder = L. Die Bedeutung der CamCraft-Felder ist aus den Exportdateien abgeleitet und nicht verifiziert.
  - Werkzeuge ohne Halterangaben in CamCraft werden übersprungen, oder – auf Wunsch – die Halterangaben aus der DeckelLink-Haltertabelle werden ergänzt.
- Werkzeugnummern bis 99999 (z. B. TT11641); die Obergrenze der Steuerung ist nicht verifiziert (Python-Referenz angeglichen).

## [Rust 0.9.0-alpha.5] – 2026-11-29

### Neu (Rust): Werkzeuge aus der Werkzeugverwaltung im Simulator
- Der Simulator zeichnet das aktive Werkzeug mit seiner echten Form aus der Werkzeugverwaltung: Werkzeugart, Ø, Schneiden- und Auskraglänge, Spannuten bzw. Spankammern und Wendeplatten, dazu den zugeordneten SK40-Halter.
- Das Werkzeug fährt in allen Ansichten (XY, XZ, YZ, 3D) auf der Bahn mit; der Werkzeugwechsel im Programm wechselt auch die Darstellung. Auch die Live-Ansicht im Nachladebetrieb zeigt es.
- Der Halter ist durchscheinend, in der Draufsicht fast unsichtbar, damit die Bahn sichtbar bleibt. Die Werkzeugachse ist Z, die Spitze liegt auf der programmierten Position.
- Werkzeuge, die nicht in der Werkzeugtabelle stehen, werden wie bisher schematisch gezeichnet; der Softkey „FRÄSER EIN/AUS“ im Grafikmenü blendet die Darstellung aus.

## [Rust 0.9.0-alpha.4] – 2026-11-28

### Neu (Rust): Standzeit, Schnittdaten, Programmsuche, Freigabe, Einrichteblatt, Versionsvergleich, Laufzeitmeldung, Datensicherung
- **Standzeit je Werkzeug:**
  - Neues Feld „Standzeit-Grenze“ (Minuten Schnittzeit).
  - Die Einsatzzeit wird aus der Simulation geschätzt: automatisch nach einem vollständigen, realen Nachladebetrieb (gemessene Laufzeit, nach Schnittzeitanteil auf die Werkzeuge verteilt) und über „Gefertigt: n Stück → auf Standzeit buchen“ im Einrichteblatt.
  - Warnung ab 80 %, rot ab 100 % (Werkzeugliste, Werkzeugdaten, Rüstliste, Hinweis vor dem Senden).
  - „Nachschliff eintragen“ setzt die Zeit zurück, übernimmt den neuen Ø und führt einen Verlauf (`tool_usage.json`).
- **Schnittdaten-Rechner:**
  - Werkstoff wählen, S = vc·1000/(π·D) und F = fz·z·S werden berechnet und mit einem Klick übernommen; Gewindebohrer mit F = S·Steigung (metrische Regelsteigung vorgeschlagen).
  - Neues Werkzeugfeld „Schneidstoff“ (HSS, VHM, HM-Wendeplatte).
  - Eigene Tabelle im neuen Reiter „Schnittdaten“ (`cutting_data.json`, Sicherung vor dem Speichern); die mitgelieferten Zeilen sind vorsichtige Lehrbuch-Startwerte, keine Herstellerangaben.
- **Suche und Schlagworte:** Kunde, Teilenummer, Werkstoff und Schlagworte je Programm; die Suche findet auch Werkzeuge („T5“) und auf Wunsch Text im Programm; Filter nach Status.
- **Freigabestatus:** Entwurf, eingefahren, freigegeben mit Datum und Notiz. Die Freigabe gilt für genau einen Programmstand – nach einer neuen Version gilt das Programm wieder als Entwurf. Vor dem Senden erscheint ein Hinweis, wenn ein Programm nicht freigegeben ist.
- **Einrichteblatt:** Nullpunkt, Spannmittel, Rohteil, Bemerkungen, Fotos (werden in die Programmverwaltung kopiert, Original bleibt unverändert) und Rüstliste mit Ø, L, Halter und Standzeit. „Drucken (HTML)“ öffnet das Blatt im Browser.
- **Versionsvergleich:** Frühere Version und aktueller Stand nebeneinander, entfernte Zeilen rot, neue/geänderte grün.
- **Meldung am Ende:** Nach Nachladebetrieb (und Übertragungen über 60 s) erscheint eine Meldung mit Ergebnis und Laufzeit, das Fenster blinkt in der Taskleiste (abschaltbar).
- **Datensicherung:** Menü Datei → „Datensicherung erstellen …“ schreibt den ganzen Datenordner als ZIP (z. B. auf USB-Stick oder NAS); „… wiederherstellen“ prüft die Datei, sichert vorher den aktuellen Stand und beendet DeckelLink danach.

## [Rust 0.9.0-alpha.3] – 2026-11-28

### Neu (Rust): Werkzeugverwaltung mit 3D-Darstellung und SK40-Haltern
- **Seite Werkzeuge neu aufgebaut:** Werkzeugliste, Eingabemaske und 3D-Ansicht nebeneinander (für Full HD ausgelegt).
- **Werkzeugarten:** Schaftfräser, Radiusfräser (Kugel), Torusfräser, Fasenfräser, Planfräser/Messerkopf, Nutenfräser, T-Nutenfräser, Gewindefräser, Spiralbohrer, NC-Anbohrer/Zentrierer, Senker, Gewindebohrer, Reibahle, Ausdrehkopf.
  - Ältere Einträge wie „Fräser“, „Bohrer“ oder „Gewinde“ werden der passenden Art zugeordnet.
- **3D-Ansicht:**
  - Werkzeug im Halter als Drehkörper mit Licht und Schatten.
  - Spankammern in der Geometrie ausgespart: Wendelnuten bei Schaft-, Kugel- und Torusfräsern sowie Bohrern, gerade Nuten bei Reibahle, Senker und Fasenfräser, Gewinde mit Spannuten.
  - Messerkopf, T-Nutenfräser und Ausdrehkopf mit Spankammern und Wendeplatten an der Vorderkante.
  - Gewindefräser mit freigestelltem Hals.
  - Mit der Maus drehen, mit dem Mausrad zoomen, Doppelklick setzt die Ansicht zurück; „nur Werkzeug“ zeigt das Werkzeug ohne Halter größer.
  - Maßlinien für Ausspannlänge A, Auskragung, Schneidenlänge, Gesamtlänge L und Durchmesser.
- **Werkzeugdaten:** Durchmesser, Schaft-Ø, Schneidenlänge, Auskraglänge, Eckenradius, Spitzenwinkel, Schneiden, F, S, Länge L und Bemerkung.
  - Berechnet werden L aus A + Auskraglänge (mit Taste zum Übernehmen), Schnittgeschwindigkeit vc und Vorschub je Schneide fz.
  - Hinweise bei fehlendem Halter, zu langer Schneide oder abweichender Länge.
- **SK40-Halter:** 14 Vorlagen (Spannzangenfutter ER25/ER32/ER40, Weldon Ø6–32, Hydro-Dehnspannfutter, Schrumpffutter, Aufsteckfräserdorn Ø22/27, Bohrfutter, Gewindeschneidfutter).
  - Eigene Haltertabelle `holders.json` mit Sicherung vor jedem Speichern; Halter anlegen, kopieren, ändern und entfernen.
  - Genormt ist nur der Steilkegel (7:24, 44,45 mm). Alle übrigen Maße sind typische Werte zum Anpassen; die Darstellung ist schematisch.
- Halter und Geometrie dienen nur der Darstellung in DeckelLink. Werkzeugprüfung, Simulator und Werkzeugdatei verwenden wie bisher Nummer, Ø und L.

## [Rust 0.9.0-alpha.2] – 2026-11-28

### Neu (Rust): Nachladebetrieb live und Laufzeiterfassung
- **Live-Ansicht im Nachladebetrieb** (Seite Übertragen):
  - Das ganze Programm mit dem zuletzt von der CNC angeforderten Satz (gelb); bereits gelieferte Sätze sind grün.
  - Daneben die Werkzeugbahn, auf der der gelieferte Teil grün nachgezeichnet wird.
  - Deutlich gekennzeichnet als Übertragungsstand, nicht als Maschinenposition: Die CNC puffert einige Sätze.
- **Laufzeit:**
  - Während des Laufs: „Läuft seit“, „Voraussichtlich gesamt“, „Voraussichtlich noch“ mit Uhrzeit des Endes.
  - Am Ende: „Tatsächliche Laufzeit“, die vorherige Schätzung und die Abweichung in Prozent.
  - Angezeigt wird außerdem die Laufzeit des letzten Laufs desselben Programms.
- **Schätzung:**
  - Im Nachladebetrieb aus der Simulation des Programms (Vorschübe, Eilgang-Annahme).
  - Beim normalen Senden aus Baudrate und Datenmenge.
- **Lernende Korrektur:**
  - Jeder Lauf wird in `runtime_history.json` gespeichert.
  - Die nächste Schätzung wird mit dem Median aus tatsächlicher und geschätzter Zeit der letzten 20 vollständigen Läufe korrigiert; einzelne Ausreißer verfälschen sie so nicht.
  - Der Faktor ist auf 0,25 bis 4 begrenzt.
  - Abgebrochene Läufe zählen nicht. Simulation und Realbetrieb lernen getrennt.
- Die Laufzeit beginnt, wenn die CNC den ersten Satz anfordert, und endet mit dem letzten gelieferten Satz.

## [Rust 0.9.0-alpha.1] – 2026-11-28

### Geändert (Rust): Programm- und Werkzeugverwaltung im Mittelpunkt
- **Neue Seitentasten:**
  - 1 Programmverwaltung (Startseite)
  - 2 Werkzeuge (eigene Seite statt Reiter)
  - 3 Übertragen (Senden und Nachladebetrieb)
  - 4 Empfangen
  - 5 Maschinenparameter
  - 6 Fehlerhilfe
  - 7 Einstellungen
  - 8 Protokoll
- **Hilfsfunktionen:** Simulator, Terminal, Diagnose, Empfangsarchiv, Help, Inbetriebnahme.
- **Empfangene Programme** landen zusätzlich direkt in der Programmverwaltung, mit Herkunft „Empfangen <Datum> (<Port>)“. Unvollständige Empfänge sind dort gekennzeichnet. Die Datei im Empfangsarchiv bleibt unverändert.

### Neu (Rust): Fehlerhilfe (Seite 6)
- **Geführte Störungssuche:** Fragen mit Antworten führen zu einer Lösung mit konkreten Schritten und Sprüngen zur passenden Seite (Diagnose, Terminal, Einstellungen, Parameter, Protokoll).
  - Abgedeckt sind Port, Senden, Zeitüberschreitung, verfälschte Zeichen, Empfangsende, Nachladebetrieb (LSV2), Maschinenparameter, Prüffehler und Steuerungsmeldungen.
  - Die Inhalte beruhen auf `docs/TROUBLESHOOTING.md`.
- **Steuerungsmeldungen:** eigene, durchsuchbare Tabelle (Nummer, Meldungstext, Ursache, Abhilfe, Bemerkung) in `machine_messages.json`, mit Sicherung vor jedem Speichern.
  - Sie startet leer: Die Unterlagen enthalten keine Liste der DIALOG-11-Meldungen, und DeckelLink erfindet keine.

### Geändert (Rust): Bildschirm
- Das Programm startet **maximiert** und ist auf **Full HD (1920 × 1080)** ausgelegt. Die Seiten nutzen die volle Breite. Die normale Fenstergröße beträgt 1600 × 900, die Mindestgröße 1024 × 700.

### Entscheidung
- Neue Funktionen entstehen nur noch in der Rust-Version; die Python-Version ist eingefroren und dient als Referenz für den gemeinsamen Kern.

## [Rust 0.8.0-alpha.11] – 2026-11-28

### Behoben (Release)
- Release-Workflow: Die Release-Notizen werden immer als UTF-8 geschrieben. Auf dem Windows-Runner (Konsole cp1252) brach der Build von alpha.10 ab, weil `→` aus dem CHANGELOG nicht darstellbar war. Inhaltlich entspricht alpha.11 der Version alpha.10 (volle Funktionsgleichheit mit der Python-Version einschließlich „Übertragung mitverfolgen“).

## [Rust 0.8.0-alpha.10] – 2026-11-28

### Neu (Rust)
- **Übertragung mitverfolgen** im Simulator, wie in der Python-Version. Wird das im Simulator geöffnete Programm gesendet (auch im Nachladebetrieb), springt die Anzeige auf den bisher übertragenen Stand: Satz markiert, Moduszeile „ÜBERTRAGEN BIS ZEILE n“. Das ist der Übertragungsstand, nicht die Position der Maschine, und es startet keinen Testlauf. Abschaltbar über das Kästchen in der Bedienzeile.
- Zuordnung Sendezeile → Originalzeile (`nc/linemap.rs`) mit Gleichwertigkeitstest gegen Python (0 Abweichungen).
- **Release-Workflow** `rust-release.yml`:
  - Windows-Build mit allen Tests, Selbsttest, Installer-Test (still installieren, Selbsttest, deinstallieren, Nutzerdaten bleiben), portablem ZIP und `SHA256SUMS.txt`.
  - Ein Tag `rust-v<Version>` veröffentlicht daraus ein GitHub-Vorabrelease mit den Notizen aus diesem CHANGELOG.

Damit hat die Rust-Version den vollen Funktionsumfang der Python-Version.

## [Rust 0.8.0-alpha.9] – 2026-11-28

### Neu (Rust, Etappe 6)
- **Programmverwaltung** (Seitentaste 9) im gleichen Ordnerformat wie die Python-Version:
  - Importieren, neue Version aus Datei, frühere Versionen wiederherstellen (immer als neue Version), Papierkorb statt Löschen.
  - Angaben, Vorschau und Werkzeugprüfung.
  - Senden und Nachladebetrieb laden nur auf die Seite Übertragen; die Bestätigung bleibt Pflicht. Bei Werkzeugdateien zeigt die Bestätigung einen Warnhinweis.
  - Nach einer abgeschlossenen Übertragung wird „Zuletzt gesendet“ eingetragen.
  - Im Simulator ansehen oder bearbeiten; Speichern legt eine neue Version an.
- **Werkzeugtabelle** (`tools.json`, Sicherung vor jedem Speichern). Sie versorgt den Simulator und die Werkzeugprüfung. Eine Werkzeugdatei entsteht nur aus einer selbst eingerichteten Vorlage, gekennzeichnet als nicht verifiziert.
- **Windows-Installer** für die Rust-Version (`installer/deckellink-rust.iss`):
  - Eigener Programmordner neben der Python-Version, gemeinsame Nutzerdaten, keine Administratorrechte nötig.
  - Die CI baut den Installer, installiert still, führt den Selbsttest aus und prüft, dass die Deinstallation die Nutzerdaten nicht anfasst.
- **Startparameter** wie bei der Python-Version: `--data-dir`, `--simulate`, `--smoke-test`, `--smoke-report`, `--version` und eine NC-Datei, die nur geladen wird.
- **Selbsttest** `--smoke-test` ohne Fenster: Profile, Prüfung, simuliertes Senden und Empfangen, Original unverändert, Simulator, Programmverwaltung, alle Seiten.
- **Gleichwertigkeitstest** erweitert um Werkzeugaufrufe, Dateiart, Metadatenformat, Werkzeugprüfung und Werkzeugdatei-Vorlage (0 Abweichungen).

### Behoben (Python und Rust)
- Simulator: Ein exakter Halbkreis (z. B. der Übergangsbogen bei einer 180°-Umkehr mit Bahnkorrektur) bekam je nach letzter Rundungsstelle einen Zwischenpunkt mehr. Gefunden durch den Gleichwertigkeitstest in der CI.

## [Rust 0.8.0-alpha.8] – 2026-11-28

### Neu (Rust)
- **DIALOG-11-Simulator in Rust** (Etappe 5):
  - Kern `deckellink-core::sim`: Syntax, Rechenausdrücke, Geometrie, Interpreter mit Unterprogrammen, Parametern, IF/Sprüngen und Bahnkorrektur, Zyklen G81–G89, Wiedergabe, Menübaum und Befehlsübersicht.
  - Gleichwertigkeitstest gegen Python: Demoprogramm und Zufallsprogramme, verglichen werden Bahnen, Meldungen, Steuerungszustände und Parameter (0 Abweichungen).
- **Simulatorseite in der Oberfläche** im Aufbau der Steuerung:
  - Betriebsartentasten 1/2/3, Hilfsbetriebsarten MODE, INFO, HELP, EDIT, GRAF, DIA, Softkeys F1–F8 nach dem Menübaum.
  - Programmliste, Werkzeugbahn (XY, XZ, YZ, 3D), Istwert/Restweg, Modalliste, Meldungen, Werkzeug-, Nullpunkt- und Parametertabelle.
  - Testlauf mit Zyklus-Start/-Stopp und Einzelsatz, Handfahren, Editieren mit DIA, Suchen und Ersetzen.
  - Erreichbar über die Taste „DIALOG-11-SIMULATOR“, das Menü Werkzeuge und den Softkey „SIMULIEREN“ auf der Seite Übertragen.
  - Rein offline; Speichern nur als neue Datei.

### Behoben (Python und Rust)
- Simulator: Wurde die Punktgrenze beim Abschluss der Bahnkorrektur am Programmende erreicht, brach die Simulation mit einem Fehler ab. Jetzt endet sie mit „Abbruch: zu viele Bahnpunkte“.
- Simulator: Ein Parameter, der auf sich selbst verweist (z. B. `P8=(P8+1)` in der Parametertabelle), führte zu einer endlosen Rekursion. Jetzt erscheint die Meldung „Parameter-Verweise zu tief verschachtelt“.
- Simulator: Kehrt eine Kontur mit Bahnkorrektur exakt um (180°), hing die Eckform von der letzten Rundungsstelle ab. Jetzt wird die Spitze immer mit einem Übergangsbogen umfahren.
- Simulator-Menü: Hilfsbetriebsarten heißen in der Anzeige „EDIT“ statt „EDIT EDIT“.

## [Rust 0.8.0-alpha.7] – 2026-11-28

### Geändert (Rust-Oberfläche)
- **Aufbau wie in der Python-Version, Bedienung nach dem Vorbild der DIALOG 11:**
  - Menüleiste, Kopfleiste mit Betriebsart-Banner, nummerierte Seitentasten 1–8.
  - Dunkler Steuerungsbildschirm mit gelber Betriebsartenanzeige und Softkeys F1–F8 (auch über die F-Tasten).
  - Monospace-Anzeigen in umrahmten Bereichen.
  - Ersetzt das Karten-Design aus alpha.6.
- Tastatur: Esc bricht ab, Strg+1…8 wählt eine Seite, Strg+O öffnet eine Datei, Strg+Plus/Minus/0 ändert die Schriftgröße.
- Feste Farbgebung unabhängig vom Betriebssystem, wie in der Python-Version. Die Einstellung „Darstellung“ entfällt.
- Neuer Test: Bedienung über die F-Tasten. Eine Übertragung startet nie ohne Bestätigungsdialog.

## [Rust 0.8.0-alpha.6] – 2026-11-28

### Geändert (Rust-Oberfläche)
- **Neues Erscheinungsbild:**
  - Schriften Inter und JetBrains Mono (eingebettet, freie Lizenzen) und Material-Symbole.
  - Dunkles und helles Farbschema sowie „wie System“.
  - Kopfzeile mit Logo und Statusplaketten.
  - Gruppierte Navigation mit Symbolen.
  - Inhalte in Karten, hervorgehobene Hauptknöpfe, farbige Hinweisboxen, Terminal im Konsolenstil.
- Simulation (gelb) und Realbetrieb (dunkelrot) bleiben in beiden Farbschemata eindeutig unterscheidbar.

### Behoben (Rust)
- Die Einstellungen `simulation_replay_file` und `ui_theme` wurden beim Programmstart nicht gelesen. Folge: Die gewählte Aufzeichnung ging nach einem Neustart verloren.

## [Rust 0.8.0-alpha.5] – 2026-11-27

### Hinzugefügt (Rust, Etappe 4 abgeschlossen)
- **Profileditor:** alle Profilbereiche lassen sich bearbeiten.
  - Mitgelieferte Profile werden nie überschrieben; beim Speichern entsteht ein Benutzerprofil.
  - Technische Änderungen setzen den Status auf „nicht verifiziert“.
  - Kopieren, Löschen mit Sicherung, Import mit neuer ID bei Doppelung, Export.
- **Diagnose:**
  - Loopback-Test.
  - Datenformat mitlesen; es wird nur empfangen.
  - Diagnosepaket als ZIP mit maskierten Pfaden; NC-Dateien sind nur auf Wunsch dabei.
- **Simulationsszenario „Aufzeichnung abspielen“.**
- **Inbetriebnahme-Assistent:**
  - Dateiformat identisch zu Python, Protokoll als Markdown.
  - „Verifiziert“ nur, wenn alle Pflichtschritte erledigt sind und ein Prüfer eingetragen ist.
- **Hilfe:** Handbuch im Programm.
- **Drag & Drop:** lädt die Datei, sendet nie.
- **Gleichwertigkeitstest:** zusätzlich Formaterkennung und Loopback-Prüfmuster, 0 Abweichungen.

### Geändert
- Mindest-Rust-Version auf 1.95 angehoben (von den Bibliotheken vorgegeben).

## [Rust 0.8.0-alpha.4] – 2026-11-27

### Hinzugefügt (Rust, Etappe 4)
- **Oberfläche `deckellink(.exe)`** (egui) mit den Seiten Übertragen, Empfangen, NC-Programme, Maschinenparameter, Terminal, Diagnose, Einstellungen und Protokoll.
- **Sicherheitsregeln wie in Python:**
  - Start im Simulationsmodus.
  - Simulation gelb, Realbetrieb dunkelrot; der Wechsel in den Realbetrieb muss bestätigt werden.
  - Bestätigungsdialog unmittelbar vor jeder Übertragung.
  - Nachladebetrieb nur mit LSV2-Profil und eigener Bestätigung.
  - Parameter-Schreibsperren mit getippter Bestätigung und anschließender Kontrolle durch erneutes Auslesen.
- **Stabilität:** Port-Zugriffe laufen ausschließlich in Hintergrund-Threads. Bricht ein Hintergrundvorgang unerwartet ab, wird ein Fehler gemeldet; die Oberfläche läuft weiter.
- **Gemeinsame Daten mit der Python-Version:** Datenordner, `settings.json` (unbekannte Einträge bleiben erhalten), Empfangsarchiv mit denselben Metadaten, Parameterarchiv, die 23 Simulationsszenarien und importierte Profile.
- **Tests ohne Fenster:** echte egui-Bilder für alle Seiten und Dialoge sowie die Abläufe Senden, Abbruch, Empfang, Nachladebetrieb, Parameter schreiben und Betriebsartwechsel.
- **CI:** zusätzlich die Windows-Anwendung `deckellink.exe` als Artefakt.

### Noch nicht in der Rust-Oberfläche
- Profileditor, Loopback-Test, Erkennung des Datenformats, Export der Diagnose, Szenario „Aufzeichnung abspielen“, Inbetriebnahme-Assistent, Hilfe.
- DIALOG-11-Simulator und Programmverwaltung (Etappen 5 und 6).

## [Rust 0.8.0-alpha.3] – 2026-11-27

### Hinzugefügt (Rust, Etappe 3)
- **Maschinenparameter**: Die Dateistruktur wird wie in Python geprüft: Gruppen %MPGnn/%MDGnn, Gruppenende „?“, Prüfsummenzeile, Kopfgruppe mit Softwarestand und Maschinennummer, EOT. Das Prüfsummenverfahren bleibt unbekannt und wird nie berechnet.
- **Vergleich** zeilengenau mit denselben Ergebnissen wie Pythons `difflib`, einschließlich Diff-Text.
- **Archiv** für ausgelesene Parametersätze mit Metadaten und Rohdaten. Dateien werden nie überschrieben.
- **Schreibsperren** unverändert wie in Python: Profilfreigabe, Freischaltung nur für die Sitzung, frische Sicherung, fehlerfreie Datei, Vergleich, Format-, Softwarestand- und Prüfsummensperre, getippte Bestätigung `PARAMETER SCHREIBEN`, Kontrolle durch erneutes Auslesen.
- Lesen und Schreiben von Parametern ohne Protokoll und über LSV2, nie im Nachladebetrieb.
- Kommandozeile: `param-check`, `param-diff`, `param-read`, `param-write`.
- Gleichwertigkeitstest um zufällige und veränderte Parameterdateien erweitert, darunter lange Dateien mit gekürztem Diff. 0 Abweichungen.

## [Rust 0.8.0-alpha.2] – 2026-11-27

### Hinzugefügt (Rust, Etappe 2)
- **LSV2** (DIN 66019 Basic Mode): Verbindungsaufbau (ENQ/DLE 0), Telegramme mit DLE-Transparenz und konfigurierbarer BCC, abwechselnde Quittungen, NAK-Wiederholung, WACK, RVI und EOT. Telegrammaufbau, Zeitgrenzen und Wiederholungen kommen wie in Python aus dem Profil und bleiben unverifiziert.
- **Nachladebetrieb** über LSV2: Die CNC bestimmt das Tempo, das nächste Telegramm geht erst nach ihrer Quittung hinaus. Bei Abbruch wird, falls im Profil eingestellt, EOT gesendet.
- LSV2-Empfang mit Prüfsummenkontrolle und Größengrenze.
- Simulierte LSV2-CNC mit Fehlerbildern: NAK, verlorene Quittung, WACK, EOT, Trennung, nicht bereit, fehlerhafte BCC.
- **RFC 2217** (Telnet-COM-Port-Steuerung) für Netzwerkadapter: Baudrate und Datenformat werden am Adapter gesetzt, die Modemleitungen gemeldet. Unterstützt der Adapter RFC 2217 nicht, erscheint eine klare Meldung.
- Kommandozeile: `--drip` (Nachladebetrieb) und `--rfc2217 HOST:PORT`. Ein LSV2-Profil überträgt automatisch über LSV2.
- Gleichwertigkeitstest um 14 LSV2-Szenarien erweitert: Gesendete und empfangene Bytes, Zustand, Daten und Dauer stimmen mit Python überein. Zufallsfälle und LSV2-Szenarien ergeben 0 Abweichungen.

## [Rust 0.8.0-alpha.1] – 2026-11-26

Beginn des Neubaus in Rust (Verzeichnis `rust/`, siehe `rust/README.md`). Die Python-Version bleibt die Anwendung mit Oberfläche.

### Hinzugefügt
- Kernbibliothek `deckellink-core` (Etappe 1). Enthält: Profile im gleichen JSON-Format mit derselben Prüfung und denselben Sicherheitshinweisen, NC-Prüfung und -Aufbereitung (EOT, M30/M2), Ports (seriell, TCP-Netzwerkadapter), simulierte CNC, Loopback, Senden und Empfangen.
- Kommandozeile `deckellink-cli` (`check`, `prepare`, `ports`, `send`, `receive`). Reales Senden nur nach getippter Bestätigung `SENDEN`.
- Stabilität: `unsafe` sowie `unwrap`/`panic`/ungeprüfte Indizes per Lint verboten, Überlaufprüfung auch im Release-Build, Eigenschaftstests mit Zufallsdaten, CI unter Linux und Windows (Windows-`.exe` als Artefakt).
- Gleichwertigkeitstest `tools/rust_parity.py`: Python und Rust liefern für 3000 Zufallsfälle identische Ergebnisse.

### Behoben (Python)
- Meldung „Sehr große Datei“: Das Komma im Satz wurde fälschlich durch einen Punkt ersetzt („215 Bytes. Grenze …“). Gefunden durch den Gleichwertigkeitstest.

## [0.7.0] – 2026-11-26

**Nur gegen den Simulator getestet.**

### Hinzugefügt
- **Steuerungsmenüs im Simulator nachgebildet:** Menüstruktur der DIALOG 11 mit Hauptbetriebsarten 1/2/3, Unterbetriebsarten (z. B. 21 TESTLAUF › 211 › 2117 START/STOP, 38 › 387 DATEN-TRANSFER), Hilfsbetriebsarten MODE, INFO, HELP (Menüstruktur), EDIT (Suchen/Ersetzen/Kopieren/Löschen/Schieben), GRAF und DIA (Dialogeingabe von Wegen und Zyklen). Dazu Bedienfeld ZYKLUS-START/STOP und EINZELSATZ, Menüpfad in der Betriebsartenanzeige, PRESET, FAHREN, SCHNITTDATEN-Rechner, Programmanwahl mit Satzvorlauf und Notizen. Nicht nachgebildete Maschinenfunktionen erscheinen grau mit Erklärung.
- **Programm- und Werkzeugverwaltung** (Seite 9): Programme, Makros und Werkzeugdateien mit Versionen, Wiederherstellen, Papierkorb, Programmnummer, Werkzeugprüfung und „zuletzt gesendet“; Bearbeiten im Simulator mit Speichern als neue Version; Werkzeugtabelle (speist den Simulator) mit Sicherung; Werkzeugdatei aus Vorlage (als unverifiziert gekennzeichnet).
- **Senden und Nachladebetrieb (LSV2) direkt aus der Programmverwaltung** – weiterhin mit Prüfung und Bestätigung; bei Werkzeugdateien zusätzliche Hinweise im Bestätigungsdialog.
- **Übertragung mitverfolgen:** Ein geöffnetes Simulatorfenster zeigt beim Senden/Nachladen den übertragenen Stand (ausdrücklich nicht die Maschinenposition).
- Dokumentation `docs/LIBRARY.md`, `docs/SIMULATOR.md` erweitert.

## [0.6.0] – 2026-11-25

**Der Simulator ist eine reine PC-Darstellung ohne Maschinenverbindung.** Seine Sprachbasis sind die DECKEL-Trainingsunterlagen zur DIALOG 11 (Module 3–14, nicht im Repository).

### Hinzugefügt
- **DIALOG-11-Simulator (Grafik, offline)** unter *Werkzeuge* (Strg+G): Interpreter für die DIALOG-11-Programmiersprache mit Grafik (XY, XZ, YZ, 3D) und einer Bedienung im Stil der Steuerung: Betriebsarten 1/2/3, Softkeys F1–F8, Start/Einzelsatz/Halt, Zeitleiste, Tempo 1×–1000×, Istwert/Restweg, Modalliste, Meldungen, Werkzeug-/Nullpunkt-/Parametertabellen, Befehlsübersicht und Demoprogramm.
- Ausgewertet werden `G0` (Knickbahn, `G0.1`, `G0.2`), `G1`, `G2`/`G3` (Mittelpunkt, Radius, `G9` polar, Vollkreis, Schraubenlinie), Polarkoordinaten `PX PY PW PL`, `G17`–`G19`, `G40`–`G42` mit `G45`–`G47`, `G51`/`G53`–`G56` mit Drehung, `G58`, `G59`, Zyklen `G81`–`G86`, `G87.1`–`G87.5`, `G87.9`, `G89.1`/`G89.2`, Unterprogramme/Makros, `L`-Wiederholungen und -Sprünge, Parameter mit Rechenfunktionen, `P..!` und `IF … THEN … ELSE`.
- Bearbeitete Programme lassen sich nur als **neue** Datei speichern; die Originaldatei bleibt unverändert.
- Dokumentation `docs/SIMULATOR.md` mit allen Vereinfachungen. `docs/DIALOG11.md` ergänzt um die Angaben aus Modul 14 (KONFIG I/O mit bis zu 19200 Baud, DATEN-TRANSFER, Parallel-, Nachlade- und DNC-Betrieb).

## [0.5.1] – 2026-11-20

**Nur gegen den Simulator getestet.** Grundlage der Änderungen ist eine echte Parameterausgabe einer FP2A (nicht im Repository enthalten).

### Behoben
- **EOT am Dateiende:** Von der DIALOG 11 ausgegebene Dateien enden mit `EOT` (0x04). Bisher wurde das als unzulässiges Steuerzeichen gemeldet und das Senden gesperrt. Jetzt Hinweis statt Fehler; `EOT` wird standardmäßig mitgesendet (`transfer.send_eot_trailer`). Bei LSV2 ersetzt das Protokoll-`EOT` das Datei-`EOT`.
- **Empfang endet bei EOT** (`receive.end_on_eot`), auch ohne `M30`; ein direkt auf `M30` folgendes `EOT` wird mit übernommen, andere Daten danach weiterhin nicht.

### Hinzugefügt
- **`M2` als zusätzliches Programmende** (Profil `M30,M2`; mehrere Alternativen kommagetrennt, `M2` erkennt auch `M02`).
- **Parameterdatei-Struktur:** Erkennung über Kopfgruppe `%MPG00`/`%MDG00 (KOPF)`; Prüfung von Gruppen, Zeilenformat, Gruppenende `?` und Prüfsummenzeile. Anzeige von Format, Softwarestand, Maschinentyp und -nummer.
- **Schreibsperre bei geänderter Gruppe mit alter Prüfsumme** (Prüfsummenverfahren unbekannt, wird nicht berechnet).
- **Schreibsperre bei abweichendem Softwarestand, Maschinennummer oder Format** gegenüber der aktuellen Sicherung.
- Simulator-Parameter im beobachteten Format (eindeutig als `SIMULATION` gekennzeichnet).

## [0.5.0] – 2026-11-19

**Nur gegen den Simulator getestet.**

### Hinzugefügt
- **Datenformat ermitteln (nur Mitlesen):** Parität/Datenbits werden aus Daten der CNC geschätzt (Port als 8N1, es wird nichts gesendet); Ergebnis als Profilkopie übernehmbar. Mitschnitte werden in `raw/` abgelegt.
- **Aufzeichnung abspielen:** Simulator-Szenario, das echte Rohdaten (z. B. nach dem ersten Empfang) wiedergibt.
- **Inbetriebnahme-Assistent:** Schritte der Inbetriebnahme mit Status/Notiz je Profil, Protokoll-Export (Markdown), „als verifiziert markieren" erst nach allen Pflichtschritten und mit Prüfername (Standardprofile bleiben unverändert). Echte Loopback-/Empfangs-/Format-Ergebnisse haken die Schritte automatisch ab (nie im Simulator).
- **Profile exportieren/importieren** (JSON, mit Prüfung; ID-Konflikte erhalten neue ID).
- **Menüleiste:** Datei (Öffnen, zuletzt geöffnet, Beenden), Ansicht (Schriftgröße), Werkzeuge, Hilfe (eingebautes Handbuch F1, Über).
- Eingebautes Handbuch: alle Dokumente werden mit Programm und Installer ausgeliefert.
- NC-Dateien per Drag & Drop oder als Startparameter laden (es wird nie automatisch gesendet); optional „Öffnen mit" für `.nc` im Installer.
- Schriftgröße 80–200 % (Strg + / Strg - / Strg 0).

### Behoben
- Fenster passt auf kleine Bildschirme (Mindestbreite vorher ca. 1350 Pixel); Seiten scrollen bei Bedarf.
- Unerwartete Programmfehler werden jetzt als Meldung angezeigt (zuvor nur im Log).
- Nur noch eine DeckelLink-Instanz pro Datenordner (verhindert Konflikte am Anschluss).
- Installer enthielt README/Lizenz/CHANGELOG nicht.

### Geändert
- GitHub-Actions auf aktuelle Versionen (checkout v7, setup-python v7, upload-artifact v7, download-artifact v8, action-gh-release v3).

## [0.4.1] – 2026-11-18

### Behoben
- Darstellung bei dunklem Windows-Farbschema: Beschriftungen und Knöpfe waren unsichtbar (helle Schrift auf hellem Grund), Listen und Textfelder schwarz. DeckelLink verwendet jetzt unabhängig vom System-Farbschema ein festes helles Design (Qt-Stil „Fusion" mit eigener Farbpalette).

## [0.4.0] – 2026-11-18

Erster veröffentlichter Stand (Vorabversion). **Nur gegen den Simulator getestet – keine reale DIALOG 11 geprüft.**

### Hinzugefügt
- Windows-Installer (Inno Setup): Installation ohne Administratorrechte, Startmenü-Einträge (normal und Simulationsmodus), optionales Desktop-Symbol, Deinstallation ohne Löschen der Benutzerdaten; portable ZIP-Version und SHA-256-Prüfsummen.
- Unterstützung für RS-232/Ethernet-Adapter: Verbindungsart TCP-Rohdaten (TCP-Server-Modus) und RFC 2217, wählbar in den Einstellungen; virtuelle COM-Ports von Hersteller-Treibern weiterhin als COM-Port.
- Verständliche Fehlermeldungen für nicht erreichbare Adapter und unpassende Einstellungen (CTS-Prüfung bei TCP-Rohdaten).
- Tests gegen einen lokalen TCP-Testserver (Senden/Empfangen, auch über die GUI).

### Bewusst nicht umgesetzt
- Fernsteuerung der Maschine (Programmstart, Achsbewegung, Betriebsartenwahl, Befehls-Terminal) – siehe `docs/SAFETY.md`.

## [0.3.0] – 2026-11-18

**Nur gegen den Simulator getestet.**

### Hinzugefügt
- Seite „Maschinenparameter": Auslesen als versionierte Sicherung (SHA-256, Rohdaten, Metadaten), Vergleich (Diff), Schreiben einer Parameterdatei in die an der CNC freigegebene Parametereingabe – über Klartext oder LSV2.
- Schreibschutz: Profilfreigabe `parameters.allow_write` (Standard aus), Freischaltung nur pro Sitzung, aktuelle Sicherung (≤ 60 min, gleiches Profil/Anschluss), Prüfung und Diff, getippte Bestätigung, automatische Kontrolle beim erneuten Auslesen.
- Profilabschnitt `parameters` (optional) und Reiter im Profil-Editor; Dokumentation `docs/PARAMETERS.md`.

### Nicht enthalten
- Fernbefehle zum Lesen/Ändern einzelner Parameter (Format/Befehle der DIALOG 11 nicht dokumentiert).

## [0.2.0] – 2026-11-18

**Nur gegen den Simulator getestet.**

### Hinzugefügt
- LSV2-Protokoll (DIN-66019-Basisverfahren): Verbindungsaufbau mit ENQ/DLE 0, Telegramme `DLE STX … DLE ETX` + BCC mit DLE-Transparenz, alternierende Quittungen, NAK-Wiederholung, ENQ-Nachfrage bei verlorener Quittung, WACK, EOT/RVI.
- NC-Nachladebetrieb (Drip-Feed) über LSV2, durch die Quittungen der CNC getaktet; eigener Zustand, Warnhinweis mit Pflichtbestätigung, Windows-Standby-Sperre.
- Senden und Empfangen über LSV2.
- Profilabschnitt `protocol` (optional, rückwärtskompatibel) und Profil `dialog11_lsv2_7e1` (nicht verifiziert); Reiter „Protokoll (LSV2)" im Profil-Editor.
- Simulierte LSV2-CNC mit Satzpuffer und 8 LSV2-Szenarien.
- Steuerzeichen im Terminal lesbar (`<ENQ>`, `<DLE>`, `<STX>` …).

### Geändert
- Drip-Feed ist nicht mehr Nichtziel; siehe `docs/DIALOG11.md` und `docs/SAFETY.md`.

## [0.1.0] – 2026-11-18

Erste Version. **Nur gegen den Simulator getestet – keine Verbindung zu einer realen DIALOG 11 geprüft.**

### Hinzugefügt
- Senden von NC-Programmen mit Zustandsautomat (Idle → Validating → Ready → OpeningPort → WaitingForHandshake → Sending → Finishing → Completed/Cancelled/Failed), Fortschritt, Abbruch, Timeouts.
- Empfang mit Endsequenz- und Inaktivitätserkennung, Größenlimit, ASCII/HEX-Vorschau, Archivierung mit Metadaten und SHA-256.
- Getrennte NC-Analyse (Info/Warnung/Fehler) und Transformation; Originaldateien bleiben unverändert.
- Zwei unverifizierte DIALOG-11-Profile (7N1 RTS/CTS, 7E1 ohne Handshake), Profil-Editor, Validierung, Kopie statt Überschreiben.
- Simulator mit 15 Szenarien, Loopback-Transport und Loopback-Test-Assistent.
- Terminal (ASCII/HEX/kombiniert), Diagnoseseite mit Modemleitungen, Diagnosepaket-Export.
- Rotierende Logs, Backups, platformdirs-Benutzerverzeichnisse.
- PySide6-GUI (Deutsch) mit deutlich gekennzeichnetem Simulations-/Realbetrieb.
- PyInstaller-Onedir-Build, GitHub-Actions-Workflows für CI und Windows-Build.
