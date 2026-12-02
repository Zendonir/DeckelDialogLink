//! Tool management: edit buffer of the tool table and the SK40 holder table (with 3D
//! display in `ui_tool3d`). Both tables are only written on "Speichern", with a backup of
//! the previous file.

use deckellink_core::tooldb::Tool;
use deckellink_core::toolmodel::{computed_length, Holder, HolderKind, ToolGeometry, ToolKind};

use crate::app::DeckelApp;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToolsView {
    #[default]
    Tools,
    Holders,
    Cutting,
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
    /// Stored length L := holder gauge length A + stick-out.
    LengthFromHolder,
    HolderSelect(usize),
    HolderAdd,
    HolderCopy,
    HolderRemove,
    HolderSave,
    HolderReload,
    /// Record a regrind (or replacement) of the selected tool with the new diameter.
    Regrind,
    /// Take S and F from the cutting data calculator.
    ApplyCutting,
    CuttingAdd,
    CuttingRemove(usize),
    CuttingSave,
    CuttingReload,
    Cam(crate::tool_cam::CamAction),
}

/// Input of the regrind form and the calculator (per selected tool).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ToolExtras {
    pub regrind_diameter: f64,
    pub regrind_note: String,
    pub material: String,
    pub pitch: f64,
}

/// Calculator result for a tool with the material chosen in `extras`.
pub fn cutting_result(
    tool: &Tool,
    table: &deckellink_core::cutting::CuttingTable,
    material: &str,
    pitch: f64,
) -> Option<(deckellink_core::cutting::CuttingRow, deckellink_core::cutting::CuttingResult)> {
    use deckellink_core::cutting::{calculate, Operation};
    let kind = ToolKind::from_text(&tool.kind);
    let row = table.find(material, Operation::of_kind(kind), &tool.cutting_material)?.clone();
    let indexable = matches!(kind, ToolKind::FaceMill | ToolKind::BoringBar | ToolKind::TSlotMill)
        || tool.cutting_material == "HM-Wendeplatte";
    let result = calculate(&row, tool.diameter, tool.flutes, indexable, pitch)?;
    Some((row, result))
}

/// Geometry of a tool for the display.
pub fn geometry(tool: &Tool) -> ToolGeometry {
    ToolGeometry {
        diameter: tool.diameter,
        cut_length: tool.cut_length,
        stick_out: tool.stick_out,
        shank_d: tool.shank_d,
        corner_radius: tool.corner_radius,
        tip_angle: tool.tip_angle,
    }
}

/// Cutting speed vc in m/min (π·D·S/1000).
pub fn cutting_speed(tool: &Tool) -> Option<f64> {
    (tool.diameter > 0.0 && tool.speed > 0.0).then(|| std::f64::consts::PI * tool.diameter * tool.speed / 1000.0)
}

/// Feed per tooth fz in mm (F / (S·z)).
pub fn feed_per_tooth(tool: &Tool) -> Option<f64> {
    (tool.feed > 0.0 && tool.speed > 0.0 && tool.flutes > 0).then(|| {
        #[allow(clippy::cast_precision_loss)]
        let flutes = tool.flutes as f64;
        tool.feed / (tool.speed * flutes)
    })
}

