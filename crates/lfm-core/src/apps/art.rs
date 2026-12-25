//! ART (artpixls/ART). Verified against tag 1.26.12:
//! - `src/gui/options.cc:2035` reads `[Lensfun] DBDirectory`; the global
//!   `<base>/options` is read first, then the user's (`options.cc:2811-2862`).
//! - `src/engine/init.cc:98-108`: empty -> `Load()`, and if that fails
//!   `LoadDirectory(<base>/share/lensfun)`; absolute -> `LoadDirectory(v)`;
//!   relative -> `LoadDirectory(<base>/v)`.
//! - `src/engine/rtlensfun.cc:302-363`: `LoadDirectory` = only `*.xml`
//!   directly in the dir.
//! - `src/engine/rtlensfun.cc:427-460`: auto-match = `FindLenses(camera,
//!   NULL, lens)`, then split "maker model" at each space.
//! - `.github/workflows/linux.yml:107-113`: the AppImage bundles Lensfun
//!   v0.3.4 built from source (prefix /usr/local).

use super::{join, AppKind, AppSpec, LensSearch};
use crate::lookup::{LoadPlan, Loc};
use crate::options::DbDirSetting;

fn plan(setting: Option<&DbDirSetting>, base: Option<&Loc>, bundled: Option<&Loc>) -> LoadPlan {
    let v = setting.map(|s| s.value.trim()).unwrap_or("");
    let fallback = || {
        bundled.cloned().or_else(|| base.map(|b| join(b, "share/lensfun"))).unwrap_or(Loc {
            shown: "<ART base>/share/lensfun".into(),
            host: "/nonexistent".into(),
        })
    };
    if v.is_empty() {
        LoadPlan::DefaultElseDir(fallback())
    } else if v.starts_with('/') {
        LoadPlan::Dir(Loc { shown: v.to_string(), host: v.into() })
    } else {
        match base {
            Some(b) => LoadPlan::Dir(join(b, v)),
            None => LoadPlan::Dir(Loc { shown: format!("<ART base>/{v}"), host: "/nonexistent".into() }),
        }
    }
}

fn marker(entries: &[String]) -> Option<String> {
    let has = |e: &str| entries.iter().any(|x| x == e);
    (has("ART") && has("AboutThisBuild.txt")).then(|| String::new())
}

pub const SPEC: AppSpec = AppSpec {
    kind: AppKind::Art,
    name: "ART",
    binaries: &["ART"],
    flatpak_ids: &["us.pixls.art.ART"],
    options_dir: Some("ART"),
    native_data_dirs: &["/usr/share/ART", "/usr/local/share/ART"],
    native_lens_objects: &[],
    bundle_marker: marker,
    lens_search: LensSearch::SplitMaker,
    plan,
    rule_source: "ART 1.26.12 src/engine/init.cc:98-108, src/engine/rtlensfun.cc:302-363",
};

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &str) -> DbDirSetting {
        DbDirSetting { value: v.into(), source: "user".into() }
    }

    #[test]
    fn relative_is_base_dir_only() {
        let base = Loc { shown: "<AppImage>".into(), host: "/c".into() };
        assert_eq!(
            plan(Some(&s("share/lensfun")), Some(&base), None),
            LoadPlan::Dir(Loc { shown: "<AppImage>/share/lensfun".into(), host: "/c/share/lensfun".into() })
        );
        assert!(matches!(plan(Some(&s("")), Some(&base), None), LoadPlan::DefaultElseDir(_)));
        assert!(matches!(plan(None, Some(&base), None), LoadPlan::DefaultElseDir(_)));
        assert_eq!(plan(Some(&s("/x/db")), None, None), LoadPlan::Dir(Loc { shown: "/x/db".into(), host: "/x/db".into() }));
    }
}
