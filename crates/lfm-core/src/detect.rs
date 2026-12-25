//! Find every install of the supported apps: native, Flatpak, AppImage, and
//! extracted AppImage bundles - plus the launchers that start them.

use crate::appimage::AppImage;
use crate::apps::{self, AppKind, AppSpec};
use crate::ctx::Ctx;
use crate::libinfo::{self, LibInfo};
use crate::lookup::{LoadPlan, Loc};
use crate::options::{self, DbDirSetting, KeyFile};
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Flavour {
    Native,
    Flatpak,
    AppImage,
    /// An AppImage unpacked with `--appimage-extract` (a `squashfs-root`).
    Extracted,
}

#[derive(Debug, Clone, Serialize)]
pub struct Launcher {
    pub desktop_file: PathBuf,
    pub name: String,
    pub exec: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AppInstall {
    pub app: AppKind,
    pub app_name: String,
    pub flavour: Flavour,
    /// Binary, AppImage file, bundle dir, or Flatpak id.
    pub location: String,
    pub version: Option<String>,
    pub launchers: Vec<Launcher>,
    pub lib: Option<LibInfo>,
    pub base_dir: Option<Loc>,
    pub bundled_db: Option<Loc>,
    pub options_files: Vec<String>,
    pub db_setting: Option<DbDirSetting>,
    /// `$XDG_DATA_HOME` as this app sees it (Lensfun's user dir is `<it>/lensfun`).
    pub data_home: Loc,
    pub plan: LoadPlan,
    pub rule_source: String,
    pub notes: Vec<String>,
    /// Flatpak `files/` dir, for mapping `/app/...` paths.
    #[serde(skip)]
    pub app_prefix: Option<PathBuf>,
}

impl AppInstall {
    pub fn home_lensfun(&self) -> Loc {
        apps::join(&self.data_home, "lensfun")
    }

    /// Map a path as the app sees it to one the doctor can read.
    pub fn map_path(&self, ctx: &Ctx, shown: &str) -> PathBuf {
        if let (Some(prefix), Some(rest)) = (&self.app_prefix, shown.strip_prefix("/app/")) {
            return prefix.join(rest);
        }
        if let Some(rest) = shown.strip_prefix("~/") {
            return ctx.home.join(rest);
        }
        ctx.sys(shown)
    }
}

pub fn tilde(ctx: &Ctx, p: &Path) -> String {
    match p.strip_prefix(&ctx.home) {
        Ok(rel) => format!("~/{}", rel.display()),
        Err(_) => ctx.display(p),
    }
}

fn host_loc(ctx: &Ctx, p: &Path) -> Loc {
    Loc { shown: tilde(ctx, p), host: p.to_path_buf() }
}

fn read_options(ctx: &Ctx, spec: &AppSpec, user_cfg_home: &Path, global: Option<(String, KeyFile)>) -> (Vec<String>, Option<DbDirSetting>) {
    let mut files = vec![];
    let user = spec.options_dir.and_then(|d| {
        let p = user_cfg_home.join(d).join("options");
        KeyFile::load(&p).map(|k| (tilde(ctx, &p), k))
    });
    if let Some((n, _)) = &global {
        files.push(format!("{n} (global)"));
    }
    if let Some((n, _)) = &user {
        files.push(format!("{n} (user)"));
    }
    let setting = options::effective_db_directory(
        global.as_ref().map(|(n, k)| (n.as_str(), k)),
        user.as_ref().map(|(n, k)| (n.as_str(), k)),
    );
    (files, setting)
}

fn about_version(text: &str) -> Option<String> {
    text.lines().find_map(|l| l.strip_prefix("Version:")).map(|v| v.trim().to_string())
}

/// `Exec=env A=1 /path/x %f` -> `/path/x`. Handles simple double quotes.
pub fn exec_program(exec: &str) -> Option<String> {
    let mut toks = vec![];
    let mut cur = String::new();
    let mut q = false;
    for ch in exec.chars() {
        match ch {
            '"' => q = !q,
            ' ' if !q => {
                if !cur.is_empty() {
                    toks.push(std::mem::take(&mut cur))
                }
            }
            _ => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        toks.push(cur);
    }
    let mut it = toks.into_iter().peekable();
    if it.peek().map(String::as_str) == Some("env") {
        it.next();
        while it.peek().is_some_and(|t| t.contains('=') && !t.starts_with('/')) {
            it.next();
        }
    }
    it.next()
}

fn launchers(ctx: &Ctx) -> Vec<Launcher> {
    let dirs = [
        ctx.data_home.join("applications"),
        ctx.sys("/usr/share/applications"),
        ctx.sys("/usr/local/share/applications"),
        ctx.data_home.join("flatpak/exports/share/applications"),
        ctx.sys("/var/lib/flatpak/exports/share/applications"),
    ];
    let mut out = vec![];
    for d in dirs {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) != Some("desktop") {
                continue;
            }
            let Ok(t) = std::fs::read_to_string(&p) else { continue };
            let mut in_entry = false;
            let (mut name, mut exec) = (String::new(), String::new());
            for l in t.lines() {
                if l.starts_with('[') {
                    in_entry = l == "[Desktop Entry]";
                } else if in_entry {
                    if let Some(v) = l.strip_prefix("Name=") {
                        name = v.into()
                    } else if let Some(v) = l.strip_prefix("Exec=") {
                        exec = v.into()
                    }
                }
            }
            if !exec.is_empty() {
                out.push(Launcher { desktop_file: p, name, exec });
            }
        }
    }
    out
}

