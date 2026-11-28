//! Additional data of a program in the program management: search fields (customer,
//! part number, material, tags), release status and the setup sheet with photos.
//!
//! Stored next to the library in `info/<id>.json`; photos in `files/<id>/`. The entry
//! metadata itself (`<id>.json`, shared with the Python version) stays unchanged.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, FixedOffset};
use serde_json::{json, Value};

use crate::library::{iso_seconds, LibraryEntry};
use crate::storage::{atomic_write, unique_path, write_new_file};

pub const PHOTO_SUFFIXES: [&str; 3] = ["png", "jpg", "jpeg"];
/// Largest photo that is copied into the program management.
pub const MAX_PHOTO_BYTES: u64 = 20 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReleaseStatus {
    #[default]
    Draft,
    Proven,
    Released,
}

impl ReleaseStatus {
    pub const ALL: [ReleaseStatus; 3] = [ReleaseStatus::Draft, ReleaseStatus::Proven, ReleaseStatus::Released];

    pub fn value(self) -> &'static str {
        match self {
            ReleaseStatus::Draft => "draft",
            ReleaseStatus::Proven => "proven",
            ReleaseStatus::Released => "released",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ReleaseStatus::Draft => "Entwurf",
            ReleaseStatus::Proven => "Eingefahren",
            ReleaseStatus::Released => "Freigegeben",
        }
    }

    pub fn parse(text: &str) -> ReleaseStatus {
        ReleaseStatus::ALL.into_iter().find(|s| s.value() == text).unwrap_or_default()
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SetupSheet {
    pub zero_point: String,
    pub clamping: String,
    pub blank: String,
    pub notes: String,
    /// Photo file names in `files/<id>/`.
    pub photos: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ProgramInfo {
    pub customer: String,
    pub part_number: String,
    pub material: String,
    pub tags: Vec<String>,
    pub status: ReleaseStatus,
    pub status_at: String,
    pub status_note: String,
    /// Content (SHA-256) the status was given for; another content counts as "Entwurf".
    pub status_sha256: String,
    pub setup: SetupSheet,
}

impl ProgramInfo {
    fn to_json(&self) -> Value {
        json!({
            "schema_version": 1,
            "customer": self.customer,
            "part_number": self.part_number,
            "material": self.material,
            "tags": self.tags,
            "status": self.status.value(),
            "status_at": self.status_at,
            "status_note": self.status_note,
            "status_sha256": self.status_sha256,
            "setup": {
                "zero_point": self.setup.zero_point,
                "clamping": self.setup.clamping,
                "blank": self.setup.blank,
                "notes": self.setup.notes,
                "photos": self.setup.photos,
            },
        })
    }

    fn from_json(value: &Value) -> Self {
        let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
        let list = |v: &Value, key: &str| -> Vec<String> {
            v.get(key)
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
                .unwrap_or_default()
        };
        let setup = value.get("setup").cloned().unwrap_or(Value::Null);
        Self {
            customer: text(value, "customer"),
            part_number: text(value, "part_number"),
            material: text(value, "material"),
            tags: list(value, "tags"),
            status: ReleaseStatus::parse(&text(value, "status")),
            status_at: text(value, "status_at"),
            status_note: text(value, "status_note"),
            status_sha256: text(value, "status_sha256"),
            setup: SetupSheet {
                zero_point: text(&setup, "zero_point"),
                clamping: text(&setup, "clamping"),
                blank: text(&setup, "blank"),
                notes: text(&setup, "notes"),
                photos: list(&setup, "photos"),
            },
        }
    }

    /// Status valid for the current content: a release given for another content (new
    /// version, restored version, edited in the simulator) counts as "Entwurf".
    pub fn effective_status(&self, sha256: &str) -> ReleaseStatus {
        if self.status != ReleaseStatus::Draft && !self.status_sha256.is_empty() && self.status_sha256 != sha256 {
            ReleaseStatus::Draft
        } else {
            self.status
        }
    }

    /// Tags from a comma separated text.
    pub fn parse_tags(text: &str) -> Vec<String> {
        let mut tags: Vec<String> = Vec::new();
        for tag in text.split([',', ';']).map(str::trim).filter(|t| !t.is_empty()) {
            if !tags.iter().any(|t| t.eq_ignore_ascii_case(tag)) {
                tags.push(tag.to_string());
            }
        }
        tags
    }
}

/// Search filter of the program list.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SearchQuery {
    pub text: String,
    pub status: Option<ReleaseStatus>,
}

/// Does an entry match? All words of the query must be found (case-insensitive) in name,
/// number, description, tools, customer, part number, material, tags or status; with
/// `content` also in the program text. A word like "T5" matches the tool call T5 exactly.
pub fn matches(entry: &LibraryEntry, info: &ProgramInfo, query: &SearchQuery, content: Option<&str>) -> bool {
    let status = info.effective_status(&entry.sha256);
    if query.status.is_some_and(|s| s != status) {
        return false;
    }
    let fields = [
        entry.name.as_str(),
        entry.number.as_str(),
        entry.description.as_str(),
        info.customer.as_str(),
        info.part_number.as_str(),
        info.material.as_str(),
        status.label(),
    ]
    .join("\n")
    .to_lowercase()
        + "\n"
        + &info.tags.join("\n").to_lowercase();
    query.text.split_whitespace().all(|word| {
        let lower = word.to_lowercase();
        let tool = lower.strip_prefix('t').filter(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()));
        if tool.is_some() && entry.tools.iter().any(|t| t.eq_ignore_ascii_case(word)) {
            return true;
        }
        fields.contains(&lower) || content.is_some_and(|text| text.to_lowercase().contains(&lower))
    })
}

