//! Data backup of the whole data folder as one ZIP file (program management, tool,
//! holder and cutting data tables, run times, machine messages, received programs,
//! parameter sets, profiles and settings) and restore from such a file.
//!
//! Restoring never deletes anything: a safety backup of the current state is written
//! first, then the files from the archive are written over the existing ones. Files that
//! exist only in the current data folder stay in place. DeckelLink must be restarted
//! afterwards.

use std::fs;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use chrono::{DateTime, FixedOffset};
use serde_json::json;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::library::iso_seconds;
use crate::storage::{atomic_write, unique_path};

pub const MANIFEST: &str = "deckellink-backup.json";
/// Folders of the data folder that are not part of a backup (old backups, logs, raw logs).
pub const EXCLUDED: [&str; 3] = ["backups", "logs", "raw"];
/// Largest single file in an archive that is restored.
pub const MAX_ENTRY_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct BackupSummary {
    pub path: PathBuf,
    pub files: usize,
    pub bytes: u64,
}

fn collect(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for item in fs::read_dir(dir)? {
        let path = item?.path();
        let relative = path.strip_prefix(root).unwrap_or(&path);
        let top = relative.components().next().map(|c| c.as_os_str().to_string_lossy().into_owned());
        if top.as_deref().is_some_and(|t| EXCLUDED.contains(&t)) {
            continue;
        }
        if path.is_dir() {
            collect(root, &path, out)?;
        } else if path.is_file() {
            out.push(path);
        }
    }
    Ok(())
}

