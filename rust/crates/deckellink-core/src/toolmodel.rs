//! Tool kinds, tool holders (SK40) and the geometry for the 3D display of the tool
//! management.
//!
//! Tools and holders are drawn as solids of revolution. Coordinates of a profile: `z` along
//! the spindle axis in mm, positive towards the workpiece; `r` = radius in mm.
//!
//! - holder: `z = 0` is the gauge line of the steep taper (taper gauge diameter), the
//!   holder nose face is at `z = gauge_length`;
//! - tool: `z = 0` is the holder nose face, the tool tip is at `z = stick_out`.
//!
//! Only the SK40 steep taper itself is standardised (7:24, gauge diameter 44.45 mm). All
//! other holder dimensions are typical values of common designs and are meant to be
//! adapted to the holders actually in use; the display is schematic.

use std::f64::consts::PI;
use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, FixedOffset};
use serde_json::{json, Value};

use crate::profilestore::backup_file;
use crate::storage::atomic_write;

pub const HOLDERS_FILE: &str = "holders.json";
/// SK40 steep taper: gauge diameter (mm) and taper 7:24 (on the diameter).
pub const SK40_GAUGE_D: f64 = 44.45;
pub const SK40_TAPER: f64 = 7.0 / 24.0;
/// Displayed taper length above the gauge line (schematic).
pub const SK40_TAPER_LENGTH: f64 = 68.4;

/// Profile point (axial position, radius).
pub type ProfilePoint = (f64, f64);

/// Part of a drawn tool assembly (for colours).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Holder,
    Shank,
    Cutting,
}

/// Common tool kinds of a milling machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolKind {
    EndMill,
    BallMill,
    TorusMill,
    ChamferMill,
    FaceMill,
    SlotMill,
    TSlotMill,
    ThreadMill,
    Drill,
    CenterDrill,
    Countersink,
    Tap,
    Reamer,
    BoringBar,
}

impl ToolKind {
    pub const ALL: [ToolKind; 14] = [
        ToolKind::EndMill,
        ToolKind::BallMill,
        ToolKind::TorusMill,
        ToolKind::ChamferMill,
        ToolKind::FaceMill,
        ToolKind::SlotMill,
        ToolKind::TSlotMill,
        ToolKind::ThreadMill,
        ToolKind::Drill,
        ToolKind::CenterDrill,
        ToolKind::Countersink,
        ToolKind::Tap,
        ToolKind::Reamer,
        ToolKind::BoringBar,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ToolKind::EndMill => "Schaftfräser",
            ToolKind::BallMill => "Radiusfräser (Kugel)",
            ToolKind::TorusMill => "Torusfräser (Eckenradius)",
            ToolKind::ChamferMill => "Fasenfräser",
            ToolKind::FaceMill => "Planfräser / Messerkopf",
            ToolKind::SlotMill => "Nutenfräser",
            ToolKind::TSlotMill => "T-Nutenfräser",
            ToolKind::ThreadMill => "Gewindefräser",
            ToolKind::Drill => "Spiralbohrer",
            ToolKind::CenterDrill => "NC-Anbohrer / Zentrierer",
            ToolKind::Countersink => "Senker",
            ToolKind::Tap => "Gewindebohrer",
            ToolKind::Reamer => "Reibahle",
            ToolKind::BoringBar => "Ausdrehkopf",
        }
    }

    /// Kind from the stored text (also the short texts of older tool tables).
    pub fn from_text(text: &str) -> ToolKind {
        let lower = text.trim().to_lowercase();
        if let Some(kind) = ToolKind::ALL.into_iter().find(|k| k.label().to_lowercase() == lower) {
            return kind;
        }
        let has = |needle: &str| lower.contains(needle);
        if has("t-nut") {
            ToolKind::TSlotMill
        } else if has("gewindefr") {
            ToolKind::ThreadMill
        } else if has("gewinde") {
            ToolKind::Tap
        } else if has("anbohr") || has("zentrier") {
            ToolKind::CenterDrill
        } else if has("bohr") {
            ToolKind::Drill
        } else if has("senk") {
            ToolKind::Countersink
        } else if has("reib") {
            ToolKind::Reamer
        } else if has("ausdreh") {
            ToolKind::BoringBar
        } else if has("kugel") || has("radius") {
            ToolKind::BallMill
        } else if has("torus") {
            ToolKind::TorusMill
        } else if has("fase") {
            ToolKind::ChamferMill
        } else if has("plan") || has("messerkopf") {
            ToolKind::FaceMill
        } else if has("nut") {
            ToolKind::SlotMill
        } else {
            ToolKind::EndMill
        }
    }

    /// Point angle in degrees used when none is given.
    pub fn default_tip_angle(self) -> f64 {
        match self {
            ToolKind::Drill => 118.0,
            ToolKind::CenterDrill | ToolKind::Countersink | ToolKind::ChamferMill => 90.0,
            _ => 0.0,
        }
    }

    /// Flutes are drawn as a helix (milling cutters, drills) or as rings (taps, thread mills).
    pub fn threaded(self) -> bool {
        matches!(self, ToolKind::Tap | ToolKind::ThreadMill)
    }
}

