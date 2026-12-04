//! DNC protocol of the DIALOG 11 on top of the LSV2 procedure (Steuerungshandbuch 3,
//! "DNC-Protokoll und LSV2-Prozedur", 6003 04 024471 00, 8.90).
//!
//! Every DNC telegram is a separate LSV2 exchange: source `ENQ` → sink `DLE 0` → source
//! `DLE STX` text `DLE ETX` BCC → sink `DLE 1` (or `NAK`) → source `EOT`. Observed at a real
//! FP2A on 2026-12-03: the CNC starts "Auslesen" on device 6 with exactly such an exchange
//! carrying `RDPP  %10`, transparent framing and BCC = XOR(text) ^ ETX.
//!
//! Implemented here (all initiated by the operator at the CNC, "DNC lokal"):
//! - Auslesen (HB3 2-5, CNC → PC): CNC `RDPP`+id → PC `PTPP`+id → CNC `M_RT` → PC `T_NB` →
//!   CNC `R_PP`+data … `T_FD`.
//! - Einlesen and Nachladen (HB3 2-4, 2-6, PC → CNC): CNC `TDPP`+id → PC `PRPP`+id → CNC
//!   `M_RR` → PC `R_PP`+data → CNC `T_NB` … → PC `T_FD`; `T_WA` = wait for the next `T_NB`.
//!   Only offered for a file the operator selected and confirmed on the PC beforehand.
//!
//! Further `RDPP` requests follow for "!!" (every program an own job, HB3 2-5); `T_WA`
//! (interruption by the CNC) makes the PC wait. A request to read into the CNC (`TDPP`) is
//! declined with `TDPPF ` (HB3 `TDPPF_`, not ready); an unknown function is answered with its
//! first four characters plus `F` (HB3 1.). Assumptions not yet confirmed at the machine:
//! `T NB` carries no further text, `R PP` carries the file text unchanged, the wait for a
//! further request after `T_FD` ([`NEXT_REQUEST_S`]).
//!
//! The `_` in the codes of HB3 stands for a space: observed 2026-12-03, the CNC accepted
//! `PTPP  %10` (identification of `RDPP` repeated unchanged) and answered `M RT`. Codes are
//! compared with `_` and space treated alike; DeckelLink sends them with a space.

use crate::clock::{CancelToken, Clock};
use crate::model::ProtocolSettings;
use crate::transfer::lsv2::{ms, protocol_error, EventKind, LinkError, Lsv2Link, ACK0, ACK1, NAK};
use crate::transfer::EventSink;
use crate::transport::{ErrorKind, Transport};

/// Length of a DNC function code (`RDPP`, `T_NB`, …).
pub const CODE_LEN: usize = 4;

/// How a DNC exchange ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DncEnd {
    /// `T_FD`: transfer complete.
    Finished,
    /// `T_BD` or a function echoed with `F`: aborted by the CNC (telegram text).
    Aborted(String),
    /// The CNC asked to read a program into the control (`TDPP`); declined with `TDPPF`.
    DeclinedInput(String),
}

/// Result of "Programm auslesen, DNC lokal".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DncOutput {
    /// Identification of the request (text after `RDPP`).
    pub ident: String,
    /// Concatenated data of all `R_PP` telegrams.
    pub data: Vec<u8>,
    pub blocks: usize,
    pub end: DncEnd,
}

/// Step report for logs (German).
pub type StepLog<'a> = &'a mut dyn FnMut(String);

fn text_of(telegram: &[u8]) -> String {
    String::from_utf8_lossy(telegram).into_owned()
}

/// Function code with `_` written as space (HB3 notation `M_RT` = `M RT` on the line).
pub fn normalized_code(code: &[u8]) -> Vec<u8> {
    code.iter().map(|b| if *b == b'_' { b' ' } else { *b }).collect()
}

/// Function code and the rest of a telegram.
pub fn split_code(telegram: &[u8]) -> (&[u8], &[u8]) {
    let at = CODE_LEN.min(telegram.len());
    (telegram.get(..at).unwrap_or_default(), telegram.get(at..).unwrap_or_default())
}

/// Next DNC telegram from the CNC. Telegrams the CNC sent together in one exchange (observed
/// 2026-12-03: the last `R PP` and `T FD` in one connection) are queued in `link.inbox` and
/// returned one after the other.
pub fn receive_message(
    link: &mut Lsv2Link<'_>,
    timeout_s: Option<f64>,
    block_s: f64,
) -> Result<Option<Vec<u8>>, LinkError> {
    if let Some(text) = link.inbox.pop_front() {
        return Ok(Some(text));
    }
    let texts = receive_exchange(link, timeout_s, block_s)?;
    link.inbox.extend(texts);
    Ok(link.inbox.pop_front())
}

/// Receive one LSV2 exchange of the CNC: answer `ENQ` with `DLE 0`, correct blocks
/// alternately with `DLE 1` / `DLE 0` (otherwise `NAK`), repeat the last answer on a status
/// query (`ENQ`) and return all texts when the CNC ends the exchange with `EOT`.
fn receive_exchange(link: &mut Lsv2Link<'_>, timeout_s: Option<f64>, block_s: f64) -> Result<Vec<Vec<u8>>, LinkError> {
    let mut last: Option<[u8; 2]> = None;
    let mut next = ACK1;
    let mut nak_last = false;
    let mut texts: Vec<Vec<u8>> = Vec::new();
    let mut timeout = timeout_s;
    loop {
        let Some(event) = link.wait_event(timeout)? else {
            if last.is_none() {
                return Ok(texts);
            }
            return Err(protocol_error(
                ErrorKind::Timeout,
                "Die CNC hat das Telegramm nicht abgeschlossen (kein EOT).",
                link.transport_name(),
            ));
        };
        // inside an exchange the CNC must keep the block time
        timeout = Some(block_s);
        match event.kind {
            EventKind::Enq => {
                if nak_last {
                    link.write(&[NAK])?;
                } else {
                    let answer = last.unwrap_or(ACK0);
                    link.write(&answer)?;
                    last = Some(answer);
                }
            }
            EventKind::Telegram => {
                if event.bcc_ok {
                    link.write(&next)?;
                    last = Some(next);
                    next = if next == ACK1 { ACK0 } else { ACK1 };
                    nak_last = false;
                    texts.push(event.text);
                } else {
                    link.write(&[NAK])?;
                    nak_last = true;
                }
            }
            EventKind::Eot => {
                if !texts.is_empty() {
                    return Ok(texts);
                }
                if last.is_some() {
                    return Err(protocol_error(
                        ErrorKind::CncAbort,
                        "Die CNC hat die Übertragung mit EOT abgebrochen.",
                        link.transport_name(),
                    ));
                }
            }
            _ => {}
        }
    }
}

