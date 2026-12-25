//! One adapter per supported app. Each holds the app's verified facts
//! (binary names, Flatpak id, options file, DB-path rule); adding an app is
//! one more file here plus an entry in `ALL`.

pub mod art;
pub mod darktable;
pub mod rawtherapee;

use crate::lookup::{LoadPlan, Loc};
use crate::options::DbDirSetting;
use serde::Serialize;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum AppKind {
    Art,
    RawTherapee,
    Darktable,
}

/// How the app's own lens lookup calls Lensfun.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LensSearch {
    SplitMaker,
    Plain,
}

pub struct AppSpec {
    pub kind: AppKind,
    pub name: &'static str,
    /// Native executable names looked up on PATH.
    pub binaries: &'static [&'static str],
    pub flatpak_ids: &'static [&'static str],
    /// `$XDG_CONFIG_HOME/<dir>/options` (None: app has no DBDirectory key).
    pub options_dir: Option<&'static str>,
    /// Data dir of a native install (holds the global `options` file and is
    /// the base for a relative DBDirectory).
    pub native_data_dirs: &'static [&'static str],
    /// Shared object that links liblensfun, if not the main binary.
    pub native_lens_objects: &'static [&'static str],
    /// Recognise an AppImage / extracted bundle from its file list.
    pub bundle_marker: fn(&[String]) -> Option<String>,
    pub lens_search: LensSearch,
    /// Verified DB-path rule. `base` is the app's base/data dir,
    /// `bundled` its bundled DB dir if any.
    pub plan: fn(setting: Option<&DbDirSetting>, base: Option<&Loc>, bundled: Option<&Loc>) -> LoadPlan,
    /// Source references for the rule (shown in the report).
    pub rule_source: &'static str,
}

pub const ALL: &[&AppSpec] = &[&art::SPEC, &rawtherapee::SPEC, &darktable::SPEC];

pub fn spec(kind: AppKind) -> &'static AppSpec {
    ALL.iter().find(|s| s.kind == kind).expect("every AppKind has a spec")
}

/// `base/rel` as both shown and host paths.
pub fn join(base: &Loc, rel: &str) -> Loc {
    Loc { shown: format!("{}/{}", base.shown.trim_end_matches('/'), rel), host: base.host.join(rel) }
}
