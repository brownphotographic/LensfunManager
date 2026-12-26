use clap::{Parser, Subcommand};
use lfm_core::{contribute, convert, ctx::Ctx, doctor, fit, install, library::{self, Library}, render};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "lensfun-manager", version, about = "Manage custom Lensfun lens profiles for ART, RawTherapee and darktable")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Explain which Lensfun directories each app reads and why a profile does (not) show up. Read-only.
    Doctor {
        /// The profile XML that should appear.
        #[arg(long)]
        xml: Option<PathBuf>,
        /// A RAW file: camera and lens are read from its EXIF exactly as the apps do.
        #[arg(long)]
        image: Option<PathBuf>,
        /// Camera as "Maker|Model" (when no --image).
        #[arg(long)]
        camera: Option<String>,
        /// Lens name as the camera writes it (when no --image).
        #[arg(long)]
        lens: Option<String>,
        /// List the distinct camera/lens strings found in this folder's RAWs.
        #[arg(long)]
        scan: Option<PathBuf>,
        /// Machine-readable output.
        #[arg(long)]
        json: bool,
        /// Also write the report to FILE (JSON if FILE ends in .json or --json is set, else text).
        #[arg(short, long, value_name = "FILE")]
        output: Option<PathBuf>,
        /// Skip the live Lensfun probe (static analysis only).
        #[arg(long)]
        no_probe: bool,
    },
    /// Fit Lensfun format-1 (0.3.x) models to Adobe LCP or v2 acm data and report the error. Read-only unless --emit.
    Fit {
        /// LCP file(s) or folder(s), searched recursively.
        #[arg(long, num_args = 1..)]
        lcp: Vec<PathBuf>,
        /// Lensfun v2 XML with acm entries.
        #[arg(long)]
        xml: Option<PathBuf>,
        /// What to fit from: lcp, xml, or both (fit from LCP, compare with the XML).
        #[arg(long, default_value = "lcp")]
        source: String,
        /// Only lenses whose name contains this.
        #[arg(long)]
        lens: Option<String>,
        /// Which corrections: any of dist,tca,vign (default all).
        #[arg(long, default_value = "all")]
        corrections: String,
        /// Image size for the pixel errors, e.g. 7864x5200 (default: the LCP's own, else 6000x4000).
        #[arg(long)]
        size: Option<String>,
        #[arg(long)]
        json: bool,
        /// Write a format-1 Lensfun XML with the fitted lenses to FILE (needs --mount).
        #[arg(long, value_name = "FILE")]
        emit: Option<PathBuf>,
        /// Mount for --emit, e.g. "Leica M".
        #[arg(long)]
        mount: Option<String>,
        /// Lens maker for --emit (default: the profile's).
        #[arg(long)]
        maker: Option<String>,
    },
    /// Install the library's build where every app reads it (plan only, unless --apply).
    Install {
        #[arg(long)]
        apply: bool,
    },
    /// Undo the install (plan only, unless --apply).
    Uninstall {
        #[arg(long)]
        apply: bool,
    },
    /// After install: what each app auto-selects for a photo, by its real lookup.
    Verify {
        #[arg(long)]
        photo: Option<PathBuf>,
    },
    /// Inside the Flatpak: which folders and permissions the app can reach, and how to grant the rest. Read-only.
    Access {
        #[arg(long)]
        json: bool,
    },
    /// Check RAW calibration photos of one lens and package them for Lensfun's calibration service. Writes only --output.
    Contribute {
        /// Lens name as the camera writes it (default: from the photos).
        #[arg(long)]
        lens: Option<String>,
        /// Focal length or range, e.g. 50 or 24-70 (default: from the lens name).
        #[arg(long)]
        focal: Option<String>,
        /// Largest and smallest opening, e.g. 1.4-16 (default: from the lens name, to f/16).
        #[arg(long)]
        aperture: Option<String>,
        /// Photos (files or folders) of straight lines.
        #[arg(long, num_args = 1..)]
        distortion: Vec<PathBuf>,
        /// Photos of high-contrast edges, for colour fringing (default: the distortion photos).
        #[arg(long, num_args = 1..)]
        tca: Vec<PathBuf>,
        /// Photos through a diffuser.
        #[arg(long, num_args = 1..)]
        vignetting: Vec<PathBuf>,
        /// Write the package to FILE (.tar.gz). You upload it yourself.
        #[arg(short, long, value_name = "FILE")]
        output: Option<PathBuf>,
    },
    /// The central profile library (writes only inside the library folder and its config file).
    Library {
        #[command(subcommand)]
        cmd: LibCmd,
    },
}

