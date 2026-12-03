//! Tool kinds of the tool table (labels of the tool management and the CamCraft import).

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_from_text() {
        assert_eq!(ToolKind::from_text("Fräser"), ToolKind::EndMill);
        assert_eq!(ToolKind::from_text("Bohrer"), ToolKind::Drill);
        assert_eq!(ToolKind::from_text("Gewinde"), ToolKind::Tap);
        assert_eq!(ToolKind::from_text("Radiusfräser (Kugel)"), ToolKind::BallMill);
        for kind in ToolKind::ALL {
            assert_eq!(ToolKind::from_text(kind.label()), kind);
        }
    }
}
