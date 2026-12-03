//! Version history of a program: every copy DeckelLink stored (fetched files, backups before
//! a change, complete backups) is a version. Versions are found by the program name in the
//! DIALOG 11 head, sorted newest first; consecutive identical copies are shown once. Files
//! are only read.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::parameters::difflib::unified_diff;
use crate::transfer::dnc_extern::same_content;

/// One stored copy of a program.
#[derive(Debug, Clone, PartialEq)]
pub struct Version {
    pub path: PathBuf,
    pub modified: SystemTime,
    pub size: u64,
}

const EXTENSIONS: [&str; 5] = ["nc", "d11", "txt", "tap", ""];

/// Program name of a file (first DIALOG 11 head).
pub fn program_of(data: &[u8]) -> Option<String> {
    crate::nc::d11::program_names(data).first().cloned()
}

/// All copies of program `name` in `dirs` (not recursive), newest first, without
/// consecutive duplicates. Unreadable files are skipped.
pub fn find_versions(dirs: &[PathBuf], name: &str) -> Vec<Version> {
    let mut seen: Vec<PathBuf> = Vec::new();
    let mut found: Vec<(Version, Vec<u8>)> = Vec::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else { continue };
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            let ext = path.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
            if !path.is_file() || !EXTENSIONS.contains(&ext.as_str()) {
                continue;
            }
            let canonical = path.canonicalize().unwrap_or_else(|_| path.clone());
            if seen.contains(&canonical) {
                continue;
            }
            seen.push(canonical);
            let Ok(data) = std::fs::read(&path) else { continue };
            if program_of(&data).as_deref() != Some(name) {
                continue;
            }
            let meta = entry.metadata().ok();
            let modified = meta.as_ref().and_then(|m| m.modified().ok()).unwrap_or(SystemTime::UNIX_EPOCH);
            let size = meta.map_or(0, |m| m.len());
            found.push((Version { path, modified, size }, data));
        }
    }
    found.sort_by(|a, b| b.0.modified.cmp(&a.0.modified).then_with(|| a.0.path.cmp(&b.0.path)));
    let mut out: Vec<Version> = Vec::new();
    let mut last: Option<Vec<u8>> = None;
    for (version, data) in found {
        if last.as_ref().is_some_and(|l| same_content(l, &data)) {
            continue;
        }
        last = Some(data);
        out.push(version);
    }
    out
}

/// Folders DeckelLink stores programs in: `dirs` plus every `CNC_Sicherung_*` folder in
/// `backups`.
pub fn version_dirs(dirs: &[PathBuf], backups: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = dirs.to_vec();
    out.push(backups.join("dnc_extern"));
    if let Ok(entries) = std::fs::read_dir(backups) {
        let mut full: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.is_dir() && p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("CNC_Sicherung_")))
            .collect();
        full.sort();
        out.extend(full);
    }
    out
}

fn lines(data: &[u8]) -> Vec<String> {
    let text = crate::library::decode_ascii(crate::transfer::dnc_extern::core_content(data));
    text.lines().map(|l| l.trim_end_matches('\r').to_string()).collect()
}

/// Line differences `old` → `new` (unified format, 2 lines of context); empty = same text.
pub fn diff_lines(old: &[u8], new: &[u8], old_label: &str, new_label: &str) -> Vec<String> {
    unified_diff(&lines(old), &lines(new), old_label, new_label, 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_newest_first_without_duplicates() {
        let root = std::env::temp_dir().join(format!("dl-history-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (a, b) = (root.join("a"), root.join("backups"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(b.join("CNC_Sicherung_1")).unwrap();
        let set = |path: &Path, text: &str, secs: u64| {
            std::fs::write(path, text).unwrap();
            let f = std::fs::File::options().write(true).open(path).unwrap();
            f.set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(secs)).unwrap();
        };
        set(&a.join("old.nc"), "%10\r\nN10 G0 X1\r\n", 100);
        set(&b.join("CNC_Sicherung_1").join("Programm_10.nc"), "\r\n%10\r\nN10 G0 X1\r\n\x04", 200);
        set(&a.join("new.nc"), "%10\r\nN10 G0 X2\r\n", 300);
        set(&a.join("other.nc"), "%20\r\nN10 G0 X2\r\n", 400);
        let dirs = version_dirs(&[a.clone(), a.clone()], &b);
        let v = find_versions(&dirs, "10");
        let names: Vec<String> = v.iter().map(|v| v.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
        // the backup equals old.nc (frame ignored): newest first, consecutive duplicates once
        assert_eq!(names, vec!["new.nc", "Programm_10.nc"]);
        let old = std::fs::read(&v[1].path).unwrap();
        let new = std::fs::read(&v[0].path).unwrap();
        let diff = diff_lines(&old, &new, "alt", "neu");
        assert!(diff.contains(&"-N10 G0 X1".to_string()) && diff.contains(&"+N10 G0 X2".to_string()), "{diff:?}");
        assert!(diff_lines(&old, &old, "a", "b").is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }
}
