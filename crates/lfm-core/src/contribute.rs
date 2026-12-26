//! Contribute a lens to Lensfun: check a set of RAW calibration photos and
//! package them for Lensfun's calibration service. Lensfun takes photos, not
//! profiles made from Adobe's LCP files, so nothing here uses the library.
//!
//! The rules are the service's own:
//! - what to shoot: <https://wilson.bronger.org/calibration>, its tutorial,
//!   and <https://pixls.us/articles/create-lens-calibration-data-for-lensfun/>
//! - what it does with an upload: `tools/calibration_webserver/process_upload.py`
//!   in the Lensfun repo. It refuses more than one camera, and reads lens,
//!   focal length and aperture from EXIF unless the file is named
//!   `<lens>--<focal>mm--<aperture>...`.
//!
//! Nothing is uploaded from here: the user sends the package themselves.

use crate::ctx::Ctx;
use crate::{dbscan, exif, whatif, xmlinspect};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

pub const UPLOAD_URL: &str = "https://wilson.bronger.org/calibration";

/// RAW formats the service recognises. It would also take JPEG and TIFF, but
/// asks for RAWs: cameras correct their JPEGs.
const RAW_EXT: &[&str] = &[
    "3fr", "arw", "cr2", "cr3", "crw", "dcr", "dng", "erf", "fff", "iiq", "kdc", "mef", "mos", "mrw", "nef", "nrw", "orf", "pef", "raf", "raw", "rw2", "rwl", "sr2",
    "srf", "srw", "x3f",
];

const MAX_PHOTOS: usize = 1000;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Distortion,
    Tca,
    Vignetting,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Distortion, Kind::Tca, Kind::Vignetting];
    /// Folder in the package: the names Lensfun's calibration script uses.
    pub fn folder(self) -> &'static str {
        match self {
            Kind::Distortion => "distortion",
            Kind::Tca => "tca",
            Kind::Vignetting => "vignetting",
        }
    }
}

/// One RAW as read from its EXIF. Missing or meaningless values are `None`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Photo {
    pub path: PathBuf,
    pub make: String,
    pub model: String,
    pub lens_make: String,
    pub lens: Option<String>,
    pub focal: Option<f64>,
    pub aperture: Option<f64>,
    /// The camera's own estimate when it can't know the aperture (Leica M
    /// writes only this). The service ignores it and it can be a stop off,
    /// so it is shown as a hint, never used.
    #[serde(default)]
    pub aperture_guess: Option<f64>,
    pub iso: Option<f64>,
    /// The photo records where it was taken.
    pub has_location: bool,
    pub bytes: u64,
}

/// The lens name if the service would accept it (its own pattern), and it is
/// more than a bare focal length ("300.0 mm", as early DSLRs write).
fn usable_lens(s: &str) -> Option<String> {
    let s = s.trim();
    let l = s.to_lowercase();
    let code = l.starts_with('(') && l.ends_with(')') && l[1..l.len() - 1].chars().all(|c| c.is_ascii_digit());
    let bad = code || [", ", " or ", "|", "manual lens", "unknown"].iter().any(|b| l.contains(b));
    let bare = !l.replace("mm", "").chars().any(char::is_alphabetic);
    (!bad && !bare).then(|| s.to_string())
}

fn is_raw(p: &Path) -> bool {
    p.extension().and_then(|x| x.to_str()).is_some_and(|x| RAW_EXT.contains(&x.to_lowercase().as_str()))
}

fn collect(p: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    if out.len() > MAX_PHOTOS {
        return;
    }
    if !p.is_dir() {
        if is_raw(p) {
            out.push(p.to_path_buf());
        }
        return;
    }
    if depth > 4 {
        return;
    }
    for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
        collect(&e.path(), depth + 1, out);
    }
}

