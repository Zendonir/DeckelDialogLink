//! Exchange with the CAM program CamCraft (export file `*.camtools`, JSON,
//! `"format": "camcraft-tools"`).
//!
//! - Import: CamCraft tools become entries of the DeckelLink tool table (number, name, kind,
//!   geometry, cutting values, notes). The imported file is copied into the data folder; the
//!   original is never changed.
//! - Write-back: lengths measured at the DIALOG 11 (read from a tool file of the control)
//!   are written into a NEW CamCraft file built from the stored copy. Everything that
//!   DeckelLink does not change stays exactly as exported (key order included).
//!
//! The CamCraft file format is only known from export files of the user; fields that are
//! not used here are carried over unchanged. Which CamCraft field takes the measured length
//! is configurable ([`LengthTarget`]).

use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, FixedOffset};
use serde_json::{json, Map, Value};

use crate::library::iso_seconds;
use crate::storage::{atomic_write, unique_path, write_new_file};
use crate::tooldb::Tool;
use crate::toolmodel::{Holder, HolderKind, ToolKind};

pub const FORMAT: &str = "camcraft-tools";
pub const DIR: &str = "camcraft";
pub const LINK_FILE: &str = "link.json";

/// One tool of a CamCraft file.
#[derive(Debug, Clone, PartialEq)]
pub struct CamTool {
    /// Index in the `tools` array.
    pub index: usize,
    pub name: String,
    pub number: Option<i64>,
    pub definition: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CamFile {
    pub root: Value,
    pub tools: Vec<CamTool>,
}

fn num(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(Value::as_f64).filter(|v| v.is_finite())
}

fn text(value: &Value, key: &str) -> String {
    value.get(key).and_then(Value::as_str).unwrap_or_default().trim().to_string()
}

/// Tool number of a CamCraft entry: the leading number of the name ("11641 | …"),
/// otherwise "T<n>" at the start of the notes.
pub fn number_of(name: &str, notes: &str) -> Option<i64> {
    let leading: String = name.trim().chars().take_while(char::is_ascii_digit).collect();
    if let Ok(n) = leading.parse::<i64>() {
        return Some(n).filter(|n| *n > 0);
    }
    let rest = notes.trim().strip_prefix('T')?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse::<i64>().ok().filter(|n| *n > 0)
}

/// Read a CamCraft export.
pub fn parse(data: &str) -> Result<CamFile, String> {
    let root: Value = serde_json::from_str(data).map_err(|e| format!("Keine gültige CamCraft-Datei (JSON): {e}"))?;
    if root.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err(format!("Keine CamCraft-Werkzeugdatei (\"format\": \"{FORMAT}\" fehlt)."));
    }
    if let Some(units) = root.get("units").and_then(Value::as_str) {
        if units != "mm" {
            return Err(format!("Einheit '{units}' wird nicht unterstützt (nur mm)."));
        }
    }
    let items = root.get("tools").and_then(Value::as_array).ok_or("Die Datei enthält keine Werkzeugliste.")?;
    let tools = items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let definition = item.get("definition").cloned().unwrap_or(Value::Null);
            let name = text(item, "name");
            let number = number_of(&name, &text(&definition, "notes"));
            CamTool { index, name, number, definition }
        })
        .collect();
    Ok(CamFile { root, tools })
}