fn launcher_for<'a>(all: &'a [Launcher], ctx: &Ctx, target: &str) -> Vec<Launcher> {
    all.iter()
        .filter(|l| {
            let prog = exec_program(&l.exec).unwrap_or_default();
            prog == target
                || ctx.display(Path::new(&prog)) == target
                || Path::new(&prog).parent().map(|p| p.to_string_lossy() == target).unwrap_or(false)
                || (l.exec.contains("flatpak") && l.exec.split_whitespace().any(|t| t == target))
        })
        .cloned()
        .collect()
}

fn native(ctx: &Ctx, spec: &AppSpec, all_launchers: &[Launcher]) -> Option<AppInstall> {
    let bin = spec.binaries.iter().find_map(|b| ctx.which(b))?;
    let shown_bin = ctx.display(&bin);
    let version = ctx
        .run("rpm", &["-qf", "--qf", "%{VERSION}", &shown_bin])
        .filter(|o| o.ok())
        .map(|o| o.stdout.trim().to_string());
    let lens_obj = spec.native_lens_objects.iter().map(|p| ctx.sys(p)).find(|p| p.exists()).unwrap_or(bin.clone());
    let lib = libinfo::native(ctx, &lens_obj);
    let base = spec.native_data_dirs.iter().map(|d| ctx.sys(d)).find(|p| p.is_dir());
    let base_loc = base.as_ref().map(|b| Loc { shown: ctx.display(b), host: b.clone() });
    let global = base.as_ref().and_then(|b| {
        let p = b.join("options");
        KeyFile::load(&p).map(|k| (ctx.display(&p), k))
    });
    let (options_files, db_setting) = read_options(ctx, spec, &ctx.config_home, global);
    let mut notes = vec![];
    if lib.is_none() {
        notes.push(format!("could not find which liblensfun `{}` links (ldd)", ctx.display(&lens_obj)));
    }
    let plan = (spec.plan)(db_setting.as_ref(), base_loc.as_ref(), None);
    Some(AppInstall {
        app: spec.kind,
        app_name: spec.name.into(),
        flavour: Flavour::Native,
        location: shown_bin.clone(),
        version,
        launchers: launcher_for(all_launchers, ctx, &shown_bin),
        lib,
        base_dir: base_loc,
        bundled_db: None,
        options_files,
        db_setting,
        data_home: host_loc(ctx, &ctx.data_home),
        plan,
        rule_source: spec.rule_source.into(),
        notes,
        app_prefix: None,
    })
}

