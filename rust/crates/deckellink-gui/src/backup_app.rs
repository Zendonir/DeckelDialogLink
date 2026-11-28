//! Data backup (whole data folder as ZIP) and restore, and the message at the end of a
//! run (drip feed or long transfer).

use std::path::{Path, PathBuf};

use deckellink_core::databackup::{create_backup, inspect, restore};

use crate::app::{DeckelApp, Dialog};

#[derive(Debug, Clone, PartialEq)]
pub enum BackupAction {
    /// Write a backup to this new file.
    Create(PathBuf),
    /// Check an archive and ask for confirmation.
    PickRestore(PathBuf),
    ConfirmRestore(PathBuf),
}

/// Config key: show a message (and flash the taskbar) when a run ends.
pub const NOTIFY_KEY: &str = "notify_run_end";
/// Transfers shorter than this end without a message (drip feed always gets one).
pub const NOTIFY_MIN_SEND_S: f64 = 60.0;

pub fn default_backup_name(now: &chrono::DateTime<chrono::FixedOffset>) -> String {
    format!("DeckelLink_Sicherung_{}.zip", now.format("%Y-%m-%d_%H%M"))
}

impl DeckelApp {
    pub fn notify_run_end_enabled(&self) -> bool {
        self.config.extra.get(NOTIFY_KEY).and_then(serde_json::Value::as_bool).unwrap_or(true)
    }

    pub(crate) fn set_notify_run_end(&mut self, enabled: bool) {
        self.config.extra.insert(NOTIFY_KEY.into(), serde_json::Value::Bool(enabled));
        self.save_config();
    }

    /// Message at the end of a run; the window also asks for attention (taskbar).
    pub(crate) fn notify_run_end(&mut self, title: String, lines: Vec<String>) {
        if !self.notify_run_end_enabled() {
            return;
        }
        self.ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Critical));
        if self.dialog.is_none() {
            self.dialog = Some(Dialog::RunFinished { title, lines });
        }
    }

    pub(crate) fn handle_backup(&mut self, action: BackupAction) {
        let now = self.now();
        let version = env!("CARGO_PKG_VERSION");
        match action {
            BackupAction::Create(target) => match create_backup(&self.paths.root, &target, version, &now) {
                Ok(summary) => {
                    let text = format!(
                        "Datensicherung erstellt: {} ({} Dateien, {})",
                        summary.path.display(),
                        summary.files,
                        crate::logic::format_bytes(usize::try_from(summary.bytes).unwrap_or(usize::MAX))
                    );
                    self.log.info(text.clone());
                    self.notify(text);
                }
                Err(err) => self.message = Some(format!("Datensicherung fehlgeschlagen: {err}")),
            },
            BackupAction::PickRestore(path) => match inspect(&path) {
                Ok(info) => {
                    self.dialog = Some(Dialog::RestoreBackup {
                        path,
                        created_at: info.created_at,
                        version: info.version,
                        files: info.files.len(),
                    });
                }
                Err(err) => self.message = Some(format!("Wiederherstellen nicht möglich: {err}")),
            },
            BackupAction::ConfirmRestore(path) => {
                self.dialog = None;
                if self.busy() {
                    self.message = Some("Während einer Übertragung nicht möglich.".into());
                    return;
                }
                match restore(&path, &self.paths.root, &self.paths.backups, version, &now) {
                    Ok((info, safety)) => {
                        self.log.info(format!(
                            "Datensicherung wiederhergestellt: {} Dateien aus {}; vorheriger Stand gesichert in {}",
                            info.files.len(),
                            path.display(),
                            safety.display()
                        ));
                        self.restored = true;
                        self.dialog = Some(Dialog::RunFinished {
                            title: "Wiederherstellung abgeschlossen".into(),
                            lines: vec![
                                format!("{} Dateien wiederhergestellt.", info.files.len()),
                                format!("Der vorherige Stand liegt in {}.", display(&safety)),
                                "DeckelLink wird jetzt beendet. Bitte neu starten.".into(),
                            ],
                        });
                    }
                    Err(err) => self.message = Some(format!("Wiederherstellen fehlgeschlagen: {err}")),
                }
            }
        }
    }
}

fn display(path: &Path) -> String {
    path.display().to_string()
}
