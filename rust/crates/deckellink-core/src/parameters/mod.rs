//! Machine parameter files: analysis, comparison and the write gate.
//!
//! DeckelLink treats machine parameters as data files:
//!
//! * reading = receiving the parameter output the operator starts at the CNC,
//! * writing = sending a parameter file into a parameter input that the authorised
//!   operator has enabled at the CNC (key switch / code number).
//!
//! No remote parameter commands are sent. The file structure is checked against
//! the format observed on a real FP2A (see [`fileformat`]); it is not an official
//! specification. Parameter data is transferred with minimal changes (only NUL
//! removal and line-ending normalisation).
//!
//! Writing (decisions of the user, 2026-12-08: "one window", then "also without a backup,
//! also external files, only a rough check of the content"): any file whose content roughly
//! looks like a parameter file (group heads `%…`, lines `Mnnnnn …`, 7-bit text) can be
//! written after one confirmation. A backup is optional: if one of the same machine exists,
//! the comparison and the software/machine check are shown as information, never blocking. Checksums and the EOT
//! end mark are completed on a copy (formula confirmed with the user's 7.07 machine file,
//! 23/23 groups; the firmware ends the parameter input at EOT, emulator analysis). Reading
//! again afterwards checks the result. The profile switch `parameters.allow_write`, the
//! unlock per session and the typed phrase of the Python version are no longer used here.

pub mod archive;
pub mod difflib;
pub mod fileformat;
pub mod names;
pub mod transfer;

use std::cmp::Reverse;

use chrono::{DateTime, FixedOffset};

use crate::error::TransformError;
use crate::model::{CommentHandling, EndDetection, Profile, TabHandling, TransferSettings, WhitespaceHandling};
use crate::nc::analyzer::analyze;
use crate::nc::transformer::transform;
use crate::nc::{AnalysisResult, Finding, Severity, TransformResult};
use crate::profile::compile_pattern;
use crate::storage::sha256_hex;
use fileformat::{compatibility_problems, decode_ascii, parse_parameter_file, ParameterFileInfo};

pub const MAX_DIFF_LINES: usize = 400;

/// Short notice in the write confirmation.
pub const PARAMETER_WRITE_NOTICE: &str = "Falsche Parameter können Maschine, Werkstück und Personen gefährden. \
Nach dem Schreiben die Parameter erneut auslesen – DeckelLink vergleicht dann automatisch.";

/// Clearly artificial parameter list for the simulator (same bytes as the Python version).
///
/// This is NOT the DIALOG 11 parameter format (which is not verified) - it only exercises
/// the data path. Structure as observed on a real DIALOG 11; the checksums are placeholders.
pub fn sample_parameters() -> Vec<u8> {
    fn group(number: u32, name: &str, lines: &[String]) -> String {
        let part = format!("%MPG{number:02} ({name})\r\n{}", lines.concat());
        let checksum = crate::tooldb::d11_checksum(part.as_bytes());
        format!("{part}?\r\n{checksum}\r\n")
    }
    let header: Vec<String> =
        ["M65000 SIMULATION", "M65002 SIM     0.000", "M65033 SIMULATOR", "M65034 0000-0000", "M65035 01.01.26"]
            .iter()
            .map(|line| format!("{line}\r\n"))
            .collect();
    let values = |group_no: u32, factor: u32| -> Vec<String> {
        (1..=20u32).map(|n| format!("M{group_no:02}{n:03} {}\r\n", (n * factor) % 1000)).collect()
    };
    let mut text = group(0, "KOPF", &header);
    text.push_str(&group(1, "SIMULATION", &values(1, 37)));
    text.push_str(&group(2, "SIMULATION", &values(2, 53)));
    text.push_str("\x04\r\n");
    text.into_bytes()
}

/// Transfer settings for parameter data: no content changes except NUL/line endings.
pub fn parameter_transfer_settings(profile: &Profile) -> TransferSettings {
    TransferSettings {
        program_start: String::new(),
        program_end: String::new(),
        append_program_end: false,
        remove_blank_lines: false,
        skip_semicolon_lines: false,
        normalize_line_endings: true,
        strip_null_bytes: true,
        tab_handling: TabHandling::Keep,
        whitespace: WhitespaceHandling::None,
        comment_handling: CommentHandling::Keep,
        ensure_final_newline: false,
        max_line_length: 0,
        max_program_bytes: profile.parameters.max_bytes,
        ..profile.transfer.clone()
    }
}