/// Send one DNC telegram as an own LSV2 exchange (`ENQ` … `DLE 1` … `EOT`).
pub fn send_message(link: &mut Lsv2Link<'_>, text: &[u8], ack_s: f64) -> Result<(), LinkError> {
    link.establish()?;
    link.send_telegram(text, Some(ack_s))?;
    link.finish()
}

/// Longest time to get the PC's own `T BD` to the CNC after a cancel or an error. The
/// regular `link_timeout_ms` (120 s) kept the program from reacting for two minutes on
/// 2026-12-04 while the CNC did not take the line; this limit is a DeckelLink choice.
pub const ABORT_NOTICE_S: f64 = 10.0;

/// Send `T BD` (abort by the computer) best effort within [`ABORT_NOTICE_S`].
fn send_abort(link: &mut Lsv2Link<'_>, block_s: f64, log: &mut dyn FnMut(String)) {
    let sent = link
        .establish_within(ABORT_NOTICE_S)
        .and_then(|()| link.send_telegram(b"T BD", Some(block_s)))
        .and_then(|()| link.finish());
    if let Err(err) = sent {
        let reason = match err {
            LinkError::Cancelled => "abgebrochen".to_string(),
            LinkError::Failed(e) => e.message,
        };
        log(format!(
            "T BD hat die CNC nicht erreicht ({reason}) – Übertragung bitte an der Steuerung beenden (Stopp/RESET)."
        ));
    }
}

/// Reaction time T_R of HB3: longest wait for the next telegram inside a transfer.
pub const RESPONSE_S: f64 = 24.0;
/// After a complete program, wait this long for a further `RDPP` (HB3: "!!" outputs every
/// program as an own job with a complete protocol). Assumption, uses T_GZ of HB3 (30 s).
pub const NEXT_REQUEST_S: f64 = 30.0;

/// Not-ready answer to a request (HB3 notation `TDPPF_`, `RDPPF_`): code, `F`, one space.
pub fn not_ready(code: &[u8]) -> Vec<u8> {
    let mut answer = code.to_vec();
    answer.extend_from_slice(b"F ");
    answer
}

/// Answer to an unknown function: its first four characters with `F` appended (HB3 1.).
pub fn unknown_function(telegram: &[u8]) -> Vec<u8> {
    let (code, _) = split_code(telegram);
    let mut answer = code.to_vec();
    answer.push(b'F');
    answer
}

/// Request of the CNC in "DNC lokal".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// `RDPP`+id: the CNC outputs a program (Auslesen, CNC → PC).
    Output(Vec<u8>),
    /// `TDPP`+id: the CNC wants to read a program (Einlesen or Nachladen, PC → CNC).
    Input(Vec<u8>),
}

impl Request {
    /// Identification (text after the four-character code), e.g. `  %10`.
    pub fn ident(&self) -> String {
        let (Request::Output(t) | Request::Input(t)) = self;
        text_of(split_code(t).1)
    }
}

/// Wait for a request of the CNC; unknown functions are answered with their first four
/// characters plus `F` and waiting goes on. `None` when nothing arrived within `wait_s`.
pub fn wait_request(
    link: &mut Lsv2Link<'_>,
    wait_s: Option<f64>,
    block_s: f64,
    log: &mut dyn FnMut(String),
) -> Result<Option<Request>, LinkError> {
    loop {
        let Some(request) = receive_message(link, wait_s, block_s)? else {
            return Ok(None);
        };
        log(format!("CNC → PC: {}", text_of(&request)));
        let (code, _) = split_code(&request);
        match code {
            b"RDPP" => return Ok(Some(Request::Output(request))),
            b"TDPP" => return Ok(Some(Request::Input(request))),
            // A late transfer end or flow message (e.g. the CNC's `T BD000` after an abort)
            // belongs to a finished transfer: it is no function, so no `F` answer (observed
            // 2026-12-04 after an abort; HB3 lists no `F` answer for `T` messages).
            [b'T', b' ', ..] => {
                log("Meldung gehört zu keiner laufenden Übertragung – keine Antwort".into());
            }
            _ => {
                let answer = unknown_function(&request);
                log(format!("PC → CNC: {} (unbekannte Funktion, laut HB3 mit F zurück)", text_of(&answer)));
                send_message(link, &answer, block_s)?;
            }
        }
    }
}

/// Answer a request with "not ready" (`RDPPF ` / `TDPPF `).
pub fn decline(
    link: &mut Lsv2Link<'_>,
    request: &Request,
    block_s: f64,
    reason: &str,
    log: &mut dyn FnMut(String),
) -> Result<(), LinkError> {
    let code: &[u8] = match request {
        Request::Output(_) => b"RDPP",
        Request::Input(_) => b"TDPP",
    };
    let answer = not_ready(code);
    log(format!("PC → CNC: {} ({reason})", text_of(&answer)));
    send_message(link, &answer, block_s)
}

