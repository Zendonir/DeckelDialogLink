//! Extended debug recording for commissioning at the machine: everything received is
//! written to a raw file and a readable timeline (time offset, direction, bytes, control
//! characters, decoded LSV2 frames, line-state changes, pauses).
//!
//! Two modes:
//! - [`DebugMode::Listen`]: nothing is sent at all.
//! - [`DebugMode::Lsv2Answer`]: only the link-level LSV2 acknowledgements are sent (`DLE 0`
//!   on `ENQ`, alternating `DLE 1`/`DLE 0` for each received telegram). DeckelLink never
//!   sends text telegrams, `ENQ`, commands or requests of its own in this mode, so it cannot
//!   start anything at the CNC. Received telegrams are acknowledged even if the BCC does not
//!   match the profile (debug only: the data is only stored, never used).
//!
//! The LSV2 framing and BCC used for decoding are the (unverified) profile settings.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::clock::{CancelToken, Clock};
use crate::error::UserFacingError;
use crate::model::ProtocolSettings;
use crate::transfer::lsv2::{EventKind, FrameDecoder, ACK0, ACK1};
use crate::transfer::{Direction, Event, EventSink, TrafficEvent};
use crate::transport::{describe, ModemStatus, Transport};

/// Pause between received chunks that is marked in the timeline.
const PAUSE_MARK_S: f64 = 1.0;
/// Interval of the line-state check.
const MODEM_POLL_S: f64 = 0.25;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DebugMode {
    /// Only listen, send nothing.
    #[default]
    Listen,
    /// Answer with LSV2 link acknowledgements only (no telegrams, no commands).
    Lsv2Answer,
    /// "Programm auslesen, DNC lokal" following HB3: answers `RDPP` with `PTPP`, requests
    /// every block with `T_NB` and stores the `R_PP` data (CNC → PC only).
    DncOutput,
}

impl DebugMode {
    pub fn label(self) -> &'static str {
        match self {
            DebugMode::Listen => "Nur zuhören (sendet nichts)",
            DebugMode::Lsv2Answer => "LSV2-Quittungen senden (DLE 0 / DLE 1, keine Befehle)",
            DebugMode::DncOutput => "DNC-Protokoll nach HB3: antwortet PTPP / T_NB, empfängt das Programm (CNC → PC)",
        }
    }
}

/// What to record and where.
#[derive(Debug, Clone)]
pub struct DebugSetup {
    pub mode: DebugMode,
    /// Header lines written at the top of the timeline (test, port, profile, steps).
    pub header: Vec<String>,
    pub max_bytes: usize,
    /// End automatically after this many seconds (tests); `None` = until cancelled.
    pub max_seconds: Option<f64>,
}

/// Files of one debug recording: raw received bytes and the timeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebugFiles {
    pub raw: PathBuf,
    pub timeline: PathBuf,
    /// Program data received in DNC mode.
    pub data: PathBuf,
}

impl DebugFiles {
    /// `<stem>.bin` and `<stem>.log.txt` next to each other.
    pub fn for_raw(raw: &Path) -> Self {
        Self { raw: raw.to_path_buf(), timeline: raw.with_extension("log.txt"), data: raw.with_extension("nc") }
    }

    /// Data file of the `index`-th program of a DNC recording (`…_2.nc` from the second on).
    pub fn data_path(&self, index: usize) -> PathBuf {
        if index == 0 {
            return self.data.clone();
        }
        let stem = self.data.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        self.data.with_file_name(format!("{stem}_{}.nc", index + 1))
    }
}

/// Counters of a debug recording.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DebugReport {
    pub bytes_rx: usize,
    pub bytes_tx: usize,
    pub enq: usize,
    pub eot: usize,
    pub nak: usize,
    pub acks_received: usize,
    pub telegrams: usize,
    pub telegrams_bcc_ok: usize,
    pub acks_sent: usize,
    pub ignored_bytes: usize,
    pub high_bit_bytes: usize,
    pub limit_reached: bool,
    /// Result of the DNC exchange (German lines), DNC mode only.
    pub dnc: Vec<String>,
    /// Files with the received program data (one per program), DNC mode only.
    pub data_files: Vec<PathBuf>,
}

