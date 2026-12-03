//! DNC protocol of the DIALOG 11 on top of the LSV2 procedure (Steuerungshandbuch 3,
//! "DNC-Protokoll und LSV2-Prozedur", 6003 04 024471 00, 8.90).
//!
//! Every DNC telegram is a separate LSV2 exchange: source `ENQ` → sink `DLE 0` → source
//! `DLE STX` text `DLE ETX` BCC → sink `DLE 1` (or `NAK`) → source `EOT`. Observed at a real
//! FP2A on 2026-12-03: the CNC starts "Auslesen" on device 6 with exactly such an exchange
//! carrying `RDPP  %10`, transparent framing and BCC = XOR(text) ^ ETX.
//!
//! Implemented here: "Programm auslesen, DNC lokal" (CNC → PC), which only stores data on the
//! PC: CNC `RDPP`+id → PC `PTPP`+id → CNC `M_RT` → PC `T_NB` → CNC `R_PP`+data … `T_FD`.
//! A request to read into the CNC (`TDPP`) is declined with `TDPPF` (not ready), unknown
//! functions are echoed with `F` appended (HB3). Assumptions not yet confirmed at the
//! machine: `T NB` carries no further text and `R PP` carries the file text unchanged.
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

/// Wait for one DNC telegram from the CNC: answer `ENQ` with `DLE 0`, a correct block with
/// `DLE 1` (otherwise `NAK`), repeat the last answer on a status query (`ENQ`) and return
/// the text when the CNC ends the exchange with `EOT`.
pub fn receive_message(
    link: &mut Lsv2Link<'_>,
    timeout_s: Option<f64>,
    block_s: f64,
) -> Result<Option<Vec<u8>>, LinkError> {
    let mut last: Option<[u8; 2]> = None;
    let mut nak_last = false;
    let mut text: Option<Vec<u8>> = None;
    let mut timeout = timeout_s;
    loop {
        let Some(event) = link.wait_event(timeout)? else {
            if last.is_none() {
                return Ok(None);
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
                    link.write(&ACK1)?;
                    last = Some(ACK1);
                    nak_last = false;
                    text = Some(event.text);
                } else {
                    link.write(&[NAK])?;
                    nak_last = true;
                }
            }
            EventKind::Eot => {
                if let Some(text) = text.take() {
                    return Ok(Some(text));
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

/// Receive a program the operator outputs at the CNC in "DNC lokal" (CNC → PC). Waits for
/// the request until cancelled or `wait_s`.
#[allow(clippy::too_many_arguments)]
pub fn dnc_output(
    transport: &mut dyn Transport,
    protocol: &ProtocolSettings,
    wait_s: Option<f64>,
    clock: &dyn Clock,
    token: &CancelToken,
    events: &mut dyn EventSink,
    log: StepLog<'_>,
) -> Result<DncOutput, LinkError> {
    let block_s = ms(protocol.ack_timeout_ms).max(3.0);
    let response_s = 24.0; // T_R of HB3
    let mut link = Lsv2Link::new(transport, protocol, clock, token.clone(), events);
    let request = loop {
        let Some(request) = receive_message(&mut link, wait_s, block_s)? else {
            return Err(protocol_error(ErrorKind::Timeout, "Keine Anforderung der CNC.", link.transport_name()));
        };
        log(format!("CNC → PC: {}", text_of(&request)));
        let (code, rest) = split_code(&request);
        match code {
            b"RDPP" => break request,
            b"TDPP" => {
                let mut answer = b"TDPPF".to_vec();
                answer.extend_from_slice(rest);
                log(format!("PC → CNC: {} (Einlesen in die CNC wird hier nicht angeboten)", text_of(&answer)));
                send_message(&mut link, &answer, block_s)?;
                return Ok(DncOutput {
                    ident: text_of(rest),
                    data: Vec::new(),
                    blocks: 0,
                    end: DncEnd::DeclinedInput(text_of(&request)),
                });
            }
            _ => {
                let mut answer = request.clone();
                answer.push(b'F');
                log(format!("PC → CNC: {} (unbekannte Funktion, laut HB3 mit F zurück)", text_of(&answer)));
                send_message(&mut link, &answer, block_s)?;
            }
        }
    };
    let (_, ident) = split_code(&request);
    let mut answer = b"PTPP".to_vec();
    answer.extend_from_slice(ident);
    log(format!("PC → CNC: {}", text_of(&answer)));
    send_message(&mut link, &answer, block_s)?;
    let mut output = DncOutput { ident: text_of(ident), data: Vec::new(), blocks: 0, end: DncEnd::Finished };
    let mut expect_ready = true;
    loop {
        let Some(message) = receive_message(&mut link, Some(response_s), block_s)? else {
            return Err(protocol_error(
                ErrorKind::Timeout,
                "Keine Antwort der CNC innerhalb der Reaktionszeit (24 s).",
                link.transport_name(),
            ));
        };
        let (code, rest) = split_code(&message);
        let code = normalized_code(code);
        let short = if code == b"R PP" { format!("R PP + {} Zeichen", rest.len()) } else { text_of(&message) };
        log(format!("CNC → PC: {short}"));
        match code.as_slice() {
            b"M RT" if expect_ready => expect_ready = false,
            b"R PP" if !expect_ready => {
                output.data.extend_from_slice(rest);
                output.blocks += 1;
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
        log("PC → CNC: T NB".into());
        send_message(&mut link, b"T NB", block_s)?;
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
                from_pc: Vec::new(),
                open: false,
            }
        }

        fn kick(&mut self) {
            if self.sending.is_none() {
                if let Some(next) = self.pending.pop_front() {
                    self.sending = Some(next);
                    self.out.push_back(crate::transfer::lsv2::ENQ);
                }
            }
        }

        fn process(&mut self, message: &[u8]) {
            self.from_pc.push(String::from_utf8_lossy(message).into_owned());
            if message.starts_with(b"PTPP") {
                self.pending.push_back(b"M RT".to_vec());
            } else if message == b"T NB" {
                match self.blocks.pop_front() {
                    Some(block) => {
                        let mut t = b"R PP".to_vec();
                        t.extend_from_slice(&block);
                        self.pending.push_back(t);
                    }
                    None => self.pending.push_back(b"T FD".to_vec()),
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
                    EventKind::Enq => self.out.extend(ACK0),
                    EventKind::Telegram => {
                        self.out.extend(ACK1);
                        self.received = Some(event.text);
                    }
                    EventKind::Eot => {
                        if let Some(message) = self.received.take() {
                            self.process(&message);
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
        let result =
            dnc_output(&mut cnc, &p, Some(10.0), &clock, &CancelToken::new(), &mut NoEvents, &mut |s| steps.push(s))
                .unwrap();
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
        let result =
            dnc_output(&mut cnc, &p, Some(10.0), &clock, &CancelToken::new(), &mut NoEvents, &mut |_| {}).unwrap();
        assert!(matches!(result.end, DncEnd::DeclinedInput(_)));
        assert_eq!(cnc.from_pc, vec!["TDPPF  %99"]);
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
