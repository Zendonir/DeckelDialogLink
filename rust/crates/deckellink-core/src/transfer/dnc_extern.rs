//! "DNC extern" of the DIALOG 11 (Steuerungshandbuch 3, 2-7 … 2-10): the operator switches
//! the control to DNC extern, then the computer starts each job. The manual lists exactly
//! four jobs, all pure data transfers:
//!
//! - Programm holen (2-7): PC `PTPP`+id → CNC `M_RT` (not ready / missing: `PTPPF_`+no.) →
//!   PC `T_NB` → CNC `R_PP`+data … `T_FD`.
//! - Programm senden (2-8): PC `PRPP`+id → CNC `M_RR` (not ready / already there:
//!   `PRPPF_`+no.) → PC `R_PP`+data → CNC `T_NB` … → PC `T_FD`. The control never overwrites
//!   an existing program.
//! - Inhaltsverzeichnis (2-9): PC `PTCD` (overview) or `PTPD`+id (program structure) → CNC
//!   `M_RT` → PC `T_NB` → CNC `R_CD` / `R_PD`+data … `T_FD`.
//! - Löschen (2-10): PC `R_CL`+id → CNC `M_OK` or `R_CLF_`+no.
//!
//! Built from these four jobs (every step logged):
//! - Kopieren: fetch → renumber on a copy ([`crate::nc::d11::renumber`]) → send under the new
//!   number → fetch it back and compare.
//! - Umbenennen: like Kopieren; the old program is stored as backup and deleted only when the
//!   new one was read back identical.
//! - Werkzeugtabelle ersetzen: fetch `%TT` (backup) → send; the control does not overwrite, so
//!   when it refuses, `%TT` is deleted and sent again; a failed send restores the backup. The
//!   new table is read back and compared.
//!
//! There is no command to start or run a program, and DeckelLink sends nothing else.
//! Machine parameters are never requested remotely (project rule): identifications starting
//! with `MP` are refused. Deleting always fetches and stores the program first (backup);
//! without a complete backup nothing is deleted.
//!
//! Observed at the FP2A (2026-12-03): `PTCD` works, the directory lists one line per
//! program (`%10   ( -D11-000028- - - )`). `PTPP  %10` (two spaces, as the CNC writes the
//! identification in DNC lokal) was refused with `PTPPF 101`. The spelling of the
//! identification in DNC extern is therefore unknown ([`IdentStyle`], see
//! docs/VERIFICATION_CHECKLIST.md): unless the operator fixed one, reading (`PTPP`, never a
//! write job) tries the spellings in turn while the control answers `PTPPF`; the first one the
//! control accepts is used for all further jobs of the session. Write jobs always fetch first
//! (backup or check), so they never run with an untested spelling, except a plain send.
//!
//! Observed at the FP2A (2026-12-03, alpha.10): `PTPP%10` is accepted. When the next job
//! followed within the same moment (backup fetch → `PRPP`, send → read back, fetch →
//! `R CL`), the control answered as if it had received the previous request again (`M RT`
//! to `R CL%10`, `PRPPF 005` to `PTPP%20`) and once put the end character 0x04 of the last
//! output in front of the next telegram. Separate jobs seconds apart worked. Therefore every
//! request waits a pause first ([`ExternOptions::pause_s`], unverified) and telegrams left
//! over from the previous exchange are dropped. When an answer shows that the control
//! started an output nobody asked for (`M RT`, `R …` data), it is ended with `T BD`.

use crate::clock::{CancelToken, Clock};
use crate::model::ProtocolSettings;
use crate::transfer::dnc::{
    collect_output, normalized_code, receive_message, send_message, serve_input, split_code, DncEnd, DncInput,
    DncOutput, StepLog, CODE_LEN, RESPONSE_S,
};
use crate::transfer::lsv2::{ms, protocol_error, LinkError, Lsv2Link};
use crate::transfer::{Event, EventSink, ReceiveProgress, ReceiveState, TransferProgress};
use crate::transport::{ErrorKind, Transport};

/// Name of the tool table of the control.
pub const TOOL_TABLE: &str = "TT";

/// One job of the computer in DNC extern.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExternJob {
    /// Global program overview (`PTCD`).
    Directory,
    /// Structure of one program (`PTPD`+id).
    Structure(String),
    /// Fetch a program or table (`PTPP`+id).
    Fetch(String),
    /// Send a program (`PRPP`+id) with the data (already adapted to the name).
    Send { name: String, data: Vec<u8> },
    /// Delete a program (`R CL`+id); the backup is fetched first.
    Delete(String),
    /// Copy a program inside the control to a new number.
    Copy { from: String, to: String },
    /// Rename a program (copy, check, then delete the old one).
    Rename { from: String, to: String },
    /// Replace the tool table `%TT` of the control with `data`.
    ReplaceTools { data: Vec<u8> },
    /// End an output/input the control is stuck in (`T BD`); changes nothing.
    Release,
    /// Read the directory and fetch every program plus `%TT` into a backup (read only).
    BackupAll,
    /// Send several programs one after another, each read back and compared.
    SendMany(Vec<(String, Vec<u8>)>),
}

impl ExternJob {
    pub fn label(&self) -> String {
        match self {
            ExternJob::Directory => "Inhaltsverzeichnis holen".into(),
            ExternJob::Release => "Steuerung freigeben (T BD)".into(),
            ExternJob::BackupAll => "Alle Programme und die Werkzeugtabelle sichern".into(),
            ExternJob::SendMany(items) => format!(
                "{} Programme senden ({})",
                items.len(),
                items.iter().map(|(n, _)| format!("%{n}")).collect::<Vec<_>>().join(", ")
            ),
            ExternJob::Structure(n) => format!("Programmstruktur %{n} holen"),
            ExternJob::Fetch(n) => format!("%{n} holen"),
            ExternJob::Send { name, .. } => format!("%{name} senden"),
            ExternJob::Delete(n) => format!("%{n} löschen"),
            ExternJob::Copy { from, to } => format!("%{from} nach %{to} kopieren"),
            ExternJob::Rename { from, to } => format!("%{from} in %{to} umbenennen"),
            ExternJob::ReplaceTools { .. } => "Werkzeugtabelle %TT in die Steuerung schreiben".into(),
        }
    }

    /// Jobs that change the memory of the control (need a confirmation).
    pub fn writes(&self) -> bool {
        !matches!(
            self,
            ExternJob::Directory
                | ExternJob::Structure(_)
                | ExternJob::Fetch(_)
                | ExternJob::Release
                | ExternJob::BackupAll
        )
    }
}

/// Result of a job (German text for the operator).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternReport {
    pub ok: bool,
    pub text: String,
    /// Directory, structure or fetched program.
    pub data: Option<DncOutput>,
    /// Backup stored before a delete or replace.
    pub backup_file: Option<String>,
    /// Every file fetched by [`ExternJob::BackupAll`] (name, data), for comparisons.
    pub files: Vec<(String, Vec<u8>)>,
}

