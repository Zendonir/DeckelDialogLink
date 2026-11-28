//! Program management extras: search, release status, setup sheet (with photos, tool list
//! and HTML print view), version comparison and booking of produced parts onto the tool
//! life.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};

use deckellink_core::library::{decode_ascii, LibraryEntry};
use deckellink_core::proginfo::{matches, ProgramInfo, ReleaseStatus, SearchQuery};
use deckellink_core::textdiff::{compare, Change, Comparison};
use deckellink_core::toolusage::{tool_number, LifeState};

use crate::app::DeckelApp;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DetailTab {
    #[default]
    Info,
    Setup,
    Versions,
}

/// Booking of produced parts running in the background (simulation of the program).
pub type BookingJob = Receiver<Result<Vec<(i64, f64)>, String>>;

#[derive(Debug, Default)]
pub struct ProgState {
    pub query: String,
    pub status_filter: Option<ReleaseStatus>,
    pub search_content: bool,
    /// Ids of the entries shown (search result).
    pub visible: Vec<String>,
    pub infos: BTreeMap<String, ProgramInfo>,
    pub info_edit: ProgramInfo,
    pub tags_text: String,
    pub detail: DetailTab,
    /// Comparison shown in the versions tab: (title, result or message).
    pub compare: Option<(String, Result<Comparison, String>)>,
    pub book_qty: u32,
    pub booking: Option<(BookingJob, String, u32)>,
    pub last_export: Option<PathBuf>,
    pub status: Option<(bool, String)>,
}

/// Row of the tool list of a setup sheet.
#[derive(Debug, Clone, PartialEq)]
pub struct SetupTool {
    pub label: String,
    pub known: bool,
    pub kind: String,
    pub name: String,
    pub diameter: f64,
    pub length: f64,
    pub holder: String,
    pub life: LifeState,
    pub life_text: String,
}

/// Side-by-side rows of a comparison: (old line no, old text, new line no, new text, change).
pub type SideRow = (Option<usize>, String, Option<usize>, String, Change);

