//! Copying files between the local folders and a network folder (both directions). Nothing is
//! ever overwritten: a file with the same name and the same content is skipped, one with a
//! different content is stored under a new name (`_001`, ...). The sources stay unchanged.

use std::path::{Path, PathBuf};

use crate::storage::{unique_path, write_new_file};

/// Result of [`copy_files`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CopyReport {
    /// Copied under the same name.
    pub copied: Vec<PathBuf>,
    /// Name existed with other content: stored under this new name.
    pub renamed: Vec<PathBuf>,
    /// Same name and content already in the target: nothing to do.
    pub same: Vec<String>,
    /// File name and German reason.
    pub failed: Vec<(String, String)>,
}

impl CopyReport {
    pub fn ok(&self) -> bool {
        self.failed.is_empty()
    }

    /// German summary, e.g. "3 kopiert, 1 schon vorhanden".
    pub fn summary(&self) -> String {
        let mut parts = vec![format!("{} kopiert", self.copied.len() + self.renamed.len())];
        if !self.renamed.is_empty() {
            let names: Vec<String> = self
                .renamed
                .iter()
                .map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
                .collect();
            parts.push(format!("{} unter neuem Namen, weil anders als vorhanden ({})", names.len(), names.join(", ")));
        }
        if !self.same.is_empty() {
            parts.push(format!("{} schon vorhanden", self.same.len()));
        }
        if !self.failed.is_empty() {
            let text: Vec<String> = self.failed.iter().map(|(n, e)| format!("{n}: {e}")).collect();
            parts.push(format!("FEHLGESCHLAGEN: {}", text.join("; ")));
        }
        parts.join(", ")
    }
}

fn name_of(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Copy `files` into `target` (created if missing) without overwriting anything.
pub fn copy_files(files: &[PathBuf], target: &Path) -> CopyReport {
    let mut report = CopyReport::default();
    if let Err(err) = std::fs::create_dir_all(target) {
        report.failed.push((target.display().to_string(), format!("Ordner nicht erreichbar: {err}")));
        return report;
    }
    for file in files {
        let name = name_of(file);
        let data = match std::fs::read(file) {
            Ok(d) => d,
            Err(err) => {
                report.failed.push((name, format!("nicht lesbar: {err}")));
                continue;
            }
        };
        let dest = target.join(&name);
        if dest.exists() {
            if std::fs::read(&dest).is_ok_and(|d| d == data) {
                report.same.push(name);
                continue;
            }
            let stem = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let suffix = file.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
            match unique_path(target, &stem, &suffix)
                .map_err(|e| e.to_string())
                .and_then(|p| write_new_file(&p, &data).map(|()| p).map_err(|e| e.to_string()))
            {
                Ok(p) => report.renamed.push(p),
                Err(err) => report.failed.push((name, err)),
            }
            continue;
        }
        match write_new_file(&dest, &data) {
            Ok(()) => report.copied.push(dest),
            Err(err) => report.failed.push((name, err.to_string())),
        }
    }
    report
}

/// Files directly in `dir` (not recursive), sorted by name.
pub fn files_in(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{} nicht erreichbar: {e}", dir.display()))?;
    let mut files: Vec<PathBuf> = entries.filter_map(Result::ok).map(|e| e.path()).filter(|p| p.is_file()).collect();
    files.sort();
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_without_overwriting() {
        let root = std::env::temp_dir().join(format!("deckellink-filecopy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (src, dst) = (root.join("lokal"), root.join("netz").join("sub"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("a.nc"), b"%10\r\n").unwrap();
        std::fs::write(src.join("b.nc"), b"%20\r\n").unwrap();
        let files = files_in(&src).unwrap();
        let first = copy_files(&files, &dst);
        assert_eq!(first.copied.len(), 2, "{first:?}");
        // second time: same content is skipped
        let again = copy_files(&files, &dst);
        assert_eq!((again.copied.len(), again.same.len()), (0, 2));
        // changed file: kept under a new name, the old one stays
        std::fs::write(src.join("a.nc"), b"%10\r\nN10\r\n").unwrap();
        let changed = copy_files(&files, &dst);
        assert_eq!(changed.renamed, vec![dst.join("a_001.nc")]);
        assert_eq!(std::fs::read(dst.join("a.nc")).unwrap(), b"%10\r\n");
        assert!(changed.summary().contains("unter neuem Namen"));
        assert!(files_in(&root.join("fehlt")).is_err());
        let missing = copy_files(&[src.join("fehlt.nc")], &dst);
        assert!(!missing.ok());
        let _ = std::fs::remove_dir_all(&root);
    }
}