impl DebugReport {
    /// Summary lines (German) for the timeline and the status.
    pub fn summary(&self) -> Vec<String> {
        let mut lines = vec![
            format!("Empfangen: {} Bytes, gesendet: {} Bytes", self.bytes_rx, self.bytes_tx),
            format!(
                "Steuerzeichen empfangen: ENQ {}, EOT {}, NAK {}, Quittungen (DLE 0/1/;/<) {}",
                self.enq, self.eot, self.nak, self.acks_received
            ),
        ];
        if self.dnc.is_empty() {
            lines.push(format!(
                "LSV2-Telegramme erkannt: {} (BCC passt zum Profil: {}), Quittungen gesendet: {}",
                self.telegrams, self.telegrams_bcc_ok, self.acks_sent
            ));
            lines.push(format!("Bytes außerhalb von Telegrammen: {}", self.ignored_bytes));
        }
        if self.high_bit_bytes > 0 {
            lines.push(format!(
                "{} Bytes mit gesetztem Bit 7 – Hinweis auf falsche Parität/Datenbits.",
                self.high_bit_bytes
            ));
        }
        if self.bytes_rx == 0 {
            lines.push("Nichts empfangen: Kabel, Gerätenummer an der CNC, Baudrate und Handshake prüfen.".into());
        } else if self.telegrams == 0 && self.enq > 0 && self.dnc.is_empty() {
            lines.push("ENQ empfangen, aber keine Telegramme: Die CNC wartet vermutlich auf eine Quittung.".into());
        }
        lines.extend(self.dnc.iter().cloned());
        if self.limit_reached {
            lines.push("Größengrenze erreicht – Mitschnitt beendet.".into());
        }
        lines
    }
}

/// Readable form of bytes: control characters by name, printable text in quotes.
pub fn describe_bytes(data: &[u8]) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut text = String::new();
    let flush = |text: &mut String, parts: &mut Vec<String>| {
        if !text.is_empty() {
            parts.push(format!("\"{text}\""));
            text.clear();
        }
    };
    for &b in data {
        let name = match b {
            0x00 => Some("NUL"),
            0x01 => Some("SOH"),
            0x02 => Some("STX"),
            0x03 => Some("ETX"),
            0x04 => Some("EOT"),
            0x05 => Some("ENQ"),
            0x06 => Some("ACK"),
            0x07 => Some("BEL"),
            0x08 => Some("BS"),
            0x09 => Some("TAB"),
            0x0A => Some("LF"),
            0x0D => Some("CR"),
            0x10 => Some("DLE"),
            0x11 => Some("DC1/XON"),
            0x12 => Some("DC2"),
            0x13 => Some("DC3/XOFF"),
            0x14 => Some("DC4"),
            0x15 => Some("NAK"),
            0x16 => Some("SYN"),
            0x17 => Some("ETB"),
            0x18 => Some("CAN"),
            0x1B => Some("ESC"),
            _ => None,
        };
        match name {
            Some(name) => {
                flush(&mut text, &mut parts);
                parts.push(name.to_string());
            }
            None if (0x20..0x7F).contains(&b) => text.push(char::from(b)),
            None => {
                flush(&mut text, &mut parts);
                parts.push(format!("<{b:02X}>"));
            }
        }
    }
    flush(&mut text, &mut parts);
    parts.join(" ")
}

fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")
}

fn line_state(status: &ModemStatus) -> String {
    let one = |name: &str, value: Option<bool>| match value {
        Some(true) => format!("{name}=1"),
        Some(false) => format!("{name}=0"),
        None => format!("{name}=?"),
    };
    [
        one("CTS", status.cts),
        one("DSR", status.dsr),
        one("DCD", status.dcd),
        one("RI", status.ri),
        one("RTS", status.rts),
        one("DTR", status.dtr),
    ]
    .join(" ")
}

/// Settings of the profile protocol as text for the header.
pub fn protocol_text(protocol: &ProtocolSettings) -> String {
    format!(
        "Rahmung {}, BCC {} (aus dem Profil, nicht verifiziert)",
        if protocol.transparent { "transparent DLE STX … DLE ETX" } else { "einfach STX … ETX" },
        protocol.bcc_mode.as_str()
    )
}

struct Timeline {
    file: std::fs::File,
    path: PathBuf,
}

impl Timeline {
    fn line(&mut self, text: &str) -> Result<(), UserFacingError> {
        self.file
            .write_all(text.as_bytes())
            .and_then(|()| self.file.write_all(b"\r\n"))
            .and_then(|()| self.file.flush())
            .map_err(|e| file_error(&self.path, &e))
    }
}

