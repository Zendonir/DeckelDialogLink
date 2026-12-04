//! Readiness in the background ("Empfangsbereit"): while nothing else uses the interface,
//! DeckelLink waits on it with the normal (DNC, device 6) profile and reacts to what the
//! operator starts at the CNC:
//! - Auslesen (`RDPP`): received and stored automatically, with a window "Übertragung läuft"
//!   and a message at the end or on an abort.
//! - Einlesen (`TDPP`): declined with `TDPPF` (not ready). DeckelLink never sends without a
//!   confirmation; the window offers to load the program on the send page.
//! - Bytes that are no LSV2 (a parameter output on device 5 with other port settings): after
//!   the line is quiet, DeckelLink waits with the parameter profile and asks the operator to
//!   start the output again.
//!
//! Every other job stops the readiness first (it needs the interface); afterwards it starts
//! again by itself.

use std::time::{Duration, Instant};

use deckellink_core::appdata::ReceiveArchive;
use deckellink_core::clock::SystemClock;
use deckellink_core::error::UserFacingError;
use deckellink_core::transfer::dnc_transfer::DncProgramReceiver;
use deckellink_core::transfer::receiver::process_received;
use deckellink_core::transfer::{Event, ReceiveState};

use crate::app::{DeckelApp, Page, StatusKind};
use crate::logic::Purpose;
use crate::worker::{Outcome, ReceivedItem, RunningTask, TaskKind};

/// Wait after a failed start (port missing or used by another program).
const RETRY_AFTER: Duration = Duration::from_secs(30);
/// Wait for the restarted parameter output (seconds).
const PARAM_RESTART_WAIT_MS: u64 = 180_000;

/// A message window of the readiness.
#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    pub kind: StatusKind,
    pub title: String,
    pub lines: Vec<String>,
    /// Transfer still running: show the live state and an abort key.
    pub running: bool,
    /// Program the CNC asked for (offer to load it on the send page).
    pub requested: Option<String>,
}

/// Result of one readiness run.
#[derive(Debug)]
pub struct StandbyResult {
    /// Programs received (in order of arrival).
    pub items: Vec<ReceivedItem>,
    /// Bytes that were no LSV2.
    pub foreign: usize,
    /// Identification of a declined input request (`%10`).
    pub input: Option<String>,
    /// Port problem (could not open, line error) without data.
    pub error: Option<UserFacingError>,
    pub cancelled: bool,
}

#[derive(Debug, Default)]
pub struct StandbyState {
    pub task: Option<RunningTask>,
    /// The CNC is transmitting (other jobs are locked meanwhile).
    pub transfer: bool,
    pub bytes: usize,
    pub retry_at: Option<Instant>,
    /// Problem reported once until the readiness works again.
    pub problem: Option<String>,
    pub notice: Option<Notice>,
    /// The running parameter read was started by the readiness (messages at start and end).
    pub auto_param: bool,
    pub param_started: bool,
}

impl StandbyState {
    pub fn active(&self) -> bool {
        self.task.is_some()
    }
}

/// Program name of an identification (`  %10` → `10`, `%%1` → `%1`).
pub fn requested_name(ident: &str) -> String {
    let ident = ident.trim();
    ident.strip_prefix('%').unwrap_or(ident).to_string()
}

impl DeckelApp {
    /// Whether the readiness may run now.
    fn standby_allowed(&self) -> bool {
        self.config.auto_receive
            && !self.simulation()
            && !self.target().is_empty()
            && self.profile.protocol.is_lsv2()
            && self.task.is_none()
            && self.extra.draft.is_none()
    }

    /// Start, stop or poll the readiness; called once per frame.
    pub(crate) fn standby_update(&mut self) {
        self.poll_standby();
        if self.standby.task.is_none() {
            if self.standby_allowed() && self.standby.retry_at.is_none_or(|t| Instant::now() >= t) {
                self.start_standby();
            }
        } else if !self.config.auto_receive || self.simulation() {
            self.stop_standby();
        }
    }

