//! Find Adobe's own LCP lens profiles already on this computer.
//!
//! Adobe ships them free with DNG Converter and Camera Raw, which on Linux run
//! under Wine (plain, Bottles or Lutris). They install to
//! `drive_c/ProgramData/Adobe/CameraRaw/LensProfiles/1.0/<Maker>/*.lcp`, and
//! profiles the user downloaded separately go to the per-user
//! `drive_c/users/<name>/AppData/Roaming/Adobe/CameraRaw/LensProfiles/1.0`.
//! Read-only: this only lists directories.

use crate::ctx::Ctx;
use crate::exif;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

const SHARED: &str = "drive_c/ProgramData/Adobe/CameraRaw/LensProfiles/1.0";
const PER_USER: &str = "AppData/Roaming/Adobe/CameraRaw/LensProfiles/1.0";

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Maker {
    pub name: String,
    /// What to import for this maker: its folder, or for "Other" the loose
    /// files (the top folder would pull in every maker).
    pub paths: Vec<PathBuf>,
    pub count: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct Source {
    /// Where it was found, in words ("Bottles “Adobe-DNG-Converter”").
    pub label: String,
    /// Other places holding the identical set.
    pub also_in: Vec<String>,
    pub dir: PathBuf,
    pub count: usize,
    pub makers: Vec<Maker>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Found {
    pub sources: Vec<Source>,
    /// Maker folder(s) to preselect: from the photo's camera, else from the
    /// makers already in the library.
    pub suggested: Vec<String>,
}

/// Wine prefixes in the usual places, each with a label.
fn prefixes(ctx: &Ctx) -> Vec<(String, PathBuf)> {
    let h = &ctx.home;
    let mut out = vec![("Wine (~/.wine)".to_string(), h.join(".wine"))];
    let groups: [(&str, PathBuf); 5] = [
        ("Bottles", h.join(".var/app/com.usebottles.bottles/data/bottles/bottles")),
        ("Bottles", ctx.data_home.join("bottles/bottles")),
        ("Wine prefix", ctx.data_home.join("wineprefixes")),
        ("Lutris", h.join("Games")),
        ("Wine prefix", h.join(".local/share/wineprefixes")),
    ];
    for (kind, dir) in groups {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        let mut v: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.join("drive_c").is_dir()).collect();
        v.sort();
        for p in v {
            let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
            out.push((format!("{kind} “{name}”"), p));
        }
    }
    out.dedup_by(|a, b| a.1 == b.1);
    out
}

fn lcps(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_file() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lcp"))).collect())
        .unwrap_or_default();
    v.sort();
    v
}

/// Makers = subfolders holding LCPs; loose LCPs at the top count as "Other".
fn makers(dir: &Path) -> Vec<Maker> {
    let Ok(rd) = fs::read_dir(dir) else { return vec![] };
    let mut v: Vec<Maker> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .map(|p| Maker { name: p.file_name().unwrap_or_default().to_string_lossy().to_string(), count: crate::convert::collect_lcps(std::slice::from_ref(&p)).len(), paths: vec![p] })
        .filter(|m| m.count > 0)
        .collect();
    let loose = lcps(dir);
    if !loose.is_empty() {
        v.push(Maker { name: "Other".into(), count: loose.len(), paths: loose });
    }
    v.sort_by_key(|m| m.name.to_lowercase());
    v
}

fn source(label: String, dir: PathBuf) -> Option<Source> {
    let makers = makers(&dir);
    let count = makers.iter().map(|m| m.count).sum();
    (count > 0).then_some(Source { label, also_in: vec![], dir, count, makers })
}

/// Does a maker folder belong to this EXIF/library maker name?
/// "Leica Camera AG" → "Leica", "NIKON CORPORATION" → "Nikon", "SONY" → "Sony".
pub fn maker_matches(folder: &str, maker: &str) -> bool {
    let f = folder.to_lowercase();
    let m = maker.to_lowercase();
    !f.is_empty() && (m == f || m.split_whitespace().next() == Some(f.as_str()) || m.starts_with(&format!("{f} ")))
}

pub fn find(ctx: &Ctx, photo: Option<&Path>, library_makers: &[String]) -> Found {
    let mut sources: Vec<Source> = vec![];
    for (label, p) in prefixes(ctx) {
        let mut cands = vec![(label.clone(), p.join(SHARED))];
        if let Ok(rd) = fs::read_dir(p.join("drive_c/users")) {
            let mut users: Vec<_> = rd.flatten().map(|e| e.path().join(PER_USER)).collect();
            users.sort();
            cands.extend(users.into_iter().map(|d| (format!("{label}, your downloaded profiles"), d)));
        }
        for (l, d) in cands {
            let Some(s) = source(l, d) else { continue };
            // Two installs (Camera Raw + DNG Converter) usually hold the same set.
            if let Some(same) = sources.iter_mut().find(|o| o.makers.iter().map(|m| (&m.name, m.count)).eq(s.makers.iter().map(|m| (&m.name, m.count)))) {
                same.also_in.push(s.label);
            } else {
                sources.push(s);
            }
        }
    }
    sources.sort_by(|a, b| b.count.cmp(&a.count));

    let mut wanted: Vec<String> = vec![];
    if let Some(ph) = photo.filter(|p| p.is_file()) {
        if let Ok(ids) = exif::read(ctx, &[ph.to_path_buf()]) {
            wanted.extend(ids.into_iter().flat_map(|i| [i.lens_make, i.make]).filter(|m| !m.is_empty()));
        }
    }
    if wanted.is_empty() {
        wanted.extend(library_makers.iter().cloned());
    }
    let mut suggested: Vec<String> = vec![];
    for s in &sources {
        for m in &s.makers {
            if wanted.iter().any(|w| maker_matches(&m.name, w)) && !suggested.contains(&m.name) {
                suggested.push(m.name.clone());
            }
        }
    }
    Found { sources, suggested }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ctx::FakeRunner;

    fn lcp(p: PathBuf) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, "x").unwrap();
    }

    #[test]
    fn matches_exif_makers_to_folders() {
        assert!(maker_matches("Leica", "Leica Camera AG"));
        assert!(maker_matches("Nikon", "NIKON CORPORATION"));
        assert!(maker_matches("Sony", "SONY"));
        assert!(maker_matches("Phase One", "Phase One"));
        assert!(!maker_matches("Leica", "Leitz"));
        assert!(!maker_matches("Canon", "Leica Camera AG"));
    }

    #[test]
    fn finds_bottles_and_wine_sets_and_merges_identical_ones() {
        let t = tempfile::tempdir().unwrap();
        let ctx = Ctx::fixture(t.path(), FakeRunner::default());
        let bottles = ctx.home.join(".var/app/com.usebottles.bottles/data/bottles/bottles");
        for b in ["Adobe-Camera-Raw", "Adobe-DNG-Converter"] {
            let d = bottles.join(b).join(SHARED);
            lcp(d.join("Leica/a.lcp"));
            lcp(d.join("Leica/b.LCP"));
            lcp(d.join("Canon/c.lcp"));
            lcp(d.join("Canon/Sub/d.lcp"));
            fs::write(d.join("Index.dat"), "").unwrap();
        }
        fs::create_dir_all(bottles.join("Other-app/drive_c")).unwrap();
        lcp(ctx.home.join(".wine/drive_c/users/me").join(PER_USER).join("mine.lcp"));

        let f = find(&ctx, None, &["Leica Camera AG".into()]);
        assert_eq!(f.sources.len(), 2, "{:#?}", f.sources);
        let s = &f.sources[0];
        assert_eq!(s.count, 4, "files in per-mount subfolders count too");
        assert_eq!(s.label, "Bottles “Adobe-Camera-Raw”");
        assert_eq!(s.also_in, vec!["Bottles “Adobe-DNG-Converter”"]);
        assert_eq!(s.makers.iter().map(|m| (m.name.as_str(), m.count)).collect::<Vec<_>>(), vec![("Canon", 2), ("Leica", 2)]);
        assert_eq!(f.sources[1].makers[0].name, "Other");
        assert!(f.sources[1].makers[0].paths[0].ends_with("mine.lcp"), "loose files are listed one by one");
        assert_eq!(f.suggested, vec!["Leica"]);
    }

    #[test]
    fn nothing_found_is_empty_not_an_error() {
        let t = tempfile::tempdir().unwrap();
        let ctx = Ctx::fixture(t.path(), FakeRunner::default());
        let f = find(&ctx, None, &[]);
        assert!(f.sources.is_empty() && f.suggested.is_empty());
    }
}
