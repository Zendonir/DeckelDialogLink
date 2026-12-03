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
    collect_output, normalized_code, receive_message, send_message, serve_input, split_code, BlockProgress, DncEnd,
    DncInput, DncOutput, StepLog, CODE_LEN, RESPONSE_S,
};
use crate::transfer::lsv2::{ms, protocol_error, LinkError, Lsv2Link};
use crate::transfer::EventSink;
use crate::transport::{ErrorKind, Transport};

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
}

impl ExternJob {
    pub fn label(&self) -> String {
        match self {
            ExternJob::Directory => "Inhaltsverzeichnis holen".into(),
            ExternJob::Structure(n) => format!("Programmstruktur %{n} holen"),
            ExternJob::Fetch(n) => format!("%{n} holen"),
            ExternJob::Send { name, .. } => format!("%{name} senden"),
            ExternJob::Delete(n) => format!("%{n} löschen"),
        }
    }
}

/// Result of a job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExternResult {
    /// Directory, structure or fetched program.
    Data(DncOutput),
    Sent(DncInput),
    /// Deleted after the backup `backup` was stored; `end` = `Finished` on `M OK`.
    Deleted {
        backup: DncOutput,
        backup_file: String,
        end: DncEnd,
    },
    /// Backup was incomplete or not stored: nothing deleted.
    NotDeleted {
        backup: DncOutput,
        reason: String,
    },
}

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

