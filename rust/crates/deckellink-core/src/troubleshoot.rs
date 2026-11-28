//! Guided troubleshooting ("geführte Störungssuche") for transfer problems.
//!
//! A small decision tree: questions with answers lead to a solution with concrete steps
//! and, where useful, a jump to the matching DeckelLink page. The content is DeckelLink's
//! own wording of `docs/TROUBLESHOOTING.md`; it names no DIALOG 11 properties beyond the
//! configurable profile settings and refers to the verification checklist for anything
//! unverified.

/// DeckelLink page or function a solution can jump to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuideAction {
    Settings,
    Diagnostics,
    Terminal,
    Parameters,
    MachineMessages,
    Log,
    Commissioning,
}

impl GuideAction {
    pub fn label(self) -> &'static str {
        match self {
            GuideAction::Settings => "Einstellungen öffnen",
            GuideAction::Diagnostics => "Diagnose öffnen",
            GuideAction::Terminal => "Terminal öffnen",
            GuideAction::Parameters => "Maschinenparameter öffnen",
            GuideAction::MachineMessages => "Steuerungsmeldungen öffnen",
            GuideAction::Log => "Protokoll öffnen",
            GuideAction::Commissioning => "Inbetriebnahme öffnen",
        }
    }
}

/// One node: a question (with answers) or a solution (with steps).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuideNode {
    pub id: &'static str,
    pub title: &'static str,
    pub text: &'static str,
    /// (answer, next node id); empty for a solution.
    pub answers: Vec<(&'static str, &'static str)>,
    /// Steps of a solution.
    pub steps: Vec<&'static str>,
    pub actions: Vec<GuideAction>,
}

impl GuideNode {
    pub fn is_solution(&self) -> bool {
        self.answers.is_empty()
    }
}

pub const START: &str = "start";

pub const FALLBACK: &str = "Hilft das nicht: Diagnose → Diagnosepaket exportieren und mit der Beschreibung des \
Ablaufs weitergeben. Nach einem Fehler während einer Übertragung immer zuerst den Zustand an der CNC prüfen.";

fn question(
    id: &'static str,
    title: &'static str,
    text: &'static str,
    answers: &[(&'static str, &'static str)],
) -> GuideNode {
    GuideNode { id, title, text, answers: answers.to_vec(), steps: Vec::new(), actions: Vec::new() }
}

