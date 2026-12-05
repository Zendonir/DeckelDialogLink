//! Program transfer over the DNC protocol of the DIALOG 11 ("DNC lokal", Steuerungshandbuch 3)
//! for LSV2 profiles: the operator starts every transfer at the CNC.
//!
//! - [`DncProgramSender`] (Einlesen / Nachladen, PC → CNC): after the confirmation on the PC
//!   it waits for `TDPP` of the CNC and delivers the confirmed file exactly once. An output
//!   request (`RDPP`) meanwhile is answered with `RDPPF ` (not ready).
//! - [`DncProgramReceiver`] (Auslesen, CNC → PC): waits for `RDPP` and receives the program.
//!   An input request (`TDPP`) meanwhile is answered with `TDPPF ` (not ready).
//!
//! DeckelLink never starts the machine or a program: in drip-feed mode the CNC requests each
//! portion with `T NB` while it executes the program the operator started.

use crate::clock::{CancelToken, Clock};
use crate::error::UserFacingError;
use crate::model::Profile;
use crate::nc::{d11, TransformResult};
use crate::storage::sha256_hex;
use crate::transfer::dnc::{
    decline, serve_input, serve_output, split_code, wait_request, DncEnd, DncInput, DncOutput, Request, NEXT_REQUEST_S,
};
use crate::transfer::lsv2::{ms, protocol_error, LinkError, Lsv2Link};
use crate::transfer::{
    EndReason, Event, EventSink, ProgressTracker, ReceiveProgress, ReceiveResult, ReceiveState, SendResult, SendState,
};
use crate::transport::{describe, ErrorKind, Transport};

/// Whether a transfer with `profile` over `transport` uses the DNC protocol: every LSV2 profile
/// on a real interface. The built-in simulated LSV2 CNC (automatic tests and the Python parity
/// check only) models the plain LSV2 transfer and keeps the previous senders.
pub fn uses_dnc(profile: &Profile, transport: &dyn Transport) -> bool {
    profile.protocol.is_lsv2() && !transport.is_simulated()
}

fn optional_ms(value: u64) -> Option<f64> {
    (value > 0).then(|| ms(value))
}

fn block_time(profile: &Profile) -> f64 {
    ms(profile.protocol.ack_timeout_ms).max(3.0)
}

fn note(link: &mut Lsv2Link<'_>, text: String) {
    link.emit(Event::Note(format!("DNC: {text}")));
}

/// Einlesen / Nachladen of a confirmed file when the CNC asks for it (`TDPP`).
pub struct DncProgramSender<'a> {
    transport: &'a mut dyn Transport,
    profile: &'a Profile,
    clock: &'a dyn Clock,
    token: &'a CancelToken,
    events: &'a mut dyn EventSink,
    pub drip_feed: bool,
    /// Details of the exchange (set after `send`).
    pub input: Option<DncInput>,
    /// Request the CNC already sent (`TDPP  %10`, held by the readiness until the operator
    /// confirmed): answered directly instead of waiting for a new one.
    pending: Option<Vec<u8>>,
}

impl std::fmt::Debug for DncProgramSender<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DncProgramSender").field("drip_feed", &self.drip_feed).finish_non_exhaustive()
    }
}

impl<'a> DncProgramSender<'a> {
    pub fn new(
        transport: &'a mut dyn Transport,
        profile: &'a Profile,
        clock: &'a dyn Clock,
        token: &'a CancelToken,
        events: &'a mut dyn EventSink,
        drip_feed: bool,
    ) -> Self {
        Self { transport, profile, clock, token, events, drip_feed, input: None, pending: None }
    }

    /// Answer the input request `request` (`TDPP  %10`) the CNC already sent and that waits
    /// for the answer of the PC (held by [`DncProgramReceiver::hold_inputs`]).
    pub fn answering(mut self, request: Vec<u8>) -> Self {
        self.pending = Some(request);
        self
    }