impl ExternReport {
    fn ok(text: impl Into<String>) -> Self {
        Self { ok: true, text: text.into(), data: None, backup_file: None, files: Vec::new() }
    }
    fn fail(text: impl Into<String>) -> Self {
        Self { ok: false, text: text.into(), data: None, backup_file: None, files: Vec::new() }
    }
    fn with_backup(mut self, file: &str) -> Self {
        self.backup_file = Some(file.to_string());
        self
    }
}

/// Stores a backup (name, data) and returns the file written.
pub type BackupStore<'a> = &'a mut dyn FnMut(&str, &[u8]) -> Result<String, String>;

/// Program number typed by the operator (`60`, `%60`) without the leading `%`.
pub fn typed_program(input: &str) -> String {
    input.trim().trim_start_matches('%').to_string()
}

/// `true` for a macro program: canonical name `%1`, identification `%%1` (observed at the FP2A
/// on 2026-12-04 in the directory and in DNC lokal: `%%1   ( -D11-…-MAKRO BOHREN)`).
pub fn is_macro(name: &str) -> bool {
    name.trim().starts_with('%')
}

/// Check a canonical program name for DNC extern (`10`, `TT`, macro `%1`): letters and digits
/// only, no machine parameters. Macro programs are only read (writing them is not verified).
/// German error text.
pub fn check_name(name: &str, program_only: bool) -> Result<(), String> {
    let name = name.trim();
    if let Some(number) = name.strip_prefix('%') {
        if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
            return Err("Makroprogramme werden als %%<Nummer> angegeben, z. B. %%1.".into());
        }
        if program_only {
            return Err("Makroprogramme werden nur gelesen (holen, sichern, vergleichen). Senden, Kopieren, \
                        Umbenennen und Löschen von Makros ist noch nicht an der FP2A geprüft."
                .into());
        }
        return Ok(());
    }
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err("Programmname nur aus Ziffern/Buchstaben, z. B. 10 oder TT.".into());
    }
    if name.to_ascii_uppercase().starts_with("MP") {
        return Err("Maschinenparameter werden nie über DNC extern gelesen oder geändert.".into());
    }
    if program_only && !name.bytes().all(|b| b.is_ascii_digit()) {
        return Err("Hier sind nur Programmnummern erlaubt (z. B. 10).".into());
    }
    Ok(())
}

/// Spelling of the program identification after the code (unverified, see module docs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IdentStyle {
    /// `PTPP%10`: HB3 writes "PTPP +Programm-Identifikation" without spaces.
    #[default]
    Plain,
    /// `PTPP  %10`: like the CNC in DNC lokal (`RDPP  %10`); refused with 101 on 2026-12-03.
    TwoSpaces,
    /// `PTPP%10   `: name padded to 6 characters like in the directory.
    Padded,
    /// `PTPP10`: number without `%`.
    Bare,
}

impl IdentStyle {
    pub const ALL: [IdentStyle; 4] = [IdentStyle::Plain, IdentStyle::TwoSpaces, IdentStyle::Padded, IdentStyle::Bare];

    /// Identification of `name` in this spelling.
    pub fn format(self, name: &str) -> Vec<u8> {
        let name = name.trim();
        match self {
            IdentStyle::Plain => format!("%{name}"),
            IdentStyle::TwoSpaces => format!("  %{name}"),
            IdentStyle::Padded => format!("{:<6}", format!("%{name}")),
            IdentStyle::Bare => name.to_string(),
        }
        .into_bytes()
    }

    /// Example for the operator, e.g. `PTPP%10`.
    pub fn label(self) -> String {
        self.label_for("10")
    }

    /// Spelling with the real program `name`, for the protocol, e.g. `PTPP%9999`.
    pub fn label_for(self, name: &str) -> String {
        format!("„PTPP{}“", String::from_utf8_lossy(&self.format(name)))
    }
}

/// Spelling in use; `confirmed` = accepted by the control or fixed by the operator (no more
/// trying).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct IdentChoice {
    pub style: IdentStyle,
    pub confirmed: bool,
}

/// Settings of DNC extern that are not verified at the FP2A (kept for the session).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExternOptions {
    pub ident: IdentChoice,
    /// Pause before every request (seconds), so the control has finished the previous job.
    pub pause_s: f64,
}

/// Default pause before a request (unverified, see module docs).
pub const DEFAULT_PAUSE_S: f64 = 2.0;

impl Default for ExternOptions {
    fn default() -> Self {
        Self { ident: IdentChoice::default(), pause_s: DEFAULT_PAUSE_S }
    }
}

/// Identification in the default spelling.
pub fn ident(name: &str) -> Vec<u8> {
    IdentStyle::default().format(name)
}

fn with_code(code: &[u8], style: IdentStyle, name: &str) -> Vec<u8> {
    let mut t = code.to_vec();
    t.extend_from_slice(&style.format(name));
    t
}