pub fn side_by_side(comparison: &Comparison) -> Vec<SideRow> {
    let mut rows = Vec::new();
    let mut removed: Vec<(usize, String)> = Vec::new();
    let mut added: Vec<(usize, String)> = Vec::new();
    let flush = |rows: &mut Vec<SideRow>, removed: &mut Vec<(usize, String)>, added: &mut Vec<(usize, String)>| {
        let n = removed.len().max(added.len());
        let mut r = removed.drain(..);
        let mut a = added.drain(..);
        for _ in 0..n {
            let left = r.next();
            let right = a.next();
            let change = match (&left, &right) {
                (Some(_), Some(_)) => Change::Same,
                (Some(_), None) => Change::Removed,
                _ => Change::Added,
            };
            // Change::Same here marks a changed line pair (shown in both colours)
            let change = if change == Change::Same { Change::Added } else { change };
            let (ln, lt) = left.map_or((None, String::new()), |(n, t)| (Some(n), t));
            let (rn, rt) = right.map_or((None, String::new()), |(n, t)| (Some(n), t));
            rows.push((ln, lt, rn, rt, change));
        }
    };
    for line in &comparison.lines {
        match line.change {
            Change::Same => {
                flush(&mut rows, &mut removed, &mut added);
                rows.push((line.old_line, line.text.clone(), line.new_line, line.text.clone(), Change::Same));
            }
            Change::Removed => removed.push((line.old_line.unwrap_or(0), line.text.clone())),
            Change::Added => added.push((line.new_line.unwrap_or(0), line.text.clone())),
        }
    }
    flush(&mut rows, &mut removed, &mut added);
    rows
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn file_url(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let text = text.replace(' ', "%20").replace('#', "%23");
    if text.starts_with('/') {
        format!("file://{text}")
    } else {
        format!("file:///{text}")
    }
}

/// Printable setup sheet as HTML.
pub fn setup_sheet_html(
    entry: &LibraryEntry,
    info: &ProgramInfo,
    tools: &[SetupTool],
    photos: &[PathBuf],
    now: &str,
) -> String {
    let row = |key: &str, value: &str| format!("<tr><th>{}</th><td>{}</td></tr>", escape(key), escape(value));
    let mut html = String::from(
        "<!doctype html><html lang=\"de\"><head><meta charset=\"utf-8\"><title>Einrichteblatt</title><style>\
         body{font-family:Arial,sans-serif;margin:24px;color:#111}h1{margin:0 0 4px}h2{margin:22px 0 6px;font-size:16px}\
         table{border-collapse:collapse;width:100%}th,td{border:1px solid #999;padding:4px 8px;text-align:left;\
         vertical-align:top}th{background:#eee;width:180px}.tools th{width:auto}.warn{color:#b00;font-weight:bold}\
         img{max-width:48%;margin:4px;border:1px solid #999}.small{color:#555;font-size:12px}\
         pre{white-space:pre-wrap;margin:0;font-family:inherit}</style></head><body>",
    );
    html.push_str(&format!(
        "<h1>Einrichteblatt – {}</h1><div class=\"small\">DeckelLink, erstellt {}</div>",
        escape(&entry.name),
        escape(now)
    ));
    html.push_str("<h2>Programm</h2><table>");
    for (key, value) in [
        ("Programm", entry.name.as_str()),
        ("Nummer an der Steuerung", entry.number.as_str()),
        ("Beschreibung", entry.description.as_str()),
        ("Kunde", info.customer.as_str()),
        ("Teilenummer", info.part_number.as_str()),
        ("Werkstoff", info.material.as_str()),
        ("Freigabe", info.effective_status(&entry.sha256).label()),
        ("Datei / Prüfsumme", &format!("{} / {}", entry.id, entry.sha256.get(..16).unwrap_or(""))),
    ] {
        html.push_str(&row(key, value));
    }
    html.push_str("</table><h2>Aufspannung</h2><table>");
    for (key, value) in [
        ("Nullpunkt", info.setup.zero_point.as_str()),
        ("Spannmittel", info.setup.clamping.as_str()),
        ("Rohteil", info.setup.blank.as_str()),
    ] {
        html.push_str(&row(key, value));
    }
    html.push_str(&format!("<tr><th>Bemerkungen</th><td><pre>{}</pre></td></tr></table>", escape(&info.setup.notes)));
    html.push_str(
        "<h2>Rüstliste</h2><table class=\"tools\"><tr><th>T</th><th>Art</th><th>Bezeichnung</th><th>Ø mm</th>\
         <th>L mm</th><th>Halter</th><th>Standzeit</th></tr>",
    );
    for tool in tools {
        let class = if !tool.known || tool.life == LifeState::Exceeded { " class=\"warn\"" } else { "" };
        html.push_str(&format!(
            "<tr{class}><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            escape(&tool.label),
            escape(if tool.known { &tool.kind } else { "NICHT IN DER WERKZEUGTABELLE" }),
            escape(&tool.name),
            if tool.known { deckellink_core::sim::py_g(tool.diameter) } else { String::new() },
            if tool.known && tool.length > 0.0 { deckellink_core::sim::py_g(tool.length) } else { String::new() },
            escape(&tool.holder),
            escape(&tool.life_text),
        ));
    }
    html.push_str("</table>");
    if !photos.is_empty() {
        html.push_str("<h2>Fotos</h2>");
        for photo in photos {
            html.push_str(&format!("<img src=\"{}\" alt=\"Foto\">", file_url(photo)));
        }
    }
    html.push_str("</body></html>\n");
    html
}

impl DeckelApp {
    pub(crate) fn load_infos(&mut self) {
        self.prog.infos = self.lib.entries.iter().map(|e| (e.id.clone(), self.info_store.load(&e.id))).collect();
        self.apply_search();
    }

    /// Recompute the visible entries from the search.
    pub(crate) fn apply_search(&mut self) {
        let query = SearchQuery { text: self.prog.query.clone(), status: self.prog.status_filter };
        let content = self.prog.search_content && !query.text.trim().is_empty();
        let mut visible = Vec::new();
        for entry in &self.lib.entries {
            let info = self.prog.infos.get(&entry.id).cloned().unwrap_or_default();
            let text = if content { entry.read().ok().map(|data| decode_ascii(&data)) } else { None };
            if matches(entry, &info, &query, text.as_deref()) {
                visible.push(entry.id.clone());
            }
        }
        self.prog.visible = visible;
    }

    /// Edit buffer of the selected entry's additional data.
    pub(crate) fn show_selected_info(&mut self) {
        self.prog.compare = None;
        let Some(entry) = self.lib.selected_entry().cloned() else {
            self.prog.info_edit = ProgramInfo::default();
            self.prog.tags_text.clear();
            return;
        };
        let mut info = self.info_store.load(&entry.id);
        info.status = info.effective_status(&entry.sha256);
        self.prog.tags_text = info.tags.join(", ");
        self.prog.info_edit = info;
    }

    /// Save search fields, release status and setup sheet of the selected entry.
    pub(crate) fn save_selected_info(&mut self) -> Result<(), String> {
        let Some(entry) = self.lib.selected_entry().cloned() else { return Ok(()) };
        let now = self.now();
        let edit = self.prog.info_edit.clone();
        let mut info = self.info_store.load(&entry.id);
        info.customer = edit.customer.trim().to_string();
        info.part_number = edit.part_number.trim().to_string();
        info.material = edit.material.trim().to_string();
        info.tags = ProgramInfo::parse_tags(&self.prog.tags_text);
        info.setup.zero_point = edit.setup.zero_point.clone();
        info.setup.clamping = edit.setup.clamping.clone();
        info.setup.blank = edit.setup.blank.clone();
        info.setup.notes = edit.setup.notes.clone();
        self.info_store.save(&entry.id, &info)?;
        self.info_store.set_status(&entry.id, edit.status, edit.status_note.trim(), &entry.sha256, &now)?;
        Ok(())
    }

    /// Tool list of an entry with the data of the tool table and the tool life.
    pub fn setup_tools(&self, entry: &LibraryEntry) -> Vec<SetupTool> {
        entry
            .tools
            .iter()
            .map(|label| {
                let number = tool_number(label);
                let tool = number.and_then(|n| self.tool_db.tools.iter().find(|t| t.number == n));
                let usage = number.map(|n| self.tool_usage.get(n)).unwrap_or_default();
                match tool {
                    Some(tool) => SetupTool {
                        label: label.clone(),
                        known: true,
                        kind: deckellink_core::toolmodel::ToolKind::from_text(&tool.kind).label().into(),
                        name: tool.name.clone(),
                        diameter: tool.diameter,
                        length: tool.length,
                        holder: self.holder_table.get(&tool.holder_id).map(|h| h.name.clone()).unwrap_or_default(),
                        life: usage.life_state(tool.life_min),
                        life_text: crate::ui_tools::life_short(&usage, tool.life_min),
                    },
                    None => SetupTool {
                        label: label.clone(),
                        known: false,
                        kind: String::new(),
                        name: String::new(),
                        diameter: 0.0,
                        length: 0.0,
                        holder: String::new(),
                        life: LifeState::NoLimit,
                        life_text: String::new(),
                    },
                }
            })
            .collect()
    }

    /// Notes of the send confirmation from the release status and the tool life.
    pub(crate) fn program_send_notes(&self, entry: &LibraryEntry) -> Vec<String> {
        let mut notes = Vec::new();
        let info = self.info_store.load(&entry.id);
        match info.effective_status(&entry.sha256) {
            ReleaseStatus::Released => {}
            ReleaseStatus::Proven => {
                notes.push("Freigabe: Programm ist eingefahren, aber noch nicht freigegeben.".into())
            }
            ReleaseStatus::Draft => notes.push(
                "Freigabe: ENTWURF – Programm ist nicht eingefahren/freigegeben. Erstes Abfahren mit Vorsicht \
                 (Einzelsatz, reduzierter Vorschub)."
                    .into(),
            ),
        }
        for tool in self.setup_tools(entry) {
            if !tool.known {
                notes.push(format!("{}: nicht in der Werkzeugtabelle.", tool.label));
            } else if tool.life == LifeState::Exceeded {
                notes.push(format!("{}: Standzeit erreicht ({}).", tool.label, tool.life_text));
            }
        }
        notes
    }

    pub(crate) fn add_photo(&mut self, path: &Path) {
        let Some(id) = self.lib.selected.clone() else { return };
        self.prog.status = Some(match self.info_store.add_photo(&id, path) {
            Ok(name) => (true, format!("Foto '{name}' übernommen (Original unverändert).")),
            Err(err) => (false, format!("Foto: {err}")),
        });
        self.prog.info_edit.setup.photos = self.info_store.load(&id).setup.photos;
    }

    pub(crate) fn remove_photo(&mut self, name: &str) {
        let Some(id) = self.lib.selected.clone() else { return };
        self.prog.status = Some(match self.info_store.remove_photo(&id, name) {
            Ok(()) => (true, format!("Foto '{name}' entfernt (liegt unter files/{id}/removed).")),
            Err(err) => (false, format!("Foto: {err}")),
        });
        self.prog.info_edit.setup.photos = self.info_store.load(&id).setup.photos;
    }

    /// Write the setup sheet as HTML into the export folder (never overwrites).
    pub fn export_setup_sheet(&mut self) -> Option<PathBuf> {
        let entry = self.lib.selected_entry().cloned()?;
        let mut info = self.info_store.load(&entry.id);
        let edit = &self.prog.info_edit;
        info.setup.zero_point = edit.setup.zero_point.clone();
        info.setup.clamping = edit.setup.clamping.clone();
        info.setup.blank = edit.setup.blank.clone();
        info.setup.notes = edit.setup.notes.clone();
        let photos: Vec<PathBuf> =
            info.setup.photos.iter().map(|p| self.info_store.photo_dir(&entry.id).join(p)).collect();
        let now = self.now();
        let html = setup_sheet_html(
            &entry,
            &info,
            &self.setup_tools(&entry),
            &photos,
            &now.format("%d.%m.%Y %H:%M").to_string(),
        );
        let result = std::fs::create_dir_all(&self.paths.exports)
            .map_err(|e| e.to_string())
            .and_then(|()| {
                deckellink_core::storage::unique_path(
                    &self.paths.exports,
                    &format!("{}_Einrichteblatt", entry.id),
                    ".html",
                )
                .map_err(|e| e.to_string())
            })
            .and_then(|path| {
                deckellink_core::storage::write_new_file(&path, html.as_bytes())
                    .map_err(|e| e.to_string())
                    .map(|()| path)
            });
        match result {
            Ok(path) => {
                self.prog.status = Some((true, format!("Einrichteblatt gespeichert: {}", path.display())));
                self.prog.last_export = Some(path.clone());
                Some(path)
            }
            Err(err) => {
                self.prog.status = Some((false, format!("Einrichteblatt: {err}")));
                None
            }
        }
    }

    /// Open a file with the program registered in the system (browser for HTML).
    pub(crate) fn open_path(&mut self, path: &Path) {
        #[cfg(windows)]
        let result = std::process::Command::new("explorer").arg(path).spawn();
        #[cfg(not(windows))]
        let result = std::process::Command::new("xdg-open").arg(path).spawn();
        if let Err(err) = result {
            self.prog.status = Some((false, format!("Öffnen nicht möglich: {err}")));
        }
    }

    /// Compare a stored version (or `None`: the newest earlier version) with the current content.
    pub(crate) fn compare_version(&mut self, version: &Path) {
        let Some(entry) = self.lib.selected_entry().cloned() else { return };
        let read = |p: &Path| std::fs::read(p).map(|d| decode_ascii(&d)).map_err(|e| e.to_string());
        let title = format!(
            "{}  →  aktueller Stand",
            version.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
        );
        let result = read(version).and_then(|old| {
            read(&entry.path).and_then(|new| {
                compare(&old, &new).ok_or_else(|| "Zu viele Unterschiede für einen Zeilenvergleich.".to_string())
            })
        });
        self.prog.compare = Some((title, result));
    }

    /// Start booking `qty` produced parts of the selected program onto the tool life.
    pub(crate) fn start_booking(&mut self, qty: u32) {
        let Some(entry) = self.lib.selected_entry().cloned() else { return };
        if self.prog.booking.is_some() || qty == 0 {
            return;
        }
        let data = match entry.read() {
            Ok(data) => data,
            Err(err) => {
                self.prog.status = Some((false, format!("Datei nicht lesbar: {err}")));
                return;
            }
        };
        let text = decode_ascii(&data).replace('\u{4}', "");
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let config = deckellink_core::sim::model::SimConfig::default();
            let result = deckellink_core::sim::simulate(&text, &config);
            let _ = tx.send(Ok(deckellink_core::toolusage::tool_times(&result)));
        });
        self.prog.booking = Some((rx, entry.name.clone(), qty));
        self.prog.status = Some((true, format!("Simuliere '{}' für die Schnittzeiten …", entry.name)));
    }

    /// Poll a running booking (every frame).
    pub(crate) fn poll_booking(&mut self) {
        let Some((rx, name, qty)) = self.prog.booking.take() else { return };
        match rx.try_recv() {
            Ok(Ok(times)) => {
                let total: Vec<(i64, f64)> = times.iter().map(|(n, t)| (*n, t * f64::from(qty))).collect();
                let now = self.now();
                let source = format!("{name} × {qty} gefertigt");
                self.prog.status = Some(if total.is_empty() {
                    (false, "Keine Werkzeugschnittzeiten im Programm gefunden (keine T-Aufrufe?).".into())
                } else {
                    match self.tool_usage.book(&total, &source, &now) {
                        Ok(()) => {
                            let list: Vec<String> = total
                                .iter()
                                .map(|(n, t)| format!("T{n} {:.1} min", t / 60.0).replace('.', ","))
                                .collect();
                            (true, format!("Gebucht ({qty} Stück): {}", list.join(", ")))
                        }
                        Err(err) => (false, format!("Standzeit nicht gespeichert: {err}")),
                    }
                });
            }
            Ok(Err(err)) => self.prog.status = Some((false, err)),
            Err(TryRecvError::Empty) => {
                self.prog.booking = Some((rx, name, qty));
                self.ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
            Err(TryRecvError::Disconnected) => {
                self.prog.status = Some((false, "Simulation abgebrochen.".into()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn side_by_side_pairs_changes() {
        let c = compare("a\nb\nc\n", "a\nB\nc\nd\n").unwrap();
        let rows = side_by_side(&c);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[1], (Some(2), "b".into(), Some(2), "B".into(), Change::Added));
        assert_eq!(rows[3], (None, String::new(), Some(4), "d".into(), Change::Added));
        assert_eq!(escape("<T&\">"), "&lt;T&amp;&quot;&gt;");
        assert_eq!(file_url(Path::new("C:\\Daten\\a b.png")), "file:///C:/Daten/a%20b.png");
    }
}
