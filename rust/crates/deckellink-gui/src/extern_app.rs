//! "CNC-Dateien" (DNC extern) – the main page: a file manager with the program memory of the
//! control on the left and a folder of the PC on the right. The operator works with names and
//! buttons; DeckelLink turns every action into the jobs of Steuerungshandbuch 3 (directory,
//! fetch, send, delete) and shows the protocol only on request.
//!
//! Reading (directory, fetch) starts with the click. Everything that changes the control
//! (send, copy, rename, delete, tool table) opens a confirmation first; deleting and
//! renaming need the typed program number, and the jobs store a backup before anything is
//! deleted (see [`deckellink_core::transfer::dnc_extern`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use deckellink_core::appdata::{d11_label, AppPaths};
use deckellink_core::clock::{Clock, SystemClock};
use deckellink_core::error::UserFacingError;
use deckellink_core::history::{diff_lines, find_versions, version_dirs, Version};
use deckellink_core::transfer::dnc::{DncEnd, DncOutput};
use deckellink_core::transfer::dnc_extern::{
    check_name, directory_names, run_extern, same_content, typed_program, ExternJob, ExternOptions, ExternReport,
    TOOL_TABLE,
};
use deckellink_core::transfer::lsv2::LinkError;
use deckellink_core::transport::describe;

use crate::app::DeckelApp;
use crate::logic::{LoadedProgram, Purpose};
use crate::worker::{Outcome, TaskKind};

/// A file in the PC folder.
#[derive(Debug, Clone, PartialEq)]
pub struct PcFile {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    pub modified: String,
    /// Program name from the DIALOG 11 head (`10`, `TT`), if any.
    pub program: Option<String>,
    /// Comment in the program head (`Bohrplatte`), empty if none.
    pub comment: String,
}

/// Confirmation of a job that changes the control.
#[derive(Debug, Clone, PartialEq)]
pub enum ExternDialog {
    /// Send a PC file as program `to`.
    Send {
        path: PathBuf,
        to: String,
    },
    Copy {
        from: String,
        to: String,
    },
    Rename {
        from: String,
        to: String,
        typed: String,
    },
    Delete {
        name: String,
        typed: String,
    },
    /// Write DeckelLink's tool table into `%TT` (typed `TT`).
    WriteTools {
        data: Vec<u8>,
        typed: String,
    },
    /// Send several PC files (file, program number), each read back.
    SendMany {
        items: Vec<(PathBuf, String)>,
    },
}

/// How a program compares between the control and the PC folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompareState {
    Same,
    Different,
    OnlyCnc,
    OnlyPc,
}

impl CompareState {
    pub fn label(self) -> &'static str {
        match self {
            CompareState::Same => "gleich",
            CompareState::Different => "abweichend",
            CompareState::OnlyCnc => "nur Steuerung",
            CompareState::OnlyPc => "nur PC",
        }
    }
}

/// Versions of one program and the differences between two of them.
#[derive(Debug, Clone, PartialEq)]
pub struct HistoryView {
    pub name: String,
    pub versions: Vec<Version>,
    /// Indexes into `versions` (0 = newest).
    pub old: usize,
    pub new: usize,
    pub diff: Vec<String>,
}

/// Compare the programs of the control (`cnc`: name, data) with the files of the PC folder.
pub fn compare_with_pc(cnc: &[(String, Vec<u8>)], pc: &[PcFile]) -> BTreeMap<String, CompareState> {
    let mut out = BTreeMap::new();
    for (name, data) in cnc {
        let copies: Vec<Vec<u8>> = pc
            .iter()
            .filter(|f| f.program.as_deref() == Some(name.as_str()))
            .filter_map(|f| std::fs::read(&f.path).ok())
            .collect();
        let state = if copies.is_empty() {
            CompareState::OnlyCnc
        } else if copies.iter().any(|c| same_content(c, data)) {
            CompareState::Same
        } else {
            CompareState::Different
        };
        out.insert(name.clone(), state);
    }
    for name in pc.iter().filter_map(|f| f.program.clone()) {
        out.entry(name).or_insert(CompareState::OnlyPc);
    }
    out
}