/// Tool kind of a CamCraft "kind" value.
pub fn kind_of(kind: &str, corner_r: f64, tip_angle: f64) -> ToolKind {
    let kind = kind.to_lowercase();
    let has = |s: &str| kind.contains(s);
    if has("chamfer") || has("taper") {
        ToolKind::ChamferMill
    } else if has("ball") {
        ToolKind::BallMill
    } else if has("bull") || has("torus") || ((has("end") || has("flat")) && corner_r > 0.0) {
        ToolKind::TorusMill
    } else if has("spot") || has("center") || has("centre") {
        ToolKind::CenterDrill
    } else if has("countersink") {
        ToolKind::Countersink
    } else if has("drill") {
        ToolKind::Drill
    } else if has("thread") {
        ToolKind::ThreadMill
    } else if has("tap") {
        ToolKind::Tap
    } else if has("ream") {
        ToolKind::Reamer
    } else if has("face") || has("shell") {
        ToolKind::FaceMill
    } else if has("t_slot") || has("tslot") || has("t-slot") {
        ToolKind::TSlotMill
    } else if has("slot") {
        ToolKind::SlotMill
    } else if has("bor") {
        ToolKind::BoringBar
    } else if has("engrav") && tip_angle > 0.0 {
        ToolKind::ChamferMill
    } else {
        ToolKind::EndMill
    }
}

/// Holder of the holder table that matches a CamCraft holder text ("SK40 Weldon 16 mm").
pub fn match_holder<'a>(entry: &str, holders: &'a [Holder]) -> Option<&'a Holder> {
    let lower = entry.to_lowercase();
    if lower.is_empty() {
        return None;
    }
    if let Some(exact) = holders.iter().find(|h| h.name.to_lowercase() == lower || h.id.to_lowercase() == lower) {
        return Some(exact);
    }
    let kind = if lower.contains("weldon") {
        HolderKind::Weldon
    } else if lower.contains("schrumpf") || lower.contains("shrink") {
        HolderKind::Shrink
    } else if lower.contains("hydro") || lower.contains("dehn") {
        HolderKind::Hydraulic
    } else if lower.contains("bohrfutter") || lower.contains("drill chuck") {
        HolderKind::DrillChuck
    } else if lower.contains("aufsteck") || lower.contains("shell") {
        HolderKind::ShellMill
    } else if lower.contains("gewinde") || lower.contains("tapping") {
        HolderKind::Tapping
    } else if lower.contains("er") {
        HolderKind::Collet
    } else {
        return None;
    };
    let numbers: Vec<String> = lower
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty() && *s != "40")
        .map(str::to_string)
        .collect();
    holders.iter().filter(|h| h.kind == kind).find(|h| {
        let hay = format!("{} {} {}", h.name, h.clamp, h.id).to_lowercase();
        numbers.iter().all(|n| hay.split(|c: char| !c.is_ascii_digit()).any(|part| part == n))
    })
}

/// Result of converting one CamCraft tool.
#[derive(Debug, Clone, PartialEq)]
pub struct Imported {
    pub tool: Tool,
    pub notes: Vec<String>,
}

