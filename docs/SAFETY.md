# Sicherheitskonzept

DeckelLink ist ein Werkzeug für eine industrielle Maschinenumgebung. Es überträgt **ausschließlich NC-Textdaten**.

## Was DeckelLink nie tut
- keinen CNC-Zyklus und keine Programmausführung starten oder freigeben,
- keine Achsen bewegen, keine Maschinenmodi umschalten,
- Maschinenparameter aus eigenem Antrieb ändern oder Fernbefehle zum Lesen/Ändern von Parametern senden (Parameter werden nur als Datei in eine an der CNC freigegebene Parametereingabe übertragen),
- keine sicherheitsrelevanten Maschinenfunktionen ansteuern,
- keine Ausführungsbefehle an die CNC senden (das Terminal ist reine Anzeige),
- nicht automatisch senden – weder beim Start noch nach Dateiauswahl,
- im Nachladebetrieb die Bearbeitung starten (sie liefert nur Sätze, die die CNC per Quittung anfordert),
- Originaldateien verändern oder Dateien stillschweigend überschreiben,
- behaupten, ein Programm sei fertigungssicher.

### Warum keine Fernsteuerung?
Programmstart, Achsbewegungen, Betriebsartenwahl oder ein frei beschreibbares Befehls-Terminal sind bewusst nicht enthalten:
- Für die DIALOG 11 ist keine Fernsteuerschnittstelle über V.24 dokumentiert. Befehle müssten erfunden werden – unbekannte Zeichenfolgen an eine Werkzeugmaschine zu senden, ist nicht beherrschbar.
- Bewegungen und Programmstarts setzen Anwesenheit und Sicht des Bedieners, Zustimmtaster und erreichbaren NOT-HALT an der Maschine voraus. Eine Fernsteuerung über eine serielle oder Netzwerkverbindung würde dieses Sicherheitskonzept umgehen und wäre eine wesentliche Veränderung der Maschine mit neuer Risikobeurteilung (Maschinenrichtlinie 2006/42/EG bzw. Maschinenverordnung (EU) 2023/1230).

## Schutzmaßnahmen in der Software
| Maßnahme | Umsetzung |
|---|---|
| Simulationsmodus als Standard | Erster Start im Simulator; gelb-schwarzes Banner; Realbetrieb rot gekennzeichnet |
| Bestätigung unmittelbar vor jedem Transfer | Dialog mit Datei, Profil, Port, Datenformat; Standardknopf „Abbrechen" |
| Sicherheitshinweis beim realen Transfer | Abschaltbar, in den Einstellungen wieder aktivierbar |
| Prüfung vor dem Senden | Fehler sperren; Warnungen müssen bestätigt werden |
| Original bleibt unverändert | Transformation erzeugt separate Daten |
| Kein stilles Überschreiben | exklusives Anlegen, `_001`-Namensschema, Backup vor Ersetzen |
| Abbruch jederzeit | Abbrechen-Knopf/Esc, kooperativ, Port wird kontrolliert geschlossen |
| Werkzeugdateien | Kein erfundenes Format; Senden nur über die normale Bestätigung mit zusätzlichem Hinweis „Werkzeugdaten werden überschrieben“ bzw. „Vorlage nicht verifiziert“ |
| Programmverwaltung | Versionen statt Überschreiben, Papierkorb statt Löschen; Senden/Nachladen nur über die Seite *Übertragen* |
| DIALOG-11-Simulator (Grafik) | Rein lokale Berechnung ohne Zugriff auf Port oder Transport-Schicht; „Handfahren" bewegt nur das Werkzeug in der Grafik; gelbes SIMULATION-Band; Speichern nur als neue Datei |
| Unvollständige Empfänge | Ablage in `failed/`, Kennzeichnung „UNVOLLSTÄNDIG" |
| M30/M82 | nie automatisch; nur per Profil und ausdrücklicher Bestätigung |
| Datenschutz in Logs | keine NC-Inhalte im Standardlog; Rohdatenlog nur nach Aktivierung |

## DNC lokal (Gerät 6, ab 0.10.0-alpha.7)

Mit einem LSV2-Profil arbeitet DeckelLink nach dem DNC-Protokoll des Steuerungshandbuchs 3. Den Anstoß gibt immer der Bediener an der CNC (`TDPP` zum Einlesen/Nachladen, `RDPP` zum Auslesen). DeckelLink beantwortet `TDPP` nur, wenn eine Datei auf dem PC unmittelbar vorher ausgewählt und bestätigt wurde, und überträgt sie genau einmal. Kommt `TDPP`, während DeckelLink nur empfangsbereit ist, hält DeckelLink die Anforderung höchstens 20 s offen und zeigt die Bestätigung mit der passenden Datei; gesendet wird erst nach dem Klick des Bedieners. Ohne Bestätigung antwortet DeckelLink mit `TDPPF ` (nicht bereit). Abbruch am PC sendet `T BD` (höchstens 10 s Versuch).

### DNC extern (seit 0.10.0-alpha.9, Entscheidung des Benutzers vom 03.12.2026)

