//! Read camera/lens identity from a RAW exactly the way the apps get it:
//! through Exiv2 (`exiv2` CLI uses the same library ART, RT and darktable
//! link). For Leica DNGs `Exiv2::lensName` resolves to
//! `Exif.Photo.LensModel` (verified against RT/ART/darktable in BrightTable's
//! `lens_edit.rs`).

use crate::ctx::Ctx;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const KEYS: &[&str] = &[
    "Exif.Image.Make",
    "Exif.Image.Model",
    "Exif.Photo.LensMake",
    "Exif.Photo.LensModel",
    "Exif.Photo.FocalLength",
    "Exif.Photo.FNumber",
];

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct ImageId {
    pub file: PathBuf,
    pub make: String,
    pub model: String,
    pub lens_make: String,
    /// The lens string the apps hand to Lensfun.
    pub lens: String,
    pub focal: Option<f64>,
    pub fnumber: Option<f64>,
}

impl ImageId {
    /// ART's lens string: "Unknown" when empty/dashes/"(123)"
    /// (`imagedata.cc:364-368`).
    pub fn art_lens(&self) -> String {
        let l = self.lens.trim();
        let is_code = l.starts_with('(') && l.ends_with(')') && l[1..l.len() - 1].chars().all(|c| c.is_ascii_digit());
        if l.is_empty() || l.chars().all(|c| c == '-') || is_code {
            "Unknown".into()
        } else {
            l.to_string()
        }
    }
    /// darktable's `_lens_sanitize`: cut at " or " / " (" (`lens.cc:3405`).
    pub fn darktable_lens(&self) -> String {
        let l = self.lens.as_str();
        let cut = [l.find(" or "), l.find(" (")].into_iter().flatten().filter(|p| *p > 0).min();
        cut.map(|p| l[..p].to_string()).unwrap_or_else(|| l.to_string())
    }
}

pub(crate) fn num(v: &str) -> Option<f64> {
    let v = v.trim().trim_end_matches("mm").trim().trim_start_matches("F").trim();
    if let Some((a, b)) = v.split_once('/') {
        return Some(a.trim().parse::<f64>().ok()? / b.trim().parse::<f64>().ok()?);
    }
    v.parse().ok()
}

/// Parse `exiv2 -Pkt` output (one or many files; multi-file output prefixes
/// each line with the file name and whitespace) into each file's fields.
pub fn parse_fields(out: &str, files: &[PathBuf]) -> Vec<BTreeMap<String, String>> {
    let mut by_file = vec![BTreeMap::new(); files.len()];
    for line in out.lines() {
        let (idx, rest) = if files.len() > 1 {
            match files.iter().enumerate().find(|(_, f)| line.starts_with(&*f.to_string_lossy())) {
                Some((i, f)) => (i, line[f.to_string_lossy().len()..].trim_start()),
                None => continue,
            }
        } else {
            (0, line)
        };
        let mut parts = rest.splitn(2, char::is_whitespace);
        let (Some(k), Some(v)) = (parts.next(), parts.next()) else { continue };
        if let Some(m) = by_file.get_mut(idx) {
            m.insert(k.to_string(), v.trim().to_string());
        }
    }
    by_file
}

pub fn parse_exiv2(out: &str, files: &[PathBuf]) -> Vec<ImageId> {
    files.iter().zip(parse_fields(out, files)).map(|(f, m)| image_id(f, &m)).collect()
}

fn image_id(f: &Path, m: &BTreeMap<String, String>) -> ImageId {
    let g = |k: &str| m.get(k).cloned().unwrap_or_default();
    ImageId {
        file: f.to_path_buf(),
        make: g("Exif.Image.Make"),
        model: g("Exif.Image.Model"),
        lens_make: g("Exif.Photo.LensMake"),
        lens: g("Exif.Photo.LensModel"),
        focal: num(&g("Exif.Photo.FocalLength")),
        fnumber: num(&g("Exif.Photo.FNumber")),
    }
}