    fn start_standby(&mut self) {
        let profile = self.profile.clone();
        let mut transport = self.transport(&profile, Purpose::Receive);
        let archive = ReceiveArchive::new(self.paths.clone());
        self.standby.transfer = false;
        self.standby.bytes = 0;
        let job = move |token: &deckellink_core::clock::CancelToken,
                        sink: &mut dyn deckellink_core::transfer::EventSink| {
            let clock = SystemClock::default();
            let mut receiver = DncProgramReceiver::new(transport.as_mut(), &profile, &clock, token, sink).standby();
            let results = receiver.receive_all();
            let (foreign, input) = (receiver.foreign_bytes, receiver.declined_input.clone());
            drop(receiver);
            let cancelled = results.iter().all(|r| r.state == ReceiveState::Cancelled && r.raw.is_empty());
            let error = results.iter().find(|r| r.raw.is_empty()).and_then(|r| r.error.clone());
            let items = results
                .into_iter()
                .filter(|r| !r.raw.is_empty() || (r.state == ReceiveState::Failed && r.first_byte_at.is_some()))
                .map(|result| -> ReceivedItem {
                    if result.raw.is_empty() {
                        return (result, None, Ok(None));
                    }
                    let program = process_received(&result, &profile);
                    let stored = archive.store(&result, &program, &profile).map_err(|e| e.to_string());
                    (result, Some(program), stored)
                })
                .collect();
            Outcome::Standby(Box::new(StandbyResult { items, foreign, input, error, cancelled }))
        };
        match RunningTask::spawn(TaskKind::Standby, &self.ctx, job) {
            Ok(task) => self.standby.task = Some(task),
            Err(message) => {
                self.log.error(message);
                self.standby.retry_at = Some(Instant::now() + RETRY_AFTER);
            }
        }
    }

    /// Stop the readiness (another job needs the interface); waits until the port is free.
    pub(crate) fn stop_standby(&mut self) {
        let Some(mut task) = self.standby.task.take() else { return };
        task.cancel();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let (_, done) = task.poll();
            if done.is_some() || Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        self.standby.transfer = false;
    }

    /// Abort a transfer the readiness is receiving.
    pub(crate) fn cancel_standby_transfer(&mut self) {
        if let Some(task) = self.standby.task.as_ref().filter(|_| self.standby.transfer) {
            task.cancel();
            self.log.warn("Automatischer Empfang durch Benutzer abgebrochen");
        }
    }

    fn poll_standby(&mut self) {
        let Some(task) = self.standby.task.as_mut() else { return };
        let (events, done) = task.poll();
        for event in events {
            self.standby_event(event);
        }
        match done {
            None => {}
            Some(Ok(Outcome::Standby(result))) => {
                self.standby.task = None;
                self.standby_finished(*result);
            }
            Some(Ok(_)) => self.standby.task = None,
            Some(Err(message)) => {
                self.standby.task = None;
                self.standby.transfer = false;
                self.log.error(message);
                self.standby.retry_at = Some(Instant::now() + RETRY_AFTER);
            }
        }
    }

    fn standby_event(&mut self, event: Event) {
        match event {
            Event::ReceiveState(ReceiveState::Receiving) => {
                if !self.standby.transfer {
                    self.standby.transfer = true;
                    self.standby.bytes = 0;
                    self.log.info("Automatischer Empfang: die CNC gibt aus");
                    self.set_status(StatusKind::Active, "Empfang von der CNC läuft …");
                    self.standby.notice = Some(Notice {
                        kind: StatusKind::Active,
                        title: "Empfang gestartet".into(),
                        lines: vec![
                            "Die CNC gibt Daten aus (DNC lokal, Auslesen).".into(),
                            "Übertragung läuft – DeckelLink speichert alles automatisch.".into(),
                        ],
                        running: true,
                        requested: None,
                    });
                }
            }
            Event::ReceiveProgress(progress) => {
                self.standby.bytes = progress.bytes_received;
                self.receive_progress = Some(progress);
            }
            Event::Traffic(traffic) => {
                self.traffic.push_back(traffic);
                let limit = usize::try_from(self.config.terminal_history_lines).unwrap_or(2000).max(100);
                while self.traffic.len() > limit {
                    self.traffic.pop_front();
                }
            }
            Event::Note(text) => {
                // "bereit …" once per start would fill the log: only the exchange is logged
                if !text.starts_with("bereit") {
                    self.log.info(format!("Automatischer Empfang: {text}"));
                }
            }
            Event::Modem(status) => self.modem = Some(status),
            _ => {}
        }
    }

