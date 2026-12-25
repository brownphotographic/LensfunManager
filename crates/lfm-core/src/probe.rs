//! Empirical check: load the *same* liblensfun an app uses, feed it the same
//! paths the app does, and ask it the same questions (camera from EXIF Make/
//! Model, lens from the EXIF lens string, using the app's own search
//! strategy). Runs in a child process (`<exe> __probe`) so a foreign library
//! can't take the app down, and so Lensfun's g_warning parse errors (stderr)
//! can be captured.
//!
//! Struct fields are read using the Lensfun 0.3.x layout (`lensfun.h.in`
//! 0.3.4: lfCamera {Maker, Model, Variant, Mount, CropFactor, Score},
//! lfLens {Maker, Model, MinFocal, MaxFocal, MinAperture, MaxAperture,
//! Mounts, ...}); field reads are skipped for other builds.

use serde::{Deserialize, Serialize};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", content = "dir")]
pub enum ProbePlan {
    Default,
    Dir(PathBuf),
    DefaultElseDir(PathBuf),
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum LensStrategy {
    /// ART `rtlensfun.cc:427` / RT auto-match: full string, then split
    /// "maker model" at each space.
    SplitMaker,
    /// darktable `lens.cc:3487`: full (sanitised) string only.
    Plain,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeSpec {
    pub lib: PathBuf,
    pub plan: ProbePlan,
    /// XDG_DATA_HOME for the child, i.e. where Lensfun's user dir lives.
    pub data_home: Option<PathBuf>,
    /// Files to load individually into a fresh database (per-file verdict).
    pub file_checks: Vec<PathBuf>,
    pub camera: Option<(String, String)>,
    pub lens: Option<(String, LensStrategy)>,
    /// Extra files loaded into the same database after the app's own DB
    /// (what-if experiments).
    #[serde(default)]
    pub extra_files: Vec<PathBuf>,
    /// List loaded lenses whose model contains any of these (case-insensitive).
    pub list_filter: Vec<String>,
    /// Read struct fields (0.3.x layout verified).
    pub layout_03: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct FileCheck {
    pub path: PathBuf,
    /// lfError: 0 ok, 1 wrong format, 2 no database, negative errno.
    pub code: i32,
    pub lenses: usize,
    pub messages: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct CamHit {
    pub maker: String,
    pub model: String,
    pub mount: String,
    pub cropfactor: f32,
    pub score: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct LensHit {
    pub maker: String,
    pub model: String,
    pub mounts: Vec<String>,
    pub score: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProbeResult {
    pub ok: bool,
    pub error: Option<String>,
    pub load_code: i32,
    pub fallback_used: bool,
    pub lens_count: usize,
    pub camera_count: usize,
    pub file_checks: Vec<FileCheck>,
    pub camera: Option<CamHit>,
    /// Queries tried, in the app's order, e.g. `(maker=None, "Summilux-M ...")`.
    pub lens_attempts: Vec<String>,
    /// What the app would auto-select is `lens_hits[0]`.
    pub lens_hits: Vec<LensHit>,
    pub listed: Vec<LensHit>,
    /// Lensfun's own warnings (stderr), e.g. parse errors.
    pub warnings: Vec<String>,
}

type DbNew = unsafe extern "C" fn() -> *mut c_void;
type DbDestroy = unsafe extern "C" fn(*mut c_void);
type DbLoad = unsafe extern "C" fn(*mut c_void) -> c_int;
type DbLoadFile = unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int;
type DbLoadDir = unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int;
type DbGet = unsafe extern "C" fn(*const c_void) -> *const *const c_void;
type FindCams = unsafe extern "C" fn(*const c_void, *const c_char, *const c_char, c_int) -> *mut *const c_void;
type FindLenses =
    unsafe extern "C" fn(*const c_void, *const c_void, *const c_char, *const c_char, c_int) -> *mut *const c_void;
type Free = unsafe extern "C" fn(*mut c_void);

#[repr(C)]
struct Cam03 {
    maker: *const c_char,
    model: *const c_char,
    variant: *const c_char,
    mount: *const c_char,
    crop: f32,
    score: c_int,
}

#[repr(C)]
struct Lens03Head {
    maker: *const c_char,
    model: *const c_char,
    min_focal: f32,
    max_focal: f32,
    min_ap: f32,
    max_ap: f32,
    mounts: *const *const c_char,
    cx: f32,
    cy: f32,
    crop: f32,
    aspect: f32,
    ltype: c_int,
    dist: *const c_void,
    tca: *const c_void,
    vig: *const c_void,
    ccrop: *const c_void,
    fov: *const c_void,
    realfocal: *const c_void,
    score: c_int,
}

unsafe fn cstr(p: *const c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}

unsafe fn count(list: *const *const c_void) -> usize {
    let mut n = 0;
    if !list.is_null() {
        while !(*list.add(n)).is_null() {
            n += 1;
        }
    }
    n
}

unsafe fn lens_hit(p: *const c_void, layout: bool) -> LensHit {
    if !layout {
        return LensHit::default();
    }
    let l = &*(p as *const Lens03Head);
    let mut mounts = vec![];
    if !l.mounts.is_null() {
        let mut i = 0;
        while !(*l.mounts.add(i)).is_null() {
            mounts.push(cstr(*l.mounts.add(i)));
            i += 1;
        }
    }
    LensHit { maker: cstr(l.maker), model: cstr(l.model), mounts, score: l.score }
}

/// In-process probe. Only call from the `__probe` child.
pub fn probe_in_process(spec: &ProbeSpec) -> ProbeResult {
    match unsafe { probe_inner(spec) } {
        Ok(r) => r,
        Err(e) => ProbeResult { error: Some(e), ..Default::default() },
    }
}

unsafe fn probe_inner(spec: &ProbeSpec) -> Result<ProbeResult, String> {
    let lib = libloading::Library::new(&spec.lib).map_err(|e| format!("cannot load {}: {e}", spec.lib.display()))?;
    macro_rules! sym {
        ($t:ty, $n:literal) => {
            *lib.get::<$t>($n).map_err(|e| format!("symbol {}: {e}", String::from_utf8_lossy($n)))?
        };
    }
    let db_new: DbNew = sym!(DbNew, b"lf_db_new");
    let db_destroy: DbDestroy = sym!(DbDestroy, b"lf_db_destroy");
    let db_load: DbLoad = sym!(DbLoad, b"lf_db_load");
    let db_load_file: DbLoadFile = sym!(DbLoadFile, b"lf_db_load_file");
    let db_load_dir: DbLoadDir = sym!(DbLoadDir, b"lf_db_load_directory");
    let get_lenses: DbGet = sym!(DbGet, b"lf_db_get_lenses");
    let get_cams: DbGet = sym!(DbGet, b"lf_db_get_cameras");
    let find_cams: FindCams = sym!(FindCams, b"lf_db_find_cameras_ext");
    let find_lenses: FindLenses = lib
        .get::<FindLenses>(b"lf_db_find_lenses_hd")
        .map(|s| *s)
        .or_else(|_| lib.get::<FindLenses>(b"lf_db_find_lenses").map(|s| *s))
        .map_err(|e| format!("symbol lf_db_find_lenses: {e}"))?;
    let lf_free: Free = sym!(Free, b"lf_free");
    let c = |s: &Path| CString::new(s.to_string_lossy().as_bytes()).unwrap_or_default();

    let mut r = ProbeResult { ok: true, ..Default::default() };

    for f in &spec.file_checks {
        let db = db_new();
        let code = db_load_file(db, c(f).as_ptr());
        let n = count(get_lenses(db));
        r.file_checks.push(FileCheck { path: f.clone(), code, lenses: n, messages: vec![] });
        // Separator so the parent can attribute stderr lines to this file.
        eprintln!("@@lfm-file-done {}", f.display());
        db_destroy(db);
    }

    let mut db = db_new();
    match &spec.plan {
        ProbePlan::Default => r.load_code = db_load(db),
        ProbePlan::Dir(d) => r.load_code = if db_load_dir(db, c(d).as_ptr()) != 0 { 0 } else { 2 },
        ProbePlan::DefaultElseDir(d) => {
            r.load_code = db_load(db);
            if r.load_code != 0 {
                // ART creates a fresh lfDatabase for the fallback (init.cc:100).
                db_destroy(db);
                db = db_new();
                r.fallback_used = true;
                r.load_code = if db_load_dir(db, c(d).as_ptr()) != 0 { 0 } else { 2 };
            }
        }
    }
    for f in &spec.extra_files {
        let code = db_load_file(db, c(f).as_ptr());
        if code != 0 {
            r.warnings.push(format!("extra file {} failed to load (code {code})", f.display()));
        }
    }
    finish(spec, r, db, get_lenses, get_cams, find_cams, find_lenses, lf_free, db_destroy)
}

#[allow(clippy::too_many_arguments)]
unsafe fn finish(
    spec: &ProbeSpec,
    mut r: ProbeResult,
    db: *mut c_void,
    get_lenses: DbGet,
    get_cams: DbGet,
    find_cams: FindCams,
    find_lenses: FindLenses,
    lf_free: Free,
    db_destroy: DbDestroy,
) -> Result<ProbeResult, String> {
    let layout = spec.layout_03;
    let lenses = get_lenses(db);
    r.lens_count = count(lenses);
    r.camera_count = count(get_cams(db));

    if layout && !spec.list_filter.is_empty() {
        let filt: Vec<String> = spec.list_filter.iter().map(|f| f.to_lowercase()).collect();
        for i in 0..r.lens_count {
            let h = lens_hit(*lenses.add(i), true);
            if filt.iter().any(|f| h.model.to_lowercase().contains(f)) {
                r.listed.push(h);
            }
        }
    }

    let mut cam_ptr: *const c_void = std::ptr::null();
    if let Some((mk, md)) = &spec.camera {
        let (mk, md) = (CString::new(mk.as_str()).unwrap_or_default(), CString::new(md.as_str()).unwrap_or_default());
        let found = find_cams(db, mk.as_ptr(), md.as_ptr(), 0);
        if !found.is_null() && !(*found).is_null() {
            cam_ptr = *found;
            if layout {
                let cm = &*(cam_ptr as *const Cam03);
                r.camera = Some(CamHit {
                    maker: cstr(cm.maker),
                    model: cstr(cm.model),
                    mount: cstr(cm.mount),
                    cropfactor: cm.crop,
                    score: cm.score,
                });
            } else {
                r.camera = Some(CamHit::default());
            }
            lf_free(found as *mut c_void);
        }
    }

    if let Some((name, strategy)) = &spec.lens {
        let try_find = |maker: Option<&str>, model: &str, r: &mut ProbeResult| -> bool {
            r.lens_attempts.push(match maker {
                Some(m) => format!("maker=\"{m}\" model=\"{model}\""),
                None => format!("maker=(none) model=\"{model}\""),
            });
            let mk = maker.map(|m| CString::new(m).unwrap_or_default());
            let md = CString::new(model).unwrap_or_default();
            let found = find_lenses(db, cam_ptr, mk.as_ref().map_or(std::ptr::null(), |m| m.as_ptr()), md.as_ptr(), 0);
            if found.is_null() {
                return false;
            }
            let n = count(found as *const *const c_void);
            for i in 0..n {
                r.lens_hits.push(lens_hit(*found.add(i), layout));
            }
            lf_free(found as *mut c_void);
            n > 0
        };
        let mut hit = try_find(None, name, &mut r);
        if !hit && *strategy == LensStrategy::SplitMaker {
            // Literal port of ART rtlensfun.cc:433-449.
            let mut pos = 0;
            while !hit && pos < name.len() {
                if name[pos..].find("f/").map(|i| i + pos) == Some(0) {
                    break;
                }
                let Some(i) = name[pos..].find(' ').map(|i| i + pos) else { break };
                hit = try_find(Some(&name[..i]), &name[i + 1..], &mut r);
                pos = i + 1;
            }
        }
    }
    db_destroy(db);
    Ok(r)
}

/// Entry point for the hidden `__probe` subcommand: spec JSON on stdin,
/// result JSON on stdout.
pub fn child_main() -> i32 {
    let mut input = String::new();
    if std::io::Read::read_to_string(&mut std::io::stdin(), &mut input).is_err() {
        return 2;
    }
    let spec: ProbeSpec = match serde_json::from_str(&input) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("bad probe spec: {e}");
            return 2;
        }
    };
    let r = probe_in_process(&spec);
    println!("{}", serde_json::to_string(&r).unwrap_or_default());
    0
}

/// Run the probe the way this context needs: in a child process, on the
/// host when sandboxed (the apps' Lensfun libraries are host libraries).
pub fn run_ctx(ctx: &crate::ctx::Ctx, spec: &ProbeSpec) -> ProbeResult {
    let Some(exe) = ctx.probe_exe.as_ref() else {
        return ProbeResult { error: Some("no probe executable".into()), ..Default::default() };
    };
    if !ctx.sandboxed {
        return run(exe, spec);
    }
    let h = |p: &Path| PathBuf::from(crate::ctx::to_host_arg(&p.to_string_lossy()));
    let plan = match &spec.plan {
        ProbePlan::Default => ProbePlan::Default,
        ProbePlan::Dir(d) => ProbePlan::Dir(h(d)),
        ProbePlan::DefaultElseDir(d) => ProbePlan::DefaultElseDir(h(d)),
    };
    let host_spec = ProbeSpec {
        lib: h(&spec.lib),
        plan,
        data_home: spec.data_home.as_deref().map(h),
        file_checks: spec.file_checks.iter().map(|p| h(p)).collect(),
        extra_files: spec.extra_files.iter().map(|p| h(p)).collect(),
        ..spec.clone()
    };
    let mut cmd = Command::new("flatpak-spawn");
    cmd.arg("--host").arg("--env=LC_ALL=C");
    if let Some(dh) = &host_spec.data_home {
        cmd.arg(format!("--env=XDG_DATA_HOME={}", dh.display()));
    }
    cmd.arg(exe).arg("__probe");
    let mut r = run_cmd(cmd, &host_spec);
    // Report the files under the names the rest of the doctor uses.
    for (fc, orig) in r.file_checks.iter_mut().zip(&spec.file_checks) {
        fc.path = orig.clone();
    }
    r
}

/// Run the probe in a child process and attach Lensfun's stderr warnings.
pub fn run(exe: &Path, spec: &ProbeSpec) -> ProbeResult {
    let mut cmd = Command::new(exe);
    cmd.arg("__probe");
    cmd.env("LC_ALL", "C");
    if let Some(dh) = &spec.data_home {
        cmd.env("XDG_DATA_HOME", dh);
    }
    run_cmd(cmd, spec)
}

fn run_cmd(mut cmd: Command, spec: &ProbeSpec) -> ProbeResult {
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let fail = |e: String| ProbeResult { error: Some(e), ..Default::default() };
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return fail(format!("cannot start probe: {e}")),
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(serde_json::to_string(spec).unwrap_or_default().as_bytes());
    }
    let out = match child.wait_with_output() {
        Ok(o) => o,
        Err(e) => return fail(format!("probe failed: {e}")),
    };
    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut r: ProbeResult = match stdout.lines().last().and_then(|l| serde_json::from_str(l).ok()) {
        Some(r) => r,
        None => {
            return fail(format!(
                "probe crashed (status {:?}): {}",
                out.status.code(),
                String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("")
            ))
        }
    };
    // Attribute warnings: lines before "@@lfm-file-done X" belong to X.
    let mut pending: Vec<String> = vec![];
    let mut fi = 0;
    for line in String::from_utf8_lossy(&out.stderr).lines() {
        if line.starts_with("@@lfm-file-done ") {
            if let Some(fc) = r.file_checks.get_mut(fi) {
                fc.messages = std::mem::take(&mut pending);
            }
            fi += 1;
        } else if !line.trim().is_empty() {
            pending.push(clean_glib(line));
        }
    }
    pending.extend(std::mem::take(&mut r.warnings));
    r.warnings = pending;
    r
}

/// `** (process:123): WARNING **: 12:00:00.000: [Lensfun] msg` -> `[Lensfun] msg`
pub fn clean_glib(line: &str) -> String {
    let l = line.trim();
    match l.find("[Lensfun]") {
        Some(i) => l[i..].to_string(),
        None => l.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_glib_prefix() {
        assert_eq!(
            clean_glib("** (process:39509): WARNING **: 12:14:47.800: [Lensfun] /x.xml:2:1: Database version is 2, but newest supported is only 1!"),
            "[Lensfun] /x.xml:2:1: Database version is 2, but newest supported is only 1!"
        );
    }
}
