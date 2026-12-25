//! The central profile library: one folder that holds the source of every
//! profile (copied, never modified) and the Lensfun files generated from
//! them. Install (step D) only ever links or copies `build/` files.
//!
//! Layout (everything here is created by Lensfun Manager):
//! ```text
//! <library>/manifest.json            profiles and their settings
//! <library>/sources/<hash>/<file>    imported LCP / XML files
//! <library>/build/v1/lensfun-manager.xml   format 1, for Lensfun 0.3.x
//! <library>/build/v2/lensfun-manager.xml   format 2, for Lensfun >= 0.3.95
//! ```
//! The library folder is chosen on first run and remembered in
//! `$XDG_CONFIG_HOME/lensfun-manager/config.json`. Nothing outside these
//! two places is written.

use crate::convert::{self, ConvertInput, SourceChoice};
use crate::ctx::Ctx;
use crate::doctor::{self, DoctorInput, Validate};
use crate::fit::{self, Corrections, SourceKind};
use crate::{exif, lcp};
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

pub const APP_TAG: &str = "lensfun-manager";
pub const MANIFEST: &str = "manifest.json";
pub const NO_PROFILES: &str = "No profiles yet: add them in step 1 first.";
pub const BUILT_LENSES: &str = "build/lenses.json";

/// One profile's `<lens>` entry as built: what Install compares and installs.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BuiltLens {
    pub id: String,
    pub maker: String,
    pub model: String,
    pub mount: String,
    pub crop: f64,
    pub xml: String,
    /// Worst fitting error in pixels when built (for filtering).
    #[serde(default)]
    pub worst_px: Option<f64>,
}

pub const BUILD_NAME: &str = "lensfun-manager.xml";

/// Default: `$XDG_DATA_HOME/lensfun-manager/library`.
pub fn default_dir(ctx: &Ctx) -> PathBuf {
    ctx.data_home.join("lensfun-manager/library")
}

// ---------- config ----------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Config {
    pub library_dir: Option<PathBuf>,
}

pub fn config_path(ctx: &Ctx) -> PathBuf {
    ctx.config_home.join("lensfun-manager/config.json")
}

