//! Install the library's build where each app's Lensfun reads it.
//!
//! Everything here is plan-then-apply. [`plan_install`] and
//! [`plan_uninstall`] change nothing; [`apply`] re-plans, refuses if the plan
//! differs from the one the user reviewed (by fingerprint), and records every
//! item it creates in `$XDG_DATA_HOME/lensfun-manager/install.json` so that
//! uninstall removes exactly those and nothing else.
//!
//! What gets installed, per the verified lookup rules (README):
//! - Apps whose Lensfun runs the default lookup (RawTherapee, darktable, ART
//!   with an empty DBDirectory) read the user dir last (`database.cpp:124`):
//!   a symlink `lensfun-manager.xml` there (a copy for Flatpak) is enough.
//! - ART with a DBDirectory pointing into its own bundle only reads that one
//!   flat folder. We build a merged folder (stock DB + our build) under
//!   `$XDG_DATA_HOME/lensfun-manager/art-db` and set `[Lensfun] DBDirectory`
//!   in ART's user options file to its absolute path (ART resets a relative
//!   one on version change, `options.cc:2859`). The original file is backed
//!   up first. ART rewrites the whole file on exit (`rtwindow.cc:1149`), so
//!   this refuses while ART runs. In the merged folder, stock lenses that one
//!   of ours replaces are left out: `LoadDirectory` order is undefined.
//! - Nothing outside the home folder is touched.

use crate::apps::AppKind;
use crate::ctx::Ctx;
use crate::dbscan;
use crate::detect::Flavour;
use crate::doctor::{self, lf_name_eq, DoctorInput};
use crate::library::{self, hash_hex, now, write_atomic, BuiltLens, Library};
use crate::lookup::LoadPlan;
use crate::options::KeyFile;
use crate::xmldom;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const STATE: &str = "install.json";
pub const LINK_NAME: &str = "lensfun-manager.xml";
pub const ART_DB: &str = "art-db";
/// Marker inside a merged folder: proves it is ours and lists its files.
pub const MARKER: &str = ".lensfun-manager.json";

fn app_data(ctx: &Ctx) -> PathBuf {
    ctx.data_home.join("lensfun-manager")
}

// ---------- state ----------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Item {
    /// A symlink we created.
    Link { path: PathBuf, target: PathBuf },
    /// A copy we wrote (Flatpak targets); removed only if unchanged.
    Copy { path: PathBuf, source: PathBuf, hash: String },
    /// A merged DB folder we own.
    ArtDb { dir: PathBuf, stock: PathBuf, stock_ts: i64, files: Vec<String> },
    /// One key we set in an options file; `old` is restored on uninstall.
    Option { file: PathBuf, group: String, key: String, old: Option<String>, new: String, backup: Option<PathBuf> },
}

