# Programm- und Werkzeugverwaltung

Seite **9 Programmverwaltung** (auch über *Werkzeuge → Programm- und Werkzeugverwaltung*). Sie verwaltet Programme, Makros und Werkzeugdateien **auf dem PC**. An die Maschine geht eine Datei nur über die Seite *Übertragen* – mit der üblichen Prüfung und der Bestätigung unmittelbar vor dem Transfer.

## Programme

| Funktion | Wirkung |
|---|---|
| Importieren … | Kopiert Dateien in die Programmverwaltung (Originale bleiben unverändert, gleiche Namen erhalten `_001` usw.). Werkzeugaufrufe `T..`/`TT..` werden erkannt. |
| Angaben speichern | Name, Art (Hauptprogramm, Makro, Werkzeugdatei, Sonstige), Programmnummer an der Steuerung, Beschreibung |
| Neue Version aus Datei … | Ersetzt den Inhalt; der bisherige Stand wird vorher unter `versions/` gesichert. |
| Version wiederherstellen | Holt eine frühere Version zurück – ebenfalls als neue Version, nichts geht verloren. |
| Im Simulator bearbeiten | Öffnet den DIALOG-11-Simulator in *3 PROGRAMM*; „In Programmverwaltung speichern“ legt eine neue Version an. |
| Im Simulator ansehen | Grafik und Testlauf |
| Zum Senden laden | Lädt die Datei auf der Seite *Übertragen* (dort Prüfung, Senden mit Bestätigung). |
| Nachladebetrieb (LSV2) … | Lädt die Datei und startet den Nachladebetrieb – nur mit LSV2-Profil, mit eigener Bestätigung. Die Bearbeitung startet ausschließlich der Bediener an der CNC. |
| In Papierkorb | Verschiebt Datei, Angaben und Versionen nach `deleted/` – nichts wird endgültig gelöscht. |

Die **Werkzeugprüfung** zeigt, ob alle im Programm aufgerufenen Werkzeuge in der Werkzeugtabelle stehen. Nach einem erfolgreichen Senden wird „Zuletzt gesendet“ mit Zeit und Art (*Simulator* oder *real*) eingetragen.

Ablage: `<Datenordner>/library/` (`<Name>.nc` + `<Name>.json`, `versions/`, `deleted/`).

## Werkzeuge

Die Werkzeugtabelle (Nummer, Bezeichnung, Typ, Durchmesser, Länge, Schneiden, F, S, Bemerkung) liegt in `<Datenordner>/tools.json`; vor jedem Speichern wird eine Sicherung angelegt. Sie wird verwendet

- vom **Simulator** (Radius = Durchmesser/2 für Bahnkorrektur und Zyklen),
- für die **Werkzeugprüfung** der Programme.

### Werkzeugverwaltung mit 3D-Ansicht (Rust-Version)

Die Seite **2 Werkzeuge** der Rust-Version zeigt links die Werkzeugliste, in der Mitte die Eingabemaske und rechts eine 3D-Ansicht mit den Werkzeugdaten.

- **Werkzeugarten:** Schaftfräser, Radiusfräser (Kugel), Torusfräser, Fasenfräser, Planfräser/Messerkopf, Nutenfräser, T-Nutenfräser, Gewindefräser, Spiralbohrer, NC-Anbohrer/Zentrierer, Senker, Gewindebohrer, Reibahle, Ausdrehkopf.
- **Zusätzliche Angaben:** Halter, Schaft-Ø, Schneidenlänge, Auskraglänge, Eckenradius (Torusfräser), Spitzenwinkel (Bohrer, Anbohrer, Senker, Fasenfräser).
- **3D-Ansicht:** Ziehen dreht, das Mausrad zoomt, ein Doppelklick setzt die Ansicht zurück. „nur Werkzeug“ blendet den Halter aus. Maßlinien zeigen A, Auskragung, Schneidenlänge, L und Ø.
- **Berechnet:** L = A + Auskraglänge (Taste neben dem Feld *Länge L* übernimmt den Wert), Schnittgeschwindigkeit vc = π·D·S/1000, Vorschub je Schneide fz = F/(S·z).
- Halter und Geometrie dienen nur der Darstellung. Werkzeugprüfung, Simulator und Werkzeugdatei nutzen weiterhin Nummer, Ø und L.

**SK40-Halter** (Taste F7 *SK40-HALTER*): 14 Vorlagen (Spannzangenfutter, Weldon, Hydro-Dehnspannfutter, Schrumpffutter, Aufsteckfräserdorn, Bohrfutter, Gewindeschneidfutter). Mit F4 werden sie als eigene Haltertabelle `<Datenordner>/holders.json` gespeichert (vorher Sicherung). Genormt ist nur der Steilkegel SK40 (7:24, Nenndurchmesser 44,45 mm). Ausspannlänge A (Kegel-Messebene bis Stirnfläche), Körper- und Nasen-Ø der Vorlagen sind typische Werte – bitte an den eigenen Haltern nachmessen und anpassen. Die Darstellung ist schematisch.

