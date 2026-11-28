//! Cutting data calculator with an own, editable table (`cutting_data.json`).
//!
//! The built-in rows are conservative textbook starting values, not manufacturer data. They
//! are meant to be replaced by the tool manufacturer's values and own experience.
//!
//! - spindle speed S = vc · 1000 / (π · D)
//! - feed F = fz · z · S (milling, drilling); taps: F = S · pitch
//! - for solid tools fz is given for Ø 10 mm and scaled with the diameter (factor D/10,
//!   limited to 0.3 … 2); indexable cutters use fz unchanged.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, FixedOffset};
use serde_json::{json, Value};

use crate::profilestore::backup_file;
use crate::storage::atomic_write;
use crate::toolmodel::ToolKind;

pub const CUTTING_FILE: &str = "cutting_data.json";
pub const CUTTING_MATERIALS: [&str; 3] = ["HSS", "VHM", "HM-Wendeplatte"];

/// Machining operation of a tool kind (row selection in the table).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Milling,
    Drilling,
    Tapping,
    Reaming,
}

impl Operation {
    pub const ALL: [Operation; 4] = [Operation::Milling, Operation::Drilling, Operation::Tapping, Operation::Reaming];

    pub fn value(self) -> &'static str {
        match self {
            Operation::Milling => "milling",
            Operation::Drilling => "drilling",
            Operation::Tapping => "tapping",
            Operation::Reaming => "reaming",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Operation::Milling => "Fräsen",
            Operation::Drilling => "Bohren",
            Operation::Tapping => "Gewindebohren",
            Operation::Reaming => "Reiben",
        }
    }

    pub fn parse(text: &str) -> Option<Operation> {
        Operation::ALL.into_iter().find(|o| o.value() == text)
    }

    pub fn of_kind(kind: ToolKind) -> Operation {
        match kind {
            ToolKind::Drill | ToolKind::CenterDrill | ToolKind::Countersink => Operation::Drilling,
            ToolKind::Tap => Operation::Tapping,
            ToolKind::Reamer | ToolKind::BoringBar => Operation::Reaming,
            _ => Operation::Milling,
        }
    }
}

/// Usual cutting material of a tool kind (default of new tools).
pub fn default_cutting_material(kind: ToolKind) -> &'static str {
    match kind {
        ToolKind::FaceMill | ToolKind::BoringBar => "HM-Wendeplatte",
        ToolKind::Drill | ToolKind::Tap | ToolKind::Countersink | ToolKind::CenterDrill => "HSS",
        _ => "VHM",
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CuttingRow {
    pub material: String,
    pub operation: Operation,
    pub cutting_material: String,
    /// Cutting speed m/min.
    pub vc: f64,
    /// Feed per tooth (per cutting edge) in mm, for Ø 10 mm with solid tools.
    pub fz: f64,
    pub note: String,
}

impl CuttingRow {
    fn to_json(&self) -> Value {
        json!({
            "material": self.material, "operation": self.operation.value(),
            "cutting_material": self.cutting_material, "vc": self.vc, "fz": self.fz, "note": self.note,
        })
    }

    fn from_json(value: &Value) -> Option<CuttingRow> {
        let text = |key: &str| value.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
        let num = |key: &str| value.get(key).and_then(Value::as_f64).filter(|v| v.is_finite()).unwrap_or(0.0);
        Some(CuttingRow {
            material: text("material"),
            operation: Operation::parse(&text("operation"))?,
            cutting_material: text("cutting_material"),
            vc: num("vc"),
            fz: num("fz"),
            note: text("note"),
        })
    }

    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.material.trim().is_empty() {
            out.push("Zeile ohne Werkstoff".into());
        }
        if !(self.vc > 0.0 && self.vc <= 2000.0) {
            out.push(format!("{}: vc {} ist unplausibel", self.material, self.vc));
        }
        if self.fz < 0.0 || self.fz > 5.0 {
            out.push(format!("{}: fz {} ist unplausibel", self.material, self.fz));
        }
        out
    }
}

fn row(material: &str, operation: Operation, cutting_material: &str, vc: f64, fz: f64) -> CuttingRow {
    CuttingRow {
        material: material.into(),
        operation,
        cutting_material: cutting_material.into(),
        vc,
        fz,
        note: "Startwert – an Herstellerangaben anpassen".into(),
    }
}