fn flatpaks(ctx: &Ctx, spec: &AppSpec, all_launchers: &[Launcher]) -> Vec<AppInstall> {
    let mut out = vec![];
    for id in spec.flatpak_ids {
        for inst in ["--user", "--system"] {
            let Some(o) = ctx.run("flatpak", &["info", inst, "--show-location", id]).filter(|o| o.ok()) else { continue };
            let loc = PathBuf::from(o.stdout.trim());
            let files = loc.join("files");
            let version = ctx
                .run("flatpak", &["info", inst, id])
                .and_then(|o| o.stdout.lines().find_map(|l| l.trim().strip_prefix("Version:").map(|v| v.trim().to_string())));
            let lib = std::fs::read_dir(files.join("lib")).ok().and_then(|rd| {
                rd.flatten()
                    .map(|e| e.path())
                    .find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("liblensfun.so")))
            });
            let lib = lib.map(|p| {
                let shown = format!("/app/lib/{}", p.file_name().unwrap().to_string_lossy());
                libinfo::inspect(ctx, &shown, &p, format!("bundled in Flatpak {id}"))
            });
            let base = spec.options_dir.map(|d| Loc { shown: format!("/app/share/{d}"), host: files.join("share").join(d) });
            let bundled = Some(Loc { shown: "/app/share/lensfun".into(), host: files.join("share/lensfun") })
                .filter(|l| l.host.exists());
            let global = base.as_ref().and_then(|b| KeyFile::load(&b.host.join("options")).map(|k| (format!("{}/options", b.shown), k)));
            let cfg = ctx.home.join(".var/app").join(id).join("config");
            let (options_files, db_setting) = read_options(ctx, spec, &cfg, global);
            let data_home = ctx.home.join(".var/app").join(id).join("data");
            let plan = (spec.plan)(db_setting.as_ref(), base.as_ref(), bundled.as_ref());
            let mut notes = vec![format!(
                "Flatpak ({}) - sandbox path mapping (/app -> {}) is modelled, not verified against a live install",
                inst.trim_start_matches("--"),
                tilde(ctx, &files)
            )];
            if lib.is_none() {
                notes.push("no liblensfun inside the app; it comes from the runtime (not inspected)".into());
            }
            out.push(AppInstall {
                app: spec.kind,
                app_name: spec.name.into(),
                flavour: Flavour::Flatpak,
                location: id.to_string(),
                version,
                launchers: launcher_for(all_launchers, ctx, id),
                lib,
                base_dir: base,
                bundled_db: bundled,
                options_files,
                db_setting,
                data_home: host_loc(ctx, &data_home),
                plan,
                rule_source: spec.rule_source.into(),
                notes,
                app_prefix: Some(files),
            });
        }
    }
    out
}

/// Candidate AppImages and extracted bundles: launcher targets plus files
/// in the usual folders whose name mentions a supported app.
fn bundle_candidates(ctx: &Ctx, all_launchers: &[Launcher]) -> Vec<PathBuf> {
    let relevant = |s: &str| {
        let s = s.to_lowercase();
        s.contains("rawtherapee") || s.contains("darktable") || s.split(|c: char| !c.is_ascii_alphanumeric()).any(|t| t == "art" || t.starts_with("art1") || t.starts_with("art2"))
    };
    let mut c: Vec<PathBuf> = all_launchers
        .iter()
        .filter(|l| relevant(&l.name) || relevant(&l.exec))
        .filter_map(|l| exec_program(&l.exec))
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .filter_map(|p| {
            let is_appimage = p.extension().is_some_and(|x| x.eq_ignore_ascii_case("appimage"));
            let bundle_dir = p.parent().filter(|d| d.join("AboutThisBuild.txt").exists() || d.join("AppRun").exists());
            if is_appimage {
                Some(p)
            } else {
                bundle_dir.map(Path::to_path_buf)
            }
        })
        .collect();
    for d in ["AppImages", "Applications", "Downloads", ".local/bin", "bin", "Apps"] {
        let Ok(rd) = std::fs::read_dir(ctx.home.join(d)) else { continue };
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_lowercase();
            let p = e.path();
            let named = n.starts_with("art") || n.contains("rawtherapee") || n.contains("darktable") || n.contains("_art") || n.contains("-art");
            if (named && n.ends_with(".appimage")) || (p.is_dir() && n == "squashfs-root") {
                c.push(p);
            }
        }
    }
    c.sort();
    c.dedup();
    c
}