/// Hardware handshake of every parameter transfer (user decision 2026-12-13): the NSI drops
/// RTS while it stores a batch of lines; without RTS/CTS characters are lost and the control
/// reports 8214 "Programmformat falsch". XON/XOFF is switched off (it would mix with the data).
pub fn with_parameter_handshake(profile: &Profile) -> Profile {
    let mut forced = profile.clone();
    forced.serial.rts_cts = true;
    forced.serial.xon_xoff = false;
    // DTR on as Windows programs (NC-Link) and the owner's KD7 tool leave it; the control may
    // only give CTS while it sees DTR.
    forced.serial.initial_dtr = true;
    // Block size for other paths (LSV2/DNC); the plain write itself is CTS-paced in 4-byte
    // blocks (`ProgramSender::cts_paced`).
    if forced.transfer.packet_size == 0 {
        forced.transfer.packet_size = PARAMETER_BLOCK_BYTES;
    }
    // The control holds CTS off while it stores the groups; wait as long as the owner's
    // tested KD7 tool does (60 s) before giving up.
    forced.serial.write_timeout_ms = forced.serial.write_timeout_ms.max(PARAMETER_CTS_WAIT_MS);
    forced
}

/// Baud rates offered for machine parameters (decision of the user, 2026-12-15).
pub const PARAMETER_BAUD_RATES: [u32; 7] = [300, 600, 1200, 2400, 4800, 9600, 19200];

/// `profile` with the baud rate chosen for parameters (`0` keeps the profile's rate).
pub fn with_parameter_baud(profile: &Profile, baud: u32) -> Profile {
    let mut out = profile.clone();
    if PARAMETER_BAUD_RATES.contains(&baud) {
        out.serial.baud_rate = baud;
    }
    out
}

/// Block size of parameter writes (RE repository, `d11.mp_receive.send`, chunk = 64).
pub const PARAMETER_BLOCK_BYTES: u64 = 64;

/// Longest wait for CTS during a parameter write (RE repository, `d11.mp_receive.send`).
pub const PARAMETER_CTS_WAIT_MS: u64 = 60_000;

/// Where an interrupted parameter write stopped, for the operator: nothing sent means the
/// control never gave CTS; otherwise the group and line reached (no parameter values).
pub fn write_stop_position(data: &[u8], bytes_sent: usize) -> String {
    let total = data.len();
    if bytes_sent == 0 {
        return format!(
            "0 von {total} Bytes gesendet – die Steuerung hat nie die Sendefreigabe (CTS) gegeben. \
             An der CNC KD7 Einlesen und Start drücken (vorher eine alte Meldung quittieren) und das \
             Kabel prüfen: CTS am PC muss mit RTS der Steuerung verbunden sein (Diagnose zeigt CTS)."
        );
    }
    let done = data.get(..bytes_sent.min(total)).unwrap_or_default();
    let line = done.iter().filter(|b| **b == b'\n').count() + 1;
    let group = decode_ascii(done)
        .lines()
        .rfind(|l| l.starts_with('%'))
        .map(|l| l.split([' ', '(']).next().unwrap_or_default().to_string())
        .unwrap_or_else(|| "vor der ersten Gruppe".into());
    format!(
        "{bytes_sent} von {total} Bytes gesendet, angehalten in {group} (Zeile {line}). Die Steuerung hat \
         die Sendefreigabe (CTS) länger als {} s zurückgehalten – meist hat sie den Empfang mit einer \
         Meldung beendet (z. B. 8214). Bereits gesendete Gruppen können übernommen sein: neu auslesen \
         und vergleichen.",
        PARAMETER_CTS_WAIT_MS / 1000
    )
}

/// Note for the log when [`with_parameter_handshake`] changed the selected profile.
pub fn parameter_handshake_note(profile: &Profile) -> Option<String> {
    (!profile.serial.rts_cts || profile.serial.xon_xoff).then(|| {
        format!(
            "Profil {} hat {} – für Maschinenparameter wird immer RTS/CTS verwendet",
            profile.id,
            profile.serial.flow_control_label()
        )
    })
}

/// Profile variant used for parameter transfers (inactivity end, no M30 logic, RTS/CTS).
pub fn parameter_profile(profile: &Profile) -> Profile {
    let p = &profile.parameters;
    let mut effective = with_parameter_handshake(profile);
    effective.transfer = parameter_transfer_settings(&effective);
    effective.receive.end_detection = EndDetection::Inactivity;
    effective.receive.inactivity_timeout_ms = p.inactivity_timeout_ms;
    effective.receive.first_byte_timeout_ms = p.first_byte_timeout_ms;
    effective.receive.max_receive_bytes = p.max_bytes;
    effective.receive.program_name_pattern = String::new();
    effective
}