#[derive(Subcommand)]
enum LibCmd {
    /// Show the library and its profiles.
    Status,
    /// Use DIR as the library (remembered in ~/.config/lensfun-manager/config.json).
    Use { dir: PathBuf },
    /// Import LCP files/folders (or a Lensfun XML with --source xml|both).
    Import {
        #[arg(required = true)]
        paths: Vec<PathBuf>,
        #[arg(long, default_value = "lcp")]
        source: String,
        #[arg(long, default_value = "all")]
        corrections: String,
        #[arg(long)]
        size: Option<String>,
        /// Mount for lenses whose mount can't be guessed from the name.
        #[arg(long)]
        mount: Option<String>,
        /// Only lenses whose name contains this.
        #[arg(long)]
        lens: Option<String>,
        /// Also import lenses whose worst error is 2 px or more.
        #[arg(long)]
        include_poor: bool,
        /// Show what would be imported, change nothing.
        #[arg(long)]
        dry_run: bool,
    },
    /// Read a photo's EXIF lens name; with --apply, give it to the best-matching profile.
    Learn {
        photo: PathBuf,
        #[arg(long)]
        apply: bool,
    },
    /// Build, then load the build into every app's own Lensfun (nothing installed).
    Check {
        #[arg(long)]
        photo: Option<PathBuf>,
    },
    /// Remove a profile (and its copied source).
    Remove { id: String },
}


fn range(s: &str) -> Result<(f64, f64), String> {
    let (a, b) = s.split_once('-').unwrap_or((s, s));
    match (a.trim().parse(), b.trim().parse()) {
        (Ok(a), Ok(b)) => Ok((a, b)),
        _ => Err(format!("'{s}' is not a number or a range like 24-70")),
    }
}

struct ContributeArgs {
    lens: Option<String>,
    focal: Option<String>,
    aperture: Option<String>,
    sets: [(contribute::Kind, Vec<PathBuf>); 3],
    output: Option<PathBuf>,
}

