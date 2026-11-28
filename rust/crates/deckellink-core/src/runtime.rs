//! Run time recording of transfers and drip feed runs, with a learning correction factor.
//!
//! Every finished run stores the estimate (before correction) and the measured time in
//! `runtime_history.json`. The correction factor for the next estimate is the median of
//! measured/estimated over the latest completed runs of the same kind. The median keeps
//! single outliers (pause at the machine, aborted run) from spoiling the estimate. Runs
//! in simulation and in real operation are kept apart, so simulated timing never changes
//! the real estimate.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, FixedOffset};
use serde_json::{json, Value};

use crate::library::iso_seconds;
use crate::storage::atomic_write;

pub const HISTORY_FILE: &str = "runtime_history.json";
/// Records kept in the file (oldest are dropped).
pub const MAX_RECORDS: usize = 500;
/// Completed runs used for the correction factor.
pub const LEARN_WINDOW: usize = 20;
/// Estimates below this are too short to learn from (seconds).
pub const MIN_LEARN_ESTIMATE_S: f64 = 1.0;
pub const FACTOR_MIN: f64 = 0.25;
pub const FACTOR_MAX: f64 = 4.0;

/// Kind of run (separate learning).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunMode {
    Send,
    DripFeed,
}

impl RunMode {
    pub fn value(self) -> &'static str {
        match self {
            RunMode::Send => "send",
            RunMode::DripFeed => "drip_feed",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            RunMode::Send => "Senden",
            RunMode::DripFeed => "Nachladebetrieb",
        }
    }

    fn parse(text: &str) -> Option<RunMode> {
        match text {
            "send" => Some(RunMode::Send),
            "drip_feed" => Some(RunMode::DripFeed),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RuntimeRecord {
    pub timestamp: String,
    pub program: String,
    pub sha256: String,
    pub mode: RunMode,
    pub simulated: bool,
    /// Estimate before correction (seconds; 0 = none).
    pub estimated_s: f64,
    /// Estimate shown to the user (after correction).
    pub predicted_s: f64,
    pub actual_s: f64,
    pub completed: bool,
    pub profile_id: String,
}

impl RuntimeRecord {
    fn to_json(&self) -> Value {
        json!({
            "timestamp": self.timestamp,
            "program": self.program,
            "sha256": self.sha256,
            "mode": self.mode.value(),
            "simulated": self.simulated,
            "estimated_s": self.estimated_s,
            "predicted_s": self.predicted_s,
            "actual_s": self.actual_s,
            "completed": self.completed,
            "profile_id": self.profile_id,
        })
    }

    fn from_json(value: &Value) -> Option<Self> {
        let text = |key: &str| value.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
        let number = |key: &str| value.get(key).and_then(Value::as_f64).filter(|v| v.is_finite()).unwrap_or(0.0);
        Some(Self {
            timestamp: text("timestamp"),
            program: text("program"),
            sha256: text("sha256"),
            mode: RunMode::parse(value.get("mode")?.as_str()?)?,
            simulated: value.get("simulated").and_then(Value::as_bool).unwrap_or(false),
            estimated_s: number("estimated_s"),
            predicted_s: number("predicted_s"),
            actual_s: number("actual_s"),
            completed: value.get("completed").and_then(Value::as_bool).unwrap_or(false),
            profile_id: text("profile_id"),
        })
    }

    /// Deviation of the measured time from the shown estimate in percent.
    pub fn deviation_percent(&self) -> Option<f64> {
        (self.predicted_s > 0.0).then(|| (self.actual_s - self.predicted_s) / self.predicted_s * 100.0)
    }
}

/// Learned correction of the estimate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Correction {
    pub factor: f64,
    /// Completed runs it is based on (0 = no learning yet, factor 1).
    pub runs: usize,
}

impl Correction {
    pub const NONE: Correction = Correction { factor: 1.0, runs: 0 };

    pub fn apply(&self, estimate_s: f64) -> f64 {
        estimate_s * self.factor
    }

    pub fn describe(&self) -> String {
        if self.runs == 0 {
            "noch keine Erfahrungswerte (Faktor 1,00)".into()
        } else {
            format!("Faktor {:.2} aus {} abgeschlossenen Läufen", self.factor, self.runs).replace('.', ",")
        }
    }
}

fn median(values: &mut [f64]) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    let n = values.len();
    if n == 0 {
        return None;
    }
    let upper = values.get(n / 2).copied()?;
    if n % 2 == 1 {
        Some(upper)
    } else {
        let lower = values.get(n / 2 - 1).copied()?;
        Some((lower + upper) / 2.0)
    }
}

#[derive(Debug, Clone)]
pub struct RuntimeHistory {
    pub path: PathBuf,
    pub records: Vec<RuntimeRecord>,
    pub problems: Vec<String>,
}

impl RuntimeHistory {
    pub fn new(path: &Path) -> Self {
        Self { path: path.to_path_buf(), records: Vec::new(), problems: Vec::new() }
    }

    pub fn load(&mut self) -> &[RuntimeRecord] {
        self.records.clear();
        self.problems.clear();
        if !self.path.is_file() {
            return &self.records;
        }
        let parsed = fs::read_to_string(&self.path)
            .map_err(|e| e.to_string())
            .and_then(|text| serde_json::from_str::<Value>(&text).map_err(|e| e.to_string()));
        match parsed {
            Ok(data) => {
                for item in data.get("runs").and_then(Value::as_array).into_iter().flatten() {
                    if let Some(record) = RuntimeRecord::from_json(item) {
                        self.records.push(record);
                    }
                }
            }
            Err(err) => self.problems.push(format!("Laufzeitverlauf nicht lesbar: {err}")),
        }
        &self.records
    }