fn solution(id: &'static str, title: &'static str, steps: &[&'static str], actions: &[GuideAction]) -> GuideNode {
    GuideNode { id, title, text: "", answers: Vec::new(), steps: steps.to_vec(), actions: actions.to_vec() }
}

/// The whole decision tree.
pub fn guide() -> Vec<GuideNode> {
    use GuideAction::*;
    vec![
        question(
            START,
            "Was ist das Problem?",
            "Wählen Sie, was zuletzt passiert ist. Die Fragen führen Schritt für Schritt zur wahrscheinlichen Ursache.",
            &[
                ("Port oder Netzwerkadapter lässt sich nicht öffnen", "port"),
                ("Senden startet nicht oder bleibt hängen", "send_hang"),
                ("Senden bricht mit Zeitüberschreitung ab", "sol_send_timeout"),
                ("Empfangene Zeichen sind verfälscht", "garbled"),
                ("Empfang endet nicht oder endet zu früh", "receive_end"),
                ("Nachladebetrieb (LSV2) läuft nicht", "lsv2"),
                ("Maschinenparameter lesen/schreiben klappt nicht", "params"),
                ("Beim Laden einer Datei meldet die Prüfung Fehler", "sol_check"),
                ("Die Steuerung zeigt eine Meldung", "sol_machine_message"),
            ],
        ),
        // ---- port
        question(
            "port",
            "Welche Verbindungsart ist eingestellt?",
            "Steht unter Einstellungen → Verbindung.",
            &[("Serieller COM-Port (auch USB-RS-232-Adapter)", "port_busy"), ("Netzwerkadapter (TCP / RFC 2217)", "sol_network")],
        ),
        question(
            "port_busy",
            "Meldet DeckelLink, dass der Anschluss belegt ist?",
            "",
            &[("Ja, „belegt“", "sol_port_busy"), ("Nein, andere Meldung", "port_listed")],
        ),
        question(
            "port_listed",
            "Erscheint der COM-Port unter Einstellungen → Ports suchen?",
            "",
            &[("Ja", "sol_port_driver"), ("Nein", "sol_port_missing")],
        ),
        solution(
            "sol_port_busy",
            "Anschluss wird von einem anderen Programm benutzt",
            &[
                "Andere Programme schließen, die den Port nutzen können: Terminalprogramm, DNC-Software, eine zweite DeckelLink-Sitzung (auch die Python-Version).",
                "Adapter ab- und wieder anstecken.",
                "Erneut versuchen.",
            ],
            &[Settings],
        ),
        solution(
            "sol_port_missing",
            "COM-Port nicht vorhanden",
            &[
                "Adapter einstecken und unter Einstellungen „Ports suchen“ wählen; nach dem Umstecken bekommt der Adapter oft eine neue COM-Nummer.",
                "Im Windows-Gerätemanager prüfen, ob der Adapter ohne Warnsymbol erscheint; sonst Treiber des Herstellers installieren.",
                "Anderen USB-Anschluss am PC versuchen.",
            ],
            &[Settings],
        ),
        solution(
            "sol_port_driver",
            "Port vorhanden, lässt sich aber nicht öffnen",
            &[
                "Treiber des Adapters neu installieren bzw. aktualisieren.",
                "PC neu starten, wenn ein abgestürztes Programm den Port noch hält.",
                "Mit dem Loopback-Test (Diagnose) prüfen, ob der Adapter grundsätzlich funktioniert.",
            ],
            &[Diagnostics],
        ),
        solution(
            "sol_network",
            "Netzwerkadapter nicht erreichbar",
            &[
                "IP-Adresse und TCP-Port in den Einstellungen mit dem Adapter vergleichen; Erreichbarkeit mit „ping“ prüfen.",
                "Adapter muss im Modus „TCP-Server“ bzw. „RFC 2217“ laufen.",
                "Viele Adapter erlauben nur eine Verbindung: andere Programme trennen.",
                "Firewall des PCs darf ausgehende Verbindungen zum Adapter nicht blockieren.",
                "Bei TCP-Rohdaten gibt es keine Modemleitungen: CTS-Prüfung im Profil abschalten (Handshake im Adapter) oder RFC 2217 verwenden.",
            ],
            &[Settings],
        ),
        // ---- send hangs
        question(
            "send_hang",
            "Wurde das Einlesen an der CNC gestartet, bevor Sie gesendet haben?",
            "Die Steuerung nimmt nur Daten an, wenn sie auf Empfang steht (Datentransfer → Einlesen).",
            &[("Nein / weiß nicht", "sol_start_cnc"), ("Ja", "send_handshake")],
        ),
        question(
            "send_handshake",
            "Arbeitet das Profil mit Hardware-Handshake (RTS/CTS)?",
            "Steht in der Kopfzeile bzw. unter Einstellungen → Profil.",
            &[("Ja, RTS/CTS", "send_cts"), ("Nein / XON-XOFF", "sol_send_other")],
        ),
        question(
            "send_cts",
            "Zeigt die Diagnose die Leitung CTS aktiv, wenn die CNC empfangsbereit ist?",
            "Port in der Diagnose öffnen, an der CNC Einlesen starten und die Anzeige beobachten.",
            &[("Nein, CTS bleibt aus", "sol_cable_cts"), ("Ja, CTS ist aktiv", "sol_send_other")],
        ),
        solution(
            "sol_start_cnc",
            "CNC war nicht empfangsbereit",
            &[
                "An der CNC das Einlesen starten (Datentransfer → Einlesen → Start).",
                "Erst danach in DeckelLink senden; die Bestätigung erscheint wie gewohnt.",
            ],
            &[],
        ),
        solution(
            "sol_cable_cts",
            "Sendefreigabe (CTS) kommt nicht an",
            &[
                "Kabelbelegung prüfen: führt das Kabel RTS/CTS durch (siehe docs/CABLE.md)?",
                "Manche Adapter unterstützen keine Modemleitungen – anderen Adapter versuchen.",
                "Ein Profil ohne Handshake nur verwenden, wenn die Einstellung an der Steuerung so geprüft ist (Verifikations-Checkliste).",
            ],
            &[Diagnostics, Settings],
        ),
        solution(
            "sol_send_other",
            "Steuerung nimmt die Daten nicht an",
            &[
                "Baudrate, Datenbits, Parität und Stoppbits des Profils mit den Schnittstellenparametern an der CNC vergleichen (KONFIG I/O).",
                "Im Terminal beobachten, ob die CNC überhaupt Zeichen zurückmeldet.",
                "Speicher der Steuerung prüfen (frei genug für das Programm?).",
            ],
            &[Terminal, Settings],
        ),
        solution(
            "sol_send_timeout",
            "Zeitüberschreitung beim Senden",
            &[
                "Die Steuerung hält per Handshake an, z. B. weil der Speicher voll ist oder das Einlesen beendet wurde – Anzeige an der CNC prüfen.",
                "Falsche Baudrate oder Parität: die Steuerung verwirft die Daten – Profil mit den Einstellungen an der CNC vergleichen.",
                "Liest die Steuerung langsam ein, kann eine Zeichen- oder Paketverzögerung im Profil helfen (Wert vorher absichern).",
            ],
            &[Settings, Log],
        ),
        // ---- garbled data
        question(
            "garbled",
            "Sind nur einzelne Zeichen falsch (z. B. Zeichen über 0x7F, falsche Buchstaben)?",
            "",
            &[("Ja, vereinzelt", "sol_parity"), ("Nein, alles unlesbar", "sol_baud"), ("Mal so, mal so", "sol_noise")],
        ),
        solution(
            "sol_parity",
            "Parität oder Datenbits passen nicht",
            &[
                "Parität und Datenbits des Profils mit der CNC vergleichen. Die mitgelieferten Profile nutzen 7 Datenbits mit keiner bzw. gerader Parität – beides ist nicht an der FP2A verifiziert.",
                "Die Formaterkennung (Diagnose → Format mitlesen) schlägt anhand mitgelesener Daten das wahrscheinlichste Format vor.",
            ],
            &[Diagnostics, Settings],
        ),
        solution(
            "sol_baud",
            "Baudrate passt nicht",
            &[
                "Baudrate des Profils mit der CNC vergleichen.",
                "Formaterkennung in der Diagnose verwenden.",
            ],
            &[Diagnostics, Settings],
        ),
        solution(
            "sol_noise",
            "Störungen auf der Leitung",
            &[
                "Geschirmtes, möglichst kurzes Kabel verwenden; Schirm und Masse prüfen.",
                "Kabel nicht parallel zu Motorleitungen verlegen.",
                "Loopback-Test mehrfach laufen lassen: „teilweise bestanden“ deutet auf Wackelkontakt oder ungeeigneten Adapter.",
            ],
            &[Diagnostics],
        ),
        // ---- receive end
        question(
            "receive_end",
            "Endet der Empfang nicht von selbst?",
            "",
            &[("Ja, er läuft weiter", "sol_receive_no_end"), ("Nein, er endet zu früh", "sol_receive_early")],
        ),
        solution(
            "sol_receive_no_end",
            "Empfang endet nicht",
            &[
                "Die eingestellte Endsequenz (Standard M30) kommt nicht – Programmende in der Datei an der CNC prüfen.",
                "Empfangsende im Profil auf „Endsequenz oder Inaktivität“ stellen; nach der Inaktivitätszeit endet der Empfang.",
                "Abbrechen ist jederzeit möglich; der bisher empfangene Teil wird als unvollständig gekennzeichnet.",
            ],
            &[Settings],
        ),
        solution(
            "sol_receive_early",
            "Empfang endet zu früh",
            &[
                "Die Steuerung macht Pausen, die länger als die Inaktivitätszeit sind – Inaktivitäts-Zeitüberschreitung im Profil erhöhen.",
                "Meldung „Maximale Empfangsgröße überschritten“: Limit im Profil erhöhen.",
            ],
            &[Settings],
        ),
        // ---- LSV2
        question(
            "lsv2",
            "Welche Meldung zeigt DeckelLink?",
            "Der Nachladebetrieb nutzt LSV2. Die Bearbeitung startet immer nur an der CNC; DeckelLink liefert die Sätze auf Anforderung.",
            &[
                ("Keine Quittung (DLE 0) auf ENQ", "sol_lsv2_noack"),
                ("Nach mehreren Wiederholungen abgebrochen (NAK)", "sol_lsv2_nak"),
                ("Telegramm nicht quittiert", "sol_lsv2_timeout"),
                ("CNC hat die Übertragung mit EOT beendet", "sol_lsv2_eot"),
                ("Andere Meldung", "sol_lsv2_other"),
            ],
        ),
        solution(
            "sol_lsv2_noack",
            "CNC nimmt die LSV2-Verbindung nicht an",
            &[
                "An der CNC Nachladebetrieb einschalten und Einlesen starten, dann in DeckelLink den Nachladebetrieb bestätigen.",
                "Profil mit LSV2-Protokoll gewählt? Baudrate und Parität prüfen.",
                "Im Terminal prüfen, ob überhaupt Zeichen der CNC ankommen.",
            ],
            &[Terminal, Settings],
        ),
        solution(
            "sol_lsv2_nak",
            "Telegramme werden abgelehnt (NAK)",
            &[
                "Prüfsumme (BCC) oder Rahmung passen nicht: Einstellungen unter Profil → Protokoll mit der Steuerung abgleichen (diese Details sind nicht an der FP2A verifiziert).",
                "Parität prüfen.",
            ],
            &[Settings],
        ),
        solution(
            "sol_lsv2_timeout",
            "CNC quittiert ein Telegramm nicht",
            &[
                "Im Nachladebetrieb dauert ein Satz länger als das Quittungs-Timeout: Timeout im Profil erhöhen.",
                "Sonst: CNC angehalten oder Störung an der Maschine – Anzeige an der CNC prüfen.",
            ],
            &[Settings],
        ),
        solution(
            "sol_lsv2_eot",
            "CNC hat die Übertragung beendet",
            &[
                "Programm wurde an der Steuerung abgebrochen, der Speicher ist voll oder im Datenstrom war ein Fehler.",
                "Meldung an der CNC ablesen und in den Steuerungsmeldungen nachsehen bzw. eintragen.",
            ],
            &[MachineMessages],
        ),
        solution(
            "sol_lsv2_other",
            "Andere Störung im Nachladebetrieb",
            &[
                "Protokoll öffnen: dort steht die genaue Meldung mit technischen Details.",
                "Im Terminal sind Steuerzeichen lesbar dargestellt (<ENQ>, <DLE>, <STX>, <ETX>, <EOT>, <NAK>).",
                "Wichtig: Ein Abbruch in DeckelLink hält die Maschine NICHT an – bei Störungen die Maschine an der Steuerung anhalten.",
            ],
            &[Log, Terminal],
        ),
        // ---- parameters
        question(
            "params",
            "Was klappt nicht?",
            "",
            &[
                ("Auslesen: es kommen keine Parameter an", "sol_param_read"),
                ("Schreiben ist gesperrt", "sol_param_locked"),
                ("Kontrolle meldet ABWEICHUNG", "sol_param_diff"),
            ],
        ),
        solution(
            "sol_param_read",
            "Keine Parameter empfangen",
            &[
                "Erst in DeckelLink „Parameter auslesen“ starten, dann an der CNC die Parameterausgabe starten.",
                "Wartezeit auf das erste Zeichen im Profil (parameters.first_byte_timeout_ms) erhöhen, wenn die Ausgabe länger braucht.",
            ],
            &[Parameters],
        ),
        solution(
            "sol_param_locked",
            "Schreiben ist gesperrt",
            &[
                "Die Meldung nennt alle fehlenden Voraussetzungen: Freigabe im Profil, Freischaltung für diese Sitzung, aktuelle Sicherung, keine Prüffehler, Änderungen vorhanden.",
                "Die Sperren sind Absicht und lassen sich nicht umgehen – zuerst eine aktuelle Sicherung auslesen.",
            ],
            &[Parameters],
        ),
        solution(
            "sol_param_diff",
            "Kontrolle meldet Abweichung",
            &[
                "Die Steuerung hat die Datei nicht oder nur teilweise übernommen.",
                "Maschine NICHT verfahren. Parameter an der CNC prüfen und bei Bedarf die Sicherung wieder einspielen.",
            ],
            &[Parameters],
        ),
        // ---- other
        solution(
            "sol_check",
            "Prüfung meldet Fehler",
            &[
                "„Zeichen nicht darstellbar“: Umlaute und Sonderzeichen in der Datei ersetzen (DeckelLink verändert keine Originale).",
                "„Unzulässige Steuerzeichen“: Datei aus einem Editor als reinen Text speichern.",
                "„Tabulatoren“: im Profil Tabulatoren durch Leerzeichen ersetzen lassen.",
            ],
            &[Settings],
        ),
        solution(
            "sol_machine_message",
            "Meldung an der Steuerung",
            &[
                "Nummer und Text der Meldung ablesen.",
                "Unter Fehlerhilfe → Steuerungsmeldungen suchen; ist sie noch nicht eingetragen, Nummer und Text erfassen und Ursache/Abhilfe ergänzen, sobald sie geklärt sind.",
                "Trat die Meldung während einer Übertragung auf: im Protokoll nachsehen, was DeckelLink zu dem Zeitpunkt gemeldet hat.",
            ],
            &[MachineMessages, Log],
        ),
    ]
}

/// Node by id.
pub fn node(id: &str) -> Option<GuideNode> {
    guide().into_iter().find(|n| n.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_answer_leads_to_a_node_and_every_node_is_reachable() {
        let nodes = guide();
        let ids: Vec<&str> = nodes.iter().map(|n| n.id).collect();
        let mut unique = ids.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), ids.len(), "duplicate ids");
        let mut reached = vec![START];
        let mut queue = vec![START];
        while let Some(id) = queue.pop() {
            let node = node(id).unwrap_or_else(|| panic!("missing node {id}"));
            for (_, next) in &node.answers {
                assert!(ids.contains(next), "{id} -> {next} missing");
                if !reached.contains(next) {
                    reached.push(next);
                    queue.push(next);
                }
            }
            if node.is_solution() {
                assert!(!node.steps.is_empty(), "{id} without steps");
            }
        }
        assert_eq!(reached.len(), ids.len(), "unreachable nodes");
    }
}
