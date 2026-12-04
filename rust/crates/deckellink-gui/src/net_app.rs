//! Network folder: DeckelLink works locally; a network folder (e.g. a network drive) set
//! under Einstellungen is shown as a second tab on the right side of "CNC-Dateien". Files are
//! copied to and from it only on request, never overwritten (see
//! [`deckellink_core::filecopy`]). Listing and copying run in a background thread, so an
//! unreachable network drive never blocks the interface.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use deckellink_core::filecopy::{copy_files, files_in, CopyReport};

use crate::app::DeckelApp;
use crate::extern_app::{list_pc, PcFile};

/// Result of a background job.
#[derive(Debug, Clone)]
pub enum NetResult {
    Listed { dir: PathBuf, files: Result<Vec<PcFile>, String> },
    Copied { report: CopyReport, target: PathBuf, to_network: bool },
}

/// State of the network tab.
#[derive(Debug, Clone, Default)]
pub struct NetView {
    /// Network tab shown instead of the local folder.
    pub show: bool,
    /// Current network folder (`None` = the configured one).
    pub dir: Option<PathBuf>,
    pub files: Vec<PcFile>,
    pub marked: Vec<PathBuf>,
    pub status: Option<(bool, String)>,
    pub busy: bool,
    /// Filled by the background thread.
    pub slot: Arc<Mutex<Option<NetResult>>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum NetAction {
    Show(bool),
    /// Set the network folder (also stored in the settings if none was set).
    SetDir(PathBuf),
    Refresh,
    ToggleMark(PathBuf),
    /// Local → network: marked files, or the whole local folder as a subfolder.
    Upload {
        all: bool,
    },
    /// Network → local folder: marked files, or all files of the network folder.
    Download {
        all: bool,
    },
}

impl DeckelApp {
    /// Current network folder, `None` if none is set.
    pub fn net_dir(&self) -> Option<PathBuf> {
        self.ext.net.dir.clone().or_else(|| {
            let configured = self.config.network_dir.trim();
            (!configured.is_empty()).then(|| PathBuf::from(configured))
        })
    }

    pub(crate) fn handle_net(&mut self, action: NetAction) {
        match action {
            NetAction::Show(show) => {
                self.ext.net.show = show;
                if show && self.ext.net.files.is_empty() {
                    self.net_refresh();
                }
            }
            NetAction::SetDir(dir) => {
                if self.config.network_dir.trim().is_empty() {
                    self.config.network_dir = dir.display().to_string();
                    self.save_config();
                }
                self.ext.net.dir = Some(dir);
                self.ext.net.marked.clear();
                self.net_refresh();
            }
            NetAction::Refresh => self.net_refresh(),
            NetAction::ToggleMark(path) => {
                if let Some(i) = self.ext.net.marked.iter().position(|p| *p == path) {
                    self.ext.net.marked.remove(i);
                } else {
                    self.ext.net.marked.push(path);
                }
            }
            NetAction::Upload { all } => {
                let Some(net) = self.net_dir() else {
                    self.ext.net.status = Some((false, "Kein Netzwerkordner eingestellt (Einstellungen).".into()));
                    return;
                };
                let local = self.pc_dir();
                let (files, target) = if all {
                    let name = local.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    match files_in(&local) {
                        Ok(f) => (f, net.join(name)),
                        Err(err) => {
                            self.ext.net.status = Some((false, err));
                            return;
                        }
                    }
                } else {
                    (self.ext.marked.clone(), net)
                };
                self.net_copy(files, target, true);
            }
            NetAction::Download { all } => {
                let files = if all {
                    self.ext.net.files.iter().map(|f| f.path.clone()).collect()
                } else {
                    self.ext.net.marked.clone()
                };
                let target = self.pc_dir();
                self.net_copy(files, target, false);
            }
        }
    }

    fn net_job(&mut self, job: impl FnOnce() -> NetResult + Send + 'static) {
        if self.ext.net.busy {
            return;
        }
        self.ext.net.busy = true;
        let slot = Arc::clone(&self.ext.net.slot);
        let ctx = self.ctx.clone();
        let started = std::thread::Builder::new().name("deckellink-netzwerk".into()).spawn(move || {
            let result = job();
            if let Ok(mut guard) = slot.lock() {
                *guard = Some(result);
            }
            ctx.request_repaint();
        });
        if let Err(err) = started {
            self.ext.net.busy = false;
            self.ext.net.status = Some((false, format!("Hintergrundvorgang nicht gestartet: {err}")));
        }
    }