/// Program names (`%…`) found in a directory text, in order, without duplicates.
pub fn directory_names(text: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(text);
    let mut names: Vec<String> = Vec::new();
    for word in text.split(|c: char| c.is_whitespace() || c == '(' || c == ')') {
        let Some(rest) = word.strip_prefix('%') else { continue };
        // macro programs: `%%1` → `%1`
        let (macro_mark, rest) = match rest.strip_prefix('%') {
            Some(r) => ("%", r),
            None => ("", rest),
        };
        let digits: String = rest.chars().take_while(char::is_ascii_alphanumeric).collect();
        if digits.is_empty() || (!macro_mark.is_empty() && !digits.bytes().all(|b| b.is_ascii_digit())) {
            continue;
        }
        let name = format!("{macro_mark}{digits}");
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// File content without the frame the control adds on output (leading/trailing line ends,
/// spaces and the end character 0x04): used to compare a sent file with the one read back.
pub fn core_content(data: &[u8]) -> &[u8] {
    let skip = |b: &u8| matches!(*b, b'\r' | b'\n' | b' ' | 0x04);
    let start = data.iter().position(|b| !skip(b)).unwrap_or(data.len());
    let end = data.iter().rposition(|b| !skip(b)).map_or(start, |i| i + 1);
    data.get(start..end).unwrap_or_default()
}

/// Same program text (see [`core_content`]).
pub fn same_content(a: &[u8], b: &[u8]) -> bool {
    core_content(a) == core_content(b)
}

/// Data of `from` for the number `to`: DIALOG 11 heads renumbered (checksums recomputed),
/// files without heads unchanged.
pub fn renumbered(data: &[u8], from: &str, to: &str) -> Result<Vec<u8>, String> {
    if crate::nc::d11::program_names(data).is_empty() {
        return Ok(data.to_vec());
    }
    crate::nc::d11::renumber(data, from, to).map(|r| r.data)
}

struct Ctx {
    block_s: f64,
    max_text: usize,
    wait: Option<f64>,
    ident: std::cell::Cell<IdentChoice>,
    pause_s: f64,
}

/// Before a request: wait the pause and drop telegrams left over from the last exchange.
fn settle(link: &mut Lsv2Link<'_>, c: &Ctx, log: StepLog<'_>) -> Result<(), LinkError> {
    link.pause(c.pause_s)?;
    let stale: Vec<Vec<u8>> = link.inbox.drain(..).collect();
    for text in stale {
        log(format!("Übrig gebliebenes Telegramm verworfen: {}", String::from_utf8_lossy(&text)));
    }
    Ok(())
}

/// The control answered with the start or data of an output nobody asked for (it repeated a
/// previous request): end it with `T BD`, so it does not wait for `T NB`.
fn end_stray_output(link: &mut Lsv2Link<'_>, c: &Ctx, end: &DncEnd, log: StepLog<'_>) -> Result<(), LinkError> {
    let DncEnd::Aborted(text) = end else { return Ok(()) };
    let answer = text.trim_start_matches("Unerwartet: ").trim_start_matches('\u{4}');
    if answer.starts_with("M RT") || (answer.starts_with("R ") && !answer.starts_with("R CLF")) {
        log("Antwort passt nicht zum Auftrag – Ausgabe der Steuerung wird beendet".into());
        release(link, c, log)?;
    }
    Ok(())
}

/// Longest wait for further telegrams after `T BD` (seconds).
const RELEASE_WAIT_S: f64 = 3.0;

/// End an output or input the control is stuck in (observed 2026-12-03: after a repeated
/// request the control waited for `T NB` until it was restarted): `T BD` (HB3: "nicht bereit"),
/// then every further data telegram is answered with `T NB` until `T FD`/`T BD` or silence, and
/// the data are dropped. Nothing in the control is changed. Returns a German summary.
fn release(link: &mut Lsv2Link<'_>, c: &Ctx, log: StepLog<'_>) -> Result<String, LinkError> {
    log("PC → CNC: T BD".into());
    send_message(link, b"T BD", c.block_s)?;
    let mut dropped = 0usize;
    for _ in 0..10_000 {
        let Some(message) = receive_message(link, Some(RELEASE_WAIT_S), c.block_s)? else {
            break;
        };
        let (code, rest) = split_code(&message);
        let code = normalized_code(code);
        log(format!("CNC → PC: {} (+ {} Zeichen, verworfen)", String::from_utf8_lossy(&code), rest.len()));
        match code.as_slice() {
            b"T FD" | b"T BD" => break,
            _ if code.starts_with(b"R ") || code == b"M RT" || code == b"T WA" => {
                dropped += rest.len();
                log("PC → CNC: T NB".into());
                send_message(link, b"T NB", c.block_s)?;
            }
            _ => break,
        }
    }
    Ok(if dropped == 0 {
        "Steuerung freigegeben (T BD gesendet, keine weitere Ausgabe).".into()
    } else {
        format!("Steuerung freigegeben – angefangene Ausgabe beendet ({dropped} Zeichen verworfen).")
    })
}

impl Ctx {
    fn code(&self, code: &[u8], name: &str) -> Vec<u8> {
        with_code(code, self.ident.get().style, name)
    }
}

fn refused(out: &DncOutput, code: &[u8]) -> bool {
    matches!(&out.end, DncEnd::Aborted(t) if t.as_bytes().starts_with(code) && t.as_bytes().get(CODE_LEN) == Some(&b'F'))
}

fn end_text(end: &DncEnd) -> String {
    match end {
        DncEnd::Finished => "fertig".into(),
        DncEnd::Aborted(t) | DncEnd::DeclinedInput(t) => format!("„{}“", t.trim()),
    }
}

/// `PTPP`+id. While the spelling is not confirmed, a `PTPPF` answer leads to the next
/// spelling (read only, nothing is changed); the accepted spelling is kept.
fn fetch(link: &mut Lsv2Link<'_>, c: &Ctx, name: &str, log: StepLog<'_>) -> Result<DncOutput, LinkError> {
    let first = c.ident.get();
    let styles: Vec<IdentStyle> = if first.confirmed {
        vec![first.style]
    } else {
        std::iter::once(first.style).chain(IdentStyle::ALL.into_iter().filter(|s| *s != first.style)).collect()
    };
    let mut last = None;
    for style in styles {
        settle(link, c, log)?;
        let start = link.monotonic();
        // bytes received so far, for the progress display (the size is not known in advance)
        let mut progress = |l: &mut Lsv2Link<'_>, _blocks: usize, bytes: usize| {
            let elapsed_s = l.monotonic() - start;
            l.emit(Event::ReceiveProgress(ReceiveProgress {
                state: ReceiveState::Receiving,
                bytes_received: bytes,
                elapsed_s,
                idle_s: 0.0,
            }));
        };
        let out =
            collect_output(link, &with_code(b"PTPP", style, name), b"R PP", c.wait, c.block_s, log, &mut progress)?;
        end_stray_output(link, c, &out.end, log)?;
        if out.end == DncEnd::Finished {
            if !first.confirmed {
                log(format!("Steuerung akzeptiert die Kennung in der Schreibweise {}", style.label_for(name)));
            }
            c.ident.set(IdentChoice { style, confirmed: true });
            return Ok(out);
        }
        if first.confirmed || !refused(&out, b"PTPP") {
            return Ok(out);
        }
        log(format!("Schreibweise {} abgelehnt – nächste versuchen", style.label_for(name)));
        last = Some(out);
    }
    Ok(last.unwrap_or(DncOutput {
        ident: String::new(),
        data: Vec::new(),
        blocks: 0,
        end: DncEnd::Aborted("keine Schreibweise".into()),
    }))
}

fn send(link: &mut Lsv2Link<'_>, c: &Ctx, name: &str, data: &[u8], log: StepLog<'_>) -> Result<DncInput, LinkError> {
    settle(link, c, log)?;
    let start = link.monotonic();
    let total_lines = data.iter().filter(|b| **b == b'\n').count();
    let (mut counted, mut line) = (0usize, 0usize);
    // bytes and lines sent so far, for the progress display (lines counted incrementally)
    let mut progress = |l: &mut Lsv2Link<'_>, _blocks: usize, bytes: usize| {
        line += data.get(counted..bytes).map_or(0, |d| d.iter().filter(|b| **b == b'\n').count());
        counted = counted.max(bytes);
        let elapsed_s = l.monotonic() - start;
        l.emit(Event::Progress(TransferProgress {
            bytes_done: bytes,
            bytes_total: data.len(),
            current_line: line,
            total_lines,
            elapsed_s,
        }));
    };
    // serve_input answers a request with PRPP + its identification
    let sent = serve_input(link, &c.code(b"PRPP", name), data, c.max_text, c.wait, c.block_s, log, &mut progress)?;
    end_stray_output(link, c, &sent.end, log)?;
    Ok(sent)
}

