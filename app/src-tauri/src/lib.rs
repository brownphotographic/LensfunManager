//! Tauri shell: every command is a thin wrapper over `lfm_core`.

use lfm_core::{contribute, convert::SourceChoice, ctx::Ctx, doctor, fit::Corrections, install, library::{self, Candidate, Library}};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DoctorArgs {
    xml: Option<String>,
    image: Option<String>,
    camera_maker: Option<String>,
    camera_model: Option<String>,
    lens: Option<String>,
    scan_folder: Option<String>,
    probe: bool,
}

fn opt_path(s: Option<String>) -> Option<PathBuf> {
    s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).map(|s| match s.strip_prefix("~/") {
        Some(rest) => std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join(rest),
        None => PathBuf::from(s),
    })
}

fn opt_str(s: Option<String>) -> Option<String> {
    s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// The report plus its plain-text rendering, produced together so an export
/// is exactly what is on screen (and identical to the CLI's output).
#[derive(Serialize)]
struct DoctorOutput {
    report: doctor::Report,
    text: String,
}

#[tauri::command]
async fn run_doctor(args: DoctorArgs) -> Result<DoctorOutput, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut ctx = Ctx::from_env();
        ctx.allow_probe = args.probe;
        let camera = match (opt_str(args.camera_maker), opt_str(args.camera_model)) {
            (None, None) => None,
            (a, b) => Some((a.unwrap_or_default(), b.unwrap_or_default())),
        };
        let input = doctor::DoctorInput {
            xml: opt_path(args.xml),
            image: opt_path(args.image),
            camera,
            lens: opt_str(args.lens),
            scan_folder: opt_path(args.scan_folder),
            validate: None,
        };
        let report = doctor::run(&ctx, &input);
        let text = lfm_core::render::text(&report);
        DoctorOutput { report, text }
    })
    .await
    .map_err(|e| e.to_string())
}

/// Write an export to the path the user chose in the save dialog.
#[tauri::command]
fn save_export(path: String, contents: String) -> Result<(), String> {
    std::fs::write(&path, contents).map_err(|e| format!("could not write {path}: {e}"))
}

// ---------- library ----------

#[derive(Serialize)]
struct LibState {
    /// A folder has been chosen (first run done).
    configured: bool,
    dir: String,
    default_dir: String,
    exists: bool,
    profiles: Vec<library::Profile>,
    build_v1: String,
    build_v1_exists: bool,
    error: Option<String>,
    /// The chosen folder holds LCP files: almost certainly picked by mistake.
    warning: Option<String>,
}

fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> impl std::future::Future<Output = Result<T, String>> {
    async move { tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())? }
}

/// Rebuild the library's working copy. The apps only see changes after
/// Install (step 2).
fn rebuild(_ctx: &Ctx, lib: &mut Library) -> Result<(), String> {
    lib.build()?;
    Ok(())
}

fn state(ctx: &Ctx) -> LibState {
    let (dir, configured) = library::configured_dir(ctx);
    let opened = Library::open(&dir);
    let (exists, profiles, error) = match &opened {
        Ok(l) => (l.exists, l.manifest.profiles.clone(), None),
        Err(e) => (false, vec![], Some(e.clone())),
    };
    let v1 = opened.as_ref().map(|l| l.build_path(1)).unwrap_or_default();
    LibState {
        configured,
        dir: dir.display().to_string(),
        default_dir: library::default_dir(ctx).display().to_string(),
        exists,
        profiles,
        build_v1_exists: v1.exists(),
        build_v1: v1.display().to_string(),
        warning: (!exists && library::contains_lcps(&dir)).then(|| {
            "This folder contains your LCP files, so it is a folder you import from. Lensfun Manager needs a separate folder for its own converted copies.".to_string()
        }),
        error,
    }
}

/// The library; with no folder chosen yet, the default one (remembered on
/// the first change).
fn open_lib(ctx: &Ctx) -> Result<Library, String> {
    Library::open(&library::configured_dir(ctx).0)
}

