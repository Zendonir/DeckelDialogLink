# Werkzeuge und CamCraft (Rust-Version)

Seite **5 Werkzeuge**. Sie hat zwei Reiter: **Werkzeugtabelle** und **CamCraft**.

## Werkzeugtabelle

Liste links, Eingabemaske rechts: T-Nummer (bis 99999, z. B. TT11641), Bezeichnung, Werkzeugart, Ø, Länge L, Schneiden, Schneidenlänge, Auskragung, F, S, Bemerkung.

- F1 neu, F2 kopieren, F3 entfernen, F4 speichern (vorher wird eine Sicherung angelegt), F5 verwerfen.
- Ø (Radius = Ø/2) und L gehen in die Werkzeugdatei und in den Grafik-Simulator.
- Ablage: `<Datenordner>/tools.json`.

## Werkzeugdatei für die DIALOG 11

> **Das Format, in dem die DIALOG 11 Werkzeugdaten ein- und ausgibt, ist nicht bekannt.** DeckelLink erfindet keines.

Empfohlener Weg:

1. An der Steuerung die Werkzeugdatei ausgeben (Daten-Transfer), in DeckelLink auf Seite *1 Auslesen* aufnehmen.
2. Die Datei liegt danach unter *3 Empfangene Dateien* (zusätzlich die Rohbytes unter `raw/`).
3. Diese Datei kann später **unverändert** zurückgesendet werden.

Optional kann unter *Werkzeuge* eine **Vorlage** (Kopfzeilen, eine Zeile je Werkzeug, Schlusszeilen; Platzhalter `{T} {NAME} {R} {D} {L} {Z} {F} {S} {TYP}`) hinterlegt werden – nur nach dem Muster einer echten, von der Steuerung ausgegebenen Datei. Daraus erzeugte Dateien sind als „Vorlage (nicht verifiziert)“ gekennzeichnet.

Beim Senden einer Werkzeugdatei zeigt der Bestätigungsdialog zusätzlich:

- dass Werkzeugdaten (Längen, Radien) an der Steuerung überschrieben werden und vor der Bearbeitung zu prüfen sind,
- bei Vorlagen-Dateien, dass das Format **nicht verifiziert** ist.


In der Rust-Version gilt zusätzlich:
- **Werkzeugdatei erzeugen** (F6) schreibt die Datei aus der Vorlage als neue Datei in den Export-Ordner und lädt sie auf der Seite **2 Einlesen / Nachladen**. Gesendet wird erst nach der Bestätigung; der Dialog warnt, dass Werkzeugdaten in der Steuerung überschrieben werden.
- Dieselbe Vorlage wird zum **Einlesen** einer von der Steuerung ausgegebenen Werkzeugdatei verwendet (gemessene Längen, Reiter CamCraft, Schritt 3).

## Werkzeugaustausch mit CamCraft

Reiter **CamCraft**. Der Ablauf hat vier Schritte:

1. **Aus CamCraft einlesen:** CamCraft-Export (`*.camtools`) wählen. Die Werkzeugnummer ist die Zahl vor dem „|“ im Namen (z. B. „11641 | Schruppfräser …“ → T11641). Übernommen werden Bezeichnung, Art, Ø, Schneidenlänge, Auskragung, Schaft-Ø, Schneiden, F/S, Schneidstoff, Bemerkungen. Die Vorschau zeigt neu, geändert oder unverändert; danach „In Werkzeugtabelle übernehmen“ und mit F4 speichern. Bereits gemessene Längen L bleiben erhalten. Die CamCraft-Datei bleibt unverändert; eine Kopie liegt in `<Datenordner>/camcraft/`.
2. **An die DIALOG 11:** Werkzeugdatei aus der Vorlage erzeugen und über *Übertragen* (mit Bestätigung) senden. Das Format der Steuerung ist **nicht verifiziert** – die Vorlage nach einer echten, von der Steuerung ausgegebenen Werkzeugdatei einrichten.
3. **Gemessene Längen einlesen:** Längen an der Steuerung messen, Werkzeugdatei ausgeben, auf Seite *1 Auslesen* aufnehmen. Im Reiter CamCraft die empfangene Datei wählen. Sie wird mit dem Zeilenmuster der Vorlage gelesen ({T} Nummer, {L} Länge, {R} Radius, {D} Durchmesser). Der Vergleich zeigt bisher → gemessen; „Längen übernehmen“ trägt sie in die Werkzeugtabelle ein (optional auch R).
4. **Zurück nach CamCraft:** schreibt eine **neue** CamCraft-Datei (vorhandene Dateien werden nie überschrieben). Nur die gemessenen Längen (optional Ø) werden eingetragen, alles andere bleibt wie exportiert:
   - Standard: Halter-Auskragung `holder.projection` = L − Messlänge `holder.gauge_len`; wahlweise `holder.projection` = L.
   - Werkzeuge ohne Halterangaben (`holder`) in CamCraft werden übersprungen und in der Vorschau aufgeführt.
   - Die Bedeutung der CamCraft-Felder ist aus den Exportdateien abgeleitet und nicht verifiziert – vor dem ersten Rückschreiben an einem Werkzeug in CamCraft prüfen.