/// Geometry of a tool (mm, degrees).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToolGeometry {
    pub diameter: f64,
    pub cut_length: f64,
    pub stick_out: f64,
    pub shank_d: f64,
    pub corner_radius: f64,
    pub tip_angle: f64,
}

/// Profile of a tool from the holder nose (z = 0) to the tip; each segment is tagged with
/// the part it belongs to (shank or cutting part).
pub fn tool_profile(kind: ToolKind, g: &ToolGeometry) -> Vec<(ProfilePoint, Part)> {
    let r = (g.diameter / 2.0).max(0.1);
    let shank = (g.shank_d / 2.0).max(0.1);
    let length = g.stick_out.max(1.0);
    let cut = g.cut_length.clamp(0.5, length);
    let cut_start = length - cut;
    let angle = if g.tip_angle > 0.0 { g.tip_angle } else { kind.default_tip_angle() };
    let cone_height = |radius: f64, angle: f64| {
        let half = (angle.clamp(30.0, 175.0) / 2.0).to_radians();
        radius / half.tan()
    };
    let mut points: Vec<(ProfilePoint, Part)> = vec![((0.0, 0.0), Part::Shank), ((0.0, shank), Part::Shank)];
    let mut push = |z: f64, radius: f64, part: Part| points.push(((z, radius.max(0.0)), part));
    match kind {
        ToolKind::FaceMill => {
            // cutter body (chip pockets and inserts are added by the display), bore at the bottom
            let bore = (shank * 0.55).min(r * 0.4);
            push(cut_start, shank, Part::Shank);
            push(cut_start, r, Part::Cutting);
            push(length - cut * 0.3, r, Part::Cutting);
            push(length, r, Part::Cutting);
            push(length, bore, Part::Cutting);
            push(length - cut * 0.3, bore, Part::Cutting);
            push(length - cut * 0.3, 0.0, Part::Cutting);
        }
        ToolKind::TSlotMill | ToolKind::BoringBar => {
            // thin neck, disc / head at the end
            let neck = (shank * 0.6).min(r * 0.6).max(0.5);
            push(cut_start * 0.4, shank, Part::Shank);
            push(cut_start * 0.4, neck, Part::Shank);
            push(cut_start, neck, Part::Shank);
            push(cut_start, r, Part::Cutting);
            push(length, r, Part::Cutting);
            push(length, 0.0, Part::Cutting);
        }
        ToolKind::Drill | ToolKind::CenterDrill | ToolKind::Countersink | ToolKind::ChamferMill => {
            let tip = cone_height(r, angle).min(cut);
            push(cut_start, shank, Part::Shank);
            push(cut_start, r, Part::Cutting);
            push(length - tip, r, Part::Cutting);
            let tip_r = if kind == ToolKind::ChamferMill { (r * 0.15).max(0.2) } else { 0.0 };
            push(length, tip_r, Part::Cutting);
            push(length, 0.0, Part::Cutting);
        }
        ToolKind::BallMill => {
            push(cut_start, shank, Part::Shank);
            push(cut_start, r, Part::Cutting);
            push(length - r, r, Part::Cutting);
            for step in 1..=8 {
                let a = f64::from(step) / 8.0 * PI / 2.0;
                push(length - r + r * a.sin(), r * a.cos(), Part::Cutting);
            }
        }
        ToolKind::TorusMill => {
            let rc = g.corner_radius.clamp(0.0, r);
            push(cut_start, shank, Part::Shank);
            push(cut_start, r, Part::Cutting);
            push(length - rc, r, Part::Cutting);
            for step in 1..=6 {
                let a = f64::from(step) / 6.0 * PI / 2.0;
                push(length - rc + rc * a.sin(), r - rc + rc * a.cos(), Part::Cutting);
            }
            push(length, 0.0, Part::Cutting);
        }
        ToolKind::ThreadMill => {
            // thread milling head with a relieved neck above it, flat end
            let neck = (r * 0.65).min(shank).max(0.3);
            let neck_start = (cut_start - (r * 4.0).min(cut_start * 0.6)).max(0.0);
            push(neck_start, shank, Part::Shank);
            push(neck_start, neck, Part::Shank);
            push(cut_start, neck, Part::Shank);
            push(cut_start, r, Part::Cutting);
            push(length - r * 0.1, r, Part::Cutting);
            push(length, r * 0.85, Part::Cutting);
            push(length, 0.0, Part::Cutting);
        }
        ToolKind::Tap | ToolKind::Reamer => {
            let chamfer = (r * 0.4).min(cut * 0.2);
            push(cut_start, shank, Part::Shank);
            push(cut_start, r, Part::Cutting);
            push(length - chamfer, r, Part::Cutting);
            push(length, r * 0.6, Part::Cutting);
            push(length, 0.0, Part::Cutting);
        }
        ToolKind::EndMill | ToolKind::SlotMill => {
            push(cut_start, shank, Part::Shank);
            push(cut_start, r, Part::Cutting);
            push(length, r, Part::Cutting);
            push(length, 0.0, Part::Cutting);
        }
    }
    points
}

