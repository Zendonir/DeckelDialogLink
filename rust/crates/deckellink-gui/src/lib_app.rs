//! State and actions of the page "Werkzeuge": tool table, tool file template (format of the
//! control not verified) and the CamCraft exchange. Sending always goes through the transfer
//! page with its confirmation.

use std::path::{Path, PathBuf};

use deckellink_core::clock::{Clock, SystemClock};
use deckellink_core::tooldb::{export_tool_file, parse_tool_file, Tool, ToolExportTemplate};
use serde_json::Value;

use crate::app::{DeckelApp, Page};

const TEMPLATE_KEYS: [&str; 3] = ["tool_export_header", "tool_export_line", "tool_export_footer"];

#[derive(Debug, Clone, PartialEq)]
pub enum LibAction {
    Tool(crate::tool_app::ToolAction),
    TemplateSave,
    /// Fill the template with the layout observed at the FP2A (not saved yet).
    TemplateObserved,
    /// Create the tool file for the control from the template and load it for sending.
    ToolExport,
}

#[derive(Debug, Clone, Default)]
pub struct LibState {
    /// Edit buffer of the tool table (saved explicitly).
    pub tools: Vec<Tool>,
    pub tool_selected: Option<usize>,
    pub tools_view: crate::tool_app::ToolsView,
    pub cam: crate::tool_cam::CamState,
    pub template: ToolExportTemplate,
    pub tool_status: Option<(bool, String)>,
    /// Tool files created from the template in this session (warning before sending).
    pub exported: Vec<PathBuf>,
}

impl DeckelApp {
    pub(crate) fn now(&self) -> chrono::DateTime<chrono::FixedOffset> {
        SystemClock::default().now()
    }

    pub fn load_tools(&mut self) {
        self.tool_db.load();
        self.lib.tools = self.tool_db.tools.clone();
        self.lib.tool_selected =
            self.lib.tool_selected.filter(|i| *i < self.lib.tools.len()).or((!self.lib.tools.is_empty()).then_some(0));
        let count = self.tool_db.tools.len();
        let mut text =
            if count > 0 { format!("{count} Werkzeug(e) geladen.") } else { "Noch keine Werkzeuge angelegt.".into() };
        let ok = self.tool_db.problems.is_empty();
        if !ok {
            text.push_str(&format!(" {}", self.tool_db.problems.join("; ")));
        }
        self.lib.tool_status = Some((ok, text));
        let get = |key: &str| self.config.extra.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
        self.lib.template = ToolExportTemplate {
            header: get(TEMPLATE_KEYS[0]),
            line: get(TEMPLATE_KEYS[1]),
            footer: get(TEMPLATE_KEYS[2]),
        };
    }

    /// Notes for the send confirmation: a tool file overwrites tool data in the control. A
    /// file counts as tool file when it was created from the template or its lines match the
    /// template line.
    pub fn library_send_notes(&self, path: &Path) -> Vec<String> {
        let created = self.lib.exported.iter().any(|p| p == path);
        let matches_template = self.lib.template.configured()
            && std::fs::read(path).ok().is_some_and(|data| parse_tool_file(&data, &self.lib.template).is_ok());
        if !created && !matches_template {
            return Vec::new();
        }
        let mut notes = vec![
            "WERKZEUGDATEI: Beim Einlesen an der Steuerung werden Werkzeugdaten (Längen, Radien) überschrieben. Werte \
             vor der Bearbeitung an der Maschine kontrollieren."
                .to_string(),
        ];
        if created {
            notes
                .push("Diese Werkzeugdatei wurde aus einer Vorlage erzeugt - das Format ist NICHT verifiziert.".into());
            notes.push(
                "Ende '?' und Prüfsumme wurden nach der an 26 Dateien dieser FP2A bestätigten Regel ergänzt. Ob die \
                 DIALOG 11 eine so erzeugte Datei annimmt, ist noch nicht geprüft."
                    .into(),
            );
        }
        notes
    }

    /// Simulator tool table from the tool table (Python: radius = Ø/2).
    pub(crate) fn sim_tools_from_db(&mut self) {
        self.tool_db.load();
        if self.tool_db.tools.is_empty() {
            return;
        }
        let num = deckellink_core::sim::py_g;
        let mut rows: Vec<crate::sim_app::ToolRow> =
            self.tool_db.tools.iter().map(|t| [t.number.to_string(), num(t.radius()), num(t.length)]).collect();
        rows.extend((0..4).map(|_| Default::default()));
        self.sim.tools = rows;
    }

    pub(crate) fn handle_lib(&mut self, action: LibAction) {
        match action {
            LibAction::Tool(action) => self.handle_tool(action),
            LibAction::TemplateSave => {
                let template = self.lib.template.clone();
                for (key, value) in TEMPLATE_KEYS.iter().zip([template.header, template.line, template.footer]) {
                    self.config.extra.insert((*key).to_string(), Value::String(value));
                }
                self.save_config();
                self.lib.tool_status = Some((true, "Vorlage gespeichert (nicht verifiziert).".into()));
            }
            LibAction::TemplateObserved => {
                self.lib.template = ToolExportTemplate::observed_dialog11();
                self.lib.tool_status = Some((
                    true,
                    "Beobachtetes Format eingetragen (%TT / TT{T} I/M:M R{R} L{L} S0 ({NAME})) – mit \
                     \"Vorlage speichern\" übernehmen. Ende ? und Prüfsumme werden beim Erzeugen ergänzt."
                        .into(),
                ));
            }
            LibAction::ToolExport => {
                self.export_tool_file();
            }
        }
    }

    /// Tool file from the template: written as a new file into the export folder and loaded
    /// on the transfer page (sending still needs the confirmation there).
    pub fn export_tool_file(&mut self) -> Option<PathBuf> {
        let now = self.now();
        // DIALOG 11 layout (header starting with %, no own footer): close with ? and checksum
        let close =
            self.lib.template.header.trim_start().starts_with('%') && self.lib.template.footer.trim().is_empty();
        let result = export_tool_file(&self.lib.tools, &self.lib.template).map_err(|e| e.0).and_then(|data| {
            let data = if close { deckellink_core::tooldb::append_d11_end(&data) } else { data };
            std::fs::create_dir_all(&self.paths.exports).map_err(|e| e.to_string())?;
            let stem = format!("WERKZEUGE_{}", now.format("%Y%m%d_%H%M%S"));
            let path =
                deckellink_core::storage::unique_path(&self.paths.exports, &stem, ".nc").map_err(|e| e.to_string())?;
            deckellink_core::storage::write_new_file(&path, &data).map_err(|e| e.to_string())?;
            Ok(path)
        });
        match result {
            Ok(path) => {
                self.lib.exported.push(path.clone());
                self.lib.tool_status = Some((
                    true,
                    format!("Werkzeugdatei erzeugt: {} – auf der Seite „Senden PC → CNC“ geladen.", path.display()),
                ));
                self.load_file(&path);
                self.page = Page::Transfer;
                Some(path)
            }
            Err(err) => {
                self.lib.tool_status = Some((false, err));
                None
            }
        }
    }
}