    pub(crate) fn net_refresh(&mut self) {
        let Some(dir) = self.net_dir() else {
            self.ext.net.files.clear();
            return;
        };
        self.net_job(move || {
            let files = files_in(&dir).map(|_| list_pc(&dir));
            NetResult::Listed { dir, files }
        });
    }

    fn net_copy(&mut self, files: Vec<PathBuf>, target: PathBuf, to_network: bool) {
        if files.is_empty() {
            self.ext.net.status = Some((false, "Keine Datei angekreuzt.".into()));
            return;
        }
        let count = files.len();
        self.ext.net.status = Some((true, format!("{count} Datei(en) werden kopiert …")));
        self.net_job(move || NetResult::Copied { report: copy_files(&files, &target), target, to_network });
    }

    /// Take the result of the background thread (once per frame).
    pub(crate) fn net_poll(&mut self) {
        if !self.ext.net.busy {
            return;
        }
        let result = self.ext.net.slot.lock().ok().and_then(|mut g| g.take());
        let Some(result) = result else { return };
        self.ext.net.busy = false;
        match result {
            NetResult::Listed { dir, files } => {
                if self.net_dir().as_ref() != Some(&dir) {
                    return;
                }
                match files {
                    Ok(files) => {
                        self.ext.net.files = files;
                        self.ext.net.marked.retain(|p| p.starts_with(&dir));
                    }
                    Err(err) => {
                        self.ext.net.files.clear();
                        self.ext.net.status = Some((false, format!("Netzwerkordner nicht erreichbar: {err}")));
                    }
                }
            }
            NetResult::Copied { report, target, to_network } => {
                let direction = if to_network { "PC → Netzwerk" } else { "Netzwerk → PC" };
                let text = format!("{direction}: {} (Ziel: {})", report.summary(), target.display());
                if report.ok() {
                    self.log.info(text.clone());
                } else {
                    self.log.warn(text.clone());
                }
                self.ext.net.status = Some((report.ok(), text));
                if to_network {
                    self.ext.marked.clear();
                    self.net_refresh();
                } else {
                    self.ext.net.marked.clear();
                    self.refresh_pc();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn copies_both_ways_in_the_background() {
        let root = std::env::temp_dir().join(format!("deckellink-net-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut app =
            DeckelApp::new(egui::Context::default(), deckellink_core::appdata::AppPaths::from_root(&root, None));
        let (local, net) = (root.join("lokal"), root.join("netz"));
        std::fs::create_dir_all(&local).unwrap();
        std::fs::create_dir_all(&net).unwrap();
        std::fs::write(local.join("A.nc"), b"%10   ( -D11-000028-______-12.12.27-Bohrplatte)\r\n").unwrap();
        std::fs::write(net.join("B.nc"), b"%20\r\n").unwrap();
        app.ext.pc_dir = Some(local.clone());
        app.refresh_pc();
        assert_eq!(app.ext.pc_files[0].comment, "Bohrplatte");
        let wait = |app: &mut DeckelApp| {
            let start = Instant::now();
            while app.ext.net.busy {
                assert!(start.elapsed() < Duration::from_secs(10));
                std::thread::sleep(Duration::from_millis(10));
                app.net_poll();
            }
        };
        app.handle_net(NetAction::SetDir(net.clone()));
        wait(&mut app);
        assert_eq!(app.config.network_dir, net.display().to_string());
        assert_eq!(app.ext.net.files.len(), 1);
        // local → network (marked)
        app.ext.marked = vec![local.join("A.nc")];
        app.handle_net(NetAction::Upload { all: false });
        wait(&mut app);
        assert!(net.join("A.nc").is_file(), "{:?}", app.ext.net.status);
        wait(&mut app);
        assert_eq!(app.ext.net.files.len(), 2);
        // network → local (all): A is the same, B is new
        app.handle_net(NetAction::Download { all: true });
        wait(&mut app);
        assert!(local.join("B.nc").is_file());
        let (ok, text) = app.ext.net.status.clone().unwrap();
        assert!(ok && text.contains("1 kopiert") && text.contains("1 schon vorhanden"), "{text}");
        // whole local folder as subfolder
        app.handle_net(NetAction::Upload { all: true });
        wait(&mut app);
        assert!(net.join("lokal").join("B.nc").is_file());
        // unreachable folder: message, no hang
        app.handle_net(NetAction::SetDir(root.join("fehlt")));
        wait(&mut app);
        assert!(app.ext.net.status.as_ref().is_some_and(|(ok, t)| !ok && t.contains("nicht erreichbar")));
        let _ = std::fs::remove_dir_all(&root);
    }
}
