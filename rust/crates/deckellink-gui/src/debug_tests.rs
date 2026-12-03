//! Guided debug recordings for commissioning at the FP2A (device 6 DNC / LSV2, DNC local
//! and external). Every test only listens or sends LSV2 link acknowledgements; DeckelLink
//! never sends commands, programs or requests in a debug recording.

use deckellink_core::debugcapture::DebugMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DebugTest {
    /// Part of the file name.
    pub id: &'static str,
    pub title: &'static str,
    pub mode: DebugMode,
    /// What the recording should show.
    pub purpose: &'static str,
    /// Operation at the CNC (German).
    pub steps: &'static [&'static str],
}

impl DebugTest {
    /// Answering needs the LSV2 framing of the profile.
    pub fn needs_lsv2(&self) -> bool {
        self.mode != DebugMode::Listen
    }
}

pub const DEBUG_TESTS: &[DebugTest] = &[
    DebugTest {
        id: "frei",
        title: "Freier Mitschnitt",
        mode: DebugMode::Listen,
        purpose: "Alles aufzeichnen, was an der Schnittstelle ankommt.",
        steps: &["F1 drücken.", "An der CNC eine beliebige Ausgabe starten.", "Nach dem Ende F8 STOPP."],
    },
    DebugTest {
        id: "dnc_auslesen",
        title: "NEU · DNC lokal: Programm auslesen (Ablauf nach Handbuch 3)",
        mode: DebugMode::DncOutput,
        purpose: "Antwortet der CNC nach dem DNC-Protokoll (RDPP → PTPP, dann T_NB je Block) und speichert das \
                  Programm als .nc-Datei. Bei „!!“ folgt jedes Programm als eigener Auftrag und wird einzeln \
                  gespeichert. Nur Richtung CNC → PC; ein Einlesen-Wunsch der CNC wird mit „TDPPF “ abgelehnt.",
        steps: &[
            "F1 drücken.",
            "An der CNC: DATEN-TRANSFER (3 8 7) → F2 Auslesen (oder F4 DNC lokal → Auslesen), Gerät 6, BEFEHLE %10, \
             START.",
            "Warten, bis die CNC fertig ist oder eine Meldung zeigt (Meldungsnummer notieren).",
            "F8 STOPP. Bei Erfolg liegt das Programm als Debug_dnc_auslesen_….nc im Ordner raw \
             (weitere Programme als …_2.nc, …_3.nc).",
        ],
    },
    DebugTest {
        id: "auslesen_geraet6",
        title: "1 · Auslesen über Gerät 6 (LSV2, mit Quittungen)",
        mode: DebugMode::Lsv2Answer,
        purpose: "Prüft Rahmung und Prüfsumme (BCC) der LSV2-Telegramme an einem bekannten Programm.",
        steps: &[
            "F1 drücken.",
            "An der CNC: DATEN-TRANSFER (3 8 7) → F2 Auslesen, Gerät 6, BEFEHLE %10, START.",
            "Warten, bis die CNC fertig ist oder eine Meldung zeigt (Meldungsnummer notieren).",
            "F8 STOPP.",
        ],
    },
    DebugTest {
        id: "dnc_lokal_zuhoeren",
        title: "2 · DNC lokal – nur zuhören",
        mode: DebugMode::Listen,
        purpose: "Zeigt, womit die CNC eine Anforderung im DNC-lokal-Betrieb beginnt. DeckelLink sendet nichts.",
        steps: &[
            "F1 drücken.",
            "An der CNC DNC lokal wählen (Gerät 6) und ein Programm anfordern, z. B. %10, START.",
            "30 Sekunden warten (die CNC wird ohne Antwort abbrechen – das ist erwartet). Meldung notieren.",
            "F8 STOPP.",
        ],
    },
    DebugTest {
        id: "dnc_lokal_quittung",
        title: "3 · DNC lokal – mit Quittungen",
        mode: DebugMode::Lsv2Answer,
        purpose: "DeckelLink quittiert nur den Verbindungsaufbau und die Telegramme der CNC, damit die Anforderung \
                  selbst sichtbar wird. Es wird KEIN Programm gesendet; die CNC bricht danach ab – das ist erwartet.",
        steps: &[
            "F1 drücken.",
            "An der CNC DNC lokal wählen (Gerät 6) und dasselbe Programm anfordern wie in Test 2, START.",
            "30 Sekunden warten, Meldung der CNC notieren.",
            "F8 STOPP.",
        ],
    },
    DebugTest {
        id: "dnc_extern_zuhoeren",
        title: "4 · DNC extern – nur zuhören",
        mode: DebugMode::Listen,
        purpose: "Zeigt, ob die CNC im DNC-extern-Betrieb von sich aus etwas sendet. DeckelLink sendet nichts und \
                  greift nicht auf den Programmspeicher zu (Sicherheitsregel: kein Fernzugriff).",
        steps: &[
            "F1 drücken.",
            "An der CNC DNC extern aktivieren (Gerät 6).",
            "60 Sekunden warten, Anzeige der CNC notieren.",
            "DNC extern an der CNC wieder beenden, dann F8 STOPP.",
        ],
    },
    DebugTest {
        id: "einlesen_geraet6",
        title: "5 · Einlesen an der CNC über Gerät 6 – nur zuhören",
        mode: DebugMode::Listen,
        purpose: "Zeigt, ob die CNC beim Einlesen selbst etwas sendet (z. B. ENQ) oder auf den PC wartet. \
                  DeckelLink sendet nichts.",
        steps: &[
            "F1 drücken.",
            "An der CNC: DATEN-TRANSFER → F1 Einlesen, Gerät 6, eine FREIE Programmnummer (z. B. %99), START.",
            "30 Sekunden warten, Meldung notieren, Einlesen an der CNC abbrechen.",
            "F8 STOPP.",
        ],
    },
    DebugTest {
        id: "parameter_geraet6",
        title: "6 · Maschinenparameter auslesen über Gerät 6 (mit Quittungen)",
        mode: DebugMode::Lsv2Answer,
        purpose: "Vergleich mit der Parameterausgabe über Gerät 5.",
        steps: &[
            "F1 drücken.",
            "An der CNC die Ausgabe der Maschinenparameter über Gerät 6 starten.",
            "Nach dem Ende F8 STOPP.",
        ],
    },
];

pub fn get(index: usize) -> DebugTest {
    DEBUG_TESTS.get(index).or(DEBUG_TESTS.first()).copied().unwrap_or(DebugTest {
        id: "frei",
        title: "Freier Mitschnitt",
        mode: DebugMode::Listen,
        purpose: "",
        steps: &[],
    })
}