fn bundle(ctx: &Ctx, path: &Path, all_launchers: &[Launcher], notes_out: &mut Vec<String>) -> Option<AppInstall> {
    // List entries, either from the squashfs or from the extracted dir.
    let (entries, img) = if path.is_dir() {
        let mut v = vec![];
        let mut stack = vec![path.to_path_buf()];
        while let Some(d) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&d) else { continue };
            for e in rd.flatten() {
                let p = e.path();
                if let Ok(rel) = p.strip_prefix(path) {
                    v.push(rel.to_string_lossy().into_owned());
                }
                if p.is_dir() && !p.is_symlink() && v.len() < 200_000 {
                    stack.push(p);
                }
            }
        }
        (v, None)
    } else {
        match AppImage::open(ctx, path) {
            Ok(i) => (i.entries.clone(), Some(i)),
            Err(e) => {
                notes_out.push(format!("{}: {e}", tilde(ctx, path)));
                return None;
            }
        }
    };
    let spec = apps::ALL.iter().find(|s| (s.bundle_marker)(&entries).is_some())?;

    let read_entry = |e: &str| -> Option<String> {
        match &img {
            Some(i) => i.cat(ctx, e),
            None => std::fs::read_to_string(path.join(e)).ok(),
        }
    };
    let version = read_entry("AboutThisBuild.txt").as_deref().and_then(about_version);
    let lib_entry = entries
        .iter()
        .filter(|e| e.rsplit('/').next().is_some_and(|n| n.starts_with("liblensfun.so")))
        .min_by_key(|e| e.len())
        .cloned();
    let db_entry = entries.iter().filter(|e| e.ends_with("share/lensfun")).min_by_key(|e| e.len()).cloned();
    let label = match &img {
        Some(_) => format!("<{}>", path.file_name().unwrap_or_default().to_string_lossy()),
        None => tilde(ctx, path),
    };
    let mut notes = vec![];

    // Host-readable root: the dir itself, or a cache extract of the bits we need.
    let host_root = match &img {
        None => Some(path.to_path_buf()),
        Some(i) => {
            let want: Vec<&str> = lib_entry.iter().chain(db_entry.iter()).map(String::as_str).chain(["options"]).filter(|e| i.has(e)).collect();
            match i.extract(ctx, &want) {
                Ok(d) => {
                    notes.push(format!("AppImage contents inspected via a read-only extract in {}", tilde(ctx, &d)));
                    Some(d)
                }
                Err(e) => {
                    notes.push(format!("could not extract library/DB from the AppImage: {e}"));
                    None
                }
            }
        }
    };
    let host = |e: &str| host_root.as_ref().map(|r| r.join(e)).unwrap_or_else(|| PathBuf::from("/nonexistent"));
    let base = Loc { shown: label.clone(), host: host_root.clone().unwrap_or_else(|| PathBuf::from("/nonexistent")) };
    let bundled = db_entry.as_ref().map(|e| Loc { shown: format!("{label}/{e}"), host: host(e) });
    let lib = lib_entry.as_ref().map(|e| {
        libinfo::inspect(ctx, &format!("{label}/{e}"), &host(e), format!("bundled in {}", if img.is_some() { "AppImage" } else { "extracted AppImage" }))
    });
    let global = read_entry("options").map(|t| (format!("{label}/options"), KeyFile::parse(&t)));
    let (options_files, db_setting) = read_options(ctx, spec, &ctx.config_home, global);
    let plan = (spec.plan)(db_setting.as_ref(), Some(&base), bundled.as_ref());

    // Filename vs. real version.
    if let (Some(v), Some(_)) = (&version, &img) {
        let fname = path.file_name().unwrap_or_default().to_string_lossy();
        if fname.chars().any(|c| c.is_ascii_digit()) && !fname.contains(v.as_str()) {
            notes.push(format!("file name says `{fname}` but the AppImage contains version {v}"));
        }
    }
    let target = path.to_string_lossy().into_owned();
    let ls = launcher_for(all_launchers, ctx, &target);
    for l in &ls {
        if let Some(v) = &version {
            let digits: String = l.name.chars().filter(|c| c.is_ascii_digit() || *c == '.').collect();
            if !digits.trim_matches('.').is_empty() && !l.name.contains(v.as_str()) {
                notes.push(format!("launcher `{}` is named \"{}\" but starts version {v}", tilde(ctx, &l.desktop_file), l.name));
            }
        }
    }
    Some(AppInstall {
        app: spec.kind,
        app_name: spec.name.into(),
        flavour: if img.is_some() { Flavour::AppImage } else { Flavour::Extracted },
        location: tilde(ctx, path),
        version,
        launchers: ls,
        lib,
        base_dir: Some(base),
        bundled_db: bundled,
        options_files,
        db_setting,
        data_home: host_loc(ctx, &ctx.data_home),
        plan,
        rule_source: spec.rule_source.into(),
        notes,
        app_prefix: None,
    })
}