/// Built-in starting values (conservative, to be adapted).
pub fn default_rows() -> Vec<CuttingRow> {
    use Operation::{Drilling, Milling, Reaming, Tapping};
    // material, milling HSS, milling VHM, milling inserts, drilling HSS, drilling VHM, tapping HSS, reaming
    let table: [(&str, [(f64, f64); 7]); 6] = [
        (
            "Baustahl",
            [(25.0, 0.04), (100.0, 0.05), (180.0, 0.12), (25.0, 0.10), (80.0, 0.12), (10.0, 0.0), (8.0, 0.10)],
        ),
        (
            "Vergütungsstahl",
            [(18.0, 0.03), (70.0, 0.04), (140.0, 0.10), (18.0, 0.08), (60.0, 0.10), (6.0, 0.0), (6.0, 0.08)],
        ),
        ("Edelstahl", [(12.0, 0.03), (50.0, 0.03), (100.0, 0.10), (10.0, 0.06), (40.0, 0.08), (4.0, 0.0), (4.0, 0.06)]),
        ("Grauguss", [(20.0, 0.05), (90.0, 0.06), (150.0, 0.15), (20.0, 0.12), (70.0, 0.15), (8.0, 0.0), (8.0, 0.12)]),
        (
            "Aluminium",
            [(100.0, 0.06), (300.0, 0.08), (500.0, 0.15), (60.0, 0.15), (150.0, 0.18), (20.0, 0.0), (15.0, 0.15)],
        ),
        (
            "Messing",
            [(50.0, 0.05), (150.0, 0.06), (250.0, 0.12), (40.0, 0.12), (100.0, 0.15), (15.0, 0.0), (12.0, 0.12)],
        ),
    ];
    let mut rows = Vec::new();
    for (material, [mill_hss, mill_vhm, mill_hm, drill_hss, drill_vhm, tap, ream]) in table {
        rows.push(row(material, Milling, "HSS", mill_hss.0, mill_hss.1));
        rows.push(row(material, Milling, "VHM", mill_vhm.0, mill_vhm.1));
        rows.push(row(material, Milling, "HM-Wendeplatte", mill_hm.0, mill_hm.1));
        rows.push(row(material, Drilling, "HSS", drill_hss.0, drill_hss.1));
        rows.push(row(material, Drilling, "VHM", drill_vhm.0, drill_vhm.1));
        rows.push(row(material, Tapping, "HSS", tap.0, tap.1));
        rows.push(row(material, Reaming, "VHM", ream.0, ream.1));
    }
    rows
}

/// Coarse metric thread pitch (ISO) of a nominal diameter, if it is a standard size.
pub fn metric_coarse_pitch(diameter: f64) -> Option<f64> {
    const TABLE: [(f64, f64); 13] = [
        (2.0, 0.4),
        (2.5, 0.45),
        (3.0, 0.5),
        (4.0, 0.7),
        (5.0, 0.8),
        (6.0, 1.0),
        (8.0, 1.25),
        (10.0, 1.5),
        (12.0, 1.75),
        (14.0, 2.0),
        (16.0, 2.0),
        (20.0, 2.5),
        (24.0, 3.0),
    ];
    TABLE.iter().find(|(d, _)| (d - diameter).abs() < 1e-6).map(|(_, p)| *p)
}

/// Result of the calculator.
#[derive(Debug, Clone, PartialEq)]
pub struct CuttingResult {
    pub speed: f64,
    pub feed: f64,
    /// Feed per tooth actually used (after diameter scaling).
    pub fz: f64,
    pub explanation: String,
}

/// S and F for a tool from a table row. `pitch` is used for taps.
pub fn calculate(row: &CuttingRow, diameter: f64, flutes: i64, indexable: bool, pitch: f64) -> Option<CuttingResult> {
    if diameter.is_nan() || diameter <= 0.0 || row.vc.is_nan() || row.vc <= 0.0 {
        return None;
    }
    let speed = (row.vc * 1000.0 / (std::f64::consts::PI * diameter)).round();
    if row.operation == Operation::Tapping {
        if pitch.is_nan() || pitch <= 0.0 {
            return None;
        }
        return Some(CuttingResult {
            speed,
            feed: (speed * pitch * 10.0).round() / 10.0,
            fz: 0.0,
            explanation: format!("S = vc·1000/(π·D), F = S · Steigung {pitch} mm"),
        });
    }
    #[allow(clippy::cast_precision_loss)]
    let z = flutes.max(1) as f64;
    let fz = if indexable { row.fz } else { row.fz * (diameter / 10.0).clamp(0.3, 2.0) };
    Some(CuttingResult {
        speed,
        feed: (fz * z * speed).round(),
        fz,
        explanation: if indexable {
            "S = vc·1000/(π·D), F = fz · z · S".into()
        } else {
            "S = vc·1000/(π·D), F = fz · z · S (fz für Ø10 mit D/10 skaliert)".into()
        },
    })
}

#[derive(Debug, Clone)]
pub struct CuttingTable {
    pub path: PathBuf,
    pub backup_dir: Option<PathBuf>,
    pub rows: Vec<CuttingRow>,
    pub problems: Vec<String>,
    /// True while the built-in starting values are shown (file does not exist).
    pub templates: bool,
}

