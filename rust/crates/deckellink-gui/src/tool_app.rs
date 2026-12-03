//! Tool table: edit buffer, saved only on "Speichern" (with a backup of the previous file).

use deckellink_core::tooldb::Tool;
use deckellink_core::toolmodel::ToolKind;

use crate::app::DeckelApp;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToolsView {
    #[default]
    Tools,
    CamCraft,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ToolAction {
    View(ToolsView),
    Select(usize),
    Add,
    Copy,
    Remove,
    Save,
    Reload,
    Cam(crate::tool_cam::CamAction),
}

impl DeckelApp {
    /// Unsaved changes in the tool table.
    pub fn tools_dirty(&self) -> bool {
        self.lib.tools != self.tool_db.tools
    }

    pub(crate) fn handle_tool(&mut self, action: ToolAction) {
        if let ToolAction::Cam(action) = action {
            self.handle_cam(action);
            return;
        }
        let now = self.now();
        let lib = &mut self.lib;
        match action {
            ToolAction::Cam(_) => {}
            ToolAction::View(view) => lib.tools_view = view,
            ToolAction::Select(index) => {
                if index < lib.tools.len() {
                    lib.tool_selected = Some(index);
                }
            }
            ToolAction::Add | ToolAction::Copy => {
                let numbers: Vec<i64> = lib.tools.iter().map(|t| t.number).collect();
                let number = (1..=deckellink_core::tooldb::MAX_TOOL_NUMBER).find(|n| !numbers.contains(n)).unwrap_or(1);
                let source = lib.tool_selected.and_then(|i| lib.tools.get(i)).cloned();
                let tool = match (action, source) {
                    (ToolAction::Copy, Some(source)) => Tool { number, ..source },
                    _ => Tool { kind: ToolKind::EndMill.label().into(), ..Tool::new(number) },
                };
                lib.tools.push(tool);
                lib.tool_selected = Some(lib.tools.len() - 1);
            }
            ToolAction::Remove => {
                if let Some(index) = lib.tool_selected.filter(|i| *i < lib.tools.len()) {
                    lib.tools.remove(index);
                    lib.tool_selected = (!lib.tools.is_empty()).then(|| index.min(lib.tools.len() - 1));
                }
            }
            ToolAction::Save => {
                let tools = lib.tools.clone();
                let selected = lib.tool_selected.and_then(|i| tools.get(i)).map(|t| t.number);
                let result = self.tool_db.save(&tools, &now).map_err(|e| e.0);
                self.lib.tool_status = Some(match result {
                    Ok(()) => (true, format!("{} Werkzeug(e) gespeichert.", self.tool_db.tools.len())),
                    Err(err) => (false, format!("Nicht gespeichert: {err}")),
                });
                if self.lib.tool_status.as_ref().is_some_and(|s| s.0) {
                    self.lib.tools = self.tool_db.tools.clone();
                    self.lib.tool_selected = self.lib.tools.iter().position(|t| Some(t.number) == selected);
                }
            }
            ToolAction::Reload => self.load_tools(),
        }
    }
}