/// Progress report: `(blocks, bytes)` after every data telegram.
pub type BlockProgress<'a> = &'a mut dyn FnMut(&mut Lsv2Link<'_>, usize, usize);

/// Serve one `RDPP` request: `PTPP`+id, then `T NB` after `M RT` and every `R PP` until
/// `T FD`, `T BD` or a not-ready answer. `T WA` (interruption by the CNC) is answered with
/// nothing; the PC waits up to `wait_s` for the CNC to continue.
pub fn serve_output(
    link: &mut Lsv2Link<'_>,
    request: &[u8],
    wait_s: Option<f64>,
    block_s: f64,
    log: &mut dyn FnMut(String),
    progress: BlockProgress<'_>,
) -> Result<DncOutput, LinkError> {
    let (_, ident) = split_code(request);
    let mut answer = b"PTPP".to_vec();
    answer.extend_from_slice(ident);
    collect_output(link, &answer, b"R PP", wait_s, block_s, log, progress)
}

/// Send `request` (`PTPP`+id, `PTCD`, `PTPD`+id) and collect the answer of the CNC: after
/// `M RT` one `T NB` per data telegram `data_code` until `T FD`, `T BD` or an `F` answer.
pub fn collect_output(
    link: &mut Lsv2Link<'_>,
    request: &[u8],
    data_code: &[u8],
    wait_s: Option<f64>,
    block_s: f64,
    log: &mut dyn FnMut(String),
    progress: BlockProgress<'_>,
) -> Result<DncOutput, LinkError> {
    let (_, ident) = split_code(request);
    log(format!("PC → CNC: {}", text_of(request)));
    send_message(link, request, block_s)?;
    let mut output = DncOutput { ident: text_of(ident), data: Vec::new(), blocks: 0, end: DncEnd::Finished };
    let mut expect_ready = true;
    let mut timeout = Some(RESPONSE_S);
    loop {
        let Some(message) = receive_message(link, timeout, block_s)? else {
            return Err(protocol_error(
                ErrorKind::Timeout,
                "Keine Antwort der CNC innerhalb der Reaktionszeit (24 s).",
                link.transport_name(),
            ));
        };
        timeout = Some(RESPONSE_S);
        let (code, rest) = split_code(&message);
        let code = normalized_code(code);
        let short = if is_data(&code, data_code) {
            format!("{} + {} Zeichen", text_of(&code), rest.len())
        } else {
            text_of(&message)
        };
        log(format!("CNC → PC: {short}"));
        match code.as_slice() {
            b"M RT" if expect_ready => expect_ready = false,
            c if is_data(c, data_code) && !expect_ready => {
                output.data.extend_from_slice(rest);
                output.blocks += 1;
                progress(link, output.blocks, output.data.len());
            }
            b"T WA" => {
                log("Unterbrechung durch die CNC (T WA) – warte auf Fortsetzung".into());
                timeout = wait_s;
                continue;
            }
            b"T FD" => {
                output.end = DncEnd::Finished;
                return Ok(output);
            }
            b"T BD" => {
                output.end = DncEnd::Aborted(text_of(&message));
                return Ok(output);
            }
            _ if message.get(CODE_LEN) == Some(&b'F') => {
                output.end = DncEnd::Aborted(text_of(&message));
                return Ok(output);
            }
            _ => {
                output.end = DncEnd::Aborted(format!("Unerwartet: {}", text_of(&message)));
                return Ok(output);
            }
        }
        if !link.inbox.is_empty() {
            // the CNC already sent the next telegram in the same exchange
            continue;
        }
        log("PC → CNC: T NB".into());
        send_message(link, b"T NB", block_s)?;
    }
}

/// Data telegram of the expected kind. `R *` accepts every `R` code except `R CL` (used for
/// the directory, whose data code is not verified at the FP2A).
fn is_data(code: &[u8], data_code: &[u8]) -> bool {
    if data_code == b"R *" {
        return code.starts_with(b"R ") && code != b"R CL";
    }
    code == data_code
}

/// Largest text of a DNC telegram (HB3 chapter 3: at most 126 characters).
pub const MAX_TEXT: usize = 126;

/// Split program data into `R PP` portions of at most `max_data` bytes, cut after a line end
/// where possible: `(start, end)` offsets.
pub fn data_chunks(data: &[u8], max_data: usize) -> Vec<(usize, usize)> {
    let max_data = max_data.max(1);
    let mut chunks = Vec::new();
    let mut start = 0usize;
    while start < data.len() {
        let hard = (start + max_data).min(data.len());
        let window = data.get(start..hard).unwrap_or_default();
        let end = if hard == data.len() {
            hard
        } else {
            match window.iter().rposition(|b| *b == b'\n') {
                Some(at) => start + at + 1,
                None => hard,
            }
        };
        chunks.push((start, end));
        start = end;
    }
    chunks
}

/// Result of an "Einlesen" or "Nachladen" (PC → CNC).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DncInput {
    /// Identification the CNC asked for (text after `TDPP`).
    pub ident: String,
    pub blocks: usize,
    pub bytes_sent: usize,
    pub end: DncEnd,
}