    /// Wait for the request of the CNC and deliver `payload`; never panics.
    pub fn send(&mut self, payload: &TransformResult) -> SendResult {
        let started_at = self.clock.now();
        let t0 = self.clock.monotonic();
        let operation = if self.drip_feed { "Nachladen (DNC)" } else { "Einlesen in die CNC (DNC)" };
        let profile = self.profile;
        let clock = self.clock;
        let drip = self.drip_feed;
        let mut tracker = ProgressTracker::new(payload);
        let mut link =
            Lsv2Link::new(&mut *self.transport, &profile.protocol, clock, self.token.clone(), &mut *self.events);
        let outcome = run_send(&mut link, profile, clock, payload, &mut tracker, drip, self.pending.take());
        let mut error: Option<UserFacingError> = None;
        let state = match outcome {
            Ok(input) => {
                let state = match &input.end {
                    DncEnd::Finished => SendState::Completed,
                    DncEnd::Aborted(text) | DncEnd::DeclinedInput(text) => {
                        let mut e = UserFacingError::new(format!("Die CNC hat die Übertragung beendet: {text}"));
                        e.causes = vec![
                            "Abbruch an der Steuerung (T BD) oder Speicher voll.".into(),
                            "Die Steuerung hat die Daten nicht angenommen (Antwort mit F und Fehlernummer).".into(),
                        ];
                        e.technical_details = text.clone();
                        e.operation = operation.into();
                        error = Some(e);
                        SendState::Failed
                    }
                };
                self.input = Some(input);
                state
            }
            Err(LinkError::Cancelled) => SendState::Cancelled,
            Err(LinkError::Failed(err)) => {
                error = Some(describe(&err, operation, &profile.id));
                SendState::Failed
            }
        };
        link.emit(Event::SendState(state));
        drop(link);
        self.transport.close();
        SendResult {
            state,
            bytes_total: payload.data.len(),
            bytes_sent: tracker.bytes_done,
            started_at,
            duration_s: self.clock.monotonic() - t0,
            sha256: sha256_hex(&payload.data),
            profile_id: profile.id.clone(),
            port: self.transport.name(),
            simulated: self.transport.is_simulated(),
            error,
            port_left_open: false,
        }
    }
}

/// Program data for the requested identification `ident` (`  %99`), on a copy of `data`:
/// every part of a DIALOG 11 file is closed with `?` and the checksum the control computes
/// ([`d11::complete_checksums`]), and a file whose heads name another program is renumbered
/// when both names are program numbers; otherwise (e.g. `%TT` requested, `%10` in the file)
/// the request is refused with a reason. Files without head lines are sent unchanged. The
/// lines say what was changed (for the protocol and the confirmation).
pub fn adapt_program_name(ident: &str, data: &[u8]) -> Result<(Vec<u8>, Vec<String>), String> {
    let completed = d11::complete_checksums(data);
    let mut notes: Vec<String> = completed.notes.iter().map(|n| format!("Prüfsumme: {n}")).collect();
    if completed.mismatched > 0 {
        notes.push(format!(
            "{} Prüfsumme(n) passten nicht zum Inhalt – Datei wurde nach dem Auslesen geändert oder ist beschädigt",
            completed.mismatched
        ));
    }
    let data = completed.data;
    let names = d11::program_names(&data);
    let Some(file_name) = names.first() else { return Ok((data, notes)) };
    let requested = d11::requested_name(ident);
    let Some(requested) = requested.filter(|r| r != file_name) else { return Ok((data, notes)) };
    if names.iter().any(|n| n != file_name) {
        return Err(format!("Datei enthält mehrere Programme ({}) – CNC fordert %{requested} an", names.join(", ")));
    }
    let numeric = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if !numeric(file_name) || !numeric(&requested) {
        return Err(format!("CNC fordert %{requested} an, die Datei enthält %{file_name}"));
    }
    let r = d11::renumber(&data, file_name, &requested)?;
    notes.push(format!("Programmnummer %{} → %{} angepasst ({} Prüfsummen neu berechnet)", r.from, r.to, r.parts));
    Ok((r.data, notes))
}