pub fn read(ctx: &Ctx, files: &[PathBuf]) -> Result<Vec<ImageId>, String> {
    Ok(files.iter().zip(read_fields(ctx, files, KEYS)?).map(|(f, m)| image_id(f, &m)).collect())
}

/// The given EXIF `keys` of each file, as exiv2 prints them.
pub fn read_fields(ctx: &Ctx, files: &[PathBuf], keys: &[&str]) -> Result<Vec<BTreeMap<String, String>>, String> {
    let mut out = Vec::new();
    for chunk in files.chunks(200) {
        let mut args: Vec<String> = vec!["-q".into(), "-Pkt".into()];
        for k in keys {
            args.push("-K".into());
            args.push(k.to_string());
        }
        args.extend(chunk.iter().map(|f| f.to_string_lossy().into_owned()));
        let a: Vec<&str> = args.iter().map(String::as_str).collect();
        let o = ctx.run("exiv2", &a).ok_or("`exiv2` is not installed - cannot read EXIF the way the apps do")?;
        out.extend(parse_fields(&o.stdout, chunk));
    }
    Ok(out)
}

/// Distinct (make, model, lens) combos among DNG/raw files under `dir`.
pub fn scan_folder(ctx: &Ctx, dir: &Path, limit: usize) -> Result<Vec<(ImageId, usize)>, String> {
    const EXT: &[&str] = &["dng", "rwl", "raw", "cr2", "cr3", "nef", "arw", "raf", "orf", "rw2", "pef"];
    let mut files = Vec::new();
    let mut stack = vec![(dir.to_path_buf(), 0)];
    while let Some((d, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() && depth < 4 {
                stack.push((p, depth + 1));
            } else if p.extension().and_then(|x| x.to_str()).is_some_and(|x| EXT.contains(&x.to_lowercase().as_str())) {
                files.push(p);
                if files.len() >= limit {
                    break;
                }
            }
        }
    }
    files.sort();
    let ids = read(ctx, &files)?;
    let mut combos: Vec<(ImageId, usize)> = Vec::new();
    for id in ids {
        match combos.iter_mut().find(|(c, _)| c.make == id.make && c.model == id.model && c.lens == id.lens) {
            Some((_, n)) => *n += 1,
            None => combos.push((id, 1)),
        }
    }
    Ok(combos)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Real output for the user's M10-R sample (exiv2 0.28.9).
    const SAMPLE: &str = "Exif.Image.Make                              Leica Camera AG\nExif.Image.Model                             LEICA M10-R\nExif.Photo.FocalLength                       50.0 mm\nExif.Photo.LensMake                          Leica Camera AG\nExif.Photo.LensModel                         Summilux-M 1:1.4/50 ASPH.\n";

    #[test]
    fn parses_single_file() {
        let ids = parse_exiv2(SAMPLE, &[PathBuf::from("a.dng")]);
        let id = &ids[0];
        assert_eq!(id.make, "Leica Camera AG");
        assert_eq!(id.model, "LEICA M10-R");
        assert_eq!(id.lens, "Summilux-M 1:1.4/50 ASPH.");
        assert_eq!(id.focal, Some(50.0));
        assert_eq!(id.art_lens(), "Summilux-M 1:1.4/50 ASPH.");
        assert_eq!(id.darktable_lens(), "Summilux-M 1:1.4/50 ASPH.");
    }

    #[test]
    fn parses_multi_file_and_sanitises() {
        let out = "/p/a.dng Exif.Photo.LensModel  Foo 50mm (Bar)\n/p/b.dng Exif.Photo.LensModel  (65535)\n";
        let ids = parse_exiv2(out, &[PathBuf::from("/p/a.dng"), PathBuf::from("/p/b.dng")]);
        assert_eq!(ids[0].darktable_lens(), "Foo 50mm");
        assert_eq!(ids[1].art_lens(), "Unknown");
    }
}