/// Why a job runs (what to do with its result).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobPurpose {
    Files,
    /// Read `%TT` for the comparison on the tools page.
    ToolsRead,
    /// Fetch everything and compare with the PC folder.
    Compare,
}

/// State of the page.
#[derive(Debug, Clone, Default)]
pub struct ExternState {
    /// Programs in the control (last directory).
    pub cnc: Vec<String>,
    pub cnc_loaded: bool,
    pub selected_cnc: Option<String>,
    /// PC folder (default: received files).
    pub pc_dir: Option<PathBuf>,
    pub pc_files: Vec<PcFile>,
    pub selected_pc: Option<PathBuf>,
    /// Viewer: title and text of the last fetched/selected file.
    pub preview: Option<(String, String)>,
    /// Directory text as received (shown on request).
    pub raw_directory: String,
    /// Steps of the last job (shown on request).
    pub steps: Vec<String>,
    pub dialog: Option<ExternDialog>,
    pub status: Option<(bool, String)>,
    /// `%TT` of the control and comparison rows (tools page).
    pub tools: Option<(Vec<u8>, Vec<deckellink_core::toolsync::SyncRow>)>,
    /// Unverified settings: spelling of the identification (found by reading or chosen by the
    /// operator) and pause before every request.
    pub options: ExternOptions,
    /// Last comparison control ↔ PC folder (program name → state).
    pub compare: BTreeMap<String, CompareState>,
    /// PC files marked for sending together.
    pub marked: Vec<PathBuf>,
    /// Version history shown below the lists.
    pub history: Option<HistoryView>,
    /// Head information of the programs in the control (comment, date) from the directory.
    pub cnc_info: BTreeMap<String, deckellink_core::nc::d11::HeadInfo>,
    /// Network folder (right side, second tab).
    pub net: crate::net_app::NetView,
    /// Progress of the running job: sending (bytes, lines) or fetching (bytes received, s).
    pub sent: Option<deckellink_core::transfer::TransferProgress>,
    pub received: Option<(usize, f64)>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExternAction {
    /// Read the directory of the control.
    Refresh,
    /// Network folder tab.
    Net(crate::net_app::NetAction),
    SelectCnc(String),
    SelectPc(PathBuf),
    /// Fetch a program into the PC folder and show it.
    Fetch(String),
    /// Open the confirmation for sending a PC file.
    AskSend(PathBuf),
    AskCopy(String),
    AskRename(String),
    AskDelete(String),
    /// Load a PC file on the page "Senden PC → CNC" (DNC lokal, drip feed, simulator).
    OpenOnSendPage(PathBuf),
    SetPcDir(PathBuf),
    RefreshPc,
    Confirm,
    Discard,
    /// Tools page: read `%TT` and compare.
    ToolsRead,
    /// Tools page: take the values of the control into DeckelLink.
    ToolsTakeOver,
    /// Tools page: open the confirmation for writing `%TT`.
    ToolsAskWrite,
    /// End an output/input the control is stuck in (`T BD`), changes nothing.
    Release,
    /// Show the structure of a program (`PTPD`).
    Structure(String),
    /// Fetch every program and `%TT` into a new backup folder.
    BackupAll,
    /// Fetch everything (as a backup) and compare with the PC folder.
    Compare,
    /// Mark/unmark a PC file for sending together.
    ToggleMark(PathBuf),
    /// Open the confirmation for sending the marked files.
    AskSendMany,
    /// Show the stored versions of a program.
    History(String),
    /// Compare two versions (indexes, 0 = newest).
    HistoryPick {
        old: usize,
        new: usize,
    },
    CloseHistory,
}

/// Result of a job as handed from the worker to the UI.
#[derive(Debug)]
pub struct ExternOutcome {
    pub job: ExternJob,
    pub purpose: JobPurpose,
    pub result: Result<ExternReport, UserFacingError>,
    /// File a fetched program was stored in.
    pub stored: Option<Result<PathBuf, String>>,
    /// Directory read after a job that changed the control.
    pub directory: Option<DncOutput>,
    pub steps: Vec<String>,
    /// Directory/structure: raw data and steps stored for the analysis of the format.
    pub dump: Option<Result<PathBuf, String>>,
    /// Settings after the job (spelling found).
    pub options: ExternOptions,
}

/// Store everything a directory or structure job brought (raw bytes, readable text, hex,
/// protocol steps) under `raw/`, also after a failure: the format of the directory of the
/// DIALOG 11 is not known yet.
fn store_dump(
    paths: &AppPaths,
    job: &ExternJob,
    result: &Result<ExternReport, LinkError>,
    steps: &[String],
    clock: &SystemClock,
) -> Result<PathBuf, String> {
    let stamp = clock.now().format("%Y%m%d_%H%M%S");
    let stem = match job {
        ExternJob::Structure(n) => format!("Programmstruktur_{n}_{stamp}"),
        _ => format!("Inhaltsverzeichnis_{stamp}"),
    };
    let data = match result {
        Ok(report) => report.data.as_ref().map(|o| o.data.clone()).unwrap_or_default(),
        Err(_) => Vec::new(),
    };
    let outcome = match result {
        Ok(report) => format!("{} ({})", report.text, if report.ok { "ok" } else { "Fehler" }),
        Err(LinkError::Cancelled) => "abgebrochen".into(),
        Err(LinkError::Failed(e)) => format!("Fehler: {}", e.message),
    };
    let end = match result {
        Ok(ExternReport { data: Some(o), .. }) => format!("{:?}", o.end),
        _ => "-".into(),
    };
    let mut text = vec![
        format!("DeckelLink {} – DNC extern: {}", env!("CARGO_PKG_VERSION"), job.label()),
        format!("Zeit: {stamp}"),
        format!("Ergebnis: {outcome}"),
        format!("Ende: {end}"),
        format!("Daten: {} Bytes", data.len()),
        String::new(),
        "Schritte:".into(),
    ];
    text.extend(steps.iter().map(|s| format!("  {s}")));
    text.push(String::new());
    text.push("Daten lesbar:".into());
    text.push(readable(&data));
    text.push(String::new());
    text.push("Daten hex:".into());
    text.push(deckellink_core::diagnostics::hex_dump(&data));
    std::fs::create_dir_all(&paths.raw).map_err(|e| e.to_string())?;
    let raw = deckellink_core::storage::unique_path(&paths.raw, &stem, ".raw").map_err(|e| e.to_string())?;
    deckellink_core::storage::write_new_file(&raw, &data).map_err(|e| e.to_string())?;
    let txt = raw.with_extension("txt");
    deckellink_core::storage::write_new_file(&txt, text.join("\n").as_bytes()).map_err(|e| e.to_string())?;
    Ok(txt)
}

fn store_new(dir: &Path, stem: &str, data: &[u8]) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let path = deckellink_core::storage::unique_path(dir, stem, ".nc").map_err(|e| e.to_string())?;
    deckellink_core::storage::write_new_file(&path, data).map_err(|e| e.to_string())?;
    Ok(path)
}