/// Holder designs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HolderKind {
    Collet,
    Weldon,
    Hydraulic,
    Shrink,
    ShellMill,
    DrillChuck,
    Tapping,
}

impl HolderKind {
    pub const ALL: [HolderKind; 7] = [
        HolderKind::Collet,
        HolderKind::Weldon,
        HolderKind::Hydraulic,
        HolderKind::Shrink,
        HolderKind::ShellMill,
        HolderKind::DrillChuck,
        HolderKind::Tapping,
    ];

    pub fn value(self) -> &'static str {
        match self {
            HolderKind::Collet => "collet",
            HolderKind::Weldon => "weldon",
            HolderKind::Hydraulic => "hydraulic",
            HolderKind::Shrink => "shrink",
            HolderKind::ShellMill => "shell_mill",
            HolderKind::DrillChuck => "drill_chuck",
            HolderKind::Tapping => "tapping",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            HolderKind::Collet => "Spannzangenfutter",
            HolderKind::Weldon => "Weldon-Aufnahme (Flächenspann)",
            HolderKind::Hydraulic => "Hydro-Dehnspannfutter",
            HolderKind::Shrink => "Schrumpffutter",
            HolderKind::ShellMill => "Aufsteckfräserdorn",
            HolderKind::DrillChuck => "Bohrfutter",
            HolderKind::Tapping => "Gewindeschneidfutter",
        }
    }

    fn parse(text: &str) -> HolderKind {
        HolderKind::ALL.into_iter().find(|k| k.value() == text).unwrap_or(HolderKind::Collet)
    }
}

/// Tool holder (all dimensions in mm, adaptable).
#[derive(Debug, Clone, PartialEq)]
pub struct Holder {
    pub id: String,
    pub name: String,
    pub kind: HolderKind,
    /// Gauge line (taper gauge diameter) to the nose face.
    pub gauge_length: f64,
    pub body_d: f64,
    pub nose_d: f64,
    /// Clamping range or size as text (e.g. "ER32, 2-20 mm").
    pub clamp: String,
    pub note: String,
}

