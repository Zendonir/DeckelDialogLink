//! Tool life: accumulated cutting time per tool and regrind history.
//!
//! Times come from the program simulation (feed moves and rapid moves per active tool),
//! booked either automatically after a completed real drip feed run (scaled to the measured
//! run time) or manually ("Gefertigt buchen" with a quantity). The values are estimates,
//! not measured spindle hours.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, FixedOffset};
use serde_json::{json, Value};

use crate::library::iso_seconds;
use crate::sim::model::SimResult;
use crate::storage::atomic_write;

pub const USAGE_FILE: &str = "tool_usage.json";
/// Booking log entries kept per tool.
pub const MAX_LOG: usize = 50;

#[derive(Debug, Clone, PartialEq)]
pub struct Regrind {
    pub timestamp: String,
    pub diameter_before: f64,
    pub diameter_after: f64,
    /// Cutting time before the regrind (seconds).
    pub used_s: f64,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Booking {
    pub timestamp: String,
    pub seconds: f64,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ToolUsage {
    /// Cutting time since the last regrind or replacement (seconds).
    pub used_s: f64,
    /// Total cutting time over the whole life (seconds).
    pub total_s: f64,
    pub regrinds: Vec<Regrind>,
    pub log: Vec<Booking>,
}

/// State of a tool against its life limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LifeState {
    NoLimit,
    Ok,
    /// 80 % of the limit reached.
    Warn,
    Exceeded,
}

impl ToolUsage {
    pub fn life_state(&self, limit_min: f64) -> LifeState {
        if limit_min <= 0.0 || !limit_min.is_finite() {
            return LifeState::NoLimit;
        }
        let ratio = self.used_s / (limit_min * 60.0);
        if ratio >= 1.0 {
            LifeState::Exceeded
        } else if ratio >= 0.8 {
            LifeState::Warn
        } else {
            LifeState::Ok
        }
    }

    fn to_json(&self) -> Value {
        json!({
            "used_s": self.used_s,
            "total_s": self.total_s,
            "regrinds": self.regrinds.iter().map(|r| json!({
                "timestamp": r.timestamp, "diameter_before": r.diameter_before,
                "diameter_after": r.diameter_after, "used_s": r.used_s, "note": r.note,
            })).collect::<Vec<_>>(),
            "log": self.log.iter().map(|b| json!({
                "timestamp": b.timestamp, "seconds": b.seconds, "source": b.source,
            })).collect::<Vec<_>>(),
        })
    }

    fn from_json(value: &Value) -> Self {
        let num = |v: &Value, key: &str| v.get(key).and_then(Value::as_f64).filter(|x| x.is_finite()).unwrap_or(0.0);
        let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
        let list = |key: &str| value.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
        Self {
            used_s: num(value, "used_s").max(0.0),
            total_s: num(value, "total_s").max(0.0),
            regrinds: list("regrinds")
                .iter()
                .map(|r| Regrind {
                    timestamp: text(r, "timestamp"),
                    diameter_before: num(r, "diameter_before"),
                    diameter_after: num(r, "diameter_after"),
                    used_s: num(r, "used_s"),
                    note: text(r, "note"),
                })
                .collect(),
            log: list("log")
                .iter()
                .map(|b| Booking {
                    timestamp: text(b, "timestamp"),
                    seconds: num(b, "seconds"),
                    source: text(b, "source"),
                })
                .collect(),
        }
    }
}

/// Simulated cutting time per tool number (seconds), from the moves of a simulation.
/// Moves without a tool (T0) are ignored.
pub fn tool_times(result: &SimResult) -> Vec<(i64, f64)> {
    let mut times: BTreeMap<i64, f64> = BTreeMap::new();
    for entry in &result.moves {
        let Some(snapshot) = result.snapshots.get(entry.state) else { continue };
        let Some(number) = tool_number(&snapshot.tool) else { continue };
        if entry.duration.is_finite() && entry.duration > 0.0 {
            *times.entry(number).or_insert(0.0) += entry.duration;
        }
    }
    times.into_iter().collect()
}

/// Tool number of a tool label such as "T3" (0 and unreadable labels give `None`).
pub fn tool_number(label: &str) -> Option<i64> {
    let digits: String = label.trim().trim_start_matches(['T', 't']).chars().take_while(char::is_ascii_digit).collect();
    digits.parse::<i64>().ok().filter(|n| *n > 0)
}

/// Scale simulated per-tool times so that they add up to `total_s` (measured run time).
pub fn scale_times(times: &[(i64, f64)], total_s: f64) -> Vec<(i64, f64)> {
    let sum: f64 = times.iter().map(|(_, t)| t).sum();
    if sum <= 0.0 || !total_s.is_finite() || total_s <= 0.0 {
        return Vec::new();
    }
    times.iter().map(|(n, t)| (*n, t / sum * total_s)).collect()
}

#[derive(Debug, Clone)]
pub struct UsageTable {
    pub path: PathBuf,
    pub tools: BTreeMap<i64, ToolUsage>,
    pub problems: Vec<String>,
}

impl UsageTable {
    pub fn new(path: &Path) -> Self {
        Self { path: path.to_path_buf(), tools: BTreeMap::new(), problems: Vec::new() }
    }

