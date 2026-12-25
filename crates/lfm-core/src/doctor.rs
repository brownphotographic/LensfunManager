//! The doctor: detect apps, work out what each one reads, probe it with its
//! own Lensfun, and explain in plain language why a profile is (not) used.
//! Read-only, except for AppImage extracts and what-if files in the cache.

use crate::apps::{self, LensSearch};
use crate::ctx::Ctx;
use crate::detect::{self, tilde, AppInstall, Flavour};
use crate::exif::{self, ImageId};
use crate::lookup::{self, LensfunBuild, LoadPlan, Readness, Source};
use crate::probe::{self, LensHit, LensStrategy, ProbePlan, ProbeResult, ProbeSpec};
use crate::whatif;
use crate::xmlinspect::{self, XmlSummary};
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, Serialize)]
pub struct DoctorInput {
    /// The profile that should show up.
    pub xml: Option<PathBuf>,
    /// A RAW to take camera + lens identity from (as the apps read it).
    pub image: Option<PathBuf>,
    /// Manual camera "Maker|Model" when no image is given.
    pub camera: Option<(String, String)>,
    /// Manual lens string when no image is given.
    pub lens: Option<String>,
    /// Folder to scan for distinct camera/lens strings.
    pub scan_folder: Option<PathBuf>,
    /// Library check: also load this (not installed) file into each app's
    /// database and report whether the photo's lens auto-selects one of
    /// `names`, i.e. what the app will do once the file is deployed.
    pub validate: Option<Validate>,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
    Info,
    Ok,
}