/// `R CL`+id → `M OK` (deleted) or anything else (not deleted, text returned).
fn remove(link: &mut Lsv2Link<'_>, c: &Ctx, name: &str, log: StepLog<'_>) -> Result<DncEnd, LinkError> {
    settle(link, c, log)?;
    let request = c.code(b"R CL", name);
    log(format!("PC → CNC: {}", String::from_utf8_lossy(&request)));
    send_message(link, &request, c.block_s)?;
    let Some(answer) = receive_message(link, Some(RESPONSE_S), c.block_s)? else {
        return Err(protocol_error(
            ErrorKind::Timeout,
            "Keine Antwort der CNC auf das Löschen (24 s).",
            link.transport_name(),
        ));
    };
    let text = String::from_utf8_lossy(&answer).into_owned();
    log(format!("CNC → PC: {text}"));
    let (code, _) = split_code(&answer);
    if normalized_code(code) == b"M OK" && answer.get(CODE_LEN) != Some(&b'F') {
        return Ok(DncEnd::Finished);
    }
    let end = DncEnd::Aborted(text);
    end_stray_output(link, c, &end, log)?;
    Ok(end)
}

/// Fetch `name` completely and store it as backup. `Err(report)` = stop, nothing changed.
fn backup(
    link: &mut Lsv2Link<'_>,
    c: &Ctx,
    name: &str,
    log: StepLog<'_>,
    store: BackupStore<'_>,
) -> Result<Result<(DncOutput, String), ExternReport>, LinkError> {
    log(format!("Sicherung: %{name} holen"));
    let out = fetch(link, c, name, log)?;
    if out.end != DncEnd::Finished || out.data.is_empty() {
        return Ok(Err(ExternReport::fail(format!(
            "%{name} konnte nicht vollständig geholt werden ({}) – nichts geändert.",
            end_text(&out.end)
        ))));
    }
    match store(name, &out.data) {
        Ok(file) => {
            log(format!("Sicherung gespeichert: {file}"));
            Ok(Ok((out, file)))
        }
        Err(err) => Ok(Err(ExternReport::fail(format!("Sicherung nicht gespeichert ({err}) – nichts geändert.")))),
    }
}

/// Send `data` as `to` and read it back; `Ok(None)` = sent and identical.
fn send_checked(
    link: &mut Lsv2Link<'_>,
    c: &Ctx,
    to: &str,
    data: &[u8],
    log: StepLog<'_>,
) -> Result<Option<String>, LinkError> {
    let sent = send(link, c, to, data, log)?;
    if sent.end != DncEnd::Finished {
        return Ok(Some(format!("Steuerung hat %{to} nicht angenommen ({}).", end_text(&sent.end))));
    }
    log(format!("Kontrolle: %{to} zurücklesen"));
    let back = fetch(link, c, to, log)?;
    if back.end != DncEnd::Finished {
        return Ok(Some(format!("%{to} gesendet, Kontrolle nicht möglich ({}).", end_text(&back.end))));
    }
    if !same_content(&back.data, data) {
        return Ok(Some(format!("%{to} gesendet, aber zurückgelesen nicht identisch.")));
    }
    Ok(None)
}

fn copy(
    link: &mut Lsv2Link<'_>,
    c: &Ctx,
    from: &str,
    to: &str,
    log: StepLog<'_>,
    store: BackupStore<'_>,
) -> Result<ExternReport, LinkError> {
    let (original, file) = match backup(link, c, from, log, store)? {
        Ok(v) => v,
        Err(report) => return Ok(report),
    };
    let data = match renumbered(&original.data, from, to) {
        Ok(d) => d,
        Err(err) => return Ok(ExternReport::fail(format!("%{from} nicht umnummerierbar: {err}")).with_backup(&file)),
    };
    Ok(match send_checked(link, c, to, &data, log)? {
        None => ExternReport::ok(format!("%{from} nach %{to} kopiert und geprüft.")).with_backup(&file),
        Some(problem) => ExternReport::fail(problem).with_backup(&file),
    })
}

fn rename(
    link: &mut Lsv2Link<'_>,
    c: &Ctx,
    from: &str,
    to: &str,
    log: StepLog<'_>,
    store: BackupStore<'_>,
) -> Result<ExternReport, LinkError> {
    let copied = copy(link, c, from, to, log, store)?;
    if !copied.ok {
        return Ok(ExternReport { text: format!("{} %{from} bleibt unverändert.", copied.text), ..copied });
    }
    let file = copied.backup_file.clone().unwrap_or_default();
    Ok(match remove(link, c, from, log)? {
        DncEnd::Finished => ExternReport::ok(format!("%{from} in %{to} umbenannt (geprüft).")).with_backup(&file),
        end => {
            ExternReport::fail(format!("%{to} angelegt und geprüft, aber %{from} nicht gelöscht ({}).", end_text(&end)))
                .with_backup(&file)
        }
    })
}

fn replace_tools(
    link: &mut Lsv2Link<'_>,
    c: &Ctx,
    data: &[u8],
    log: StepLog<'_>,
    store: BackupStore<'_>,
) -> Result<ExternReport, LinkError> {
    let tt = TOOL_TABLE;
    log("Sicherung: %TT holen".into());
    let old = fetch(link, c, tt, log)?;
    let file = if old.end == DncEnd::Finished && !old.data.is_empty() {
        match store(tt, &old.data) {
            Ok(file) => file,
            Err(err) => {
                return Ok(ExternReport::fail(format!("Sicherung nicht gespeichert ({err}) – nichts geändert.")))
            }
        }
    } else {
        log(format!("Keine Werkzeugtabelle in der Steuerung ({})", end_text(&old.end)));
        String::new()
    };
    let has_old = !file.is_empty();
    let first = send(link, c, tt, data, log)?;
    if first.end != DncEnd::Finished {
        if !has_old {
            return Ok(ExternReport::fail(format!("Steuerung hat %TT nicht angenommen ({}).", end_text(&first.end))));
        }
        // the control does not overwrite: delete the old table, then send again
        log("%TT vorhanden – alte Tabelle löschen (Sicherung liegt vor)".into());
        let removed = remove(link, c, tt, log)?;
        if removed != DncEnd::Finished {
            return Ok(ExternReport::fail(format!(
                "Alte Werkzeugtabelle nicht löschbar ({}) – nichts geändert.",
                end_text(&removed)
            ))
            .with_backup(&file));
        }
        let second = send(link, c, tt, data, log)?;
        if second.end != DncEnd::Finished {
            log("Neue Tabelle nicht angenommen – Sicherung zurückschreiben".into());
            let restored = send(link, c, tt, &old.data, log)?;
            let state = if restored.end == DncEnd::Finished {
                "alte Tabelle wiederhergestellt"
            } else {
                "ACHTUNG: alte Tabelle NICHT wiederhergestellt – Sicherung von Hand einlesen"
            };
            return Ok(ExternReport::fail(format!(
                "Steuerung hat die neue %TT nicht angenommen ({}); {state}.",
                end_text(&second.end)
            ))
            .with_backup(&file));
        }
    }
    log("Kontrolle: %TT zurücklesen".into());
    let back = fetch(link, c, tt, log)?;
    let report = if back.end != DncEnd::Finished {
        ExternReport::fail(format!(
            "Werkzeugtabelle geschrieben, Kontrolle nicht möglich ({}) – an der Steuerung prüfen.",
            end_text(&back.end)
        ))
    } else if same_content(&back.data, data) {
        ExternReport::ok("Werkzeugtabelle geschrieben und geprüft.")
    } else {
        // keep both files for the comparison by the operator
        let kept = [("TT_gesendet", data), ("TT_zurueckgelesen", back.data.as_slice())]
            .into_iter()
            .filter_map(|(label, bytes)| store(label, bytes).ok())
            .collect::<Vec<_>>();
        for file in &kept {
            log(format!("Zum Vergleich gespeichert: {file}"));
        }
        let differences = crate::toolsync::table_differences(data, &back.data);
        if differences.is_empty() {
            ExternReport::ok(
                "Werkzeugtabelle geschrieben und geprüft (alle Werkzeugwerte gleich; die Steuerung hat die Zeilen \
                 anders formatiert).",
            )
        } else {
            for line in &differences {
                log(format!("Abweichung: {line}"));
            }
            ExternReport::fail(format!(
                "Werkzeugtabelle geschrieben, aber zurückgelesen anders: {} – an der Steuerung prüfen.",
                differences.join("; ")
            ))
        }
    };
    Ok(if has_old { report.with_backup(&file) } else { report })
}