/// Serve one `TDPP` request with `data` (HB3 2-4 Einlesen, 2-6 Nachladen): `PRPP`+id, after
/// `M RR` one `R PP`+data per `T NB` of the CNC, finally `T FD`. `T WA` (interruption or
/// memory full while drip-feeding) makes the PC wait up to `wait_s` for the next `T NB`.
/// Cancelling after `PRPP` sends `T BD` (abort by the computer).
#[allow(clippy::too_many_arguments)]
pub fn serve_input(
    link: &mut Lsv2Link<'_>,
    request: &[u8],
    data: &[u8],
    max_text: usize,
    wait_s: Option<f64>,
    block_s: f64,
    log: &mut dyn FnMut(String),
    progress: BlockProgress<'_>,
) -> Result<DncInput, LinkError> {
    let (_, ident) = split_code(request);
    let mut answer = b"PRPP".to_vec();
    answer.extend_from_slice(ident);
    log(format!("PC → CNC: {}", text_of(&answer)));
    send_message(link, &answer, block_s)?;
    let mut input = DncInput { ident: text_of(ident), blocks: 0, bytes_sent: 0, end: DncEnd::Finished };
    let result = feed_input(link, data, max_text, wait_s, block_s, log, progress, &mut input);
    match result {
        Err(LinkError::Cancelled) => {
            // the CNC must not wait for data that never comes: abort by the computer
            link.set_token(CancelToken::new());
            log("PC → CNC: T BD (Abbruch durch den Benutzer)".into());
            send_abort(link, block_s, log);
            Err(LinkError::Cancelled)
        }
        Err(LinkError::Failed(err)) => {
            // likewise after a timeout or protocol error: end the transfer at the CNC (best
            // effort, the line may be gone) instead of leaving it waiting for data
            log(format!("PC → CNC: T BD (Übertragung beendet: {})", err.message));
            send_abort(link, block_s, log);
            Err(LinkError::Failed(err))
        }
        Ok(()) => Ok(input),
    }
}

