# Maschinentest DeckelLink 0.10.0-alpha.12 an der FP2A

Ablauf für den nächsten Test an der Maschine. Die Schritte bauen aufeinander auf: Zuerst wird nur gelesen, danach mit Testnummern geschrieben, zum Schluss kommen die heiklen Punkte. Bitte bei jedem Schritt kurz notieren, ob er funktioniert hat, z. B. ✅ / ❌ und die angezeigte Meldung.

**Grundregeln**
- Schreibende Tests nur mit **freien Testnummern** (hier 30, 40, 50, 60, 61), nie mit echten Programmen.
- Vor allem anderen **„Alles sichern“** ausführen (Schritt 2).
- Hängt die Steuerung (Inhaltsverzeichnis zeigt Programmdaten, Aufträge laufen ins Leere), zuerst **„Steuerung freigeben“** drücken und notieren, ob das ohne Neustart hilft (Schritt 9).
- Am Ende den Ordner `%LOCALAPPDATA%\DeckelLink` als Zip schicken, wie beim letzten Mal. Darin liegen `logs`, `raw`, `backups` und `received`.

---

## 0 Vorbereitung

1. `DeckelLink-Rust-0.10.0-alpha.12-Setup-x64.exe` installieren und starten. Auf der Seite **Diagnose** sollte die Version 0.10.0-alpha.12 stehen.
2. **Einstellungen**:
   - Profil Normalbetrieb: *DIALOG 11 – DNC/LSV2 9600 7E1 (Gerät 6)*.
   - Profil Maschinenparameter: das Profil für Gerät 5 mit 4800 Baud, das beim letzten Mal funktioniert hat. Für Parameter verwendet DeckelLink immer RTS/CTS; das Kabel muss RTS und CTS durchverbinden.
   - Schnittstelle COM1.
3. An der CNC unter Datentransfer **DNC extern** wählen (Gerät 6).

## 1 Lesen: Inhaltsverzeichnis

1. Seite **CNC-Dateien** → **⟳ Aktualisieren**.
2. Erwartet: Links stehen die Programme, z. B. %10 und %20 vom letzten Test.

## 2 Lesen: Alles sichern

1. **Alles sichern** drücken.
2. Erwartet: Die Meldung „N Dateien gesichert: %10, %20, %TT …“ erscheint. Rechts wird der neue Ordner `backups\CNC_Sicherung_<Zeit>` angezeigt, darin `Programm_10.nc`, `Werkzeugtabelle.nc` usw.
3. Notieren, falls etwas als FEHLGESCHLAGEN gemeldet wird.

## 3 Lesen: Mit PC vergleichen

1. Rechts einen Ordner mit eigenen Programmen wählen, z. B. den Ordner „empfangen“.
2. **Mit PC vergleichen** drücken.
3. Erwartet: In beiden Listen stehen farbige Hinweise wie [gleich], [abweichend], [nur Steuerung] oder [nur PC]. Stimmt das mit dem überein, was du erwartest?

## 4 Lesen: Programmstruktur und Unterprogramme

1. %10 anklicken → **Struktur**. Notieren, was angezeigt wird. Die Rohdaten landen in `raw\Programmstruktur_10_…`.
2. Falls vorhanden: ein Programm **mit Unterprogrammen** anklicken → **Struktur**, danach per Doppelklick **holen**. Die geholte Datei brauche ich, um die Kopfzeilen der Unterprogramme zu sehen.

## 5 Lesen: Verlauf

1. %10 anklicken → **Verlauf**.
2. Erwartet: Eine Liste mit mehreren Fassungen erscheint. Zwei davon wählen und schauen, ob die Unterschiede angezeigt werden (oder „Kein Unterschied“).

## 6 Schreiben mit Testnummern (DNC extern)

Jeder Schritt fragt vorher nach einer Bestätigung. Nach jedem Schritt liest DeckelLink das Inhaltsverzeichnis neu.

| # | Aktion | Erwartet |
|---|---|---|
| 6.1 | %20 (Rest vom letzten Test) **löschen**, Nummer 20 eintippen | Sicherung gespeichert, „%20 gelöscht“, %20 verschwindet links |
| 6.2 | %10 **kopieren** nach %30 | „%10 nach %30 kopiert und geprüft“ |
| 6.3 | %30 **umbenennen** in %40, 30 eintippen | „%30 in %40 umbenannt (geprüft)“, %30 weg, %40 da |
| 6.4 | rechts eine Datei → **An Steuerung senden** als %50 | „%50 gesendet“ |
| 6.5 | rechts zwei Dateien ankreuzen → **Angekreuzte senden** als %60 und %61 | „2 von 2 Programmen gesendet und geprüft“ |
| 6.6 | eine schon vorhandene Nummer senden, z. B. noch einmal %50 | wird abgelehnt (die Steuerung überschreibt nicht), nichts verändert |
| 6.7 | zum Aufräumen %40, %50, %60 und %61 einzeln **löschen** | jeweils „gelöscht“ |