/// Short label of a version: date and folder/file.
pub fn version_label(v: &Version) -> String {
    let when = chrono::DateTime::<chrono::Local>::from(v.modified).format("%d.%m.%Y %H:%M:%S");
    let folder =
        v.path.parent().and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let file = v.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    format!("{when}  {folder}/{file}")
}

fn history_diff(versions: &[Version], old: usize, new: usize) -> Vec<String> {
    let (Some(a), Some(b)) = (versions.get(old), versions.get(new)) else { return Vec::new() };
    match (std::fs::read(&a.path), std::fs::read(&b.path)) {
        (Ok(x), Ok(y)) => diff_lines(&x, &y, &version_label(a), &version_label(b)),
        _ => vec!["Datei nicht lesbar.".into()],
    }
}

/// Readable text of NC data for the viewer (control characters shown as `<04>`).
pub fn readable(data: &[u8]) -> String {
    let mut out = String::new();
    for b in data {
        match *b {
            b'\r' => {}
            b'\n' => out.push('\n'),
            b'\t' => out.push('\t'),
            b if !(0x20..0x7f).contains(&b) => out.push_str(&format!("<{b:02X}>")),
            b => out.push(char::from(b)),
        }
    }
    out
}

/// Program number suggested for a PC file: the head of the file, else digits of the name.
pub fn suggested_number(path: &Path, data: &[u8]) -> String {
    if let Some(name) = deckellink_core::nc::d11::program_names(data).first() {
        if name.bytes().all(|b| b.is_ascii_digit()) {
            return name.clone();
        }
    }
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    stem.split(|c: char| !c.is_ascii_digit()).find(|s| !s.is_empty()).unwrap_or_default().to_string()
}