    pub fn load(&mut self) {
        self.tools.clear();
        self.problems.clear();
        if !self.path.is_file() {
            return;
        }
        let parsed = fs::read_to_string(&self.path)
            .map_err(|e| e.to_string())
            .and_then(|text| serde_json::from_str::<Value>(&text).map_err(|e| e.to_string()));
        match parsed {
            Ok(data) => {
                for (key, value) in data.get("tools").and_then(Value::as_object).into_iter().flatten() {
                    if let Ok(number) = key.parse::<i64>() {
                        self.tools.insert(number, ToolUsage::from_json(value));
                    }
                }
            }
            Err(err) => self.problems.push(format!("Standzeitdatei nicht lesbar: {err}")),
        }
    }

    fn save(&self) -> Result<(), String> {
        let tools: serde_json::Map<String, Value> =
            self.tools.iter().map(|(n, u)| (n.to_string(), u.to_json())).collect();
        let payload = json!({
            "schema_version": 1,
            "note": "Einsatzzeiten aus der Simulation (Schätzwerte)",
            "tools": tools,
        });
        let text = serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?;
        atomic_write(&self.path, text.as_bytes(), true).map_err(|e| e.to_string())
    }

    pub fn get(&self, number: i64) -> ToolUsage {
        self.tools.get(&number).cloned().unwrap_or_default()
    }

    /// Book cutting times (seconds per tool) and save.
    pub fn book(&mut self, times: &[(i64, f64)], source: &str, now: &DateTime<FixedOffset>) -> Result<(), String> {
        let timestamp = iso_seconds(now);
        for (number, seconds) in times {
            if *seconds <= 0.0 || !seconds.is_finite() {
                continue;
            }
            let usage = self.tools.entry(*number).or_default();
            usage.used_s += seconds;
            usage.total_s += seconds;
            usage.log.push(Booking { timestamp: timestamp.clone(), seconds: *seconds, source: source.to_string() });
            let excess = usage.log.len().saturating_sub(MAX_LOG);
            usage.log.drain(..excess);
        }
        self.save()
    }

    /// Record a regrind (or replacement): the cutting time starts again at zero.
    pub fn regrind(
        &mut self,
        number: i64,
        diameter_before: f64,
        diameter_after: f64,
        note: &str,
        now: &DateTime<FixedOffset>,
    ) -> Result<(), String> {
        let usage = self.tools.entry(number).or_default();
        usage.regrinds.push(Regrind {
            timestamp: iso_seconds(now),
            diameter_before,
            diameter_after,
            used_s: usage.used_s,
            note: note.to_string(),
        });
        usage.used_s = 0.0;
        self.save()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn booking_regrind_and_life_state() {
        let root = std::env::temp_dir().join(format!("deckellink-usage-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let now = DateTime::parse_from_rfc3339("2026-11-28T12:00:00+01:00").unwrap();
        let mut table = UsageTable::new(&root.join(USAGE_FILE));
        table.book(&[(3, 600.0), (4, 0.0)], "TEIL_7 x1", &now).unwrap();
        table.book(&scale_times(&[(3, 100.0), (5, 300.0)], 800.0), "Nachladebetrieb", &now).unwrap();
        let mut reloaded = UsageTable::new(&root.join(USAGE_FILE));
        reloaded.load();
        let t3 = reloaded.get(3);
        assert!((t3.used_s - 800.0).abs() < 1e-9 && t3.log.len() == 2);
        assert!((reloaded.get(5).used_s - 600.0).abs() < 1e-9);
        assert!(!reloaded.tools.contains_key(&4));
        assert_eq!(t3.life_state(0.0), LifeState::NoLimit);
        assert_eq!(t3.life_state(15.0), LifeState::Warn);
        assert_eq!(t3.life_state(10.0), LifeState::Exceeded);
        reloaded.regrind(3, 10.0, 9.8, "nachgeschliffen", &now).unwrap();
        let t3 = reloaded.get(3);
        assert!(t3.used_s.abs() < 1e-12 && (t3.total_s - 800.0).abs() < 1e-9);
        assert_eq!(t3.regrinds.len(), 1);
        assert_eq!(tool_number("T12"), Some(12));
        assert_eq!(tool_number("T0"), None);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn tool_times_from_simulation() {
        let config = crate::sim::model::SimConfig::default();
        let result =
            crate::sim::simulate("N10 T3 M6\nN20 G1 X100 F1000\nN30 T4 M6\nN40 G1 X0 F500\nN50 M30\n", &config);
        let times = tool_times(&result);
        assert_eq!(times.iter().map(|(n, _)| *n).collect::<Vec<_>>(), vec![3, 4]);
        // 100 mm at 1000 mm/min = 6 s, 100 mm at 500 mm/min = 12 s
        assert!(times.iter().any(|(n, t)| *n == 3 && (t - 6.0).abs() < 0.01), "{times:?}");
        assert!(times.iter().any(|(n, t)| *n == 4 && (t - 12.0).abs() < 0.01), "{times:?}");
    }
}