    /// Append a run and save (keeps the latest [`MAX_RECORDS`]).
    pub fn append(&mut self, record: RuntimeRecord) -> Result<(), String> {
        self.records.push(record);
        let excess = self.records.len().saturating_sub(MAX_RECORDS);
        self.records.drain(..excess);
        let payload = json!({
            "schema_version": 1,
            "runs": self.records.iter().map(RuntimeRecord::to_json).collect::<Vec<_>>(),
        });
        let text = serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?;
        atomic_write(&self.path, text.as_bytes(), true).map_err(|e| e.to_string())
    }

    /// Correction factor for `mode`, learned only from runs with the same `simulated` flag.
    pub fn correction(&self, mode: RunMode, simulated: bool) -> Correction {
        let mut ratios: Vec<f64> = self
            .records
            .iter()
            .rev()
            .filter(|r| r.mode == mode && r.simulated == simulated && r.completed)
            .filter(|r| r.estimated_s >= MIN_LEARN_ESTIMATE_S && r.actual_s > 0.0)
            .take(LEARN_WINDOW)
            .map(|r| r.actual_s / r.estimated_s)
            .collect();
        let runs = ratios.len();
        match median(&mut ratios) {
            Some(factor) if factor.is_finite() => Correction { factor: factor.clamp(FACTOR_MIN, FACTOR_MAX), runs },
            _ => Correction::NONE,
        }
    }

    /// Latest completed run of the same program (same content) and kind.
    pub fn last_run_of(&self, sha256: &str, mode: RunMode, simulated: bool) -> Option<&RuntimeRecord> {
        self.records
            .iter()
            .rev()
            .find(|r| r.sha256 == sha256 && r.mode == mode && r.simulated == simulated && r.completed)
    }
}

/// Build a record for a finished run.
#[allow(clippy::too_many_arguments)]
pub fn record(
    now: &DateTime<FixedOffset>,
    program: &str,
    sha256: &str,
    mode: RunMode,
    simulated: bool,
    estimated_s: f64,
    predicted_s: f64,
    actual_s: f64,
    completed: bool,
    profile_id: &str,
) -> RuntimeRecord {
    RuntimeRecord {
        timestamp: iso_seconds(now),
        program: program.to_string(),
        sha256: sha256.to_string(),
        mode,
        simulated,
        estimated_s,
        predicted_s,
        actual_s,
        completed,
        profile_id: profile_id.to_string(),
    }
}

/// Transmission time estimate for plain sending: characters × bits per character / baud.
pub fn transmission_estimate_s(bytes: usize, baud: u32, bits_per_char: u32) -> f64 {
    if baud == 0 {
        return 0.0;
    }
    #[allow(clippy::cast_precision_loss)]
    let bits = bytes as f64 * f64::from(bits_per_char);
    bits / f64::from(baud)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(estimated: f64, actual: f64, simulated: bool, completed: bool) -> RuntimeRecord {
        let now = DateTime::parse_from_rfc3339("2026-11-28T12:00:00+01:00").unwrap();
        record(&now, "P", "abc", RunMode::DripFeed, simulated, estimated, estimated, actual, completed, "p")
    }

    #[test]
    fn learns_median_factor_per_mode_and_simulation_flag() {
        let root = std::env::temp_dir().join(format!("deckellink-runtime-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let mut history = RuntimeHistory::new(&root.join(HISTORY_FILE));
        assert_eq!(history.correction(RunMode::DripFeed, false), Correction::NONE);
        for (estimated, actual) in [(100.0, 120.0), (200.0, 230.0), (50.0, 400.0), (300.0, 360.0)] {
            history.append(run(estimated, actual, false, true)).unwrap();
        }
        // aborted and simulated runs do not count
        history.append(run(100.0, 10.0, false, false)).unwrap();
        history.append(run(100.0, 50.0, true, true)).unwrap();
        let mut reloaded = RuntimeHistory::new(&root.join(HISTORY_FILE));
        reloaded.load();
        assert_eq!(reloaded.records.len(), 6);
        let correction = reloaded.correction(RunMode::DripFeed, false);
        assert_eq!(correction.runs, 4);
        // ratios 1.2, 1.15, 8.0 (outlier), 1.2 -> median 1.2
        assert!((correction.factor - 1.2).abs() < 1e-9);
        assert_eq!(reloaded.correction(RunMode::DripFeed, true).runs, 1);
        assert_eq!(reloaded.correction(RunMode::Send, false), Correction::NONE);
        assert!((correction.apply(100.0) - 120.0).abs() < 1e-9);
        assert_eq!(correction.describe(), "Faktor 1,20 aus 4 abgeschlossenen Läufen");
        assert!(reloaded
            .last_run_of("abc", RunMode::DripFeed, false)
            .is_some_and(|r| (r.actual_s - 360.0).abs() < 1e-9));
        assert!((transmission_estimate_s(960, 9600, 10) - 1.0).abs() < 1e-12);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn factor_is_clamped() {
        let root = std::env::temp_dir().join(format!("deckellink-runtime-clamp-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let mut history = RuntimeHistory::new(&root.join(HISTORY_FILE));
        history.append(run(10.0, 1000.0, false, true)).unwrap();
        assert!((history.correction(RunMode::DripFeed, false).factor - FACTOR_MAX).abs() < 1e-12);
        let _ = fs::remove_dir_all(&root);
    }
}