/// The RAWs among `paths` (folders are searched), with their EXIF.
pub fn read_photos(ctx: &Ctx, paths: &[PathBuf]) -> Result<Vec<Photo>, String> {
    let mut files = vec![];
    for p in paths {
        if !p.exists() {
            return Err(format!("{} doesn't exist, or can't be reached", p.display()));
        }
        collect(p, 0, &mut files);
    }
    files.sort();
    files.dedup();
    if files.is_empty() {
        return Err("No RAW photos there. Lensfun needs RAW files: cameras already correct their JPEGs.".into());
    }
    if files.len() > MAX_PHOTOS {
        return Err(format!("More than {MAX_PHOTOS} RAW photos there. Choose only the calibration photos."));
    }
    const KEYS: &[&str] = &[
        "Exif.Image.Make",
        "Exif.Image.Model",
        "Exif.Photo.LensMake",
        "Exif.Photo.LensModel",
        "Exif.Photo.FocalLength",
        "Exif.Photo.FNumber",
        "Exif.Photo.ApertureValue",
        "Exif.Photo.ISOSpeedRatings",
        "Exif.GPSInfo.GPSLatitude",
    ];
    let fields = exif::read_fields(ctx, &files, KEYS)?;
    Ok(files
        .into_iter()
        .zip(fields)
        .map(|(path, m)| {
            let g = |k: &str| m.get(k).cloned().unwrap_or_default();
            let n = |k: &str| exif::num(&g(k)).filter(|v| v.is_finite() && *v > 0.0);
            Photo {
                make: g("Exif.Image.Make"),
                model: g("Exif.Image.Model"),
                lens_make: g("Exif.Photo.LensMake"),
                lens: usable_lens(&g("Exif.Photo.LensModel")),
                focal: n("Exif.Photo.FocalLength"),
                aperture: n("Exif.Photo.FNumber"),
                aperture_guess: n("Exif.Photo.ApertureValue"),
                iso: n("Exif.Photo.ISOSpeedRatings"),
                has_location: m.contains_key("Exif.GPSInfo.GPSLatitude"),
                bytes: std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0),
                path,
            }
        })
        .collect())
}

// ---------- the lens ----------

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Lens {
    pub model: String,
    pub focal_min: f64,
    /// Same as `focal_min` for a prime.
    pub focal_max: f64,
    /// Largest opening (smallest f-number), at the wide end.
    pub widest: f64,
    /// Smallest opening (largest f-number).
    pub narrowest: f64,
}

