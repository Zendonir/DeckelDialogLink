//! Own table of DIALOG 11 messages ("Steuerungsmeldungen").
//!
//! The training documentation contains no list of control messages, so DeckelLink ships
//! NO message numbers or texts. The user records what appears on the control (number,
//! text, cause, remedy) and DeckelLink makes the table searchable. Stored as
//! `machine_messages.json` in the data folder; a backup is made before every save.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, FixedOffset};
use serde_json::{json, Value};

use crate::library::iso_seconds;
use crate::profilestore::backup_file;
use crate::storage::atomic_write;

pub const MESSAGES_FILE: &str = "machine_messages.json";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MachineMessage {
    /// Number or code as shown on the control (free text, e.g. "17" or "E 203").
    pub number: String,
    pub text: String,
    pub cause: String,
    pub remedy: String,
    pub note: String,
    pub updated_at: String,
}

impl MachineMessage {
    fn to_json(&self) -> Value {
        json!({
            "number": self.number,
            "text": self.text,
            "cause": self.cause,
            "remedy": self.remedy,
            "note": self.note,
            "updated_at": self.updated_at,
        })
    }

    fn from_json(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let text = |key: &str| object.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
        Some(Self {
            number: text("number"),
            text: text("text"),
            cause: text("cause"),
            remedy: text("remedy"),
            note: text("note"),
            updated_at: text("updated_at"),
        })
    }

    /// Case-insensitive match over all fields; every word of `query` must occur.
    pub fn matches(&self, query: &str) -> bool {
        let haystack =
            format!("{} {} {} {} {}", self.number, self.text, self.cause, self.remedy, self.note).to_lowercase();
        query.to_lowercase().split_whitespace().all(|word| haystack.contains(word))
    }

    pub fn is_empty(&self) -> bool {
        self.number.trim().is_empty()
            && self.text.trim().is_empty()
            && self.cause.trim().is_empty()
            && self.remedy.trim().is_empty()
            && self.note.trim().is_empty()
    }
}

#[derive(Debug, Clone)]
pub struct MessageTable {
    pub path: PathBuf,
    pub backup_dir: Option<PathBuf>,
    pub messages: Vec<MachineMessage>,
    pub problems: Vec<String>,
}

impl MessageTable {
    pub fn new(path: &Path, backup_dir: Option<&Path>) -> Self {
        Self {
            path: path.to_path_buf(),
            backup_dir: backup_dir.map(Path::to_path_buf),
            messages: Vec::new(),
            problems: Vec::new(),
        }
    }

    pub fn load(&mut self) -> &[MachineMessage] {
        self.messages.clear();
        self.problems.clear();
        if !self.path.is_file() {
            return &self.messages;
        }
        let parsed = fs::read_to_string(&self.path)
            .map_err(|e| e.to_string())
            .and_then(|text| serde_json::from_str::<Value>(&text).map_err(|e| e.to_string()));
        match parsed {
            Ok(data) => {
                for item in data.get("messages").and_then(Value::as_array).into_iter().flatten() {
                    match MachineMessage::from_json(item) {
                        Some(message) => self.messages.push(message),
                        None => self.problems.push("Eintrag übersprungen (kein Objekt)".into()),
                    }
                }
            }
            Err(err) => self.problems.push(format!("Meldungstabelle nicht lesbar: {err}")),
        }
        &self.messages
    }

    /// Check the entries; returns German problems (empty = ok).
    pub fn validate(messages: &[MachineMessage]) -> Vec<String> {
        let mut problems = Vec::new();
        for (index, message) in messages.iter().enumerate() {
            if message.number.trim().is_empty() && message.text.trim().is_empty() && !message.is_empty() {
                problems.push(format!("Zeile {}: Nummer oder Meldungstext angeben", index + 1));
            }
        }
        let numbers: Vec<String> =
            messages.iter().map(|m| m.number.trim().to_uppercase()).filter(|n| !n.is_empty()).collect();
        let mut duplicates: Vec<String> =
            numbers.iter().filter(|n| numbers.iter().filter(|m| m == n).count() > 1).cloned().collect();
        duplicates.sort();
        duplicates.dedup();
        if !duplicates.is_empty() {
            problems.push(format!("Doppelte Nummern: {}", duplicates.join(", ")));
        }
        problems
    }

    /// Save (empty rows are dropped, backup of the previous file first).
    pub fn save(&mut self, messages: &[MachineMessage], now: &DateTime<FixedOffset>) -> Result<(), String> {
        let previous = self.messages.clone();
        let mut kept: Vec<MachineMessage> = messages.iter().filter(|m| !m.is_empty()).cloned().collect();
        let problems = Self::validate(&kept);
        if !problems.is_empty() {
            return Err(problems.join("; "));
        }
        let stamp = iso_seconds(now);
        for message in &mut kept {
            message.number = message.number.trim().to_string();
            message.text = message.text.trim().to_string();
            let unchanged = previous.iter().any(|p| {
                p.number == message.number
                    && p.text == message.text
                    && p.cause == message.cause
                    && p.remedy == message.remedy
                    && p.note == message.note
            });
            if !unchanged || message.updated_at.is_empty() {
                message.updated_at = stamp.clone();
            }
        }
        if self.path.is_file() {
            if let Some(dir) = &self.backup_dir {
                backup_file(dir, &self.path, now).map_err(|e| format!("Sicherung fehlgeschlagen: {e}"))?;
            }
        }
        let payload = json!({
            "schema_version": 1,
            "note": "Eigene Einträge des Anwenders - keine Herstellerangaben",
            "messages": kept.iter().map(MachineMessage::to_json).collect::<Vec<_>>(),
        });
        let text = serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?;
        atomic_write(&self.path, text.as_bytes(), true).map_err(|e| e.to_string())?;
        self.messages = kept;
        Ok(())
    }

    /// Indices of the entries matching `query` (all for an empty query).
    pub fn search(&self, query: &str) -> Vec<usize> {
        self.messages.iter().enumerate().filter(|(_, m)| m.matches(query)).map(|(i, _)| i).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_search_and_backup() {
        let root = std::env::temp_dir().join(format!("deckellink-msg-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let now = DateTime::parse_from_rfc3339("2026-11-28T12:00:00+01:00").unwrap();
        let mut table = MessageTable::new(&root.join(MESSAGES_FILE), Some(&root.join("backups")));
        assert!(table.load().is_empty());
        let entry = MachineMessage {
            number: " 17 ".into(),
            text: "Beispieltext".into(),
            cause: "Speicher voll".into(),
            remedy: "Programme löschen".into(),
            ..MachineMessage::default()
        };
        table.save(&[entry.clone(), MachineMessage::default()], &now).unwrap();
        assert_eq!(table.messages.len(), 1);
        assert_eq!(table.messages[0].number, "17");
        assert_eq!(table.messages[0].updated_at, "2026-11-28T12:00:00+01:00");
        let err = table.save(&[entry.clone(), entry.clone()], &now).unwrap_err();
        assert_eq!(err, "Doppelte Nummern: 17");
        let mut second = entry.clone();
        second.number = "18".into();
        second.cause = "Kabel".into();
        table.save(&[entry, second], &now).unwrap();
        assert!(root.join("backups").read_dir().unwrap().count() == 1);
        let mut reloaded = MessageTable::new(&root.join(MESSAGES_FILE), None);
        assert_eq!(reloaded.load().len(), 2);
        assert_eq!(reloaded.search("speicher VOLL"), [0]);
        assert_eq!(reloaded.search("kabel"), [1]);
        assert_eq!(reloaded.search(""), [0, 1]);
        let _ = fs::remove_dir_all(&root);
    }
}