## Werkzeugdaten an die Maschine

> **Das Format, in dem die DIALOG 11 Werkzeugdaten ein- und ausgibt, ist nicht bekannt.** DeckelLink erfindet keines.

Empfohlener Weg:

1. An der Steuerung die Werkzeugdatei ausgeben (Daten-Transfer), in DeckelLink auf der Seite *Empfangen* aufnehmen.
2. Die empfangene Datei in die Programmverwaltung importieren und die Art **Werkzeugdatei** wählen.
3. Diese Datei kann später **unverändert** zurückgesendet werden.

Optional kann unter *Werkzeuge* eine **Vorlage** (Kopfzeilen, eine Zeile je Werkzeug, Schlusszeilen; Platzhalter `{T} {NAME} {R} {D} {L} {Z} {F} {S} {TYP}`) hinterlegt werden – nur nach dem Muster einer echten, von der Steuerung ausgegebenen Datei. Daraus erzeugte Dateien sind als „Vorlage (nicht verifiziert)“ gekennzeichnet.

Beim Senden einer Werkzeugdatei zeigt der Bestätigungsdialog zusätzlich:

- dass Werkzeugdaten (Längen, Radien) an der Steuerung überschrieben werden und vor der Bearbeitung zu prüfen sind,
- bei Vorlagen-Dateien, dass das Format **nicht verifiziert** ist.

## Erweiterungen der Rust-Version

### Suche, Schlagworte und Freigabe

- Über der Liste: Suchfeld, Statusfilter und „im Programmtext“. Alle Suchwörter müssen vorkommen – in Name, Nummer, Beschreibung, Kunde, Teilenummer, Werkstoff, Schlagworten oder Status. „T5“ findet Programme mit dem Werkzeugaufruf T5.
- Reiter **Angaben**: Kunde, Teilenummer, Werkstoff, Schlagworte (durch Komma getrennt) und **Freigabe** (Entwurf, Eingefahren, Freigegeben) mit Notiz und Datum.
- Eine Freigabe gilt für genau den Programmstand, für den sie gesetzt wurde. Nach einer neuen Version (Import, Simulator, Wiederherstellen) gilt das Programm wieder als **Entwurf**.
- Vor dem Senden zeigt die Bestätigung einen Hinweis, wenn das Programm nicht freigegeben ist, ein Werkzeug fehlt oder eine Standzeit erreicht ist.

Ablage: `library/info/<Name>.json`; die bisherigen Angaben (`<Name>.json`) bleiben unverändert.

### Einrichteblatt

Reiter **Einrichteblatt**: Nullpunkt, Spannmittel, Rohteil, Bemerkungen, Fotos und die **Rüstliste** (Werkzeuge des Programms mit Art, Ø, L, Halter und Standzeit; fehlende Werkzeuge rot).

- Fotos (PNG, JPEG bis 20 MB) werden nach `library/files/<Name>/` kopiert; das Original bleibt unverändert. „entfernen“ verschiebt nach `removed/`.
- **Drucken (HTML)** schreibt das Blatt in den Export-Ordner (nie überschreibend) und öffnet es im Browser – von dort drucken oder als PDF speichern.
- **Gefertigt: n Stück → auf Standzeit buchen** simuliert das Programm und bucht die Schnittzeit je Werkzeug × Stückzahl.

### Versionsvergleich

Reiter **Versionen**: „vergleichen“ zeigt die frühere Version (links) und den aktuellen Stand (rechts) nebeneinander. Entfernte Zeilen sind rot, neue oder geänderte grün.

### Standzeit

- Werkzeugfeld **Standzeit-Grenze** (Minuten Schnittzeit, 0 = keine Überwachung).
- Die Einsatzzeit ist eine **Schätzung aus der Simulation** (Vorschub- und Eilgangwege je Werkzeug), keine gemessene Spindelzeit. Sie wird gebucht
  - automatisch nach einem vollständigen **realen** Nachladebetrieb: die gemessene Laufzeit, aufgeteilt nach dem Schnittzeitanteil der Werkzeuge;
  - über „Gefertigt … buchen“ im Einrichteblatt.
- Ab 80 % erscheint eine Warnung, ab 100 % ist das Werkzeug rot markiert.
- **Nachschliff eintragen** (Werkzeugdaten): neuer Ø wird übernommen, die Einsatzzeit beginnt bei 0, der Vorgang steht im Verlauf. Danach die Werkzeugtabelle speichern.

Ablage: `<Datenordner>/tool_usage.json`.

### Schnittdaten-Rechner