fn file_error(path: &Path, err: &std::io::Error) -> UserFacingError {
    let mut error = UserFacingError::new("Die Debug-Datei konnte nicht geschrieben werden.");
    error.technical_details = format!("{}: {err}", path.display());
    error.operation = "Debug-Mitschnitt".into();
    error
}

fn create(path: &Path) -> Result<std::fs::File, UserFacingError> {
    std::fs::OpenOptions::new().write(true).create_new(true).open(path).map_err(|e| file_error(path, &e))
}

/// Run the debug recording until cancelled (or the size/time limit). Both files are new
/// files (never overwritten) and are flushed after every entry.
pub fn debug_capture(
    transport: &mut dyn Transport,
    protocol: &ProtocolSettings,
    setup: &DebugSetup,
    files: &DebugFiles,
    clock: &dyn Clock,
    token: &CancelToken,
    events: &mut dyn EventSink,
) -> Result<DebugReport, UserFacingError> {
    let mut raw = create(&files.raw)?;
    let mut timeline = Timeline { file: create(&files.timeline)?, path: files.timeline.clone() };
    for line in &setup.header {
        timeline.line(line)?;
    }
    timeline.line(&format!("Modus: {}", setup.mode.label()))?;
    timeline.line(&format!("Start: {}", clock.now().format("%Y-%m-%d %H:%M:%S%.3f")))?;
    timeline.line("")?;
    timeline.line("Zeit [s]   Richtung  Bytes (hex)  |  lesbar")?;
    if let Err(err) = transport.open() {
        let error = describe(&err, "Debug-Mitschnitt", "");
        timeline.line(&format!("FEHLER beim Öffnen: {}", error.title))?;
        return Err(error);
    }
    let result = if setup.mode == DebugMode::DncOutput {
        run_dnc(transport, protocol, setup, files, &mut raw, &mut timeline, clock, token, events)
    } else {
        run(transport, protocol, setup, &mut raw, &mut timeline, clock, token, events, &files.raw)
    };
    transport.close();
    match result {
        Ok(report) => {
            timeline.line("")?;
            timeline.line(&format!("Ende: {}", clock.now().format("%Y-%m-%d %H:%M:%S%.3f")))?;
            for line in report.summary() {
                timeline.line(&line)?;
            }
            Ok(report)
        }
        Err(error) => {
            // the reason is kept in the timeline as well
            let _ = timeline.line(&format!("FEHLER: {} {}", error.title, error.technical_details));
            Err(error)
        }
    }
}

/// Timeline and raw file shared between the logging transport and the DNC step log.
struct Shared<'b> {
    timeline: &'b mut Timeline,
    raw: &'b mut std::fs::File,
    raw_path: PathBuf,
    report: DebugReport,
    error: Option<UserFacingError>,
}

impl Shared<'_> {
    fn line(&mut self, text: &str) {
        if let Err(err) = self.timeline.line(text) {
            self.error.get_or_insert(err);
        }
    }
}

fn shared<'m, 'b>(mutex: &'m std::sync::Mutex<Shared<'b>>) -> std::sync::MutexGuard<'m, Shared<'b>> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Transport wrapper that writes every byte in both directions into the timeline.
struct Tap<'a, 'b> {
    inner: &'a mut dyn Transport,
    shared: &'a std::sync::Mutex<Shared<'b>>,
    clock: &'a dyn Clock,
    start: f64,
}

impl std::fmt::Debug for Tap<'_, '_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tap").finish_non_exhaustive()
    }
}