fn run_send(
    link: &mut Lsv2Link<'_>,
    profile: &Profile,
    clock: &dyn Clock,
    payload: &TransformResult,
    tracker: &mut ProgressTracker<'_>,
    drip_feed: bool,
    mut pending: Option<Vec<u8>>,
) -> Result<DncInput, LinkError> {
    let block_s = block_time(profile);
    let max_text = usize::try_from(profile.protocol.max_telegram_length).unwrap_or(usize::MAX);
    // T_WA: drip-feed waits while the CNC memory is full (profile limit), else T_GZ-like limit
    let wa_wait = if drip_feed { optional_ms(profile.protocol.drip_feed_ack_timeout_ms) } else { Some(120.0) };
    link.emit(Event::SendState(SendState::OpeningPort));
    if !link.transport().is_open() {
        link.transport().open()?;
    }
    let status = link.transport().modem_status();
    link.emit(Event::Modem(status));
    link.emit(Event::SendState(SendState::WaitingForHandshake));
    if pending.is_none() {
        note(link, "bereit – an der CNC Einlesen (DNC lokal, Gerät 6) bzw. das Programm starten".into());
    }
    let wait = optional_ms(profile.protocol.link_timeout_ms);
    let mut log_lines: Vec<String> = Vec::new();
    loop {
        let request = match pending.take() {
            Some(text) => {
                note(link, format!("Anforderung der CNC wird beantwortet: {}", String::from_utf8_lossy(&text)));
                Request::Input(text)
            }
            None => {
                let request = {
                    let mut log = |s: String| log_lines.push(s);
                    wait_request(link, wait, block_s, &mut log)
                };
                for line in log_lines.drain(..) {
                    note(link, line);
                }
                let Some(request) = request? else {
                    return Err(protocol_error(
                        ErrorKind::Timeout,
                        "Die CNC hat keine Übertragung angefordert (kein TDPP).",
                        link.transport_name(),
                    ));
                };
                request
            }
        };
        match &request {
            Request::Output(_) => {
                let mut log = |s: String| log_lines.push(s);
                decline(link, &request, block_s, "PC wartet auf Einlesen, nicht auf Auslesen", &mut log)?;
                for line in log_lines.drain(..) {
                    note(link, line);
                }
            }
            Request::Input(text) => {
                // live renumbering: the CNC names the program it reads in (TDPP %99); the file
                // heads (%10…) are adapted on a copy, checksums recomputed
                let data = match adapt_program_name(&request.ident(), &payload.data) {
                    Ok((data, lines)) => {
                        for line in lines {
                            note(link, line);
                        }
                        data
                    }
                    Err(reason) => {
                        let mut log = |s: String| log_lines.push(s);
                        decline(link, &request, block_s, &reason, &mut log)?;
                        for line in log_lines.drain(..) {
                            note(link, line);
                        }
                        return Err(protocol_error(ErrorKind::Lsv2Protocol, reason, link.transport_name()));
                    }
                };
                link.emit(Event::SendState(if drip_feed { SendState::DripFeeding } else { SendState::Sending }));
                tracker.start(clock.monotonic());
                link.emit(Event::Progress(tracker.snapshot(clock.monotonic())));
                // steps reach the log live: flushed with every data block
                let live = std::cell::RefCell::new(Vec::new());
                let mut log = |s: String| live.borrow_mut().push(s);
                let mut progress = |l: &mut Lsv2Link<'_>, _blocks: usize, bytes: usize| {
                    let lines: Vec<String> = live.borrow_mut().drain(..).collect();
                    for line in lines {
                        note(l, line);
                    }
                    // the copy can be a few bytes longer (checksums added): progress ends at 100 %
                    let bytes = bytes.min(payload.data.len());
                    let p = tracker.advance(bytes.saturating_sub(tracker.bytes_done), clock.monotonic());
                    l.emit(Event::Progress(p));
                };
                let result = serve_input(link, text, &data, max_text, wa_wait, block_s, &mut log, &mut progress);
                for line in live.take() {
                    note(link, line);
                }
                if result.is_ok() {
                    link.emit(Event::SendState(SendState::Finishing));
                }
                return result;
            }
        }
    }
}

/// Auslesen: receive a program the operator outputs at the CNC (`RDPP`).
pub struct DncProgramReceiver<'a> {
    transport: &'a mut dyn Transport,
    profile: &'a Profile,
    clock: &'a dyn Clock,
    token: &'a CancelToken,
    events: &'a mut dyn EventSink,
    /// Details of the exchange (set after `receive`).
    pub output: Option<DncOutput>,
    /// Readiness without a time limit (see [`DncProgramReceiver::standby`]).
    standby: bool,
    /// Standby only: number of bytes that were not LSV2 (another device or other port settings).
    pub foreign_bytes: usize,
    /// Standby only: identification of an input request (`TDPP`) of the CNC, declined.
    pub declined_input: Option<String>,
    /// Standby: keep an input request unanswered (see [`Self::hold_inputs`]).
    hold: bool,
    /// Standby with [`Self::hold_inputs`]: the request (`TDPP  %10`), not answered yet.
    pub held_input: Option<Vec<u8>>,
    /// Request to decline before waiting (see [`Self::decline_first`]).
    decline_first: Option<Vec<u8>>,
}

impl std::fmt::Debug for DncProgramReceiver<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DncProgramReceiver").finish_non_exhaustive()
    }
}

impl<'a> DncProgramReceiver<'a> {
    pub fn new(
        transport: &'a mut dyn Transport,
        profile: &'a Profile,
        clock: &'a dyn Clock,
        token: &'a CancelToken,
        events: &'a mut dyn EventSink,
    ) -> Self {
        Self {
            transport,
            profile,
            clock,
            token,
            events,
            output: None,
            standby: false,
            foreign_bytes: 0,
            declined_input: None,
            hold: false,
            held_input: None,
            decline_first: None,
        }
    }

    /// Standby: an input request (`TDPP`) is not declined but returned unanswered in
    /// [`Self::held_input`]; the CNC waits for the answer (reaction time T_R 24 s, HB3). The
    /// caller then either sends after the operator's confirmation
    /// ([`DncProgramSender::answering`]) or declines ([`Self::decline_first`]).
    pub fn hold_inputs(mut self) -> Self {
        self.hold = true;
        self
    }

    /// Answer the held input request `request` with "not ready" (`TDPPF`) before waiting.
    pub fn decline_first(mut self, request: Vec<u8>) -> Self {
        self.decline_first = Some(request);
        self
    }