/// Convert a CamCraft tool into a DeckelLink tool. `existing` is the current entry of the
/// same number (holder assignment, life limit and a measured length are kept).
pub fn to_tool(cam: &CamTool, holders: &[Holder], existing: Option<&Tool>) -> Result<Imported, String> {
    let number = cam.number.ok_or_else(|| format!("'{}': keine Werkzeugnummer erkennbar", cam.name))?;
    let d = &cam.definition;
    let mut notes = Vec::new();
    let corner_r = num(d, "corner_r").or_else(|| num(d, "nose_radius")).unwrap_or(0.0);
    let tip_angle = num(d, "tip_angle").unwrap_or(0.0);
    let kind = kind_of(&text(d, "kind"), corner_r, tip_angle);
    let mut tool = existing.cloned().unwrap_or_else(|| Tool::new(number));
    tool.number = number;
    tool.name = cam.name.split_once('|').map_or(cam.name.as_str(), |(_, rest)| rest).trim().to_string();
    tool.kind = kind.label().into();
    if let Some(v) = num(d, "diameter").filter(|v| *v > 0.0) {
        tool.diameter = v;
    }
    if let Some(v) = num(d, "shank_d").filter(|v| *v > 0.0) {
        tool.shank_d = v;
    }
    if let Some(v) = num(d, "flute_len").filter(|v| *v > 0.0) {
        tool.cut_length = v;
    }
    tool.corner_radius = corner_r.max(0.0);
    tool.tip_angle = if tip_angle > 0.0 { tip_angle } else { kind.default_tip_angle() };
    if let Some(v) = num(d, "flutes").filter(|v| *v >= 0.0) {
        #[allow(clippy::cast_possible_truncation)]
        let flutes = v.round() as i64;
        tool.flutes = flutes;
    }
    if let Some(v) = num(d, "feed").filter(|v| *v >= 0.0) {
        tool.feed = v;
    }
    if let Some(v) = num(d, "rpm").filter(|v| *v >= 0.0) {
        tool.speed = v;
    }
    tool.cutting_material = match text(d, "tool_material").to_lowercase().as_str() {
        "hss" | "hss-e" | "hsse" | "hss_e" => "HSS".into(),
        "carbide" | "vhm" | "hm" => "VHM".into(),
        "insert" | "inserts" => "HM-Wendeplatte".into(),
        _ => crate::cutting::default_cutting_material(kind).into(),
    };
    // stick-out: holder projection, else flute + shank length (whole tool)
    let holder = d.get("holder").filter(|h| h.is_object());
    let overall = match (num(d, "flute_len"), num(d, "shank_len")) {
        (Some(a), Some(b)) => Some(a + b),
        _ => None,
    };
    if let Some(projection) = holder.and_then(|h| num(h, "projection")).filter(|v| *v > 0.0) {
        tool.stick_out = projection;
    } else if let Some(total) = overall.filter(|v| *v > 0.0) {
        tool.stick_out = total;
    }
    if let Some(h) = holder {
        let entry = text(h, "entry");
        match match_holder(&entry, holders) {
            Some(found) => tool.holder_id = found.id.clone(),
            None if !entry.is_empty() => notes.push(format!("Halter '{entry}' nicht in der Haltertabelle")),
            None => {}
        }
    }
    let mut note_parts = Vec::new();
    for key in ["part_number", "vendor", "coating"] {
        let value = text(d, key);
        if !value.is_empty() {
            note_parts.push(value);
        }
    }
    let cam_notes = text(d, "notes");
    if !cam_notes.is_empty() {
        note_parts.push(cam_notes);
    }
    if !note_parts.is_empty() {
        tool.note = note_parts.join(" · ");
    }
    if kind == ToolKind::EndMill && !text(d, "kind").to_lowercase().contains("end") {
        notes.push(format!("Werkzeugart '{}' als Schaftfräser dargestellt", text(d, "kind")));
    }
    Ok(Imported { tool, notes })
}

/// Which CamCraft field takes the length measured at the control (gauge line to tip).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LengthTarget {
    /// `holder.projection` = measured length − `holder.gauge_len` (stick-out from the holder).
    #[default]
    ProjectionMinusGauge,
    /// `holder.projection` = measured length.
    Projection,
}

impl LengthTarget {
    pub const ALL: [LengthTarget; 2] = [LengthTarget::ProjectionMinusGauge, LengthTarget::Projection];