impl Holder {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "kind": self.kind.value(),
            "gauge_length": self.gauge_length,
            "body_d": self.body_d,
            "nose_d": self.nose_d,
            "clamp": self.clamp,
            "note": self.note,
        })
    }

    fn from_json(value: &Value) -> Option<Holder> {
        let text = |key: &str| value.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
        let number = |key: &str, default: f64| {
            value.get(key).and_then(Value::as_f64).filter(|v| v.is_finite()).unwrap_or(default)
        };
        let id = text("id");
        if id.is_empty() {
            return None;
        }
        Some(Holder {
            name: text("name"),
            kind: HolderKind::parse(&text("kind")),
            gauge_length: number("gauge_length", 70.0),
            body_d: number("body_d", 50.0),
            nose_d: number("nose_d", 40.0),
            clamp: text("clamp"),
            note: text("note"),
            id,
        })
    }

    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        let name = if self.name.is_empty() { self.id.as_str() } else { self.name.as_str() };
        if self.id.trim().is_empty() {
            out.push("Halter ohne Kennung".into());
        }
        for (label, value, max) in [
            ("Ausspannlänge A", self.gauge_length, 400.0),
            ("Körper-Ø", self.body_d, 300.0),
            ("Nasen-Ø", self.nose_d, 300.0),
        ] {
            if !value.is_finite() || value <= 0.0 || value > max {
                out.push(format!("{name}: {label} {value} ist unplausibel"));
            }
        }
        out
    }
}

fn holder(id: &str, name: &str, kind: HolderKind, gauge_length: f64, body_d: f64, nose_d: f64, clamp: &str) -> Holder {
    Holder {
        id: id.into(),
        name: name.into(),
        kind,
        gauge_length,
        body_d,
        nose_d,
        clamp: clamp.into(),
        note: "Vorlage mit typischen Maßen - an den eigenen Halter anpassen".into(),
    }
}

/// Built-in SK40 holder templates (typical dimensions, to be adapted).
pub fn default_holders() -> Vec<Holder> {
    vec![
        holder(
            "SK40-ER32-70",
            "SK40 Spannzangenfutter ER32 A70",
            HolderKind::Collet,
            70.0,
            50.0,
            50.0,
            "ER32, 2-20 mm",
        ),
        holder(
            "SK40-ER40-70",
            "SK40 Spannzangenfutter ER40 A70",
            HolderKind::Collet,
            70.0,
            63.0,
            63.0,
            "ER40, 3-26 mm",
        ),
        holder(
            "SK40-ER25-100",
            "SK40 Spannzangenfutter ER25 A100",
            HolderKind::Collet,
            100.0,
            42.0,
            42.0,
            "ER25, 1-16 mm",
        ),
        holder("SK40-WD6", "SK40 Weldon Ø6", HolderKind::Weldon, 50.0, 25.0, 25.0, "Ø6 mm"),
        holder("SK40-WD12", "SK40 Weldon Ø12", HolderKind::Weldon, 63.0, 42.0, 42.0, "Ø12 mm"),
        holder("SK40-WD16", "SK40 Weldon Ø16", HolderKind::Weldon, 63.0, 48.0, 48.0, "Ø16 mm"),
        holder("SK40-WD20", "SK40 Weldon Ø20", HolderKind::Weldon, 63.0, 52.0, 52.0, "Ø20 mm"),
        holder("SK40-WD32", "SK40 Weldon Ø32", HolderKind::Weldon, 100.0, 72.0, 72.0, "Ø32 mm"),
        holder("SK40-HD12", "SK40 Hydro-Dehnspannfutter Ø12", HolderKind::Hydraulic, 80.0, 50.0, 32.0, "Ø12 mm"),
        holder("SK40-SF10", "SK40 Schrumpffutter Ø10", HolderKind::Shrink, 80.0, 32.0, 24.0, "Ø10 mm"),
        holder("SK40-AF22", "SK40 Aufsteckfräserdorn Ø22", HolderKind::ShellMill, 50.0, 48.0, 48.0, "Aufnahme Ø22 mm"),
        holder("SK40-AF27", "SK40 Aufsteckfräserdorn Ø27", HolderKind::ShellMill, 55.0, 60.0, 60.0, "Aufnahme Ø27 mm"),
        holder("SK40-BF16", "SK40 Bohrfutter 1-16", HolderKind::DrillChuck, 110.0, 50.0, 50.0, "1-16 mm"),
        holder("SK40-GS-M3M12", "SK40 Gewindeschneidfutter M3-M12", HolderKind::Tapping, 90.0, 45.0, 35.0, "M3-M12"),
    ]
}