    pub(crate) fn standby_finished(&mut self, result: StandbyResult) {
        let was_transfer = std::mem::take(&mut self.standby.transfer);
        if !result.items.is_empty() {
            self.standby.problem = None;
            self.standby.retry_at = None;
            let mut lines = Vec::new();
            let mut ok = true;
            for (received, program, stored) in result.items {
                let name = match &stored {
                    Ok(Some(s)) => s.nc_path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                    _ => String::new(),
                };
                let complete = matches!(&stored, Ok(Some(s)) if s.complete);
                ok &= complete;
                lines.push(if name.is_empty() {
                    format!("✗ {} ({})", received.state.label(), received.end_reason.label())
                } else if complete {
                    format!("✓ {name}")
                } else {
                    format!("⚠ {name} – unvollständig")
                });
                self.receive_finished(&received, program, stored, true);
            }
            let count = lines.len();
            lines.insert(0, format!("{count} Datei(en) empfangen und gespeichert (Ordner „empfangen“)."));
            self.standby.notice = Some(Notice {
                kind: if ok { StatusKind::Ready } else { StatusKind::Warning },
                title: if ok { "Empfang abgeschlossen".into() } else { "Empfang mit Problemen".into() },
                lines,
                running: false,
                requested: None,
            });
            return;
        }
        if let Some(ident) = result.input {
            let name = requested_name(&ident);
            self.log.info(format!("Automatischer Empfang: CNC wollte %{name} einlesen – nichts bestätigt, abgelehnt"));
            self.standby.notice = Some(Notice {
                kind: StatusKind::Warning,
                title: format!("CNC fordert %{name} an"),
                lines: vec![
                    format!("An der CNC wurde Einlesen für %{name} gestartet."),
                    "DeckelLink sendet nie ohne Bestätigung und hat deshalb „nicht bereit“ geantwortet.".into(),
                    "So geht es: Datei laden, auf der Seite „Senden PC → CNC“ senden und bestätigen, danach an der \
                     CNC das Einlesen erneut starten."
                        .into(),
                ],
                running: false,
                requested: Some(name),
            });
            return;
        }
        if result.foreign > 0 {
            self.standby_foreign(result.foreign);
            return;
        }
        if was_transfer {
            let mut lines = vec!["Die Übertragung wurde beendet, bevor Daten vollständig ankamen.".to_string()];
            if let Some(err) = &result.error {
                lines.push(err.title.clone());
            }
            self.standby.notice = Some(Notice {
                kind: StatusKind::Error,
                title: "Empfang abgebrochen".into(),
                lines,
                running: false,
                requested: None,
            });
            return;
        }
        if result.cancelled {
            return;
        }
        if let Some(err) = result.error {
            // port missing or used by another program: try again later, report once
            if self.standby.problem.as_deref() != Some(err.title.as_str()) {
                self.log.warn(format!("Empfangsbereitschaft nicht möglich: {}", err.title));
                self.standby.problem = Some(err.title);
            }
            self.standby.retry_at = Some(Instant::now() + RETRY_AFTER);
        }
    }

    /// Data that is no LSV2 arrived: most likely the machine parameter output on device 5.
    fn standby_foreign(&mut self, bytes: usize) {
        let param = self.param_profile();
        if param.id == self.profile.id || param.protocol.is_lsv2() {
            self.log.warn(format!("Automatischer Empfang: {bytes} Bytes, die nicht zum DNC-Protokoll passen"));
            self.standby.notice = Some(Notice {
                kind: StatusKind::Warning,
                title: "Unbekannte Daten empfangen".into(),
                lines: vec![
                    format!("{bytes} Bytes kamen an, die nicht zum DNC-Protokoll passen."),
                    "Gerät und Schnittstelleneinstellungen an der CNC prüfen (DNC: Gerät 6, 9600 7E1).".into(),
                ],
                running: false,
                requested: None,
            });
            return;
        }
        self.log.info(format!(
            "Automatischer Empfang: {bytes} Bytes mit anderen Einstellungen erkannt – Parameterausgabe vermutet, \
             warte mit Profil {}",
            param.id
        ));
        self.standby.auto_param = true;
        self.standby.param_started = false;
        self.start_parameter_read_waiting(PARAM_RESTART_WAIT_MS);
        if self.task.as_ref().is_some_and(|t| t.kind == TaskKind::ParamRead) {
            self.standby.notice = Some(Notice {
                kind: StatusKind::Warning,
                title: "Parameterausgabe erkannt".into(),
                lines: vec![
                    "Die CNC gibt Daten mit anderen Schnittstelleneinstellungen aus – vermutlich die \
                     Maschinenparameter (Gerät 5)."
                        .into(),
                    "Dieser erste Durchgang war nicht lesbar, weil DeckelLink auf DNC (Gerät 6) eingestellt war."
                        .into(),
                    format!(
                        "DeckelLink ist jetzt für Parameter bereit ({}). Bitte die Ausgabe an der CNC erneut starten \
                         (Wartezeit 3 Minuten).",
                        param.display_name
                    ),
                ],
                running: false,
                requested: None,
            });
        } else {
            self.standby.auto_param = false;
        }
    }

    /// Parameter read events of an automatically started read.
    pub(crate) fn standby_param_event(&mut self, state: ReceiveState) {
        if self.standby.auto_param && state == ReceiveState::Receiving && !self.standby.param_started {
            self.standby.param_started = true;
            self.standby.notice = Some(Notice {
                kind: StatusKind::Active,
                title: "Parameterempfang gestartet".into(),
                lines: vec!["Die CNC gibt die Maschinenparameter aus.".into(), "Übertragung läuft …".into()],
                running: true,
                requested: None,
            });
        }
    }