    pub fn value(self) -> &'static str {
        match self {
            LengthTarget::ProjectionMinusGauge => "projection_minus_gauge",
            LengthTarget::Projection => "projection",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            LengthTarget::ProjectionMinusGauge => "Halter-Auskragung = gemessene Länge − Messlänge (gauge_len)",
            LengthTarget::Projection => "Halter-Auskragung = gemessene Länge",
        }
    }

    pub fn parse(text: &str) -> LengthTarget {
        LengthTarget::ALL.into_iter().find(|t| t.value() == text).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WriteBackOptions {
    pub length: LengthTarget,
    /// Also write the diameter of the tool table.
    pub diameter: bool,
    /// Tools without holder data in CamCraft: add `holder` (entry, gauge_len, projection)
    /// from the holder assigned in DeckelLink.
    pub add_holder: bool,
}

/// One change of a write-back.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub number: i64,
    pub name: String,
    pub field: String,
    pub old: f64,
    pub new: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WriteBack {
    pub root: Value,
    pub changes: Vec<Change>,
    pub skipped: Vec<String>,
}

fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

fn set_number(map: &mut Map<String, Value>, key: &str, value: f64) {
    let value = round3(value);
    map.insert(key.to_string(), serde_json::Number::from_f64(value).map_or(Value::Null, Value::Number));
}

/// Build the CamCraft data with the lengths (and optionally diameters) of the tool table.
/// Tools without a measured length (L = 0) or without a holder in CamCraft stay unchanged.
pub fn write_back(file: &CamFile, tools: &[Tool], holders: &[Holder], options: WriteBackOptions) -> WriteBack {
    let mut root = file.root.clone();
    let mut changes = Vec::new();
    let mut skipped = Vec::new();
    let Some(items) = root.get_mut("tools").and_then(Value::as_array_mut) else {
        return WriteBack { root, changes, skipped };
    };
    for cam in &file.tools {
        let Some(number) = cam.number else { continue };
        let Some(tool) = tools.iter().find(|t| t.number == number) else { continue };
        let Some(definition) =
            items.get_mut(cam.index).and_then(|i| i.get_mut("definition")).and_then(Value::as_object_mut)
        else {
            continue;
        };
        let change = |field: &str, old: f64, new: f64| Change {
            number,
            name: cam.name.clone(),
            field: field.to_string(),
            old: round3(old),
            new: round3(new),
        };
        if options.diameter && tool.diameter > 0.0 {
            let old = definition.get("diameter").and_then(Value::as_f64).unwrap_or(0.0);
            if (old - tool.diameter).abs() > 0.0005 {
                changes.push(change("diameter", old, tool.diameter));
                set_number(definition, "diameter", tool.diameter);
            }
        }
        if tool.length <= 0.0 {
            continue;
        }
        let has_holder = definition.get("holder").is_some_and(Value::is_object);
        if !has_holder {
            let own = holders.iter().find(|h| h.id == tool.holder_id).filter(|_| options.add_holder);
            let Some(own) = own else {
                skipped.push(format!(
                    "T{number}: in CamCraft ohne Halterangaben – Länge nicht übertragen{}",
                    if options.add_holder { " (in DeckelLink kein Halter zugeordnet)" } else { "" }
                ));
                continue;
            };
            let mut added = Map::new();
            added.insert("entry".into(), Value::String(own.name.clone()));
            set_number(&mut added, "gauge_len", own.gauge_length);
            definition.insert("holder".into(), Value::Object(added));
            changes.push(change("holder.gauge_len (ergänzt)", 0.0, own.gauge_length));
        }
        let Some(holder) = definition.get_mut("holder").and_then(Value::as_object_mut) else { continue };
        let gauge = holder.get("gauge_len").and_then(Value::as_f64);
        let projection = match options.length {
            LengthTarget::Projection => Some(tool.length),
            LengthTarget::ProjectionMinusGauge => gauge.map(|g| tool.length - g),
        };
        let Some(projection) = projection.filter(|p| *p > 0.0) else {
            skipped.push(format!("T{number}: Messlänge (gauge_len) fehlt oder ist größer als L – nicht übertragen"));
            continue;
        };
        let old = holder.get("projection").and_then(Value::as_f64).unwrap_or(0.0);
        if (old - projection).abs() > 0.0005 {
            changes.push(change("holder.projection", old, projection));
            set_number(holder, "projection", projection);
        }
    }
    WriteBack { root, changes, skipped }
}

/// Stored link to the last imported CamCraft file.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Link {
    pub source: String,
    pub copy: String,
    pub imported_at: String,
    pub length_target: LengthTarget,
}

#[derive(Debug, Clone)]
pub struct CamStore {
    pub dir: PathBuf,
}