    /// Readiness in the background: wait without a time limit until the CNC outputs (`RDPP`,
    /// then like [`Self::receive_all`]), asks for a program (`TDPP`: declined with `TDPPF`, the
    /// identification is kept in [`Self::declined_input`], DeckelLink never sends without
    /// confirmation) or bytes arrive that are no LSV2 (kept in [`Self::foreign_bytes`] after the
    /// line has been quiet for [`FOREIGN_SILENCE_S`]). Cancelling ends it.
    pub fn standby(mut self) -> Self {
        self.standby = true;
        self
    }

    /// Receive one program; never panics.
    pub fn receive(&mut self) -> ReceiveResult {
        let mut results = self.receive_programs(false);
        results.pop().unwrap_or_else(|| self.empty_result())
    }

    /// Receive every program the CNC outputs in one go ("!!": each program is an own job with
    /// a complete protocol): after a complete program DeckelLink keeps the port open and waits
    /// [`NEXT_REQUEST_S`] for the next `RDPP`. Cancelling after a program keeps what arrived.
    /// Never empty.
    pub fn receive_all(&mut self) -> Vec<ReceiveResult> {
        let mut results = self.receive_programs(true);
        if results.is_empty() {
            results.push(self.empty_result());
        }
        results
    }

    /// Result "no data" (nothing requested by the CNC).
    pub fn empty_result(&self) -> ReceiveResult {
        let now = self.clock.now();
        ReceiveResult {
            state: ReceiveState::TimedOut,
            raw: Vec::new(),
            end_reason: EndReason::NoData,
            started_at: now,
            duration_s: 0.0,
            profile_id: self.profile.id.clone(),
            port: self.transport.name(),
            simulated: self.transport.is_simulated(),
            first_byte_at: None,
            last_byte_at: None,
            error: None,
        }
    }

    fn receive_programs(&mut self, several: bool) -> Vec<ReceiveResult> {
        let profile = self.profile;
        let clock = self.clock;
        let port = self.transport.name();
        let simulated = self.transport.is_simulated();
        let mut results: Vec<ReceiveResult> = Vec::new();
        let standby = self.standby;
        let mut declined: Option<String> = None;
        let mut foreign = 0usize;
        let mut held: Option<Vec<u8>> = None;
        let hold = self.hold;
        let mut link =
            Lsv2Link::new(&mut *self.transport, &profile.protocol, clock, self.token.clone(), &mut *self.events);
        if let Some(request) = self.decline_first.take() {
            let answered =
                if link.transport().is_open() { Ok(()) } else { link.transport().open().map_err(LinkError::from) };
            let mut lines = Vec::new();
            let declined = answered.and_then(|()| {
                let reason = "nicht bestätigt";
                decline(&mut link, &Request::Input(request), block_time(profile), reason, &mut |s| lines.push(s))
            });
            for line in lines {
                note(&mut link, line);
            }
            if let Err(err) = declined {
                let text = match err {
                    LinkError::Cancelled => "abgebrochen".to_string(),
                    LinkError::Failed(e) => e.message,
                };
                note(&mut link, format!("Ablehnung nicht gesendet: {text}"));
            }
        }
        loop {
            let started_at = clock.now();
            let t0 = clock.monotonic();
            let mut first_at = None;
            let first = results.is_empty();
            let wait = if first { optional_ms(profile.receive.first_byte_timeout_ms) } else { Some(NEXT_REQUEST_S) };
            let outcome = if first && standby {
                let mut announce = true;
                loop {
                    let mut inputs = Vec::new();
                    let polled = run_receive(
                        &mut link,
                        profile,
                        clock,
                        t0,
                        &mut first_at,
                        Wait { wait: Some(STANDBY_POLL_S), announce, inputs: Some(&mut inputs), hold },
                    );
                    announce = false;
                    if !matches!(polled, Ok(None)) {
                        break polled;
                    }
                    if let Some(request) = inputs.pop() {
                        let (_, ident) = split_code(&request);
                        if hold {
                            held = Some(request);
                        } else {
                            declined = Some(String::from_utf8_lossy(ident).trim().to_string());
                        }
                        break Ok(None);
                    }
                    if link.ignored_bytes() >= FOREIGN_MIN_BYTES {
                        break drain_foreign(&mut link, clock).map(|n| {
                            foreign = n;
                            None
                        });
                    }
                }
            } else {
                run_receive(
                    &mut link,
                    profile,
                    clock,
                    t0,
                    &mut first_at,
                    Wait { wait, announce: first, inputs: None, hold: false },
                )
            };
            let mut error: Option<UserFacingError> = None;
            let mut more = false;
            let (state, end_reason, raw) = match outcome {
                Ok(None) if !first => break,
                Err(LinkError::Cancelled) if !first => break,
                Ok(None) => (ReceiveState::TimedOut, EndReason::NoData, Vec::new()),
                Ok(Some(output)) => {
                    let result = match &output.end {
                        DncEnd::Finished => {
                            more = several;
                            (ReceiveState::Completed, EndReason::Eot, output.data.clone())
                        }
                        DncEnd::Aborted(text) | DncEnd::DeclinedInput(text) => {
                            let mut e = UserFacingError::new(format!("Die CNC hat die Ausgabe beendet: {text}"));
                            e.causes = vec!["Abbruch an der Steuerung (T BD) oder Fehler an der Steuerung.".into()];
                            e.technical_details = text.clone();
                            e.operation = "Auslesen (DNC)".into();
                            error = Some(e);
                            (ReceiveState::Failed, EndReason::Error, output.data.clone())
                        }
                    };
                    self.output = Some(output);
                    result
                }
                Err(LinkError::Cancelled) => (ReceiveState::Cancelled, EndReason::Cancelled, Vec::new()),
                Err(LinkError::Failed(err)) => {
                    error = Some(describe(&err, "Auslesen (DNC)", &profile.id));
                    (ReceiveState::Failed, EndReason::Error, Vec::new())
                }
            };
            let last_at = (!raw.is_empty()).then(|| clock.now());
            results.push(ReceiveResult {
                state,
                raw,
                end_reason,
                started_at,
                duration_s: clock.monotonic() - t0,
                profile_id: profile.id.clone(),
                port: port.clone(),
                simulated,
                first_byte_at: first_at,
                last_byte_at: last_at,
                error,
            });
            if !more {
                break;
            }
            note(&mut link, format!("Programm {} empfangen – warte 30 s auf ein weiteres (!!)", results.len()));
        }
        let state = results.last().map_or(ReceiveState::TimedOut, |r| r.state);
        link.emit(Event::ReceiveState(state));
        drop(link);
        self.transport.close();
        self.declined_input = declined;
        self.held_input = held;
        self.foreign_bytes = foreign;
        results
    }
}

