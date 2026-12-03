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
//! Not verified at the FP2A (assumptions, see docs/VERIFICATION_CHECKLIST.md): the
//! identification is sent as two spaces + `%` + name, like the CNC sends it in DNC lokal
//! (`RDPP  %10`); the format of the directory text is unknown and shown unchanged.

use crate::clock::{CancelToken, Clock};
use crate::model::ProtocolSettings;
use crate::transfer::dnc::{
    collect_output, normalized_code, receive_message, send_message, serve_input, split_code, DncEnd, DncInput,
    DncOutput, StepLog, CODE_LEN, RESPONSE_S,
};
use crate::transfer::lsv2::{ms, protocol_error, LinkError, Lsv2Link};
use crate::transfer::EventSink;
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
}

impl ExternJob {
    pub fn label(&self) -> String {
        match self {
            ExternJob::Directory => "Inhaltsverzeichnis holen".into(),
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
        !matches!(self, ExternJob::Directory | ExternJob::Structure(_) | ExternJob::Fetch(_))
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
}

impl ExternReport {
    fn ok(text: impl Into<String>) -> Self {
        Self { ok: true, text: text.into(), data: None, backup_file: None }
    }
    fn fail(text: impl Into<String>) -> Self {
        Self { ok: false, text: text.into(), data: None, backup_file: None }
    }
    fn with_backup(mut self, file: &str) -> Self {
        self.backup_file = Some(file.to_string());
        self
    }
}

/// Stores a backup (name, data) and returns the file written.
pub type BackupStore<'a> = &'a mut dyn FnMut(&str, &[u8]) -> Result<String, String>;

/// Check a program name for DNC extern (`10`, `TT`): letters and digits only, no machine
/// parameters. German error text.
pub fn check_name(name: &str, program_only: bool) -> Result<(), String> {
    let name = name.trim().trim_start_matches('%');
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

/// Identification as sent: two spaces, `%`, name (assumption, see module docs).
pub fn ident(name: &str) -> Vec<u8> {
    format!("  %{}", name.trim().trim_start_matches('%')).into_bytes()
}

fn with_code(code: &[u8], name: &str) -> Vec<u8> {
    let mut t = code.to_vec();
    t.extend_from_slice(&ident(name));
    t
}

/// Program names (`%…`) found in a directory text, in order, without duplicates.
pub fn directory_names(text: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(text);
    let mut names: Vec<String> = Vec::new();
    for word in text.split(|c: char| c.is_whitespace() || c == '(' || c == ')') {
        let Some(rest) = word.strip_prefix('%') else { continue };
        let name: String = rest.chars().take_while(char::is_ascii_alphanumeric).collect();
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
}

fn end_text(end: &DncEnd) -> String {
    match end {
        DncEnd::Finished => "fertig".into(),
        DncEnd::Aborted(t) | DncEnd::DeclinedInput(t) => format!("„{}“", t.trim()),
    }
}

fn fetch(link: &mut Lsv2Link<'_>, c: &Ctx, name: &str, log: StepLog<'_>) -> Result<DncOutput, LinkError> {
    let mut none = |_: &mut Lsv2Link<'_>, _: usize, _: usize| {};
    collect_output(link, &with_code(b"PTPP", name), b"R PP", c.wait, c.block_s, log, &mut none)
}

fn send(link: &mut Lsv2Link<'_>, c: &Ctx, name: &str, data: &[u8], log: StepLog<'_>) -> Result<DncInput, LinkError> {
    let mut none = |_: &mut Lsv2Link<'_>, _: usize, _: usize| {};
    // serve_input answers a request with PRPP + its identification
    serve_input(link, &with_code(b"PRPP", name), data, c.max_text, c.wait, c.block_s, log, &mut none)
}

/// `R CL`+id → `M OK` (deleted) or anything else (not deleted, text returned).
fn remove(link: &mut Lsv2Link<'_>, c: &Ctx, name: &str, log: StepLog<'_>) -> Result<DncEnd, LinkError> {
    let request = with_code(b"R CL", name);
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
    Ok(if normalized_code(code) == b"M OK" && answer.get(CODE_LEN) != Some(&b'F') {
        DncEnd::Finished
    } else {
        DncEnd::Aborted(text)
    })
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
    let report = if back.end == DncEnd::Finished && same_content(&back.data, data) {
        ExternReport::ok("Werkzeugtabelle geschrieben und geprüft.")
    } else {
        ExternReport::fail("Werkzeugtabelle geschrieben, aber zurückgelesen nicht identisch – an der Steuerung prüfen.")
    };
    Ok(if has_old { report.with_backup(&file) } else { report })
}

/// Run one job in DNC extern. `store` stores backups (before delete, rename, copy and
/// replacing the tool table) and returns the file written; an error there stops the job
/// before anything is changed.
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
) -> Result<ExternReport, LinkError> {
    let refuse = |reason: String| protocol_error(ErrorKind::Configuration, reason, "DNC extern");
    match job {
        ExternJob::Directory | ExternJob::ReplaceTools { .. } => {}
        ExternJob::Structure(n) | ExternJob::Fetch(n) => check_name(n, false).map_err(refuse)?,
        ExternJob::Send { name, .. } | ExternJob::Delete(name) => check_name(name, true).map_err(refuse)?,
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
    };
    let mut link = Lsv2Link::new(transport, protocol, clock, token.clone(), events);
    let link = &mut link;
    match job {
        ExternJob::Directory | ExternJob::Structure(_) | ExternJob::Fetch(_) => {
            let mut none = |_: &mut Lsv2Link<'_>, _: usize, _: usize| {};
            let out = match job {
                ExternJob::Directory => collect_output(link, b"PTCD", b"R CD", c.wait, c.block_s, log, &mut none)?,
                ExternJob::Structure(n) => {
                    collect_output(link, &with_code(b"PTPD", n), b"R PD", c.wait, c.block_s, log, &mut none)?
                }
                ExternJob::Fetch(n) => fetch(link, &c, n, log)?,
                _ => return Ok(ExternReport::fail("interner Fehler")),
            };
            let ok = out.end == DncEnd::Finished;
            let text = if ok {
                format!("{}: {} Zeichen empfangen.", job.label(), out.data.len())
            } else {
                format!("{}: Steuerung meldet {}.", job.label(), end_text(&out.end))
            };
            Ok(ExternReport { ok, text, data: Some(out), backup_file: None })
        }
        ExternJob::Send { name, data } => {
            let sent = send(link, &c, name, data, log)?;
            Ok(if sent.end == DncEnd::Finished {
                ExternReport::ok(format!("%{name} gesendet ({} Bytes).", sent.bytes_sent))
            } else {
                ExternReport::fail(format!("%{name} nicht angenommen ({}).", end_text(&sent.end)))
            })
        }
        ExternJob::Delete(n) => {
            let (_, file) = match backup(link, &c, n, log, store)? {
                Ok(v) => v,
                Err(report) => return Ok(report),
            };
            Ok(match remove(link, &c, n, log)? {
                DncEnd::Finished => ExternReport::ok(format!("%{n} gelöscht.")).with_backup(&file),
                end => ExternReport::fail(format!("%{n} nicht gelöscht ({}).", end_text(&end))).with_backup(&file),
            })
        }
        ExternJob::Copy { from, to } => copy(link, &c, from, to, log, store),
        ExternJob::Rename { from, to } => rename(link, &c, from, to, log, store),
        ExternJob::ReplaceTools { data } => replace_tools(link, &c, data, log, store),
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
    fn names_are_checked() {
        assert!(check_name("10", true).is_ok());
        assert!(check_name("TT", false).is_ok());
        assert!(check_name("TT", true).is_err());
        assert!(check_name("MPG", false).unwrap_err().contains("Maschinenparameter"));
        assert!(check_name("1 0", false).is_err());
        assert_eq!(ident("%10"), b"  %10");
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
        );
        assert!(err.is_err(), "the tool table is only replaced, never deleted alone");
    }
}