/// Directory, then every program and `%TT` one by one, each stored with `store` (only `PTCD`
/// and `PTPP`, nothing in the control is changed). Machine parameters are skipped.
fn backup_all(
    link: &mut Lsv2Link<'_>,
    c: &Ctx,
    log: StepLog<'_>,
    store: BackupStore<'_>,
) -> Result<ExternReport, LinkError> {
    settle(link, c, log)?;
    let mut none = |_: &mut Lsv2Link<'_>, _: usize, _: usize| {};
    let dir = collect_output(link, b"PTCD", b"R *", c.wait, c.block_s, log, &mut none)?;
    end_stray_output(link, c, &dir.end, log)?;
    if dir.end != DncEnd::Finished {
        return Ok(ExternReport::fail(format!(
            "Inhaltsverzeichnis nicht lesbar ({}) – nichts gesichert.",
            end_text(&dir.end)
        )));
    }
    let mut names: Vec<String> =
        directory_names(&dir.data).into_iter().filter(|n| check_name(n, false).is_ok()).collect();
    let listed = names.len();
    if !names.iter().any(|n| n == TOOL_TABLE) {
        names.push(TOOL_TABLE.into());
    }
    let (mut saved, mut failed, mut last_file, mut files) = (Vec::new(), Vec::new(), None, Vec::new());
    for name in &names {
        log(format!("Sicherung: %{name} holen"));
        let out = fetch(link, c, name, log)?;
        if out.end != DncEnd::Finished || out.data.is_empty() {
            if name == TOOL_TABLE && listed < names.len() {
                log(format!("Keine Werkzeugtabelle gesichert ({})", end_text(&out.end)));
            } else {
                failed.push(format!("%{name} ({})", end_text(&out.end)));
            }
            continue;
        }
        files.push((name.clone(), out.data.clone()));
        match store(name, &out.data) {
            Ok(file) => {
                log(format!("Gespeichert: {file}"));
                saved.push(format!("%{name}"));
                last_file = Some(file);
            }
            Err(err) => failed.push(format!("%{name} (nicht gespeichert: {err})")),
        }
    }
    let mut text = format!("{} Dateien gesichert: {}.", saved.len(), saved.join(", "));
    if !failed.is_empty() {
        text.push_str(&format!(" FEHLGESCHLAGEN: {}.", failed.join(", ")));
    }
    let mut report =
        if failed.is_empty() && !saved.is_empty() { ExternReport::ok(text) } else { ExternReport::fail(text) };
    report.data = Some(dir);
    report.backup_file = last_file;
    report.files = files;
    Ok(report)
}

/// Run one job in DNC extern. `store` stores backups (before delete, rename, copy and
/// replacing the tool table) and returns the file written; an error there stops the job
/// before anything is changed. `options` holds the unverified settings; its spelling of the
/// identification is updated when the control accepted one (keep it for the next job).
#[allow(clippy::too_many_arguments)]
pub fn run_extern(
    transport: &mut dyn Transport,
    protocol: &ProtocolSettings,
    job: &ExternJob,
    clock: &dyn Clock,
    token: &CancelToken,
    events: &mut dyn EventSink,
    log: StepLog<'_>,
    store: BackupStore<'_>,
    options: &mut ExternOptions,
) -> Result<ExternReport, LinkError> {
    let refuse = |reason: String| protocol_error(ErrorKind::Configuration, reason, "DNC extern");
    match job {
        ExternJob::Directory | ExternJob::ReplaceTools { .. } | ExternJob::Release | ExternJob::BackupAll => {}
        ExternJob::Structure(n) | ExternJob::Fetch(n) => check_name(n, false).map_err(refuse)?,
        ExternJob::Send { name, .. } | ExternJob::Delete(name) => check_name(name, true).map_err(refuse)?,
        ExternJob::SendMany(items) => {
            if items.is_empty() {
                return Err(refuse("Keine Dateien gewählt.".into()));
            }
            for (i, (name, _)) in items.iter().enumerate() {
                check_name(name, true).map_err(refuse)?;
                if items.iter().skip(i + 1).any(|(other, _)| other == name) {
                    return Err(refuse(format!("%{name} ist mehrfach gewählt.")));
                }
            }
        }
        ExternJob::Copy { from, to } | ExternJob::Rename { from, to } => {
            check_name(from, true).map_err(refuse)?;
            check_name(to, true).map_err(refuse)?;
            if from == to {
                return Err(refuse("Alte und neue Nummer sind gleich.".into()));
            }
        }
    }
    if !transport.is_open() {
        transport.open()?;
    }
    let c = Ctx {
        block_s: ms(protocol.ack_timeout_ms).max(3.0),
        max_text: usize::try_from(protocol.max_telegram_length).unwrap_or(usize::MAX),
        wait: Some(120.0),
        ident: std::cell::Cell::new(options.ident),
        pause_s: options.pause_s.clamp(0.0, 30.0),
    };
    let mut link = Lsv2Link::new(transport, protocol, clock, token.clone(), events);
    let result = run_job(&mut link, &c, job, log, store);
    options.ident = c.ident.get();
    result
}

