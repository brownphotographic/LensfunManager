//! RawTherapee. Verified against tag 5.13:
//! - `rtengine/init.cc:66-78`: empty or absolute DBDirectory ->
//!   `LFDatabase::init(v)` (empty = `Load()`); relative -> `<base>/v`; only
//!   if that fails, the build-time bundle dir (none in distro packages).
//! - `rtengine/rtlensfun.cc:621-660`: auto-match uses the same
//!   full-string-then-split-maker strategy as ART.

use super::{join, AppKind, AppSpec, LensSearch};
use crate::lookup::{LoadPlan, Loc};
use crate::options::DbDirSetting;

fn plan(setting: Option<&DbDirSetting>, base: Option<&Loc>, bundled: Option<&Loc>) -> LoadPlan {
    let v = setting.map(|s| s.value.trim()).unwrap_or("");
    if v.is_empty() {
        match bundled {
            Some(b) => LoadPlan::DefaultElseDir(b.clone()),
            None => LoadPlan::Default,
        }
    } else if v.starts_with('/') {
        LoadPlan::Dir(Loc { shown: v.to_string(), host: v.into() })
    } else {
        match base {
            Some(b) => LoadPlan::Dir(join(b, v)),
            None => LoadPlan::Dir(Loc { shown: format!("<RT base>/{v}"), host: "/nonexistent".into() }),
        }
    }
}

fn marker(entries: &[String]) -> Option<String> {
    entries.iter().find(|e| e.ends_with("bin/rawtherapee") || *e == "rawtherapee").map(|_| String::new())
}

pub const SPEC: AppSpec = AppSpec {
    kind: AppKind::RawTherapee,
    name: "RawTherapee",
    binaries: &["rawtherapee"],
    flatpak_ids: &["com.rawtherapee.RawTherapee"],
    options_dir: Some("RawTherapee"),
    native_data_dirs: &["/usr/share/rawtherapee", "/usr/local/share/rawtherapee"],
    native_lens_objects: &[],
    bundle_marker: marker,
    lens_search: LensSearch::SplitMaker,
    plan,
    rule_source: "RawTherapee 5.13 rtengine/init.cc:66-78",
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_is_default_lookup() {
        let s = DbDirSetting { value: "".into(), source: "user".into() };
        assert_eq!(plan(Some(&s), None, None), LoadPlan::Default);
    }
}
