//! Page "DNC extern": the operator switches the control to DNC extern, DeckelLink then
//! starts single jobs (directory, fetch, send, delete). Every job is started by a click and
//! confirmed immediately before it runs; sending and deleting need an extra confirmation,
//! deleting a typed program number and an automatic backup (fetched before `R CL`).

use std::path::{Path, PathBuf};

use deckellink_core::appdata::{d11_label, AppPaths};
use deckellink_core::clock::{Clock, SystemClock};
use deckellink_core::error::UserFacingError;
use deckellink_core::transfer::dnc::{DncEnd, DncOutput};
use deckellink_core::transfer::dnc_extern::{check_name, directory_names, run_extern, ExternJob, ExternResult};
use deckellink_core::transfer::lsv2::LinkError;
use deckellink_core::transport::describe;

use crate::app::DeckelApp;
use crate::logic::Purpose;
use crate::worker::{Outcome, TaskKind};

/// State of the page.
#[derive(Debug, Clone, Default)]
pub struct ExternState {
    /// Program name typed by the operator (`10`, `TT`).
    pub name: String,
    /// Names found in the last directory.
    pub names: Vec<String>,
    /// Directory text as received.
    pub directory: String,
    /// Job waiting for the confirmation.
    pub pending: Option<ExternJob>,
    /// Typed program number for a delete.
    pub typed: String,
    pub status: Option<(bool, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExternAction {
    SetName(String),
    /// Prepare a job; it runs only after [`ExternAction::Confirm`].
    Prepare(ExternKind),
    Confirm,
    Discard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternKind {
    Directory,
    Structure,
    Fetch,
    /// The program loaded on the page "Senden PC → CNC".
    Send,
    Delete,
}

/// Result of a job as handed from the worker to the UI.
#[derive(Debug)]
pub struct ExternOutcome {
    pub job: String,
    pub result: Result<ExternResult, UserFacingError>,
    /// File the fetched data was stored in.
    pub stored: Option<Result<PathBuf, String>>,
    pub steps: Vec<String>,
}

fn store_new(dir: &Path, stem: &str, data: &[u8]) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let path = deckellink_core::storage::unique_path(dir, stem, ".nc").map_err(|e| e.to_string())?;
    deckellink_core::storage::write_new_file(&path, data).map_err(|e| e.to_string())?;
    Ok(path)
}

fn stem_for(name: &str, prefix: &str) -> String {
    let stamp = SystemClock::default().now().format("%Y%m%d_%H%M%S");
    format!("{prefix}{}_{stamp}", d11_label(name))
}

impl DeckelApp {
    pub(crate) fn handle_extern(&mut self, action: ExternAction) {
        match action {
            ExternAction::SetName(name) => self.ext.name = name.trim().trim_start_matches('%').to_string(),
            ExternAction::Discard => {
                self.ext.pending = None;
                self.ext.typed.clear();
            }
            ExternAction::Prepare(kind) => self.extern_prepare(kind),
            ExternAction::Confirm => self.extern_confirm(),
        }
    }

    fn extern_prepare(&mut self, kind: ExternKind) {
        self.ext.typed.clear();
        let name = self.ext.name.clone();
        let job = match kind {
            ExternKind::Directory => Ok(ExternJob::Directory),
            ExternKind::Structure => check_name(&name, false).map(|()| ExternJob::Structure(name)),
            ExternKind::Fetch => check_name(&name, false).map(|()| ExternJob::Fetch(name)),
            ExternKind::Delete => check_name(&name, true).map(|()| ExternJob::Delete(name)),
            ExternKind::Send => self.extern_send_job(&name),
        };
        match job {
            Ok(job) => {
                self.ext.pending = Some(job);
                self.ext.status = None;
            }
            Err(err) => self.ext.status = Some((false, err)),
        }
    }

    /// Send job for the loaded program: name from the field (or the file head), heads of the
    /// file adapted on a copy (checksums recomputed).
    fn extern_send_job(&self, name: &str) -> Result<ExternJob, String> {
        let program = self.program.as_ref().ok_or("Erst auf der Seite „Senden PC → CNC“ eine Datei laden.")?;
        let data = program
            .payload
            .as_ref()
            .map(|p| p.data.clone())
            .ok_or("Die geladene Datei ist nicht sendefertig (Prüfung/Aufbereitung).")?;
        let name = if name.is_empty() {
            deckellink_core::nc::d11::program_names(&data).first().cloned().unwrap_or_default()
        } else {
            name.to_string()
        };
        check_name(&name, true)?;
        let (data, _) = deckellink_core::transfer::dnc_transfer::adapt_program_name(&format!("  %{name}"), &data)?;
        Ok(ExternJob::Send { name, data })
    }

    fn extern_confirm(&mut self) {
        let Some(job) = self.ext.pending.clone() else { return };
        if let ExternJob::Delete(name) = &job {
            if self.ext.typed.trim() != name.as_str() {
                self.ext.status = Some((false, format!("Zum Löschen die Programmnummer {name} eintippen.")));
                return;
            }
        }
        let gate = self.receive_gate();
        if !gate.allowed {
            self.ext.status = Some((false, format!("Nicht möglich: {}", gate.reason_text())));
            return;
        }
        if !self.profile.protocol.is_lsv2() {
            self.ext.status = Some((
                false,
                "DNC extern braucht das LSV2-Profil (Gerät 6, 9600 7E1) – unter Einstellungen wählen.".into(),
            ));
            return;
        }
        self.ext.pending = None;
        self.ext.typed.clear();
        let profile = self.profile.clone();
        let mut transport = self.transport(&profile, Purpose::Receive);
        let paths: AppPaths = self.paths.clone();
        self.log.info(format!("DNC extern: {} (bestätigt)", job.label()));
        self.spawn(TaskKind::Extern, move |token, sink| {
            let clock = SystemClock::default();
            let mut steps: Vec<String> = Vec::new();
            let backup_dir = paths.backups.join("dnc_extern");
            let mut store_backup = |o: &DncOutput| {
                let name = o.ident.trim().trim_start_matches('%').to_string();
                store_new(&backup_dir, &stem_for(&name, "vor_Loeschen_"), &o.data).map(|p| p.display().to_string())
            };
            let result = run_extern(
                transport.as_mut(),
                &profile.protocol,
                &job,
                &clock,
                token,
                sink,
                &mut |s: String| steps.push(s),
                &mut store_backup,
            );
            transport.close();
            let stored = match (&job, &result) {
                (ExternJob::Fetch(name), Ok(ExternResult::Data(o))) if o.end == DncEnd::Finished => {
                    Some(store_new(&paths.received, &stem_for(name, ""), &o.data))
                }
                _ => None,
            };
            let result = result.map_err(|err| match err {
                LinkError::Cancelled => UserFacingError::new("Abgebrochen."),
                LinkError::Failed(e) => describe(&e, "DNC extern", &profile.id),
            });
            Outcome::Extern(Box::new(ExternOutcome { job: job.label(), result, stored, steps }))
        });
    }

    pub(crate) fn extern_finished(&mut self, outcome: ExternOutcome) {
        for step in &outcome.steps {
            self.log.info(format!("DNC extern: {step}"));
        }
        let (ok, text) = match &outcome.result {
            Err(err) => (false, format!("{}: {}", outcome.job, err.title)),
            Ok(ExternResult::Data(o)) => match &o.end {
                DncEnd::Finished => {
                    if outcome.job.starts_with("Inhaltsverzeichnis") {
                        self.ext.directory = String::from_utf8_lossy(&o.data).into_owned();
                        self.ext.names = directory_names(&o.data);
                        (true, format!("Inhaltsverzeichnis: {} Einträge erkannt.", self.ext.names.len()))
                    } else if outcome.job.contains("Programmstruktur") {
                        self.ext.directory = String::from_utf8_lossy(&o.data).into_owned();
                        (true, "Programmstruktur empfangen.".into())
                    } else {
                        match &outcome.stored {
                            Some(Ok(path)) => {
                                let is_tt =
                                    deckellink_core::nc::d11::program_names(&o.data).first().is_some_and(|n| n == "TT");
                                if is_tt {
                                    self.offer_received_tools(path);
                                }
                                self.refresh_archive();
                                (true, format!("{} Bytes gespeichert: {}", o.data.len(), path.display()))
                            }
                            Some(Err(err)) => (false, format!("Empfangen, aber nicht gespeichert: {err}")),
                            None => (false, "Nicht gespeichert.".into()),
                        }
                    }
                }
                other => (false, format!("{}: CNC meldet {}", outcome.job, end_text(other))),
            },
            Ok(ExternResult::Sent(i)) => match &i.end {
                DncEnd::Finished => (true, format!("{}: {} Bytes übertragen.", outcome.job, i.bytes_sent)),
                other => (false, format!("{}: CNC meldet {}", outcome.job, end_text(other))),
            },
            Ok(ExternResult::Deleted { backup_file, end, .. }) => match end {
                DncEnd::Finished => (true, format!("{} – Sicherung: {backup_file}", outcome.job)),
                other => (false, format!("Nicht gelöscht, CNC meldet {} (Sicherung: {backup_file})", end_text(other))),
            },
            Ok(ExternResult::NotDeleted { reason, .. }) => (false, reason.clone()),
        };
        if ok {
            self.log.info(format!("DNC extern: {text}"));
        } else {
            self.log.warn(format!("DNC extern: {text}"));
        }
        self.ext.status = Some((ok, text));
    }
}

fn end_text(end: &DncEnd) -> String {
    match end {
        DncEnd::Finished => "fertig".into(),
        DncEnd::Aborted(t) | DncEnd::DeclinedInput(t) => format!("„{}“", t.trim()),
    }
}