pub fn load_config(ctx: &Ctx) -> Config {
    std::fs::read_to_string(config_path(ctx)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn save_config(ctx: &Ctx, c: &Config) -> Result<(), String> {
    write_atomic(&config_path(ctx), &(serde_json::to_string_pretty(c).unwrap() + "\n"))
}

pub fn write_atomic(path: &Path, contents: &str) -> Result<(), String> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let tmp = path.with_extension("tmp-lfm");
    std::fs::write(&tmp, contents).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn hash_hex(b: &[u8]) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    b.hash(&mut h);
    format!("{:016x}", h.finish())
}

// ---------- manifest ----------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SourceRef {
    /// Further copied source files merged into this profile (per-focal zoom
    /// LCPs), relative to the library like `file`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra: Vec<String>,
    pub kind: SourceKind,
    /// Relative to the library: `sources/<hash>/<file>`.
    pub file: String,
    /// Where it was imported from (informational).
    pub original: String,
    /// For an XML source: which `<lens>` (its primary model).
    #[serde(default)]
    pub lens: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Learned {
    pub exif_name: String,
    pub camera: String,
    pub photo: String,
    pub focal: Option<f64>,
    pub when: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Summary {
    pub worst_px: Option<f64>,
    pub models: Vec<String>,
    pub focals: usize,
    pub tca: usize,
    pub vignetting: usize,
    pub missing: Vec<String>,
    pub notes: Vec<String>,
    /// Problems that keep this profile out of the build.
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Profile {
    pub id: String,
    pub maker: String,
    /// Primary `<model>`: the name the camera writes into EXIF.
    pub model: String,
    /// Further `<model lang="en">` names; Lensfun matches on all of them.
    pub other_names: Vec<String>,
    pub mount: String,
    /// The mount came from a photo's camera match, not from a guess.
    pub mount_confirmed: bool,
    /// Crop factor of the calibration (from the source).
    pub crop: f64,
    pub source: SourceRef,
    pub corrections: Corrections,
    /// Image size the pixel errors refer to.
    pub size: (u32, u32),
    #[serde(default)]
    pub learned: Vec<Learned>,
    #[serde(default)]
    pub summary: Summary,
    pub added: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub app: String,
    pub version: u32,
    pub profiles: Vec<Profile>,
}

impl Default for Manifest {
    fn default() -> Self {
        Self { app: APP_TAG.into(), version: 1, profiles: Vec::new() }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Library {
    pub dir: PathBuf,
    /// False until the first import creates the folder's files.
    pub exists: bool,
    pub manifest: Manifest,
}

/// Resolve the configured library (or the default) without writing anything.
/// The folder (or one a few levels below it) holds Adobe LCP files: it is a
/// source folder, not a library.
pub fn contains_lcps(dir: &Path) -> bool {
    fn walk(d: &Path, depth: u32) -> bool {
        let Ok(rd) = std::fs::read_dir(d) else { return false };
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lcp")) {
                return true;
            }
            if depth > 0 && e.file_type().is_ok_and(|t| t.is_dir()) && walk(&p, depth - 1) {
                return true;
            }
        }
        false
    }
    walk(dir, 4)
}

/// `LENSFUN_MANAGER_LIBRARY` overrides the saved choice (scripts, trials).
pub fn configured_dir(ctx: &Ctx) -> (PathBuf, bool) {
    if let Some(d) = std::env::var_os("LENSFUN_MANAGER_LIBRARY").filter(|d| !d.is_empty()) {
        return (PathBuf::from(d), true);
    }
    match load_config(ctx).library_dir {
        // A folder of LCP files (picked by mistake) is never the library.
        Some(d) if !d.join(MANIFEST).exists() && contains_lcps(&d) => (default_dir(ctx), false),
        Some(d) => (d, true),
        None => (default_dir(ctx), false),
    }
}

impl Library {
    pub fn open(dir: &Path) -> Result<Library, String> {
        let m = dir.join(MANIFEST);
        if !m.exists() {
            return Ok(Library { dir: dir.to_path_buf(), exists: false, manifest: Manifest::default() });
        }
        let s = std::fs::read_to_string(&m).map_err(|e| format!("{}: {e}", m.display()))?;
        let manifest: Manifest = serde_json::from_str(&s).map_err(|e| format!("{} is not a Lensfun Manager manifest: {e}", m.display()))?;
        if manifest.app != APP_TAG {
            return Err(format!("{} belongs to something else ('{}'); choose another folder", m.display(), manifest.app));
        }
        Ok(Library { dir: dir.to_path_buf(), exists: true, manifest })
    }

    /// Checks that a folder can become a library without touching anything
    /// that isn't ours.
    pub fn check_new(dir: &Path) -> Result<(), String> {
        if dir.join(MANIFEST).exists() {
            return Library::open(dir).map(|_| ());
        }
        if contains_lcps(dir) {
            return Err(format!(
                "{} contains LCP files: it looks like a folder you import from. The library is a separate folder where Lensfun Manager keeps its own converted copies. Use the default location, or choose an empty folder.",
                dir.display()
            ));
        }
        for n in ["sources", "build"] {
            if dir.join(n).exists() {
                return Err(format!("{} already has a '{n}' folder that Lensfun Manager did not create; choose an empty folder or one without it", dir.display()));
            }
        }
        if dir.exists() && !dir.is_dir() {
            return Err(format!("{} is not a folder", dir.display()));
        }
        Ok(())
    }

    pub fn save(&mut self) -> Result<(), String> {
        if !self.exists {
            Library::check_new(&self.dir)?;
        }
        write_atomic(&self.dir.join(MANIFEST), &(serde_json::to_string_pretty(&self.manifest).unwrap() + "\n"))?;
        self.exists = true;
        Ok(())
    }

    /// Each profile's built `<lens>` entry, as of the last build.
    pub fn built_lenses(&self) -> Vec<BuiltLens> {
        std::fs::read_to_string(self.dir.join(BUILT_LENSES)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn build_path(&self, format: u8) -> PathBuf {
        self.dir.join(format!("build/v{format}/{BUILD_NAME}"))
    }

    pub fn profile(&self, id: &str) -> Option<&Profile> {
        self.manifest.profiles.iter().find(|p| p.id == id)
    }

    fn profile_mut(&mut self, id: &str) -> Result<&mut Profile, String> {
        self.manifest.profiles.iter_mut().find(|p| p.id == id).ok_or_else(|| format!("no profile '{id}'"))
    }
}

// ---------- import ----------

/// Mount from the lens name, as a suggestion only ("Summilux-M" -> Leica M).
pub fn guess_mount(name: &str) -> Option<&'static str> {
    let up = name.to_uppercase();
    let has = |suffix: &str| up.split(|c: char| c.is_whitespace()).any(|w| w.ends_with(suffix));
    if up.contains("-SL") || up.contains("-TL") || up.contains("-L ") {
        Some("Leica L")
    } else if has("-M") {
        Some("Leica M")
    } else if has("-R") {
        Some("Leica R")
    } else if has("-S") || up.contains("LEICA S ") {
        Some("Leica S")
    } else {
        None
    }
}

/// Adobe files third-party lenses as `LensProfiles/1.0/<lens maker>/<camera
/// system>/…lcp` (Voigtlander/Leica, Voigtlander/Sony), and the LCP's `Make`
/// is the *camera* maker. Returns (lens maker, mount) for that layout.
pub fn adobe_third_party(file: &Path) -> Option<(String, &'static str)> {
    let mount_dir = file.parent()?;
    let maker_dir = mount_dir.parent()?;
    if maker_dir.parent()?.file_name()? != "1.0" {
        return None;
    }
    let mount = match mount_dir.file_name()?.to_string_lossy().to_lowercase().as_str() {
        "leica" | "leica m" => "Leica M",
        "leica l" | "l-mount" | "l mount" => "Leica L",
        "sony" | "sony e" | "sony fe" => "Sony E",
        "mft" | "micro four thirds" | "micro 4/3" => "Micro 4/3 System",
        "fujifilm" | "fuji" | "fujifilm x" => "Fujifilm X",
        "nikon" => "Nikon F AI-S",
        "nikon z" => "Nikon Z",
        "canon" => "Canon EF",
        "canon rf" => "Canon RF",
        "pentax" => "Pentax KAF",
        _ => return None,
    };
    Some((maker_dir.file_name()?.to_string_lossy().to_string(), mount))
}

/// Names like "28mm f/1.9" say nothing about the maker: prefix it.
fn with_maker(model: &str, maker: &str) -> String {
    let short = maker.split_whitespace().next().unwrap_or("");
    let fold = |s: &str| s.to_lowercase().replace('ä', "a");
    if short.is_empty() || fold(model).contains(&fold(short)) {
        model.to_string()
    } else {
        format!("{short} {model}")
    }
}

/// The LCP's own `Make`: Lensfun's stock Leica lenses use the same
/// "Leica Camera AG", and a stock lens is only replaced (not duplicated)
/// when maker and name both match.
fn maker_suggestion(make: &str) -> String {
    make.trim().to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Candidate {
    pub name: String,
    pub maker: String,
    pub model: String,
    pub other_names: Vec<String>,
    pub mount: String,
    pub mount_guessed: bool,
    pub crop: f64,
    pub source_kind: SourceKind,
    pub source_file: String,
    /// More files of the same lens (merged per-focal zoom LCPs).
    #[serde(default)]
    pub extra_files: Vec<String>,
    pub source_lens: Option<String>,
    pub size: (u32, u32),
    pub corrections: Corrections,
    pub summary: Summary,
    /// The text report for this lens (same as `lensfun-manager fit`).
    pub report: String,
    /// An existing profile with the same primary name.
    pub duplicate_of: Option<String>,
}

pub fn preview(lib: &Library, input: &ConvertInput) -> (Vec<Candidate>, Vec<String>) {
    let rep = convert::run(&ConvertInput { exclude: Some(lib.dir.clone()), ..input.clone() });
    let mut out = Vec::new();
    for r in &rep.results {
        let Some(p) = r.primary_report() else { continue };
        let third = adobe_third_party(Path::new(&p.file));
        let lens_maker = third.as_ref().map(|t| t.0.clone()).unwrap_or_else(|| p.maker.clone());
        let folder_mount = third.as_ref().map(|t| t.1);
        let first = p.exif_names.first().cloned().unwrap_or_else(|| p.model.clone());
        // Bare names ("28mm f/1.9") get the lens maker; they come with no EXIF name.
        // Only third-party files: a Leica name must stay exactly as the camera writes it.
        let model = if third.is_some() && p.exif_names.is_empty() { with_maker(&first, &lens_maker) } else { first };
        let mut others: Vec<String> = Vec::new();
        for n in std::iter::once(&p.model).chain(p.names.iter()) {
            if *n != model && !others.contains(n) && !n.is_empty() {
                others.push(n.clone());
            }
        }
        // Name patterns ("-M", "-R") are Leica's; other makers use the folder.
        let guess = folder_mount.or_else(|| if third.is_none() { guess_mount(&p.model).or_else(|| p.names.iter().find_map(|n| guess_mount(n))) } else { None });
        let single = convert::ConvertReport { source: rep.source, corrections: rep.corrections, results: vec![r.clone()], errors: vec![] };
        out.push(Candidate {
            name: r.name.clone(),
            maker: maker_suggestion(&lens_maker),
            duplicate_of: lib.manifest.profiles.iter().find(|x| x.model.eq_ignore_ascii_case(&model) && (x.crop - p.crop).abs() < 0.01).map(|x| x.id.clone()),
            model,
            other_names: others,
            mount: guess.unwrap_or_default().to_string(),
            mount_guessed: guess.is_some(),
            crop: p.crop,
            source_kind: p.source,
            source_file: p.file.clone(),
            extra_files: p.merged.clone(),
            source_lens: (p.source == SourceKind::Xml).then(|| p.model.clone()),
            size: p.size,
            corrections: p.corrections,
            summary: summarise(p),
            report: convert::text(&single).split_once("\n\n").map(|x| x.1.to_string()).unwrap_or_default(),
        });
    }
    // The same lens name in several mounts (one per Adobe mount folder):
    // Lensfun keeps one entry per maker + name + crop, so add the mount.
    let clash: Vec<bool> = out
        .iter()
        .map(|c| out.iter().any(|o| !std::ptr::eq(o, c) && o.model.eq_ignore_ascii_case(&c.model) && (o.crop - c.crop).abs() < 0.01 && o.mount != c.mount && !c.mount.is_empty()))
        .collect();
    for (c, k) in out.iter_mut().zip(clash) {
        if k {
            c.model = format!("{} ({})", c.model, c.mount);
            c.duplicate_of = lib.manifest.profiles.iter().find(|x| x.model.eq_ignore_ascii_case(&c.model) && (x.crop - c.crop).abs() < 0.01).map(|x| x.id.clone());
        }
    }
    (out, rep.errors)
}

fn summarise(r: &fit::FitReport) -> Summary {
    let mut models: Vec<String> = r.dist.iter().map(|d| d.best.model.to_string()).collect();
    models.dedup();
    Summary {
        worst_px: r.dist.iter().map(|d| d.best.max_px).max_by(f64::total_cmp),
        models,
        focals: r.dist.len(),
        tca: r.tca.len(),
        vignetting: r.vign.len(),
        missing: r.missing.iter().map(|m| m.to_string()).collect(),
        notes: r.notes.clone(),
        errors: Vec::new(),
    }
}

fn slug(s: &str) -> String {
    let mut o = String::new();
    for c in s.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            o.push(c);
        } else if !o.ends_with('-') {
            o.push('-');
        }
    }
    o.trim_matches('-').chars().take(48).collect()
}

impl Library {
    /// Adds candidates (as edited by the user): copies each source file into
    /// `sources/` once and records the profile. A candidate whose
    /// `duplicate_of` is set replaces that profile.
    pub fn add(&mut self, cands: &[Candidate]) -> Result<Vec<String>, String> {
        if !self.exists {
            // Claim the folder (manifest first) before creating sources/.
            self.save()?;
        }
        let mut ids = Vec::new();
        let root = self.dir.clone();
        let copy_in = |src: &str| -> Result<String, String> {
            let bytes = std::fs::read(src).map_err(|e| format!("{src}: {e}"))?;
            let fname = Path::new(src).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_else(|| "source".into());
            let rel = format!("sources/{}/{}", hash_hex(&bytes), fname);
            let dest = root.join(&rel);
            if !dest.exists() {
                std::fs::create_dir_all(dest.parent().unwrap()).map_err(|e| e.to_string())?;
                std::fs::write(&dest, &bytes).map_err(|e| format!("{}: {e}", dest.display()))?;
            }
            Ok(rel)
        };
        for c in cands {
            let rel = copy_in(&c.source_file)?;
            let extra = c.extra_files.iter().map(|f| copy_in(f)).collect::<Result<Vec<_>, _>>()?;
            let mut id = slug(&c.model);
            if let Some(d) = &c.duplicate_of {
                self.remove_profile_only(d);
                id = d.clone();
            }
            let base = id.clone();
            let mut n = 2;
            while self.manifest.profiles.iter().any(|p| p.id == id) {
                id = format!("{base}-{n}");
                n += 1;
            }
            self.manifest.profiles.push(Profile {
                id: id.clone(),
                maker: c.maker.clone(),
                model: c.model.clone(),
                other_names: c.other_names.clone(),
                mount: c.mount.clone(),
                mount_confirmed: false,
                crop: c.crop,
                source: SourceRef { kind: c.source_kind, file: rel, extra, original: c.source_file.clone(), lens: c.source_lens.clone() },
                corrections: c.corrections,
                size: c.size,
                learned: Vec::new(),
                summary: c.summary.clone(),
                added: now(),
            });
            ids.push(id);
        }
        self.save()?;
        Ok(ids)
    }

    fn remove_profile_only(&mut self, id: &str) {
        self.manifest.profiles.retain(|p| p.id != id);
    }

    /// Removes a profile, and its copied source if no other profile uses it.
    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        let p = self.profile(id).cloned().ok_or_else(|| format!("no profile '{id}'"))?;
        self.remove_profile_only(id);
        for file in std::iter::once(&p.source.file).chain(p.source.extra.iter()) {
            let used = self.manifest.profiles.iter().any(|x| x.source.file == *file || x.source.extra.contains(file));
            // Only unused files inside our own sources/ folder.
            if !used && file.starts_with("sources/") && !file.contains("..") {
                let f = self.dir.join(file);
                let _ = std::fs::remove_file(&f);
                if let Some(d) = f.parent() {
                    let _ = std::fs::remove_dir(d);
                }
            }
        }
        self.save()
    }

    pub fn update(&mut self, id: &str, maker: Option<String>, model: Option<String>, other_names: Option<Vec<String>>, mount: Option<String>, corrections: Option<Corrections>) -> Result<(), String> {
        let p = self.profile_mut(id)?;
        if let Some(v) = maker {
            p.maker = v;
        }
        if let Some(v) = other_names {
            p.other_names = v;
        }
        if let Some(v) = model {
            if v != p.model {
                let old = std::mem::replace(&mut p.model, v.clone());
                if !p.other_names.contains(&old) {
                    p.other_names.insert(0, old);
                }
            }
            p.other_names.retain(|n| *n != v);
        }
        if let Some(v) = mount {
            if v != p.mount {
                p.mount_confirmed = false;
            }
            p.mount = v;
        }
        if let Some(v) = corrections {
            p.corrections = v;
        }
        self.save()
    }
}

// ---------- build ----------

#[derive(Debug, Clone, Serialize)]
pub struct BuildResult {
    pub v1: PathBuf,
    pub v2: PathBuf,
    pub lenses: usize,
    pub changed: bool,
    /// Per-profile problems (profile id, message).
    pub errors: Vec<(String, String)>,
}

fn lens_xml(p: &Profile, r: &fit::FitReport) -> String {
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let mut o = String::from("  <lens>\n");
    o += &format!("    <maker>{}</maker>\n    <model>{}</model>\n", esc(&p.maker), esc(&p.model));
    for n in p.other_names.iter().filter(|n| **n != p.model) {
        o += &format!("    <model lang=\"en\">{}</model>\n", esc(n));
    }
    o += &format!("    <mount>{}</mount>\n    <cropfactor>{}</cropfactor>\n", esc(&p.mount), fit::num(r.crop));
    if (r.aspect - 1.5).abs() > 1e-3 {
        o += &format!("    <aspect-ratio>{}</aspect-ratio>\n", fit::num(r.aspect));
    }
    if r.center_px >= 0.5 {
        o += &format!("    <center x=\"{}\" y=\"{}\" />\n", fit::num(r.center.0), fit::num(r.center.1));
    }
    o += &fit::calibration_v1(r);
    o + "  </lens>\n"
}

impl Library {
    /// Re-fits one profile from its stored source and settings.
    pub fn fit_profile(&self, p: &Profile) -> Result<fit::FitReport, String> {
        let src = self.dir.join(&p.source.file);
        let curves = match p.source.kind {
            SourceKind::Lcp => {
                let mut c = fit::from_lcp(&lcp::parse(&src)?);
                for e in &p.source.extra {
                    let more = fit::from_lcp(&lcp::parse(&self.dir.join(e))?);
                    fit::merge_curves(&mut c, &more);
                }
                c
            }
            SourceKind::Xml => {
                let want = p.source.lens.clone().unwrap_or_default();
                fit::from_lensfun_xml(&src.display().to_string())?
                    .into_iter()
                    .find(|c| c.model == want)
                    .ok_or_else(|| format!("lens '{want}' is no longer in {}", p.source.file))?
            }
        };
        Ok(fit::fit(&curves, p.corrections, p.size))
    }

    /// Writes `build/v1` and `build/v2` from all profiles. Profiles without
    /// a mount, or whose name and crop factor repeat an earlier one (Lensfun
    /// would keep only one, in directory order), are left out and reported.
    pub fn build(&mut self) -> Result<BuildResult, String> {
        // Never create build/ in a folder that isn't a library yet: it would
        // then be refused as "not ours" when the first profile is added.
        if !self.exists {
            return Err(NO_PROFILES.into());
        }
        let mut lenses = Vec::new();
        let mut built: Vec<BuiltLens> = Vec::new();
        let mut errors = Vec::new();
        let mut seen: Vec<(String, String, i64)> = Vec::new();
        let ids: Vec<String> = self.manifest.profiles.iter().map(|p| p.id.clone()).collect();
        for id in ids {
            let p = self.profile(&id).unwrap().clone();
            let mut e = Vec::new();
            let report = self.fit_profile(&p);
            let summary = match &report {
                Ok(r) => summarise(r),
                Err(_) => Summary::default(),
            };
            if let Err(err) = &report {
                e.push(err.clone());
            }
            if p.mount.trim().is_empty() {
                e.push("no mount set - Lensfun ignores a lens without one; learn it from a photo or pick one".into());
            }
            let key = (p.maker.to_lowercase(), p.model.to_lowercase(), (p.crop * 100.0).round() as i64);
            if seen.contains(&key) {
                e.push("same maker, name and crop factor as another profile - Lensfun would keep only one of them".into());
            }
            if let Ok(r) = &report {
                if r.dist.is_empty() && r.tca.is_empty() && r.vign.is_empty() {
                    e.push("no corrections left with the current selection".into());
                }
            }
            if e.is_empty() {
                seen.push(key);
                let xml = lens_xml(&p, report.as_ref().unwrap());
                built.push(BuiltLens { id: p.id.clone(), maker: p.maker.clone(), model: p.model.clone(), mount: p.mount.clone(), crop: p.crop, xml: xml.clone(), worst_px: summary.worst_px });
                lenses.push(xml);
            }
            for m in &e {
                errors.push((id.clone(), m.clone()));
            }
            let pm = self.profile_mut(&id)?;
            pm.summary = Summary { errors: e, ..summary };
        }
        let v1 = fit::file_v1(&lenses);
        // Format 2 accepts every format-1 model unchanged.
        let v2 = v1.replace("<lensdatabase version=\"1\">", "<lensdatabase version=\"2\">").replace("format 1 for Lensfun 0.3.x", "format 2 for Lensfun >= 0.3.95");
        let (p1, p2) = (self.build_path(1), self.build_path(2));
        let changed = std::fs::read_to_string(&p1).ok().as_deref() != Some(v1.as_str());
        let bl = self.dir.join(BUILT_LENSES);
        if changed || !bl.exists() {
            write_atomic(&p1, &v1)?;
            write_atomic(&p2, &v2)?;
            write_atomic(&bl, &serde_json::to_string_pretty(&built).map_err(|e| e.to_string())?)?;
        }
        self.save()?;
        Ok(BuildResult { v1: p1, v2: p2, lenses: lenses.len(), changed, errors })
    }
}

// ---------- learn from a photo ----------

#[derive(Debug, Clone, Serialize)]
pub struct Match {
    pub id: String,
    pub score: f64,
    pub why: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct LearnResult {
    pub image: exif::ImageId,
    /// The camera as the apps' Lensfun identifies it (mount, crop factor).
    pub camera: Option<crate::probe::CamHit>,
    pub camera_from: Option<String>,
    pub matches: Vec<Match>,
}

impl Library {
    pub fn learn(&self, ctx: &Ctx, photo: &Path) -> Result<LearnResult, String> {
        let image = exif::read(ctx, &[photo.to_path_buf()])?.into_iter().next().ok_or("no EXIF found")?;
        if image.lens.trim().is_empty() {
            return Err("the photo has no lens name in its EXIF (manual lens without coding?)".into());
        }
        // Camera match through the apps' own Lensfun, as auto-match does.
        let rep = doctor::run(ctx, &DoctorInput { image: Some(photo.to_path_buf()), ..Default::default() });
        let cam = rep.apps.iter().find_map(|a| a.auto.as_ref().and_then(|m| m.camera.clone().map(|c| (c, a.label.clone()))));
        let lens = image.lens.trim().to_string();
        let mut matches: Vec<Match> = self
            .manifest
            .profiles
            .iter()
            .filter_map(|p| {
                let names: Vec<&String> = std::iter::once(&p.model).chain(p.other_names.iter()).collect();
                if names.iter().any(|n| n.eq_ignore_ascii_case(&lens)) {
                    return Some(Match { id: p.id.clone(), score: 1.0, why: "already carries this exact name".into() });
                }
                let s = names.iter().map(|n| convert::similarity(n, &lens)).fold(0.0, f64::max);
                let focal_ok = image.focal.is_none_or(|f| lcp::focal_from_name(&p.model).or_else(|| p.other_names.iter().find_map(|n| lcp::focal_from_name(n))).is_none_or(|pf| (pf - f).abs() < 1.0));
                (s >= 0.5 && focal_ok).then(|| Match { id: p.id.clone(), score: s, why: format!("name {:.0}% similar{}", s * 100.0, if image.focal.is_some() { ", same focal length" } else { "" }) })
            })
            .collect();
        matches.sort_by(|a, b| b.score.total_cmp(&a.score));
        Ok(LearnResult { image, camera_from: cam.as_ref().map(|c| c.1.clone()), camera: cam.map(|c| c.0), matches })
    }

    /// Makes the photo's lens name the profile's primary name and takes the
    /// mount from the photo's camera.
    pub fn apply_learned(&mut self, id: &str, l: &LearnResult) -> Result<(), String> {
        let lens = l.image.lens.trim().to_string();
        let p = self.profile_mut(id)?;
        if p.model != lens {
            let old = std::mem::replace(&mut p.model, lens.clone());
            if !p.other_names.contains(&old) {
                p.other_names.insert(0, old);
            }
        }
        p.other_names.retain(|n| *n != lens);
        if let Some(c) = &l.camera {
            if !c.mount.is_empty() {
                p.mount = c.mount.clone();
                p.mount_confirmed = true;
            }
        }
        let rec = Learned {
            exif_name: lens,
            camera: format!("{} {}", l.image.make, l.image.model).trim().to_string(),
            photo: l.image.file.display().to_string(),
            focal: l.image.focal,
            when: now(),
        };
        p.learned.retain(|x| !(x.exif_name == rec.exif_name && x.camera == rec.camera));
        p.learned.push(rec);
        self.save()
    }
}

// ---------- validate ----------

#[derive(Debug, Clone, Serialize)]
pub struct AppCheck {
    pub app: String,
    pub loads: bool,
    pub lenses_loaded: usize,
    pub messages: Vec<String>,
    /// With a photo: what auto-match picks once the build is installed.
    pub selected: Option<String>,
    pub selected_is_ours: bool,
    pub skipped: Option<String>,
    /// Stock lenses with the same name as one of ours.
    pub stock_clashes: Vec<doctor::StockClash>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ValidateResult {
    pub build: BuildResult,
    pub photo_lens: Option<String>,
    pub apps: Vec<AppCheck>,
}

impl Library {
    /// Builds, then loads the format-1 build into every detected app's own
    /// Lensfun (not installed anywhere) and, with a photo, checks that its
    /// EXIF lens auto-selects one of our profiles.
    pub fn validate(&mut self, ctx: &Ctx, photo: Option<&Path>) -> Result<ValidateResult, String> {
        let build = self.build()?;
        let names: Vec<String> = self.manifest.profiles.iter().filter(|p| p.summary.errors.is_empty()).flat_map(|p| std::iter::once(p.model.clone()).chain(p.other_names.iter().cloned())).collect();
        let primary = self.manifest.profiles.iter().filter(|p| p.summary.errors.is_empty()).map(|p| (p.maker.clone(), p.model.clone())).collect();
        let rep = doctor::run(ctx, &DoctorInput { image: photo.map(Path::to_path_buf), validate: Some(Validate { file: build.v1.clone(), names, primary }), ..Default::default() });
        let apps = rep
            .apps
            .iter()
            .map(|a| {
                let v = a.validation.as_ref();
                let load = v.and_then(|v| v.load.as_ref());
                AppCheck {
                    app: a.label.clone(),
                    loads: load.is_some_and(|l| l.code == 0),
                    lenses_loaded: load.map(|l| l.lenses).unwrap_or(0),
                    messages: load.map(|l| l.messages.clone()).unwrap_or_default(),
                    selected: v.and_then(|v| v.selected.as_ref().map(|h| h.model.clone())),
                    selected_is_ours: v.is_some_and(|v| v.selected_is_ours),
                    skipped: v.and_then(|v| v.skipped.clone()),
                    stock_clashes: v.map(|v| v.stock_clashes.clone()).unwrap_or_default(),
                }
            })
            .collect();
        Ok(ValidateResult { build, photo_lens: rep.image.as_ref().map(|i| i.lens.clone()), apps })
    }
}

/// The convert input for an import, with the library's defaults.
pub fn import_input(paths: Vec<PathBuf>, xml: Option<PathBuf>, source: SourceChoice, corrections: Corrections, size: Option<(u32, u32)>) -> ConvertInput {
    ConvertInput { lcp: paths, xml, source, lens_filter: None, corrections: Some(corrections), size, exclude: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mount_guesses() {
        assert_eq!(guess_mount("Leica SUMMILUX-M 50 mm f/1.4 ASPH."), Some("Leica M"));
        assert_eq!(guess_mount("Summilux-M 1:1.4/50 ASPH."), Some("Leica M"));
        assert_eq!(guess_mount("Leica APO-SUMMICRON-R 90 mm f/2 ASPH."), Some("Leica R"));
        assert_eq!(guess_mount("Leica ELMARIT-S 1:2.8/45mm ASPH."), Some("Leica S"));
        assert_eq!(guess_mount("Leica S HC 3,5/35"), Some("Leica S"));
        assert_eq!(guess_mount("LEICA Leitz Phone 3 Wide Camera"), None);
    }

    #[test]
    fn third_party_mount_comes_from_adobes_folder() {
        let f = |p: &str| Path::new(p).to_path_buf();
        assert_eq!(adobe_third_party(&f("/x/1.0/Voigtlander/Leica/a.lcp")), Some(("Voigtlander".into(), "Leica M")));
        assert_eq!(adobe_third_party(&f("/x/1.0/Voigtlander/Sony/a.lcp")), Some(("Voigtlander".into(), "Sony E")));
        assert_eq!(adobe_third_party(&f("/x/1.0/Voigtlander/MFT/a.lcp")), Some(("Voigtlander".into(), "Micro 4/3 System")));
        assert_eq!(adobe_third_party(&f("/x/1.0/Leica/a.lcp")), None, "the maker's own folder is not a mount");
        assert_eq!(adobe_third_party(&f("/home/me/LCPs/Leica/a.lcp")), None, "only Adobe's own layout");
        assert_eq!(with_maker("28mm f/1.9", "Voigtlander"), "Voigtlander 28mm f/1.9");
        assert_eq!(with_maker("Voigtlander VM 21mm f/1.4", "Voigtlander"), "Voigtlander VM 21mm f/1.4");
        assert_eq!(with_maker("Summilux-M 1:1.4/50 ASPH.", "Leica Camera AG"), "Leica Summilux-M 1:1.4/50 ASPH.");
    }

    #[test]
    fn refuses_folders_with_foreign_content() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("build")).unwrap();
        assert!(Library::check_new(d.path()).is_err());
        let e = tempfile::tempdir().unwrap();
        std::fs::write(e.path().join(MANIFEST), r#"{"app":"other","version":1,"profiles":[]}"#).unwrap();
        assert!(Library::open(e.path()).is_err());
        let f = tempfile::tempdir().unwrap();
        std::fs::write(f.path().join("leica-lcps.xml"), "x").unwrap();
        assert!(Library::check_new(f.path()).is_ok(), "unrelated files are fine");
    }
}
