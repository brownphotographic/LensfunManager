//! Identify a liblensfun build: where it is, what package owns it, and the
//! compiled-in constants that decide its lookup (`version_N`, CONF_DATADIR,
//! SYSTEM_DB_UPDATE_PATH) - read straight from the binary's string table.

use crate::ctx::Ctx;
use crate::lookup::LensfunBuild;
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct LibInfo {
    /// Path as the app loads it.
    pub shown: String,
    /// Readable copy for the doctor (same as `shown` unless extracted).
    pub host: PathBuf,
    /// e.g. `0.3.4` from the soname file, or None for bundled `.so.1`.
    pub version: Option<String>,
    /// e.g. `lensfun-0.3.4-14.fc45.x86_64 (rpm)` or `bundled in AppImage`.
    pub provenance: String,
    pub build: Option<LensfunBuild>,
}

/// Printable ASCII runs of length >= 6 (like `strings`).
pub fn strings(bytes: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = Vec::new();
    for &b in bytes {
        if (0x20..0x7f).contains(&b) {
            cur.push(b);
        } else {
            if cur.len() >= 6 {
                out.push(String::from_utf8_lossy(&cur).into_owned());
            }
            cur.clear();
        }
    }
    out
}

/// Derive build constants from the library's strings.
pub fn build_from_strings(strs: &[String]) -> Option<LensfunBuild> {
    let max_db = if strs.iter().any(|s| s == "version_2") {
        2
    } else if strs.iter().any(|s| s == "version_1") {
        1
    } else {
        return None;
    };
    let conf_datadir = strs
        .iter()
        .find(|s| s.starts_with('/') && s.ends_with("/lensfun") && !s.contains("updates"))
        .cloned()
        .unwrap_or_else(|| "/usr/share/lensfun".into());
    let system_updates = strs
        .iter()
        .find(|s| s.starts_with('/') && s.ends_with("lensfun-updates"))
        .cloned()
        .unwrap_or_else(|| "/var/lib/lensfun-updates".into());
    Some(LensfunBuild { max_db, conf_datadir, system_updates })
}

pub fn inspect(ctx: &Ctx, shown: &str, host: &Path, provenance: String) -> LibInfo {
    let real = std::fs::canonicalize(host).unwrap_or_else(|_| host.to_path_buf());
    let version = real
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_prefix("liblensfun.so."))
        .filter(|v| v.matches('.').count() >= 2)
        .map(str::to_string);
    let build = std::fs::read(&real).ok().and_then(|b| build_from_strings(&strings(&b)));
    let _ = ctx;
    LibInfo { shown: shown.to_string(), host: host.to_path_buf(), version, provenance, build }
}

/// `ldd` output line `liblensfun.so.1 => /lib64/liblensfun.so.1 (0x...)`.
pub fn lensfun_from_ldd(ldd: &str) -> Option<String> {
    ldd.lines().find(|l| l.trim_start().starts_with("liblensfun.so")).and_then(|l| {
        let (_, rhs) = l.split_once("=>")?;
        let p = rhs.trim().split_whitespace().next()?;
        p.starts_with('/').then(|| p.to_string())
    })
}

/// Find the Lensfun library a native binary (or plugin) links.
pub fn native(ctx: &Ctx, linked_object: &Path) -> Option<LibInfo> {
    let shown = ctx.display(linked_object);
    let out = ctx.run("ldd", &[&shown])?;
    let lib = lensfun_from_ldd(&out.stdout)?;
    let pkg = ctx
        .run("rpm", &["-qf", "--qf", "%{NAME}-%{VERSION}-%{RELEASE}.%{ARCH}", &lib])
        .filter(|o| o.ok())
        .map(|o| format!("{} (rpm)", o.stdout.trim()))
        .or_else(|| {
            ctx.run("dpkg", &["-S", &lib]).filter(|o| o.ok()).map(|o| format!("{} (dpkg)", o.stdout.split(':').next().unwrap_or("").trim()))
        })
        .unwrap_or_else(|| "system library".into());
    Some(inspect(ctx, &lib, &ctx.sys(&lib), pkg))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ldd() {
        let ldd = "\tlibfoo.so.1 => /lib64/libfoo.so.1 (0x1)\n\tliblensfun.so.1 => /lib64/liblensfun.so.1 (0x00007f00f22c2000)\n";
        assert_eq!(lensfun_from_ldd(ldd).as_deref(), Some("/lib64/liblensfun.so.1"));
        assert_eq!(lensfun_from_ldd("\tliblensfun.so.1 => not found\n"), None);
    }

    #[test]
    fn build_constants_from_strings() {
        let s: Vec<String> = ["junk", "version_1", "/usr/local/share/lensfun", "/var/lib/lensfun-updates"].iter().map(|s| s.to_string()).collect();
        let b = build_from_strings(&s).unwrap();
        assert_eq!(b.max_db, 1);
        assert_eq!(b.conf_datadir, "/usr/local/share/lensfun");
        let s2: Vec<String> = vec!["version_2".into()];
        assert_eq!(build_from_strings(&s2).unwrap().max_db, 2);
        assert!(build_from_strings(&[]).is_none());
    }

    #[test]
    fn strings_extracts_runs() {
        let v = strings(b"\x00\x01version_1\x00ab\x00/usr/share/lensfun\x00");
        assert_eq!(v, vec!["version_1", "/usr/share/lensfun"]);
    }
}