impl Item {
    pub fn path(&self) -> &Path {
        match self {
            Item::Link { path, .. } | Item::Copy { path, .. } => path,
            Item::ArtDb { dir, .. } => dir,
            Item::Option { file, .. } => file,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct State {
    pub app: String,
    pub library_dir: PathBuf,
    pub items: Vec<Item>,
    pub installed: u64,
    /// The profiles in the installed file, as installed.
    #[serde(default)]
    pub lenses: Vec<BuiltLens>,
}

/// The file the apps read: written only by Install, from the profiles the
/// user chose. The library's own build is a working copy.
pub fn installed_path(ctx: &Ctx) -> PathBuf {
    app_data(ctx).join("installed/v1").join(LINK_NAME)
}

// ---------- per-profile choices ----------

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum RowState {
    /// In the library, not installed.
    New,
    /// Installed, same as the library.
    Same,
    /// Installed, but the library's version differs.
    Changed,
    /// Installed, no longer in the library.
    Removed,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    /// Install the library's version (add, overwrite).
    Library,
    /// Keep what is installed now (keep, keep installed).
    Installed,
    /// Not installed afterwards (skip, remove).
    Nothing,
}

pub type Choices = std::collections::HashMap<String, Choice>;

#[derive(Debug, Clone, Serialize)]
pub struct ProfileRow {
    pub id: String,
    pub maker: String,
    pub model: String,
    pub mount: String,
    pub state: RowState,
    /// The default choice for this state.
    pub default: Choice,
    /// The choice applied in this plan.
    pub choice: Choice,
    /// The stock (built-in) Lensfun entry it replaces in the apps, if any.
    pub replaces_builtin: Option<String>,
    /// Further names it matches on.
    pub other_names: Vec<String>,
    /// Worst fitting error in pixels, if known.
    pub worst_px: Option<f64>,
    /// Which corrections it carries.
    pub distortion: bool,
    pub tca: bool,
    pub vignetting: bool,
    /// Focal lengths covered (mm).
    pub focal_min: Option<f64>,
    pub focal_max: Option<f64>,
}

/// What a built `<lens>` entry carries, read from its XML.
fn lens_facts(xml: &str) -> (Vec<String>, bool, bool, bool, Option<f64>, Option<f64>) {
    let mut names = vec![];
    let mut rest = xml;
    while let Some(i) = rest.find("<model lang=") {
        let after = &rest[i..];
        let (Some(s), Some(e)) = (after.find('>'), after.find("</model>")) else { break };
        names.push(after[s + 1..e].replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&"));
        rest = &after[e..];
    }
    let mut focals: Vec<f64> = vec![];
    let mut rest = xml;
    while let Some(i) = rest.find("focal=\"") {
        let after = &rest[i + 7..];
        let Some(e) = after.find('"') else { break };
        if let Ok(f) = after[..e].parse::<f64>() {
            focals.push(f);
        }
        rest = &after[e..];
    }
    let min = focals.iter().copied().reduce(f64::min);
    let max = focals.iter().copied().reduce(f64::max);
    (names, xml.contains("<distortion"), xml.contains("<tca"), xml.contains("<vignetting"), min, max)
}

impl RowState {
    pub fn default_choice(self) -> Choice {
        match self {
            RowState::New | RowState::Same | RowState::Changed => Choice::Library,
            RowState::Removed => Choice::Nothing,
        }
    }
}

/// The apps' built-in lens that `b` would replace (same maker, name, crop).
fn builtin_of(b: &BuiltLens, stock: &[LensKey]) -> Option<String> {
    stock
        .iter()
        .find(|s| lf_name_eq(&s.maker, &b.maker) && lf_name_eq(&s.model, &b.model) && (s.crop - b.crop).abs() < 0.01)
        .map(|s| format!("{} {}", s.maker, s.model))
}

fn rows(lib_lenses: &[BuiltLens], installed: &[BuiltLens], choices: &Choices, stock: &[LensKey]) -> Vec<(ProfileRow, Option<BuiltLens>)> {
    let mut out = vec![];
    let mut push = |id: &str, b: &BuiltLens, state: RowState, lib: Option<&BuiltLens>, inst: Option<&BuiltLens>| {
        let builtin = builtin_of(b, stock);
        // A new profile that would replace an app's built-in one is not
        // installed unless the user asks: the built-in stays by default.
        let default = if state == RowState::New && builtin.is_some() { Choice::Nothing } else { state.default_choice() };
        let mut choice = choices.get(id).copied().unwrap_or(default);
        // A choice that doesn't exist for this state falls back to the default.
        if (lib.is_none() && choice == Choice::Library) || (inst.is_none() && choice == Choice::Installed) {
            choice = default;
        }
        let pick = match choice {
            Choice::Library => lib.cloned(),
            Choice::Installed => inst.cloned(),
            Choice::Nothing => None,
        };
        let (other_names, distortion, tca, vignetting, focal_min, focal_max) = lens_facts(&b.xml);
        out.push((
            ProfileRow {
                id: id.to_string(),
                maker: b.maker.clone(),
                model: b.model.clone(),
                mount: b.mount.clone(),
                state,
                default,
                choice,
                replaces_builtin: builtin,
                other_names,
                worst_px: b.worst_px,
                distortion,
                tca,
                vignetting,
                focal_min,
                focal_max,
            },
            pick,
        ));
    };
    for l in lib_lenses {
        match installed.iter().find(|i| i.id == l.id) {
            None => push(&l.id, l, RowState::New, Some(l), None),
            // Same lens entry = same; the recorded accuracy alone doesn't count.
            Some(i) if i.xml == l.xml => push(&l.id, l, RowState::Same, Some(l), Some(i)),
            Some(i) => push(&l.id, l, RowState::Changed, Some(l), Some(i)),
        }
    }
    for i in installed.iter().filter(|i| !lib_lenses.iter().any(|l| l.id == i.id)) {
        push(&i.id, i, RowState::Removed, None, Some(i));
    }
    out
}

/// Profiles whose installed state differs from the library (for the step
/// bar): new, changed, or removed from the library. Cheap: no app scan.
/// Counts only what the default choices would change, so profiles skipped by
/// default (they'd replace a built-in) don't wait forever.
pub fn pending(ctx: &Ctx, lib: &Library) -> usize {
    let installed = load_state(ctx).map(|s| s.lenses).unwrap_or_default();
    let stock = cached_stock(ctx);
    rows(&lib.built_lenses(), &installed, &Choices::new(), &stock)
        .iter()
        .filter(|(r, _)| match r.state {
            RowState::Same => false,
            RowState::New => r.default != Choice::Nothing,
            _ => true,
        })
        .count()
}

const STOCK_CACHE: &str = "builtin-lenses.json";

/// The apps' built-in lens keys, as found by the last plan (cheap to read).
fn cached_stock(ctx: &Ctx) -> Vec<LensKey> {
    let t: Vec<(String, String, f64)> = fs::read_to_string(app_data(ctx).join(STOCK_CACHE)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    t.into_iter().map(|(maker, model, crop)| LensKey { maker, model, crop }).collect()
}

/// Built-in lenses of the apps: ART's newest stock database and the system one.
fn stock_keys(ctx: &Ctx, rep: &doctor::Report) -> Vec<LensKey> {
    let bundles: Vec<(PathBuf, String)> = rep.apps.iter().filter_map(|a| a.install.bundled_db.as_ref().map(|b| (b.host.clone(), b.shown.clone()))).collect();
    let mut dirs: Vec<PathBuf> = pick_stock(ctx, &bundles, &app_data(ctx)).map(|s| vec![s.0]).unwrap_or_default();
    dirs.push(ctx.sys("/usr/share/lensfun/version_1"));
    let mut stock: Vec<LensKey> = vec![];
    for d in dirs {
        for e in fs::read_dir(&d).into_iter().flatten().flatten() {
            if e.path().extension().is_some_and(|x| x == "xml") {
                stock.extend(quick_keys(&fs::read_to_string(e.path()).unwrap_or_default()));
            }
        }
    }
    stock
}

pub fn load_state(ctx: &Ctx) -> Option<State> {
    let t = fs::read_to_string(app_data(ctx).join(STATE)).ok()?;
    serde_json::from_str(&t).ok()
}

fn save_state(ctx: &Ctx, s: &State) -> Result<(), String> {
    write_atomic(&app_data(ctx).join(STATE), &serde_json::to_string_pretty(s).map_err(|e| e.to_string())?)
}

fn upsert(s: &mut State, item: Item) {
    s.items.retain(|i| i.path() != item.path());
    s.items.push(item);
}

// ---------- plan ----------

#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Create,
    Update,
    Remove,
    Unchanged,
    /// Left alone; `reason` says why.
    Blocked,
}

#[derive(Debug, Clone, Serialize)]
pub struct Action {
    pub item: Item,
    pub status: Status,
    pub reason: Option<String>,
    /// The apps this serves.
    pub apps: Vec<String>,
    /// One line for people.
    pub summary: String,
    /// Extra detail (e.g. stock entries left out of the merged folder).
    pub details: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Plan {
    pub uninstall: bool,
    pub actions: Vec<Action>,
    /// Hard stops: nothing is applied while any is present.
    pub blockers: Vec<String>,
    pub notes: Vec<String>,
    pub fingerprint: String,
    pub installed: bool,
    /// When the current install was made (unix seconds), if installed.
    #[serde(default)]
    pub installed_at: Option<u64>,
    /// Every profile, library and installed, with its choice.
    #[serde(default)]
    pub profiles: Vec<ProfileRow>,
    /// The apps' built-in lenses found while planning (for apply).
    #[serde(skip)]
    stock: Vec<LensKey>,
}

impl Plan {
    pub fn changes(&self) -> usize {
        self.actions.iter().filter(|a| matches!(a.status, Status::Create | Status::Update | Status::Remove)).count()
    }
    /// The fingerprint covers what the user reviewed: the app setup and each
    /// profile's state, not the choices (those are sent with apply), nor the
    /// content that follows from them.
    fn seal(mut self) -> Plan {
        let setup: Vec<_> = self
            .actions
            .iter()
            .map(|a| match &a.item {
                Item::ArtDb { dir, .. } => (format!("artdb {}", dir.display()), None),
                Item::Copy { path, .. } => (format!("copy {}", path.display()), None),
                i => (serde_json::to_string(i).unwrap_or_default(), Some(a.status)),
            })
            .collect();
        let profiles: Vec<_> = self.profiles.iter().map(|r| (&r.id, r.state)).collect();
        self.fingerprint = hash_hex(serde_json::to_string(&(setup, profiles)).unwrap_or_default().as_bytes());
        self
    }
}

/// Running ART processes (GUI and CLI both write the options file).
pub fn art_running(ctx: &Ctx) -> Vec<String> {
    const ART: [&str; 4] = [".ART.bin", "ART", ".ART-cli.bin", "ART-cli"];
    let mut out = vec![];
    if ctx.sandboxed {
        // The sandbox has its own /proc: ask the host. If that fails, say
        // ART may be running rather than wrongly saying it isn't.
        let Some(o) = ctx.run("ps", &["-eo", "pid=,comm="]).filter(|o| o.ok()) else {
            return vec!["unknown (could not list the host's processes)".into()];
        };
        for l in o.stdout.lines() {
            let mut it = l.split_whitespace();
            if let (Some(pid), Some(comm)) = (it.next(), it.next()) {
                if ART.contains(&comm) {
                    out.push(format!("{comm} (pid {pid})"));
                }
            }
        }
        return out;
    }
    let Ok(rd) = fs::read_dir(ctx.sys("/proc")) else { return out };
    for e in rd.flatten() {
        let pid = e.file_name().to_string_lossy().into_owned();
        if !pid.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let comm = fs::read_to_string(e.path().join("comm")).unwrap_or_default();
        let comm = comm.trim();
        if ART.contains(&comm) {
            out.push(format!("{comm} (pid {pid})"));
        }
    }
    out
}

/// A host path as the apps see it (the inverse of `Ctx::sys`).
fn app_path(ctx: &Ctx, host: &Path) -> String {
    match host.strip_prefix(&ctx.root) {
        Ok(r) => format!("/{}", r.display()),
        Err(_) => host.display().to_string(),
    }
}

/// Inside the home folder, after resolving `..`.
fn in_home(ctx: &Ctx, p: &Path) -> bool {
    let mut n = PathBuf::new();
    for c in p.components() {
        match c {
            std::path::Component::ParentDir => {
                n.pop();
            }
            c => n.push(c),
        }
    }
    n.starts_with(&ctx.home) && n != ctx.home
}

fn is_our_artdb(dir: &Path) -> bool {
    dir.join(MARKER).is_file()
}

/// One lens of our build: Lensfun's identity is maker + model + crop.
#[derive(Debug, Clone)]
struct LensKey {
    maker: String,
    model: String,
    crop: f64,
}

fn lens_key(n: &xmldom::Node) -> Option<LensKey> {
    let pick = |name: &str| n.children.iter().find(|c| c.name == name && !c.attrs.contains_key("lang")).map(|c| c.text.trim().to_string());
    Some(LensKey { maker: pick("maker")?, model: pick("model")?, crop: pick("cropfactor").and_then(|c| c.parse().ok()).unwrap_or(1.0) })
}

/// Fast key scan of a stock database file (full parsing of ~60 stock files
/// took seconds). The first un-attributed `<maker>`, `<model>`, `<cropfactor>`
/// of each `<lens>` block, as `lens_key` reads them.
fn quick_keys(text: &str) -> Vec<LensKey> {
    let tag = |block: &str, t: &str| -> Option<String> {
        let open = format!("<{t}>");
        let s = block.find(&open)? + open.len();
        let e = block[s..].find(&format!("</{t}>"))? + s;
        Some(block[s..e].trim().replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&"))
    };
    let mut out = vec![];
    let mut rest = text;
    while let Some(s) = rest.find("<lens>").or_else(|| rest.find("<lens ")) {
        let Some(e) = rest[s..].find("</lens>").map(|e| s + e) else { break };
        let block = &rest[s..e];
        if let (Some(maker), Some(model)) = (tag(block, "maker"), tag(block, "model")) {
            out.push(LensKey { maker, model, crop: tag(block, "cropfactor").and_then(|c| c.parse().ok()).unwrap_or(1.0) });
        }
        rest = &rest[e..];
    }
    out
}

fn build_keys(build: &str) -> Vec<LensKey> {
    let Ok(root) = xmldom::parse(build) else { return vec![] };
    let mut ls = vec![];
    root.find_all("lens", &mut ls);
    ls.into_iter().filter_map(lens_key).collect()
}

/// Remove stock `<lens>` blocks that one of `ours` replaces; returns the new
/// text and the removed "maker model" names.
fn filter_stock(text: &str, ours: &[LensKey]) -> (String, Vec<String>) {
    let mut out = String::with_capacity(text.len());
    let mut removed = vec![];
    let mut rest = text;
    loop {
        let start = rest.find("<lens>").or_else(|| rest.find("<lens "));
        let Some(s) = start else { break };
        let Some(e) = rest[s..].find("</lens>").map(|e| s + e + "</lens>".len()) else { break };
        let block = &rest[s..e];
        let hit = xmldom::parse(block).ok().and_then(|n| n.find("lens").and_then(lens_key)).filter(|k| {
            ours.iter().any(|o| lf_name_eq(&o.maker, &k.maker) && lf_name_eq(&o.model, &k.model) && (o.crop - k.crop).abs() < 0.01)
        });
        match hit {
            Some(k) => {
                out += &rest[..s];
                out += &format!("<!-- {} {}: replaced by lensfun-manager.xml -->", k.maker, k.model);
                removed.push(format!("{} {}", k.maker, k.model));
            }
            None => out += &rest[..e],
        }
        rest = &rest[e..];
    }
    out += rest;
    (out, removed)
}

/// The merged folder's intended contents: (file name, text), plus the stock
/// entries left out.
fn artdb_contents(stock: &Path, build: &str) -> Result<(Vec<(String, String)>, Vec<String>), String> {
    let ours = build_keys(build);
    let mut files = vec![];
    let mut removed = vec![];
    let mut names: Vec<_> = fs::read_dir(stock).map_err(|e| format!("{}: {e}", stock.display()))?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    for n in names {
        if n == LINK_NAME || !(n.ends_with(".xml") || n == "timestamp.txt") {
            continue;
        }
        let t = fs::read_to_string(stock.join(&n)).map_err(|e| format!("{n}: {e}"))?;
        let t = if n.ends_with(".xml") {
            let (t, r) = filter_stock(&t, &ours);
            removed.extend(r);
            t
        } else {
            t
        };
        files.push((n, t));
    }
    files.push((LINK_NAME.to_string(), build.to_string()));
    Ok((files, removed))
}

fn artdb_current(dir: &Path, names: &[(String, String)]) -> bool {
    let Ok(m) = fs::read_to_string(dir.join(MARKER)) else { return false };
    let Ok(listed) = serde_json::from_str::<Vec<String>>(&m) else { return false };
    listed.len() == names.len() && names.iter().all(|(n, t)| listed.contains(n) && fs::read_to_string(dir.join(n)).is_ok_and(|c| &c == t))
}

/// Candidate stock DBs for ART: its bundles, the system DB and the user's
/// lensfun-update-data copy. The newest timestamp wins.
fn pick_stock(ctx: &Ctx, bundles: &[(PathBuf, String)], exclude: &Path) -> Option<(PathBuf, i64, String)> {
    let mut c: Vec<(PathBuf, String)> = bundles.to_vec();
    for p in ["/usr/share/lensfun/version_1", "/var/lib/lensfun-updates/version_1"] {
        c.push((ctx.sys(p), p.to_string()));
    }
    let upd = ctx.data_home.join("lensfun/updates/version_1");
    c.push((upd.clone(), ctx.display(&upd)));
    c.into_iter()
        .filter(|(d, _)| d != exclude && !is_our_artdb(d))
        .filter(|(d, _)| fs::read_dir(d).is_ok_and(|mut r| r.any(|e| e.is_ok_and(|e| e.file_name().to_string_lossy().ends_with(".xml")))))
        .map(|(d, shown)| {
            let t = dbscan::read_timestamp(&d);
            (d, t, shown)
        })
        .max_by_key(|(_, t, _)| *t)
}

/// Set (`Some`) or delete (`None`) `key` in `[group]`, keeping every other
/// byte of the file as it was.
pub fn edit_ini(text: &str, group: &str, key: &str, value: Option<&str>) -> String {
    let header = format!("[{group}]");
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut out = String::with_capacity(text.len() + 64);
    let mut in_group = false;
    let mut done = false;
    let mut group_seen = false;
    let newline = |out: &mut String| {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
    };
    for l in &lines {
        let t = l.trim();
        if t.starts_with('[') && t.ends_with(']') {
            if in_group && !done {
                if let Some(v) = value {
                    newline(&mut out);
                    out += &format!("{key}={v}\n");
                }
                done = true;
            }
            in_group = t == header;
            group_seen |= in_group;
            out += l;
            continue;
        }
        if in_group && !done && t.split_once('=').is_some_and(|(k, _)| k.trim() == key) {
            if let Some(v) = value {
                out += &format!("{key}={v}{}", if l.ends_with('\n') { "\n" } else { "" });
            }
            done = true;
            continue;
        }
        out += l;
    }
    if !done {
        if let Some(v) = value {
            newline(&mut out);
            if !group_seen {
                out += &format!("\n{header}\n");
            }
            out += &format!("{key}={v}\n");
        }
    }
    out
}

/// What would make the library reach every app. Changes nothing.
pub fn plan_install(ctx: &Ctx, lib: &Library, choices: &Choices) -> Result<Plan, String> {
    if !lib.build_path(1).is_file() {
        return Err(library::NO_PROFILES.to_string());
    }
    let state = load_state(ctx).unwrap_or_default();
    let rep = doctor::run(ctx, &DoctorInput::default());
    let stock = stock_keys(ctx, &rep);
    // Cached for the step bar's quick count (our own folder, if it exists).
    if app_data(ctx).is_dir() {
        let keys: Vec<(&String, &String, f64)> = stock.iter().map(|k| (&k.maker, &k.model, k.crop)).collect();
        let _ = write_atomic(&app_data(ctx).join(STOCK_CACHE), &serde_json::to_string(&keys).unwrap_or_default());
    }
    let prows = rows(&lib.built_lenses(), &state.lenses, choices, &stock);
    let chosen: Vec<String> = prows.iter().filter_map(|(_, b)| b.as_ref().map(|b| b.xml.clone())).collect();
    // What the apps will read: the chosen profiles only.
    let build = crate::fit::file_v1(&chosen);
    let build_path = installed_path(ctx);
    let ours = |p: &Path| state.items.iter().any(|i| i.path() == p);
    let mut actions: Vec<Action> = vec![];
    let mut blockers = vec![];
    let mut notes = vec![];
    let running = art_running(ctx);

    // ART installs needing a merged folder, grouped by folder.
    let mut art: Vec<(PathBuf, Vec<&doctor::AppReport>)> = vec![];
    for a in &rep.apps {
        let i = &a.install;
        let d = &a.deploy;
        let on_ours = matches!(&i.plan, LoadPlan::Dir(l) if is_our_artdb(&l.host));
        if i.app == AppKind::Art && (on_ours || (!d.reachable_now && matches!(i.plan, LoadPlan::Dir(_)))) {
            let dir = match &i.plan {
                LoadPlan::Dir(l) if on_ours => l.host.clone(),
                _ => {
                    let dh = if i.flavour == Flavour::Flatpak { i.data_home.host.clone() } else { ctx.data_home.clone() };
                    dh.join("lensfun-manager").join(ART_DB)
                }
            };
            match art.iter_mut().find(|(d, _)| *d == dir) {
                Some((_, v)) => v.push(a),
                None => art.push((dir, vec![a])),
            }
            continue;
        }
        let Some(dir) = d.dir.as_ref().filter(|_| d.reachable_now) else {
            blockers.push(format!("{}: no place to install found. {}", a.label, d.note));
            continue;
        };
        let path = i.map_path(ctx, dir).join(LINK_NAME);
        if let Some(x) = actions.iter_mut().find(|x| x.item.path() == path) {
            x.apps.push(a.label.clone());
            continue;
        }
        let copy = i.flavour == Flavour::Flatpak;
        let item = if copy {
            Item::Copy { path: path.clone(), source: build_path.clone(), hash: hash_hex(build.as_bytes()) }
        } else {
            Item::Link { path: path.clone(), target: build_path.clone() }
        };
        let (status, reason) = if !in_home(ctx, &path) {
            (Status::Blocked, Some("outside your home folder: that would need sudo, so it is not done".to_string()))
        } else {
            match fs::symlink_metadata(&path) {
                Err(_) => (Status::Create, None),
                Ok(m) if !copy && m.file_type().is_symlink() && fs::read_link(&path).is_ok_and(|t| t == build_path) => (Status::Unchanged, None),
                Ok(_) if copy && ours(&path) && fs::read_to_string(&path).is_ok_and(|t| t == build) => (Status::Unchanged, None),
                Ok(_) if ours(&path) => (Status::Update, None),
                Ok(_) => (Status::Blocked, Some(format!("{} already exists and was not made by Lensfun Manager; left alone", ctx.display(&path)))),
            }
        };
        let summary = if copy {
            format!("copy the build to {}", ctx.display(&path))
        } else {
            format!("link {} → {}", ctx.display(&path), ctx.display(&build_path))
        };
        actions.push(Action { item, status, reason, apps: vec![a.label.clone()], summary, details: vec![] });
    }

    // The installed file itself (in our own folder).
    {
        let cur = fs::read_to_string(&build_path).ok();
        let status = match &cur {
            None => Status::Create,
            Some(t) if *t == build => Status::Unchanged,
            Some(_) => Status::Update,
        };
        actions.push(Action {
            item: Item::Copy { path: build_path.clone(), source: lib.build_path(1), hash: hash_hex(build.as_bytes()) },
            status,
            reason: None,
            apps: vec![],
            summary: format!("write the {} profile(s) you chose to {}", chosen.len(), ctx.display(&build_path)),
            details: vec![],
        });
    }

    let profiles: Vec<ProfileRow> = prows.into_iter().map(|(r, _)| r).collect();

    for (dir, apps) in &art {
        let labels: Vec<String> = apps.iter().map(|a| a.label.clone()).collect();
        let bundles: Vec<(PathBuf, String)> = apps.iter().filter_map(|a| a.install.bundled_db.as_ref().map(|b| (b.host.clone(), b.shown.clone()))).collect();
        let Some((stock, stock_ts, stock_shown)) = pick_stock(ctx, &bundles, dir) else {
            blockers.push(format!("{}: no stock Lensfun database found to build the merged folder from", labels.join(", ")));
            continue;
        };
        let (files, removed) = artdb_contents(&stock, &build)?;
        let names: Vec<String> = files.iter().map(|f| f.0.clone()).collect();
        let exists = dir.exists();
        let (status, reason) = if !in_home(ctx, dir) {
            (Status::Blocked, Some("outside your home folder".to_string()))
        } else if exists && !is_our_artdb(dir) && fs::read_dir(dir).is_ok_and(|mut r| r.next().is_some()) {
            (Status::Blocked, Some(format!("{} exists and was not made by Lensfun Manager; left alone", ctx.display(dir))))
        } else if !exists {
            (Status::Create, None)
        } else if artdb_current(dir, &files) {
            (Status::Unchanged, None)
        } else {
            (Status::Update, None)
        };
        let xml = names.iter().filter(|n| n.ends_with(".xml") && *n != LINK_NAME).count();
        let mut details = vec![format!("stock database: {stock_shown} ({xml} files, timestamp {stock_ts}, the newest found)")];
        details.extend(removed.iter().map(|r| format!("stock entry left out, replaced by yours: {r}")));
        actions.push(Action {
            item: Item::ArtDb { dir: dir.clone(), stock: stock.clone(), stock_ts, files: names },
            status,
            reason,
            apps: labels.clone(),
            summary: format!("build the merged database folder {} (stock database + your build)", ctx.display(dir)),
            details,
        });
        let art_blocked = status == Status::Blocked;

        // The DBDirectory line, once per user options file.
        let value = app_path(ctx, dir);
        let mut files_done: Vec<PathBuf> = vec![];
        for a in apps {
            for f in a.install.options_files.iter().filter_map(|f| f.strip_suffix(" (user)")) {
                let file = a.install.map_path(ctx, f);
                if files_done.contains(&file) {
                    continue;
                }
                files_done.push(file.clone());
                let current = KeyFile::load(&file).and_then(|k| k.get("Lensfun", "DBDirectory").map(str::to_string));
                let old = state
                    .items
                    .iter()
                    .find_map(|i| match i {
                        Item::Option { file: f2, old, .. } if *f2 == file => Some(old.clone()),
                        _ => None,
                    })
                    .unwrap_or_else(|| current.clone());
                let (status, reason) = if !in_home(ctx, &file) {
                    (Status::Blocked, Some("outside your home folder".to_string()))
                } else if art_blocked {
                    (Status::Blocked, Some("the merged folder can't be built".to_string()))
                } else if current.as_deref() == Some(value.as_str()) {
                    (Status::Unchanged, None)
                } else if file.exists() {
                    (Status::Update, None)
                } else {
                    (Status::Create, None)
                };
                actions.push(Action {
                    item: Item::Option { file: file.clone(), group: "Lensfun".into(), key: "DBDirectory".into(), old: old.clone(), new: value.clone(), backup: None },
                    status,
                    reason,
                    apps: labels.clone(),
                    summary: if status == Status::Unchanged {
                        format!("in {}, [Lensfun] DBDirectory is \"{}\"", ctx.display(&file), value)
                    } else {
                        format!(
                            "in {}, change [Lensfun] DBDirectory from \"{}\" to \"{}\" (the file is backed up first)",
                            ctx.display(&file),
                            current.as_deref().unwrap_or(""),
                            value
                        )
                    },
                    details: vec!["ART rewrites this file when it closes, so ART must be closed while this is done".into()],
                });
            }
        }
    }

    let edits_options = actions.iter().any(|a| matches!(a.item, Item::Option { .. }) && matches!(a.status, Status::Create | Status::Update));
    if edits_options && !running.is_empty() {
        blockers.push(format!("ART is running ({}). Close it first: it rewrites its options file when it closes and would undo the change.", running.join(", ")));
    }
    // Same-maker replacements are fine (user dir loads last); say so.
    if actions.iter().any(|a| matches!(a.item, Item::Link { .. } | Item::Copy { .. })) {
        notes.push("Other files in those folders (such as your own leica-lcps.xml) are left exactly as they are.".into());
    }
    actions.sort_by_key(|a| match &a.item {
        Item::Copy { path, .. } if *path == build_path => 0,
        Item::ArtDb { .. } => 1,
        Item::Option { .. } => 2,
        _ => 3,
    });
    Ok(Plan {
        uninstall: false,
        actions,
        blockers,
        notes,
        fingerprint: String::new(),
        installed: !state.items.is_empty(),
        installed_at: (!state.items.is_empty() && state.installed > 0).then_some(state.installed),
        profiles,
        stock,
    }
    .seal())
}

/// What uninstall would remove or restore. Changes nothing.
pub fn plan_uninstall(ctx: &Ctx) -> Plan {
    let state = load_state(ctx).unwrap_or_default();
    let mut actions = vec![];
    let mut blockers = vec![];
    for item in state.items.iter().rev() {
        let (status, reason, summary) = match item {
            Item::Link { path, target } => {
                let still = fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) && fs::read_link(path).is_ok_and(|t| t == *target);
                if still {
                    (Status::Remove, None, format!("remove the link {}", ctx.display(path)))
                } else if fs::symlink_metadata(path).is_err() {
                    (Status::Unchanged, None, format!("{} is already gone", ctx.display(path)))
                } else {
                    (Status::Blocked, Some("it was changed since; left alone".into()), format!("keep {}", ctx.display(path)))
                }
            }
            Item::Copy { path, hash, .. } => match fs::read(path) {
                Err(_) => (Status::Unchanged, None, format!("{} is already gone", ctx.display(path))),
                Ok(b) if hash_hex(&b) == *hash => (Status::Remove, None, format!("remove the copy {}", ctx.display(path))),
                Ok(_) => (Status::Blocked, Some("it was changed since; left alone".into()), format!("keep {}", ctx.display(path))),
            },
            Item::ArtDb { dir, .. } => {
                if !dir.exists() {
                    (Status::Unchanged, None, format!("{} is already gone", ctx.display(dir)))
                } else if is_our_artdb(dir) {
                    (Status::Remove, None, format!("remove the merged folder {} (only the files it made)", ctx.display(dir)))
                } else {
                    (Status::Blocked, Some("its marker file is missing; left alone".into()), format!("keep {}", ctx.display(dir)))
                }
            }
            Item::Option { file, group, key, old, new, .. } => {
                let cur = KeyFile::load(file).and_then(|k| k.get(group, key).map(str::to_string));
                if cur.as_deref() == Some(new.as_str()) {
                    (
                        Status::Update,
                        None,
                        match old {
                            Some(o) => format!("in {}, set [{group}] {key} back to \"{o}\"", ctx.display(file)),
                            None => format!("in {}, remove the [{group}] {key} line it added", ctx.display(file)),
                        },
                    )
                } else {
                    (Status::Blocked, Some(format!("it is now \"{}\", changed since; left alone", cur.unwrap_or_default())), format!("keep {key} in {}", ctx.display(file)))
                }
            }
        };
        actions.push(Action { item: item.clone(), status, reason, apps: vec![], summary, details: vec![] });
    }
    let running = art_running(ctx);
    if !running.is_empty() && actions.iter().any(|a| matches!(a.item, Item::Option { .. }) && a.status == Status::Update) {
        blockers.push(format!("ART is running ({}). Close it first.", running.join(", ")));
    }
    let installed = !state.items.is_empty();
    Plan { uninstall: true, actions, blockers, notes: vec!["Backups of the options file are kept in ~/.local/share/lensfun-manager/backups.".into()], fingerprint: String::new(), installed, installed_at: None, profiles: vec![], stock: vec![] }.seal()
}

// ---------- apply ----------

#[derive(Debug, Clone, Serialize)]
pub struct ApplyResult {
    pub done: Vec<String>,
    pub skipped: Vec<String>,
}

/// Write `text` to `file`, following a symlink and keeping permissions.
fn write_keep(file: &Path, text: &str) -> Result<(), String> {
    let real = fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    let perms = fs::metadata(&real).ok().map(|m| m.permissions());
    write_atomic(&real, text)?;
    if let Some(p) = perms {
        fs::set_permissions(&real, p).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn write_artdb(dir: &Path, files: &[(String, String)], previous: &[String]) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for (n, t) in files {
        write_atomic(&dir.join(n), t)?;
    }
    for old in previous.iter().filter(|o| !files.iter().any(|(n, _)| n == *o)) {
        let _ = fs::remove_file(dir.join(old));
    }
    let names: Vec<&String> = files.iter().map(|f| &f.0).collect();
    write_atomic(&dir.join(MARKER), &serde_json::to_string_pretty(&names).unwrap())
}

fn marker_files(dir: &Path) -> Vec<String> {
    fs::read_to_string(dir.join(MARKER)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Apply the plan the user reviewed: re-plans, and refuses if anything
/// differs from `fingerprint`.
pub fn apply(ctx: &Ctx, lib: &Library, uninstall: bool, fingerprint: &str, choices: &Choices) -> Result<ApplyResult, String> {
    let plan = if uninstall { plan_uninstall(ctx) } else { plan_install(ctx, lib, choices)? };
    if plan.fingerprint != fingerprint {
        return Err("Something changed since you reviewed the plan. Review it again.".into());
    }
    if !plan.blockers.is_empty() {
        return Err(plan.blockers.join("\n"));
    }
    let mut state = load_state(ctx).unwrap_or_else(|| State { app: library::APP_TAG.into(), library_dir: lib.dir.clone(), ..Default::default() });
    let mut r = ApplyResult { done: vec![], skipped: vec![] };
    let chosen_lenses: Vec<BuiltLens> = if uninstall {
        vec![]
    } else {
        let st = load_state(ctx).unwrap_or_default();
        rows(&lib.built_lenses(), &st.lenses, choices, &plan.stock).into_iter().filter_map(|(_, b)| b).collect()
    };
    let build = crate::fit::file_v1(&chosen_lenses.iter().map(|b| b.xml.clone()).collect::<Vec<_>>());
    for a in &plan.actions {
        match a.status {
            Status::Blocked => {
                r.skipped.push(format!("{} - {}", a.summary, a.reason.clone().unwrap_or_default()));
                continue;
            }
            Status::Unchanged => {
                if !uninstall && !state.items.iter().any(|i| i.path() == a.item.path()) && !matches!(a.item, Item::Option { .. }) {
                    // Already in place but unrecorded (e.g. state lost): record it.
                    upsert(&mut state, a.item.clone());
                }
                continue;
            }
            _ => {}
        }
        if uninstall {
            match &a.item {
                Item::Link { path, .. } | Item::Copy { path, .. } => fs::remove_file(path).map_err(|e| format!("{}: {e}", path.display()))?,
                Item::ArtDb { dir, .. } => {
                    for f in marker_files(dir) {
                        let _ = fs::remove_file(dir.join(f));
                    }
                    let _ = fs::remove_file(dir.join(MARKER));
                    let _ = fs::remove_dir(dir);
                }
                Item::Option { file, group, key, old, .. } => {
                    let t = fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
                    write_keep(file, &edit_ini(&t, group, key, old.as_deref()))?;
                }
            }
            state.items.retain(|i| i.path() != a.item.path());
            save_state(ctx, &state)?;
            r.done.push(a.summary.clone());
            continue;
        }
        let mut item = a.item.clone();
        match &mut item {
            Item::Link { path, target } => {
                if let Some(d) = path.parent() {
                    fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
                }
                if a.status == Status::Update {
                    fs::remove_file(&*path).map_err(|e| format!("{}: {e}", path.display()))?;
                }
                std::os::unix::fs::symlink(&*target, &*path).map_err(|e| format!("{}: {e}", path.display()))?;
            }
            Item::Copy { path, .. } => write_atomic(path, &build)?,
            Item::ArtDb { dir, stock, files, .. } => {
                let (contents, _) = artdb_contents(stock, &build)?;
                write_artdb(dir, &contents, &marker_files(dir))?;
                *files = contents.into_iter().map(|c| c.0).collect();
            }
            Item::Option { file, group, key, new, backup, .. } => {
                let text = fs::read_to_string(&*file).unwrap_or_default();
                let prior = state.items.iter().find_map(|i| match i {
                    Item::Option { file: f, backup, .. } if f == file => backup.clone(),
                    _ => None,
                });
                *backup = match prior {
                    Some(b) => Some(b),
                    None if file.exists() => {
                        let name = file.to_string_lossy().trim_start_matches('/').replace('/', "_");
                        let b = app_data(ctx).join("backups").join(format!("{name}.{}", now()));
                        write_atomic(&b, &text)?;
                        Some(b)
                    }
                    None => None,
                };
                write_keep(file, &edit_ini(&text, group, key, Some(new)))?;
            }
        }
        upsert(&mut state, item);
        state.installed = now();
        save_state(ctx, &state)?;
        r.done.push(a.summary.clone());
    }
    if uninstall {
        if state.items.is_empty() {
            let _ = fs::remove_file(app_data(ctx).join(STATE));
        }
    } else {
        if state.lenses != chosen_lenses {
            state.installed = now();
        }
        state.lenses = chosen_lenses;
        save_state(ctx, &state)?;
        let keys: Vec<(&String, &String, f64)> = plan.stock.iter().map(|k| (&k.maker, &k.model, k.crop)).collect();
        let _ = write_atomic(&app_data(ctx).join(STOCK_CACHE), &serde_json::to_string(&keys).unwrap_or_default());
    }
    Ok(r)
}

// ---------- verify ----------

#[derive(Debug, Clone, Serialize)]
pub struct Verified {
    pub app: String,
    pub lens: String,
    pub selected: Option<String>,
    pub is_ours: bool,
}

/// After install: the real lookup of each app (no forced loading), with a
/// photo the library learned from.
pub fn verify(ctx: &Ctx, lib: &Library, photo: Option<&Path>) -> Result<(PathBuf, Vec<Verified>), String> {
    let photo = photo
        .map(Path::to_path_buf)
        .or_else(|| lib.manifest.profiles.iter().flat_map(|p| p.learned.iter()).map(|l| PathBuf::from(&l.photo)).find(|p| p.exists()))
        .ok_or("no photo: learn from a photo on the Library tab first, or pick one")?;
    let rep = doctor::run(ctx, &DoctorInput { image: Some(photo.clone()), ..Default::default() });
    let names: Vec<&String> = lib.manifest.profiles.iter().flat_map(|p| std::iter::once(&p.model).chain(p.other_names.iter())).collect();
    let out = rep
        .apps
        .iter()
        .map(|a| {
            let sel = a.auto.as_ref().and_then(|m| m.selected.as_ref());
            Verified {
                app: a.label.clone(),
                lens: a.auto.as_ref().map(|m| m.lens_query.clone()).unwrap_or_default(),
                selected: sel.map(|s| format!("{} {}", s.maker, s.model)),
                is_ours: sel.is_some_and(|s| names.iter().any(|n| lf_name_eq(n, &s.model))),
            }
        })
        .collect();
    Ok((photo, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lens_facts_reads_names_corrections_and_focals() {
        let x = "<lens><maker>V</maker><model>A</model><model lang=\"en\">B &amp; C</model><calibration><distortion model=\"ptlens\" focal=\"21\" a=\"0\" b=\"0\" c=\"0\"/><distortion model=\"ptlens\" focal=\"35\" a=\"0\" b=\"0\" c=\"0\"/><vignetting model=\"pa\" focal=\"28\" aperture=\"4\" distance=\"10\" k1=\"0\" k2=\"0\" k3=\"0\"/></calibration></lens>";
        let (names, d, t, v, lo, hi) = lens_facts(x);
        assert_eq!(names, vec!["B & C"]);
        assert_eq!((d, t, v), (true, false, true));
        assert_eq!((lo, hi), (Some(21.0), Some(35.0)));
    }

    #[test]
    fn quick_keys_reads_like_the_parser() {
        let t = "<lensdatabase><lens><maker>Leica Camera AG</maker><maker lang=\"de\">Leica</maker><model>Elmarit-M 1:2.8/28 Asph.</model><mount>Leica M</mount><cropfactor>1.5</cropfactor></lens>\n<lens>\n<maker>A &amp; B</maker><model>X</model></lens></lensdatabase>";
        let q = quick_keys(t);
        let b = build_keys(t);
        assert_eq!(q.len(), 2);
        for (x, y) in q.iter().zip(b.iter()) {
            assert_eq!((&x.maker, &x.model, x.crop), (&y.maker, &y.model, y.crop));
        }
        assert_eq!(q[1].maker, "A & B");
    }

    #[test]
    fn edit_ini_keeps_everything_else() {
        let t = "[General]\nA=1\n\n[Lensfun]\nDBDirectory=share/lensfun\nX=2\n\n[Other]\nB=3\n";
        let e = edit_ini(t, "Lensfun", "DBDirectory", Some("/home/u/db"));
        assert_eq!(e, t.replace("share/lensfun", "/home/u/db"));
        assert_eq!(edit_ini(&e, "Lensfun", "DBDirectory", Some("share/lensfun")), t);
        // Missing key: added to the group.
        let t2 = "[Lensfun]\nX=2\n[Other]\nB=3";
        assert_eq!(edit_ini(t2, "Lensfun", "DBDirectory", Some("/d")), "[Lensfun]\nX=2\nDBDirectory=/d\n[Other]\nB=3");
        // Missing group: appended. Removing restores the absence of the key.
        let t3 = "[General]\nA=1";
        let e3 = edit_ini(t3, "Lensfun", "DBDirectory", Some("/d"));
        assert_eq!(e3, "[General]\nA=1\n\n[Lensfun]\nDBDirectory=/d\n");
        assert_eq!(edit_ini(&e3, "Lensfun", "DBDirectory", None), "[General]\nA=1\n\n[Lensfun]\n");
        // Same key in another group untouched.
        assert_eq!(edit_ini("[A]\nDBDirectory=x\n[Lensfun]\nDBDirectory=y\n", "Lensfun", "DBDirectory", Some("z")), "[A]\nDBDirectory=x\n[Lensfun]\nDBDirectory=z\n");
    }

    #[test]
    fn filter_stock_removes_only_same_maker_name_crop() {
        let stock = "<lensdatabase version=\"1\">\n    <lens>\n        <maker>Leica Camera AG</maker>\n        <maker lang=\"en\">Leica</maker>\n        <model>Elmarit-M 1:2.8/28 Asph.</model>\n        <cropfactor>1</cropfactor>\n    </lens>\n    <lens>\n        <maker>Leica Camera AG</maker>\n        <model>Summicron-M 1:2/35</model>\n        <cropfactor>1</cropfactor>\n    </lens>\n    <lens>\n        <maker>Leica Camera AG</maker>\n        <model>Elmarit-M 1:2.8/28 ASPH.</model>\n        <cropfactor>1.5</cropfactor>\n    </lens>\n</lensdatabase>\n";
        let ours = vec![LensKey { maker: "Leica Camera AG".into(), model: "Elmarit-M  1:2.8/28 ASPH.".into(), crop: 1.0 }];
        let (out, removed) = filter_stock(stock, &ours);
        assert_eq!(removed, vec!["Leica Camera AG Elmarit-M 1:2.8/28 Asph."]);
        assert!(out.contains("Summicron-M 1:2/35") && out.contains("<cropfactor>1.5</cropfactor>"));
        assert!(!out.contains("Elmarit-M 1:2.8/28 Asph.</model>"));
        assert!(xmldom::parse(&out).is_ok());
    }
}