pub struct Detection {
    pub installs: Vec<AppInstall>,
    /// Things worth knowing that aren't tied to one install.
    pub notes: Vec<String>,
}

pub fn detect(ctx: &Ctx) -> Detection {
    let all = launchers(ctx);
    let mut installs = vec![];
    let mut notes = vec![];
    for spec in apps::ALL {
        if let Some(i) = native(ctx, spec, &all) {
            installs.push(i);
        }
        installs.extend(flatpaks(ctx, spec, &all));
    }
    // The same bundle reached by two paths (a symlinked folder) is one install.
    let mut seen: Vec<PathBuf> = vec![];
    for c in bundle_candidates(ctx, &all) {
        let real = std::fs::canonicalize(&c).unwrap_or_else(|_| c.clone());
        if seen.contains(&real) {
            continue;
        }
        seen.push(real);
        if let Some(i) = bundle(ctx, &c, &all, &mut notes) {
            installs.push(i);
        }
    }
    // Leftover Flatpak data without the app.
    for spec in apps::ALL {
        for id in spec.flatpak_ids {
            let d = ctx.home.join(".var/app").join(id);
            if d.exists() && !installs.iter().any(|i| i.flavour == Flavour::Flatpak && i.location == *id) {
                notes.push(format!(
                    "{} Flatpak ({id}) is not installed, but its old settings remain in {} - ignored",
                    spec.name,
                    tilde(ctx, &d)
                ));
            }
        }
    }
    for spec in apps::ALL {
        if !installs.iter().any(|i| i.app == spec.kind) {
            notes.push(format!("{} was not found (native, Flatpak or AppImage)", spec.name));
        }
    }
    // An absolute DBDirectory is a path as the app sees it: map it to the host
    // (the sysroot in tests, the Flatpak's /app prefix).
    for i in installs.iter_mut() {
        if let LoadPlan::Dir(l) = &i.plan {
            if l.shown.starts_with('/') && l.host.as_os_str() == l.shown.as_str() {
                let host = i.map_path(ctx, &l.shown);
                i.plan = LoadPlan::Dir(Loc { shown: l.shown.clone(), host });
            }
        }
    }
    installs.sort_by(|a, b| a.app.cmp(&b.app));
    Detection { installs, notes }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exec_parsing() {
        assert_eq!(exec_program("env DESKTOPINTEGRATION=1 /home/u/AppImages/art.appimage").as_deref(), Some("/home/u/AppImages/art.appimage"));
        assert_eq!(exec_program("/home/u/AppImages/squashfs-root/ART %f").as_deref(), Some("/home/u/AppImages/squashfs-root/ART"));
        assert_eq!(exec_program("\"/opt/My App/x\" %U").as_deref(), Some("/opt/My App/x"));
        assert_eq!(exec_program("/usr/bin/flatpak run --branch=stable us.pixls.art.ART").as_deref(), Some("/usr/bin/flatpak"));
    }

    #[test]
    fn about_this_build() {
        assert_eq!(about_version("Version: 1.26.12\nBranch: 1.26.12\n").as_deref(), Some("1.26.12"));
    }
}
