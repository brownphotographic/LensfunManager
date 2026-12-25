//! darktable. Verified against release-5.6.1 `src/iop/lens.cc`:
//! - 3342-3395: with Lensfun < 0.3.95 it calls `Load()` first; only if that
//!   fails it retries with HomeDataDir pointed at
//!   `<datadir>/../lensfun/version_N`, then `<datadir>/../lensfun`.
//!   No config key controls this.
//! - 3445-3502: auto-match = `FindCamerasExt(exif_maker, exif_model)` with
//!   the raw EXIF Make/Model (`common/exif.cc:1412`), then
//!   `FindLenses(cam, NULL, sanitised_lens)` - no maker splitting.

use super::{join, AppKind, AppSpec, LensSearch};
use crate::lookup::{LoadPlan, Loc};
use crate::options::DbDirSetting;

fn plan(_setting: Option<&DbDirSetting>, base: Option<&Loc>, _bundled: Option<&Loc>) -> LoadPlan {
    match base {
        // base = <datadir>/.. (e.g. /usr/share)
        Some(b) => LoadPlan::DefaultElseDir(join(b, "lensfun/version_1")),
        None => LoadPlan::Default,
    }
}

fn marker(entries: &[String]) -> Option<String> {
    entries.iter().find(|e| e.ends_with("bin/darktable")).map(|_| String::new())
}

pub const SPEC: AppSpec = AppSpec {
    kind: AppKind::Darktable,
    name: "darktable",
    binaries: &["darktable"],
    flatpak_ids: &["org.darktable.Darktable"],
    options_dir: None,
    native_data_dirs: &["/usr/share", "/usr/local/share"],
    native_lens_objects: &[
        "/usr/lib64/darktable/plugins/liblens.so",
        "/usr/lib/darktable/plugins/liblens.so",
        "/usr/lib/x86_64-linux-gnu/darktable/plugins/liblens.so",
        "/usr/local/lib/darktable/plugins/liblens.so",
    ],
    bundle_marker: marker,
    lens_search: LensSearch::Plain,
    plan,
    rule_source: "darktable 5.6.1 src/iop/lens.cc:3342-3395",
};