fn archive_name(root: &Path, path: &Path) -> Option<String> {
    let relative = path.strip_prefix(root).ok()?;
    let parts: Vec<String> = relative
        .components()
        .map(|c| match c {
            Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Option<_>>()?;
    Some(parts.join("/"))
}

/// Write a backup of `root` into the new file `target` (never overwritten).
pub fn create_backup(
    root: &Path,
    target: &Path,
    version: &str,
    now: &DateTime<FixedOffset>,
) -> Result<BackupSummary, String> {
    if target.exists() {
        return Err(format!("{} existiert bereits", target.display()));
    }
    let mut files = Vec::new();
    collect(root, root, &mut files).map_err(|e| format!("Datenordner nicht lesbar: {e}"))?;
    files.retain(|f| f != target);
    files.sort();
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let file = fs::OpenOptions::new().write(true).create_new(true).open(target).map_err(|e| e.to_string())?;
    let mut zip = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated).large_file(true);
    let names: Vec<String> = files.iter().filter_map(|f| archive_name(root, f)).collect();
    let manifest = json!({
        "schema_version": 1,
        "application": "DeckelLink",
        "version": version,
        "created_at": iso_seconds(now),
        "files": names,
    });
    let text = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    zip.start_file(MANIFEST, options).map_err(|e| e.to_string())?;
    zip.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    let mut bytes = 0;
    for (path, name) in files.iter().zip(&names) {
        let data = fs::read(path).map_err(|e| format!("{name}: {e}"))?;
        bytes += data.len() as u64;
        zip.start_file(name.as_str(), options).map_err(|e| e.to_string())?;
        zip.write_all(&data).map_err(|e| e.to_string())?;
    }
    zip.finish().map_err(|e| e.to_string())?;
    Ok(BackupSummary { path: target.to_path_buf(), files: names.len(), bytes })
}

/// Contents of a backup archive (checked before restoring).
#[derive(Debug, Clone, PartialEq)]
pub struct BackupInfo {
    pub created_at: String,
    pub version: String,
    pub files: Vec<String>,
}

fn safe_relative(name: &str) -> Option<PathBuf> {
    let path = Path::new(name);
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => out.push(part),
            _ => return None,
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

/// Read and check a backup archive: manifest present, only relative paths inside.
pub fn inspect(archive: &Path) -> Result<BackupInfo, String> {
    let file = fs::File::open(archive).map_err(|e| e.to_string())?;
    let mut zip = ZipArchive::new(file).map_err(|e| format!("Keine gültige ZIP-Datei: {e}"))?;
    let mut text = String::new();
    zip.by_name(MANIFEST)
        .map_err(|_| "Keine DeckelLink-Datensicherung (Inhaltsverzeichnis fehlt)".to_string())?
        .read_to_string(&mut text)
        .map_err(|e| e.to_string())?;
    let manifest: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let mut files = Vec::new();
    for index in 0..zip.len() {
        let entry = zip.by_index(index).map_err(|e| e.to_string())?;
        let name = entry.name().map_err(|e| e.to_string())?.to_string();
        if entry.is_dir() || name == MANIFEST {
            continue;
        }
        if safe_relative(&name).is_none() {
            return Err(format!("Unzulässiger Pfad in der Sicherung: {name}"));
        }
        if entry.size() > MAX_ENTRY_BYTES {
            return Err(format!("Datei zu groß: {name}"));
        }
        files.push(name);
    }
    let text_of = |key: &str| manifest.get(key).and_then(serde_json::Value::as_str).unwrap_or_default().to_string();
    Ok(BackupInfo { created_at: text_of("created_at"), version: text_of("version"), files })
}

/// Restore an archive into `root`. A safety backup of the current state is written to
/// `safety_dir` first; its path is returned.
pub fn restore(
    archive: &Path,
    root: &Path,
    safety_dir: &Path,
    version: &str,
    now: &DateTime<FixedOffset>,
) -> Result<(BackupInfo, PathBuf), String> {
    let info = inspect(archive)?;
    fs::create_dir_all(safety_dir).map_err(|e| e.to_string())?;
    let stem = format!("vor_wiederherstellung_{}", now.format("%Y%m%d_%H%M%S"));
    let safety = unique_path(safety_dir, &stem, ".zip").map_err(|e| e.to_string())?;
    create_backup(root, &safety, version, now)
        .map_err(|e| format!("Sicherung des aktuellen Stands fehlgeschlagen: {e}"))?;
    let file = fs::File::open(archive).map_err(|e| e.to_string())?;
    let mut zip = ZipArchive::new(file).map_err(|e| e.to_string())?;
    for name in &info.files {
        let Some(relative) = safe_relative(name) else { continue };
        let mut entry = zip.by_name(name).map_err(|e| e.to_string())?;
        let mut data = Vec::new();
        entry.read_to_end(&mut data).map_err(|e| format!("{name}: {e}"))?;
        let target = root.join(relative);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        atomic_write(&target, &data, true).map_err(|e| format!("{name}: {e}"))?;
    }
    Ok((info, safety))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_and_restore() {
        let base = std::env::temp_dir().join(format!("deckellink-databackup-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let root = base.join("data");
        fs::create_dir_all(root.join("library/info")).unwrap();
        fs::create_dir_all(root.join("backups")).unwrap();
        fs::write(root.join("tools.json"), b"{\"tools\": []}").unwrap();
        fs::write(root.join("library/TEIL.nc"), b"N10 M30\r\n").unwrap();
        fs::write(root.join("library/info/TEIL.json"), b"{}").unwrap();
        fs::write(root.join("backups/old.json"), b"old").unwrap();
        let now = DateTime::parse_from_rfc3339("2026-11-28T12:00:00+01:00").unwrap();
        let target = base.join("sicherung.zip");
        let summary = create_backup(&root, &target, "0.9", &now).unwrap();
        assert_eq!(summary.files, 3);
        assert!(create_backup(&root, &target, "0.9", &now).is_err(), "never overwrites");
        let info = inspect(&target).unwrap();
        assert!(info.files.contains(&"library/TEIL.nc".to_string()));
        assert!(!info.files.iter().any(|f| f.starts_with("backups")));
        // change the data, then restore
        fs::write(root.join("library/TEIL.nc"), b"kaputt").unwrap();
        fs::write(root.join("neu.txt"), b"bleibt").unwrap();
        let (_, safety) = restore(&target, &root, &root.join("backups"), "0.9", &now).unwrap();
        assert_eq!(fs::read(root.join("library/TEIL.nc")).unwrap(), b"N10 M30\r\n");
        assert!(root.join("neu.txt").is_file());
        assert!(inspect(&safety).unwrap().files.contains(&"neu.txt".to_string()));
        // archives without manifest or with unsafe paths are refused
        let bad = base.join("bad.zip");
        let mut zip = ZipWriter::new(fs::File::create(&bad).unwrap());
        zip.start_file("../evil.txt", SimpleFileOptions::default()).unwrap();
        zip.write_all(b"x").unwrap();
        zip.start_file(MANIFEST, SimpleFileOptions::default()).unwrap();
        zip.write_all(b"{}").unwrap();
        zip.finish().unwrap();
        assert!(inspect(&bad).unwrap_err().contains("Unzulässiger Pfad"));
        let _ = fs::remove_dir_all(&base);
    }
}