impl Transport for Tap<'_, '_> {
    fn name(&self) -> String {
        self.inner.name()
    }
    fn is_open(&self) -> bool {
        self.inner.is_open()
    }
    fn is_simulated(&self) -> bool {
        self.inner.is_simulated()
    }
    fn open(&mut self) -> Result<(), crate::transport::TransportError> {
        self.inner.open()
    }
    fn close(&mut self) {
        self.inner.close();
    }
    fn write(&mut self, data: &[u8], cancel: &CancelToken) -> Result<usize, crate::transport::TransportError> {
        let written = self.inner.write(data, cancel)?;
        if written > 0 {
            let sent = data.get(..written).unwrap_or_default();
            let at = self.clock.monotonic() - self.start;
            let mut s = shared(self.shared);
            s.report.bytes_tx += written;
            s.line(&format!("{at:>9.3}  TX        {}  |  {}", hex(sent), describe_bytes(sent)));
        }
        Ok(written)
    }
    fn read(&mut self, max: usize, cancel: &CancelToken) -> Result<Vec<u8>, crate::transport::TransportError> {
        let data = self.inner.read(max, cancel)?;
        if !data.is_empty() {
            let at = self.clock.monotonic() - self.start;
            let mut s = shared(self.shared);
            s.report.bytes_rx += data.len();
            s.report.high_bit_bytes += data.iter().filter(|b| **b > 0x7F).count();
            s.report.enq += data.iter().filter(|b| **b == crate::transfer::lsv2::ENQ).count();
            s.report.eot += data.iter().filter(|b| **b == crate::transfer::lsv2::EOT).count();
            if let Err(err) = s.raw.write_all(&data).and_then(|()| s.raw.flush()) {
                let error = file_error(&s.raw_path, &err);
                s.error.get_or_insert(error);
            }
            s.line(&format!("{at:>9.3}  RX        {}  |  {}", hex(&data), describe_bytes(&data)));
        }
        Ok(data)
    }
    fn out_waiting(&mut self) -> usize {
        self.inner.out_waiting()
    }
    fn modem_status(&mut self) -> ModemStatus {
        self.inner.modem_status()
    }
    fn set_control_lines(
        &mut self,
        rts: Option<bool>,
        dtr: Option<bool>,
    ) -> Result<(), crate::transport::TransportError> {
        self.inner.set_control_lines(rts, dtr)
    }
    fn reset_input(&mut self) {
        self.inner.reset_input();
    }
}

/// DNC mode: run "Programm auslesen, DNC lokal" with every byte and step in the timeline,
/// store the received data as a new file.
#[allow(clippy::too_many_arguments)]
fn run_dnc(
    transport: &mut dyn Transport,
    protocol: &ProtocolSettings,
    setup: &DebugSetup,
    files: &DebugFiles,
    raw: &mut std::fs::File,
    timeline: &mut Timeline,
    clock: &dyn Clock,
    token: &CancelToken,
    events: &mut dyn EventSink,
) -> Result<DebugReport, UserFacingError> {
    use crate::transfer::dnc::{dnc_output, DncEnd};
    use crate::transfer::lsv2::LinkError;
    let mutex = std::sync::Mutex::new(Shared {
        timeline,
        raw,
        raw_path: files.raw.clone(),
        report: DebugReport::default(),
        error: None,
    });
    let start = clock.monotonic();
    let result = {
        let mut tap = Tap { inner: transport, shared: &mutex, clock, start };
        let mut log = |step: String| {
            let at = clock.monotonic() - start;
            shared(&mutex).line(&format!("{at:>9.3}  DNC       {step}"));
        };
        dnc_output(&mut tap, protocol, setup.max_seconds, clock, token, events, &mut log)
    };
    let mut s = mutex.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(error) = s.error.take() {
        return Err(error);
    }
    let mut report = s.report;
    match result {
        Ok(outputs) => {
            for (index, output) in outputs.iter().enumerate() {
                report.dnc.push(format!("DNC: Kennung '{}', {} Datenblöcke (R_PP)", output.ident, output.blocks));
                report.dnc.push(match &output.end {
                    DncEnd::Finished => "DNC: Ende T_FD – Übertragung vollständig".to_string(),
                    DncEnd::Aborted(text) => format!("DNC: Ende ohne T_FD – {text}"),
                    DncEnd::DeclinedInput(text) => {
                        format!("DNC: Einlesen-Anforderung '{text}' mit TDPPF abgelehnt (hier nicht angeboten)")
                    }
                });
                if !output.data.is_empty() {
                    let path = files.data_path(index);
                    let mut file = create(&path)?;
                    file.write_all(&output.data).map_err(|e| file_error(&path, &e))?;
                    report.dnc.push(format!("DNC: Daten gespeichert in {}", path.display()));
                    report.data_files.push(path);
                }
            }
        }
        Err(LinkError::Cancelled) => report.dnc.push("DNC: vom Benutzer beendet".into()),
        Err(LinkError::Failed(err)) => report.dnc.push(format!("DNC-FEHLER: {}", err.message)),
    }
    Ok(report)
}