Wählt der Bediener an der CNC „DNC extern“, kann DeckelLink auf der Seite **CNC-Dateien** (Startseite) einzelne Aufträge auslösen – ausschließlich die vier Datenaufträge des Steuerungshandbuchs 3: Inhaltsverzeichnis holen (`PTCD`/`PTPD`), Programm holen (`PTPP`), Programm senden (`PRPP`), Programm löschen (`R CL`). Einen Start- oder Steuerbefehl gibt es dort nicht, und DeckelLink sendet keinen.
- Jeder Auftrag wird einzeln ausgelöst und unmittelbar davor bestätigt.
- Senden: nur die auf der Seite „Senden PC → CNC“ geladene Datei, nur Programmnummern. Die Steuerung überschreibt laut Handbuch kein vorhandenes Programm.
- Löschen: nur einzelne Programmnummern, Bestätigung durch Eintippen der Nummer. DeckelLink holt das Programm vorher und speichert es als Sicherung (`backups/dnc_extern/`); nur wenn die Sicherung vollständig gespeichert ist, folgt der Löschauftrag.
- Lesen (Inhaltsverzeichnis, Programm holen) startet per Klick; alles, was die Steuerung verändert, öffnet vorher eine Bestätigung.
- Kopieren: holen (Sicherung) → Kopf und Prüfsummen auf die neue Nummer anpassen → senden → zurücklesen und vergleichen.
- Umbenennen: wie Kopieren; die alte Nummer wird erst gelöscht, wenn die neue zurückgelesen identisch ist. Bestätigung durch Eintippen der alten Nummer.
- Werkzeugtabelle (Seite Werkzeuge → Abgleich mit der Steuerung): „In CNC schreiben“ nur nach Eintippen von TT. Ablauf: `%TT` sichern → senden; lehnt die Steuerung ab (vorhanden), alte Tabelle löschen und erneut senden; wird die neue nicht angenommen, schreibt DeckelLink die Sicherung zurück. Danach zurücklesen und vergleichen. Für Werkzeuge, die DeckelLink kennt, schreibt es alle Werte der Werkzeugseite (M/I, R, L, Name, FE, FEU, FZ, FZU, S, Versatz X/Y/Z). Unbekannte Angaben in einer Zeile und Werkzeuge, die nur in der Steuerung stehen, bleiben unverändert. Vor dem Schreiben zeigt der Abgleich jede Änderung.
- Maschinenparameter werden nie über DNC extern gelesen oder geändert (Kennungen mit `MP` werden abgelehnt).

## Nachladebetrieb (LSV2)

Im Nachladebetrieb arbeitet die Maschine, während Daten übertragen werden. Zusätzliche Maßnahmen:

| Maßnahme | Umsetzung |
|---|---|
| Nur mit LSV2-Profil | Schaltfläche „Nachladebetrieb (LSV2)" erscheint nur bei aktivem LSV2-Profil |
| Eigener Warnhinweis + Pflichtbestätigung | Starten erst nach Ankreuzen „Maschine muss bei Störungen an der CNC angehalten werden" (auch im Simulator) |
| CNC bestimmt das Tempo | nächstes Telegramm erst nach Quittung der Steuerung |
| Kein Standby | Windows-Energiesparmodus wird während des Nachladebetriebs unterdrückt |
| Abbruch | sendet EOT (konfigurierbar); **hält die Maschine nicht an** |

> Ein Abbruch in DeckelLink, ein Kabel- oder PC-Fehler unterbricht nur die Datenzufuhr. Die Maschine wird dadurch nicht sicher angehalten – das muss an der Steuerung geschehen.

## Maschinenparameter

Rust-Version (Entscheidungen des Benutzers vom 08.12.2026): Schreiben braucht eine Datei, deren Inhalt grob wie Parameter aussieht (Dateiart egal), und **eine** Bestätigung im Fenster. Eine Sicherung ist freiwillig; gibt es eine derselben Maschine, zeigt das Fenster den Vergleich und Abweichungen als Hinweis. Ohne Sicherung gibt es keinen Rückweg. Prüfsummen und EOT ergänzt DeckelLink auf einer Kopie. Danach Kontrolle durch erneutes Auslesen empfohlen. Die Python-Version behält ihre bisherigen Sperren (Details: [PARAMETERS.md](PARAMETERS.md)). Die Parametereingabe muss an der CNC durch eine berechtigte Person freigegeben werden – DeckelLink kann sie nicht freischalten.

## Sicherheitshinweis (Wortlaut)

> DeckelLink überträgt NC-Textdaten. Die Software prüft nicht, ob ein Programm geometrisch, technologisch oder maschinensicher ist. Prüfen Sie das Programm vollständig an der CNC und führen Sie den ersten Test ohne Werkstück beziehungsweise nach den betrieblichen Sicherheitsvorgaben durch.

## Verantwortung des Betreibers
Die Prüfung und Freigabe jedes Programms an der Maschine, die Einhaltung der Betriebsanweisungen und die Inbetriebnahme der Schnittstelle (siehe [COMMISSIONING.md](COMMISSIONING.md)) liegen beim Betreiber. Die Software wird ohne Gewährleistung bereitgestellt (MIT-Lizenz).

## Debug-Mitschnitt (Rust, ab 0.10.0-alpha.3)

Der Debug-Mitschnitt auf Seite 7 (Terminal / Mitschnitt) dient nur der Inbetriebnahme. In den Tests „nur zuhören“ sendet DeckelLink nichts. In den Tests „mit Quittungen“ sendet DeckelLink ausschließlich die LSV2-Verbindungsquittungen `DLE 0` (auf `ENQ`) und abwechselnd `DLE 1`/`DLE 0` (auf ein empfangenes Telegramm) – niemals Programme, Telegramme mit Text, `ENQ`, Befehle oder Anforderungen. Auch im Test „DNC extern“ gibt es keinen Zugriff auf den Programmspeicher der Steuerung; es wird nur aufgezeichnet, was die CNC von sich aus sendet.
