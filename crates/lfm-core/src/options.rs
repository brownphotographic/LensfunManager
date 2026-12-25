//! ART / RawTherapee `options` files are GLib key files (INI).

use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Default, Clone)]
pub struct KeyFile {
    pub groups: BTreeMap<String, BTreeMap<String, String>>,
}

impl KeyFile {
    pub fn parse(text: &str) -> KeyFile {
        let mut kf = KeyFile::default();
        let mut group = String::new();
        for line in text.lines() {
            let l = line.trim();
            if l.is_empty() || l.starts_with('#') {
                continue;
            }
            if let Some(g) = l.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
                group = g.to_string();
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                kf.groups.entry(group.clone()).or_default().insert(k.trim().to_string(), v.trim_start().to_string());
            }
        }
        kf
    }

    pub fn load(path: &Path) -> Option<KeyFile> {
        std::fs::read_to_string(path).ok().map(|t| KeyFile::parse(&t))
    }

    /// `Some("")` when the key exists but is empty - which matters: ART treats
    /// an empty DBDirectory as "use Lensfun's default lookup".
    pub fn get(&self, group: &str, key: &str) -> Option<&str> {
        self.groups.get(group)?.get(key).map(String::as_str)
    }
}

/// Where a DBDirectory value came from.
#[derive(Debug, Clone, serde::Serialize, PartialEq)]
pub struct DbDirSetting {
    pub value: String,
    pub source: String,
}

/// ART and RT read the global options file in the app's base dir first, then
/// the user's, whose keys override (ART `options.cc:2811-2862`). ART's one
/// exception: on the first run of a new version, if the global value changed
/// and the user value is relative, the global value wins.
pub fn effective_db_directory(global: Option<(&str, &KeyFile)>, user: Option<(&str, &KeyFile)>) -> Option<DbDirSetting> {
    let pick = |(name, kf): (&str, &KeyFile)| {
        kf.get("Lensfun", "DBDirectory").map(|v| DbDirSetting { value: v.to_string(), source: name.to_string() })
    };
    user.and_then(pick).or_else(|| global.and_then(pick))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lensfun_group() {
        let kf = KeyFile::parse("[General]\nX=1\n\n[Lensfun]\nDBDirectory=share/lensfun\n\n[Metadata]\nA=b\n");
        assert_eq!(kf.get("Lensfun", "DBDirectory"), Some("share/lensfun"));
        let empty = KeyFile::parse("[Lensfun]\nDBDirectory=\n");
        assert_eq!(empty.get("Lensfun", "DBDirectory"), Some(""));
        assert_eq!(empty.get("Lensfun", "Nope"), None);
    }

    #[test]
    fn user_overrides_global() {
        let g = KeyFile::parse("[Lensfun]\nDBDirectory=share/lensfun\n");
        let u = KeyFile::parse("[Lensfun]\nDBDirectory=\n");
        let e = effective_db_directory(Some(("global", &g)), Some(("user", &u))).unwrap();
        assert_eq!(e, DbDirSetting { value: "".into(), source: "user".into() });
        let u2 = KeyFile::parse("[General]\n");
        let e = effective_db_directory(Some(("global", &g)), Some(("user", &u2))).unwrap();
        assert_eq!(e.source, "global");
    }
}