#[derive(Debug, Clone)]
pub struct InfoStore {
    pub info_dir: PathBuf,
    pub files_dir: PathBuf,
}

impl InfoStore {
    /// Store for a program management root (`library/`).
    pub fn new(library_root: &Path) -> Self {
        Self { info_dir: library_root.join("info"), files_dir: library_root.join("files") }
    }

    fn path(&self, id: &str) -> PathBuf {
        self.info_dir.join(format!("{id}.json"))
    }

    pub fn photo_dir(&self, id: &str) -> PathBuf {
        self.files_dir.join(id)
    }

    pub fn load(&self, id: &str) -> ProgramInfo {
        fs::read_to_string(self.path(id))
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .map(|v| ProgramInfo::from_json(&v))
            .unwrap_or_default()
    }

    pub fn save(&self, id: &str, info: &ProgramInfo) -> Result<(), String> {
        fs::create_dir_all(&self.info_dir).map_err(|e| e.to_string())?;
        let text = serde_json::to_string_pretty(&info.to_json()).map_err(|e| e.to_string())?;
        atomic_write(&self.path(id), text.as_bytes(), true).map_err(|e| e.to_string())
    }

    /// Set the release status for the content `sha256` (date of the change is recorded).
    pub fn set_status(
        &self,
        id: &str,
        status: ReleaseStatus,
        note: &str,
        sha256: &str,
        now: &DateTime<FixedOffset>,
    ) -> Result<ProgramInfo, String> {
        let mut info = self.load(id);
        if info.effective_status(sha256) != status || info.status_note != note {
            info.status = status;
            info.status_note = note.to_string();
            info.status_at = iso_seconds(now);
            info.status_sha256 = sha256.to_string();
            self.save(id, &info)?;
        }
        Ok(info)
    }