#[allow(clippy::too_many_arguments)]
fn run(
    transport: &mut dyn Transport,
    protocol: &ProtocolSettings,
    setup: &DebugSetup,
    raw: &mut std::fs::File,
    timeline: &mut Timeline,
    clock: &dyn Clock,
    token: &CancelToken,
    events: &mut dyn EventSink,
    raw_path: &Path,
) -> Result<DebugReport, UserFacingError> {
    let start = clock.monotonic();
    let elapsed = |clock: &dyn Clock| clock.monotonic() - start;
    let mut report = DebugReport::default();
    let mut decoder = FrameDecoder::new(protocol, 65_536);
    let mut next_ack = ACK1;
    let mut last_rx: Option<f64> = None;
    let mut last_modem: Option<ModemStatus> = None;
    let mut next_modem = 0.0;
    while !token.is_cancelled() {
        if setup.max_seconds.is_some_and(|limit| elapsed(clock) >= limit) {
            break;
        }
        let now = elapsed(clock);
        if now >= next_modem {
            next_modem = now + MODEM_POLL_S;
            let status = transport.modem_status();
            if last_modem != Some(status) {
                timeline.line(&format!("{now:>9.3}  LEITUNG   {}", line_state(&status)))?;
                events.emit(Event::Modem(status));
                last_modem = Some(status);
            }
        }
        let chunk = transport.read(256, token).map_err(|e| describe(&e, "Debug-Mitschnitt", ""))?;
        if chunk.is_empty() {
            continue;
        }
        let at = elapsed(clock);
        if let Some(previous) = last_rx.filter(|p| at - p >= PAUSE_MARK_S) {
            timeline.line(&format!("           --- Pause {:.1} s ---", at - previous))?;
        }
        last_rx = Some(at);
        events.emit(Event::Traffic(TrafficEvent {
            direction: Direction::Rx,
            timestamp: clock.now(),
            data: chunk.clone(),
        }));
        raw.write_all(&chunk).and_then(|()| raw.flush()).map_err(|e| file_error(raw_path, &e))?;
        report.bytes_rx += chunk.len();
        report.high_bit_bytes += chunk.iter().filter(|b| **b > 0x7F).count();
        timeline.line(&format!("{at:>9.3}  RX        {}  |  {}", hex(&chunk), describe_bytes(&chunk)))?;
        let ignored_before = decoder.ignored_bytes;
        for event in decoder.feed(&chunk) {
            let answer: Option<[u8; 2]> = match event.kind {
                EventKind::Enq => {
                    report.enq += 1;
                    timeline.line("           → ENQ: die CNC möchte senden / fragt nach Bereitschaft")?;
                    next_ack = ACK1;
                    Some(ACK0)
                }
                EventKind::Eot => {
                    report.eot += 1;
                    timeline.line("           → EOT: Ende der Übertragung")?;
                    next_ack = ACK1;
                    None
                }
                EventKind::Nak => {
                    report.nak += 1;
                    timeline.line("           → NAK: negative Quittung")?;
                    None
                }
                EventKind::Ack0 | EventKind::Ack1 | EventKind::Wack | EventKind::Rvi => {
                    report.acks_received += 1;
                    timeline.line(&format!("           → Quittung der CNC: {:?}", event.kind))?;
                    None
                }
                EventKind::Telegram => {
                    report.telegrams += 1;
                    if event.bcc_ok {
                        report.telegrams_bcc_ok += 1;
                    }
                    timeline.line(&format!(
                        "           → TELEGRAMM {} Zeichen, BCC {}: {}",
                        event.text.len(),
                        if event.bcc_ok { "passt" } else { "passt NICHT zum Profil" },
                        describe_bytes(&event.text)
                    ))?;
                    let ack = next_ack;
                    next_ack = if next_ack == ACK1 { ACK0 } else { ACK1 };
                    Some(ack)
                }
            };
            if let (DebugMode::Lsv2Answer, Some(ack)) = (setup.mode, answer) {
                let mut written = 0;
                while written < ack.len() && !token.is_cancelled() {
                    let slice = ack.get(written..).unwrap_or_default();
                    written += transport.write(slice, token).map_err(|e| describe(&e, "Debug-Mitschnitt", ""))?;
                }
                report.bytes_tx += written;
                report.acks_sent += 1;
                events.emit(Event::Traffic(TrafficEvent {
                    direction: Direction::Tx,
                    timestamp: clock.now(),
                    data: ack.to_vec(),
                }));
                timeline.line(&format!(
                    "{:>9.3}  TX        {}  |  {}",
                    elapsed(clock),
                    hex(&ack),
                    describe_bytes(&ack)
                ))?;
            }
        }
        report.ignored_bytes += decoder.ignored_bytes - ignored_before;
        if report.bytes_rx >= setup.max_bytes {
            report.limit_reached = true;
            break;
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::FakeClock;
    use crate::model::ProtocolMode;
    use crate::transfer::NoEvents;
    use crate::transport::lsv2_sim::{Lsv2SimConfig, Lsv2SimulatedCnc};
    use std::sync::Arc;

    fn lsv2() -> crate::model::Profile {
        let (profiles, _) = crate::profile::builtin_profiles();
        profiles.into_iter().find(|p| p.protocol.mode == ProtocolMode::Lsv2).unwrap()
    }

    fn run_capture(mode: DebugMode, name: &str) -> (DebugReport, String, Vec<u8>) {
        let profile = lsv2();
        let clock = FakeClock::default();
        let config = Lsv2SimConfig { program: b"%10\r\nN10 G0 X10\r\n".to_vec(), ..Lsv2SimConfig::default() };
        let mut cnc =
            Lsv2SimulatedCnc::new(profile.serial.clone(), profile.protocol.clone(), config, Arc::new(clock.clone()));
        let dir = std::env::temp_dir().join(format!("deckellink-debug-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap_or_default();
        let files = DebugFiles::for_raw(&dir.join("Debug.bin"));
        let setup = DebugSetup { mode, header: vec!["Test".into()], max_bytes: 100_000, max_seconds: Some(20.0) };
        let report =
            debug_capture(&mut cnc, &profile.protocol, &setup, &files, &clock, &CancelToken::new(), &mut NoEvents)
                .unwrap_or_default();
        let timeline = std::fs::read_to_string(&files.timeline).unwrap_or_default();
        let raw = std::fs::read(&files.raw).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&dir);
        (report, timeline, raw)
    }

    #[test]
    fn listen_sends_nothing() {
        let (report, timeline, raw) = run_capture(DebugMode::Listen, "listen");
        assert_eq!(report.bytes_tx, 0);
        assert!(report.enq > 0, "the CNC keeps asking with ENQ: {timeline}");
        assert_eq!(report.telegrams, 0);
        assert_eq!(raw.len(), report.bytes_rx);
        assert!(timeline.contains("ENQ") && timeline.contains("Nur zuhören"));
    }

    #[test]
    fn answer_mode_acknowledges_and_decodes_telegrams() {
        let (report, timeline, _) = run_capture(DebugMode::Lsv2Answer, "answer");
        assert!(report.telegrams >= 2, "{timeline}");
        assert_eq!(report.telegrams, report.telegrams_bcc_ok);
        assert_eq!(report.eot, 1, "{timeline}");
        assert_eq!(report.acks_sent, report.enq + report.telegrams);
        assert!(timeline.contains("\"N10 G0 X10\" CR LF"), "{timeline}");
        assert!(timeline.contains("TX        10 30"));
    }

    #[test]
    fn dnc_mode_logs_and_stores_the_program() {
        use crate::transfer::dnc::tests::{protocol, DncCnc};
        let clock = FakeClock::default();
        let p = protocol();
        let mut cnc = DncCnc::new(&p, Arc::new(clock.clone()), b"RDPP  %10", &[b"%10*%\r\nN10 G54\r\n?\r\n0716\r\n"]);
        let dir = std::env::temp_dir().join(format!("deckellink-debug-dnc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let files = DebugFiles::for_raw(&dir.join("Debug.bin"));
        let setup =
            DebugSetup { mode: DebugMode::DncOutput, header: vec![], max_bytes: 100_000, max_seconds: Some(20.0) };
        let report = debug_capture(&mut cnc, &p, &setup, &files, &clock, &CancelToken::new(), &mut NoEvents).unwrap();
        let timeline = std::fs::read_to_string(&files.timeline).unwrap();
        let data = std::fs::read(&files.data).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(timeline.contains("DNC       PC → CNC: PTPP  %10"), "{timeline}");
        assert!(timeline.contains("TX        05"), "{timeline}");
        assert!(report.dnc.iter().any(|l| l.contains("T_FD")), "{:?}", report.dnc);
        assert_eq!(data, b"%10*%\r\nN10 G54\r\n?\r\n0716\r\n");
    }

    #[test]
    fn describes_control_characters() {
        assert_eq!(describe_bytes(b"\x10\x02%10\r\n\x10\x03\x81"), "DLE STX \"%10\" CR LF DLE ETX <81>");
        let summary = DebugReport { enq: 3, bytes_rx: 3, ..DebugReport::default() }.summary();
        assert!(summary.iter().any(|l| l.contains("wartet vermutlich auf eine Quittung")));
    }
}