/// `R CL`+id → `M OK` (deleted) or anything else (not deleted, text returned).
fn delete(link: &mut Lsv2Link<'_>, name: &str, block_s: f64, log: StepLog<'_>) -> Result<DncEnd, LinkError> {
    let request = with_code(b"R CL", name);
    log(format!("PC → CNC: {}", String::from_utf8_lossy(&request)));
    send_message(link, &request, block_s)?;
    let Some(answer) = receive_message(link, Some(RESPONSE_S), block_s)? else {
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

/// Run one job in DNC extern. `store_backup` stores the fetched program before a delete and
/// returns the file name; an error there prevents the delete.
#[allow(clippy::too_many_arguments)]
pub fn run_extern(
    transport: &mut dyn Transport,
    protocol: &ProtocolSettings,
    job: &ExternJob,
    clock: &dyn Clock,
    token: &CancelToken,
    events: &mut dyn EventSink,
    log: StepLog<'_>,
    store_backup: &mut dyn FnMut(&DncOutput) -> Result<String, String>,
) -> Result<ExternResult, LinkError> {
    let block_s = ms(protocol.ack_timeout_ms).max(3.0);
    let max_text = usize::try_from(protocol.max_telegram_length).unwrap_or(usize::MAX);
    let refuse = |reason: String| protocol_error(ErrorKind::Configuration, reason, "DNC extern");
    match job {
        ExternJob::Directory => {}
        ExternJob::Structure(n) | ExternJob::Fetch(n) => check_name(n, false).map_err(refuse)?,
        ExternJob::Send { name, .. } | ExternJob::Delete(name) => check_name(name, true).map_err(refuse)?,
    }
    if !transport.is_open() {
        transport.open()?;
    }
    let mut link = Lsv2Link::new(transport, protocol, clock, token.clone(), events);
    let mut no_progress = |_: &mut Lsv2Link<'_>, _: usize, _: usize| {};
    let progress: BlockProgress<'_> = &mut no_progress;
    let wait = Some(120.0);
    match job {
        ExternJob::Directory => {
            Ok(ExternResult::Data(collect_output(&mut link, b"PTCD", b"R CD", wait, block_s, log, progress)?))
        }
        ExternJob::Structure(n) => Ok(ExternResult::Data(collect_output(
            &mut link,
            &with_code(b"PTPD", n),
            b"R PD",
            wait,
            block_s,
            log,
            progress,
        )?)),
        ExternJob::Fetch(n) => Ok(ExternResult::Data(collect_output(
            &mut link,
            &with_code(b"PTPP", n),
            b"R PP",
            wait,
            block_s,
            log,
            progress,
        )?)),
        ExternJob::Send { name, data } => {
            // serve_input answers a request with PRPP + its identification
            let request = with_code(b"PRPP", name);
            Ok(ExternResult::Sent(serve_input(&mut link, &request, data, max_text, wait, block_s, log, progress)?))
        }
        ExternJob::Delete(n) => {
            log(format!("Sicherung vor dem Löschen: %{n} holen"));
            let backup = collect_output(&mut link, &with_code(b"PTPP", n), b"R PP", wait, block_s, log, progress)?;
            if backup.end != DncEnd::Finished || backup.data.is_empty() {
                return Ok(ExternResult::NotDeleted {
                    reason: "Sicherung nicht vollständig – nichts gelöscht.".into(),
                    backup,
                });
            }
            let backup_file = match store_backup(&backup) {
                Ok(file) => file,
                Err(err) => {
                    return Ok(ExternResult::NotDeleted {
                        reason: format!("Sicherung nicht gespeichert ({err}) – nichts gelöscht."),
                        backup,
                    })
                }
            };
            log(format!("Sicherung gespeichert: {backup_file}"));
            let end = delete(&mut link, n, block_s, log)?;
            Ok(ExternResult::Deleted { backup, backup_file, end })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::FakeClock;
    use crate::transfer::dnc::tests::{protocol, DncCnc};
    use crate::transfer::NoEvents;
    use std::sync::Arc;

    fn run(cnc: &mut DncCnc, job: ExternJob, stored: &mut Vec<Vec<u8>>) -> (ExternResult, Vec<String>) {
        let clock = FakeClock::default();
        let mut steps = Vec::new();
        let mut store = |o: &DncOutput| {
            stored.push(o.data.clone());
            Ok("Programm_10_backup.nc".to_string())
        };
        let r = run_extern(
            cnc,
            &protocol(),
            &job,
            &clock,
            &CancelToken::new(),
            &mut NoEvents,
            &mut |s| steps.push(s),
            &mut store,
        )
        .unwrap();
        (r, steps)
    }

    fn cnc(blocks: &[&[u8]]) -> DncCnc {
        DncCnc::idle(&protocol(), Arc::new(FakeClock::default()), blocks)
    }

    #[test]
    fn directory_fetch_send_per_hb3() {
        let mut c = cnc(&[b"%10   %11\r\n%TT\r\n"]);
        let (r, _) = run(&mut c, ExternJob::Directory, &mut Vec::new());
        let ExternResult::Data(out) = r else { panic!("{r:?}") };
        assert_eq!(out.end, DncEnd::Finished);
        assert_eq!(directory_names(&out.data), vec!["10", "11", "TT"]);
        assert_eq!(c.from_pc, vec!["PTCD", "T NB", "T NB"]);

        let mut c = cnc(&[b"%10\r\nN10\r\n?\r\n0000\r\n"]);
        let (r, _) = run(&mut c, ExternJob::Fetch("10".into()), &mut Vec::new());
        assert!(matches!(r, ExternResult::Data(ref o) if o.data.starts_with(b"%10")));
        assert_eq!(c.from_pc.first().map(String::as_str), Some("PTPP  %10"));

        let mut c = cnc(&[]);
        let (r, _) =
            run(&mut c, ExternJob::Send { name: "99".into(), data: b"%99\r\nN10\r\n".to_vec() }, &mut Vec::new());
        assert!(matches!(r, ExternResult::Sent(ref i) if i.end == DncEnd::Finished), "{r:?}");
        assert_eq!(c.from_pc, vec!["PRPP  %99", "R PP%99\r\nN10\r\n", "T FD"]);
    }

    #[test]
    fn delete_only_after_stored_backup() {
        let mut c = cnc(&[b"%10\r\nN10\r\n?\r\n0000\r\n"]);
        let mut stored = Vec::new();
        let (r, _) = run(&mut c, ExternJob::Delete("10".into()), &mut stored);
        assert!(matches!(r, ExternResult::Deleted { end: DncEnd::Finished, .. }), "{r:?}");
        assert_eq!(stored, vec![b"%10\r\nN10\r\n?\r\n0000\r\n".to_vec()]);
        assert_eq!(c.from_pc.first().map(String::as_str), Some("PTPP  %10"));
        assert_eq!(c.from_pc.last().map(String::as_str), Some("R CL  %10"));

        // backup refused by the CNC → no R CL
        let mut c = cnc(&[]);
        c.refuse_fetch = true;
        let (r, _) = run(&mut c, ExternJob::Delete("10".into()), &mut Vec::new());
        assert!(matches!(r, ExternResult::NotDeleted { .. }), "{r:?}");
        assert!(c.from_pc.iter().all(|m| !m.starts_with("R CL")));
    }

    #[test]
    fn names_are_checked() {
        assert!(check_name("10", true).is_ok());
        assert!(check_name("TT", false).is_ok());
        assert!(check_name("TT", true).is_err());
        assert!(check_name("MPG", false).unwrap_err().contains("Maschinenparameter"));
        assert!(check_name("1 0", false).is_err());
        assert_eq!(ident("%10"), b"  %10");
    }
}