    /// Copy a photo into the program management (the original stays untouched).
    pub fn add_photo(&self, id: &str, source: &Path) -> Result<String, String> {
        let suffix = source.extension().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        if !PHOTO_SUFFIXES.contains(&suffix.as_str()) {
            return Err("Nur PNG- oder JPEG-Bilder".into());
        }
        let size = fs::metadata(source).map_err(|e| e.to_string())?.len();
        if size > MAX_PHOTO_BYTES {
            return Err("Bild ist größer als 20 MB".into());
        }
        let data = fs::read(source).map_err(|e| e.to_string())?;
        let dir = self.photo_dir(id);
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let stem = source.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "foto".into());
        let stem = crate::library::library_stem(&stem, "foto");
        let target = unique_path(&dir, &stem, &format!(".{suffix}")).map_err(|e| e.to_string())?;
        write_new_file(&target, &data).map_err(|e| e.to_string())?;
        let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut info = self.load(id);
        info.setup.photos.push(name.clone());
        self.save(id, &info)?;
        Ok(name)
    }

    /// Remove a photo from the setup sheet; the file is moved to `files/<id>/removed/`.
    pub fn remove_photo(&self, id: &str, name: &str) -> Result<(), String> {
        let mut info = self.load(id);
        info.setup.photos.retain(|p| p != name);
        let source = self.photo_dir(id).join(name);
        if source.is_file() {
            let removed = self.photo_dir(id).join("removed");
            fs::create_dir_all(&removed).map_err(|e| e.to_string())?;
            let stem = Path::new(name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let suffix = Path::new(name).extension().map(|s| format!(".{}", s.to_string_lossy())).unwrap_or_default();
            let target = unique_path(&removed, &stem, &suffix).map_err(|e| e.to_string())?;
            fs::rename(&source, target).map_err(|e| e.to_string())?;
        }
        self.save(id, &info)
    }

    /// Move info and photos of a deleted entry into its recycle bin folder.
    pub fn move_to(&self, id: &str, target: &Path) -> Result<(), String> {
        let info = self.path(id);
        if info.is_file() {
            fs::rename(&info, target.join("info.json")).map_err(|e| e.to_string())?;
        }
        let photos = self.photo_dir(id);
        if photos.is_dir() {
            fs::rename(&photos, target.join("files")).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(tools: &[&str]) -> LibraryEntry {
        LibraryEntry {
            id: "TEIL_7".into(),
            path: PathBuf::from("TEIL_7.nc"),
            name: "Flansch Teil 7".into(),
            kind: crate::library::EntryKind::Program,
            number: "17".into(),
            description: "Deckel".into(),
            source: String::new(),
            created_at: String::new(),
            updated_at: String::new(),
            sha256: String::new(),
            size: 0,
            tools: tools.iter().map(|t| (*t).to_string()).collect(),
            last_sent_at: String::new(),
            last_sent_mode: String::new(),
            version_count: 0,
        }
    }

    #[test]
    fn search_status_and_photos() {
        let root = std::env::temp_dir().join(format!("deckellink-info-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let now = DateTime::parse_from_rfc3339("2026-11-28T12:00:00+01:00").unwrap();
        let store = InfoStore::new(&root);
        let mut info = store.load("TEIL_7");
        assert_eq!(info.status, ReleaseStatus::Draft);
        info.customer = "Müller GmbH".into();
        info.material = "Aluminium".into();
        info.tags = ProgramInfo::parse_tags("Serie, Flansch, serie");
        assert_eq!(info.tags, vec!["Serie", "Flansch"]);
        store.save("TEIL_7", &info).unwrap();
        let info = store.set_status("TEIL_7", ReleaseStatus::Released, "eingefahren 28.11.", "", &now).unwrap();
        assert_eq!(store.load("TEIL_7"), info);
        let e = entry(&["T3", "T15"]);
        let q = |text: &str| SearchQuery { text: text.into(), status: None };
        assert!(matches(&e, &info, &q("müller alu"), None));
        assert!(matches(&e, &info, &q("T15"), None));
        assert!(!matches(&e, &info, &q("T1"), None));
        assert!(!matches(&e, &info, &q("G83"), None));
        assert!(matches(&e, &info, &q("G83"), Some("N10 G83 Z-10")));
        assert!(matches(&e, &info, &q("freigegeben"), None));
        let draft = SearchQuery { text: String::new(), status: Some(ReleaseStatus::Draft) };
        assert!(!matches(&e, &info, &draft, None));
        let info = store.set_status("TEIL_7", ReleaseStatus::Released, "ok", "abc", &now).unwrap();
        assert_eq!(info.effective_status("abc"), ReleaseStatus::Released);
        assert_eq!(info.effective_status("def"), ReleaseStatus::Draft);
        // photos are copied, removing moves them aside
        let photo = root.join("Aufspannung 1.png");
        fs::write(&photo, b"\x89PNG").unwrap();
        let name = store.add_photo("TEIL_7", &photo).unwrap();
        assert_eq!(store.add_photo("TEIL_7", &photo).unwrap(), "Aufspannung_1_001.png");
        assert!(store.photo_dir("TEIL_7").join(&name).is_file() && photo.is_file());
        assert!(store.add_photo("TEIL_7", &root.join("x.txt")).is_err());
        store.remove_photo("TEIL_7", &name).unwrap();
        assert_eq!(store.load("TEIL_7").setup.photos.len(), 1);
        assert!(store.photo_dir("TEIL_7").join("removed").join(&name).is_file());
        let _ = fs::remove_dir_all(&root);
    }
}