/// Focal range and largest opening as written in a lens name:
/// "EF24-70mm f/2.8L", "XF35mmF1.4 R", "Summilux-M 1:1.4/50 ASPH.",
/// "Vario-Elmarit-SL 1:2.8-4/24-90". Unknown parts are `None`.
pub fn parse_name(name: &str) -> (Option<(f64, f64)>, Option<f64>) {
    let s = name.to_lowercase();
    let b = s.as_bytes();
    // Every number or range, with what stands before and after it.
    let number = |mut i: usize| {
        let st = i;
        while i < b.len() && (b[i].is_ascii_digit() || (b[i] == b'.' && b.get(i + 1).is_some_and(u8::is_ascii_digit))) {
            i += 1;
        }
        (s[st..i].parse::<f64>().ok(), i)
    };
    let (mut focal, mut wide) = (None, None);
    let mut i = 0;
    while i < b.len() {
        if !b[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        let (Some(lo), mut end) = number(i) else { break };
        let mut hi = lo;
        if b.get(end) == Some(&b'-') && b.get(end + 1).is_some_and(u8::is_ascii_digit) {
            let (h, e) = number(end + 1);
            hi = h.unwrap_or(lo);
            end = e;
        }
        let (before, after) = (&s[..start], s[end..].trim_start());
        if after.starts_with("mm") {
            focal = focal.or(Some((lo, hi)));
        } else if before.ends_with("1:") || before.ends_with("f/") || before.trim_end().ends_with('f') {
            wide = wide.or(Some(lo));
            // "1:1.4/50": the focal length follows the opening.
            if b.get(end) == Some(&b'/') && b.get(end + 1).is_some_and(u8::is_ascii_digit) {
                let (Some(lo), mut e) = number(end + 1) else { break };
                let mut hi = lo;
                if b.get(e) == Some(&b'-') && b.get(e + 1).is_some_and(u8::is_ascii_digit) {
                    let (h, e2) = number(e + 1);
                    hi = h.unwrap_or(lo);
                    e = e2;
                }
                focal = focal.or(Some((lo, hi)));
                end = e;
            }
        }
        i = end.max(start + 1);
    }
    (focal.filter(|(a, z)| *a > 0.0 && z >= a), wide.filter(|w| *w > 0.0))
}

/// What Lensfun's own database on this computer has for a lens.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Coverage {
    /// The database's date (Unix time), if a database was found.
    pub database_date: Option<i64>,
    pub found: Option<Known>,
    /// Similarly named lenses: it may be listed under another spelling.
    pub similar: Vec<Known>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Known {
    pub maker: String,
    pub model: String,
    pub distortion: bool,
    pub tca: bool,
    pub vignetting: bool,
}

/// Looks a lens up in the newest Lensfun database installed (the stock one
/// or its updates, never the user's own profiles).
pub fn coverage(ctx: &Ctx, model: &str) -> Coverage {
    let dirs = [ctx.data_home.join("lensfun/updates/version_1"), ctx.sys("/var/lib/lensfun-updates/version_1"), ctx.sys("/usr/share/lensfun/version_1")];
    let Some((date, dir)) = dirs.into_iter().map(|d| (dbscan::read_timestamp(&d), d)).filter(|(t, _)| *t >= 0).max_by_key(|(t, _)| *t) else {
        return Coverage::default();
    };
    let mut all = xmlinspect::XmlSummary::default();
    for f in dbscan::scan_dir(&dir, true).files {
        all.lenses.extend(f.summary.lenses);
    }
    let plain = |s: &str| s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    // Names can be stored as "[lang] name".
    let name = |m: &str| m.strip_prefix('[').and_then(|r| r.split_once("] ")).map(|x| x.1).unwrap_or(m).to_string();
    let known = |l: &xmlinspect::LensEntry| Known {
        maker: l.maker.first().map(|m| name(m)).unwrap_or_default(),
        model: l.models.first().map(|m| name(m)).unwrap_or_default(),
        distortion: !l.distortion_focals.is_empty(),
        tca: l.has_tca,
        vignetting: l.has_vignetting,
    };
    let want = plain(model);
    let mut found: Option<Known> = None;
    for l in all.lenses.iter().filter(|_| !want.is_empty()) {
        let maker = l.maker.first().map(|m| plain(&name(m))).unwrap_or_default();
        // "Canon EF 50mm" in the database is "EF 50mm" from some cameras.
        let same = l.models.iter().map(|m| plain(&name(m))).any(|m| m == want || m == format!("{maker}{want}") || want == format!("{maker}{m}"));
        if same {
            // The same lens can be listed once per sensor size.
            let k = known(l);
            found = Some(match found {
                Some(f) => Known { distortion: f.distortion || k.distortion, tca: f.tca || k.tca, vignetting: f.vignetting || k.vignetting, ..f },
                None => k,
            });
        }
    }
    let mut similar: Vec<Known> = vec![];
    if found.is_none() {
        let focal = parse_name(model).0.map(|f| f.0);
        for l in whatif::candidates(&all, model, focal) {
            let k = known(l);
            if !similar.contains(&k) && similar.len() < 5 {
                similar.push(k);
            }
        }
    }
    Coverage { database_date: (date > 0).then_some(date), found, similar }
}

// ---------- what to shoot ----------

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Plan {
    pub focals: Vec<f64>,
    pub apertures: Vec<f64>,
}

fn round1(v: f64) -> f64 {
    if v >= 10.0 {
        v.round()
    } else {
        (v * 10.0).round() / 10.0
    }
}

/// Primes: one focal length. Zooms: five, with both ends. Vignetting: fully
/// open, three more stops, and the smallest opening.
pub fn plan(l: &Lens) -> Plan {
    let zoom = l.focal_max - l.focal_min >= 0.5;
    let focals = if zoom {
        let ratio = l.focal_max / l.focal_min;
        let mut f: Vec<f64> = (0..5).map(|i| l.focal_min * ratio.powf(i as f64 / 4.0)).map(|v| if l.focal_max - l.focal_min >= 8.0 { v.round() } else { round1(v) }).collect();
        (f[0], f[4]) = (l.focal_min, l.focal_max);
        f
    } else {
        vec![l.focal_min]
    };
    // 1.4 is really sqrt(2): step from the exact stop so 1.4, 2, 2.8, 4 come out.
    let stop = (l.widest.log2() * 2.0 * 3.0).round() / 3.0;
    let mut apertures = vec![l.widest];
    for i in 1..4 {
        let v = 2f64.powf((stop + i as f64) / 2.0);
        let v = if (v - 5.657).abs() < 0.01 { 5.6 } else { round1(v) };
        if v < l.narrowest * 0.95 {
            apertures.push(v);
        }
    }
    if l.narrowest > l.widest {
        apertures.push(l.narrowest);
    }
    Plan { focals, apertures }
}

// ---------- check ----------

/// A photo in the set. `focal` and `aperture` are the EXIF values, or what
/// the user filled in where the EXIF has none.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Shot {
    pub kind: Option<Kind>,
    pub photo: Photo,
    #[serde(default)]
    pub focal: Option<f64>,
    #[serde(default)]
    pub aperture: Option<f64>,
}