fn remember_default(ctx: &Ctx) -> Result<(), String> {
    if !library::configured_dir(ctx).1 {
        library::save_config(ctx, &library::Config { library_dir: Some(library::default_dir(ctx)) })?;
    }
    Ok(())
}

/// Adobe's LCP profiles already installed under Wine/Bottles/Lutris.
#[tauri::command]
async fn lib_adobe(photo: Option<String>) -> Result<lfm_core::adobe::Found, String> {
    blocking(move || {
        let ctx = Ctx::from_env();
        let makers: Vec<String> = open_lib(&ctx).map(|l| l.manifest.profiles.iter().map(|p| p.maker.clone()).collect()).unwrap_or_default();
        Ok(lfm_core::adobe::find(&ctx, opt_path(photo).as_deref(), &makers))
    })
    .await
}

#[tauri::command]
async fn lib_state() -> Result<LibState, String> {
    blocking(|| Ok(state(&Ctx::from_env()))).await
}

/// First run / change folder: only remembers the choice; the folder's
/// files are created by the first import.
#[tauri::command]
async fn lib_choose(dir: String) -> Result<LibState, String> {
    blocking(move || {
        let ctx = Ctx::from_env();
        let d = opt_path(Some(dir)).ok_or("no folder given")?;
        Library::check_new(&d)?;
        library::save_config(&ctx, &library::Config { library_dir: Some(d) })?;
        Ok(state(&ctx))
    })
    .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PreviewArgs {
    paths: Vec<String>,
    source: String,
    corrections: Corrections,
    size: Option<(u32, u32)>,
}

#[derive(Serialize)]
struct PreviewOut {
    candidates: Vec<Candidate>,
    errors: Vec<String>,
}

#[tauri::command]
async fn lib_preview(args: PreviewArgs) -> Result<PreviewOut, String> {
    blocking(move || {
        let ctx = Ctx::from_env();
        let lib = open_lib(&ctx)?;
        let paths: Vec<PathBuf> = args.paths.into_iter().filter_map(|p| opt_path(Some(p))).collect();
        let is_xml = |p: &PathBuf| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("xml"));
        let xml = paths.iter().find(|p| is_xml(p)).cloned();
        let lcp: Vec<PathBuf> = paths.iter().filter(|p| !is_xml(p)).cloned().collect();
        let source = match args.source.as_str() {
            "xml" => SourceChoice::Xml,
            "both" => SourceChoice::Both,
            _ => SourceChoice::Lcp,
        };
        let (candidates, errors) = library::preview(&lib, &library::import_input(lcp, xml, source, args.corrections, args.size));
        Ok(PreviewOut { candidates, errors })
    })
    .await
}