/// Profile of a holder from the top of the pull stud to the nose face (z = gauge_length).
pub fn holder_profile(h: &Holder) -> Vec<ProfilePoint> {
    let gauge_r = SK40_GAUGE_D / 2.0;
    let small_r = (SK40_GAUGE_D - SK40_TAPER_LENGTH * SK40_TAPER) / 2.0;
    let top = -SK40_TAPER_LENGTH;
    let a = h.gauge_length.max(20.0);
    let body_r = (h.body_d / 2.0).max(5.0);
    let nose_r = (h.nose_d / 2.0).max(3.0).min(body_r.max(3.0));
    // flange (schematic): starts a little below the gauge line, with a V-groove
    let flange_r = 63.0 / 2.0;
    let flange_top: f64 = 3.2;
    let flange_bottom = (flange_top + 15.9).min(a - 2.0);
    let mut p: Vec<ProfilePoint> = vec![
        (top - 26.0, 0.0),
        (top - 26.0, 7.5),
        (top - 20.0, 9.5),
        (top - 14.0, 9.5),
        (top - 14.0, 7.0),
        (top, 8.5),
        (top, small_r),
        (0.0, gauge_r),
        (flange_top, gauge_r),
        (flange_top, flange_r),
        (flange_top + 5.0, flange_r),
        (flange_top + 8.0, flange_r - 3.5),
        (flange_top + 11.0, flange_r),
        (flange_bottom, flange_r),
        (flange_bottom, body_r),
    ];
    let body_end = match h.kind {
        HolderKind::Hydraulic | HolderKind::Shrink | HolderKind::Tapping => flange_bottom + (a - flange_bottom) * 0.4,
        _ => a - (a - flange_bottom) * 0.15,
    };
    p.push((body_end.max(flange_bottom), body_r));
    p.push((a, nose_r));
    p.push((a, 0.0));
    p
}

/// Tool length from the gauge line: holder gauge length + tool stick-out (computed).
pub fn computed_length(holder: Option<&Holder>, stick_out: f64) -> Option<f64> {
    holder.map(|h| h.gauge_length + stick_out)
}

#[derive(Debug, Clone)]
pub struct HolderTable {
    pub path: PathBuf,
    pub backup_dir: Option<PathBuf>,
    pub holders: Vec<Holder>,
    pub problems: Vec<String>,
    /// True when the file did not exist and the templates are shown.
    pub templates: bool,
}

impl HolderTable {
    pub fn new(path: &Path, backup_dir: Option<&Path>) -> Self {
        Self {
            path: path.to_path_buf(),
            backup_dir: backup_dir.map(Path::to_path_buf),
            holders: Vec::new(),
            problems: Vec::new(),
            templates: false,
        }
    }

    pub fn load(&mut self) -> &[Holder] {
        self.problems.clear();
        self.templates = false;
        if !self.path.is_file() {
            self.holders = default_holders();
            self.templates = true;
            return &self.holders;
        }
        self.holders.clear();
        let parsed = fs::read_to_string(&self.path)
            .map_err(|e| e.to_string())
            .and_then(|text| serde_json::from_str::<Value>(&text).map_err(|e| e.to_string()));
        match parsed {
            Ok(data) => {
                for item in data.get("holders").and_then(Value::as_array).into_iter().flatten() {
                    match Holder::from_json(item) {
                        Some(h) => self.holders.push(h),
                        None => self.problems.push("Halter ohne Kennung übersprungen".into()),
                    }
                }
            }
            Err(err) => {
                self.problems.push(format!("Haltertabelle nicht lesbar: {err}"));
                self.holders = default_holders();
                self.templates = true;
            }
        }
        &self.holders
    }