Nach 6.7 an der CNC selbst kontrollieren, dass %10 unverändert ist und die Testnummern weg sind.

**Wenn ein Schritt mit einer merkwürdigen Antwort scheitert** (z. B. „M RT“ auf Löschen):
1. Unter „Details für die Fehlersuche“ die **Pause vor jedem Auftrag** auf 4 s stellen.
2. Den Schritt wiederholen.
3. Notieren, ob es mit 4 s geht.

## 7 Werkzeugtabelle schreiben (heikel)

Nur machen, wenn Schritt 6 sauber lief.

1. Seite **Werkzeuge** → „Abgleich mit der Steuerung“ → **Von CNC lesen**.
2. Bei einem einzigen Werkzeug in DeckelLink eine kleine, harmlose Änderung machen, z. B. den Namen.
3. **DeckelLink → in CNC schreiben**, TT eintippen.
4. Erwartet: „Werkzeugtabelle geschrieben und geprüft.“
5. **An der Steuerung die Werkzeugtabelle kontrollieren.**
6. Danach den alten Zustand wiederherstellen: entweder die Änderung zurücknehmen und erneut schreiben, oder die Sicherung `Werkzeugtabelle_….nc` aus `backups\dnc_extern` zurücksenden.

## 8 DNC lokal: Senden PC → CNC mit anderer Programmnummer

Beim letzten Versuch kam hier Meldung 8215.

1. An der CNC **DNC lokal** wählen.
2. In DeckelLink die Seite **Senden PC → CNC** öffnen und eine Datei mit dem Kopf %10 laden.
3. An der CNC das Einlesen als **%99** starten.
4. Erwartet: Im Protokoll steht „Programmnummer %10 → %99 angepasst“, und das Einlesen läuft ohne Meldung 8215 durch.
5. Danach %99 an der CNC kontrollieren und löschen.

## 9 Steuerung freigeben (nur bei Bedarf)

Hängt die Steuerung irgendwann, zuerst **Steuerung freigeben** drücken (Seite CNC-Dateien) und danach **Aktualisieren**. Notieren, ob das den Neustart erspart.

## 10 Maschinenparameter lesen (Gerät 5)

1. In den Einstellungen bleibt das Parameter-Profil für Gerät 5 / 4800 Baud gewählt.
2. Seite **Parameter** → Auslesen. An der CNC die Ausgabe starten wie beim letzten Mal.
3. Erwartet: Bei „Prüfsummen“ steht **„23 von 23 Gruppen in Ordnung“**.

**Parameter schreiben bitte morgen noch nicht testen.** Das machen wir erst, wenn alles andere stabil läuft, und mit einem eigenen, vorsichtigen Ablauf.

## 11 Makroprogramme (Information für mich)

1. An der CNC nachsehen, wie ein Makroprogramm zum Auslesen eingegeben wird (BEFEHLE-Zeile). Bitte genau aufschreiben, z. B. Makro 4.
2. Falls möglich: ein Makro per **DNC lokal** über **Empfangen CNC → PC** auslesen. Die Datei und das Protokoll sind im Zip enthalten.

## 12 Nachladebetrieb (optional, nur mit sicherem Aufbau)

Nur testen, wenn ein sicherer Probelauf möglich ist:
- Z weit über dem Werkstück, Vorschub-Override auf 0 bzw. Probelauf.
- Die Bearbeitung startet der Bediener an der Maschine, nie DeckelLink.

Ablauf:
1. Eine kleine Datei auf der Seite **Senden PC → CNC** laden und mit **NACHLADEN** bestätigen.
2. An der CNC den Nachladebetrieb starten.
3. Erwartet: Die Datei läuft blockweise durch, DeckelLink zeigt den Fortschritt.

---

## Was ich danach brauche

1. Den Ordner `%LOCALAPPDATA%\DeckelLink` als Zip.
2. Deine Notizen je Schritt, also ✅ / ❌ und die angezeigte Meldung.
3. Die Angaben zu Makros (Schritt 11) und, falls vorhanden, das geholte Programm mit Unterprogrammen (Schritt 4).
