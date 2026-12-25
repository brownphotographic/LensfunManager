//! Which directories a Lensfun build actually reads, given how the host app
//! calls it. Every rule here is taken from source - see README "Lookup
//! rules" for file/line references.

use crate::dbscan::{self, DbDir, DbFile};
use serde::Serialize;
use std::path::PathBuf;

/// A path as the app sees it (`shown`) and where the doctor can read it
/// (`host`) - these differ for AppImage contents (extracted to the cache)
/// and Flatpak sandboxes.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Loc {
    pub shown: String,
    pub host: PathBuf,
}

/// Facts about one Lensfun library build.
#[derive(Debug, Clone, Serialize)]
pub struct LensfunBuild {
    /// Newest `<lensdatabase version>` it accepts (`LF_MAX_DATABASE_VERSION`):
    /// 1 for 0.3.x, 2 for 0.3.95+.
    pub max_db: i64,
    /// Compiled-in `CONF_DATADIR` (e.g. `/usr/share/lensfun`).
    pub conf_datadir: String,
    /// Compiled-in `SYSTEM_DB_UPDATE_PATH`.
    pub system_updates: String,
}

impl LensfunBuild {
    pub fn subdir(&self) -> String {
        format!("version_{}", self.max_db)
    }
}

/// How the app hands the database to Lensfun.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "kind", content = "dir")]
pub enum LoadPlan {
    /// `lfDatabase::Load()` - Lensfun's own default lookup.
    Default,
    /// `LoadDirectory(dir)` only (ART/RT with a non-empty DBDirectory).
    Dir(Loc),
    /// `Load()`, and only if that reports failure, `LoadDirectory(dir)`
    /// (ART with an empty DBDirectory, `init.cc:98-102`).
    DefaultElseDir(Loc),
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Readness {
    Read,
    NotRead,
    /// Read only if the default lookup loads nothing.
    FallbackOnly,
}

#[derive(Debug, Clone, Serialize)]
pub struct Source {
    pub loc: Loc,
    pub role: String,
    pub readness: Readness,
    pub why: String,
    pub dir: DbDir,
}

/// Would this build accept the file? (static prediction; the probe confirms)
pub fn file_loadable(f: &DbFile, build: &LensfunBuild) -> Result<(), String> {
    if f.dangling {
        return Err("dangling symlink".into());
    }
    let s = &f.summary;
    if let Some(e) = &s.parse_error {
        return Err(format!("XML error: {e}"));
    }
    let v = s.db_version.unwrap_or(0);
    if v > build.max_db {
        return Err(format!(
            "database version {v}, but this Lensfun's newest supported is {} - the whole file is rejected",
            build.max_db
        ));
    }
    let bad = s.unsupported_models(build.max_db);
    if !bad.is_empty() {
        return Err(format!(
            "uses {} which this Lensfun cannot parse - parsing stops there and the rest of the file is lost",
            bad.join(", ")
        ));
    }
    Ok(())
}

fn dir_loads_something(d: &DbDir, build: &LensfunBuild) -> bool {
    d.files.iter().any(|f| file_loadable(f, build).is_ok())
}

/// `home_lensfun` is `$XDG_DATA_HOME/lensfun` as the app sees it.
pub fn resolve(
    plan: &LoadPlan,
    build: &LensfunBuild,
    home_lensfun: &Loc,
    map: &dyn Fn(&str) -> PathBuf,
) -> Vec<Source> {
    let mk = |loc: Loc, role: &str, readness: Readness, why: String| {
        let dir = dbscan::scan_dir(&loc.host, true);
        Source { loc, role: role.into(), readness, why, dir }
    };
    let join = |base: &str, rest: &str| {
        let shown = format!("{}/{}", base.trim_end_matches('/'), rest);
        Loc { host: map(&shown), shown }
    };

    let default_sources = |fallback_note: Option<&str>| -> Vec<Source> {
        let sub = build.subdir();
        let main = join(&build.conf_datadir, &sub);
        let sysupd = join(&build.system_updates, &sub);
        let userupd = Loc {
            shown: format!("{}/updates/{sub}", home_lensfun.shown),
            host: home_lensfun.host.join("updates").join(&sub),
        };
        let (tm, ts, tu) =
            (dbscan::read_timestamp(&main.host), dbscan::read_timestamp(&sysupd.host), dbscan::read_timestamp(&userupd.host));
        // Lensfun 0.3.4 database.cpp:112-121 / master database.cpp:88-97.
        let chosen = if tm > ts {
            if tu > tm { 2 } else { 0 }
        } else if tu > ts {
            2
        } else {
            1
        };
        let ts_note = format!("timestamps: system {tm}, system-updates {ts}, user-updates {tu}; the newest one wins");
        let mut v = Vec::new();
        for (i, (loc, role)) in [(main, "system DB"), (sysupd, "system updates"), (userupd, "user updates")].into_iter().enumerate() {
            let (r, why) = if i == chosen {
                (Readness::Read, format!("selected - {ts_note}"))
            } else {
                (Readness::NotRead, format!("not selected - {ts_note}"))
            };
            v.push(mk(loc, role, r, why));
        }
        v.push(mk(
            home_lensfun.clone(),
            "user dir",
            Readness::Read,
            "always loaded after the system DB; only *.xml directly in it, sub-directories are not scanned".into(),
        ));
        // Commonly assumed, but never read by Load() in 0.3.4 or master:
        // any version_N/ inside the user dir.
        let mut subs: Vec<String> = std::fs::read_dir(&home_lensfun.host)
            .map(|rd| {
                rd.flatten()
                    .filter(|e| e.path().is_dir())
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .filter(|n| n.starts_with("version_"))
                    .collect()
            })
            .unwrap_or_default();
        subs.sort();
        for n in subs {
            let loc = Loc { shown: format!("{}/{n}", home_lensfun.shown), host: home_lensfun.host.join(&n) };
            v.push(mk(loc, "user versioned dir", Readness::NotRead, format!("Lensfun never scans {n}/ inside the user dir")));
        }
        if let Some(n) = fallback_note {
            for s in v.iter_mut() {
                s.why.push_str(n);
            }
        }
        v
    };

    match plan {
        LoadPlan::Default => default_sources(None),
        LoadPlan::Dir(loc) => {
            let mut v = vec![mk(
                loc.clone(),
                "app DB directory",
                Readness::Read,
                "the app's DBDirectory: only *.xml directly in it are loaded, nothing else".into(),
            )];
            // Show what is *not* read, so a user file elsewhere is explained.
            for mut s in default_sources(None) {
                if s.dir.exists {
                    s.readness = Readness::NotRead;
                    s.why = "ignored - the app passes its own DBDirectory, so Lensfun's default lookup never runs".into();
                    v.push(s);
                }
            }
            v
        }
        LoadPlan::DefaultElseDir(loc) => {
            let mut v = default_sources(None);
            // 0.3.x: Load() succeeds when *any* file in the selected system
            // dir or the user dir loads (database.cpp:124-126); master only
            // looks at the system dir's result.
            let ok = v.iter().filter(|s| s.readness == Readness::Read).any(|s| {
                (build.max_db < 2 || s.role != "user dir") && dir_loads_something(&s.dir, build)
            });
            let fb = mk(loc.clone(), "fallback dir", Readness::FallbackOnly, String::new());
            let mut fb = fb;
            if ok {
                fb.readness = Readness::NotRead;
                fb.why = "fallback not used - the default lookup loaded something".into();
                if !v.iter().any(|s| s.role != "user dir" && s.readness == Readness::Read && dir_loads_something(&s.dir, build)) {
                    fb.why.push_str(
                        " (only user files loaded, so the stock lens database is MISSING in this setup)",
                    );
                }
            } else {
                fb.readness = Readness::Read;
                fb.why = "fallback used - the default lookup loaded nothing".into();
                for s in v.iter_mut() {
                    s.readness = Readness::NotRead;
                }
            }
            v.push(fb);
            v
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn build() -> LensfunBuild {
        LensfunBuild { max_db: 1, conf_datadir: "/usr/share/lensfun".into(), system_updates: "/var/lib/lensfun-updates".into() }
    }

    fn setup() -> (tempfile::TempDir, Loc, Box<dyn Fn(&str) -> PathBuf>) {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().to_path_buf();
        let sys = root.join("usr/share/lensfun/version_1");
        fs::create_dir_all(&sys).unwrap();
        fs::write(sys.join("timestamp.txt"), "100").unwrap();
        fs::write(sys.join("rf-leica.xml"), r#"<lensdatabase version="1"></lensdatabase>"#).unwrap();
        fs::create_dir_all(root.join("var/lib/lensfun-updates")).unwrap();
        let home = root.join("home/.local/share/lensfun");
        fs::create_dir_all(home.join("version_2")).unwrap();
        fs::write(home.join("mine.xml"), r#"<lensdatabase version="2"></lensdatabase>"#).unwrap();
        let loc = Loc { shown: "~/.local/share/lensfun".into(), host: home };
        let r2 = root.clone();
        (t, loc, Box::new(move |p: &str| r2.join(p.trim_start_matches('/'))))
    }

    #[test]
    fn default_reads_system_and_flat_user_dir_only() {
        let (_t, home, map) = setup();
        let v = resolve(&LoadPlan::Default, &build(), &home, &*map);
        let read: Vec<_> = v.iter().filter(|s| s.readness == Readness::Read).map(|s| s.role.as_str()).collect();
        assert_eq!(read, vec!["system DB", "user dir"]);
        assert!(v.iter().any(|s| s.role == "user versioned dir" && s.readness == Readness::NotRead));
        let user = v.iter().find(|s| s.role == "user dir").unwrap();
        let err = file_loadable(&user.dir.files[0], &build()).unwrap_err();
        assert!(err.contains("version 2"), "{err}");
    }

    #[test]
    fn newer_user_updates_win() {
        let (_t, home, map) = setup();
        let uu = home.host.join("updates/version_1");
        fs::create_dir_all(&uu).unwrap();
        fs::write(uu.join("timestamp.txt"), "200").unwrap();
        let v = resolve(&LoadPlan::Default, &build(), &home, &*map);
        assert_eq!(v.iter().find(|s| s.role == "user updates").unwrap().readness, Readness::Read);
        assert_eq!(v.iter().find(|s| s.role == "system DB").unwrap().readness, Readness::NotRead);
    }

    #[test]
    fn explicit_dir_ignores_everything_else() {
        let (t, home, map) = setup();
        let bundled = t.path().join("bundle/share/lensfun");
        fs::create_dir_all(&bundled).unwrap();
        let plan = LoadPlan::Dir(Loc { shown: "<AppImage>/share/lensfun".into(), host: bundled });
        let v = resolve(&plan, &build(), &home, &*map);
        assert_eq!(v.iter().filter(|s| s.readness == Readness::Read).count(), 1);
        assert_eq!(v.iter().find(|s| s.role == "user dir").unwrap().readness, Readness::NotRead);
    }

    #[test]
    fn fallback_only_when_default_loads_nothing() {
        let (t, home, _map) = setup();
        let empty_root = t.path().join("nothing");
        let map2 = move |p: &str| empty_root.join(p.trim_start_matches('/'));
        let plan = LoadPlan::DefaultElseDir(Loc { shown: "b".into(), host: t.path().join("b") });
        let v = resolve(&plan, &build(), &home, &map2);
        // user file is v2 -> rejected, system dir missing -> fallback used
        assert_eq!(v.last().unwrap().readness, Readness::Read);
    }
}