impl CuttingTable {
    pub fn new(path: &Path, backup_dir: Option<&Path>) -> Self {
        Self {
            path: path.to_path_buf(),
            backup_dir: backup_dir.map(Path::to_path_buf),
            rows: Vec::new(),
            problems: Vec::new(),
            templates: false,
        }
    }

    pub fn load(&mut self) {
        self.problems.clear();
        self.templates = false;
        if !self.path.is_file() {
            self.rows = default_rows();
            self.templates = true;
            return;
        }
        self.rows.clear();
        let parsed = fs::read_to_string(&self.path)
            .map_err(|e| e.to_string())
            .and_then(|text| serde_json::from_str::<Value>(&text).map_err(|e| e.to_string()));
        match parsed {
            Ok(data) => {
                for item in data.get("rows").and_then(Value::as_array).into_iter().flatten() {
                    match CuttingRow::from_json(item) {
                        Some(r) => self.rows.push(r),
                        None => self.problems.push("Zeile mit unbekannter Bearbeitung übersprungen".into()),
                    }
                }
            }
            Err(err) => {
                self.problems.push(format!("Schnittdatentabelle nicht lesbar: {err}"));
                self.rows = default_rows();
                self.templates = true;
            }
        }
    }

    pub fn save(&mut self, rows: &[CuttingRow], now: &DateTime<FixedOffset>) -> Result<(), String> {
        let problems: Vec<String> = rows.iter().flat_map(CuttingRow::problems).collect();
        if !problems.is_empty() {
            return Err(problems.join("; "));
        }
        if self.path.is_file() {
            if let Some(dir) = &self.backup_dir {
                backup_file(dir, &self.path, now).map_err(|e| format!("Sicherung fehlgeschlagen: {e}"))?;
            }
        }
        let payload = json!({
            "schema_version": 1,
            "note": "Eigene Schnittwerte; Startwerte ohne Gewähr",
            "rows": rows.iter().map(CuttingRow::to_json).collect::<Vec<_>>(),
        });
        let text = serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?;
        atomic_write(&self.path, text.as_bytes(), true).map_err(|e| e.to_string())?;
        self.rows = rows.to_vec();
        self.templates = false;
        Ok(())
    }

    /// Materials in table order (unique).
    pub fn materials(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for r in &self.rows {
            if !out.contains(&r.material) {
                out.push(r.material.clone());
            }
        }
        out
    }

    /// Row for a material, operation and cutting material (falls back to any cutting
    /// material of the operation).
    pub fn find(&self, material: &str, operation: Operation, cutting_material: &str) -> Option<&CuttingRow> {
        let same = |r: &&CuttingRow| r.material == material && r.operation == operation;
        self.rows
            .iter()
            .filter(same)
            .find(|r| r.cutting_material == cutting_material)
            .or_else(|| self.rows.iter().find(same))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calculator_and_table() {
        let rows = default_rows();
        assert!(rows.iter().all(|r| r.problems().is_empty()));
        let root = std::env::temp_dir().join(format!("deckellink-cutting-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let now = DateTime::parse_from_rfc3339("2026-11-28T12:00:00+01:00").unwrap();
        let mut table = CuttingTable::new(&root.join(CUTTING_FILE), Some(&root.join("backups")));
        table.load();
        assert!(table.templates && table.materials().len() == 6);
        let mill = table.find("Baustahl", Operation::Milling, "VHM").unwrap().clone();
        // vc 100, D 10: S = 3183; fz 0.05 * 4 * 3183 = 637
        let result = calculate(&mill, 10.0, 4, false, 0.0).unwrap();
        assert!((result.speed - 3183.0).abs() < 1e-9 && (result.feed - 637.0).abs() < 1e-9);
        // fz scaled with the diameter: D 5 -> fz 0.025
        assert!((calculate(&mill, 5.0, 4, false, 0.0).unwrap().fz - 0.025).abs() < 1e-12);
        let tap = table.find("Baustahl", Operation::Tapping, "VHM").unwrap().clone();
        let result = calculate(&tap, 10.0, 3, false, metric_coarse_pitch(10.0).unwrap()).unwrap();
        assert!((result.feed - result.speed * 1.5).abs() < 0.1);
        assert!(calculate(&tap, 10.0, 3, false, 0.0).is_none());
        let mut rows = table.rows.clone();
        rows[0].vc = 30.0;
        table.save(&rows, &now).unwrap();
        rows[0].vc = 0.0;
        assert!(table.save(&rows, &now).is_err());
        let mut reloaded = CuttingTable::new(&root.join(CUTTING_FILE), None);
        reloaded.load();
        assert!(!reloaded.templates && (reloaded.rows[0].vc - 30.0).abs() < 1e-9);
        let _ = fs::remove_dir_all(&root);
    }
}