fn contribute_cmd(a: ContributeArgs) -> Result<(), String> {
    let ctx = Ctx::from_env();
    let reuse_for_tca = a.sets[1].1.is_empty();
    let mut shots = vec![];
    for (kind, paths) in a.sets {
        if !paths.is_empty() {
            let paths: Vec<PathBuf> = paths.into_iter().map(expand).collect();
            shots.extend(contribute::read_photos(&ctx, &paths)?.into_iter().map(|photo| contribute::Shot { kind: Some(kind), photo, focal: None, aperture: None }));
        }
    }
    let model = a.lens.or_else(|| shots.iter().find_map(|s| s.photo.lens.clone())).ok_or("The photos don't name the lens: give it with --lens")?;
    let (f, w) = contribute::parse_name(&model);
    let (focal_min, focal_max) = match a.focal {
        Some(s) => range(&s)?,
        None => f.ok_or("The lens name doesn't say its focal length: give it with --focal")?,
    };
    let (widest, narrowest) = match a.aperture {
        Some(s) => range(&s)?,
        None => (w.ok_or("The lens name doesn't say its largest opening: give it with --aperture")?, 16.0),
    };
    let r = contribute::Request { lens: contribute::Lens { model, focal_min, focal_max, widest, narrowest }, shots, reuse_for_tca };
    let c = contribute::check(&r);
    println!("{}", r.lens.model);
    match contribute::coverage(&ctx, &r.lens.model) {
        contribute::Coverage { found: Some(k), .. } => {
            let has: Vec<&str> = [(k.distortion, "distortion"), (k.tca, "colour fringing"), (k.vignetting, "vignetting")].iter().filter(|x| x.0).map(|x| x.1).collect();
            println!("Already in the Lensfun database on this computer, with: {}", if has.is_empty() { "no corrections".into() } else { has.join(", ") });
        }
        contribute::Coverage { database_date: None, .. } => println!("No Lensfun database found on this computer to look it up in."),
        _ => println!("Not in the Lensfun database on this computer."),
    }
    let nums = |v: &[f64], pre: &str| v.iter().map(|x| format!("{pre}{x}")).collect::<Vec<_>>().join(", ");
    println!("Focal lengths (mm): {}   vignetting at: {}", nums(&c.plan.focals, ""), nums(&c.plan.apertures, "f/"));
    for g in &c.groups {
        let state = match g.state {
            contribute::State::Empty => "none",
            contribute::State::Incomplete => "INCOMPLETE",
            contribute::State::Complete => "complete",
        };
        println!("{:<11} {} photo(s), {state}", g.kind.folder(), g.photos);
        for t in g.todo.iter().chain(&g.tips) {
            println!("            {t}");
        }
    }
    for p in &c.problems {
        println!("PROBLEM: {p}");
    }
    if r.shots.iter().any(|s| s.focal().is_none() || s.aperture().is_none()) {
        println!("note: missing values can be filled in in the app, under Contribute.");
    }
    if c.with_location > 0 {
        println!("note: {} photo(s) record where they were taken.", c.with_location);
    }
    if let Some(o) = a.output.map(expand) {
        if o.exists() {
            return Err(format!("{} exists - not overwriting", o.display()));
        }
        let p = contribute::package(&r, &o)?;
        println!("\n{} photos written to {}\nUpload it at {}\n\nComment for the upload form (it becomes public):\n{}", p.files, p.path.display(), contribute::UPLOAD_URL, c.comment);
    } else if !c.ready {
        return Err("Not ready to package yet.".into());
    }
    Ok(())
}

fn print_plan(p: &install::Plan) {
    for a in &p.actions {
        let tag = match a.status {
            install::Status::Create => "CREATE ",
            install::Status::Update => "CHANGE ",
            install::Status::Remove => "REMOVE ",
            install::Status::Unchanged => "ok     ",
            install::Status::Blocked => "SKIP   ",
        };
        println!("{tag} {}", a.summary);
        if !a.apps.is_empty() {
            println!("        for {}", a.apps.join(", "));
        }
        for d in &a.details {
            println!("        {d}");
        }
        if let Some(r) = &a.reason {
            println!("        because {r}");
        }
    }
    for n in &p.notes {
        println!("note: {n}");
    }
    for b in &p.blockers {
        println!("BLOCKED: {b}");
    }
}

fn install_cmd(uninstall: bool, apply: bool) -> Result<(), String> {
    let ctx = Ctx::from_env();
    let mut lib = open_library(&ctx);
    let p = if uninstall {
        install::plan_uninstall(&ctx)
    } else {
        lib.build()?;
        install::plan_install(&ctx, &lib, &install::Choices::new())?
    };
    if uninstall && !p.installed {
        println!("nothing is installed");
        return Ok(());
    }
    print_plan(&p);
    if p.changes() == 0 {
        println!("nothing to change");
        return Ok(());
    }
    if !apply {
        println!("dry run: {} change(s). Run again with --apply to make them.", p.changes());
        return Ok(());
    }
    let r = install::apply(&ctx, &lib, uninstall, &p.fingerprint, &install::Choices::new())?;
    for d in &r.done {
        println!("done: {d}");
    }
    for s in &r.skipped {
        println!("skipped: {s}");
    }
    Ok(())
}

fn parse_size(s: &str) -> Option<(u32, u32)> {
    s.split_once(['x', 'X']).and_then(|(w, h)| Some((w.trim().parse().ok()?, h.trim().parse().ok()?)))
}

fn open_library(ctx: &Ctx) -> Library {
    Library::open(&library::configured_dir(ctx).0).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1)
    })
}

