//! CamCraft exchange on the tools page: import a CamCraft export into the tool table,
//! read lengths measured at the DIALOG 11 from a tool file of the control, and write them
//! back into a new CamCraft file.

use std::path::{Path, PathBuf};

use deckellink_core::camcraft::{self, CamFile, CamStore, Imported, LengthTarget, WriteBack, WriteBackOptions};
use deckellink_core::tooldb::{parse_tool_file, MeasuredTool};

use crate::app::DeckelApp;

/// Comparison of an imported tool with the tool table.
#[derive(Debug, Clone, PartialEq)]
pub enum RowState {
    New,
    Changed(Vec<String>),
    Same,
    Invalid(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImportRow {
    pub name: String,
    pub imported: Option<Imported>,
    pub state: RowState,
}

#[derive(Debug, Clone)]
pub struct ImportPreview {
    pub source: PathBuf,
    pub data: Vec<u8>,
    pub rows: Vec<ImportRow>,
}

/// Measured values of a tool file compared with the tool table.
#[derive(Debug, Clone, PartialEq)]
pub struct MeasuredRow {
    pub measured: MeasuredTool,
    pub known: bool,
    pub old_length: f64,
    pub old_radius: f64,
}

#[derive(Debug, Clone, Default)]
pub struct CamState {
    pub preview: Option<ImportPreview>,
    pub measured: Option<(String, Vec<MeasuredRow>)>,
    pub take_radius: bool,
    /// Add tools of the file that are not yet in the tool table (number, name, L, Ø = 2·R).
    pub add_unknown: bool,
    pub options: WriteBackOptions,
    pub options_loaded: bool,
    pub write_preview: Option<Result<WriteBack, String>>,
    pub status: Option<(bool, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CamAction {
    Open(PathBuf),
    Apply,
    Discard,
    OpenMeasured(PathBuf),
    ApplyMeasured,
    DiscardMeasured,
    SetTarget(LengthTarget),
    PreviewBack,
    Write(PathBuf),
}

fn differences(old: &deckellink_core::tooldb::Tool, new: &deckellink_core::tooldb::Tool) -> Vec<String> {
    let mut out = Vec::new();
    let mut num = |label: &str, a: f64, b: f64| {
        if (a - b).abs() > 0.0005 {
            out.push(format!("{label} {} → {}", deckellink_core::sim::py_g(a), deckellink_core::sim::py_g(b)));
        }
    };
    num("Ø", old.diameter, new.diameter);
    num("Schneide", old.cut_length, new.cut_length);
    num("Auskragung", old.stick_out, new.stick_out);
    num("F", old.feed, new.feed);
    num("S", old.speed, new.speed);
    if old.kind != new.kind {
        out.push(format!("Art → {}", new.kind));
    }
    if old.name != new.name {
        out.push("Bezeichnung".into());
    }
    out
}

impl DeckelApp {
    fn cam_store(&self) -> CamStore {
        CamStore::new(&self.paths.root)
    }

    /// Stored CamCraft link (last import), for the page.
    pub fn cam_link(&self) -> Option<camcraft::Link> {
        self.cam_store().link()
    }

    fn cam_open(&mut self, path: &Path) {
        let result = std::fs::read(path).map_err(|e| e.to_string()).and_then(|data| {
            let text = String::from_utf8_lossy(&data).into_owned();
            camcraft::parse(&text).map(|file| (data, file))
        });
        let (data, file): (Vec<u8>, CamFile) = match result {
            Ok(ok) => ok,
            Err(err) => {
                self.lib.cam.status = Some((false, format!("CamCraft-Datei: {err}")));
                return;
            }
        };
        let rows = file
            .tools
            .iter()
            .map(|cam| {
                let existing = cam.number.and_then(|n| self.lib.tools.iter().find(|t| t.number == n));
                match camcraft::to_tool(cam, existing) {
                    Ok(imported) => {
                        let state = match existing {
                            None => RowState::New,
                            Some(old) => {
                                let diff = differences(old, &imported.tool);
                                if diff.is_empty() {
                                    RowState::Same
                                } else {
                                    RowState::Changed(diff)
                                }
                            }
                        };
                        let state = match imported.tool.problems().first() {
                            Some(problem) => RowState::Invalid(problem.clone()),
                            None => state,
                        };
                        ImportRow { name: cam.name.clone(), imported: Some(imported), state }
                    }
                    Err(err) => ImportRow { name: cam.name.clone(), imported: None, state: RowState::Invalid(err) },
                }
            })
            .collect();
        self.lib.cam.preview = Some(ImportPreview { source: path.to_path_buf(), data, rows });
        self.lib.cam.status = None;
    }

    fn cam_apply(&mut self) {
        let Some(preview) = self.lib.cam.preview.take() else { return };
        let now = self.now();
        let mut added = 0;
        let mut changed = 0;
        for row in &preview.rows {
            let Some(imported) = row.imported.as_ref().filter(|_| !matches!(row.state, RowState::Invalid(_))) else {
                continue;
            };
            match self.lib.tools.iter_mut().find(|t| t.number == imported.tool.number) {
                Some(tool) => {
                    if *tool != imported.tool {
                        changed += 1;
                    }
                    *tool = imported.tool.clone();
                }
                None => {
                    self.lib.tools.push(imported.tool.clone());
                    added += 1;
                }
            }
        }
        self.lib.tools.sort_by_key(|t| t.number);
        self.lib.tool_selected = (!self.lib.tools.is_empty()).then_some(0);
        let link = self.cam_store().remember(&preview.source, &preview.data, &now);
        self.lib.cam.status = Some(match link {
            Ok(_) => (
                true,
                format!(
                    "{added} Werkzeug(e) neu, {changed} geändert übernommen – Werkzeugtabelle mit F4 speichern. Die \
                     CamCraft-Datei ist für das Zurückschreiben gemerkt."
                ),
            ),
            Err(err) => (false, format!("Übernommen, aber Kopie nicht gespeichert: {err}")),
        });
        self.lib.cam.write_preview = None;
    }

    /// A tool table received from the control (`%TT`): open the comparison so that the
    /// tools can be taken over into the tool table (new tools included).
    pub fn offer_received_tools(&mut self, path: &Path) {
        self.cam_open_measured(path);
        if let Some((_, rows)) = &self.lib.cam.measured {
            self.lib.cam.add_unknown = true;
            self.lib.cam.take_radius = true;
            let new = rows.iter().filter(|r| !r.known).count();
            self.message = Some(format!(
                "Werkzeugtabelle empfangen: {} Werkzeug(e), davon {new} neu. Übernehmen unter Werkzeuge → CamCraft, \
                 Schritt 3.",
                rows.len()
            ));
        }
    }

    fn cam_open_measured(&mut self, path: &Path) {
        let result = std::fs::read(path).map_err(|e| e.to_string()).and_then(|data| {
            // without own template the layout observed at the FP2A (%TT) is used
            let template = if self.lib.template.configured() {
                self.lib.template.clone()
            } else {
                deckellink_core::tooldb::ToolExportTemplate::observed_dialog11()
            };
            parse_tool_file(&data, &template).map_err(|e| e.0)
        });
        match result {
            Ok(measured) => {
                let rows = measured
                    .into_iter()
                    .map(|m| {
                        let tool = self.lib.tools.iter().find(|t| t.number == m.number);
                        MeasuredRow {
                            known: tool.is_some(),
                            old_length: tool.map_or(0.0, |t| t.length),
                            old_radius: tool.map_or(0.0, deckellink_core::tooldb::Tool::radius),
                            measured: m,
                        }
                    })
                    .collect();
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.lib.cam.measured = Some((name, rows));
                self.lib.cam.status = None;
            }
            Err(err) => self.lib.cam.status = Some((false, format!("Werkzeugdatei der Steuerung: {err}"))),
        }
    }

    fn cam_apply_measured(&mut self) {
        let Some((name, rows)) = self.lib.cam.measured.take() else { return };
        let mut count = 0;
        let mut added = 0;
        if self.lib.cam.add_unknown {
            for row in rows.iter().filter(|r| !r.known) {
                let m = &row.measured;
                let mut tool = deckellink_core::tooldb::Tool::new(m.number);
                tool.name = m.name.clone().unwrap_or_default();
                tool.length = m.length.unwrap_or(0.0);
                if let Some(r) = m.radius.filter(|r| *r > 0.0) {
                    tool.diameter = r * 2.0;
                } else if let Some(d) = m.diameter.filter(|d| *d > 0.0) {
                    tool.diameter = d;
                }
                self.lib.tools.push(tool);
                added += 1;
            }
            self.lib.tools.sort_by_key(|t| t.number);
        }
        for row in rows.iter().filter(|r| r.known) {
            let Some(tool) = self.lib.tools.iter_mut().find(|t| t.number == row.measured.number) else { continue };
            if let Some(length) = row.measured.length {
                tool.length = length;
                count += 1;
            }
            if self.lib.cam.take_radius {
                if let Some(r) = row.measured.radius.filter(|r| *r > 0.0) {
                    tool.diameter = r * 2.0;
                } else if let Some(d) = row.measured.diameter.filter(|d| *d > 0.0) {
                    tool.diameter = d;
                }
            }
        }
        for row in rows.iter().filter(|r| r.known) {
            if let (Some(tool), Some(n)) =
                (self.lib.tools.iter_mut().find(|t| t.number == row.measured.number), row.measured.name.as_ref())
            {
                if tool.name.is_empty() {
                    tool.name = n.clone();
                }
            }
        }
        self.lib.cam.status = Some((
            true,
            format!(
                "{count} Länge(n) übernommen, {added} Werkzeug(e) neu aus '{name}' – Werkzeugtabelle mit F4 speichern."
            ),
        ));
        self.lib.cam.write_preview = None;
    }

    fn cam_write_back(&self) -> Result<WriteBack, String> {
        let file = self.cam_store().load_copy()?;
        Ok(camcraft::write_back(&file, &self.lib.tools, self.lib.cam.options))
    }

    /// Write the CamCraft file with the measured lengths to `target` (never overwrites: an
    /// existing name gets a number). Returns the file written.
    pub fn cam_write(&mut self, target: &Path) -> Option<PathBuf> {
        let result = self.cam_write_back().and_then(|wb| {
            let text = camcraft::to_text(&wb.root)?;
            let dir = target.parent().map(Path::to_path_buf).unwrap_or_default();
            let path = if target.exists() {
                let stem = target.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                deckellink_core::storage::unique_path(&dir, &stem, ".camtools").map_err(|e| e.to_string())?
            } else {
                target.to_path_buf()
            };
            deckellink_core::storage::write_new_file(&path, text.as_bytes()).map_err(|e| e.to_string())?;
            Ok((path, wb))
        });
        match result {
            Ok((path, wb)) => {
                self.lib.cam.status = Some((
                    true,
                    format!(
                        "CamCraft-Datei geschrieben: {} ({} Änderung(en){}). In CamCraft importieren.",
                        path.display(),
                        wb.changes.len(),
                        if wb.skipped.is_empty() {
                            String::new()
                        } else {
                            format!(", {} übersprungen", wb.skipped.len())
                        }
                    ),
                ));
                self.log.info(format!("CamCraft-Rückschrieb: {} Änderungen", wb.changes.len()));
                self.lib.cam.write_preview = Some(Ok(wb));
                Some(path)
            }
            Err(err) => {
                self.lib.cam.status = Some((false, format!("CamCraft-Datei nicht geschrieben: {err}")));
                None
            }
        }
    }

    pub fn cam_default_name(&self) -> String {
        let stem = self
            .cam_link()
            .and_then(|l| Path::new(&l.source).file_stem().map(|s| s.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "werkzeuge".into());
        format!("{stem}_DeckelLink_{}.camtools", self.now().format("%Y-%m-%d"))
    }

    pub(crate) fn handle_cam(&mut self, action: CamAction) {
        if !self.lib.cam.options_loaded {
            self.lib.cam.options.length = self.cam_link().map(|l| l.length_target).unwrap_or_default();
            self.lib.cam.options_loaded = true;
        }
        match action {
            CamAction::Open(path) => self.cam_open(&path),
            CamAction::Apply => self.cam_apply(),
            CamAction::Discard => self.lib.cam.preview = None,
            CamAction::OpenMeasured(path) => self.cam_open_measured(&path),
            CamAction::ApplyMeasured => self.cam_apply_measured(),
            CamAction::DiscardMeasured => self.lib.cam.measured = None,
            CamAction::SetTarget(target) => {
                self.lib.cam.options.length = target;
                if let Some(mut link) = self.cam_link() {
                    link.length_target = target;
                    if let Err(err) = self.cam_store().save_link(&link) {
                        self.log.warn(format!("CamCraft-Einstellung nicht gespeichert: {err}"));
                    }
                }
                self.lib.cam.write_preview = Some(self.cam_write_back());
            }
            CamAction::PreviewBack => self.lib.cam.write_preview = Some(self.cam_write_back()),
            CamAction::Write(path) => {
                self.cam_write(&path);
            }
        }
    }
}