impl Shot {
    pub fn focal(&self) -> Option<f64> {
        self.photo.focal.or(self.focal).filter(|v| *v > 0.0)
    }
    pub fn aperture(&self) -> Option<f64> {
        self.photo.aperture.or(self.aperture).filter(|v| *v > 0.0)
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub lens: Lens,
    pub shots: Vec<Shot>,
    /// The distortion photos also have sharp, high-contrast edges.
    pub reuse_for_tca: bool,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Nothing added yet.
    Empty,
    /// Something is missing.
    Incomplete,
    Complete,
}

#[derive(Debug, Clone, Serialize)]
pub struct Group {
    pub kind: Kind,
    pub state: State,
    pub photos: usize,
    /// What is still missing, or what is worth a second look.
    pub todo: Vec<String>,
    pub tips: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Check {
    pub plan: Plan,
    pub groups: Vec<Group>,
    /// Must be fixed: the service would refuse or misread the package.
    pub problems: Vec<String>,
    /// At least one correction is complete and nothing must be fixed.
    pub ready: bool,
    pub camera: Option<String>,
    pub files: usize,
    pub bytes: u64,
    /// Photos that record where they were taken.
    pub with_location: usize,
    /// Text for the upload form's comment field.
    pub comment: String,
    pub file_name: String,
}

fn n(v: f64) -> String {
    format!("{}", (v * 10.0).round() / 10.0)
}

fn same_focal(a: f64, b: f64) -> bool {
    (a - b).abs() <= (b * 0.03).max(0.6)
}

/// Within a third of a stop.
fn same_aperture(a: f64, b: f64) -> bool {
    (2.0 * (a / b).log2()).abs() <= 0.35
}

fn distinct(mut v: Vec<f64>, same: fn(f64, f64) -> bool) -> Vec<f64> {
    v.sort_by(f64::total_cmp);
    v.dedup_by(|a, b| same(*a, *b));
    v
}

fn plural(c: usize, one: &str) -> String {
    format!("{c} {one}{}", if c == 1 { "" } else { "s" })
}

fn list(v: &[f64], pre: &str, post: &str) -> String {
    v.iter().map(|x| format!("{pre}{}{post}", n(*x))).collect::<Vec<_>>().join(", ")
}

/// Missing focal lengths for a zoom: the ends, then enough to make five.
fn focal_todo(l: &Lens, have: &[f64]) -> Vec<String> {
    let mut todo = vec![];
    if l.focal_max - l.focal_min < 0.5 {
        return todo;
    }
    for end in [l.focal_min, l.focal_max] {
        if !have.iter().any(|f| same_focal(*f, end)) {
            todo.push(format!("Add {} mm, the {} end of the zoom.", n(end), if end == l.focal_min { "short" } else { "long" }));
        }
    }
    if have.len() + todo.len() < 5 {
        todo.push(format!("Use at least 5 focal lengths; there {} {} so far.", if have.len() == 1 { "is" } else { "are" }, have.len()));
    }
    todo
}

fn check_group(kind: Kind, l: &Lens, shots: &[&Shot], plan: &Plan) -> Group {
    let mut g = Group { kind, state: State::Empty, photos: shots.len(), todo: vec![], tips: vec![] };
    if shots.is_empty() {
        return g;
    }
    let focals = distinct(shots.iter().filter_map(|s| s.focal()).collect(), same_focal);
    g.todo = focal_todo(l, &focals);
    let blank = shots.iter().filter(|s| s.focal().is_none() || s.aperture().is_none()).count();
    if blank > 0 {
        g.todo.push(format!("Fill in the missing focal length or aperture of {}.", plural(blank, "photo")));
    }
    let iso = shots.iter().filter(|s| s.photo.iso.is_some_and(|i| i > 400.0)).count();
    if iso > 0 {
        g.tips.push(format!("{} above ISO 400. Use your camera's lowest normal ISO.", plural(iso, "photo")));
    }
    if kind == Kind::Vignetting {
        for f in &focals {
            let have = distinct(shots.iter().filter(|s| s.focal().is_some_and(|x| same_focal(x, *f))).filter_map(|s| s.aperture()).collect(), same_aperture);
            let missing: Vec<f64> = plan.apertures.iter().copied().filter(|a| !have.iter().any(|h| same_aperture(*h, *a))).collect();
            // A zoom's largest opening can shrink towards the long end, so
            // there any five openings do.
            let zoom_ok = l.focal_max - l.focal_min >= 0.5 && have.len() >= 5;
            if !missing.is_empty() && !zoom_ok {
                g.todo.push(format!("At {} mm, add {}.", n(*f), list(&missing, "f/", "")));
            }
        }
    } else {
        let open = shots.iter().filter(|s| s.aperture().is_some_and(|a| a < 5.0)).count();
        if open > 0 {
            g.tips.push(format!("{} at a large opening. Around f/8 is sharper across the frame.", plural(open, "photo")));
        }
    }
    g.state = if g.todo.is_empty() { State::Complete } else { State::Incomplete };
    g
}

pub fn check(r: &Request) -> Check {
    let l = &r.lens;
    let mut problems = vec![];
    let lens_ok = usable_lens(&l.model).is_some();
    if !lens_ok {
        problems.push("Enter the lens name in step 1.".into());
    }
    let range_ok = l.focal_min > 0.0 && l.focal_max >= l.focal_min && l.widest > 0.0 && l.narrowest >= l.widest;
    if !range_ok {
        problems.push("Enter the lens's focal length and apertures in step 1.".into());
    }
    let plan = if range_ok { plan(l) } else { Plan { focals: vec![], apertures: vec![] } };

    let cameras: BTreeMap<String, usize> = r.shots.iter().fold(BTreeMap::new(), |mut m, s| {
        *m.entry(camera(&s.photo)).or_default() += 1;
        m
    });
    if cameras.contains_key("") {
        problems.push(format!("{} with no camera name in the EXIF. Remove them: Lensfun can't use them.", plural(cameras[""], "photo")));
    }
    let named: Vec<&String> = cameras.keys().filter(|k| !k.is_empty()).collect();
    if named.len() > 1 {
        let l: Vec<String> = named.iter().map(|k| format!("{k} ({})", cameras[*k])).collect();
        problems.push(format!("Photos from more than one camera: {}. Lensfun takes one camera per upload.", l.join(", ")));
    }
    let mut others: BTreeMap<&str, usize> = BTreeMap::new();
    for s in &r.shots {
        if let Some(x) = s.photo.lens.as_deref().filter(|x| lens_ok && !x.eq_ignore_ascii_case(l.model.trim())) {
            *others.entry(x).or_default() += 1;
        }
    }
    for (x, c) in others {
        problems.push(format!("{} taken with another lens according to the EXIF: “{x}”. Remove them, or use that name in step 1.", plural(c, "photo")));
    }
    let incomplete = r.shots.iter().filter(|s| s.focal().is_none() || s.aperture().is_none()).count();
    if incomplete > 0 {
        problems.push(format!("{} with no focal length or aperture in the EXIF. Fill in what's missing for each photo.", plural(incomplete, "photo")));
    }
    if range_ok {
        let out = r.shots.iter().filter_map(|s| s.focal()).filter(|f| *f < l.focal_min * 0.9 - 0.6 || *f > l.focal_max * 1.1 + 0.6).count();
        if out > 0 {
            problems.push(format!("{} at a focal length this lens doesn't have. Check the range in step 1.", plural(out, "photo")));
        }
    }
    if let Some(s) = r.shots.iter().find(|s| !s.photo.path.is_file()) {
        problems.push(format!("{} is no longer there. Remove it or put it back.", s.photo.path.display()));
    }

    let of = |k: Kind| r.shots.iter().filter(|s| s.kind == Some(k)).collect::<Vec<_>>();
    let groups: Vec<Group> = Kind::ALL
        .iter()
        .map(|&k| {
            let mut s = of(k);
            if k == Kind::Tca && r.reuse_for_tca {
                s.extend(of(Kind::Distortion));
            }
            if range_ok {
                check_group(k, l, &s, &plan)
            } else {
                Group { kind: k, state: if s.is_empty() { State::Empty } else { State::Incomplete }, photos: s.len(), todo: vec![], tips: vec![] }
            }
        })
        .collect();
    let files = entries(r);
    let bytes = files.iter().map(|(s, _)| s.photo.bytes).sum();
    let camera = (named.len() == 1).then(|| named[0].clone());
    let mut comment = format!("Lens: {}\nCamera: {}\n", l.model.trim(), camera.as_deref().unwrap_or(""));
    for g in groups.iter().filter(|g| g.photos > 0) {
        let own = of(g.kind).len();
        comment += &match (own, g.kind == Kind::Tca && r.reuse_for_tca) {
            (0, true) => "tca: please use the photos in distortion/\n".to_string(),
            (o, true) => format!("tca: {}, and please also use those in distortion/\n", plural(o, "photo")),
            (o, false) => format!("{}: {}\n", g.kind.folder(), plural(o, "photo")),
        };
    }
    Check {
        ready: problems.is_empty() && groups.iter().any(|g| g.state == State::Complete),
        plan,
        problems,
        camera,
        files: files.len(),
        bytes,
        with_location: r.shots.iter().filter(|s| s.photo.has_location).count(),
        comment,
        file_name: format!("{}.tar.gz", slug(&l.model)),
        groups,
    }
}

fn camera(p: &Photo) -> String {
    if p.model.starts_with(&p.make) || p.make.is_empty() {
        p.model.trim().to_string()
    } else {
        format!("{} {}", p.make.trim(), p.model.trim()).trim().to_string()
    }
}

fn slug(s: &str) -> String {
    let t: String = s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' { c } else { '-' }).collect();
    let t = t.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    let t = t.trim_matches('.').to_string();
    if t.is_empty() {
        "lens".into()
    } else {
        t
    }
}

/// A lens name as the service writes it in file names.
fn quote(s: &str) -> String {
    s.trim().replace('/', "__").replace(':', "___").replace(' ', "_").replace('*', "++").replace('=', "##")
}

// ---------- package ----------

/// Every photo with its path in the package. A photo whose EXIF is complete
/// keeps its name (the service reads the EXIF); the others get the name form
/// the service reads instead. A photo listed twice in a folder is sent once.
fn entries(r: &Request) -> Vec<(&Shot, String)> {
    let mut seen = HashSet::new();
    let mut names = HashSet::new();
    let mut out = vec![];
    let top = slug(&r.lens.model);
    for k in Kind::ALL {
        for s in r.shots.iter().filter(|s| s.kind == Some(k)) {
            if !seen.insert((k, s.photo.path.clone())) {
                continue;
            }
            let orig = s.photo.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let p = &s.photo;
            let name = if p.lens.is_some() && p.focal.is_some() && p.aperture.is_some() {
                orig
            } else {
                format!("{}--{}mm--{}_{orig}", quote(&r.lens.model), n(s.focal().unwrap_or(0.0)), n(s.aperture().unwrap_or(0.0)))
            };
            // Same file name from two folders: number the later ones.
            let (stem, ext) = name.rsplit_once('.').map(|(a, b)| (a.to_string(), format!(".{b}"))).unwrap_or((name.clone(), String::new()));
            let mut path = format!("{top}/{}/{name}", k.folder());
            let mut i = 2;
            while !names.insert(path.to_lowercase()) {
                path = format!("{top}/{}/{stem}_{i}{ext}", k.folder());
                i += 1;
            }
            out.push((s, path));
        }
    }
    out
}

#[derive(Debug, Clone, Serialize)]
pub struct Packaged {
    pub path: PathBuf,
    pub files: usize,
    pub bytes: u64,
}

/// Writes the checked photos to `dest` as .tar.gz. The photos are copied
/// unchanged; `dest` appears only once it is complete.
pub fn package(r: &Request, dest: &Path) -> Result<Packaged, String> {
    let c = check(r);
    if !c.ready {
        return Err(c.problems.first().cloned().unwrap_or_else(|| "No correction has all its photos yet.".into()));
    }
    let name = dest.file_name().unwrap_or_default().to_string_lossy().into_owned();
    if !name.to_lowercase().ends_with(".tar.gz") {
        return Err("The package's name must end in .tar.gz".into());
    }
    let tmp = dest.with_file_name(format!(".{name}.part"));
    let list = entries(r);
    let write = || -> std::io::Result<()> {
        // RAWs hardly compress: the fastest level is as good.
        let gz = flate2::write::GzEncoder::new(std::io::BufWriter::new(std::fs::File::create(&tmp)?), flate2::Compression::fast());
        let mut tar = tar::Builder::new(gz);
        for (s, path) in &list {
            let f = std::fs::File::open(&s.photo.path)?;
            // No user or group: only what the photo itself holds.
            let mut h = tar::Header::new_gnu();
            h.set_size(f.metadata()?.len());
            h.set_mode(0o644);
            h.set_mtime(crate::library::now());
            tar.append_data(&mut h, path, f)?;
        }
        let f = tar.into_inner()?.finish()?.into_inner().map_err(|e| e.into_error())?;
        f.sync_all()?;
        std::fs::rename(&tmp, dest)
    };
    if let Err(e) = write() {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("Couldn't write {}: {e}", dest.display()));
    }
    Ok(Packaged { path: dest.to_path_buf(), files: list.len(), bytes: std::fs::metadata(dest).map(|m| m.len()).unwrap_or(0) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ctx::FakeRunner;

    fn prime() -> Lens {
        Lens { model: "Summilux-M 1:1.4/50 ASPH.".into(), focal_min: 50.0, focal_max: 50.0, widest: 1.4, narrowest: 16.0 }
    }

    fn shot(dir: &Path, name: &str, kind: Kind, focal: Option<f64>, aperture: Option<f64>) -> Shot {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, name).unwrap();
        let photo = Photo { path, make: "Leica Camera AG".into(), model: "LEICA M10-R".into(), lens: Some(prime().model), focal, aperture, bytes: name.len() as u64, ..Default::default() };
        Shot { kind: Some(kind), photo, focal: None, aperture: None }
    }

    #[test]
    fn names_give_the_range() {
        for (name, f, w) in [
            ("Summilux-M 1:1.4/50 ASPH.", Some((50.0, 50.0)), Some(1.4)),
            ("Vario-Elmarit-SL 1:2.8-4/24-90 ASPH.", Some((24.0, 90.0)), Some(2.8)),
            ("EF24-70mm f/2.8L II USM", Some((24.0, 70.0)), Some(2.8)),
            ("XF35mmF1.4 R", Some((35.0, 35.0)), Some(1.4)),
            ("AF 35mm F1.7 E", Some((35.0, 35.0)), Some(1.7)),
            ("E 18-55mm F3.5-5.6 OSS", Some((18.0, 55.0)), Some(3.5)),
            ("Mystery lens", None, None),
        ] {
            assert_eq!(parse_name(name), (f, w), "{name}");
        }
    }

    #[test]
    fn plans_match_the_tutorial() {
        assert_eq!(plan(&prime()), Plan { focals: vec![50.0], apertures: vec![1.4, 2.0, 2.8, 4.0, 16.0] });
        let z = plan(&Lens { focal_min: 16.0, focal_max: 35.0, widest: 2.8, narrowest: 22.0, ..prime() });
        assert_eq!((z.focals.len(), z.focals[0], z.focals[4]), (5, 16.0, 35.0));
        assert_eq!(z.apertures, vec![2.8, 4.0, 5.6, 8.0, 22.0]);
    }

    #[test]
    fn unusable_lens_names() {
        assert_eq!(usable_lens("300.0 mm"), None);
        assert_eq!(usable_lens("(234)"), None);
        assert_eq!(usable_lens("Unknown (0)"), None);
        assert_eq!(usable_lens("Canon EF 50mm or Sigma 50mm"), None);
        assert!(usable_lens("Summilux-M 1:1.4/50 ASPH.").is_some());
    }

    #[test]
    fn a_prime_needs_one_distortion_photo_and_five_openings() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        let mut r = Request { lens: prime(), reuse_for_tca: true, shots: vec![shot(d, "a.dng", Kind::Distortion, Some(50.0), Some(8.0))] };
        let c = check(&r);
        assert!(c.ready, "{:?}", c.problems);
        assert_eq!(c.groups.iter().map(|g| g.state).collect::<Vec<_>>(), vec![State::Complete, State::Complete, State::Empty]);
        r.shots.push(shot(d, "v1.dng", Kind::Vignetting, Some(50.0), Some(1.4)));
        assert_eq!(check(&r).groups[2].todo, vec!["At 50 mm, add f/2, f/2.8, f/4, f/16."]);
        for (i, a) in [2.0, 2.8, 4.0, 16.0].into_iter().enumerate() {
            r.shots.push(shot(d, &format!("w{i}.dng"), Kind::Vignetting, Some(50.0), Some(a)));
        }
        assert_eq!(check(&r).groups[2].state, State::Complete);
    }

