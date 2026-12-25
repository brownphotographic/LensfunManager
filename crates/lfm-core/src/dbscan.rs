//! What is physically in a Lensfun database directory. Mirrors Lensfun's own
//! `LoadDirectory`: only `*.xml` directly inside the directory, no recursion
//! (0.3.4 `database.cpp:63-92`; master's `Load(dir)` behaves the same).

use crate::xmlinspect::{self, XmlSummary};
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct DbFile {
    pub path: PathBuf,
    /// Where a symlink points (as written in the link).
    pub symlink_target: Option<PathBuf>,
    /// The symlink exists but its target does not.
    pub dangling: bool,
    pub summary: XmlSummary,
}

#[derive(Debug, Clone, Serialize)]
pub struct DbDir {
    pub path: PathBuf,
    pub exists: bool,
    /// `timestamp.txt` value as Lensfun 0.3.4 `_lf_read_database_timestamp`
    /// reads it: -1 when the dir is missing or empty, 0 when there is no
    /// timestamp.txt, otherwise its number.
    pub timestamp: i64,
    pub files: Vec<DbFile>,
    /// Sub-directories (never scanned by `LoadDirectory`) - e.g. a stray
    /// `version_2/` inside `~/.local/share/lensfun`.
    pub subdirs: Vec<String>,
    /// Distinct `<lensdatabase version>` values in this dir.
    pub formats: Vec<i64>,
}

/// Lensfun 0.3.4 `auxfun.cpp:464` semantics.
pub fn read_timestamp(dir: &Path) -> i64 {
    let Ok(mut rd) = std::fs::read_dir(dir) else { return -1 };
    if rd.next().is_none() {
        return -1;
    }
    match std::fs::read_to_string(dir.join("timestamp.txt")) {
        // ifstream >> long: leading whitespace skipped, garbage leaves -1.
        Ok(t) => t.split_whitespace().next().and_then(|n| n.parse().ok()).unwrap_or(-1),
        Err(_) => 0,
    }
}

pub fn scan_dir(path: &Path, inspect: bool) -> DbDir {
    let mut d = DbDir {
        path: path.to_path_buf(),
        exists: path.is_dir(),
        timestamp: read_timestamp(path),
        files: vec![],
        subdirs: vec![],
        formats: vec![],
    };
    let Ok(rd) = std::fs::read_dir(path) else { return d };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().into_owned();
        let p = e.path();
        let link = std::fs::read_link(&p).ok();
        if p.is_dir() {
            d.subdirs.push(name);
            continue;
        }
        if !name.ends_with(".xml") {
            continue;
        }
        let dangling = link.is_some() && !p.exists();
        let summary = if inspect && !dangling { xmlinspect::inspect_file(&p) } else { XmlSummary::default() };
        if let Some(v) = summary.db_version {
            if !d.formats.contains(&v) {
                d.formats.push(v);
            }
        }
        d.files.push(DbFile { path: p, symlink_target: link, dangling, summary });
    }
    d.formats.sort();
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_mirrors_lensfun_rules() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        std::fs::write(d.join("a.xml"), r#"<lensdatabase version="1"></lensdatabase>"#).unwrap();
        std::fs::write(d.join("notes.txt"), "x").unwrap();
        std::fs::create_dir(d.join("version_2")).unwrap();
        std::fs::write(d.join("version_2/b.xml"), r#"<lensdatabase version="2"></lensdatabase>"#).unwrap();
        std::os::unix::fs::symlink(d.join("gone.xml"), d.join("dangling.xml")).unwrap();
        let s = scan_dir(d, true);
        assert_eq!(s.files.len(), 2);
        assert!(s.files.iter().any(|f| f.dangling));
        assert_eq!(s.subdirs, vec!["version_2"]);
        assert_eq!(s.formats, vec![1]);
        assert_eq!(s.timestamp, 0);
    }

    #[test]
    fn timestamp_semantics() {
        let t = tempfile::tempdir().unwrap();
        assert_eq!(read_timestamp(&t.path().join("missing")), -1);
        assert_eq!(read_timestamp(t.path()), -1); // empty
        std::fs::write(t.path().join("timestamp.txt"), "1645386247\n").unwrap();
        assert_eq!(read_timestamp(t.path()), 1645386247);
    }
}