/// Standby: length of one wait for a request before the line is checked for foreign bytes.
pub const STANDBY_POLL_S: f64 = 1.0;
/// Standby: this many bytes outside of LSV2 frames count as data of another kind.
pub const FOREIGN_MIN_BYTES: usize = 16;
/// Standby: foreign data has ended when the line has been quiet this long.
pub const FOREIGN_SILENCE_S: f64 = 2.0;
/// Standby: never drain foreign data longer than this.
const FOREIGN_MAX_S: f64 = 600.0;

/// Read and discard until the line has been quiet for [`FOREIGN_SILENCE_S`]; number of
/// foreign bytes.
fn drain_foreign(link: &mut Lsv2Link<'_>, clock: &dyn Clock) -> Result<usize, LinkError> {
    let start = clock.monotonic();
    loop {
        let before = link.bytes_read;
        link.wait_event(Some(FOREIGN_SILENCE_S))?;
        link.queue_clear();
        if link.bytes_read == before || clock.monotonic() - start > FOREIGN_MAX_S {
            return Ok(link.ignored_bytes());
        }
    }
}

/// How [`run_receive`] waits.
struct Wait<'v> {
    /// Time limit for the request (`None` = no limit).
    wait: Option<f64>,
    /// Open the port, report the modem lines and "bereit".
    announce: bool,
    /// Standby: collect input requests here (whole request text) and return after the wait
    /// instead of waiting on.
    inputs: Option<&'v mut Vec<Vec<u8>>>,
    /// Standby: leave input requests unanswered (the caller decides).
    hold: bool,
}