pub fn list_pc(dir: &Path) -> Vec<PcFile> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut files: Vec<PcFile> = entries
        .filter_map(Result::ok)
        .filter(|e| e.path().is_file())
        .filter(|e| {
            let ext = e.path().extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
            matches!(ext.as_str(), "nc" | "d11" | "txt" | "tap" | "")
        })
        .map(|e| {
            let path = e.path();
            let meta = e.metadata().ok();
            let head = std::fs::File::open(&path).ok().and_then(|f| {
                use std::io::Read;
                let mut buf = Vec::new();
                f.take(512).read_to_end(&mut buf).ok().map(|_| buf)
            });
            PcFile {
                name: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                size: meta.as_ref().map_or(0, std::fs::Metadata::len),
                modified: meta
                    .and_then(|m| m.modified().ok())
                    .map(|t| chrono::DateTime::<chrono::Local>::from(t).format("%d.%m.%Y %H:%M").to_string())
                    .unwrap_or_default(),
                program: head.as_ref().and_then(|h| deckellink_core::nc::d11::program_names(h).first().cloned()),
                comment: head
                    .as_ref()
                    .and_then(|h| deckellink_core::nc::d11::head_infos(h).into_iter().next())
                    .map(|i| i.comment)
                    .unwrap_or_default(),
                path,
            }
        })
        .collect();
    files.sort_by_key(|f| f.name.to_lowercase());
    files
}

impl DeckelApp {
    pub fn pc_dir(&self) -> PathBuf {
        self.ext.pc_dir.clone().unwrap_or_else(|| self.paths.received.clone())
    }