impl CamStore {
    pub fn new(root: &Path) -> Self {
        Self { dir: root.join(DIR) }
    }

    pub fn link(&self) -> Option<Link> {
        let text = fs::read_to_string(self.dir.join(LINK_FILE)).ok()?;
        let v: Value = serde_json::from_str(&text).ok()?;
        Some(Link {
            source: v.get("source")?.as_str()?.to_string(),
            copy: v.get("copy")?.as_str()?.to_string(),
            imported_at: v.get("imported_at").and_then(Value::as_str).unwrap_or_default().to_string(),
            length_target: LengthTarget::parse(v.get("length_target").and_then(Value::as_str).unwrap_or_default()),
        })
    }

    pub fn save_link(&self, link: &Link) -> Result<(), String> {
        fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let payload = json!({
            "schema_version": 1,
            "source": link.source,
            "copy": link.copy,
            "imported_at": link.imported_at,
            "length_target": link.length_target.value(),
        });
        let text = serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?;
        atomic_write(&self.dir.join(LINK_FILE), text.as_bytes(), true).map_err(|e| e.to_string())
    }

    /// Copy an imported file into the data folder and remember it.
    pub fn remember(&self, source: &Path, data: &[u8], now: &DateTime<FixedOffset>) -> Result<Link, String> {
        fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let stem = source.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "camcraft".into());
        let stem =
            format!("{}_import_{}", crate::library::library_stem(&stem, "camcraft"), now.format("%Y%m%d_%H%M%S"));
        let target = unique_path(&self.dir, &stem, ".camtools").map_err(|e| e.to_string())?;
        write_new_file(&target, data).map_err(|e| e.to_string())?;
        let link = Link {
            source: source.display().to_string(),
            copy: target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            imported_at: iso_seconds(now),
            length_target: self.link().map(|l| l.length_target).unwrap_or_default(),
        };
        self.save_link(&link)?;
        Ok(link)
    }

    /// The stored copy of the last import.
    pub fn load_copy(&self) -> Result<CamFile, String> {
        let link = self.link().ok_or("Noch keine CamCraft-Datei eingelesen.")?;
        let text = fs::read_to_string(self.dir.join(&link.copy)).map_err(|e| format!("Kopie nicht lesbar: {e}"))?;
        parse(&text)
    }
}