fn run_receive(
    link: &mut Lsv2Link<'_>,
    profile: &Profile,
    clock: &dyn Clock,
    t0: f64,
    first_at: &mut Option<chrono::DateTime<chrono::FixedOffset>>,
    mut how: Wait<'_>,
) -> Result<Option<DncOutput>, LinkError> {
    let block_s = block_time(profile);
    let (wait, first) = (how.wait, how.announce);
    if first {
        link.emit(Event::ReceiveState(ReceiveState::OpeningPort));
    }
    if !link.transport().is_open() {
        link.transport().open()?;
    }
    if first {
        let status = link.transport().modem_status();
        link.emit(Event::Modem(status));
        note(link, "bereit – an der CNC Auslesen (DNC lokal, Gerät 6) starten".into());
    }
    if first || how.inputs.is_none() {
        link.emit(Event::ReceiveState(ReceiveState::Listening));
    }
    let mut log_lines: Vec<String> = Vec::new();
    loop {
        let request = {
            let mut log = |s: String| log_lines.push(s);
            wait_request(link, wait, block_s, &mut log)
        };
        for line in log_lines.drain(..) {
            note(link, line);
        }
        let Some(request) = request? else { return Ok(None) };
        match &request {
            Request::Input(text) => {
                if how.hold && how.inputs.is_some() {
                    note(
                        link,
                        format!("CNC fordert an: {} – warte auf die Bestätigung am PC", String::from_utf8_lossy(text)),
                    );
                } else {
                    let mut log = |s: String| log_lines.push(s);
                    let reason = if how.inputs.is_some() {
                        "nichts zum Senden bestätigt"
                    } else {
                        "PC wartet auf Auslesen, nicht auf Einlesen"
                    };
                    decline(link, &request, block_s, reason, &mut log)?;
                    for line in log_lines.drain(..) {
                        note(link, line);
                    }
                }
                if let Some(inputs) = how.inputs.as_mut() {
                    inputs.push(text.clone());
                    return Ok(None);
                }
            }
            Request::Output(text) => {
                *first_at = Some(clock.now());
                link.emit(Event::ReceiveState(ReceiveState::Receiving));
                let live = std::cell::RefCell::new(Vec::new());
                let mut log = |s: String| live.borrow_mut().push(s);
                let mut progress = |l: &mut Lsv2Link<'_>, _blocks: usize, bytes: usize| {
                    let lines: Vec<String> = live.borrow_mut().drain(..).collect();
                    for line in lines {
                        note(l, line);
                    }
                    let elapsed = clock.monotonic() - t0;
                    l.emit(Event::ReceiveProgress(ReceiveProgress {
                        state: ReceiveState::Receiving,
                        bytes_received: bytes,
                        elapsed_s: elapsed,
                        idle_s: 0.0,
                    }));
                };
                let result = serve_output(link, text, None, block_s, &mut log, &mut progress);
                for line in live.take() {
                    note(link, line);
                }
                link.emit(Event::ReceiveState(ReceiveState::Finalizing));
                return result.map(Some);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::FakeClock;
    use crate::transfer::dnc::tests::{protocol, DncCnc};
    use std::sync::Arc;

    fn profile() -> Profile {
        let mut profile =
            crate::profile::builtin_profiles().0.into_iter().find(|p| p.id == "dialog11_lsv2_7e1").unwrap();
        profile.protocol = protocol();
        profile
    }

    fn payload(data: &[u8]) -> TransformResult {
        let mut ends = Vec::new();
        for (i, b) in data.iter().enumerate() {
            if *b == b'\n' {
                ends.push(i + 1);
            }
        }
        TransformResult {
            data: data.to_vec(),
            line_count: ends.len(),
            line_end_offsets: ends,
            ..TransformResult::default()
        }
    }

    #[test]
    fn receiver_reads_one_program() {
        let clock = FakeClock::default();
        let p = profile();
        let mut cnc = DncCnc::new(&p.protocol, Arc::new(clock.clone()), b"RDPP  %10", &[b"%10\r\nN10 G0\r\n"]);
        let mut events: Vec<Event> = Vec::new();
        let token = CancelToken::new();
        let mut receiver = DncProgramReceiver::new(&mut cnc, &p, &clock, &token, &mut events);
        let result = receiver.receive();
        assert_eq!(result.state, ReceiveState::Completed, "{:?}", result.error);
        assert_eq!(result.raw, b"%10\r\nN10 G0\r\n");
        assert!(events.iter().any(|e| matches!(e, Event::Note(n) if n.contains("PTPP"))));
    }

    #[test]
    fn receiver_takes_several_programs_on_one_port() {
        let clock = FakeClock::default();
        let p = profile();
        let mut cnc = DncCnc::new(&p.protocol, Arc::new(clock.clone()), b"RDPP  %TT", &[b"%TT\r\n?\r\n0819\r\n"]);
        cnc.then(b"RDPP  %10", &[b"%10\r\nN10 G0\r\n"]);
        let mut events: Vec<Event> = Vec::new();
        let token = CancelToken::new();
        let results = DncProgramReceiver::new(&mut cnc, &p, &clock, &token, &mut events).receive_all();
        assert_eq!(results.len(), 2);
        assert!(results.iter().all(|r| r.state == ReceiveState::Completed));
        assert_eq!(results[1].raw, b"%10\r\nN10 G0\r\n");
        assert_eq!(cnc.from_pc.iter().filter(|m| m.starts_with("PTPP")).count(), 2);
    }

    #[test]
    fn standby_receives_when_the_cnc_outputs() {
        let clock = FakeClock::default();
        let p = profile();
        let mut cnc = DncCnc::new(&p.protocol, Arc::new(clock.clone()), b"RDPP  %%1", &[b"%%1\r\n?\r\n0000\r\n"]);
        let mut events: Vec<Event> = Vec::new();
        let token = CancelToken::new();
        let mut receiver = DncProgramReceiver::new(&mut cnc, &p, &clock, &token, &mut events).standby();
        let results = receiver.receive_all();
        assert_eq!(results[0].state, ReceiveState::Completed);
        assert_eq!(results[0].raw, b"%%1\r\n?\r\n0000\r\n");
        assert_eq!((receiver.foreign_bytes, receiver.declined_input.clone()), (0, None));
        assert!(events.iter().any(|e| matches!(e, Event::ReceiveState(ReceiveState::Receiving))));
    }

    #[test]
    fn standby_declines_an_input_request_and_reports_it() {
        let clock = FakeClock::default();
        let p = profile();
        let mut cnc = DncCnc::new(&p.protocol, Arc::new(clock.clone()), b"TDPP  %10", &[]);
        let mut events: Vec<Event> = Vec::new();
        let token = CancelToken::new();
        let mut receiver = DncProgramReceiver::new(&mut cnc, &p, &clock, &token, &mut events).standby();
        let results = receiver.receive_all();
        assert!(results.iter().all(|r| r.raw.is_empty()));
        assert_eq!(receiver.declined_input.as_deref(), Some("%10"));
        // never sends without confirmation: only the not-ready answer
        assert_eq!(cnc.from_pc, vec!["TDPPF "]);
    }

    #[test]
    fn standby_holds_an_input_request_until_the_operator_decides() {
        let clock = FakeClock::default();
        let p = profile();
        let mut cnc = DncCnc::new(&p.protocol, Arc::new(clock.clone()), b"TDPP  %10", &[]);
        let mut events: Vec<Event> = Vec::new();
        let token = CancelToken::new();
        let held = {
            let mut receiver =
                DncProgramReceiver::new(&mut cnc, &p, &clock, &token, &mut events).standby().hold_inputs();
            let results = receiver.receive_all();
            assert!(results.iter().all(|r| r.raw.is_empty()));
            assert!(receiver.declined_input.is_none());
            receiver.held_input.take()
        };
        assert_eq!(held.as_deref(), Some(&b"TDPP  %10"[..]));
        // nothing answered yet: the CNC waits
        assert!(cnc.from_pc.is_empty(), "{:?}", cnc.from_pc);
        // confirmed: the held request is answered directly
        let data = b"%10\r\nN10 G0 X10\r\nN20 M30\r\n";
        let mut sender =
            DncProgramSender::new(&mut cnc, &p, &clock, &token, &mut events, false).answering(held.unwrap_or_default());
        let result = sender.send(&payload(data));
        assert_eq!(result.state, SendState::Completed, "{:?}", result.error);
        assert_eq!(cnc.from_pc.first().map(String::as_str), Some("PRPP  %10"));
        assert_eq!(cnc.from_pc.last().map(String::as_str), Some("T FD"));
    }

    #[test]
    fn held_request_not_confirmed_is_declined_when_waiting_again() {
        let clock = FakeClock::default();
        let p = profile();
        let mut cnc = DncCnc::idle(&p.protocol, Arc::new(clock.clone()), &[]);
        // stops the readiness once the decline is reported
        struct StopAfterDecline(CancelToken);
        impl EventSink for StopAfterDecline {
            fn emit(&mut self, event: Event) {
                if matches!(&event, Event::Note(text) if text.contains("TDPPF")) {
                    self.0.cancel();
                }
            }
        }
        let token = CancelToken::new();
        let mut events = StopAfterDecline(token.clone());
        let mut receiver = DncProgramReceiver::new(&mut cnc, &p, &clock, &token, &mut events)
            .standby()
            .hold_inputs()
            .decline_first(b"TDPP  %10".to_vec());
        let _ = receiver.receive_all();
        drop(receiver);
        assert_eq!(cnc.from_pc, vec!["TDPPF "]);
    }

    #[test]
    fn standby_reports_foreign_data_after_the_line_is_quiet() {
        let clock = FakeClock::default();
        let p = profile();
        let mut cnc = DncCnc::idle(&p.protocol, Arc::new(clock.clone()), &[]);
        cnc.noise(&[0x7Fu8; 300]);
        let mut events: Vec<Event> = Vec::new();
        let token = CancelToken::new();
        let mut receiver = DncProgramReceiver::new(&mut cnc, &p, &clock, &token, &mut events).standby();
        let results = receiver.receive_all();
        assert!(results.iter().all(|r| r.raw.is_empty()));
        assert_eq!(receiver.foreign_bytes, 300);
        assert!(cnc.from_pc.is_empty());
    }

    #[test]
    fn sender_answers_input_request_per_hb3() {
        let clock = FakeClock::default();
        let p = profile();
        let mut cnc = DncCnc::new(&p.protocol, Arc::new(clock.clone()), b"TDPP  %99", &[]);
        cnc.interrupt = true;
        let mut line = b"N10 G0 X10 Y20 Z30 F1000 S2000 M3 (".to_vec();
        line.extend(std::iter::repeat_n(b'A', 120));
        line.extend_from_slice(b")\r\n");
        let mut data = b"%99\r\n".to_vec();
        data.extend_from_slice(&line);
        data.extend_from_slice(b"N20 M30\r\n");
        let pl = payload(&data);
        let mut events: Vec<Event> = Vec::new();
        let token = CancelToken::new();
        let mut sender = DncProgramSender::new(&mut cnc, &p, &clock, &token, &mut events, true);
        let result = sender.send(&pl);
        assert_eq!(result.state, SendState::Completed, "{:?}", result.error);
        assert_eq!(result.bytes_sent, data.len());
        let input = sender.input.clone().unwrap();
        assert_eq!(input.ident, "  %99");
        assert_eq!(cnc.from_pc.first().map(String::as_str), Some("PRPP  %99"));
        assert_eq!(cnc.from_pc.last().map(String::as_str), Some("T FD"));
        let sent: Vec<u8> =
            cnc.from_pc.iter().filter_map(|m| m.strip_prefix("R PP")).flat_map(|m| m.as_bytes().to_vec()).collect();
        // the file had no `?` and checksum: the copy sent is closed like the control writes it
        assert_eq!(sent, d11::complete_checksums(&data).data);
        assert!(sent.ends_with(b"N20 M30\r\n?\r\n") || sent.windows(3).any(|w| w == b"\n?\r"));
        assert!(cnc.from_pc.iter().all(|m| m.len() <= 126));
    }

    #[test]
    fn sender_declines_output_request_and_waits() {
        let clock = FakeClock::default();
        let mut p = profile();
        p.protocol.link_timeout_ms = 5000;
        let mut cnc = DncCnc::new(&p.protocol, Arc::new(clock.clone()), b"RDPP  %10", &[]);
        let mut events: Vec<Event> = Vec::new();
        let token = CancelToken::new();
        let result = DncProgramSender::new(&mut cnc, &p, &clock, &token, &mut events, false).send(&payload(b"%1\r\n"));
        assert_eq!(result.state, SendState::Failed);
        assert_eq!(cnc.from_pc, vec!["RDPPF "]);
    }

    #[test]
    fn sender_renumbers_to_requested_program() {
        let clock = FakeClock::default();
        let p = profile();
        let mut cnc = DncCnc::new(&p.protocol, Arc::new(clock.clone()), b"TDPP  %99", &[]);
        let part = b"%10   ( -D11-000028- - - )\r\nN10 G54\r\n";
        let mut data = b"\r\n".to_vec();
        data.extend_from_slice(part);
        data.extend_from_slice(b"?\r\n");
        data.extend_from_slice(crate::tooldb::d11_checksum(part).as_bytes());
        data.extend_from_slice(b"\r\n");
        let pl = payload(&data);
        let mut events: Vec<Event> = Vec::new();
        let token = CancelToken::new();
        let result = DncProgramSender::new(&mut cnc, &p, &clock, &token, &mut events, false).send(&pl);
        assert_eq!(result.state, SendState::Completed, "{:?}", result.error);
        let sent: Vec<u8> =
            cnc.from_pc.iter().filter_map(|m| m.strip_prefix("R PP")).flat_map(|m| m.as_bytes().to_vec()).collect();
        let expected = d11::renumber(&data, "10", "99").unwrap().data;
        assert_eq!(sent, expected);
        assert!(String::from_utf8_lossy(&sent).contains("%99   ( -D11"));
        assert_eq!(pl.data, data, "original stays unchanged");
        assert!(events.iter().any(|e| matches!(e, Event::Note(n) if n.contains("%10 → %99"))));
    }

    #[test]
    fn adapt_program_name_cases() {
        let file = b"%10\r\nN10\r\n?\r\n".to_vec();
        let mut ok = file.clone();
        ok.extend_from_slice(crate::tooldb::d11_checksum(b"%10\r\nN10\r\n").as_bytes());
        ok.extend_from_slice(b"\r\n");
        assert_eq!(adapt_program_name("  %10", &ok).unwrap(), (ok.clone(), Vec::new()));
        assert_eq!(adapt_program_name("  %5", b"N10 G0\r\n").unwrap().0, b"N10 G0\r\n");
        assert!(adapt_program_name("  %TT", &ok).unwrap_err().contains("%TT"));
        // missing checksum: added on the copy, then renumbered
        let (data, notes) = adapt_program_name("  %99", &file).unwrap();
        assert!(notes.iter().any(|l| l.contains("ergänzt")), "{notes:?}");
        assert!(data.starts_with(b"%99\r\n"));
        assert!(d11::complete_checksums(&data).notes.is_empty());
        assert!(adapt_program_name("  %99", &ok).unwrap().1.iter().any(|l| l.contains("%10 → %99")));
    }
}