    pub(crate) fn handle_extern(&mut self, action: ExternAction) {
        match action {
            ExternAction::Refresh => self.extern_run(ExternJob::Directory, JobPurpose::Files),
            ExternAction::Release => self.extern_run(ExternJob::Release, JobPurpose::Files),
            ExternAction::BackupAll => self.extern_run(ExternJob::BackupAll, JobPurpose::Files),
            ExternAction::Compare => self.extern_run(ExternJob::BackupAll, JobPurpose::Compare),
            ExternAction::ToggleMark(path) => {
                if let Some(at) = self.ext.marked.iter().position(|p| *p == path) {
                    self.ext.marked.remove(at);
                } else {
                    self.ext.marked.push(path);
                }
            }
            ExternAction::AskSendMany => {
                let items: Vec<(PathBuf, String)> = self
                    .ext
                    .marked
                    .iter()
                    .map(|p| {
                        let data = std::fs::read(p).unwrap_or_default();
                        (p.clone(), suggested_number(p, &data))
                    })
                    .collect();
                if items.is_empty() {
                    self.ext.status = Some((false, "Zuerst Dateien rechts ankreuzen.".into()));
                } else {
                    self.ext.dialog = Some(ExternDialog::SendMany { items });
                }
            }
            ExternAction::History(name) => self.open_history(&name),
            ExternAction::HistoryPick { old, new } => {
                if let Some(h) = self.ext.history.as_mut() {
                    h.old = old.min(h.versions.len().saturating_sub(1));
                    h.new = new.min(h.versions.len().saturating_sub(1));
                    h.diff = history_diff(&h.versions, h.old, h.new);
                }
            }
            ExternAction::CloseHistory => self.ext.history = None,
            ExternAction::Net(action) => self.handle_net(action),
            ExternAction::Structure(name) => match check_name(&name, false) {
                Ok(()) => self.extern_run(ExternJob::Structure(name), JobPurpose::Files),
                Err(err) => self.ext.status = Some((false, err)),
            },
            ExternAction::SelectCnc(name) => self.ext.selected_cnc = Some(name),
            ExternAction::SelectPc(path) => {
                self.ext.preview = std::fs::read(&path).ok().map(|d| {
                    (path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), readable(&d))
                });
                self.ext.selected_pc = Some(path);
            }
            ExternAction::Fetch(name) => match check_name(&name, false) {
                Ok(()) => self.extern_run(ExternJob::Fetch(name), JobPurpose::Files),
                Err(err) => self.ext.status = Some((false, err)),
            },
            ExternAction::AskSend(path) => {
                let data = std::fs::read(&path).unwrap_or_default();
                let to = suggested_number(&path, &data);
                self.ext.dialog = Some(ExternDialog::Send { path, to });
            }
            ExternAction::AskCopy(from) => self.ext.dialog = Some(ExternDialog::Copy { from, to: String::new() }),
            ExternAction::AskRename(from) => {
                self.ext.dialog = Some(ExternDialog::Rename { from, to: String::new(), typed: String::new() });
            }
            ExternAction::AskDelete(name) => match check_name(&name, true) {
                Ok(()) => self.ext.dialog = Some(ExternDialog::Delete { name, typed: String::new() }),
                Err(err) => self.ext.status = Some((false, err)),
            },
            ExternAction::OpenOnSendPage(path) => {
                self.load_file(&path);
                self.page = crate::app::Page::Transfer;
            }
            ExternAction::SetPcDir(dir) => {
                self.ext.pc_dir = Some(dir);
                self.ext.compare.clear();
                self.ext.marked.clear();
                self.refresh_pc();
            }
            ExternAction::RefreshPc => self.refresh_pc(),
            ExternAction::Confirm => self.extern_confirm(),
            ExternAction::Discard => self.ext.dialog = None,
            ExternAction::ToolsRead => self.extern_run(ExternJob::Fetch(TOOL_TABLE.into()), JobPurpose::ToolsRead),
            ExternAction::ToolsTakeOver => self.tools_take_over(),
            ExternAction::ToolsAskWrite => self.tools_ask_write(),
        }
    }

    pub fn refresh_pc(&mut self) {
        self.ext.pc_files = list_pc(&self.pc_dir());
    }

    /// Job of a confirmed dialog, or a German reason why it cannot run.
    fn dialog_job(&mut self, dialog: &ExternDialog) -> Result<ExternJob, String> {
        match dialog {
            ExternDialog::Send { path, to } => {
                let to = &typed_program(to);
                check_name(to, true)?;
                Ok(ExternJob::Send { name: to.clone(), data: self.prepared(path, to)? })
            }
            ExternDialog::SendMany { items } => {
                let mut jobs = Vec::new();
                for (path, to) in items {
                    let to = &typed_program(to);
                    let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    check_name(to, true).map_err(|e| format!("{file}: {e}"))?;
                    if jobs.iter().any(|(n, _): &(String, Vec<u8>)| n == to) {
                        return Err(format!("%{to} ist mehrfach gewählt."));
                    }
                    let data = self.prepared(path, to).map_err(|e| format!("{file}: {e}"))?;
                    jobs.push((to.clone(), data));
                }
                Ok(ExternJob::SendMany(jobs))
            }
            ExternDialog::Copy { from, to } => {
                let to = &typed_program(to);
                check_name(to, true)?;
                if self.ext.cnc.iter().any(|n| n == to) {
                    return Err(format!("%{to} gibt es in der Steuerung schon."));
                }
                Ok(ExternJob::Copy { from: from.clone(), to: to.clone() })
            }
            ExternDialog::Rename { from, to, typed } => {
                let to = &typed_program(to);
                check_name(to, true)?;
                if typed.trim() != from.as_str() {
                    return Err(format!("Zum Bestätigen die alte Nummer {from} eintippen."));
                }
                if self.ext.cnc.iter().any(|n| n == to) {
                    return Err(format!("%{to} gibt es in der Steuerung schon."));
                }
                Ok(ExternJob::Rename { from: from.clone(), to: to.clone() })
            }
            ExternDialog::Delete { name, typed } => {
                if typed.trim() != name.as_str() {
                    return Err(format!("Zum Bestätigen die Nummer {name} eintippen."));
                }
                Ok(ExternJob::Delete(name.clone()))
            }
            ExternDialog::WriteTools { data, typed } => {
                if typed.trim() != TOOL_TABLE {
                    return Err("Zum Bestätigen TT eintippen.".into());
                }
                Ok(ExternJob::ReplaceTools { data: data.clone() })
            }
        }
    }

    /// Checked and prepared data of a PC file for program `to` (head and checksums adapted;
    /// the file itself is not changed).
    /// Send data of `path` as `%to` (copy: checksums completed, program number adapted); what
    /// was changed is logged.
    fn prepared(&mut self, path: &Path, to: &str) -> Result<Vec<u8>, String> {
        let original = std::fs::read(path).map_err(|e| format!("Datei nicht lesbar: {e}"))?;
        let program = LoadedProgram::new(path.to_path_buf(), original, &self.profile, false);
        let payload = program.payload.ok_or_else(|| {
            format!("Datei nicht sendefertig: {}", program.transform_error.unwrap_or_else(|| "Prüffehler".into()))
        })?;
        let (data, notes) =
            deckellink_core::transfer::dnc_transfer::adapt_program_name(&format!("  %{to}"), &payload.data)?;
        for note in notes {
            self.log.info(format!("DNC extern: %{to}: {note}"));
        }
        Ok(data)
    }

    /// Show the stored versions of program `name` (PC folder, received files, backups).
    pub fn open_history(&mut self, name: &str) {
        let name = name.trim().to_string();
        let dirs = version_dirs(&[self.pc_dir(), self.paths.received.clone()], &self.paths.backups);
        let versions = find_versions(&dirs, &name);
        if versions.is_empty() {
            self.ext.status = Some((false, format!("Keine gespeicherte Fassung von %{name} gefunden.")));
            self.ext.history = None;
            return;
        }
        let (old, new) = (usize::from(versions.len() > 1), 0);
        let diff = history_diff(&versions, old, new);
        self.ext.history = Some(HistoryView { name, versions, old, new, diff });
    }

    fn extern_confirm(&mut self) {
        let Some(dialog) = self.ext.dialog.clone() else { return };
        match self.dialog_job(&dialog) {
            Ok(job) => {
                self.ext.dialog = None;
                self.extern_run(job, JobPurpose::Files);
            }
            Err(err) => self.ext.status = Some((false, err)),
        }
    }

    /// Start `job` in the worker (reading jobs directly, writing ones only from a confirmed
    /// dialog). After a job that changed the control the directory is read again.
    fn extern_run(&mut self, job: ExternJob, purpose: JobPurpose) {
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
        let profile = self.profile.clone();
        let mut transport = self.transport(&profile, Purpose::Receive);
        let paths: AppPaths = self.paths.clone();
        let target = self.pc_dir();
        let mut options = self.ext.options;
        self.ext.status = Some((true, format!("{} …", job.label())));
        self.ext.sent = None;
        self.ext.received = None;
        if job.writes() {
            self.log.info(format!("DNC extern: {} (bestätigt)", job.label()));
        } else {
            self.log.info(format!("DNC extern: {}", job.label()));
        }
        self.spawn(TaskKind::Extern, move |token, sink| {
            let clock = SystemClock::default();
            let mut steps: Vec<String> = Vec::new();
            let started = clock.now().format("%Y%m%d_%H%M%S").to_string();
            // complete backup: one folder per run, files named after the program
            let all = job == ExternJob::BackupAll;
            let backup_dir = if all {
                paths.backups.join(format!("CNC_Sicherung_{started}"))
            } else {
                paths.backups.join("dnc_extern")
            };
            let mut store_backup = |name: &str, data: &[u8]| {
                let stem = if all {
                    d11_label(name)
                } else {
                    format!("{}_{}", d11_label(name), clock.now().format("%Y%m%d_%H%M%S"))
                };
                store_new(&backup_dir, &stem, data).map(|p| p.display().to_string())
            };
            let mut result = run_extern(
                transport.as_mut(),
                &profile.protocol,
                &job,
                &clock,
                token,
                sink,
                &mut |s: String| steps.push(s),
                &mut store_backup,
                &mut options,
            );
            let mut directory = None;
            if job.writes() && result.is_ok() {
                let mut none = |_: &str, _: &[u8]| Err::<String, String>(String::new());
                let dir = run_extern(
                    transport.as_mut(),
                    &profile.protocol,
                    &ExternJob::Directory,
                    &clock,
                    token,
                    sink,
                    &mut |s: String| steps.push(s),
                    &mut none,
                    &mut options,
                );
                directory = dir.ok().and_then(|r| r.data);
            }
            transport.close();
            let dump = matches!(job, ExternJob::Directory | ExternJob::Structure(_))
                .then(|| store_dump(&paths, &job, &result, &steps, &clock));
            let stored = match (&job, &mut result) {
                (ExternJob::Fetch(name), Ok(report)) if purpose == JobPurpose::Files => report
                    .data
                    .as_ref()
                    .filter(|o| o.end == DncEnd::Finished)
                    .map(|o| store_new(&target, &d11_label(name), &o.data)),
                _ => None,
            };
            let result = result.map_err(|err| match err {
                LinkError::Cancelled => UserFacingError::new("Abgebrochen."),
                LinkError::Failed(e) => describe(&e, "DNC extern", &profile.id),
            });
            Outcome::Extern(Box::new(ExternOutcome { job, purpose, result, stored, directory, steps, dump, options }))
        });
    }

    fn apply_directory(&mut self, out: &DncOutput) {
        if out.end != DncEnd::Finished {
            return;
        }
        self.ext.raw_directory = readable(&out.data);
        self.ext.cnc = directory_names(&out.data);
        self.ext.cnc_info =
            deckellink_core::nc::d11::head_infos(&out.data).into_iter().map(|i| (i.name.clone(), i)).collect();
        self.ext.cnc_loaded = true;
        if self.ext.selected_cnc.as_ref().is_some_and(|s| !self.ext.cnc.contains(s)) {
            self.ext.selected_cnc = None;
        }
    }

    pub(crate) fn extern_finished(&mut self, outcome: ExternOutcome) {
        self.ext.sent = None;
        self.ext.received = None;
        for step in &outcome.steps {
            self.log.info(format!("DNC extern: {step}"));
        }
        self.ext.steps = outcome.steps.clone();
        if outcome.options.ident != self.ext.options.ident {
            self.log.info(format!(
                "DNC extern: Kennung wird ab jetzt so gesendet: {}",
                outcome.options.ident.style.label()
            ));
        }
        self.ext.options.ident = outcome.options.ident;
        let dump_note = match &outcome.dump {
            Some(Ok(path)) => {
                self.log.info(format!("DNC extern: Rohdaten gespeichert: {}", path.display()));
                format!(" Rohdaten: {}", path.display())
            }
            Some(Err(err)) => {
                self.log.warn(format!("DNC extern: Rohdaten nicht gespeichert: {err}"));
                String::new()
            }
            None => String::new(),
        };
        if let Some(dir) = &outcome.directory {
            self.apply_directory(dir);
        }
        if outcome.job.writes() {
            // the control changed: an old comparison is no longer true
            self.ext.compare.clear();
        }
        let report = match outcome.result {
            Ok(report) => report,
            Err(err) => {
                let text = format!("{}: {}{dump_note}", outcome.job.label(), err.title);
                self.log.warn(format!("DNC extern: {text}"));
                self.ext.status = Some((false, text));
                return;
            }
        };
        let mut text = report.text.clone();
        if let Some(file) = &report.backup_file {
            text.push_str(&format!(" Sicherung: {file}"));
        }
        match (&outcome.job, &report.data) {
            (ExternJob::Directory, Some(out)) => {
                self.apply_directory(out);
                if report.ok && self.ext.cnc.is_empty() && !out.data.is_empty() {
                    text = "Inhaltsverzeichnis empfangen, aber keine Programme erkannt (Format noch unbekannt) – \
                            bitte die Rohdaten-Datei schicken."
                        .into();
                } else if report.ok {
                    text = format!("{} Programme in der Steuerung.", self.ext.cnc.len());
                }
            }
            (ExternJob::BackupAll, Some(out)) if outcome.purpose == JobPurpose::Compare => {
                self.apply_directory(out);
                self.ext.compare = compare_with_pc(&report.files, &self.ext.pc_files);
                let count = |s: CompareState| self.ext.compare.values().filter(|v| **v == s).count();
                text = format!(
                    "Vergleich mit {}: {} gleich, {} abweichend, {} nur in der Steuerung, {} nur auf dem PC. \
                     (Stand der Steuerung gesichert.)",
                    self.pc_dir().display(),
                    count(CompareState::Same),
                    count(CompareState::Different),
                    count(CompareState::OnlyCnc),
                    count(CompareState::OnlyPc)
                );
                if !report.ok {
                    text.push_str(&format!(" {}", report.text));
                }
            }
            (ExternJob::BackupAll, Some(out)) => {
                self.apply_directory(out);
                if let Some(folder) =
                    report.backup_file.as_deref().and_then(|f| std::path::Path::new(f).parent()).map(PathBuf::from)
                {
                    text = format!("{} Ordner: {}", report.text, folder.display());
                    self.ext.pc_dir = Some(folder);
                    self.refresh_pc();
                }
            }
            (ExternJob::Structure(n), Some(out)) => {
                self.ext.preview = Some((format!("Struktur %{n}"), readable(&out.data)));
            }
            (ExternJob::Fetch(n), Some(out)) if report.ok => {
                self.ext.preview = Some((format!("%{n} (Steuerung)"), readable(&out.data)));
                if outcome.purpose == JobPurpose::ToolsRead {
                    self.tools_compare(out.data.clone());
                    text = "Werkzeugtabelle der Steuerung gelesen – Vergleich unten.".into();
                } else {
                    match &outcome.stored {
                        Some(Ok(path)) => {
                            text = format!("%{n} geholt: {}", path.display());
                            self.ext.selected_pc = Some(path.clone());
                            if n == TOOL_TABLE {
                                self.offer_received_tools(path);
                            }
                        }
                        Some(Err(err)) => {
                            text = format!("%{n} geholt, aber nicht gespeichert: {err}");
                        }
                        None => {}
                    }
                    self.refresh_pc();
                    self.refresh_archive();
                }
            }
            _ => {}
        }
        text.push_str(&dump_note);
        if report.ok {
            self.log.info(format!("DNC extern: {text}"));
        } else {
            self.log.warn(format!("DNC extern: {text}"));
        }
        self.ext.status = Some((report.ok, text));
    }

    // ------------------------------------------------------------ tool table sync

    fn tools_compare(&mut self, cnc_file: Vec<u8>) {
        match deckellink_core::toolsync::compare(&cnc_file, &self.lib.tools, &self.lib.template) {
            Ok(rows) => self.ext.tools = Some((cnc_file, rows)),
            Err(err) => {
                self.ext.tools = Some((cnc_file, Vec::new()));
                self.ext.status = Some((false, err.0));
            }
        }
    }

    /// Values of the control into DeckelLink's table (new tools added); saved with F4.
    fn tools_take_over(&mut self) {
        let Some((file, rows)) = self.ext.tools.clone() else { return };
        let lines = deckellink_core::toolsync::tool_lines(&file);
        let mut changed = 0;
        for row in &rows {
            let Some(cnc) = &row.cnc else { continue };
            let tool = match self.lib.tools.iter_mut().find(|t| t.number == row.number) {
                Some(tool) => tool,
                None => {
                    self.lib.tools.push(deckellink_core::tooldb::Tool::new(row.number));
                    match self.lib.tools.last_mut() {
                        Some(tool) => tool,
                        None => continue,
                    }
                }
            };
            if let Some(l) = cnc.length {
                tool.length = l;
            }
            if let Some(r) = cnc.radius.filter(|r| *r > 0.0) {
                tool.diameter = r * 2.0;
            }
            if let Some(name) = &cnc.name {
                tool.name = name.clone();
            }
            if let Some(line) = lines.iter().find(|l| l.number == row.number) {
                deckellink_core::toolsync::apply_line(tool, line);
            }
            changed += 1;
        }
        self.lib.tools.sort_by_key(|t| t.number);
        self.tools_compare(file);
        self.ext.status = Some((
            true,
            format!("{changed} Werkzeug(e) aus der Steuerung übernommen – Werkzeugtabelle mit F4 speichern."),
        ));
    }

    fn tools_ask_write(&mut self) {
        let cnc = self.ext.tools.as_ref().map(|(f, _)| f.clone());
        match deckellink_core::toolsync::merged_file(cnc.as_deref(), &self.lib.tools, &self.lib.template) {
            Ok(data) => self.ext.dialog = Some(ExternDialog::WriteTools { data, typed: String::new() }),
            Err(err) => self.ext.status = Some((false, err.0)),
        }
    }
}