- Werkzeugfeld **Schneidstoff** (HSS, VHM, HM-Wendeplatte); unter der Eingabemaske Werkstoff wählen.
- S = vc · 1000 / (π · D); F = fz · z · S. Bei Gewindebohrern F = S · Steigung (für metrische Regelgewinde wird die Steigung vorgeschlagen).
- fz gilt bei Vollhartmetall/HSS für Ø 10 mm und wird mit D/10 skaliert (Faktor 0,3 bis 2); bei Wendeplatten unverändert.
- Reiter **Schnittdaten**: eigene Tabelle (`cutting_data.json`, Sicherung vor dem Speichern). Die mitgelieferten Zeilen sind **vorsichtige Lehrbuch-Startwerte, keine Herstellerangaben** – bitte durch die Werte des Werkzeugherstellers und eigene Erfahrung ersetzen.

### Datensicherung

Menü **Datei → Datensicherung erstellen …** schreibt den gesamten Datenordner (Programmverwaltung mit Versionen, Fotos und Angaben, Werkzeug-, Halter- und Schnittdatentabelle, Standzeiten, Laufzeiten, Steuerungsmeldungen, Empfangsarchiv, Parametersätze, Profile, Einstellungen) als eine ZIP-Datei, z. B. auf USB-Stick oder NAS. Ausgenommen sind die Ordner `backups`, `logs` und `raw`.

**Datei → Datensicherung wiederherstellen …** prüft die Datei, sichert vorher den aktuellen Stand als ZIP im Ordner `backups` und schreibt dann die Dateien der Sicherung zurück. Es wird nichts gelöscht. Danach beendet sich DeckelLink und muss neu gestartet werden.

### Werkzeuge im Simulator

Der DIALOG-11-Simulator zeichnet das aktive Werkzeug mit seiner Form aus der Werkzeugverwaltung (Art, Ø, Schneiden- und Auskraglänge, Spankammern) samt zugeordnetem SK40-Halter – in allen Ansichten und in der Live-Ansicht des Nachladebetriebs. Die Werkzeugachse ist Z, die Spitze liegt auf der programmierten Position; der Halter ist durchscheinend. Werkzeuge ohne Eintrag in der Werkzeugtabelle werden schematisch gezeichnet.

### Werkzeugaustausch mit CamCraft (Rust-Version)

Werkzeugseite → Reiter **CamCraft**. Der Ablauf hat vier Schritte:

1. **Aus CamCraft einlesen:** CamCraft-Export (`*.camtools`) wählen. Die Werkzeugnummer ist die Zahl vor dem „|“ im Namen (z. B. „11641 | Schruppfräser …“ → T11641). Übernommen werden Bezeichnung, Art, Ø, Schneidenlänge, Auskragung, Schaft-Ø, Schneiden, F/S, Schneidstoff, Bemerkungen und – wenn erkennbar – der SK40-Halter. Die Vorschau zeigt neu, geändert oder unverändert; danach „In Werkzeugtabelle übernehmen“ und mit F4 speichern. Bereits gemessene Längen L, Halterzuordnung und Standzeitdaten bleiben erhalten. Die CamCraft-Datei bleibt unverändert; eine Kopie liegt in `<Datenordner>/camcraft/`.
2. **An die DIALOG 11:** Werkzeugdatei aus der Vorlage erzeugen und über *Übertragen* (mit Bestätigung) senden. Das Format der Steuerung ist **nicht verifiziert** – die Vorlage nach einer echten, von der Steuerung ausgegebenen Werkzeugdatei einrichten.
3. **Gemessene Längen einlesen:** Längen an der Steuerung messen, Werkzeugdatei ausgeben, auf *Empfangen* aufnehmen. Im Reiter CamCraft die empfangene Datei wählen. Sie wird mit dem Zeilenmuster der Vorlage gelesen ({T} Nummer, {L} Länge, {R} Radius, {D} Durchmesser). Der Vergleich zeigt bisher → gemessen; „Längen übernehmen“ trägt sie in die Werkzeugtabelle ein (optional auch R).
4. **Zurück nach CamCraft:** schreibt eine **neue** CamCraft-Datei (vorhandene Dateien werden nie überschrieben). Nur die gemessenen Längen (optional Ø) werden eingetragen, alles andere bleibt wie exportiert:
   - Standard: Halter-Auskragung `holder.projection` = L − Messlänge `holder.gauge_len`; wahlweise `holder.projection` = L.
   - Werkzeuge ohne Halterangaben in CamCraft werden übersprungen, außer „fehlende Halterangaben ergänzen“ ist gewählt – dann werden Halter und Ausspannlänge A aus der DeckelLink-Haltertabelle eingetragen.
   - Die Bedeutung der CamCraft-Felder ist aus den Exportdateien abgeleitet und nicht verifiziert – vor dem ersten Rückschreiben an einem Werkzeug in CamCraft prüfen.