    #[test]
    fn a_zoom_needs_both_ends_and_five_focal_lengths() {
        let t = tempfile::tempdir().unwrap();
        let lens = Lens { focal_min: 24.0, focal_max: 70.0, ..prime() };
        let mut r = Request { lens, reuse_for_tca: false, shots: vec![] };
        for f in [24.0, 30.0, 40.0, 55.0] {
            r.shots.push(shot(t.path(), &format!("{f}.dng"), Kind::Distortion, Some(f), Some(8.0)));
        }
        let c = check(&r);
        assert!(!c.ready);
        assert_eq!(c.groups[0].todo, vec!["Add 70 mm, the long end of the zoom."]);
        r.shots.push(shot(t.path(), "70.dng", Kind::Distortion, Some(70.0), Some(8.0)));
        assert!(check(&r).ready);
    }

    #[test]
    fn refuses_what_the_service_refuses() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        let mut other = shot(d, "b.nef", Kind::Distortion, Some(50.0), Some(8.0));
        other.photo.make = "NIKON".into();
        other.photo.model = "NIKON Z 7".into();
        other.photo.lens = Some("NIKKOR Z 50mm f/1.8 S".into());
        let r = Request { lens: prime(), reuse_for_tca: true, shots: vec![shot(d, "a.dng", Kind::Distortion, Some(50.0), None), other] };
        let c = check(&r);
        assert!(!c.ready);
        assert_eq!(c.groups[0].state, State::Incomplete);
        for want in ["more than one camera", "another lens", "1 photo with no focal length or aperture"] {
            assert!(c.problems.iter().any(|p| p.contains(want)), "{want}: {:?}", c.problems);
        }
        assert!(package(&r, &d.join("x.tar.gz")).is_err() && !d.join("x.tar.gz").exists());
    }