/// Sensible new tool of a kind (used when the kind is chosen for a new tool).
pub fn tool_defaults(number: i64, kind: ToolKind) -> Tool {
    let mut tool = Tool::new(number);
    tool.kind = kind.label().into();
    tool.tip_angle = kind.default_tip_angle();
    let (diameter, shank, cut, stick, flutes) = match kind {
        ToolKind::FaceMill => (63.0, 22.0, 40.0, 45.0, 5),
        ToolKind::TSlotMill => (21.0, 12.0, 9.0, 55.0, 6),
        ToolKind::BoringBar => (30.0, 20.0, 10.0, 90.0, 1),
        ToolKind::Drill => (8.5, 8.5, 60.0, 90.0, 2),
        ToolKind::CenterDrill => (10.0, 10.0, 12.0, 45.0, 2),
        ToolKind::Countersink => (16.0, 10.0, 10.0, 50.0, 3),
        ToolKind::Tap => (10.0, 8.0, 20.0, 80.0, 3),
        ToolKind::Reamer => (10.0, 10.0, 30.0, 90.0, 6),
        ToolKind::ThreadMill => (8.0, 8.0, 15.0, 50.0, 3),
        ToolKind::ChamferMill => (12.0, 12.0, 8.0, 50.0, 4),
        ToolKind::BallMill | ToolKind::TorusMill | ToolKind::EndMill | ToolKind::SlotMill => {
            (10.0, 10.0, 22.0, 45.0, if kind == ToolKind::SlotMill { 2 } else { 4 })
        }
    };
    tool.diameter = diameter;
    tool.shank_d = shank;
    tool.cut_length = cut;
    tool.stick_out = stick;
    tool.flutes = flutes;
    tool.cutting_material = deckellink_core::cutting::default_cutting_material(kind).into();
    if kind == ToolKind::TorusMill {
        tool.corner_radius = 1.0;
    }
    tool
}

/// Problems of the tool edit buffer that the tool file check does not cover (holder,
/// display geometry).
pub fn tool_hints(tool: &Tool, holders: &[Holder]) -> Vec<String> {
    let mut out = Vec::new();
    if !tool.holder_id.is_empty() && !holders.iter().any(|h| h.id == tool.holder_id) {
        out.push(format!("Halter '{}' ist nicht in der Haltertabelle", tool.holder_id));
    }
    if tool.cut_length > tool.stick_out && tool.stick_out > 0.0 {
        out.push("Schneidlänge ist größer als die Auskraglänge".into());
    }
    let holder = holders.iter().find(|h| h.id == tool.holder_id);
    if let Some(total) = computed_length(holder, tool.stick_out) {
        if tool.length > 0.0 && (tool.length - total).abs() > 0.05 {
            out.push(format!(
                "Gespeicherte Länge {} weicht von A + Auskraglänge = {} ab",
                deckellink_core::sim::py_g(tool.length),
                deckellink_core::sim::py_g((total * 1000.0).round() / 1000.0)
            ));
        }
    }
    out
}

impl DeckelApp {
    pub(crate) fn load_cutting(&mut self) {
        self.cutting_table.load();
        self.lib.cutting_rows = self.cutting_table.rows.clone();
        self.tool_usage.load();
        for problem in self.cutting_table.problems.iter().chain(&self.tool_usage.problems) {
            self.log.warn(problem.clone());
        }
        if self.lib.tool_extras.material.is_empty() {
            self.lib.tool_extras.material = self.cutting_table.materials().first().cloned().unwrap_or_default();
        }
    }

    pub fn cutting_dirty(&self) -> bool {
        self.lib.cutting_rows != self.cutting_table.rows
    }

    pub(crate) fn load_holders(&mut self) {
        self.holder_table.load();
        self.lib.holders = self.holder_table.holders.clone();
        self.lib.holder_selected = self.lib.holder_selected.filter(|i| *i < self.lib.holders.len()).or((!self
            .lib
            .holders
            .is_empty())
        .then_some(0));
        if !self.holder_table.problems.is_empty() {
            self.log.warn(format!("Haltertabelle: {}", self.holder_table.problems.join("; ")));
        }
    }

    /// Unsaved changes in the tool or the holder table.
    pub fn tools_dirty(&self) -> bool {
        self.lib.tools != self.tool_db.tools
    }

    pub fn holders_dirty(&self) -> bool {
        self.lib.holders != self.holder_table.holders
    }