    /// End of an automatically started parameter read.
    pub(crate) fn standby_param_finished(&mut self) {
        if !std::mem::take(&mut self.standby.auto_param) {
            return;
        }
        let started = std::mem::take(&mut self.standby.param_started);
        let (kind, text) = self.param.status.clone().unwrap_or((StatusKind::Error, "Keine Parameter empfangen".into()));
        let mut lines = vec![text];
        if let Some(backup) = &self.param.backup {
            let check = deckellink_core::parameters::fileformat::check_checksums(&backup.data);
            if check.checked > 0 {
                lines.push(format!("Prüfsummen: {}", check.summary()));
            }
        }
        if let Some(err) = &self.param.error {
            lines.push(err.title.clone());
        }
        let ok = kind == StatusKind::Ready;
        self.standby.notice = Some(Notice {
            kind,
            title: if ok {
                "Parameterempfang abgeschlossen".into()
            } else if started {
                "Parameterempfang abgebrochen".into()
            } else {
                "Keine Parameter empfangen".into()
            },
            lines,
            running: false,
            requested: None,
        });
    }

    /// Load the newest stored version of `name` on the send page (nothing is sent).
    pub(crate) fn standby_load_requested(&mut self, name: &str) {
        let dirs = deckellink_core::history::version_dirs(
            &[self.ext.pc_dir.clone().unwrap_or_else(|| self.paths.received.clone()), self.paths.received.clone()],
            &self.paths.backups,
        );
        match deckellink_core::history::find_versions(&dirs, name).first() {
            Some(version) => {
                let path = version.path.clone();
                self.load_file(&path);
                self.page = Page::Transfer;
                self.standby.notice = None;
            }
            None => {
                self.page = Page::Transfer;
                self.standby.notice = Some(Notice {
                    kind: StatusKind::Warning,
                    title: format!("%{name} nicht gefunden"),
                    lines: vec![format!(
                        "Keine gespeicherte Fassung von %{name} gefunden. Bitte die Datei auf der Seite „Senden PC → \
                         CNC“ selbst laden."
                    )],
                    running: false,
                    requested: None,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str) -> (DeckelApp, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!("deckellink-standby-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut app =
            DeckelApp::new(egui::Context::default(), deckellink_core::appdata::AppPaths::from_root(&root, None));
        app.test_machine = Some("send_ok".into());
        if let Some(p) = app.store.get("dialog11_lsv2_7e1").cloned() {
            app.profile = p;
        }
        app.config.parameter_profile_id = "dialog11_7n1_rtscts".into();
        (app, root)
    }

    fn empty() -> StandbyResult {
        StandbyResult { items: Vec::new(), foreign: 0, input: None, error: None, cancelled: false }
    }

    #[test]
    fn input_request_offers_loading_never_sends() {
        let (mut app, root) = app("input");
        app.standby_finished(StandbyResult { input: Some("  %10".into()), ..empty() });
        let notice = app.standby.notice.clone().unwrap();
        assert_eq!(notice.requested.as_deref(), Some("10"));
        assert!(notice.title.contains("%10"));
        assert!(app.task.is_none(), "nothing is started");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn foreign_data_waits_for_the_parameters_and_reports_the_end() {
        let (mut app, root) = app("foreign");
        app.standby_finished(StandbyResult { foreign: 500, ..empty() });
        assert!(app.task.as_ref().is_some_and(|t| t.kind == TaskKind::ParamRead));
        assert_eq!(app.standby.notice.as_ref().map(|n| n.title.as_str()), Some("Parameterausgabe erkannt"));
        let start = Instant::now();
        while app.busy() {
            assert!(start.elapsed() < Duration::from_secs(60));
            std::thread::sleep(Duration::from_millis(20));
            app.update();
        }
        let notice = app.standby.notice.clone().unwrap();
        assert!(notice.title.starts_with("Parameterempfang") || notice.title.starts_with("Keine"), "{notice:?}");
        assert!(!notice.running);
        assert!(!app.standby.auto_param);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn cancelled_standby_shows_nothing_and_port_problems_retry_later() {
        let (mut app, root) = app("quiet");
        app.standby_finished(StandbyResult { cancelled: true, ..empty() });
        assert!(app.standby.notice.is_none());
        let error = UserFacingError::new("COM1 belegt");
        app.standby_finished(StandbyResult { error: Some(error), ..empty() });
        assert!(app.standby.notice.is_none());
        assert!(app.standby.retry_at.is_some());
        assert_eq!(app.standby.problem.as_deref(), Some("COM1 belegt"));
        // test CNC: the readiness never runs
        app.update();
        assert!(!app.standby.active());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn requested_names() {
        assert_eq!(requested_name("  %10"), "10");
        assert_eq!(requested_name("%%1"), "%1");
        assert_eq!(requested_name("%TT"), "TT");
    }
}