/// Python `repr()` of a string (quotes and escapes as Python prints them).
pub fn py_str_repr(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') { '"' } else { '\'' };
    let mut out = String::with_capacity(text.len() + 2);
    out.push(quote);
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if u32::from(c) < 0x20 || (0x7f..0xa0).contains(&u32::from(c)) => {
                out.push_str(&format!("\\x{:02x}", u32::from(c)));
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// Analysis of a parameter file (character checks plus optional identification pattern and structure).
pub fn analyze_parameters(data: &[u8], profile: &Profile) -> AnalysisResult {
    let mut result = analyze(data, &parameter_transfer_settings(profile), Some(&profile.serial));
    // Tabs and blank lines are kept unchanged in parameter files - informational only.
    for finding in &mut result.findings {
        if finding.code == "TABS" || finding.code == "SEMICOLON_LINES" {
            finding.severity = Severity::Info;
        }
    }
    let pattern = &profile.parameters.identification_pattern;
    if !data.is_empty() && !pattern.is_empty() {
        let text = decode_ascii(data);
        // An invalid pattern is rejected when the profile is loaded; treat it as "no match" here.
        let matched = compile_pattern(pattern).is_ok_and(|re| re.is_match(&text));
        if !matched {
            result.findings.push(Finding {
                code: "NOT_A_PARAMETER_FILE".into(),
                severity: Severity::Error,
                message: format!(
                    "Die Datei entspricht nicht dem im Profil hinterlegten Muster für Parameterdateien ({}).",
                    py_str_repr(pattern)
                ),
                lines: Vec::new(),
                count: 0,
            });
        }
    }
    if !data.is_empty() {
        if let Some(info) = parse_parameter_file(data) {
            result.findings.extend(info.findings);
        }
    }
    result.findings.sort_by_key(|f| Reverse(f.severity.rank()));
    result
}

pub fn prepare_parameter_payload(data: &[u8], profile: &Profile) -> Result<TransformResult, TransformError> {
    transform(data, &parameter_transfer_settings(profile), false)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParameterDiff {
    pub changed_lines: usize,
    pub added_lines: usize,
    pub removed_lines: usize,
    pub diff_text: String,
    pub truncated: bool,
}

impl ParameterDiff {
    pub fn identical(&self) -> bool {
        self.changed_lines == 0 && self.added_lines == 0 && self.removed_lines == 0
    }

    pub fn summary(&self) -> String {
        if self.identical() {
            return "Keine Unterschiede".into();
        }
        format!(
            "{} geänderte, {} hinzugefügte, {} entfernte Zeile(n)",
            self.changed_lines, self.added_lines, self.removed_lines
        )
    }
}

/// Python `str.splitlines()` for ASCII text (after CR/CRLF were turned into LF).
fn split_text_lines(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = text
        .split(['\n', '\u{0B}', '\u{0C}', '\u{1C}', '\u{1D}', '\u{1E}', '\u{85}', '\u{2028}', '\u{2029}'])
        .map(String::from)
        .collect();
    if lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    lines
}

fn diff_lines(data: &[u8]) -> Vec<String> {
    let cleaned: Vec<u8> = data.iter().copied().filter(|b| *b != 0).collect();
    split_text_lines(&decode_ascii(&cleaned).replace("\r\n", "\n").replace('\r', "\n"))
}

/// Line based comparison (line endings and NUL bytes are ignored).
pub fn diff_parameters(old: &[u8], new: &[u8], old_name: &str, new_name: &str) -> ParameterDiff {
    let a = diff_lines(old);
    let b = diff_lines(new);
    let (mut changed, mut added, mut removed) = (0usize, 0usize, 0usize);
    for code in difflib::SequenceMatcher::new(&a, &b, false).opcodes() {
        let (left, right) = (code.i2 - code.i1, code.j2 - code.j1);
        match code.tag {
            difflib::Tag::Replace => {
                let common = left.min(right);
                changed += common;
                removed += left - common;
                added += right - common;
            }
            difflib::Tag::Delete => removed += left,
            difflib::Tag::Insert => added += right,
            difflib::Tag::Equal => {}
        }
    }
    let diff = difflib::unified_diff(&a, &b, old_name, new_name, 1);
    let truncated = diff.len() > MAX_DIFF_LINES;
    let mut text = diff.iter().take(MAX_DIFF_LINES).cloned().collect::<Vec<_>>().join("\n");
    if truncated {
        text.push_str(&format!("\n... ({} weitere Diff-Zeilen)", diff.len() - MAX_DIFF_LINES));
    }
    ParameterDiff { changed_lines: changed, added_lines: added, removed_lines: removed, diff_text: text, truncated }
}

/// A parameter set read from the machine in the current session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParameterBackupInfo {
    pub path_name: String,
    pub data: Vec<u8>,
    pub read_at: DateTime<FixedOffset>,
    pub profile_id: String,
    pub port: String,
    pub complete: bool,
}

impl ParameterBackupInfo {
    pub fn sha256(&self) -> String {
        sha256_hex(&self.data)
    }

    pub fn structure(&self) -> Option<ParameterFileInfo> {
        parse_parameter_file(&self.data)
    }
}

/// A parameter file selected for writing. `data` is the copy that is written: checksums and
/// EOT completed (the original file stays unchanged); `notes` says what was completed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParameterCandidate {
    pub name: String,
    pub data: Vec<u8>,
    pub notes: Vec<String>,
    /// Checksums (not `0000`) that did not match the content: file edited or damaged.
    pub mismatched: usize,
    pub analysis: AnalysisResult,
    pub payload: Option<TransformResult>,
    pub transform_error: Option<String>,
}

impl ParameterCandidate {
    /// Analyse `data` and prepare the transfer bytes (only if the analysis has no errors).
    pub fn new(name: impl Into<String>, data: Vec<u8>, profile: &Profile) -> Self {
        let (tape, mut notes) = clean_parameter_tape(&data);
        let damaged = damaged_groups(&tape);
        let (data, more, mismatched) = complete_parameter_file(&tape);
        notes.extend(more);
        let mut analysis = analyze_parameters(&data, profile);
        // External files: only a rough check of the content blocks (decision of the user)
        for finding in &mut analysis.findings {
            if ROUGH_ONLY.contains(&finding.code.as_str()) && finding.severity == Severity::Error {
                finding.severity = Severity::Warning;
            }
        }
        if !damaged.is_empty() {
            analysis.findings.insert(
                0,
                Finding {
                    code: "PARAM_DAMAGED".into(),
                    severity: Severity::Error,
                    message: format!(
                        "Datei vermutlich bei der Übertragung beschädigt – {}. DeckelLink repariert keine \
                         Prüfsumme einer beschädigten Gruppe; bitte an der CNC erneut auslesen.",
                        damaged.join("; ")
                    ),
                    lines: Vec::new(),
                    count: damaged.len(),
                },
            );
        }
        if let Some(problem) = rough_structure_problem(&data) {
            analysis.findings.insert(
                0,
                Finding {
                    code: "PARAM_NO_CONTENT".into(),
                    severity: Severity::Error,
                    message: problem,
                    lines: Vec::new(),
                    count: 0,
                },
            );
        }
        let (payload, transform_error) = if analysis.has_errors() {
            (None, None)
        } else {
            match prepare_parameter_payload(&data, profile) {
                Ok(payload) => (Some(payload), None),
                Err(err) => (None, Some(err.to_string())),
            }
        };
        Self { name: name.into(), data, notes, mismatched, analysis, payload, transform_error }
    }

    pub fn structure(&self) -> Option<ParameterFileInfo> {
        parse_parameter_file(&self.data)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParameterWriteGate {
    pub allowed: bool,
    /// Why writing is not possible (blocking).
    pub reasons: Vec<String>,
    /// Shown in the confirmation, never blocking.
    pub warnings: Vec<String>,
    pub diff: Option<ParameterDiff>,
}

impl ParameterWriteGate {
    pub fn reason_text(&self) -> String {
        self.reasons.join("; ")
    }
}

/// Findings that only warn when writing (file type, header pattern, single odd lines).
const ROUGH_ONLY: [&str; 3] = ["NOT_A_PARAMETER_FILE", "PARAM_DATA_OUTSIDE_GROUP", "PARAM_LINE_FORMAT"];

/// Rough check of the content: at least one group head (`%…`) and one parameter line
/// (`M` + 5 digits). `None` = looks like parameters.
pub fn rough_structure_problem(data: &[u8]) -> Option<String> {
    let text = decode_ascii(data);
    let heads = text.lines().filter(|l| l.trim_start().starts_with('%')).count();
    let params = text.lines().filter(|l| names::line_number(l.trim()).is_some()).count();
    match (heads, params) {
        (_, 0) => Some("Keine Parameterzeilen (M + 5 Ziffern) gefunden – das ist keine Parameterdatei.".into()),
        (0, _) => Some("Keine Gruppenkopfzeile (%…) gefunden – das ist keine Parameterdatei.".into()),
        _ => None,
    }
}

/// The tape as the control reads it (like the owner's tested transfer tool, RE repository
/// `d11.mp_receive.prepare_send`): everything before the first `%` and from the first EOT on is
/// dropped (one EOT is kept), NUL bytes and blank lines are removed, every line ends with
/// CR LF. Works on a copy;
/// returns the cleaned bytes and notes on what was removed. Data without `%` is returned as is.
pub fn clean_parameter_tape(data: &[u8]) -> (Vec<u8>, Vec<String>) {
    let mut notes = Vec::new();
    let Some(start) = data.iter().position(|b| *b == b'%') else {
        return (data.to_vec(), notes);
    };
    let mut body = data.get(start..).unwrap_or_default();
    if data.get(..start).is_some_and(|lead| lead.iter().any(|b| !matches!(b, b'\r' | b'\n' | 0))) {
        notes
            .push(format!("{start} Zeichen vor dem ersten „%“ entfernt (die Steuerung erwartet dort den Gruppenkopf)"));
    }
    let had_eot = body.contains(&0x04);
    if let Some(eot) = body.iter().position(|b| *b == 0x04) {
        let tail = body.get(eot + 1..).unwrap_or_default();
        if tail.iter().any(|b| !matches!(b, b'\r' | b'\n' | b' ' | 0 | 0x04)) {
            notes.push(format!("{} Zeichen nach dem Übertragungsende EOT entfernt", tail.len()));
        }
        body = body.get(..eot).unwrap_or_default();
    }
    let text: Vec<u8> = body.iter().copied().filter(|b| *b != 0).collect();
    let mut out = Vec::with_capacity(text.len() + 64);
    let mut blank = 0usize;
    for line in text.split(|b| *b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        let line = line.split(|b| *b == b'\r').collect::<Vec<_>>();
        for part in line {
            if part.iter().all(|b| *b == b' ' || *b == b'\t') {
                blank += usize::from(!part.is_empty() || !out.is_empty());
                continue;
            }
            out.extend_from_slice(part);
            out.extend_from_slice(b"\r\n");
        }
    }
    if blank > 1 {
        notes.push("Leerzeilen entfernt".into());
    }
    if had_eot {
        out.push(0x04);
    }
    (out, notes)
}

/// Groups whose checksum line does not match and that contain lines which are neither a head,
/// a parameter line (`Mnnnnn …`), `?` nor the checksum – the sign of characters lost or changed
/// on the wire (e.g. `105204 0`, seen in the RE repository's emulator exports, stage 186).
/// Such groups are never "repaired" by a new checksum.
pub fn damaged_groups(data: &[u8]) -> Vec<String> {
    let text = decode_ascii(data);
    let mut out = Vec::new();
    let mut group: Option<(String, String, Vec<String>)> = None; // (label, checksum body, odd lines)
    let mut expect_sum: Option<(String, String, Vec<String>)> = None;
    for raw in text.lines() {
        let line = raw.trim_end();
        if let Some((label, body, odd)) = expect_sum.take() {
            let computed = crate::tooldb::d11_checksum(body.as_bytes());
            let given = line.trim().to_uppercase();
            let is_sum = given.len() == 4 && given.bytes().all(|b| b.is_ascii_hexdigit());
            if is_sum && given != computed && given != "0000" && !odd.is_empty() {
                let shown: Vec<String> = odd.iter().take(3).map(|l| format!("„{l}“")).collect();
                out.push(format!("{label}: Prüfsumme {given} statt {computed}, Zeile {}", shown.join(", ")));
            }
            continue;
        }
        if line.starts_with('%') {
            let label = line.split([' ', '(']).next().unwrap_or_default().to_string();
            group = Some((label, format!("{line}\n"), Vec::new()));
            continue;
        }
        let Some((label, body, odd)) = group.as_mut() else { continue };
        if line.trim() == "?" {
            expect_sum = Some((std::mem::take(label), std::mem::take(body), std::mem::take(odd)));
            group = None;
            continue;
        }
        body.push_str(line);
        body.push('\n');
        if !line.trim().is_empty() && names::line_number(line.trim()).is_none() {
            odd.push(line.trim().to_string());
        }
    }
    out
}

/// Copy of a parameter file as it is written: missing or wrong group checksums computed like
/// the control does, EOT appended if missing. Returns (data, notes, mismatched checksums).
pub fn complete_parameter_file(data: &[u8]) -> (Vec<u8>, Vec<String>, usize) {
    let done = crate::nc::d11::complete_checksums(data);
    let mut out = done.data;
    let mut notes = done.notes;
    if parse_parameter_file(&out).is_some() && !out.contains(&0x04) {
        out.push(0x04);
        notes.push("Übertragungsende EOT ergänzt (die Steuerung beendet die Parametereingabe damit)".into());
    }
    (out, notes, done.mismatched)
}

/// Copy of `data` with the value of the parameter line `line_index` (0-based, as in
/// `decode_ascii(data).lines()`) replaced by `value`. Line ending and all other bytes stay;
/// checksums are corrected later by [`ParameterCandidate::new`].
pub fn set_parameter_value(data: &[u8], line_index: usize, value: &str) -> Result<Vec<u8>, String> {
    let value = value.trim();
    if value.chars().any(|c| c.is_control() || !c.is_ascii()) {
        return Err("Wert darf nur ASCII-Zeichen ohne Steuerzeichen enthalten".into());
    }
    if value.len() > 40 {
        return Err("Wert ist zu lang (max. 40 Zeichen)".into());
    }
    let mut out = Vec::with_capacity(data.len() + value.len());
    let mut found = None;
    for (index, line) in data.split_inclusive(|b| *b == b'\n').enumerate() {
        if index != line_index {
            out.extend_from_slice(line);
            continue;
        }
        let body_len = line.iter().rposition(|b| !matches!(b, b'\r' | b'\n')).map_or(0, |p| p + 1);
        let (body, ending) = line.split_at(body_len);
        let text = String::from_utf8_lossy(body);
        let number =
            names::line_number(&text).ok_or_else(|| format!("Zeile {} ist keine Parameterzeile", index + 1))?;
        out.extend_from_slice(format!("M{number}").as_bytes());
        if !value.is_empty() {
            out.push(b' ');
            out.extend_from_slice(value.as_bytes());
        }
        out.extend_from_slice(ending);
        found = Some(number.to_string());
    }
    found.map(|_| out).ok_or_else(|| format!("Zeile {} nicht gefunden", line_index + 1))
}

/// Inputs of [`evaluate_parameter_write_gate`].
#[derive(Debug, Clone, Copy)]
pub struct GateInput<'a> {
    pub candidate: Option<&'a ParameterCandidate>,
    /// Backup of the machine: read in this session or the newest complete saved one.
    pub backup: Option<&'a ParameterBackupInfo>,
    pub simulation: bool,
    pub port: &'a str,
    pub busy: bool,
}

/// All conditions that must hold before a parameter write may even be offered.
pub fn evaluate_parameter_write_gate(input: &GateInput<'_>) -> ParameterWriteGate {
    let mut reasons: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut diff = None;
    match input.candidate {
        None => reasons.push("Keine Parameterdatei zum Schreiben gewählt".into()),
        Some(candidate) => {
            if let Some(error) = candidate.analysis.errors().next() {
                reasons.push(format!("Parameterdatei: {}", error.message));
            } else if candidate.payload.is_none() {
                reasons.push("Transferdaten konnten nicht erzeugt werden".into());
            }
            match input.backup {
                None => warnings.push("Keine Sicherung dieser Maschine – kein Vergleich, kein Rückweg".into()),
                Some(backup) => {
                    if !backup.complete {
                        warnings.push("Die Sicherung ist unvollständig – Vergleich nur eingeschränkt".into());
                    }
                    let d = diff_parameters(&backup.data, &candidate.data, &backup.path_name, &candidate.name);
                    if d.identical() {
                        warnings.push("Datei ist identisch mit der Sicherung".into());
                    } else {
                        warnings.extend(structure_reasons(backup, candidate));
                    }
                    diff = Some(d);
                }
            }
        }
    }
    if !input.simulation && input.port.is_empty() {
        reasons.push("Kein COM-Port gewählt und Simulator nicht aktiv".into());
    }
    if input.busy {
        reasons.push("Ein anderer Vorgang läuft".into());
    }
    ParameterWriteGate { allowed: reasons.is_empty(), reasons, warnings, diff }
}

/// Format, software version, machine number and checksum consistency against the backup.
fn structure_reasons(backup: &ParameterBackupInfo, candidate: &ParameterCandidate) -> Vec<String> {
    let Some(candidate_info) = candidate.structure() else {
        return vec!["Parameterdatei hat keine erkennbare Gruppenstruktur (%MPGnn/%MDGnn)".into()];
    };
    let Some(backup_info) = backup.structure() else {
        return vec!["Sicherung hat keine erkennbare Gruppenstruktur - Softwarestand nicht prüfbar".into()];
    };
    compatibility_problems(&backup_info, &candidate_info)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::builtin_profiles;
    use chrono::Duration;

    pub(crate) const BACKUP: &[u8] =
        b"%MPG00 (KOPF)\r\nM65001 V1\r\nM65034 42\r\n?\r\n1111\r\n%MPG01 (A)\r\nM01001 5\r\n?\r\n2222\r\n\x04";

    fn profile() -> Profile {
        builtin_profiles().0.into_iter().next().unwrap()
    }

    fn now() -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339("2026-11-27T10:00:00+01:00").unwrap()
    }

    fn backup(p: &Profile, minutes_ago: i64) -> ParameterBackupInfo {
        ParameterBackupInfo {
            path_name: "PARAM.par".into(),
            data: BACKUP.to_vec(),
            read_at: now() - Duration::minutes(minutes_ago),
            profile_id: p.id.clone(),
            port: "COM3".into(),
            complete: true,
        }
    }

    fn gate(c: Option<&ParameterCandidate>, b: Option<&ParameterBackupInfo>) -> ParameterWriteGate {
        evaluate_parameter_write_gate(&GateInput {
            candidate: c,
            backup: b,
            simulation: false,
            port: "COM3",
            busy: false,
        })
    }

    /// The backup with correct checksums (as the control writes them).
    fn real_backup(p: &Profile) -> ParameterBackupInfo {
        let mut b = backup(p, 5);
        b.data = complete_parameter_file(BACKUP).0;
        b
    }

    #[test]
    fn write_gate_blocks_only_on_content_problems() {
        let p = profile();
        let g = gate(None, None);
        assert!(!g.allowed);
        assert_eq!(g.reasons.len(), 1, "{:?}", g.reasons);

        // a value changed by hand, checksum left as it was: DeckelLink corrects it on the copy
        let b = real_backup(&p);
        let edited = String::from_utf8_lossy(&b.data).replace("M01001 5", "M01001 6");
        let candidate = ParameterCandidate::new("NEU.par", edited.into_bytes(), &p);
        assert_eq!(candidate.mismatched, 1);
        assert!(candidate.notes.iter().any(|n| n.starts_with("%MPG01: Prüfsumme")), "{:?}", candidate.notes);
        let g = gate(Some(&candidate), Some(&b));
        assert!(g.allowed && g.warnings.is_empty(), "{:?} {:?}", g.reasons, g.warnings);
        assert_eq!(g.diff.as_ref().unwrap().summary(), "2 geänderte, 0 hinzugefügte, 0 entfernte Zeile(n)");

        // without a backup: allowed, with a warning and no comparison
        let g = gate(Some(&candidate), None);
        assert!(g.allowed && g.diff.is_none());
        assert!(g.warnings[0].contains("Keine Sicherung"));
        // identical file or another machine: only warnings
        let same = ParameterCandidate::new("Y.par", b.data.clone(), &p);
        assert!(same.notes.is_empty(), "{:?}", same.notes);
        let g = gate(Some(&same), Some(&b));
        assert!(g.allowed && g.warnings[0].contains("identisch"));
        let other = String::from_utf8_lossy(&b.data).replace("M65034 42", "M65034 43").replace("M01001 5", "M01001 6");
        let c4 = ParameterCandidate::new("Z.par", other.into_bytes(), &p);
        let g = gate(Some(&c4), Some(&b));
        assert!(g.allowed && g.warnings.iter().any(|r| r.contains("Maschinennummer")), "{g:?}");
    }

    #[test]
    fn external_files_need_only_a_rough_structure() {
        let p = profile();
        // no head group, no `?`, no checksum, other extension: completed and writable
        let external = ParameterCandidate::new("maschine.txt", b"%MPG03 (SPINDEL)\r\nM03001 4000\r\n".to_vec(), &p);
        assert!(!external.analysis.has_errors(), "{:?}", external.analysis.findings);
        assert!(external.payload.is_some());
        assert!(String::from_utf8_lossy(&external.data).contains("?\r\n"), "checksum completed");
        assert!(gate(Some(&external), None).allowed);
        // not parameters at all
        let nc = ParameterCandidate::new("teil.nc", b"%10\r\nN10 G0 X1\r\n".to_vec(), &p);
        assert!(nc.analysis.has_errors());
        let g = gate(Some(&nc), None);
        assert!(!g.allowed && g.reasons[0].contains("Keine Parameterzeilen"), "{:?}", g.reasons);
        assert!(rough_structure_problem(b"M01001 5\r\n").unwrap().contains("Gruppenkopfzeile"));
        // umlauts stay an error (7-bit interface)
        let umlaut = ParameterCandidate::new("u.par", "%MPG01 (A)\r\nM01001 Größe\r\n".as_bytes().to_vec(), &p);
        assert!(!gate(Some(&umlaut), None).allowed);
    }

    #[test]
    fn a_value_is_set_on_a_copy() {
        let edited = set_parameter_value(BACKUP, 6, " 7 ").unwrap();
        assert_eq!(String::from_utf8_lossy(&edited), String::from_utf8_lossy(BACKUP).replace("M01001 5", "M01001 7"));
        assert!(set_parameter_value(BACKUP, 0, "1").unwrap_err().contains("keine Parameterzeile"));
        assert!(set_parameter_value(BACKUP, 6, "1\r\nM99999 1").is_err());
        assert!(set_parameter_value(BACKUP, 99, "1").is_err());
        // empty value: the line keeps only the number (as the control writes empty text values)
        assert!(String::from_utf8_lossy(&set_parameter_value(BACKUP, 2, "").unwrap()).contains("\r\nM65034\r\n"));
    }

    #[test]
    fn tape_is_cleaned_like_the_tested_transfer_tool() {
        let raw = b"\0\0\r\nXX\r\n%MPG01 (TEST)\nM01001 1\r\n\r\nM01002 2\n?\n0000\n\x04\r\nGARBAGE";
        let (tape, notes) = clean_parameter_tape(raw);
        assert_eq!(tape, b"%MPG01 (TEST)\r\nM01001 1\r\nM01002 2\r\n?\r\n0000\r\n\x04");
        assert_eq!(notes.len(), 3, "{notes:?}");
        let (done, _, _) = complete_parameter_file(&tape);
        assert_eq!(done.iter().filter(|b| **b == 0x04).count(), 1);
        assert!(done.ends_with(b"\r\n\x04"));
        // a clean tape stays byte for byte as it is
        let (same, none) = clean_parameter_tape(&tape);
        assert_eq!(same, tape);
        assert!(none.is_empty());
    }

    #[test]
    fn damaged_groups_are_not_repaired() {
        let good = b"%MPG05 (ACHSEN)\r\nM05204 0\r\nM05205 1\r\n?\r\n";
        let sum = crate::tooldb::d11_checksum(b"%MPG05 (ACHSEN)\r\nM05204 0\r\nM05205 1\r\n");
        let mut file = good.to_vec();
        file.extend_from_slice(format!("{sum}\r\n").as_bytes());
        assert!(damaged_groups(&file).is_empty());
        // a lost "M" on the wire: odd line and a checksum that no longer matches
        let broken = String::from_utf8_lossy(&file).replace("M05204 0", "105204 0");
        let found = damaged_groups(broken.as_bytes());
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("105204 0"));
        let profile = crate::profile::builtin_profiles()
            .0
            .into_iter()
            .next()
            .map(|p| ParameterCandidate::new("x", broken.into_bytes(), &p));
        let Some(candidate) = profile else { return };
        assert!(candidate.analysis.has_errors());
        assert!(candidate.payload.is_none());
        // hand-written file without checksum: completed, not treated as damaged
        assert!(damaged_groups(b"%MPG05 (ACHSEN)\r\nM05204 7\r\n").is_empty());
    }

    #[test]
    fn parameter_baud_only_from_the_list() {
        let (profiles, _) = crate::profile::builtin_profiles();
        let Some(p) = profiles.first() else { return };
        assert_eq!(with_parameter_baud(p, 19_200).serial.baud_rate, 19_200);
        assert_eq!(with_parameter_baud(p, 0).serial.baud_rate, p.serial.baud_rate);
        assert_eq!(with_parameter_baud(p, 38_400).serial.baud_rate, p.serial.baud_rate);
    }

    #[test]
    fn stop_position_names_group_and_line() {
        let data = b"%MPG00 (KOPF)\r\nM65000 X\r\n?\r\n1234\r\n%MPG01 (A)\r\nM01001 5\r\n";
        assert!(write_stop_position(data, 0).contains("nie die Sendefreigabe"));
        let at = data.len() - 3;
        let text = write_stop_position(data, at);
        assert!(text.contains("%MPG01") && text.contains("Zeile 6"), "{text}");
    }

    #[test]
    fn parameter_transfers_always_use_rts_cts() {
        let (profiles, _) = crate::profile::builtin_profiles();
        for profile in &profiles {
            let mut p = profile.clone();
            p.serial.xon_xoff = true;
            let effective = parameter_profile(&p);
            assert!(effective.serial.rts_cts && !effective.serial.xon_xoff, "{}", p.id);
            assert!(effective.serial.write_timeout_ms >= PARAMETER_CTS_WAIT_MS);
            assert!(effective.serial.initial_dtr);
            assert!(effective.transfer.packet_size > 0);
            assert!(parameter_handshake_note(&p).is_some());
            assert!(parameter_handshake_note(&effective).is_none());
        }
    }

    #[test]
    fn eot_is_appended_once() {
        let without = BACKUP.strip_suffix(b"\x04").unwrap();
        let (data, notes, _) = complete_parameter_file(without);
        assert_eq!(data.last(), Some(&0x04));
        assert!(notes.iter().any(|n| n.contains("EOT")));
        let (again, notes, _) = complete_parameter_file(&data);
        assert_eq!(again, data);
        assert!(notes.is_empty(), "{notes:?}");
    }

    #[test]
    fn sample_matches_python() {
        let sample = sample_parameters();
        assert_eq!(sample.len(), 655);
        assert_eq!(sha256_hex(&sample), "67c45fc29f3b0a43e513c9b9911dec810ea572e592e2e306e7680c2f0d686878");
        let info = parse_parameter_file(&sample).unwrap();
        assert_eq!(info.groups.len(), 3);
        assert_eq!(info.machine_number(), "0000-0000");
    }

    #[test]
    fn diff_counts_and_text() {
        let d = diff_parameters(b"A\r\nB\r\nC\r\n", b"A\nX\nC\nD", "alt", "neu");
        assert_eq!((d.changed_lines, d.added_lines, d.removed_lines), (1, 1, 0));
        assert_eq!(d.diff_text, "--- alt\n+++ neu\n@@ -1,3 +1,4 @@\n A\n-B\n+X\n C\n+D");
        assert!(diff_parameters(b"A\r\n\x00", b"A\n", "a", "b").identical());
    }

    #[test]
    fn analysis_and_payload() {
        let mut p = profile();
        p.parameters.identification_pattern = "^%MPG".into();
        let a = analyze_parameters(BACKUP, &p);
        assert!(!a.has_errors(), "{:?}", a.findings);
        let a = analyze_parameters(b"N10 G0\r\n", &p);
        assert!(a.get("NOT_A_PARAMETER_FILE").unwrap().message.ends_with("('^%MPG')."));
        let payload = prepare_parameter_payload(b"M1\nM2\x00", &p).unwrap();
        assert_eq!(payload.data, b"M1\r\nM2");
        assert_eq!(py_str_repr("a'b\\"), "\"a'b\\\\\"");
    }
}