fn library_cmd(cmd: LibCmd) -> Result<(), String> {
    let ctx = Ctx::from_env();
    match cmd {
        LibCmd::Status => {
            let (dir, configured) = library::configured_dir(&ctx);
            println!("library: {}{}", dir.display(), if configured { "" } else { "  (default; not chosen yet)" });
            let lib = Library::open(&dir)?;
            if !lib.exists {
                println!("empty");
            }
            for p in &lib.manifest.profiles {
                let px = p.summary.worst_px.map(|v| format!("{v:.2} px")).unwrap_or_else(|| "-".into());
                println!("  {:<40} {:<8} {:>9}  {}  [{}]{}", p.model, p.mount, px, p.summary.models.join("/"), p.id, if p.mount_confirmed { " mount from photo" } else { "" });
                for e in &p.summary.errors {
                    println!("      not in build: {e}");
                }
            }
            Ok(())
        }
        LibCmd::Use { dir } => {
            let dir = expand(dir);
            Library::check_new(&dir)?;
            library::save_config(&ctx, &library::Config { library_dir: Some(dir.clone()) })?;
            println!("library: {}", dir.display());
            Ok(())
        }
        LibCmd::Import { paths, source, corrections, size, mount, lens, include_poor, dry_run } => {
            let mut lib = open_library(&ctx);
            let paths: Vec<PathBuf> = paths.into_iter().map(expand).collect();
            let is_xml = |p: &PathBuf| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("xml"));
            let source = match source.as_str() {
                "xml" => convert::SourceChoice::Xml,
                "both" => convert::SourceChoice::Both,
                _ => convert::SourceChoice::Lcp,
            };
            let mut input = library::import_input(
                paths.iter().filter(|p| !is_xml(p)).cloned().collect(),
                paths.iter().find(|p| is_xml(p)).cloned(),
                source,
                fit::Corrections::parse(&corrections)?,
                size.as_deref().map(|s| parse_size(s).ok_or(format!("bad --size '{s}'"))).transpose()?,
            );
            input.lens_filter = lens;
            let (mut cands, errs) = library::preview(&lib, &input);
            for e in &errs {
                eprintln!("error: {e}");
            }
            let mut take = Vec::new();
            for c in cands.iter_mut() {
                if c.mount.is_empty() {
                    if let Some(m) = &mount {
                        c.mount = m.clone();
                    }
                }
                let poor = c.summary.worst_px.is_some_and(|v| v >= 2.0);
                let why = if c.mount.is_empty() {
                    Some("no mount (pass --mount)")
                } else if poor && !include_poor {
                    Some("worst error >= 2 px (pass --include-poor)")
                } else {
                    None
                };
                let px = c.summary.worst_px.map(|v| format!("{v:.2} px")).unwrap_or_else(|| "-".into());
                println!("{} {:<40} {:<8} {:>9}{}{}", if why.is_none() { "+" } else { "-" }, c.model, c.mount, px, c.duplicate_of.as_ref().map(|d| format!("  replaces {d}")).unwrap_or_default(), why.map(|w| format!("  skipped: {w}")).unwrap_or_default());
                if why.is_none() {
                    take.push(c.clone());
                }
            }
            if dry_run {
                println!("dry run: {} of {} would be imported", take.len(), cands.len());
                return Ok(());
            }
            lib.add(&take)?;
            let b = lib.build()?;
            println!("imported {}; build has {} lens(es): {}", take.len(), b.lenses, b.v1.display());
            Ok(())
        }
        LibCmd::Learn { photo, apply } => {
            let mut lib = open_library(&ctx);
            let l = lib.learn(&ctx, &expand(photo))?;
            println!("lens in EXIF: \"{}\"{}", l.image.lens, l.image.focal.map(|f| format!(" at {f} mm")).unwrap_or_default());
            if let Some(c) = &l.camera {
                println!("camera: {} {} -> mount {}, crop {} (via {})", c.maker, c.model, c.mount, c.cropfactor, l.camera_from.clone().unwrap_or_default());
            }
            for m in &l.matches {
                println!("  {:.0}%  {}  ({})", m.score * 100.0, lib.profile(&m.id).map(|p| p.model.as_str()).unwrap_or(&m.id), m.why);
            }
            match (apply, l.matches.first()) {
                (true, Some(m)) => {
                    let id = m.id.clone();
                    lib.apply_learned(&id, &l)?;
                    lib.build()?;
                    println!("applied to {id}");
                }
                (true, None) => return Err("no matching profile".into()),
                _ => {}
            }
            Ok(())
        }
        LibCmd::Check { photo } => {
            let mut lib = open_library(&ctx);
            let r = lib.validate(&ctx, photo.map(expand).as_deref())?;
            println!("build: {} lens(es) in {}", r.build.lenses, r.build.v1.display());
            for (id, e) in &r.build.errors {
                println!("  left out {id}: {e}");
            }
            for a in &r.apps {
                let load = match (&a.skipped, a.loads) {
                    (Some(s), _) => format!("not checked ({s})"),
                    (None, true) => format!("loads, {} lens(es)", a.lenses_loaded),
                    (None, false) => format!("REJECTED {}", a.messages.join(" ")),
                };
                let sel = match (&r.photo_lens, &a.selected) {
                    (None, _) => String::new(),
                    (Some(l), Some(s)) => format!(" | \"{l}\" -> {s}{}", if a.selected_is_ours { " (yours) OK" } else { " NOT OURS" }),
                    (Some(l), None) => format!(" | \"{l}\" -> nothing"),
                };
                println!("  {:<34} {load}{sel}", a.app);
                for c in &a.stock_clashes {
                    if c.same_maker {
                        println!("  {:<34} replaces stock \"{}\" (same maker and name)", "", c.stock);
                    } else {
                        println!("  {:<34} COMPETES with stock \"{}\": same name, other maker - both load and auto-match may pick either; set the maker to the stock one", "", c.stock);
                    }
                }
            }
            if r.apps.iter().any(|a| a.stock_clashes.iter().any(|c| c.same_maker)) {
                println!("note: Lensfun keeps one entry per maker + name + crop factor, the one loaded last. RawTherapee and darktable load your user folder after the stock database, so yours wins; for ART the install step leaves the stock copy out of the merged folder.");
            }
            Ok(())
        }
        LibCmd::Remove { id } => {
            let mut lib = open_library(&ctx);
            lib.remove(&id)?;
            lib.build()?;
            println!("removed {id}");
            Ok(())
        }
    }
}