#[tauri::command]
async fn lib_add(candidates: Vec<Candidate>) -> Result<LibState, String> {
    blocking(move || {
        let ctx = Ctx::from_env();
        let mut lib = open_lib(&ctx)?;
        lib.add(&candidates)?;
        remember_default(&ctx)?;
        rebuild(&ctx, &mut lib)?;
        Ok(state(&ctx))
    })
    .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateArgs {
    id: String,
    maker: Option<String>,
    model: Option<String>,
    other_names: Option<Vec<String>>,
    mount: Option<String>,
    corrections: Option<Corrections>,
}

#[tauri::command]
async fn lib_update(args: UpdateArgs) -> Result<LibState, String> {
    blocking(move || {
        let ctx = Ctx::from_env();
        let mut lib = open_lib(&ctx)?;
        lib.update(&args.id, args.maker, args.model, args.other_names, args.mount, args.corrections)?;
        rebuild(&ctx, &mut lib)?;
        Ok(state(&ctx))
    })
    .await
}

#[tauri::command]
async fn lib_remove(id: String) -> Result<LibState, String> {
    blocking(move || {
        let ctx = Ctx::from_env();
        let mut lib = open_lib(&ctx)?;
        lib.remove(&id)?;
        rebuild(&ctx, &mut lib)?;
        Ok(state(&ctx))
    })
    .await
}

/// What the step bar shows. Cheap: no app detection.
#[derive(Serialize)]
struct AppStatus {
    configured: bool,
    profiles: usize,
    installed: bool,
    /// Profiles waiting for Install (new, changed or removed).
    pending: usize,
}

#[tauri::command]
async fn app_status() -> Result<AppStatus, String> {
    blocking(|| {
        let ctx = Ctx::from_env();
        let (dir, configured) = library::configured_dir(&ctx);
        let lib = Library::open(&dir).ok();
        let profiles = lib.as_ref().map(|l| l.manifest.profiles.len()).unwrap_or(0);
        let pending = lib.as_ref().map(|l| install::pending(&ctx, l)).unwrap_or(0);
        Ok(AppStatus { configured, profiles, installed: install::load_state(&ctx).is_some_and(|s| !s.items.is_empty()), pending })
    })
    .await
}

/// What the Flatpak sandbox lets the app reach (empty outside Flatpak).
#[tauri::command]
async fn access_check() -> Result<lfm_core::access::Access, String> {
    blocking(|| Ok(lfm_core::access::check(&Ctx::from_env()))).await
}

#[derive(Serialize)]
struct InstallOut {
    install: install::Plan,
    uninstall: install::Plan,
}

#[tauri::command]
async fn install_plan() -> Result<InstallOut, String> {
    blocking(|| {
        let ctx = Ctx::from_env();
        let mut lib = open_lib(&ctx)?;
        // Every library change already rebuilds; only build if it's missing.
        // Also when it predates the recorded accuracy.
        if lib.exists && (!lib.dir.join(library::BUILT_LENSES).exists() || lib.built_lenses().iter().any(|b| b.worst_px.is_none())) {
            lib.build()?;
        }
        Ok(InstallOut { install: install::plan_install(&ctx, &lib, &install::Choices::new())?, uninstall: install::plan_uninstall(&ctx) })
    })
    .await
}

/// Applies only the plan the user reviewed (matched by fingerprint).
#[tauri::command]
async fn install_apply(uninstall: bool, fingerprint: String, choices: Option<install::Choices>) -> Result<install::ApplyResult, String> {
    blocking(move || {
        let ctx = Ctx::from_env();
        let lib = open_lib(&ctx)?;
        install::apply(&ctx, &lib, uninstall, &fingerprint, &choices.unwrap_or_default())
    })
    .await
}

#[derive(Serialize)]
struct VerifyOut {
    photo: PathBuf,
    apps: Vec<install::Verified>,
}

#[tauri::command]
async fn install_verify(photo: Option<String>) -> Result<VerifyOut, String> {
    blocking(move || {
        let ctx = Ctx::from_env();
        let lib = open_lib(&ctx)?;
        let (photo, apps) = install::verify(&ctx, &lib, opt_path(photo).as_deref())?;
        Ok(VerifyOut { photo, apps })
    })
    .await
}

#[tauri::command]
async fn lib_learn(photo: String) -> Result<library::LearnResult, String> {
    blocking(move || {
        let ctx = Ctx::from_env();
        open_lib(&ctx)?.learn(&ctx, &opt_path(Some(photo)).ok_or("no photo")?)
    })
    .await
}

#[tauri::command]
async fn lib_apply_learn(id: String, photo: String) -> Result<LibState, String> {
    blocking(move || {
        let ctx = Ctx::from_env();
        let mut lib = open_lib(&ctx)?;
        let l = lib.learn(&ctx, &opt_path(Some(photo)).ok_or("no photo")?)?;
        lib.apply_learned(&id, &l)?;
        rebuild(&ctx, &mut lib)?;
        Ok(state(&ctx))
    })
    .await
}

#[tauri::command]
async fn lib_validate(photo: Option<String>) -> Result<library::ValidateResult, String> {
    blocking(move || {
        let ctx = Ctx::from_env();
        let mut lib = open_lib(&ctx)?;
        lib.validate(&ctx, opt_path(photo).as_deref())
    })
    .await
}

// ---------- contribute ----------

/// RAW photos (folders are searched) with the EXIF Lensfun needs.
#[tauri::command]
async fn contribute_photos(paths: Vec<String>) -> Result<Vec<contribute::Photo>, String> {
    blocking(move || contribute::read_photos(&Ctx::from_env(), &paths.into_iter().filter_map(|p| opt_path(Some(p))).collect::<Vec<_>>())).await
}

#[derive(Serialize)]
struct LensInfo {
    /// As written in the lens name.
    focal: Option<(f64, f64)>,
    widest: Option<f64>,
    coverage: contribute::Coverage,
}

#[tauri::command]
async fn contribute_lens(model: String) -> Result<LensInfo, String> {
    blocking(move || {
        let (focal, widest) = contribute::parse_name(&model);
        Ok(LensInfo { focal, widest, coverage: contribute::coverage(&Ctx::from_env(), &model) })
    })
    .await
}

#[tauri::command]
async fn contribute_check(request: contribute::Request) -> Result<contribute::Check, String> {
    blocking(move || Ok(contribute::check(&request))).await
}

/// Writes the package where the user chose in the save dialog.
#[tauri::command]
async fn contribute_package(request: contribute::Request, dest: String) -> Result<contribute::Packaged, String> {
    blocking(move || contribute::package(&request, &opt_path(Some(dest)).ok_or("no file name given")?)).await
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .invoke_handler(tauri::generate_handler![run_doctor, save_export, lib_adobe, lib_state, lib_choose, lib_preview, lib_add, lib_update, lib_remove, lib_learn, lib_apply_learn, lib_validate, install_plan, install_apply, install_verify, app_status, access_check, contribute_photos, contribute_lens, contribute_check, contribute_package])
        .run(tauri::generate_context!())
        .expect("error while running Lensfun Manager");
}

fn to_json<T: Serialize>(r: Result<T, String>) -> Result<serde_json::Value, String> {
    r.and_then(|v| serde_json::to_value(v).map_err(|e| e.to_string()))
}

fn arg<T: serde::de::DeserializeOwned>(a: &serde_json::Value, k: &str) -> Result<T, String> {
    serde_json::from_value(a.get(k).cloned().unwrap_or(serde_json::Value::Null)).map_err(|e| format!("argument {k}: {e}"))
}

/// Dev tool (`devbridge`): run a command by name with the webview's JSON
/// arguments, so the real frontend can be driven from a headless browser.
#[doc(hidden)]
pub async fn dispatch(cmd: &str, a: serde_json::Value) -> Result<serde_json::Value, String> {
    match cmd {
        "run_doctor" => to_json(run_doctor(arg(&a, "args")?).await),
        "save_export" => to_json(save_export(arg(&a, "path")?, arg(&a, "contents")?)),
        "lib_state" => to_json(lib_state().await),
        "access_check" => to_json(access_check().await),
        "lib_adobe" => to_json(lib_adobe(arg(&a, "photo")?).await),
        "lib_choose" => to_json(lib_choose(arg(&a, "dir")?).await),
        "lib_preview" => to_json(lib_preview(arg(&a, "args")?).await),
        "lib_add" => to_json(lib_add(arg(&a, "candidates")?).await),
        "lib_update" => to_json(lib_update(arg(&a, "args")?).await),
        "lib_remove" => to_json(lib_remove(arg(&a, "id")?).await),
        "lib_learn" => to_json(lib_learn(arg(&a, "photo")?).await),
        "lib_apply_learn" => to_json(lib_apply_learn(arg(&a, "id")?, arg(&a, "photo")?).await),
        "lib_validate" => to_json(lib_validate(arg(&a, "photo")?).await),
        "app_status" => to_json(app_status().await),
        "install_plan" => to_json(install_plan().await),
        "install_apply" => to_json(install_apply(arg(&a, "uninstall")?, arg(&a, "fingerprint")?, arg(&a, "choices")?).await),
        "install_verify" => to_json(install_verify(arg(&a, "photo")?).await),
        "contribute_photos" => to_json(contribute_photos(arg(&a, "paths")?).await),
        "contribute_lens" => to_json(contribute_lens(arg(&a, "model")?).await),
        "contribute_check" => to_json(contribute_check(arg(&a, "request")?).await),
        "contribute_package" => to_json(contribute_package(arg(&a, "request")?, arg(&a, "dest")?).await),
        _ => Err(format!("unknown command {cmd}")),
    }
}