/// Wait for the next answer of the CNC; `T WA` extends the wait. `Ok(None)` = `T NB`/`M RR`.
fn cnc_answer(
    link: &mut Lsv2Link<'_>,
    expected: &[u8],
    wait_s: Option<f64>,
    block_s: f64,
    log: &mut dyn FnMut(String),
) -> Result<Option<DncEnd>, LinkError> {
    let mut timeout = Some(RESPONSE_S);
    loop {
        let Some(message) = receive_message(link, timeout, block_s)? else {
            let text = match timeout {
                Some(t) if t != RESPONSE_S => format!(
                    "Die CNC hat nach „Speicher voll“ (T WA) {} s lang nicht mit T NB weitergemacht \
                     (Profil: Quittungs-Timeout Nachladebetrieb). Abgearbeitet wurde in dieser Zeit nichts.",
                    t.round()
                ),
                _ => "Keine Antwort der CNC innerhalb der Reaktionszeit (24 s).".to_string(),
            };
            return Err(protocol_error(ErrorKind::Timeout, text, link.transport_name()));
        };
        log(format!("CNC → PC: {}", text_of(&message)));
        let (code, _) = split_code(&message);
        let code = normalized_code(code);
        if code.as_slice() == expected {
            return Ok(None);
        }
        match code.as_slice() {
            b"T WA" => {
                log("CNC unterbricht bzw. Speicher voll (T WA) – warte auf T NB".into());
                timeout = wait_s;
            }
            b"T BD" => return Ok(Some(DncEnd::Aborted(text_of(&message)))),
            _ if message.get(CODE_LEN) == Some(&b'F') => return Ok(Some(DncEnd::Aborted(text_of(&message)))),
            _ => return Ok(Some(DncEnd::Aborted(format!("Unerwartet: {}", text_of(&message))))),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn feed_input(
    link: &mut Lsv2Link<'_>,
    data: &[u8],
    max_text: usize,
    wait_s: Option<f64>,
    block_s: f64,
    log: &mut dyn FnMut(String),
    progress: BlockProgress<'_>,
    input: &mut DncInput,
) -> Result<(), LinkError> {
    if let Some(end) = cnc_answer(link, b"M RR", Some(RESPONSE_S), block_s, log)? {
        input.end = end;
        return Ok(());
    }
    let max_data = max_text.min(MAX_TEXT).saturating_sub(CODE_LEN).max(1);
    for (start, end) in data_chunks(data, max_data) {
        let mut telegram = b"R PP".to_vec();
        telegram.extend_from_slice(data.get(start..end).unwrap_or_default());
        log(format!("PC → CNC: R PP + {} Zeichen", end - start));
        send_message(link, &telegram, block_s)?;
        input.blocks += 1;
        input.bytes_sent = end;
        progress(link, input.blocks, end);
        if let Some(stop) = cnc_answer(link, b"T NB", wait_s, block_s, log)? {
            input.end = stop;
            return Ok(());
        }
    }
    log("PC → CNC: T FD".into());
    send_message(link, b"T FD", block_s)?;
    input.end = DncEnd::Finished;
    Ok(())
}

/// Receive programs the operator outputs at the CNC in "DNC lokal" (CNC → PC). Waits for the
/// first request until cancelled or `wait_s`; after each complete program it waits
/// [`NEXT_REQUEST_S`] for a further request (output of several programs with "!!"). A
/// cancellation after at least one program returns the programs received so far.
#[allow(clippy::too_many_arguments)]
pub fn dnc_output(
    transport: &mut dyn Transport,
    protocol: &ProtocolSettings,
    wait_s: Option<f64>,
    clock: &dyn Clock,
    token: &CancelToken,
    events: &mut dyn EventSink,
    log: StepLog<'_>,
) -> Result<Vec<DncOutput>, LinkError> {
    let block_s = ms(protocol.ack_timeout_ms).max(3.0);
    let mut link = Lsv2Link::new(transport, protocol, clock, token.clone(), events);
    let mut outputs: Vec<DncOutput> = Vec::new();
    let mut no_progress = |_: &mut Lsv2Link<'_>, _: usize, _: usize| {};
    loop {
        let wait = if outputs.is_empty() { wait_s } else { Some(NEXT_REQUEST_S) };
        let request = match wait_request(&mut link, wait, block_s, &mut *log) {
            Ok(Some(request)) => request,
            Ok(None) if outputs.is_empty() => {
                return Err(protocol_error(ErrorKind::Timeout, "Keine Anforderung der CNC.", link.transport_name()));
            }
            Err(LinkError::Cancelled) if !outputs.is_empty() => return Ok(outputs),
            Ok(None) => return Ok(outputs),
            Err(err) => return Err(err),
        };
        let output = match request {
            Request::Output(request) => {
                match serve_output(&mut link, &request, wait_s, block_s, &mut *log, &mut no_progress) {
                    Ok(output) => output,
                    Err(LinkError::Cancelled) if !outputs.is_empty() => return Ok(outputs),
                    Err(err) => return Err(err),
                }
            }
            Request::Input(ref text) => {
                decline(&mut link, &request, block_s, "Einlesen in die CNC wird hier nicht angeboten", &mut *log)?;
                DncOutput {
                    ident: request.ident(),
                    data: Vec::new(),
                    blocks: 0,
                    end: DncEnd::DeclinedInput(text_of(text)),
                }
            }
        };
        let finished = output.end == DncEnd::Finished;
        outputs.push(output);
        if !finished {
            return Ok(outputs);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::clock::FakeClock;
    use crate::model::BccMode;
    use crate::transfer::lsv2::{encode_telegram, FrameDecoder, EOT};
    use crate::transfer::NoEvents;
    use crate::transport::{ModemStatus, TransportError};
    use std::collections::VecDeque;
    use std::sync::Arc;

    /// Test CNC behaving as described in HB3 for "Auslesen, DNC lokal".
    #[derive(Debug)]
    pub(crate) struct DncCnc {
        clock: Arc<dyn Clock>,
        protocol: ProtocolSettings,
        out: VecDeque<u8>,
        decoder: FrameDecoder,
        pending: VecDeque<Vec<u8>>,
        sending: Option<Vec<u8>>,
        waiting_ack1: bool,
        received: Option<Vec<u8>>,
        blocks: VecDeque<Vec<u8>>,
        /// Further programs ("!!"): request and blocks, started after `T FD`.
        next: VecDeque<(Vec<u8>, Vec<Vec<u8>>)>,
        /// Send `T WA` before the first data block.
        pub(crate) interrupt: bool,
        /// Telegram sent after the PC answered an unknown function with `F`.
        pub(crate) after_f: Option<Vec<u8>>,
        /// Send the last data block and `T FD` in one exchange (observed at the FP2A).
        pub(crate) combine_last: bool,
        second: Option<Vec<u8>>,
        waiting_ack0: bool,
        /// Data telegram code (`R PP`, `R CD` after `PTCD`, `R PD` after `PTPD`).
        data_code: Vec<u8>,
        /// DNC extern: answer `PTPP` with `PTPPF 12` (program missing).
        pub(crate) refuse_fetch: bool,
        /// DNC extern with a program memory (name → file); `None` = scripted blocks.
        pub(crate) memory: Option<std::collections::BTreeMap<String, Vec<u8>>>,
        /// Identification spelling the control accepts (`PTPP`, `PRPP`, `R CL`); others are
        /// refused with `…F 101` like at the FP2A. `None` = any.
        pub(crate) ident_ok: Option<fn(&[u8]) -> bool>,
        /// Like the FP2A on 2026-12-03: a request within this many seconds after the last
        /// telegram is handled as a repeat of the previous request. `None` = no such effect.
        pub(crate) min_gap: Option<f64>,
        last_request: Option<Vec<u8>>,
        last_seen: f64,
        /// `T BD` is handled like `T NB` (control that keeps on sending).
        pub(crate) ignore_abort: bool,
        /// Nachladen with a memory that stays full: every `R PP` is answered with `T WA` only.
        pub(crate) memory_full: bool,
        /// Like the FP2A on 2026-12-04: after the first data block the CNC goes silent and
        /// does not answer the PC's `ENQ` any more.
        pub(crate) silent_after_data: bool,
        silent: bool,
        /// Program being read in (`PRPP` … `T FD`).
        receiving: Option<(String, Vec<u8>)>,
        pub(crate) from_pc: Vec<String>,
        open: bool,
    }

    impl DncCnc {
        pub(crate) fn new(
            protocol: &ProtocolSettings,
            clock: Arc<dyn Clock>,
            request: &[u8],
            blocks: &[&[u8]],
        ) -> Self {
            Self {
                clock,
                protocol: protocol.clone(),
                out: VecDeque::new(),
                decoder: FrameDecoder::new(protocol, 4096),
                pending: VecDeque::from([request.to_vec()]),
                sending: None,
                waiting_ack1: false,
                received: None,
                blocks: blocks.iter().map(|b| b.to_vec()).collect(),
                next: VecDeque::new(),
                interrupt: false,
                after_f: None,
                combine_last: false,
                second: None,
                waiting_ack0: false,
                data_code: b"R PP".to_vec(),
                refuse_fetch: false,
                memory: None,
                ident_ok: None,
                min_gap: None,
                last_request: None,
                last_seen: 0.0,
                ignore_abort: false,
                memory_full: false,
                silent_after_data: false,
                silent: false,
                receiving: None,
                from_pc: Vec::new(),
                open: false,
            }
        }

        /// CNC in DNC extern: sends nothing by itself, answers the jobs of the PC.
        pub(crate) fn idle(protocol: &ProtocolSettings, clock: Arc<dyn Clock>, blocks: &[&[u8]]) -> Self {
            let mut cnc = Self::new(protocol, clock, b"", blocks);
            cnc.pending.clear();
            cnc
        }

        /// Bytes that are no LSV2 (e.g. a parameter output with other port settings).
        pub(crate) fn noise(&mut self, bytes: &[u8]) {
            self.out.extend(bytes.iter().copied());
        }

        /// A further telegram the CNC sends by itself after the queued ones.
        pub(crate) fn also_send(&mut self, message: &[u8]) {
            self.pending.push_back(message.to_vec());
        }

        pub(crate) fn then(&mut self, request: &[u8], blocks: &[&[u8]]) {
            self.next.push_back((request.to_vec(), blocks.iter().map(|b| b.to_vec()).collect()));
        }

        fn kick(&mut self) {
            if self.sending.is_none() {
                if let Some(next) = self.pending.pop_front() {
                    self.sending = Some(next);
                    self.out.push_back(crate::transfer::lsv2::ENQ);
                }
            }
        }

        fn name_of(message: &[u8]) -> String {
            let text = String::from_utf8_lossy(message.get(CODE_LEN..).unwrap_or_default()).into_owned();
            let text = text.trim();
            text.strip_prefix('%').unwrap_or(text).to_string()
        }

        /// Answer of a CNC with a program memory; `false` = not a memory job.
        fn process_memory(&mut self, message: &[u8]) -> bool {
            let Some(memory) = self.memory.as_mut() else { return false };
            let name = Self::name_of(message);
            let job = [b"PTPP".as_slice(), b"PRPP", b"R CL"].into_iter().find(|c| message.starts_with(c));
            if let (Some(code), Some(ok)) = (job, self.ident_ok) {
                if !ok(message.get(CODE_LEN..).unwrap_or_default()) {
                    let mut answer = code.to_vec();
                    answer.extend_from_slice(b"F 101");
                    self.pending.push_back(answer);
                    return true;
                }
            }
            if message.starts_with(b"PTPP") {
                match memory.get(&name) {
                    Some(data) => {
                        self.blocks = data.chunks(60).map(<[u8]>::to_vec).collect();
                        self.data_code = b"R PP".to_vec();
                        self.pending.push_back(b"M RT  ".to_vec());
                    }
                    None => self.pending.push_back(b"PTPPF 12".to_vec()),
                }
            } else if message.starts_with(b"PTCD") {
                let list: Vec<String> = memory.keys().map(|k| format!("%{k}")).collect();
                self.blocks = VecDeque::from([format!("{}\r\n", list.join("  ")).into_bytes()]);
                self.data_code = b"R CD".to_vec();
                self.pending.push_back(b"M RT  ".to_vec());
            } else if message.starts_with(b"PRPP") {
                if memory.contains_key(&name) {
                    self.pending.push_back(b"PRPPF 1".to_vec());
                } else {
                    self.receiving = Some((name, Vec::new()));
                    self.pending.push_back(b"M RR  ".to_vec());
                }
            } else if message.starts_with(b"R PP") && self.receiving.is_some() {
                if let Some((_, data)) = self.receiving.as_mut() {
                    data.extend_from_slice(message.get(CODE_LEN..).unwrap_or_default());
                }
                self.pending.push_back(b"T NB".to_vec());
            } else if message.starts_with(b"T FD") {
                if let Some((name, data)) = self.receiving.take() {
                    memory.insert(name, data);
                }
            } else if message.starts_with(b"R CL") {
                if memory.remove(&name).is_some() {
                    self.pending.push_back(b"M OK".to_vec());
                } else {
                    self.pending.push_back(b"R CLF 5".to_vec());
                }
            } else {
                return false;
            }
            true
        }

        fn process(&mut self, message: &[u8]) {
            self.from_pc.push(String::from_utf8_lossy(message).into_owned());
            let now = self.clock.monotonic();
            let mut message = message.to_vec();
            let is_request =
                [b"PTPP".as_slice(), b"PRPP", b"R CL", b"PTCD", b"PTPD"].iter().any(|c| message.starts_with(c));
            if is_request {
                if let (Some(gap), Some(previous)) = (self.min_gap, self.last_request.clone()) {
                    if now - self.last_seen < gap {
                        message = previous;
                    }
                }
                self.last_request = Some(message.clone());
            }
            self.last_seen = now;
            if message == b"T BD" && self.ignore_abort {
                message = b"T NB".to_vec();
            }
            let message = message.as_slice();
            if message == b"T BD" {
                self.blocks.clear();
                self.receiving = None;
                return;
            }
            if self.process_memory(message) {
                return;
            }
            if message.starts_with(b"PRPP") {
                self.pending.push_back(b"M RR ".to_vec());
            } else if message.starts_with(b"R PP") && self.memory_full {
                self.pending.push_back(b"T WA 12".to_vec());
            } else if message.starts_with(b"R PP") {
                if std::mem::take(&mut self.interrupt) {
                    self.pending.push_back(b"T WA 12".to_vec());
                }
                self.pending.push_back(b"T NB".to_vec());
            } else if message.starts_with(b"PTPP") && self.refuse_fetch {
                self.pending.push_back(b"PTPPF 12".to_vec());
            } else if message.starts_with(b"PTPP") || message.starts_with(b"PTCD") || message.starts_with(b"PTPD") {
                self.data_code = match message.get(..4) {
                    Some(b"PTCD") => b"R CD".to_vec(),
                    Some(b"PTPD") => b"R PD".to_vec(),
                    _ => b"R PP".to_vec(),
                };
                self.pending.push_back(b"M RT".to_vec());
            } else if message.starts_with(b"R CL") {
                self.pending.push_back(b"M OK".to_vec());
            } else if message == b"T NB" {
                if std::mem::take(&mut self.interrupt) {
                    self.pending.push_back(b"T WA 12".to_vec());
                }
                match self.blocks.pop_front() {
                    Some(block) => {
                        let mut t = self.data_code.clone();
                        t.extend_from_slice(&block);
                        self.pending.push_back(t);
                        if self.combine_last && self.blocks.is_empty() {
                            self.second = Some(b"T FD".to_vec());
                        }
                    }
                    None => {
                        self.pending.push_back(b"T FD".to_vec());
                        if let Some((request, blocks)) = self.next.pop_front() {
                            self.pending.push_back(request);
                            self.blocks = blocks.into();
                        }
                    }
                }
            } else if message.len() == CODE_LEN + 1 && message.ends_with(b"F") {
                if let Some(next) = self.after_f.take() {
                    self.pending.push_back(next);
                }
            }
        }
    }

    impl Transport for DncCnc {
        fn name(&self) -> String {
            "TEST-CNC".into()
        }
        fn is_open(&self) -> bool {
            self.open
        }
        fn is_simulated(&self) -> bool {
            true
        }
        fn open(&mut self) -> Result<(), TransportError> {
            self.open = true;
            self.kick();
            Ok(())
        }
        fn close(&mut self) {
            self.open = false;
        }
        fn write(&mut self, data: &[u8], _cancel: &CancelToken) -> Result<usize, TransportError> {
            for event in self.decoder.feed(data) {
                match event.kind {
                    EventKind::Ack0 if self.waiting_ack0 => {
                        self.out.push_back(EOT);
                        self.waiting_ack0 = false;
                        self.sending = None;
                    }
                    EventKind::Ack1 if self.waiting_ack1 && self.second.is_some() => {
                        if let Some(text) = self.second.take() {
                            self.out.extend(encode_telegram(&text, &self.protocol).unwrap_or_default());
                        }
                        self.waiting_ack1 = false;
                        self.waiting_ack0 = true;
                    }
                    EventKind::Ack0 if !self.waiting_ack1 => {
                        if let Some(text) = &self.sending {
                            let frame = encode_telegram(text, &self.protocol).unwrap_or_default();
                            self.out.extend(frame);
                            self.waiting_ack1 = true;
                        }
                    }
                    EventKind::Ack1 if self.waiting_ack1 => {
                        self.out.push_back(EOT);
                        self.waiting_ack1 = false;
                        self.sending = None;
                    }
                    EventKind::Enq if self.silent => {}
                    EventKind::Enq => self.out.extend(ACK0),
                    EventKind::Telegram => {
                        self.out.extend(ACK1);
                        if self.silent_after_data && event.text.starts_with(b"R PP") {
                            self.silent = true;
                        }
                        self.received = Some(event.text);
                    }
                    EventKind::Eot => {
                        if let Some(message) = self.received.take() {
                            if !self.silent {
                                self.process(&message);
                            }
                        }
                    }
                    _ => {}
                }
            }
            self.kick();
            Ok(data.len())
        }
        fn read(&mut self, max: usize, cancel: &CancelToken) -> Result<Vec<u8>, TransportError> {
            if self.out.is_empty() {
                self.clock.sleep(0.05, Some(cancel));
                return Ok(Vec::new());
            }
            let count = max.max(1).min(self.out.len());
            Ok(self.out.drain(..count).collect())
        }
        fn out_waiting(&mut self) -> usize {
            0
        }
        fn modem_status(&mut self) -> ModemStatus {
            ModemStatus::default()
        }
        fn set_control_lines(&mut self, _rts: Option<bool>, _dtr: Option<bool>) -> Result<(), TransportError> {
            Ok(())
        }
        fn reset_input(&mut self) {}
    }

    pub(crate) fn protocol() -> ProtocolSettings {
        ProtocolSettings { transparent: true, bcc_mode: BccMode::TextEtx, ..ProtocolSettings::default() }
    }

    #[test]
    fn directory_accepts_any_r_data_code() {
        assert!(is_data(b"R CD", b"R *"));
        assert!(is_data(b"R PD", b"R *"));
        assert!(!is_data(b"R CL", b"R *"));
        assert!(!is_data(b"T FD", b"R *"));
        assert!(!is_data(b"R CD", b"R PP"));
    }

    #[test]
    fn output_dnc_local_follows_hb3() {
        let clock = FakeClock::default();
        let p = protocol();
        let mut cnc = DncCnc::new(
            &p,
            Arc::new(clock.clone()),
            b"RDPP  %10",
            &[b"%10   ( -D11-000028- - - )\r\n?\r\n0388\r\n", b"%10*%\r\nN10 G54\r\n?\r\n0716\r\n"],
        );
        cnc.open().unwrap();
        let mut steps = Vec::new();
        let results =
            dnc_output(&mut cnc, &p, Some(10.0), &clock, &CancelToken::new(), &mut NoEvents, &mut |s| steps.push(s))
                .unwrap();
        assert_eq!(results.len(), 1);
        let result = &results[0];
        assert_eq!(result.end, DncEnd::Finished, "{steps:?}");
        assert_eq!(result.ident, "  %10");
        assert_eq!(result.blocks, 2);
        assert!(result.data.starts_with(b"%10   ("));
        assert_eq!(cnc.from_pc, vec!["PTPP  %10", "T NB", "T NB", "T NB"]);
    }

    #[test]
    fn input_request_is_declined() {
        let clock = FakeClock::default();
        let p = protocol();
        let mut cnc = DncCnc::new(&p, Arc::new(clock.clone()), b"TDPP  %99", &[]);
        cnc.open().unwrap();
        let results =
            dnc_output(&mut cnc, &p, Some(10.0), &clock, &CancelToken::new(), &mut NoEvents, &mut |_| {}).unwrap();
        assert!(matches!(results[0].end, DncEnd::DeclinedInput(_)));
        assert_eq!(cnc.from_pc, vec!["TDPPF "]);
    }

    #[test]
    fn several_programs_interruption_and_unknown_function() {
        let clock = FakeClock::default();
        let p = protocol();
        let mut cnc = DncCnc::new(&p, Arc::new(clock.clone()), b"XYZW 1", &[b"%1\r\n?\r\n0000\r\n"]);
        cnc.after_f = Some(b"RDPP  %1".to_vec());
        cnc.interrupt = true;
        cnc.then(b"RDPP  %2", &[b"%2\r\n?\r\n0000\r\n"]);
        cnc.open().unwrap();
        let mut steps = Vec::new();
        let results =
            dnc_output(&mut cnc, &p, Some(60.0), &clock, &CancelToken::new(), &mut NoEvents, &mut |s| steps.push(s))
                .unwrap();
        assert_eq!(results.len(), 2, "{steps:?}");
        assert_eq!(results[0].ident, "  %1");
        assert_eq!(results[1].ident, "  %2");
        assert!(results.iter().all(|r| r.end == DncEnd::Finished && r.blocks == 1));
        assert_eq!(cnc.from_pc, vec!["XYZWF", "PTPP  %1", "T NB", "T NB", "PTPP  %2", "T NB", "T NB"]);
        assert!(steps.iter().any(|s| s.contains("T WA")), "{steps:?}");
    }

    #[test]
    fn late_abort_of_the_cnc_is_not_answered() {
        let clock = FakeClock::default();
        let p = protocol();
        let mut cnc = DncCnc::new(&p, Arc::new(clock.clone()), b"T BD000", &[b"%1\r\n?\r\n0000\r\n"]);
        cnc.also_send(b"RDPP  %1");
        cnc.open().unwrap();
        let mut steps = Vec::new();
        let results =
            dnc_output(&mut cnc, &p, Some(60.0), &clock, &CancelToken::new(), &mut NoEvents, &mut |s| steps.push(s))
                .unwrap();
        assert_eq!(results.len(), 1, "{steps:?}");
        assert_eq!(results[0].end, DncEnd::Finished);
        assert!(!cnc.from_pc.iter().any(|t| t.starts_with("T BDF")), "{:?}", cnc.from_pc);
        assert!(steps.iter().any(|s| s.contains("keine Antwort")), "{steps:?}");
    }

    #[test]
    fn last_block_and_end_in_one_exchange_are_both_used() {
        let clock = FakeClock::default();
        let p = protocol();
        let mut cnc =
            DncCnc::new(&p, Arc::new(clock.clone()), b"RDPP  %MPG?", &[b"%MPG00\r\n", b"M45119 0\r\n?\r\nB8B4\r\n"]);
        cnc.combine_last = true;
        cnc.open().unwrap();
        let results =
            dnc_output(&mut cnc, &p, Some(10.0), &clock, &CancelToken::new(), &mut NoEvents, &mut |_| {}).unwrap();
        assert_eq!(results[0].end, DncEnd::Finished);
        assert_eq!(results[0].data, b"%MPG00\r\nM45119 0\r\n?\r\nB8B4\r\n");
        // no T NB after the combined exchange
        assert_eq!(cnc.from_pc, vec!["PTPP  %MPG?", "T NB", "T NB"]);
    }

    #[test]
    fn helpers_follow_hb3_notation() {
        assert_eq!(not_ready(b"RDPP"), b"RDPPF ");
        assert_eq!(unknown_function(b"ABCD  %10"), b"ABCDF");
        assert_eq!(normalized_code(b"M_RT"), b"M RT");
    }

    #[test]
    fn drip_feed_with_full_memory_ends_the_transfer_at_the_cnc() {
        let clock = FakeClock::default();
        let p = protocol();
        let mut cnc = DncCnc::idle(&p, Arc::new(clock.clone()), &[]);
        cnc.memory_full = true;
        cnc.open().unwrap();
        let token = CancelToken::new();
        let mut events = NoEvents;
        let mut steps = Vec::new();
        let result = {
            let mut link = Lsv2Link::new(&mut cnc, &p, &clock, token, &mut events);
            let mut none = |_: &mut Lsv2Link<'_>, _: usize, _: usize| {};
            serve_input(
                &mut link,
                b"TDPP  %7998",
                b"%7998\r\nN1 G0\r\n",
                120,
                Some(30.0),
                3.0,
                &mut |s| steps.push(s),
                &mut none,
            )
        };
        let Err(LinkError::Failed(err)) = result else { panic!("{result:?}") };
        assert!(err.message.contains("T WA") && err.message.contains("30 s"), "{}", err.message);
        // the CNC is not left waiting for data
        assert_eq!(cnc.from_pc.last().map(String::as_str), Some("T BD"), "{:?}", cnc.from_pc);
        assert!(steps.iter().any(|s| s.contains("T BD (Übertragung beendet")), "{steps:?}");
    }

    #[test]
    fn abort_notice_gives_up_quickly_when_the_cnc_does_not_take_the_line() {
        let clock = FakeClock::default();
        let p = protocol();
        let mut cnc = DncCnc::idle(&p, Arc::new(clock.clone()), &[]);
        cnc.silent_after_data = true;
        cnc.open().unwrap();
        let mut events = NoEvents;
        let mut steps = Vec::new();
        let result = {
            let mut link = Lsv2Link::new(&mut cnc, &p, &clock, CancelToken::new(), &mut events);
            let mut none = |_: &mut Lsv2Link<'_>, _: usize, _: usize| {};
            serve_input(
                &mut link,
                b"TDPP  %7998",
                b"%7998\r\nN1 G0\r\n",
                120,
                Some(600.0),
                3.0,
                &mut |s| steps.push(s),
                &mut none,
            )
        };
        assert!(matches!(result, Err(LinkError::Failed(_))), "{result:?}");
        // 24 s reaction time plus at most the abort notice, not the 120 s link timeout
        assert!(clock.monotonic() < RESPONSE_S + ABORT_NOTICE_S + 5.0, "{}", clock.monotonic());
        assert!(steps.iter().any(|s| s.contains("T BD hat die CNC nicht erreicht")), "{steps:?}");
    }

    #[test]
    fn no_request_times_out() {
        let clock = FakeClock::default();
        let p = protocol();
        let mut cnc = DncCnc::new(&p, Arc::new(clock.clone()), b"", &[]);
        cnc.pending.clear();
        cnc.open().unwrap();
        let result = dnc_output(&mut cnc, &p, Some(2.0), &clock, &CancelToken::new(), &mut NoEvents, &mut |_| {});
        assert!(result.is_err());
    }
}