    pub(crate) fn handle_tool(&mut self, action: ToolAction) {
        if let ToolAction::Cam(action) = action {
            self.handle_cam(action);
            return;
        }
        let now = self.now();
        let lib = &mut self.lib;
        match action {
            ToolAction::View(view) => lib.tools_view = view,
            ToolAction::Select(index) => {
                if index < lib.tools.len() {
                    lib.tool_selected = Some(index);
                }
            }
            ToolAction::Add | ToolAction::Copy => {
                let numbers: Vec<i64> = lib.tools.iter().map(|t| t.number).collect();
                let number = (1..10_000).find(|n| !numbers.contains(n)).unwrap_or(1);
                let source = lib.tool_selected.and_then(|i| lib.tools.get(i)).cloned();
                let mut tool = match (action, source) {
                    (ToolAction::Copy, Some(source)) => Tool { number, ..source },
                    _ => tool_defaults(number, ToolKind::EndMill),
                };
                if tool.holder_id.is_empty() {
                    tool.holder_id = lib.holders.first().map(|h| h.id.clone()).unwrap_or_default();
                }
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
            ToolAction::LengthFromHolder => {
                let holders = lib.holders.clone();
                if let Some(tool) = lib.tool_selected.and_then(|i| lib.tools.get_mut(i)) {
                    let holder = holders.iter().find(|h| h.id == tool.holder_id);
                    if let Some(total) = computed_length(holder, tool.stick_out) {
                        tool.length = (total * 1000.0).round() / 1000.0;
                    }
                }
            }
            ToolAction::HolderSelect(index) => {
                if index < lib.holders.len() {
                    lib.holder_selected = Some(index);
                }
            }
            ToolAction::HolderAdd | ToolAction::HolderCopy => {
                let source = lib.holder_selected.and_then(|i| lib.holders.get(i)).cloned();
                let mut holder = match (action, source) {
                    (ToolAction::HolderCopy, Some(source)) => source,
                    _ => Holder {
                        id: String::new(),
                        name: "SK40 Halter".into(),
                        kind: HolderKind::Collet,
                        gauge_length: 70.0,
                        body_d: 50.0,
                        nose_d: 50.0,
                        clamp: String::new(),
                        note: String::new(),
                    },
                };
                let ids: Vec<String> = lib.holders.iter().map(|h| h.id.clone()).collect();
                let base = if holder.id.is_empty() { "SK40-NEU".to_string() } else { holder.id.clone() };
                holder.id = (1..1000)
                    .map(|n| format!("{base}-{n}"))
                    .find(|id| !ids.contains(id))
                    .unwrap_or_else(|| format!("{base}-X"));
                lib.holders.push(holder);
                lib.holder_selected = Some(lib.holders.len() - 1);
            }
            ToolAction::HolderRemove => {
                if let Some(index) = lib.holder_selected.filter(|i| *i < lib.holders.len()) {
                    lib.holders.remove(index);
                    lib.holder_selected = (!lib.holders.is_empty()).then(|| index.min(lib.holders.len() - 1));
                }
            }
            ToolAction::HolderSave => {
                let holders = lib.holders.clone();
                let result = self.holder_table.save(&holders, &now);
                let used: Vec<String> = self
                    .lib
                    .tools
                    .iter()
                    .filter(|t| !t.holder_id.is_empty() && !holders.iter().any(|h| h.id == t.holder_id))
                    .map(|t| format!("T{}", t.number))
                    .collect();
                self.lib.tool_status = Some(match result {
                    Ok(()) if used.is_empty() => (true, format!("{} Halter gespeichert.", holders.len())),
                    Ok(()) => (
                        true,
                        format!(
                            "{} Halter gespeichert. Hinweis: {} verweisen auf nicht mehr vorhandene Halter.",
                            holders.len(),
                            used.join(", ")
                        ),
                    ),
                    Err(err) => (false, format!("Halter nicht gespeichert: {err}")),
                });
            }
            ToolAction::Regrind => {
                let Some(tool) = lib.tool_selected.and_then(|i| lib.tools.get_mut(i)) else { return };
                let new_d = lib.tool_extras.regrind_diameter;
                if new_d.is_nan() || new_d <= 0.0 {
                    lib.tool_status = Some((false, "Neuen Durchmesser eintragen.".into()));
                    return;
                }
                let (number, before) = (tool.number, tool.diameter);
                tool.diameter = new_d;
                let note = lib.tool_extras.regrind_note.trim().to_string();
                let result = self.tool_usage.regrind(number, before, new_d, &note, &now);
                self.lib.tool_status = Some(match result {
                    Ok(()) => (
                        true,
                        format!(
                            "T{number}: Nachschliff eingetragen, Einsatzzeit zurückgesetzt. Neuer Ø {} – Werkzeugtabelle \
                             speichern (F4).",
                            deckellink_core::sim::py_g(new_d)
                        ),
                    ),
                    Err(err) => (false, format!("Nachschliff nicht gespeichert: {err}")),
                });
                self.lib.tool_extras.regrind_note.clear();
            }
            ToolAction::ApplyCutting => {
                let extras = lib.tool_extras.clone();
                let Some(tool) = lib.tool_selected.and_then(|i| lib.tools.get_mut(i)) else { return };
                match cutting_result(tool, &self.cutting_table, &extras.material, extras.pitch) {
                    Some((_, result)) => {
                        tool.speed = result.speed;
                        tool.feed = result.feed;
                        self.lib.tool_status =
                            Some((true, "S und F übernommen – Werkzeugtabelle speichern (F4).".into()));
                    }
                    None => self.lib.tool_status = Some((false, "Keine passenden Schnittwerte in der Tabelle.".into())),
                }
            }
            ToolAction::CuttingAdd => {
                let base = lib.cutting_rows.last().cloned();
                lib.cutting_rows.push(deckellink_core::cutting::CuttingRow {
                    material: base.as_ref().map(|r| r.material.clone()).unwrap_or_else(|| "Werkstoff".into()),
                    operation: base.as_ref().map_or(deckellink_core::cutting::Operation::Milling, |r| r.operation),
                    cutting_material: "VHM".into(),
                    vc: base.as_ref().map_or(100.0, |r| r.vc),
                    fz: base.as_ref().map_or(0.05, |r| r.fz),
                    note: String::new(),
                });
            }
            ToolAction::CuttingRemove(index) => {
                if index < lib.cutting_rows.len() {
                    lib.cutting_rows.remove(index);
                }
            }
            ToolAction::CuttingSave => {
                let rows = lib.cutting_rows.clone();
                self.lib.tool_status = Some(match self.cutting_table.save(&rows, &now) {
                    Ok(()) => (true, format!("{} Schnittdaten-Zeilen gespeichert.", rows.len())),
                    Err(err) => (false, format!("Schnittdaten nicht gespeichert: {err}")),
                });
            }
            ToolAction::Cam(_) => {}
            ToolAction::CuttingReload => {
                self.cutting_table.load();
                self.lib.cutting_rows = self.cutting_table.rows.clone();
            }
            ToolAction::HolderReload => {
                self.load_holders();
                self.lib.tool_status = Some((
                    true,
                    if self.holder_table.templates {
                        "Haltervorlagen geladen (noch nicht gespeichert).".into()
                    } else {
                        format!("{} Halter geladen.", self.holder_table.holders.len())
                    },
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_derived_values() {
        for kind in ToolKind::ALL {
            let tool = tool_defaults(1, kind);
            assert!(tool.problems().is_empty(), "{kind:?}");
            assert_eq!(ToolKind::from_text(&tool.kind), kind);
            assert!(tool.cut_length <= tool.stick_out);
        }
        let mut tool = tool_defaults(3, ToolKind::EndMill);
        tool.speed = 3183.0;
        tool.feed = 636.6;
        assert!((cutting_speed(&tool).unwrap() - 100.0).abs() < 0.01);
        assert!((feed_per_tooth(&tool).unwrap() - 0.05).abs() < 0.0001);
        let holders = deckellink_core::toolmodel::default_holders();
        tool.holder_id = holders[0].id.clone();
        tool.length = 100.0;
        assert_eq!(tool_hints(&tool, &holders).len(), 1);
        tool.holder_id = "FEHLT".into();
        assert!(tool_hints(&tool, &holders)[0].contains("nicht in der Haltertabelle"));
    }
}