    pub fn save(&mut self, holders: &[Holder], now: &DateTime<FixedOffset>) -> Result<(), String> {
        let mut problems: Vec<String> = holders.iter().flat_map(Holder::problems).collect();
        let ids: Vec<&str> = holders.iter().map(|h| h.id.as_str()).collect();
        let mut duplicates: Vec<&str> =
            ids.iter().copied().filter(|id| ids.iter().filter(|o| *o == id).count() > 1).collect();
        duplicates.sort_unstable();
        duplicates.dedup();
        if !duplicates.is_empty() {
            problems.push(format!("Doppelte Halter-Kennungen: {}", duplicates.join(", ")));
        }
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
            "note": "Haltermaße: typische Werte bzw. eigene Angaben - Darstellung schematisch",
            "holders": holders.iter().map(Holder::to_json).collect::<Vec<_>>(),
        });
        let text = serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?;
        atomic_write(&self.path, text.as_bytes(), true).map_err(|e| e.to_string())?;
        self.holders = holders.to_vec();
        self.templates = false;
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<&Holder> {
        self.holders.iter().find(|h| h.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_profiles_and_holders() {
        assert_eq!(ToolKind::from_text("Fräser"), ToolKind::EndMill);
        assert_eq!(ToolKind::from_text("Bohrer"), ToolKind::Drill);
        assert_eq!(ToolKind::from_text("Gewinde"), ToolKind::Tap);
        assert_eq!(ToolKind::from_text("Radiusfräser (Kugel)"), ToolKind::BallMill);
        let g = ToolGeometry {
            diameter: 10.0,
            cut_length: 22.0,
            stick_out: 40.0,
            shank_d: 10.0,
            corner_radius: 1.0,
            tip_angle: 0.0,
        };
        for kind in ToolKind::ALL {
            let profile = tool_profile(kind, &g);
            assert!(profile.len() >= 4, "{kind:?}");
            let max_z = profile.iter().map(|((z, _), _)| *z).fold(0.0_f64, f64::max);
            assert!((max_z - 40.0).abs() < 1e-9, "{kind:?} ends at the tip");
            assert!(profile.iter().all(|((z, r), _)| z.is_finite() && r.is_finite() && *r >= 0.0));
        }
        let holders = default_holders();
        assert!(holders.len() >= 10 && holders.iter().all(|h| h.problems().is_empty()));
        let profile = holder_profile(&holders[0]);
        assert!(profile.iter().any(|(z, r)| *z == 0.0 && (*r - SK40_GAUGE_D / 2.0).abs() < 1e-9));
        assert_eq!(profile.last().map(|p| p.0), Some(70.0));
        assert_eq!(computed_length(Some(&holders[0]), 40.0), Some(110.0));
    }

    #[test]
    fn holder_table_templates_save_and_backup() {
        let root = std::env::temp_dir().join(format!("deckellink-holders-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let now = DateTime::parse_from_rfc3339("2026-11-28T12:00:00+01:00").unwrap();
        let mut table = HolderTable::new(&root.join(HOLDERS_FILE), Some(&root.join("backups")));
        assert!(table.load().len() >= 10 && table.templates);
        let mut holders = table.holders.clone();
        holders[0].gauge_length = 72.5;
        table.save(&holders, &now).unwrap();
        holders.push(holders[0].clone());
        assert!(table.save(&holders, &now).unwrap_err().contains("Doppelte Halter-Kennungen"));
        holders.pop();
        table.save(&holders, &now).unwrap();
        let mut reloaded = HolderTable::new(&root.join(HOLDERS_FILE), None);
        reloaded.load();
        assert!(!reloaded.templates);
        assert!((reloaded.holders[0].gauge_length - 72.5).abs() < 1e-9);
        assert_eq!(root.join("backups").read_dir().unwrap().count(), 1);
        let _ = fs::remove_dir_all(&root);
    }
}