/// CamCraft JSON as text (two spaces like the CamCraft export).
pub fn to_text(root: &Value) -> Result<String, String> {
    serde_json::to_string_pretty(root).map(|t| t + "\n").map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::toolmodel::default_holders;

    const SAMPLE: &str = r#"{
  "format": "camcraft-tools",
  "tools": [
    {"definition": {"corner_r": 0.0, "diameter": 16.0, "flute_len": 63.0, "flutes": 4,
      "holder": {"entry": "SK40 Weldon 16 mm", "gauge_len": 63.0, "projection": 123.0},
      "kind": "end_mill", "notes": "T11641 = TT11641", "rpm": 500.0, "feed": 70.0,
      "shank_d": 16.0, "shank_len": 60.0, "tool_material": "hss", "part_number": "309287",
      "cutting_data": [{"feed": 218.4, "material": "aluminium_6061", "rpm": 1200.0}]},
     "name": "11641 | Schruppfraeser D16 Z4"},
    {"definition": {"corner_r": 0.0, "diameter": 20.0, "flute_len": 75.0, "flutes": 4, "kind": "end_mill",
      "shank_d": 20.0, "shank_len": 66.0, "tool_material": "hss"},
     "name": "12041 | Schruppfraeser D20"},
    {"definition": {"diameter": 6.0, "flute_len": 12.0, "kind": "taper", "tip_angle": 90.0, "tool_material": "carbide"},
     "name": "50631 | Fasenfraeser 90 Grad"}
  ],
  "units": "mm",
  "version": 4
}"#;

    #[test]
    fn import_and_write_back() {
        let file = parse(SAMPLE).unwrap();
        assert_eq!(
            file.tools.iter().map(|t| t.number).collect::<Vec<_>>(),
            vec![Some(11641), Some(12041), Some(50631)]
        );
        let holders = default_holders();
        let first = to_tool(&file.tools[0], &holders, None).unwrap();
        assert_eq!(first.tool.name, "Schruppfraeser D16 Z4");
        assert_eq!(first.tool.holder_id, "SK40-WD16");
        assert!((first.tool.stick_out - 123.0).abs() < 1e-9 && (first.tool.cut_length - 63.0).abs() < 1e-9);
        assert_eq!(first.tool.cutting_material, "HSS");
        assert!(first.tool.note.contains("309287") && first.tool.problems().is_empty(), "{:?}", first.tool.problems());
        let second = to_tool(&file.tools[1], &holders, None).unwrap().tool;
        assert!((second.stick_out - 141.0).abs() < 1e-9 && second.holder_id.is_empty());
        let third = to_tool(&file.tools[2], &holders, None).unwrap().tool;
        assert_eq!(ToolKind::from_text(&third.kind), ToolKind::ChamferMill);
        assert_eq!(third.cutting_material, "VHM");
        // measured lengths: T11641 L = 180.5 -> projection 117.5; T12041 has no holder in CamCraft
        let mut tools = vec![first.tool.clone(), second.clone()];
        tools[0].length = 180.5;
        tools[1].length = 200.0;
        let result = write_back(&file, &tools, &holders, WriteBackOptions::default());
        assert_eq!(result.changes.len(), 1);
        assert_eq!(result.changes[0].field, "holder.projection");
        assert!((result.changes[0].new - 117.5).abs() < 1e-9);
        assert_eq!(result.skipped.len(), 1);
        let text = to_text(&result.root).unwrap();
        let again = parse(&text).unwrap();
        assert_eq!(again.tools[0].definition["holder"]["projection"], json!(117.5));
        // untouched data and key order stay as exported
        assert_eq!(again.tools[0].definition["cutting_data"], file.tools[0].definition["cutting_data"]);
        let keys: Vec<&String> = again.root.as_object().unwrap().keys().collect();
        assert_eq!(keys, vec!["format", "tools", "units", "version"]);
        let direct = write_back(
            &file,
            &tools,
            &holders,
            WriteBackOptions { length: LengthTarget::Projection, diameter: true, add_holder: false },
        );
        assert!((direct.changes[0].new - 180.5).abs() < 1e-9);
        // missing holder data can be added from the DeckelLink holder table
        tools[1].holder_id = "SK40-WD20".into();
        let added = write_back(&file, &tools, &holders, WriteBackOptions { add_holder: true, ..Default::default() });
        assert!(added.skipped.is_empty(), "{:?}", added.skipped);
        assert_eq!(added.root["tools"][1]["definition"]["holder"]["gauge_len"], json!(63.0));
        assert_eq!(added.root["tools"][1]["definition"]["holder"]["projection"], json!(137.0));
        assert!(parse("{}").is_err() && parse("{\"format\": \"camcraft-tools\", \"units\": \"inch\"}").is_err());
    }

    #[test]
    fn store_keeps_a_copy() {
        let root = std::env::temp_dir().join(format!("deckellink-camcraft-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let now = DateTime::parse_from_rfc3339("2026-12-02T10:00:00+01:00").unwrap();
        let store = CamStore::new(&root);
        assert!(store.load_copy().is_err());
        let link = store.remember(Path::new("C:/CAM/tools.camtools"), SAMPLE.as_bytes(), &now).unwrap();
        assert_eq!(link.copy, "tools_import_20261202_100000.camtools");
        assert_eq!(store.load_copy().unwrap().tools.len(), 3);
        let _ = fs::remove_dir_all(&root);
    }
}