fn run_job(
    link: &mut Lsv2Link<'_>,
    c: &Ctx,
    job: &ExternJob,
    log: StepLog<'_>,
    store: BackupStore<'_>,
) -> Result<ExternReport, LinkError> {
    match job {
        ExternJob::Release => {
            settle(link, c, log)?;
            Ok(ExternReport::ok(release(link, c, log)?))
        }
        ExternJob::BackupAll => backup_all(link, c, log, store),
        ExternJob::SendMany(items) => {
            let (mut done, mut failed) = (Vec::new(), Vec::new());
            for (name, data) in items {
                log(format!("Senden: %{name}"));
                match send_checked(link, c, name, data, log)? {
                    None => done.push(format!("%{name}")),
                    Some(problem) => failed.push(problem),
                }
            }
            let mut text = format!("{} von {} Programmen gesendet und geprüft", done.len(), items.len());
            if !done.is_empty() {
                text.push_str(&format!(" ({})", done.join(", ")));
            }
            text.push('.');
            if !failed.is_empty() {
                text.push_str(&format!(" FEHLER: {}", failed.join(" ")));
            }
            Ok(if failed.is_empty() { ExternReport::ok(text) } else { ExternReport::fail(text) })
        }
        ExternJob::Directory | ExternJob::Structure(_) | ExternJob::Fetch(_) => {
            let mut none = |_: &mut Lsv2Link<'_>, _: usize, _: usize| {};
            let out = match job {
                ExternJob::Directory | ExternJob::Structure(_) => {
                    settle(link, c, log)?;
                    let out = match job {
                        ExternJob::Structure(n) => {
                            collect_output(link, &c.code(b"PTPD", n), b"R PD", c.wait, c.block_s, log, &mut none)?
                        }
                        _ => collect_output(link, b"PTCD", b"R *", c.wait, c.block_s, log, &mut none)?,
                    };
                    end_stray_output(link, c, &out.end, log)?;
                    out
                }
                ExternJob::Fetch(n) => fetch(link, c, n, log)?,
                _ => return Ok(ExternReport::fail("interner Fehler")),
            };
            let ok = out.end == DncEnd::Finished;
            let text = if ok {
                format!("{}: {} Zeichen empfangen.", job.label(), out.data.len())
            } else {
                format!("{}: Steuerung meldet {}.", job.label(), end_text(&out.end))
            };
            Ok(ExternReport { ok, text, data: Some(out), backup_file: None, files: Vec::new() })
        }
        ExternJob::Send { name, data } => {
            let sent = send(link, c, name, data, log)?;
            Ok(if sent.end == DncEnd::Finished {
                ExternReport::ok(format!("%{name} gesendet ({} Bytes).", sent.bytes_sent))
            } else {
                ExternReport::fail(format!("%{name} nicht angenommen ({}).", end_text(&sent.end)))
            })
        }
        ExternJob::Delete(n) => {
            let (_, file) = match backup(link, c, n, log, store)? {
                Ok(v) => v,
                Err(report) => return Ok(report),
            };
            Ok(match remove(link, c, n, log)? {
                DncEnd::Finished => ExternReport::ok(format!("%{n} gelöscht.")).with_backup(&file),
                end => ExternReport::fail(format!("%{n} nicht gelöscht ({}).", end_text(&end))).with_backup(&file),
            })
        }
        ExternJob::Copy { from, to } => copy(link, c, from, to, log, store),
        ExternJob::Rename { from, to } => rename(link, c, from, to, log, store),
        ExternJob::ReplaceTools { data } => replace_tools(link, c, data, log, store),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::FakeClock;
    use crate::tooldb::d11_checksum;
    use crate::transfer::dnc::tests::{protocol, DncCnc};
    use crate::transfer::NoEvents;
    use std::collections::BTreeMap;
    use std::sync::Arc;

    fn program(name: &str) -> Vec<u8> {
        let part = format!("%{name}   ( -D11-000028- - - )\r\nN10 G54\r\nN20 G0 X10\r\n");
        format!("\r\n\r\n{part}?\r\n{}\r\n\x04", d11_checksum(part.as_bytes())).into_bytes()
    }

    fn machine(programs: &[(&str, Vec<u8>)]) -> DncCnc {
        let mut c = DncCnc::idle(&protocol(), Arc::new(FakeClock::default()), &[]);
        c.memory = Some(programs.iter().map(|(n, d)| ((*n).to_string(), d.clone())).collect::<BTreeMap<_, _>>());
        c
    }

    fn run(c: &mut DncCnc, job: ExternJob, backups: &mut Vec<String>) -> ExternReport {
        let clock = FakeClock::default();
        let mut steps = Vec::new();
        let mut store = |name: &str, _: &[u8]| {
            backups.push(name.to_string());
            Ok(format!("vor_{name}.nc"))
        };
        let r = run_extern(
            c,
            &protocol(),
            &job,
            &clock,
            &CancelToken::new(),
            &mut NoEvents,
            &mut |s| steps.push(s),
            &mut store,
            &mut ExternOptions::default(),
        )
        .unwrap();
        assert!(!steps.is_empty());
        r
    }

    fn memory(c: &DncCnc) -> Vec<String> {
        c.memory.as_ref().map(|m| m.keys().cloned().collect()).unwrap_or_default()
    }

    #[test]
    fn directory_fetch_send() {
        let mut c = machine(&[("10", program("10")), ("TT", b"%TT\r\nTT1 R4 L160\r\n".to_vec())]);
        let r = run(&mut c, ExternJob::Directory, &mut Vec::new());
        assert!(r.ok, "{r:?}");
        assert_eq!(directory_names(&r.data.unwrap().data), vec!["10", "TT"]);
        assert_eq!(c.from_pc, vec!["PTCD", "T NB", "T NB"]);
        let r = run(&mut c, ExternJob::Fetch("10".into()), &mut Vec::new());
        assert_eq!(r.data.unwrap().data, program("10"));
        let r = run(&mut c, ExternJob::Send { name: "99".into(), data: program("99") }, &mut Vec::new());
        assert!(r.ok, "{r:?}");
        assert_eq!(memory(&c), vec!["10", "99", "TT"]);
        // the control never overwrites
        let r = run(&mut c, ExternJob::Send { name: "99".into(), data: program("99") }, &mut Vec::new());
        assert!(!r.ok && r.text.contains("PRPPF"), "{r:?}");
    }

    #[test]
    fn send_and_fetch_report_progress() {
        let mut c = machine(&[("10", program("10"))]);
        let mut events: Vec<Event> = Vec::new();
        let job = |c: &mut DncCnc, job: ExternJob, events: &mut Vec<Event>| {
            let mut store = |_: &str, _: &[u8]| Ok(String::new());
            run_extern(
                c,
                &protocol(),
                &job,
                &FakeClock::default(),
                &CancelToken::new(),
                events,
                &mut |_| {},
                &mut store,
                &mut ExternOptions::default(),
            )
            .unwrap()
        };
        let data = program("99");
        assert!(job(&mut c, ExternJob::Send { name: "99".into(), data: data.clone() }, &mut events).ok);
        let last = events.iter().rev().find_map(|e| match e {
            Event::Progress(p) => Some(p.clone()),
            _ => None,
        });
        let last = last.unwrap();
        assert_eq!((last.bytes_done, last.bytes_total), (data.len(), data.len()));
        assert_eq!(last.current_line, last.total_lines);
        events.clear();
        job(&mut c, ExternJob::Fetch("10".into()), &mut events);
        assert!(events.iter().any(|e| matches!(e, Event::ReceiveProgress(p) if p.bytes_received > 0)));
    }

    #[test]
    fn copy_and_rename_check_before_deleting() {
        let mut c = machine(&[("10", program("10"))]);
        let mut backups = Vec::new();
        let r = run(&mut c, ExternJob::Copy { from: "10".into(), to: "20".into() }, &mut backups);
        assert!(r.ok, "{r:?}");
        assert_eq!(memory(&c), vec!["10", "20"]);
        assert_eq!(c.memory.as_ref().unwrap()["20"], program("20"), "heads and checksums renumbered");
        let r = run(&mut c, ExternJob::Rename { from: "10".into(), to: "30".into() }, &mut backups);
        assert!(r.ok, "{r:?}");
        assert_eq!(memory(&c), vec!["20", "30"]);
        assert_eq!(backups, vec!["10", "10"]);
        // target exists: nothing deleted
        let r = run(&mut c, ExternJob::Rename { from: "20".into(), to: "30".into() }, &mut backups);
        assert!(!r.ok && r.text.contains("unverändert"), "{r:?}");
        assert_eq!(memory(&c), vec!["20", "30"]);
    }

    #[test]
    fn delete_only_after_stored_backup() {
        let mut c = machine(&[("10", program("10"))]);
        let mut backups = Vec::new();
        let r = run(&mut c, ExternJob::Delete("10".into()), &mut backups);
        assert!(r.ok && r.backup_file.is_some(), "{r:?}");
        assert!(memory(&c).is_empty());
        // missing program: no backup, no R CL
        let r = run(&mut c, ExternJob::Delete("10".into()), &mut backups);
        assert!(!r.ok, "{r:?}");
        assert!(c.from_pc.iter().filter(|m| m.starts_with("R CL")).count() == 1);
        // backup cannot be stored: nothing deleted
        let mut c = machine(&[("10", program("10"))]);
        let clock = FakeClock::default();
        let mut store = |_: &str, _: &[u8]| Err("voll".to_string());
        let r = run_extern(
            &mut c,
            &protocol(),
            &ExternJob::Delete("10".into()),
            &clock,
            &CancelToken::new(),
            &mut NoEvents,
            &mut |_| {},
            &mut store,
            &mut ExternOptions::default(),
        )
        .unwrap();
        assert!(!r.ok && memory(&c) == vec!["10"], "{r:?}");
    }

    #[test]
    fn replace_tool_table_with_backup_and_check() {
        let old = b"%TT\r\nTT1 I/M:M R4 L160 S0 (3D Taster)\r\n?\r\n0819\r\n".to_vec();
        let new = b"%TT\r\nTT1 I/M:M R4 L161 S0 (3D Taster)\r\n?\r\n081A\r\n".to_vec();
        let mut c = machine(&[("TT", old)]);
        let mut backups = Vec::new();
        let r = run(&mut c, ExternJob::ReplaceTools { data: new.clone() }, &mut backups);
        assert!(r.ok, "{r:?}");
        assert_eq!(c.memory.as_ref().unwrap()["TT"], new);
        assert_eq!(backups, vec!["TT"]);
        // no table in the control yet: just sent
        let mut c = machine(&[]);
        let r = run(&mut c, ExternJob::ReplaceTools { data: new.clone() }, &mut Vec::new());
        assert!(r.ok && r.backup_file.is_none(), "{r:?}");
    }

    #[test]
    fn identification_spelling_is_found_by_reading_only() {
        // a control that accepts only `%10   ` (padded) and refuses anything else with 101
        let mut c = machine(&[("10", program("10"))]);
        c.ident_ok = Some(|id: &[u8]| id.len() == 6 && id.starts_with(b"%"));
        let clock = FakeClock::default();
        let mut ident = ExternOptions::default();
        let mut steps = Vec::new();
        let go = |c: &mut DncCnc, job: ExternJob, ident: &mut ExternOptions, steps: &mut Vec<String>| {
            run_extern(
                c,
                &protocol(),
                &job,
                &clock,
                &CancelToken::new(),
                &mut NoEvents,
                &mut |s| steps.push(s),
                &mut |n, _| Ok(format!("vor_{n}.nc")),
                ident,
            )
            .unwrap()
        };
        let r = go(&mut c, ExternJob::Fetch("10".into()), &mut ident, &mut steps);
        assert!(r.ok, "{r:?}");
        assert_eq!(ident.ident, IdentChoice { style: IdentStyle::Padded, confirmed: true });
        let tried: Vec<&String> = c.from_pc.iter().filter(|m| m.starts_with("PTPP")).collect();
        assert_eq!(tried, vec!["PTPP%10", "PTPP  %10", "PTPP%10   "]);
        assert!(steps.iter().any(|s| s.contains("akzeptiert")));
        // later jobs use the accepted spelling directly, also for writing
        let r = go(&mut c, ExternJob::Copy { from: "10".into(), to: "20".into() }, &mut ident, &mut steps);
        assert!(r.ok, "{r:?}");
        assert!(c.from_pc.iter().any(|m| m == "PRPP%20   "));
        // a program that is missing: no more trying once confirmed
        let before = c.from_pc.len();
        let r = go(&mut c, ExternJob::Fetch("77".into()), &mut ident, &mut steps);
        assert!(!r.ok && r.text.contains("PTPPF"), "{r:?}");
        assert_eq!(c.from_pc.len(), before + 1);
        // no spelling accepted: every one tried once, then the refusal is reported
        let mut c = machine(&[("10", program("10"))]);
        c.ident_ok = Some(|_: &[u8]| false);
        let mut ident = ExternOptions::default();
        let r = go(&mut c, ExternJob::Delete("10".into()), &mut ident, &mut steps);
        assert!(!r.ok && r.text.contains("nichts geändert"), "{r:?}");
        assert_eq!(c.from_pc.iter().filter(|m| m.starts_with("PTPP")).count(), IdentStyle::ALL.len());
        assert!(!c.from_pc.iter().any(|m| m.starts_with("R CL")));
        assert!(!ident.ident.confirmed);
    }

    #[test]
    fn pause_between_requests_and_stray_outputs_are_ended() {
        // control that repeats the previous request when the next one comes too soon
        let clock = FakeClock::default();
        let make = || {
            let mut c = DncCnc::idle(&protocol(), Arc::new(clock.clone()), &[]);
            c.memory = Some(BTreeMap::from([("10".to_string(), program("10"))]));
            c.min_gap = Some(1.0);
            c
        };
        let go = |c: &mut DncCnc, job: ExternJob, pause_s: f64| {
            let mut options = ExternOptions { pause_s, ..ExternOptions::default() };
            run_extern(
                c,
                &protocol(),
                &job,
                &clock,
                &CancelToken::new(),
                &mut NoEvents,
                &mut |_| {},
                &mut |n, _| Ok(format!("vor_{n}.nc")),
                &mut options,
            )
            .unwrap()
        };
        // without a pause: R CL is answered like the fetch before (M RT) – nothing deleted,
        // the stray output is ended with T BD
        let mut c = make();
        let r = go(&mut c, ExternJob::Delete("10".into()), 0.0);
        assert!(!r.ok, "{r:?}");
        assert_eq!(memory(&c), vec!["10"]);
        assert!(c.from_pc.iter().any(|m| m == "T BD"), "{:?}", c.from_pc);
        // releasing by hand changes nothing and reports the result
        let r = go(&mut c, ExternJob::Release, DEFAULT_PAUSE_S);
        assert!(r.ok && r.text.contains("freigegeben"), "{r:?}");
        assert!(!ExternJob::Release.writes());
        assert_eq!(memory(&c), vec!["10"]);
        // a control that ignores T BD: the rest of its output is taken with T NB and dropped
        let mut c = make();
        c.ignore_abort = true;
        let r = go(&mut c, ExternJob::Delete("10".into()), 0.0);
        assert!(!r.ok && memory(&c) == vec!["10"], "{r:?}");
        let tail: Vec<&String> = c.from_pc.iter().skip_while(|m| *m != "T BD").collect();
        assert!(tail.iter().filter(|m| **m == "T NB").count() >= 2, "{tail:?}");
        let r = go(&mut c, ExternJob::Directory, DEFAULT_PAUSE_S);
        assert!(r.ok, "control free again: {r:?}");
        // with the pause every job works
        let mut c = make();
        let r = go(&mut c, ExternJob::Rename { from: "10".into(), to: "20".into() }, DEFAULT_PAUSE_S);
        assert!(r.ok, "{r:?}");
        assert_eq!(memory(&c), vec!["20"]);
        assert!(!c.from_pc.iter().any(|m| m == "T BD"));
    }

    #[test]
    fn backup_all_fetches_every_program_and_the_tool_table() {
        let tt = b"%TT\r\nTT1 R4 L160\r\n".to_vec();
        let mut c = machine(&[("10", program("10")), ("20", program("20")), ("TT", tt)]);
        let mut backups = Vec::new();
        let r = run(&mut c, ExternJob::BackupAll, &mut backups);
        assert!(r.ok, "{r:?}");
        assert_eq!(backups, vec!["10", "20", "TT"]);
        assert_eq!(r.files.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), vec!["10", "20", "TT"]);
        assert_eq!(r.files[0].1, program("10"));
        assert!(!ExternJob::BackupAll.writes());
        assert!(!c.from_pc.iter().any(|m| m.starts_with("PRPP") || m.starts_with("R CL")));
        // macro programs (%%1) are listed in the directory and saved too
        let mut c = machine(&[("10", program("10")), ("%1", b"%%1\r\n?\r\n0000\r\n".to_vec())]);
        let mut backups = Vec::new();
        let r = run(&mut c, ExternJob::BackupAll, &mut backups);
        assert!(backups.contains(&"%1".to_string()), "{r:?} {backups:?}");
        assert!(c.from_pc.iter().any(|m| m == "PTPP%%1"), "{:?}", c.from_pc);
        // a program that cannot be fetched is reported, the rest is saved
        let mut c = machine(&[("10", program("10"))]);
        c.ident_ok = Some(|id: &[u8]| !id.windows(2).any(|w| w == b"10"));
        let mut backups = Vec::new();
        let r = run(&mut c, ExternJob::BackupAll, &mut backups);
        assert!(!r.ok && r.text.contains("FEHLGESCHLAGEN: %10"), "{r:?}");
    }

    #[test]
    fn send_many_checks_each_program() {
        let mut c = machine(&[("10", program("10"))]);
        let items = vec![
            ("30".to_string(), program("30")),
            ("10".to_string(), program("10")),
            ("40".to_string(), program("40")),
        ];
        let r = run(&mut c, ExternJob::SendMany(items), &mut Vec::new());
        // %10 exists (the control does not overwrite), the others are sent and read back
        assert!(!r.ok && r.text.starts_with("2 von 3") && r.text.contains("%10"), "{r:?}");
        assert_eq!(memory(&c), vec!["10", "30", "40"]);
        assert_eq!(c.memory.as_ref().unwrap()["10"], program("10"), "existing program unchanged");
        let twice = vec![("50".to_string(), program("50")), ("50".to_string(), program("50"))];
        let clock = FakeClock::default();
        let err = run_extern(
            &mut c,
            &protocol(),
            &ExternJob::SendMany(twice),
            &clock,
            &CancelToken::new(),
            &mut NoEvents,
            &mut |_| {},
            &mut |_, _| Ok(String::new()),
            &mut ExternOptions::default(),
        );
        assert!(err.is_err());
        assert!(ExternJob::SendMany(Vec::new()).writes());
    }

    #[test]
    fn names_are_checked() {
        assert!(check_name("10", true).is_ok());
        assert!(check_name("TT", false).is_ok());
        assert!(check_name("TT", true).is_err());
        assert!(check_name("MPG", false).unwrap_err().contains("Maschinenparameter"));
        assert!(check_name("1 0", false).is_err());
        // macro programs (observed at the FP2A: `%%1   ( -D11-000050-____F_-10.10.27-MAKRO BOHREN)`)
        assert!(check_name("%1", false).is_ok());
        assert!(check_name("%1", true).unwrap_err().contains("Makro"));
        assert!(check_name("%T", false).is_err());
        assert_eq!(typed_program(" %60 "), "60");
        assert!(is_macro("%1") && !is_macro("10"));
        assert_eq!(IdentStyle::Plain.format("%1"), b"%%1".to_vec());
        let dir = b"%10   ( -D11-000058-__E___-12.12.27-Bohrplatte)\r\n%%1   ( -D11-000050-____F_-10.10.27-MAKRO BOHREN)\r\n\r\n";
        assert_eq!(directory_names(dir), vec!["10".to_string(), "%1".to_string()]);
        assert_eq!(ident("10"), b"%10");
        assert_eq!(IdentStyle::TwoSpaces.format("10"), b"  %10");
        assert_eq!(IdentStyle::Padded.format("10"), b"%10   ");
        assert_eq!(IdentStyle::Bare.format("10"), b"10");
        assert_eq!(IdentStyle::Padded.label(), "„PTPP%10   “");
        assert!(same_content(b"\r\n%10\r\n?\r\n\x04", b"%10\r\n?\r\n"));
        let mut c = machine(&[("10", program("10"))]);
        let clock = FakeClock::default();
        let job = ExternJob::Delete("TT".into());
        let err = run_extern(
            &mut c,
            &protocol(),
            &job,
            &clock,
            &CancelToken::new(),
            &mut NoEvents,
            &mut |_| {},
            &mut |_, _| Ok(String::new()),
            &mut ExternOptions::default(),
        );
        assert!(err.is_err(), "the tool table is only replaced, never deleted alone");
    }
}