#[derive(Debug, Clone, Serialize)]
pub struct Finding {
    pub severity: Severity,
    /// Install label, e.g. "ART 1.26.12 (AppImage)"; None = general.
    pub app: Option<String>,
    pub title: String,
    pub detail: String,
    pub fix: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FileView {
    pub name: String,
    pub symlink_target: Option<String>,
    pub db_version: Option<i64>,
    pub lenses: usize,
    pub cameras: usize,
    pub calib_models: Vec<String>,
    /// Static prediction: None = loadable, Some(reason) = rejected.
    pub rejected: Option<String>,
    pub is_target: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SourceView {
    pub shown: String,
    pub role: String,
    pub readness: Readness,
    pub why: String,
    pub exists: bool,
    pub timestamp: i64,
    pub file_count: usize,
    pub formats: Vec<i64>,
    pub subdirs: Vec<String>,
    /// Files worth showing: the target always; for directories the app
    /// reads, every file of a small dir, or the rejected ones when there are
    /// only a few. Files in unread directories are not listed (their
    /// verdict would be irrelevant).
    pub files: Vec<FileView>,
    /// Rejected files in a directory the app reads, grouped by reason.
    pub rejected_groups: Vec<RejectedGroup>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RejectedGroup {
    pub reason: String,
    pub count: usize,
    pub examples: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum XmlStatus {
    /// Loaded; lenses appear in the manual list.
    Visible { via: String },
    /// In a directory the app reads, but Lensfun rejects it.
    Rejected { via: String, reason: String },
    /// Only in directories the app does not read.
    NotRead { found_in: Vec<String>, reason: String },
    /// Not in any directory Lensfun could read for this app.
    NotPresent,
}

#[derive(Debug, Clone, Serialize)]
pub struct AutoMatch {
    pub camera_query: (String, String),
    pub camera: Option<probe::CamHit>,
    pub lens_query: String,
    pub attempts: Vec<String>,
    /// What the app would auto-select (first hit), if anything.
    pub selected: Option<LensHit>,
    pub others: Vec<LensHit>,
    /// The selected lens is one of the user's XML entries.
    pub selected_is_target: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Validate {
    pub file: PathBuf,
    pub names: Vec<String>,
    /// (maker, primary model) of each profile: checked against the app's
    /// stock database for entries Lensfun would treat as the same lens.
    pub primary: Vec<(String, String)>,
}

/// Lensfun's name equality (`auxfun.cpp:335`): case-insensitive, runs of
/// white space count as one, leading space ignored.
pub fn lf_name_eq(a: &str, b: &str) -> bool {
    let n = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    n(a) == n(b)
}

#[derive(Debug, Clone, Serialize)]
pub struct Validation {
    /// Loading the file on its own into this app's Lensfun.
    pub load: Option<probe::FileCheck>,
    /// With the file added to the app's own database (None without a lens).
    pub selected: Option<LensHit>,
    pub selected_is_ours: bool,
    pub attempts: Vec<String>,
    pub skipped: Option<String>,
    /// Stock entries with the same name as one of ours.
    pub stock_clashes: Vec<StockClash>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StockClash {
    /// Ours (primary model).
    pub ours: String,
    /// The stock entry, "maker model".
    pub stock: String,
    /// Same maker too: Lensfun keeps only the entry loaded last
    /// (`database.cpp:1340`). Otherwise both stay loaded and compete.
    pub same_maker: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct WhatIf {
    pub label: String,
    pub file: String,
    pub selected: Option<LensHit>,
    pub selected_is_target: bool,
    pub attempts: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DeployTarget {
    /// Directory the central library should feed for this app.
    pub dir: Option<String>,
    pub format: i64,
    pub method: String,
    pub reachable_now: bool,
    pub note: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AppReport {
    pub label: String,
    pub install: AppInstall,
    pub build: Option<LensfunBuild>,
    pub sources: Vec<SourceView>,
    pub xml_status: Option<XmlStatus>,
    pub probe: Option<ProbeResult>,
    pub probe_skipped: Option<String>,
    pub auto: Option<AutoMatch>,
    pub whatifs: Vec<WhatIf>,
    /// Present when the doctor was asked to validate a library build.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub validation: Option<Validation>,
    pub deploy: DeployTarget,
}

#[derive(Debug, Clone, Serialize)]
pub struct XmlReport {
    pub shown: String,
    pub resolved: String,
    pub summary_version: Option<i64>,
    pub lenses: usize,
    pub cameras: usize,
    pub calib_models: Vec<String>,
    pub parse_error: Option<String>,
    /// Entries that look like the photo's lens.
    pub candidates: Vec<xmlinspect::LensEntry>,
    /// Picked by the doctor because none was given.
    pub auto_selected: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct LibraryReport {
    pub dir: String,
    pub exists: bool,
    pub profiles: usize,
}

/// The answer for people: may they go ahead, and if not, what to do.
#[derive(Debug, Clone, Serialize)]
pub struct Overview {
    /// "ready" (all good), "action" (known next steps), "problem" (no automatic fix).
    pub status: String,
    pub headline: String,
    pub apps: Vec<AppLine>,
    pub steps: Vec<Step>,
    /// Reassurance about things that look alarming but are harmless.
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AppLine {
    pub app: String,
    /// "ok", "warn" or "bad".
    pub state: String,
    pub line: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Step {
    pub title: String,
    pub detail: String,
    /// The GUI tab that does it: "library" or "install".
    pub tab: Option<String>,
    /// Set when the fix is "give this profile the photo's lens name": the
    /// GUI offers it as a button right there.
    pub profile: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub tool_version: String,
    pub input: DoctorInput,
    pub image: Option<ImageId>,
    pub folder_scan: Vec<(ImageId, usize)>,
    pub xml: Option<XmlReport>,
    pub library: LibraryReport,
    pub apps: Vec<AppReport>,
    pub findings: Vec<Finding>,
    pub summary: Vec<String>,
    pub overview: Overview,
}

fn label(i: &AppInstall) -> String {
    let fl = match i.flavour {
        Flavour::Native => "native",
        Flavour::Flatpak => "Flatpak",
        Flavour::AppImage => "AppImage",
        Flavour::Extracted => "extracted AppImage",
    };
    match &i.version {
        Some(v) => format!("{} {v} ({fl})", i.app_name),
        None => format!("{} ({fl})", i.app_name),
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

/// Individual rejected files are listed up to this many; beyond it they are grouped.
const MAX_LISTED_REJECTS: usize = 5;

fn view_source(s: &Source, build: &LensfunBuild, target: Option<&Path>) -> SourceView {
    let read = s.readness != Readness::NotRead;
    let small = s.dir.files.len() <= 25;
    let name_of = |f: &crate::dbscan::DbFile| f.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let verdicts: Vec<_> = s
        .dir
        .files
        .iter()
        .map(|f| (f, lookup::file_loadable(f, build).err(), target.is_some_and(|t| same_file(&f.path, t))))
        .collect();
    let rejected_count = verdicts.iter().filter(|(_, r, _)| r.is_some()).count();
    let list_rejects = read && rejected_count <= MAX_LISTED_REJECTS;
    let files = verdicts
        .iter()
        .filter(|(_, rej, is_target)| *is_target || (read && (small && rejected_count <= MAX_LISTED_REJECTS || (rej.is_some() && list_rejects))))
        .map(|(f, rej, is_target)| FileView {
            name: name_of(f),
            symlink_target: f.symlink_target.as_ref().map(|t| t.display().to_string()),
            db_version: f.summary.db_version,
            lenses: f.summary.lenses.len(),
            cameras: f.summary.cameras.len(),
            calib_models: f.summary.calib_models.iter().cloned().collect(),
            rejected: if read { rej.clone() } else { None },
            is_target: *is_target,
        })
        .collect();
    let mut rejected_groups: Vec<RejectedGroup> = vec![];
    if read && !list_rejects {
        for (f, rej, _) in &verdicts {
            let Some(r) = rej else { continue };
            match rejected_groups.iter_mut().find(|g| &g.reason == r) {
                Some(g) => {
                    g.count += 1;
                    if g.examples.len() < 3 {
                        g.examples.push(name_of(f))
                    }
                }
                None => rejected_groups.push(RejectedGroup { reason: r.clone(), count: 1, examples: vec![name_of(f)] }),
            }
        }
    }
    SourceView {
        shown: s.loc.shown.clone(),
        role: s.role.clone(),
        readness: s.readness,
        why: s.why.clone(),
        exists: s.dir.exists,
        timestamp: s.dir.timestamp,
        file_count: s.dir.files.len(),
        formats: s.dir.formats.clone(),
        subdirs: s.dir.subdirs.clone(),
        files,
        rejected_groups,
    }
}

fn xml_status(sources: &[Source], build: &LensfunBuild, target: &Path, probe: Option<&ProbeResult>) -> XmlStatus {
    let holding: Vec<&Source> = sources.iter().filter(|s| s.dir.files.iter().any(|f| same_file(&f.path, target))).collect();
    if let Some(s) = holding.iter().find(|s| s.readness == Readness::Read) {
        let f = s.dir.files.iter().find(|f| same_file(&f.path, target)).unwrap();
        // Prefer the probe's verdict when we have one.
        if let Some(fc) = probe.and_then(|p| p.file_checks.iter().find(|c| same_file(&c.path, target))) {
            if fc.code == 0 {
                return XmlStatus::Visible { via: s.loc.shown.clone() };
            }
            let msg = fc.messages.iter().find(|m| m.contains("Lensfun")).cloned().or_else(|| fc.messages.first().cloned());
            let reason = lookup::file_loadable(f, build).err().unwrap_or_else(|| format!("Lensfun returned error {}", fc.code));
            return XmlStatus::Rejected {
                via: s.loc.shown.clone(),
                reason: match msg {
                    Some(m) => format!("{reason}. Lensfun says: {}", m.trim()),
                    None => reason,
                },
            };
        }
        return match lookup::file_loadable(f, build) {
            Ok(()) => XmlStatus::Visible { via: s.loc.shown.clone() },
            Err(reason) => XmlStatus::Rejected { via: s.loc.shown.clone(), reason },
        };
    }
    if !holding.is_empty() {
        return XmlStatus::NotRead {
            found_in: holding.iter().map(|s| s.loc.shown.clone()).collect(),
            reason: holding.iter().map(|s| s.why.clone()).collect::<Vec<_>>().join("; "),
        };
    }
    XmlStatus::NotPresent
}

fn deploy_target(i: &AppInstall, build: &LensfunBuild, ctx: &Ctx) -> DeployTarget {
    let method = if i.flavour == Flavour::Flatpak { "copy (sandbox cannot follow symlinks out)" } else { "symlink" };
    match &i.plan {
        LoadPlan::Default | LoadPlan::DefaultElseDir(_) => DeployTarget {
            dir: Some(i.home_lensfun().shown),
            format: build.max_db,
            method: method.into(),
            reachable_now: true,
            note: format!(
                "Lensfun's user dir - loaded on top of the stock DB. Profiles must be format {} ({}).",
                build.max_db,
                if build.max_db < 2 { "no acm models" } else { "acm allowed" }
            ),
        },
        LoadPlan::Dir(d) => {
            let inside_app = i.base_dir.as_ref().is_some_and(|b| d.host.starts_with(&b.host)) || d.shown.starts_with('<');
            let writable = !inside_app
                && !d.shown.starts_with("/app/")
                && std::fs::metadata(&d.host).map(|m| !m.permissions().readonly()).unwrap_or(false)
                && d.host.starts_with(&ctx.home);
            let opt = i.options_files.iter().find(|f| f.ends_with("(user)")).cloned().unwrap_or_else(|| "the user options file".into());
            DeployTarget {
                dir: writable.then(|| d.shown.clone()),
                format: build.max_db,
                method: if writable { method.into() } else { "needs a merged DB directory".into() },
                reachable_now: writable,
                note: if writable {
                    "the app's own DBDirectory".into()
                } else {
                    format!(
                        "{} only reads {} (the DB that ships inside the app - not ours to change). The Install tab builds a merged directory \
                         (stock DB + your profiles) under ~/.local/share/lensfun-manager and points [Lensfun] DBDirectory in {} at it \
                         - only after you confirm, with a backup of the options file.",
                        i.app_name,
                        d.shown,
                        opt.trim_end_matches(" (user)")
                    )
                },
            }
        }
    }
}

fn probe_plan(i: &AppInstall) -> ProbePlan {
    match &i.plan {
        LoadPlan::Default => ProbePlan::Default,
        LoadPlan::Dir(l) => ProbePlan::Dir(l.host.clone()),
        LoadPlan::DefaultElseDir(l) => ProbePlan::DefaultElseDir(l.host.clone()),
    }
}

fn hits_target(h: &LensHit, xml: Option<&XmlSummary>, extra: &[String]) -> bool {
    let models: Vec<String> = xml
        .map(|x| x.lenses.iter().flat_map(|l| l.models.iter().cloned()).collect())
        .unwrap_or_default();
    models.iter().chain(extra.iter()).any(|m| m == &h.model)
}

pub fn run(ctx: &Ctx, input: &DoctorInput) -> Report {
    let det = detect::detect(ctx);
    let mut findings: Vec<Finding> = det
        .notes
        .iter()
        .map(|n| Finding { severity: Severity::Info, app: None, title: n.clone(), detail: String::new(), fix: None })
        .collect();

    // Image / manual identity.
    let mut image = None;
    if let Some(img) = &input.image {
        match exif::read(ctx, std::slice::from_ref(img)) {
            Ok(mut v) if !v.is_empty() => image = Some(v.remove(0)),
            Ok(_) => {}
            Err(e) => findings.push(Finding { severity: Severity::Warning, app: None, title: "Could not read EXIF".into(), detail: e, fix: None }),
        }
        if image.as_ref().is_some_and(|i| i.make.is_empty()) {
            findings.push(Finding {
                severity: Severity::Warning,
                app: None,
                title: format!("No camera Make/Model in {}", img.display()),
                detail: "exiv2 returned no Exif.Image.Make - is this a RAW file?".into(),
                fix: None,
            });
        }
    }
    let camera_q = image.as_ref().map(|i| (i.make.clone(), i.model.clone())).or_else(|| input.camera.clone());
    let lens_raw = image.as_ref().map(|i| i.lens.clone()).or_else(|| input.lens.clone());
    let focal = image.as_ref().and_then(|i| i.focal);

    if let Some(i) = &image {
        if i.lens.trim().is_empty() {
            findings.push(Finding {
                severity: Severity::Error,
                app: None,
                title: "The photo has no lens name in EXIF".into(),
                detail: "Exif.Photo.LensModel is empty, so no app can auto-match a lens. For an M body this means the lens \
                         was not detected (uncoded lens and no manual lens selection in the camera menu)."
                    .into(),
                fix: Some("Set the lens in the camera's Lens Detection menu, or write the lens into the RAW before editing.".into()),
            });
        }
    }

    let folder_scan = match &input.scan_folder {
        Some(d) => exif::scan_folder(ctx, d, 5000).unwrap_or_else(|e| {
            findings.push(Finding { severity: Severity::Warning, app: None, title: "Folder scan failed".into(), detail: e, fix: None });
            vec![]
        }),
        None => vec![],
    };

    // The profile under test.
    // No profile chosen: check the user's own profiles in Lensfun's user dir
    // (the one RT and darktable read) - the file with an entry for the
    // photo's lens, or the only file there.
    let mut xml_auto = false;
    let lib_build = {
        let lib = crate::library::Library::open(&crate::library::configured_dir(ctx).0).ok().filter(|l| l.exists);
        // Once installed, the apps read the installed file, not the working copy.
        let inst = crate::install::installed_path(ctx);
        if inst.is_file() && crate::install::load_state(ctx).is_some() {
            Some(inst)
        } else {
            lib.map(|l| l.build_path(1)).filter(|p| p.is_file())
        }
    };
    let xml_path = input.xml.clone().or_else(|| {
        let b = lib_build.clone()?;
        xml_auto = true;
        findings.push(Finding {
            severity: Severity::Info,
            app: None,
            title: "Checked your Lensfun Manager library".into(),
            detail: format!("No profile was chosen, so your profiles in {} were checked.", tilde(ctx, &b)),
            fix: None,
        });
        Some(b)
    }).or_else(|| {
        let dir = ctx.data_home.join("lensfun");
        let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
            .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "xml") && p.is_file()).collect())
            .unwrap_or_default();
        files.sort();
        let pick = match lens_raw.as_deref().filter(|l| !l.is_empty()) {
            Some(l) => files
                .iter()
                .find(|f| !whatif::candidates(&xmlinspect::inspect_file(f), l, focal).is_empty())
                .cloned()
                .or_else(|| (files.len() == 1).then(|| files[0].clone())),
            None => (files.len() == 1).then(|| files[0].clone()),
        };
        if let Some(p) = &pick {
            xml_auto = true;
            findings.push(Finding {
                severity: Severity::Info,
                app: None,
                title: format!("No profile chosen - checked {} automatically", tilde(ctx, p)),
                detail: match lens_raw.as_deref().filter(|l| !l.is_empty()) {
                    Some(l) => format!("It is the profile in {} with an entry for \"{l}\".", tilde(ctx, &dir)),
                    None => format!("It is the only profile in {}.", tilde(ctx, &dir)),
                },
                fix: None,
            });
        }
        pick
    });
    let xml_sum = xml_path.as_ref().map(|p| xmlinspect::inspect_file(p));
    let candidates: Vec<xmlinspect::LensEntry> = match (&xml_sum, &lens_raw) {
        (Some(x), Some(l)) if !l.is_empty() => whatif::candidates(x, l, focal).into_iter().cloned().collect(),
        _ => vec![],
    };
    let xml_report = xml_path.as_ref().zip(xml_sum.as_ref()).map(|(p, s)| XmlReport {
        shown: tilde(ctx, p),
        resolved: std::fs::canonicalize(p).map(|r| tilde(ctx, &r)).unwrap_or_else(|_| "(does not exist)".into()),
        summary_version: s.db_version,
        lenses: s.lenses.len(),
        cameras: s.cameras.len(),
        calib_models: s.calib_models.iter().cloned().collect(),
        parse_error: s.parse_error.clone(),
        candidates: candidates.clone(),
        auto_selected: xml_auto,
    });
    if let (Some(x), Some(l)) = (&xml_report, &lens_raw) {
        if !l.is_empty() {
            if x.candidates.is_empty() {
                findings.push(Finding {
                    severity: Severity::Warning,
                    app: None,
                    title: format!("No entry in the XML looks like \"{l}\""),
                    detail: "Matched on the first word of the lens name and the focal length.".into(),
                    fix: None,
                });
            } else if !x.candidates.iter().any(|c| c.models.iter().any(|m| m == l)) {
                findings.push(Finding {
                    severity: Severity::Warning,
                    app: None,
                    title: "The XML's lens name differs from what the camera writes".into(),
                    detail: format!(
                        "Camera writes \"{l}\"; the XML calls it {}. Lensfun matches on name words, so this can stop auto-selection \
                         (the what-if probe below tests it with each app's own Lensfun).",
                        x.candidates.iter().map(|c| format!("\"{}\"", c.models.first().cloned().unwrap_or_default())).collect::<Vec<_>>().join(", ")
                    ),
                    fix: Some(format!("Add <model>{l}</model> as the entry's primary model name.")),
                });
            }
        }
    }

    // What-if files (written once, shared by all apps).
    let whatif_dir = ctx.cache_home.join("lensfun-manager/whatif");
    let mut whatif_files: Vec<(String, PathBuf, Option<String>)> = vec![];
    if !candidates.is_empty() && ctx.allow_probe {
        let refs: Vec<&xmlinspect::LensEntry> = candidates.iter().collect();
        if std::fs::create_dir_all(&whatif_dir).is_ok() {
            let a = whatif_dir.join("as-is-names-v1.xml");
            let _ = std::fs::write(&a, whatif::render_v1(&refs, None));
            whatif_files.push(("format fixed (v1, no acm), names unchanged".into(), a, None));
            if let Some(l) = lens_raw.as_ref().filter(|l| !l.is_empty()) {
                let b = whatif_dir.join("with-exif-alias-v1.xml");
                let _ = std::fs::write(&b, whatif::render_v1(&refs, Some(l)));
                whatif_files.push((format!("format fixed + EXIF name \"{l}\" added"), b, Some(l.clone())));
            }
        }
    }

    let mut app_reports = vec![];
    for inst in det.installs {
        let lbl = label(&inst);
        let build = inst.lib.as_ref().and_then(|l| l.build.clone());
        let assumed = build.is_none();
        let b = build.clone().unwrap_or(LensfunBuild {
            max_db: 1,
            conf_datadir: "/usr/share/lensfun".into(),
            system_updates: "/var/lib/lensfun-updates".into(),
        });
        let map = |shown: &str| inst.map_path(ctx, shown);
        let sources = lookup::resolve(&inst.plan, &b, &inst.home_lensfun(), &map);

        // Probe.
        let spec_app = apps::spec(inst.app);
        let lens_for_app = lens_raw.as_ref().map(|l| {
            let id = ImageId { lens: l.clone(), ..Default::default() };
            match spec_app.lens_search {
                LensSearch::SplitMaker => id.art_lens(),
                LensSearch::Plain => id.darktable_lens(),
            }
        });
        let strategy = match spec_app.lens_search {
            LensSearch::SplitMaker => LensStrategy::SplitMaker,
            LensSearch::Plain => LensStrategy::Plain,
        };
        let mut file_checks: Vec<PathBuf> = xml_path.iter().cloned().collect();
        for s in sources.iter().filter(|s| s.role == "user dir" || s.role == "user updates" || s.role == "app DB directory") {
            if s.dir.files.len() <= 25 {
                for f in &s.dir.files {
                    if !file_checks.iter().any(|c| same_file(c, &f.path)) {
                        file_checks.push(f.path.clone());
                    }
                }
            }
        }
        let lib_host = inst.lib.as_ref().map(|l| l.host.clone());
        let mut probe_skipped = None;
        let base_spec = |extra: Vec<PathBuf>, checks: Vec<PathBuf>| ProbeSpec {
            lib: lib_host.clone().unwrap_or_default(),
            plan: probe_plan(&inst),
            data_home: Some(inst.data_home.host.clone()),
            file_checks: checks,
            extra_files: extra,
            camera: camera_q.clone(),
            lens: lens_for_app.clone().map(|l| (l, strategy)),
            list_filter: lens_for_app.as_ref().and_then(|l| l.split_whitespace().next().map(str::to_string)).into_iter().collect(),
            layout_03: b.max_db == 1 && !assumed,
        };
        let can_probe = if !ctx.allow_probe {
            probe_skipped = Some("probe disabled".into());
            false
        } else if lib_host.as_ref().map_or(true, |p| !p.exists()) {
            probe_skipped = Some("the app's liblensfun could not be located/extracted".into());
            false
        } else if ctx.probe_exe.is_none() {
            probe_skipped = Some("no probe executable".into());
            false
        } else {
            true
        };
        let probe_res = can_probe.then(|| probe::run_ctx(ctx, &base_spec(vec![], file_checks.clone())));
        if let Some(p) = &probe_res {
            if let Some(e) = &p.error {
                findings.push(Finding {
                    severity: Severity::Warning,
                    app: Some(lbl.clone()),
                    title: "Live Lensfun probe failed".into(),
                    detail: e.clone(),
                    fix: None,
                });
            }
        }
        let probe_ok = probe_res.as_ref().filter(|p| p.error.is_none());

        let xml_status = xml_path.as_ref().map(|t| xml_status(&sources, &b, t, probe_ok));

        let auto = match (probe_ok, &camera_q, &lens_for_app) {
            (Some(p), Some(cq), Some(lq)) => Some(AutoMatch {
                camera_query: cq.clone(),
                camera: p.camera.clone(),
                lens_query: lq.clone(),
                attempts: p.lens_attempts.clone(),
                selected: p.lens_hits.first().cloned(),
                others: p.lens_hits.iter().skip(1).take(5).cloned().collect(),
                selected_is_target: p.lens_hits.first().is_some_and(|h| hits_target(h, xml_sum.as_ref(), &[])),
            }),
            _ => None,
        };

        let mut whatifs = vec![];
        if probe_ok.is_some() {
            for (lab, file, alias) in &whatif_files {
                let r = probe::run_ctx(ctx, &base_spec(vec![file.clone()], vec![]));
                let extra: Vec<String> = alias.iter().cloned().collect();
                whatifs.push(WhatIf {
                    label: lab.clone(),
                    file: tilde(ctx, file),
                    selected: r.lens_hits.first().cloned(),
                    selected_is_target: r.lens_hits.first().is_some_and(|h| hits_target(h, xml_sum.as_ref(), &extra)),
                    attempts: r.lens_attempts.clone(),
                });
            }
        }

        let validation = input.validate.as_ref().map(|v| {
            if probe_ok.is_none() {
                return Validation { load: None, selected: None, selected_is_ours: false, attempts: vec![], skipped: Some(probe_skipped.clone().unwrap_or_else(|| "probe failed".into())), stock_clashes: vec![] };
            }
            let r = probe::run_ctx(ctx, &base_spec(vec![v.file.clone()], vec![v.file.clone()]));
            let selected = lens_for_app.as_ref().and(r.lens_hits.first().cloned());
            let mut stock_spec = base_spec(vec![], vec![]);
            stock_spec.list_filter = v.primary.iter().map(|p| p.1.clone()).collect();
            stock_spec.lens = None;
            let stock = probe::run_ctx(ctx, &stock_spec);
            let mut stock_clashes: Vec<StockClash> = Vec::new();
            for h in &stock.listed {
                for (mk, md) in &v.primary {
                    if lf_name_eq(md, &h.model) && !stock_clashes.iter().any(|c| c.ours == *md && c.stock == format!("{} {}", h.maker, h.model)) {
                        stock_clashes.push(StockClash { ours: md.clone(), stock: format!("{} {}", h.maker, h.model), same_maker: lf_name_eq(mk, &h.maker) });
                    }
                }
            }
            Validation {
                stock_clashes,
                load: r.file_checks.first().cloned(),
                selected_is_ours: selected.as_ref().is_some_and(|h| v.names.iter().any(|n| n == &h.model)),
                selected,
                attempts: r.lens_attempts.clone(),
                skipped: r.error.clone(),
            }
        });

        let deploy = deploy_target(&inst, &b, ctx);
        let views = sources.iter().map(|s| view_source(s, &b, xml_path.as_deref())).collect();

        // ---- findings for this app ----
        let f = |sev, title: String, detail: String, fix: Option<String>| Finding { severity: sev, app: Some(lbl.clone()), title, detail, fix };
        if assumed {
            findings.push(f(Severity::Warning, "Lensfun build unknown".into(), "Assumed Lensfun 0.3.x defaults; results are less certain.".into(), None));
        }
        if let LoadPlan::Dir(d) = &inst.plan {
            let set = inst.db_setting.as_ref().map(|s| format!("DBDirectory={} (from {})", s.value, s.source)).unwrap_or_default();
            findings.push(f(
                Severity::Warning,
                format!("{} reads only {}", inst.app_name, d.shown),
                format!(
                    "{set}. A non-empty DBDirectory replaces Lensfun's default lookup, so nothing in {} or /usr/share/lensfun is loaded ({}).",
                    inst.home_lensfun().shown,
                    inst.rule_source
                ),
                Some(deploy.note.clone()),
            ));
        }
        if let LoadPlan::DefaultElseDir(_) = &inst.plan {
            if let Some(fb) = sources.last() {
                if fb.why.contains("MISSING") {
                    findings.push(f(Severity::Warning, "Stock lens DB would not load".into(), fb.why.clone(), None));
                }
            }
        }
        for s in &sources {
            if s.role == "user versioned dir" && s.dir.exists {
                let title = format!("{} is never read", s.loc.shown);
                if !findings.iter().any(|f| f.title == title) {
                    findings.push(Finding {
                        severity: Severity::Info,
                        app: None,
                        title,
                        detail: format!(
                            "{} files there are ignored by every Lensfun version, by every app; only *.xml directly in {} count.",
                            s.dir.files.len(),
                            inst.home_lensfun().shown
                        ),
                        fix: None,
                    });
                }
            }
            for file in &s.dir.files {
                if file.dangling {
                    findings.push(f(Severity::Warning, format!("Broken symlink {}", file.path.display()), String::new(), None));
                }
            }
            // Rejected files in a directory this app actually reads (the
            // --xml target gets its own finding below).
            if s.readness == Readness::Read {
                let rejected: Vec<(String, String)> = s
                    .dir
                    .files
                    .iter()
                    .filter(|fl| !xml_path.as_ref().is_some_and(|t| same_file(&fl.path, t)))
                    .filter_map(|fl| {
                        lookup::file_loadable(fl, &b)
                            .err()
                            .map(|r| (fl.path.file_name().unwrap_or_default().to_string_lossy().into_owned(), r))
                    })
                    .collect();
                if !rejected.is_empty() {
                    let names: Vec<&str> = rejected.iter().take(4).map(|(n, _)| n.as_str()).collect();
                    let more = if rejected.len() > 4 { format!(" and {} more", rejected.len() - 4) } else { String::new() };
                    findings.push(f(
                        Severity::Error,
                        format!("{} file(s) in {} are read but rejected: {}{more}", rejected.len(), s.loc.shown, names.join(", ")),
                        rejected[0].1.clone(),
                        Some(format!(
                            "This app's Lensfun accepts format {} only{}. Pick the file under \"Your custom profile\" to test which fixes would make it auto-match.",
                            b.max_db,
                            if b.max_db < 2 { ", without acm models" } else { "" }
                        )),
                    ));
                }
            }
        }
        match &xml_status {
            Some(XmlStatus::Visible { via }) => findings.push(f(Severity::Ok, "Your XML loads".into(), format!("via {via}"), None)),
            Some(XmlStatus::Rejected { via, reason }) => findings.push(f(
                Severity::Error,
                "Your XML is read but rejected".into(),
                format!("{via}: {reason}"),
                Some(format!(
                    "This app's Lensfun accepts format {} only{}. Importing the profile on the Profiles tab converts it to a file this app reads.",
                    b.max_db,
                    if b.max_db < 2 { ", without acm models" } else { "" }
                )),
            )),
            Some(XmlStatus::NotRead { found_in, reason }) => findings.push(f(
                Severity::Error,
                "Your XML is in a directory this app does not read".into(),
                format!("found in {}: {reason}", found_in.join(", ")),
                Some(deploy.note.clone()),
            )),
            Some(XmlStatus::NotPresent) => findings.push(f(
                Severity::Error,
                "Your XML is not in any directory this app reads".into(),
                String::new(),
                Some(deploy.note.clone()),
            )),
            None => {}
        }
        if let Some(a) = &auto {
            match (&a.camera, &a.selected) {
                (None, _) => findings.push(f(
                    Severity::Error,
                    format!("Camera \"{} {}\" not found", a.camera_query.0, a.camera_query.1),
                    "Without a camera match the lens search has no mount filter and auto-match fails.".into(),
                    None,
                )),
                (Some(_), None) => findings.push(f(
                    Severity::Error,
                    format!("Auto-match finds no lens for \"{}\"", a.lens_query),
                    format!("Tried: {}", a.attempts.join(" | ")),
                    None,
                )),
                (Some(_), Some(h)) if a.selected_is_target => {
                    findings.push(f(Severity::Ok, format!("Auto-selects your profile \"{}\"", h.model), String::new(), None))
                }
                (Some(_), Some(h)) => findings.push(f(
                    Severity::Warning,
                    format!("Auto-selects a different lens: \"{} {}\"", h.maker, h.model),
                    "That entry is not from your XML.".into(),
                    None,
                )),
            }
        }
        for w in &whatifs {
            let (sev, t) = match (&w.selected, w.selected_is_target) {
                (Some(h), true) => (Severity::Info, format!("What-if ({}): would auto-select \"{}\"", w.label, h.model)),
                (Some(h), false) => (Severity::Info, format!("What-if ({}): would auto-select another lens \"{}\"", w.label, h.model)),
                (None, _) => (Severity::Info, format!("What-if ({}): still no auto-match", w.label)),
            };
            findings.push(f(sev, t, format!("Tried: {}", w.attempts.join(" | ")), None));
        }
        for n in &inst.notes {
            findings.push(f(Severity::Info, n.clone(), String::new(), None));
        }

        app_reports.push(AppReport {
            label: lbl,
            install: inst,
            build,
            sources: views,
            xml_status,
            probe: probe_res,
            probe_skipped,
            auto,
            whatifs,
            validation,
            deploy,
        });
    }

    let lib_dir = crate::library::configured_dir(ctx).0;
    let lib = crate::library::Library::open(&lib_dir).ok();
    let library = LibraryReport {
        dir: tilde(ctx, &lib_dir),
        exists: lib.as_ref().is_some_and(|l| l.exists),
        profiles: lib.as_ref().map(|l| l.manifest.profiles.len()).unwrap_or(0),
    };

    let summary = summarise(&app_reports, xml_report.as_ref(), image.as_ref());
    let overview = overview(ctx, &app_reports, image.as_ref(), lib.as_ref().filter(|l| l.exists));
    Report {
        tool_version: env!("CARGO_PKG_VERSION").into(),
        input: input.clone(),
        image,
        folder_scan,
        xml: xml_report,
        library,
        apps: app_reports,
        findings,
        summary,
        overview,
    }
}

/// The app loads the library's installed build.
fn reaches_library(a: &AppReport) -> bool {
    if let LoadPlan::Dir(l) = &a.install.plan {
        if l.host.join(crate::install::MARKER).is_file() {
            return true;
        }
    }
    a.sources.iter().filter(|s| s.readness == Readness::Read).any(|s| s.files.iter().any(|f| f.name == crate::install::LINK_NAME && f.rejected.is_none()))
}

fn overview(ctx: &Ctx, apps: &[AppReport], image: Option<&ImageId>, lib: Option<&crate::library::Library>) -> Overview {
    let profiles = lib.map(|l| l.manifest.profiles.as_slice()).unwrap_or(&[]);
    let names: Vec<&String> = profiles.iter().flat_map(|p| std::iter::once(&p.model).chain(p.other_names.iter())).collect();
    let ours = |m: &str| names.iter().any(|n| lf_name_eq(n, m));
    let lens = image.map(|i| i.lens.clone()).filter(|l| !l.is_empty());
    let lens_in_lib = lens.as_deref().is_some_and(&ours);
    let installed = crate::install::load_state(ctx).is_some();

    let mut lines = vec![];
    let mut unreached = vec![];
    for a in apps {
        let reach = reaches_library(a);
        if !reach {
            unreached.push(a.install.app_name.clone());
        }
        let (state, line) = match (&lens, &a.auto) {
            (Some(l), Some(au)) => match &au.selected {
                Some(h) if reach && ours(&h.model) => ("ok", format!("Auto-selects your profile “{}”", h.model)),
                Some(h) if !lens_in_lib => ("ok", format!("Auto-selects its built-in profile “{}”", h.model)),
                Some(h) => ("bad", format!("Auto-selects the built-in “{}” instead of yours", h.model)),
                None if !reach && !profiles.is_empty() => ("bad", format!("Finds no profile for “{l}”: it doesn't see your library yet")),
                None if profiles.is_empty() => ("bad", format!("Finds no profile for “{l}”")),
                None => ("bad", format!("Finds no profile for “{l}”: your library has none with this name")),
            },
            _ if profiles.is_empty() => ("warn", "No profiles from Lensfun Manager yet".to_string()),
            _ if reach => ("ok", format!("Reads your library ({} profiles)", profiles.len())),
            _ => ("bad", "Doesn't see your library yet".to_string()),
        };
        lines.push(AppLine { app: a.label.clone(), state: state.into(), line });
    }

    let mut steps = vec![];
    if profiles.is_empty() {
        steps.push(Step {
            title: "Add your lens profiles".into(),
            detail: "On the Profiles tab, choose your Adobe LCP profiles (a folder of them, or single files).".into(),
            tab: Some("library".into()),
            profile: None,
        });
    } else if let (Some(l), false) = (&lens, lens_in_lib) {
        let similar = profiles.iter().find(|p| crate::convert::similarity(&p.model, l) >= 0.5);
        steps.push(match similar {
            Some(p) => Step {
                title: format!("Give “{}” the camera's lens name", p.model),
                detail: format!("The camera writes “{l}”, and the apps match on that exact name. Adding it to the profile keeps the old name as an alias."),
                tab: None,
                profile: Some(p.id.clone()),
            },
            None => Step {
                title: format!("Add a profile for “{l}”"),
                detail: "Import its LCP on the Profiles tab, then check this photo again. Lenses without a profile anywhere get no correction.".into(),
                tab: Some("library".into()),
                profile: None,
            },
        });
    }
    if !profiles.is_empty() && !unreached.is_empty() {
        unreached.dedup();
        steps.push(Step {
            title: if installed { "Install again".into() } else { "Install into your apps".into() },
            detail: format!(
                "{} {} see your library yet. On the Install tab, review the changes and press Install. Close ART first.",
                unreached.join(", "),
                if unreached.len() == 1 { "doesn't" } else { "don't" }
            ),
            tab: Some("install".into()),
            profile: None,
        });
    }

    let mut notes = vec![];
    let mut old: Vec<String> = apps
        .iter()
        .flat_map(|a| a.sources.iter().filter(|s| s.role == "user dir").flat_map(|s| s.files.iter()))
        .filter(|f| f.rejected.is_some() && f.name != crate::install::LINK_NAME)
        .map(|f| f.name.clone())
        .collect();
    old.sort();
    old.dedup();
    if !old.is_empty() {
        notes.push(format!(
            "{} in ~/.local/share/lensfun can't be read by these apps (wrong format), so they skip {}. That's harmless, and it explains the “rejected” errors in the details. To use {}, import {} on the Profiles tab, which converts it.",
            old.join(", "),
            if old.len() == 1 { "it" } else { "them" },
            if old.len() == 1 { "its lenses" } else { "their lenses" },
            if old.len() == 1 { "it" } else { "them" }
        ));
    }
    if installed && steps.is_empty() {
        notes.push("Restart any app that was open when you installed: Lensfun reads its database when the app starts.".into());
    }

    let bad = lines.iter().any(|l| l.state == "bad");
    let all_ok = lines.iter().all(|l| l.state == "ok");
    let (status, headline) = if !steps.is_empty() {
        ("action", format!("Not ready yet. Next: {}.", steps[0].title.trim_end_matches('.')))
    } else if all_ok && !lines.is_empty() {
        ("ready", if lens.is_some() { "All set: every app picks the right profile for this photo automatically.".to_string() } else { "All set: every app reads your library. Pick a photo to confirm a lens.".to_string() })
    } else if bad {
        ("problem", "Something isn't working and there's no automatic fix. Open the details for the app marked ✗.".to_string())
    } else if lines.is_empty() {
        ("problem", "No ART, RawTherapee or darktable installation was found.".to_string())
    } else {
        ("action", "Nothing to fix, but nothing from Lensfun Manager is in use yet.".to_string())
    };
    Overview { status: status.into(), headline, apps: lines, steps, notes }
}

/// Plain-language bottom line, one paragraph per app.
fn summarise(apps: &[AppReport], xml: Option<&XmlReport>, image: Option<&ImageId>) -> Vec<String> {
    let mut out = vec![];
    for a in apps {
        let mut s = format!("{}: ", a.label);
        let lf = a
            .install
            .lib
            .as_ref()
            .map(|l| format!("Lensfun {} (DB format {})", l.version.clone().unwrap_or_else(|| "0.3.x".into()), a.build.as_ref().map(|b| b.max_db).unwrap_or(1)))
            .unwrap_or_else(|| "unknown Lensfun".into());
        let reads: Vec<&str> = a.sources.iter().filter(|s| s.readness == Readness::Read).map(|s| s.shown.as_str()).collect();
        s.push_str(&format!("uses {lf} and reads {}. ", reads.join(" + ")));
        if let (Some(st), Some(x)) = (&a.xml_status, xml) {
            s.push_str(&match st {
                XmlStatus::Visible { .. } => format!("{} loads. ", x.shown),
                XmlStatus::Rejected { reason, .. } => {
                    format!("{} is read but rejected: {}. ", x.shown, reason.split(". Lensfun says").next().unwrap_or(reason))
                }
                XmlStatus::NotRead { .. } | XmlStatus::NotPresent => format!("{} is never read. ", x.shown),
            });
        }
        if xml.is_none() {
            let rejected: Vec<&str> = a
                .sources
                .iter()
                .filter(|s| s.readness == Readness::Read && s.role != "system DB")
                .flat_map(|s| s.files.iter().filter(|f| f.rejected.is_some()).map(|f| f.name.as_str()))
                .collect();
            if !rejected.is_empty() {
                s.push_str(&format!("It rejects {} (wrong format for this Lensfun). ", rejected.join(", ")));
            }
        }
        if let (Some(au), Some(img)) = (&a.auto, image) {
            s.push_str(&match (&au.selected, au.selected_is_target) {
                (Some(h), true) => format!("A photo with lens \"{}\" auto-selects your profile \"{}\". ", img.lens, h.model),
                (Some(h), false) => format!("A photo with lens \"{}\" auto-selects \"{}\" (not yours). ", img.lens, h.model),
                (None, _) => format!("A photo with lens \"{}\" auto-selects nothing. ", img.lens),
            });
            let fixed = a.whatifs.iter().find(|w| w.selected_is_target);
            let names_ok = a.whatifs.first().is_some_and(|w| w.selected_is_target);
            if !au.selected_is_target {
                s.push_str(&match fixed {
                    Some(_) if names_ok => "Once the file is loadable here, the current names already auto-match.".into(),
                    Some(w) => format!("Fixing the format alone is not enough; the what-if with {} does auto-match.", w.label.split(" + ").last().unwrap_or("")),
                    None if a.whatifs.is_empty() => String::new(),
                    None => "Even with the format fixed and the EXIF name added it would not auto-match.".into(),
                });
            }
        }
        out.push(s.trim().to_string());
    }
    out
}