fn expand(p: PathBuf) -> PathBuf {
    match p.to_str().and_then(|s| s.strip_prefix("~/")) {
        Some(rest) => std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join(rest),
        None => p,
    }
}

fn main() {
    if let Some(code) = lfm_core::maybe_run_probe_child() {
        std::process::exit(code);
    }
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Doctor { xml, image, camera, lens, scan, json, output, no_probe } => {
            let mut ctx = Ctx::from_env();
            ctx.allow_probe = !no_probe;
            let camera = camera.map(|c| match c.split_once('|') {
                Some((a, b)) => (a.trim().to_string(), b.trim().to_string()),
                None => (String::new(), c),
            });
            let input = doctor::DoctorInput {
                xml: xml.map(expand),
                image: image.map(expand),
                camera,
                lens,
                scan_folder: scan.map(expand),
                validate: None,
            };
            let report = doctor::run(&ctx, &input);
            let as_json = |r: &doctor::Report| serde_json::to_string_pretty(r).unwrap() + "\n";
            let out = if json { as_json(&report) } else { render::text(&report) };
            print!("{out}");
            if let Some(path) = output.map(expand) {
                let file_json = json || path.extension().is_some_and(|e| e.eq_ignore_ascii_case("json"));
                let contents = if file_json { as_json(&report) } else { render::text(&report) };
                if let Err(e) = std::fs::write(&path, contents) {
                    eprintln!("could not write {}: {e}", path.display());
                    std::process::exit(1);
                }
                eprintln!("report written to {}", path.display());
            }
        }
        Cmd::Install { apply } => {
            if let Err(e) = install_cmd(false, apply) {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        Cmd::Uninstall { apply } => {
            if let Err(e) = install_cmd(true, apply) {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        Cmd::Access { json } => {
            let a = lfm_core::access::check(&Ctx::from_env());
            if json {
                println!("{}", serde_json::to_string_pretty(&a).unwrap_or_default());
            } else if !a.sandboxed {
                println!("Not running as a Flatpak: no sandbox, nothing to grant.");
            } else {
                for i in &a.items {
                    let st = match i.state {
                        lfm_core::access::State::Ok => "ok",
                        lfm_core::access::State::Missing => "MISSING",
                        lfm_core::access::State::ReadOnly => "READ-ONLY",
                        lfm_core::access::State::NotPresent => "-",
                    };
                    println!("{st:<10} {}{}  [{}]", i.label, i.path.as_ref().map(|p| format!(" ({p})")).unwrap_or_default(), if i.required { "needed" } else { "optional" });
                    if i.state != lfm_core::access::State::Ok {
                        println!("           {}", i.command);
                    }
                }
                println!("{} needed permission(s) missing", a.missing_required);
            }
        }
        Cmd::Verify { photo } => {
            let ctx = Ctx::from_env();
            let lib = open_library(&ctx);
            match install::verify(&ctx, &lib, photo.map(expand).as_deref()) {
                Ok((photo, apps)) => {
                    println!("photo: {}", photo.display());
                    for a in apps {
                        println!("  {:<34} \"{}\" -> {}", a.app, a.lens, match (&a.selected, a.is_ours) {
                            (Some(s), true) => format!("{s} (yours) OK"),
                            (Some(s), false) => format!("{s} NOT YOURS"),
                            (None, _) => "nothing".into(),
                        });
                    }
                }
                Err(e) => {
                    eprintln!("{e}");
                    std::process::exit(1);
                }
            }
        }
        Cmd::Library { cmd } => {
            if let Err(e) = library_cmd(cmd) {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        Cmd::Contribute { lens, focal, aperture, distortion, tca, vignetting, output } => {
            use contribute::Kind;
            let sets = [(Kind::Distortion, distortion), (Kind::Tca, tca), (Kind::Vignetting, vignetting)];
            if let Err(e) = contribute_cmd(ContributeArgs { lens, focal, aperture, sets, output }) {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        Cmd::Fit { lcp, xml, source, lens, corrections, size, json, emit, mount, maker } => {
            let fail = |m: String| -> ! {
                eprintln!("{m}");
                std::process::exit(2)
            };
            let source = match source.as_str() {
                "lcp" => convert::SourceChoice::Lcp,
                "xml" => convert::SourceChoice::Xml,
                "both" => convert::SourceChoice::Both,
                o => fail(format!("--source must be lcp, xml or both, not '{o}'")),
            };
            let size = size.map(|s| {
                s.split_once(['x', 'X'])
                    .and_then(|(w, h)| Some((w.trim().parse().ok()?, h.trim().parse().ok()?)))
                    .unwrap_or_else(|| fail(format!("--size must look like 7864x5200, not '{s}'")))
            });
            if emit.is_some() && mount.is_none() {
                fail("--emit needs --mount (e.g. --mount \"Leica M\"); an LCP does not say which mount a lens has".into());
            }
            let input = convert::ConvertInput {
                lcp: lcp.into_iter().map(expand).collect(),
                xml: xml.map(expand),
                source,
                lens_filter: lens,
                corrections: Some(fit::Corrections::parse(&corrections).unwrap_or_else(|e| fail(e))),
                size,
                exclude: None,
            };
            let rep = convert::run(&input);
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                print!("{}", convert::text(&rep));
            }
            if let (Some(path), Some(mount)) = (emit.map(expand), mount) {
                let lenses: Vec<String> = rep
                    .results
                    .iter()
                    .filter_map(|r| r.primary_report())
                    .map(|r| {
                        // Primary name: the camera's own (EXIF-style) spelling when the profile lists one.
                        let model = r.exif_names.first().cloned().unwrap_or_else(|| r.model.clone());
                        fit::lens_v1(r, maker.as_deref().unwrap_or(&r.maker), &model, &mount)
                    })
                    .collect();
                if path.exists() {
                    fail(format!("{} exists - not overwriting", path.display()));
                }
                if let Err(e) = std::fs::write(&path, fit::file_v1(&lenses)) {
                    fail(format!("could not write {}: {e}", path.display()));
                }
                eprintln!("{} lens(es) written to {}", lenses.len(), path.display());
            }
            if !rep.errors.is_empty() {
                std::process::exit(1);
            }
        }
    }
}