    #[test]
    fn package_layout_and_names() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        let mut manual = shot(d, "two/a.dng", Kind::Distortion, None, None);
        manual.photo.lens = None;
        (manual.focal, manual.aperture) = (Some(50.0), Some(8.0));
        let shots = vec![
            shot(d, "one/a.dng", Kind::Distortion, Some(50.0), Some(8.0)),
            shot(d, "one/a.dng", Kind::Distortion, Some(50.0), Some(8.0)),
            shot(d, "three/a.dng", Kind::Distortion, Some(50.0), Some(8.0)),
            manual,
        ];
        let r = Request { lens: prime(), reuse_for_tca: true, shots };
        let out = d.join("p.tar.gz");
        let p = package(&r, &out).unwrap();
        assert_eq!(p.files, 3);
        let mut a = tar::Archive::new(flate2::read::GzDecoder::new(std::fs::File::open(&out).unwrap()));
        let mut got = vec![];
        for e in a.entries().unwrap() {
            let mut e = e.unwrap();
            let mut body = String::new();
            std::io::Read::read_to_string(&mut e, &mut body).unwrap();
            got.push((e.path().unwrap().display().to_string(), body));
        }
        let top = "Summilux-M-1-1.4-50-ASPH/distortion";
        assert_eq!(
            got,
            vec![
                (format!("{top}/a.dng"), "one/a.dng".to_string()),
                (format!("{top}/a_2.dng"), "three/a.dng".to_string()),
                (format!("{top}/Summilux-M_1___1.4__50_ASPH.--50mm--8_a.dng"), "two/a.dng".to_string()),
            ]
        );
        assert!(!d.join(".p.tar.gz.part").exists());
    }

    #[test]
    fn reads_photos_and_leaves_out_other_files() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("shots");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("a.DNG"), "raw").unwrap();
        std::fs::write(d.join("b.jpg"), "jpg").unwrap();
        let f = d.join("a.DNG");
        let keys = "-K Exif.Image.Make -K Exif.Image.Model -K Exif.Photo.LensMake -K Exif.Photo.LensModel -K Exif.Photo.FocalLength -K Exif.Photo.FNumber -K Exif.Photo.ApertureValue -K Exif.Photo.ISOSpeedRatings -K Exif.GPSInfo.GPSLatitude";
        let out = "Exif.Image.Model  LEICA M10-R\nExif.Photo.ApertureValue  F4\nExif.Photo.LensModel  \nExif.Photo.FocalLength  0.0 mm\nExif.Photo.ISOSpeedRatings  100\nExif.GPSInfo.GPSLatitude  52deg\n";
        let ctx = Ctx::fixture(t.path(), FakeRunner::default().with(&format!("exiv2 -q -Pkt {keys} {}", f.display()), out));
        let p = read_photos(&ctx, &[d.clone()]).unwrap();
        assert_eq!(p.len(), 1);
        assert_eq!((p[0].lens.clone(), p[0].focal, p[0].aperture, p[0].iso, p[0].has_location), (None, None, None, Some(100.0), true));
        assert_eq!(p[0].aperture_guess, Some(4.0));
        assert!(read_photos(&ctx, &[d.join("b.jpg")]).unwrap_err().contains("RAW"));
    }

    #[test]
    fn coverage_uses_the_newest_stock_database() {
        let t = tempfile::tempdir().unwrap();
        let ctx = Ctx::fixture(t.path(), FakeRunner::default());
        assert!(coverage(&ctx, "Summilux-M 1:1.4/50 ASPH.").database_date.is_none());
        let db = |dir: PathBuf, stamp: &str, body: &str| {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("a.xml"), format!("<lensdatabase version=\"1\">{body}</lensdatabase>")).unwrap();
            std::fs::write(dir.join("timestamp.txt"), stamp).unwrap();
        };
        db(ctx.sys("/usr/share/lensfun/version_1"), "100", "");
        db(
            ctx.data_home.join("lensfun/updates/version_1"),
            "200",
            r#"<lens><maker>Leica Camera AG</maker><model>Leica Camera AG Summilux-M 1:1.4/50 ASPH.</model><mount>Leica M</mount><cropfactor>1</cropfactor><calibration><distortion model="poly3" focal="50" k1="0.1"/></calibration></lens>"#,
        );
        let c = coverage(&ctx, "Summilux-M 1:1.4/50 ASPH.");
        assert_eq!(c.database_date, Some(200));
        let k = c.found.unwrap();
        assert!(k.distortion && !k.tca && !k.vignetting);
        let c = coverage(&ctx, "Summilux-M 1:1.4/50");
        assert!(c.found.is_none() && c.similar.len() == 1);
    }
}
