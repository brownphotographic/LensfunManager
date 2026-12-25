//! Convert Adobe LCP or Lensfun v2 `acm` corrections into Lensfun format 1
//! (0.3.x) models, and report how closely they match.
//!
//! Both sources are first turned into curves in Lensfun 0.3.4's units
//! (`libs/lensfun/modifier.cpp:160-250`):
//! - distortion / TCA: r = 1 at half the shorter side of the calibration sensor;
//! - vignetting `pa`: R = 1 at the corner.
//!
//! Adobe (as ART and RT apply it, verified by rendering in Phase A):
//! r_adobe = d / fx, fx = F * max(W, H), F = FocalLengthX or f * crop / 35,
//! so r_adobe = s * r_lensfun with s = 1 / (2 * aspect * F).
//! Lensfun >=0.3.95 `acm` (`modifier.cpp:79`, master): r = d_mm / f on a
//! 36x24 mm diagonal, so s = hypot(36,24) / (2 * crop * f * hypot(aspect,1)).
//!
//! Distortion maps a corrected point to the source point:
//! d = r (1 + c1 r^2 + c2 r^4 + c3 r^6). `ptlens` and `poly3` keep r = 1
//! fixed, so they can match the curve only up to a uniform scale `lambda`
//! (T(lambda) = 1); that scale is a magnification, which the apps' auto-scale
//! absorbs, and is reported separately. `poly5` is fitted without it.
//! Vignetting converts exactly: k_i = alpha_i * t^(2i).

use crate::{lcp, xmldom};
use serde::Serialize;
use std::collections::BTreeMap;

const FF_DIAG: f64 = 43.266_615_305_567_87; // hypot(36, 24)

#[derive(Debug, Clone, Copy, Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    Lcp,
    Xml,
}

#[derive(Debug, Clone, Copy, Serialize, serde::Deserialize, PartialEq)]
pub struct Corrections {
    pub distortion: bool,
    pub tca: bool,
    pub vignetting: bool,
}

impl Default for Corrections {
    fn default() -> Self {
        Self { distortion: true, tca: true, vignetting: true }
    }
}

impl Corrections {
    /// "dist,tca,vign" (any subset, any order; "all").
    pub fn parse(s: &str) -> Result<Self, String> {
        let mut c = Corrections { distortion: false, tca: false, vignetting: false };
        for p in s.split(',').map(|p| p.trim().to_ascii_lowercase()) {
            match p.as_str() {
                "all" => c = Corrections::default(),
                "dist" | "distortion" => c.distortion = true,
                "tca" | "ca" => c.tca = true,
                "vign" | "vignetting" => c.vignetting = true,
                "" => {}
                o => return Err(format!("unknown correction '{o}' (use dist, tca, vign)")),
            }
        }
        Ok(c)
    }
}

/// d = r (1 + c1 r^2 + c2 r^4 + c3 r^6), r in Lensfun distortion units.
#[derive(Debug, Clone, Serialize)]
pub struct DistCurve {
    pub focal: f64,
    pub c: [f64; 3],
    /// Tangential terms, scaled so that the displacement is about t * r^2.
    pub tangential: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Chan {
    pub scale: f64,
    pub c: [f64; 3],
}

/// Channel position = scale * g * (1 + c1 g^2 + c2 g^4 + c3 g^6), g = green.
#[derive(Debug, Clone, Serialize)]
pub struct TcaCurve {
    pub focal: f64,
    pub red: Chan,
    pub blue: Chan,
}

/// Already Lensfun `pa`: V = 1 + k1 R^2 + k2 R^4 + k3 R^6, R = 1 at the corner.
#[derive(Debug, Clone, Serialize)]
pub struct VignCurve {
    pub focal: f64,
    pub aperture: f64,
    pub distance: f64,
    pub k: [f64; 3],
}

#[derive(Debug, Clone, Serialize)]
pub struct Curves {
    /// Further source files merged into this one (per-focal zoom LCPs).
    #[serde(default)]
    pub merged: Vec<String>,
    pub source: SourceKind,
    pub file: String,
    pub maker: String,
    pub model: String,
    /// Other names: Adobe's AlternateLensNames, or the XML's other models.
    pub names: Vec<String>,
    /// Names the camera writes into EXIF, per the source (LCP
    /// AlternateLensNames); empty when unknown.
    pub exif_names: Vec<String>,
    pub crop: f64,
    pub aspect: f64,
    /// Lensfun `<center>` (units of half the shorter side).
    pub center: (f64, f64),
    pub center_spread: f64,
    pub dist: Vec<DistCurve>,
    pub tca: Vec<TcaCurve>,
    pub vign: Vec<VignCurve>,
    pub notes: Vec<String>,
}

fn fkey(f: f64) -> i64 {
    (f * 1000.0).round() as i64
}

fn scale_coeffs(k: &[f64], s: f64) -> [f64; 3] {
    [k[0] * s.powi(2), k[1] * s.powi(4), k[2] * s.powi(6)]
}

// ---------- sources ----------

/// "Leica VARIO-ELMAR-R 21-35 mm f/3,5-4 ASPH., 21 mm" -> without the
/// trailing per-focal ", 21 mm".
pub fn zoom_base(name: &str) -> String {
    let t = name.trim();
    if let Some((head, tail)) = t.rsplit_once(',') {
        let tail = tail.trim();
        if let Some(num) = tail.strip_suffix("mm") {
            if !num.trim().is_empty() && num.trim().chars().all(|c| c.is_ascii_digit() || c == '.') {
                return head.trim().to_string();
            }
        }
    }
    t.to_string()
}

/// Merge `b` into `a`: same lens, more focal lengths (per-focal LCP files).
/// Focal lengths already in `a` are kept from `a`.
pub fn merge_curves(a: &mut Curves, b: &Curves) {
    for d in &b.dist {
        if !a.dist.iter().any(|x| fkey(x.focal) == fkey(d.focal)) {
            a.dist.push(d.clone());
        }
    }
    for t in &b.tca {
        if !a.tca.iter().any(|x| fkey(x.focal) == fkey(t.focal)) {
            a.tca.push(t.clone());
        }
    }
    for v in &b.vign {
        if !a.vign.iter().any(|x| fkey(x.focal) == fkey(v.focal) && fkey(x.aperture) == fkey(v.aperture) && fkey(x.distance) == fkey(v.distance)) {
            a.vign.push(v.clone());
        }
    }
    a.dist.sort_by(|x, y| x.focal.total_cmp(&y.focal));
    a.tca.sort_by(|x, y| x.focal.total_cmp(&y.focal));
    a.vign.sort_by(|x, y| x.focal.total_cmp(&y.focal).then(x.aperture.total_cmp(&y.aperture)));
    for n in b.names.iter().chain(b.exif_names.iter()) {
        if *n != a.model && !a.names.contains(n) {
            a.names.push(n.clone());
        }
    }
    for n in &b.exif_names {
        if !a.exif_names.contains(n) {
            a.exif_names.push(n.clone());
        }
    }
    let d = ((a.center.0 - b.center.0).powi(2) + (a.center.1 - b.center.1).powi(2)).sqrt();
    a.center_spread = a.center_spread.max(b.center_spread).max(d);
    for n in &b.notes {
        if !a.notes.contains(n) {
            a.notes.push(n.clone());
        }
    }
}

pub fn from_lcp(p: &lcp::LcpProfile) -> Curves {
    let a = p.aspect();
    let s_of = |fx: Option<f64>, focal: f64| 1.0 / (2.0 * a * fx.unwrap_or(focal * p.crop / 35.0));
    let t_of = |fx: Option<f64>, focal: f64| (a * a + 1.0).sqrt() / (2.0 * a * fx.unwrap_or(focal * p.crop / 35.0));
    let mut notes = p.warnings.clone();
    // Lensfun keys distortion and TCA by focal length only: per focal, take
    // the entry focused farthest, then the aperture nearest f/8 (as
    // lensfun-convert-lcp does).
    let mut by_focal: BTreeMap<i64, Vec<&lcp::LcpEntry>> = BTreeMap::new();
    for e in &p.entries {
        if e.fisheye {
            continue;
        }
        by_focal.entry(fkey(e.focal)).or_default().push(e);
    }
    if p.entries.iter().any(|e| e.fisheye) {
        notes.push("fisheye entries are not converted (Adobe's fisheye model has no format-1 equivalent here)".into());
    }
    let pick = |v: &Vec<&lcp::LcpEntry>, want: &dyn Fn(&lcp::LcpEntry) -> bool| -> Option<lcp::LcpEntry> {
        let mut c: Vec<&lcp::LcpEntry> = v.iter().copied().filter(|e| want(e)).collect();
        c.sort_by(|x, y| {
            let d = y.distance.unwrap_or(0.0).total_cmp(&x.distance.unwrap_or(0.0));
            d.then((x.aperture.unwrap_or(8.0) - 8.0).abs().total_cmp(&(y.aperture.unwrap_or(8.0) - 8.0).abs()))
        });
        c.first().map(|e| (*e).clone())
    };
    let mut dist = Vec::new();
    let mut tca = Vec::new();
    let mut centers = Vec::new();
    for v in by_focal.values() {
        if let Some(e) = pick(v, &|e| e.dist.is_some()) {
            let m = e.dist.as_ref().unwrap();
            let s = s_of(m.fx, e.focal);
            dist.push(DistCurve { focal: e.focal, c: scale_coeffs(&m.k, s), tangential: m.k[3].abs().max(m.k[4].abs()) * 2.0 * s });
            centers.push((2.0 * a * (m.cx - 0.5), 2.0 * (m.cy - 0.5)));
        }
        if let Some(e) = pick(v, &|e| e.tca.is_some()) {
            let t = e.tca.as_ref().unwrap();
            // ART lcp.cc:1045-1086: the red/blue polynomial runs on green's
            // normalised coordinates; the channel's own fx only converts back.
            let fx_of = |fx: Option<f64>| fx.unwrap_or(e.focal * p.crop / 35.0);
            let g_fx = t.green.as_ref().and_then(|g| g.fx);
            let s_g = s_of(g_fx, e.focal);
            let ch = |r: &lcp::Radial| Chan { scale: r.scale * fx_of(r.fx) / fx_of(g_fx), c: scale_coeffs(&r.k, s_g) };
            tca.push(TcaCurve { focal: e.focal, red: ch(&t.red), blue: ch(&t.blue) });
        }
    }
    let mut vign = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut no_ap = 0;
    for e in &p.entries {
        let Some(m) = &e.vign else { continue };
        let Some(ap) = e.aperture else {
            no_ap += 1;
            continue;
        };
        let d = e.distance.unwrap_or(1000.0);
        if !seen.insert((fkey(e.focal), fkey(ap), fkey(d))) {
            continue;
        }
        let t = t_of(m.fx, e.focal);
        vign.push(VignCurve { focal: e.focal, aperture: ap, distance: d, k: scale_coeffs(&m.k, t) });
    }
    if no_ap > 0 {
        notes.push(format!("{no_ap} vignetting entries have no aperture and were skipped"));
    }
    let (center, center_spread) = mean_center(&centers);
    // Older Adobe profiles (Leica R, S HC) carry only LensPrettyName. Zooms
    // profiled one focal length per file add ", 21 mm": that is the same
    // lens, so the suffix is dropped and the files merge (convert.rs).
    let model = zoom_base(if p.lens.trim().is_empty() { &p.lens_pretty } else { &p.lens });
    let exif_names: Vec<String> = p.alternate_names.iter().map(|n| zoom_base(n)).filter(|n| !n.is_empty()).collect();
    let mut names: Vec<String> = exif_names.clone();
    let pretty = zoom_base(&p.lens_pretty);
    if !pretty.is_empty() && pretty != model && !names.contains(&pretty) {
        names.push(pretty);
    }
    names.dedup();
    Curves {
        merged: Vec::new(),
        source: SourceKind::Lcp,
        file: p.path.clone(),
        maker: p.make.clone(),
        model,
        names,
        exif_names,
        crop: p.crop,
        aspect: a,
        center,
        center_spread,
        dist,
        tca,
        vign,
        notes,
    }
}

fn mean_center(c: &[(f64, f64)]) -> ((f64, f64), f64) {
    if c.is_empty() {
        return ((0.0, 0.0), 0.0);
    }
    let n = c.len() as f64;
    let m = (c.iter().map(|p| p.0).sum::<f64>() / n, c.iter().map(|p| p.1).sum::<f64>() / n);
    let spread = c.iter().map(|p| (p.0 - m.0).hypot(p.1 - m.1)).fold(0.0, f64::max);
    (m, spread)
}

/// APEX values as lensfun-convert-lcp writes them (2*log2 N of common stops).
fn looks_apex(v: f64) -> bool {
    let frac = v - v.floor();
    frac > 1e-3 && [0.970854, 0.918863, 0.526069, 0.643856, 0.495855, 0.531069, 0.400879, 0.53107].iter().any(|f| (frac - f).abs() < 2e-5)
}

/// Every `<lens>` of a Lensfun XML file that has acm data, as curves.
pub fn from_lensfun_xml(path: &str) -> Result<Vec<Curves>, String> {
    let src = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    from_lensfun_xml_str(&src, path)
}

pub fn from_lensfun_xml_str(src: &str, path: &str) -> Result<Vec<Curves>, String> {
    let root = xmldom::parse(src)?;
    let mut lenses = Vec::new();
    root.find_all("lens", &mut lenses);
    let mut apertures = Vec::new();
    for l in &lenses {
        let mut v = Vec::new();
        l.find_all("vignetting", &mut v);
        apertures.extend(v.iter().filter_map(|n| n.attr_f64("aperture")));
    }
    let apex = apertures.iter().any(|&a| looks_apex(a));
    let mut out = Vec::new();
    for l in lenses {
        let text = |n: &str| -> Vec<(Option<String>, String)> {
            l.children.iter().filter(|c| c.name == n).map(|c| (c.attrs.get("lang").cloned(), c.text.trim().to_string())).collect()
        };
        let pick = |v: &[(Option<String>, String)]| v.iter().find(|x| x.0.is_none()).or(v.first()).map(|x| x.1.clone()).unwrap_or_default();
        let makers = text("maker");
        let models = text("model");
        let model = pick(&models);
        let crop: f64 = pick(&text("cropfactor")).parse().unwrap_or(1.0);
        let aspect = parse_aspect(&pick(&text("aspect-ratio"))).unwrap_or(1.5);
        let center = l.child("center").map(|c| (c.attr_f64("x").unwrap_or(0.0), c.attr_f64("y").unwrap_or(0.0))).unwrap_or((0.0, 0.0));
        let Some(cal) = l.child("calibration") else { continue };
        let crop_c = cal.attr_f64("cropfactor").unwrap_or(crop);
        let aspect_c = cal.attrs.get("aspect-ratio").and_then(|a| parse_aspect(a)).unwrap_or(aspect);
        let s_of = |f: f64| FF_DIAG / (2.0 * crop_c * f * (aspect_c * aspect_c + 1.0).sqrt());
        let mut c = Curves {
            merged: Vec::new(),
            source: SourceKind::Xml,
            file: path.to_string(),
            maker: pick(&makers),
            model: model.clone(),
            names: models.iter().map(|m| m.1.clone()).filter(|m| *m != model).collect(),
            exif_names: Vec::new(),
            crop: crop_c,
            aspect: aspect_c,
            center,
            center_spread: 0.0,
            dist: Vec::new(),
            tca: Vec::new(),
            vign: Vec::new(),
            notes: Vec::new(),
        };
        let mut other = std::collections::BTreeSet::new();
        for e in &cal.children {
            let model = e.attrs.get("model").map(String::as_str).unwrap_or("");
            let Some(f) = e.attr_f64("focal") else { continue };
            let g = |k: &str| e.attr_f64(k).unwrap_or(0.0);
            match (e.name.as_str(), model) {
                ("distortion", "acm") => {
                    let s = s_of(f);
                    c.dist.push(DistCurve { focal: f, c: scale_coeffs(&[g("k1"), g("k2"), g("k3")], s), tangential: g("k4").abs().max(g("k5").abs()) * 2.0 * s });
                }
                ("tca", "acm") => {
                    let s = s_of(f);
                    c.tca.push(TcaCurve {
                        focal: f,
                        red: Chan { scale: e.attr_f64("alpha0").unwrap_or(1.0), c: scale_coeffs(&[g("alpha1"), g("alpha2"), g("alpha3")], s) },
                        blue: Chan { scale: e.attr_f64("beta0").unwrap_or(1.0), c: scale_coeffs(&[g("beta1"), g("beta2"), g("beta3")], s) },
                    });
                }
                ("vignetting", "acm") => {
                    // master mod-color.cpp: hugin scale = hypot(36,24) / crop / 2
                    let t = FF_DIAG / crop_c / 2.0 / f;
                    let ap = e.attr_f64("aperture").unwrap_or(8.0);
                    c.vign.push(VignCurve {
                        focal: f,
                        aperture: if apex { lcp::apex_to_fnumber(ap) } else { ap },
                        distance: e.attr_f64("distance").map(|d| d.min(1000.0)).unwrap_or(1000.0),
                        k: scale_coeffs(&[g("alpha1"), g("alpha2"), g("alpha3")], t),
                    });
                }
                (n, m) if !m.is_empty() => {
                    other.insert(format!("{n}:{m}"));
                }
                _ => {}
            }
        }
        if c.dist.is_empty() && c.tca.is_empty() && c.vign.is_empty() {
            continue;
        }
        if !other.is_empty() {
            c.notes.push(format!("non-acm entries left as they are: {}", other.into_iter().collect::<Vec<_>>().join(", ")));
        }
        if apex && !c.vign.is_empty() {
            c.notes.push("vignetting apertures in this file are APEX values (a lensfun-convert-lcp bug); converted to f-numbers".into());
        }
        out.push(c);
    }
    Ok(out)
}

fn parse_aspect(s: &str) -> Option<f64> {
    let s = s.trim();
    if let Some((a, b)) = s.split_once(':') {
        let (a, b): (f64, f64) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
        return Some(a.max(b) / a.min(b));
    }
    s.parse().ok()
}

// ---------- fitting ----------

#[derive(Debug, Clone, Serialize)]
pub struct ModelFit {
    pub model: &'static str,
    /// ptlens: a, b, c; poly3: k1; poly5: k1, k2; tca poly3: v, c, b.
    pub terms: Vec<f64>,
    pub rms_px: f64,
    pub max_px: f64,
    /// Where the largest error is, as a fraction of the half-diagonal.
    pub max_at: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct DistFit {
    pub focal: f64,
    pub best: ModelFit,
    pub others: Vec<ModelFit>,
    /// Uniform scale between the Lensfun result and the source (ptlens/poly3).
    pub scale: f64,
    /// Largest correction the source applies, for context.
    pub correction_px: f64,
    pub tangential_px: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct TcaFit {
    pub focal: f64,
    pub red: ModelFit,
    pub blue: ModelFit,
    pub correction_px: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct FitReport {
    pub source: SourceKind,
    pub file: String,
    /// More source files merged in (per-focal zoom LCPs).
    pub merged: Vec<String>,
    pub maker: String,
    pub model: String,
    pub names: Vec<String>,
    pub exif_names: Vec<String>,
    pub crop: f64,
    pub aspect: f64,
    pub size: (u32, u32),
    pub center: (f64, f64),
    pub center_px: f64,
    pub center_spread_px: f64,
    pub corrections: Corrections,
    pub dist: Vec<DistFit>,
    pub tca: Vec<TcaFit>,
    pub vign: Vec<VignCurve>,
    /// Corrections the source has no data for.
    pub missing: Vec<&'static str>,
    pub notes: Vec<String>,
}

struct Grid {
    r: Vec<f64>,
    half_diag: f64,
}

fn grid(aspect: f64) -> Grid {
    let (nx, ny) = (61, 41);
    let mut r = Vec::with_capacity(nx * ny);
    for i in 0..nx {
        for j in 0..ny {
            let x = -aspect + 2.0 * aspect * i as f64 / (nx - 1) as f64;
            let y = -1.0 + 2.0 * j as f64 / (ny - 1) as f64;
            r.push(x.hypot(y));
        }
    }
    Grid { r, half_diag: aspect.hypot(1.0) }
}

/// Least squares: minimise sum (basis(r) . x - y(r))^2.
fn lstsq(rows: &[(Vec<f64>, f64)]) -> Vec<f64> {
    let n = rows[0].0.len();
    let mut m = vec![vec![0.0; n + 1]; n];
    for (b, y) in rows {
        for i in 0..n {
            for j in 0..n {
                m[i][j] += b[i] * b[j];
            }
            m[i][n] += b[i] * y;
        }
    }
    for c in 0..n {
        let p = (c..n).max_by(|&a, &b| m[a][c].abs().total_cmp(&m[b][c].abs())).unwrap();
        m.swap(c, p);
        if m[c][c].abs() < 1e-300 {
            continue;
        }
        for r in 0..n {
            if r != c {
                let f = m[r][c] / m[c][c];
                for k in c..=n {
                    m[r][k] -= f * m[c][k];
                }
            }
        }
    }
    (0..n).map(|i| if m[i][i].abs() < 1e-300 { 0.0 } else { m[i][n] / m[i][i] }).collect()
}

fn poly(c: &[f64; 3], r: f64) -> f64 {
    let r2 = r * r;
    r * (1.0 + r2 * (c[0] + r2 * (c[1] + r2 * c[2])))
}

fn evaluate(model: &'static str, terms: Vec<f64>, g: &Grid, px: f64, target: &dyn Fn(f64) -> f64, apply: &dyn Fn(&[f64], f64) -> f64) -> ModelFit {
    let (mut sum, mut max, mut at) = (0.0, 0.0, 0.0);
    for &r in &g.r {
        let e = (apply(&terms, r) - target(r)).abs() * px;
        sum += e * e;
        if e > max {
            max = e;
            at = r / g.half_diag;
        }
    }
    ModelFit { model, terms, rms_px: (sum / g.r.len() as f64).sqrt(), max_px: max, max_at: at }
}

/// Fits one model with the uniform zoom `lambda` chosen freely: the
/// Lensfun result at u is compared with the source at lambda * u (a zoom is
/// not an error; the apps' auto-scale absorbs it). Golden-section search on
/// the largest error.
fn fit_scaled(
    model: &'static str,
    g: &Grid,
    px: f64,
    t: &dyn Fn(f64) -> f64,
    lambda0: f64,
    basis: &dyn Fn(f64) -> Vec<f64>,
    offset: &dyn Fn(f64) -> f64,
    apply: &dyn Fn(&[f64], f64) -> f64,
) -> (ModelFit, f64) {
    let solve = |lambda: f64| {
        let q = |u: f64| t(lambda * u);
        let x = lstsq(&g.r.iter().map(|&u| (basis(u), q(u) - offset(u))).collect::<Vec<_>>());
        evaluate(model, x, g, px, &q, apply)
    };
    let (mut lo, mut hi) = (lambda0 * 0.97, lambda0 * 1.03);
    let phi = 0.618_033_988_749_894_9;
    let (mut a, mut b) = (hi - phi * (hi - lo), lo + phi * (hi - lo));
    let (mut fa, mut fb) = (solve(a).max_px, solve(b).max_px);
    for _ in 0..60 {
        if fa < fb {
            hi = b;
            b = a;
            fb = fa;
            a = hi - phi * (hi - lo);
            fa = solve(a).max_px;
        } else {
            lo = a;
            a = b;
            fa = fb;
            b = lo + phi * (hi - lo);
            fb = solve(b).max_px;
        }
    }
    let lambda = (lo + hi) / 2.0;
    let f = solve(lambda);
    // Never worse than the plain lambda0 fit.
    let f0 = solve(lambda0);
    if f0.max_px <= f.max_px { (f0, lambda0) } else { (f, lambda) }
}

pub fn fit_distortion(d: &DistCurve, g_aspect: f64, px: f64) -> DistFit {
    let g = grid(g_aspect);
    let t = |r: f64| poly(&d.c, r);
    // Starting zoom: T(lambda) = 1, where models with d(1) = 1 meet the curve.
    let mut lambda0 = 1.0;
    for _ in 0..50 {
        let r2 = lambda0 * lambda0;
        let dt = 1.0 + r2 * (3.0 * d.c[0] + r2 * (5.0 * d.c[1] + r2 * 7.0 * d.c[2]));
        lambda0 -= (t(lambda0) - 1.0) / dt;
    }
    let ptlens = fit_scaled(
        "ptlens",
        &g,
        px,
        &t,
        lambda0,
        &|u| vec![u * (u.powi(3) - 1.0), u * (u * u - 1.0), u * (u - 1.0)],
        &|u| u,
        &|x, u| u * (x[0] * u.powi(3) + x[1] * u * u + x[2] * u + 1.0 - x[0] - x[1] - x[2]),
    );
    let poly3 = fit_scaled("poly3", &g, px, &t, lambda0, &|u| vec![u * (u * u - 1.0)], &|u| u, &|x, u| u * (1.0 - x[0] + x[0] * u * u));
    // poly5 has no fixed point, so its zoom is a true free parameter: d = lambda u (1 + ...),
    // written as (u + k1 u^3 + k2 u^5) after absorbing lambda into the target.
    let poly5 = fit_scaled("poly5", &g, px, &t, 1.0, &|u| vec![u.powi(3), u.powi(5)], &|u| u, &|x, u| u * (1.0 + x[0] * u * u + x[1] * u.powi(4)));
    let mut all = vec![ptlens, poly5, poly3];
    // Lowest max error wins; ptlens (Lensfun's usual model) on near-ties.
    let bias = |i: usize| if i == 0 { 0.005 } else { 0.0 };
    let best_i = (0..all.len()).min_by(|&a, &b| (all[a].0.max_px - bias(a)).total_cmp(&(all[b].0.max_px - bias(b)))).unwrap();
    let (best, scale) = all.remove(best_i);
    let correction_px = g.r.iter().map(|&r| (t(r) - r).abs()).fold(0.0, f64::max) * px;
    let half_diag = g.half_diag;
    DistFit {
        focal: d.focal,
        scale,
        best,
        others: all.into_iter().map(|x| x.0).collect(),
        correction_px,
        tangential_px: d.tangential * half_diag * half_diag * px,
    }
}

/// TCA maps green's source position to the channel's source position; both
/// are source-image coordinates, so the distortion scale does not apply.
pub fn fit_tca(c: &TcaCurve, g_aspect: f64, px: f64) -> TcaFit {
    let g = grid(g_aspect);
    let ch = |k: &Chan| {
        let target = |u: f64| k.scale * poly(&k.c, u);
        let x = lstsq(&g.r.iter().map(|&u| (vec![u, u * u, u.powi(3)], target(u))).collect::<Vec<_>>());
        evaluate("poly3", x, &g, px, &target, &|x, u| u * (x[0] + x[1] * u + x[2] * u * u))
    };
    let corr = |k: &Chan| g.r.iter().map(|&u| (k.scale * poly(&k.c, u) - u).abs()).fold(0.0, f64::max) * px;
    TcaFit { focal: c.focal, red: ch(&c.red), blue: ch(&c.blue), correction_px: corr(&c.red).max(corr(&c.blue)) }
}

pub fn fit(c: &Curves, corrections: Corrections, size: (u32, u32)) -> FitReport {
    let px = size.0.min(size.1) as f64 / 2.0;
    let dist: Vec<DistFit> = if corrections.distortion {
        c.dist.iter().map(|d| fit_distortion(d, c.aspect, px)).collect()
    } else {
        Vec::new()
    };
    let tca = if corrections.tca { c.tca.iter().map(|t| fit_tca(t, c.aspect, px)).collect() } else { Vec::new() };
    let mut missing = Vec::new();
    if corrections.distortion && c.dist.is_empty() {
        missing.push("distortion");
    }
    if corrections.tca && c.tca.is_empty() {
        missing.push("tca");
    }
    if corrections.vignetting && c.vign.is_empty() {
        missing.push("vignetting");
    }
    FitReport {
        source: c.source,
        file: c.file.clone(),
        merged: c.merged.clone(),
        maker: c.maker.clone(),
        model: c.model.clone(),
        names: c.names.clone(),
        exif_names: c.exif_names.clone(),
        crop: c.crop,
        aspect: c.aspect,
        size,
        center: c.center,
        center_px: c.center.0.hypot(c.center.1) * px,
        center_spread_px: c.center_spread * px,
        corrections,
        dist: if corrections.distortion { dist } else { Vec::new() },
        tca,
        vign: if corrections.vignetting { c.vign.clone() } else { Vec::new() },
        missing,
        notes: c.notes.clone(),
    }
}

/// Largest difference between two sources' distortion curves, per common
/// focal length, in pixels (before any fitting).
pub fn compare_sources(a: &Curves, b: &Curves, size: (u32, u32)) -> Vec<(f64, f64)> {
    let px = size.0.min(size.1) as f64 / 2.0;
    let g = grid(a.aspect);
    a.dist
        .iter()
        .filter_map(|da| {
            let db = b.dist.iter().find(|d| fkey(d.focal) == fkey(da.focal))?;
            Some((da.focal, g.r.iter().map(|&r| (poly(&da.c, r) - poly(&db.c, r)).abs()).fold(0.0, f64::max) * px))
        })
        .collect()
}

// ---------- format 1 output ----------

/// A number with ~8 significant digits, as Lensfun's own files write them.
pub fn num(x: f64) -> String {
    if x == 0.0 || !x.is_finite() {
        return "0".into();
    }
    let digits = (7 - x.abs().log10().floor() as i32).clamp(0, 14) as usize;
    let s = format!("{x:.digits$}");
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
    if s == "-0" { "0".into() } else { s }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The `<calibration>` block (format 1 models only).
pub fn calibration_v1(r: &FitReport) -> String {
    let mut o = String::from("    <calibration>\n");
    for d in &r.dist {
        let t = &d.best.terms;
        let attrs = match d.best.model {
            "ptlens" => format!("a=\"{}\" b=\"{}\" c=\"{}\"", num(t[0]), num(t[1]), num(t[2])),
            "poly3" => format!("k1=\"{}\"", num(t[0])),
            _ => format!("k1=\"{}\" k2=\"{}\"", num(t[0]), num(t[1])),
        };
        o += &format!("      <distortion model=\"{}\" focal=\"{}\" {attrs} />\n", d.best.model, num(d.focal));
    }
    for t in &r.tca {
        let (a, b) = (&t.red.terms, &t.blue.terms);
        o += &format!(
            "      <tca model=\"poly3\" focal=\"{}\" vr=\"{}\" vb=\"{}\" cr=\"{}\" cb=\"{}\" br=\"{}\" bb=\"{}\" />\n",
            num(t.focal), num(a[0]), num(b[0]), num(a[1]), num(b[1]), num(a[2]), num(b[2])
        );
    }
    for v in &r.vign {
        o += &format!(
            "      <vignetting model=\"pa\" focal=\"{}\" aperture=\"{}\" distance=\"{}\" k1=\"{}\" k2=\"{}\" k3=\"{}\" />\n",
            num(v.focal), num(v.aperture), num(v.distance), num(v.k[0]), num(v.k[1]), num(v.k[2])
        );
    }
    o + "    </calibration>\n"
}

/// One `<lens>` in format 1. `model` is the primary (EXIF) name; the other
/// names become `lang="en"` models (Lensfun matches on every one of them).
pub fn lens_v1(r: &FitReport, maker: &str, model: &str, mount: &str) -> String {
    let mut o = String::from("  <lens>\n");
    o += &format!("    <maker>{}</maker>\n    <model>{}</model>\n", esc(maker), esc(model));
    let mut seen = vec![model.to_string()];
    for n in std::iter::once(&r.model).chain(r.names.iter()) {
        if !n.is_empty() && !seen.contains(n) {
            seen.push(n.clone());
            o += &format!("    <model lang=\"en\">{}</model>\n", esc(n));
        }
    }
    o += &format!("    <mount>{}</mount>\n    <cropfactor>{}</cropfactor>\n", esc(mount), num(r.crop));
    if (r.aspect - 1.5).abs() > 1e-3 {
        o += &format!("    <aspect-ratio>{}</aspect-ratio>\n", num(r.aspect));
    }
    if r.center_px >= 0.5 {
        o += &format!("    <center x=\"{}\" y=\"{}\" />\n", num(r.center.0), num(r.center.1));
    }
    o += &calibration_v1(r);
    o + "  </lens>\n"
}

pub fn file_v1(lenses: &[String]) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!-- Generated by Lensfun Manager {} - format 1 for Lensfun 0.3.x -->\n<lensdatabase version=\"1\">\n{}</lensdatabase>\n",
        env!("CARGO_PKG_VERSION"),
        lenses.concat()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ptlens_eval(x: &[f64], u: f64) -> f64 {
        u * (x[0] * u.powi(3) + x[1] * u * u + x[2] * u + 1.0 - x[0] - x[1] - x[2])
    }

    #[test]
    fn exact_poly5_curve_is_recovered() {
        let d = DistCurve { focal: 50.0, c: [0.01, -0.002, 0.0], tangential: 0.0 };
        let f = fit_distortion(&d, 1.5, 2600.0);
        let p5 = std::iter::once(&f.best).chain(f.others.iter()).find(|m| m.model == "poly5").unwrap();
        assert!((p5.terms[0] - 0.01).abs() < 1e-9 && (p5.terms[1] + 0.002).abs() < 1e-9);
        assert!(p5.max_px < 1e-6);
    }

    #[test]
    fn ptlens_curve_is_recovered_up_to_scale() {
        // A pure ptlens curve rewritten as T(r) = r * poly(r) is not a
        // polynomial in r^2, so build the target from ptlens directly.
        let x = [0.002, -0.01, 0.004];
        let g = grid(1.5);
        let rows: Vec<_> = g.r.iter().map(|&u| (vec![u * (u.powi(3) - 1.0), u * (u * u - 1.0), u * (u - 1.0)], ptlens_eval(&x, u) - u)).collect();
        let got = lstsq(&rows);
        for i in 0..3 {
            assert!((got[i] - x[i]).abs() < 1e-9, "{got:?}");
        }
    }

    #[test]
    fn summilux_lcp_scale_matches_phase_a() {
        // M10-R, 50 mm, no FocalLengthX: s = 1 / (2 * 1.5 * 50/35).
        let p = lcp::LcpProfile {
            path: "t".into(),
            make: "Leica Camera AG".into(),
            camera: None,
            lens: "Leica Summilux-M 50mm f/1.4 ASPH.".into(),
            lens_pretty: String::new(),
            alternate_names: vec!["Summilux-M 1:1.4/50 ASPH.".into()],
            raw: true,
            crop: 1.0,
            image_size: None,
            entries: vec![lcp::LcpEntry {
                focal: 50.0,
                focal_from_name: false,
                aperture: Some(8.0),
                distance: Some(1000.0),
                fisheye: false,
                dist: Some(lcp::Radial { fx: None, cx: 0.5, cy: 0.5, k: [0.003586, 0.067574, 0.267957, 0.0, 0.0], scale: 1.0 }),
                tca: None,
                vign: None,
            }],
            warnings: vec![],
        };
        let c = from_lcp(&p);
        let s: f64 = 1.0 / (2.0 * 1.5 * 50.0 / 35.0);
        assert!((c.dist[0].c[0] - 0.003586 * s * s).abs() < 1e-15);
        // Phase A measured 6.05 px at the outermost dot of a 3000x2000
        // render: (50, 50), i.e. 1450 x 950 px from the centre.
        let r_dot = 1450f64.hypot(950.0) / 1000.0;
        let mut u = r_dot; // corrected radius whose source point is the dot
        for _ in 0..30 {
            u -= poly(&c.dist[0].c, u) - r_dot;
        }
        let shift = (r_dot - u) * 1000.0;
        assert!((shift - 6.05).abs() < 0.05, "{shift}");
        let r = fit(&c, Corrections::default(), (3000, 2000));
        assert_eq!(r.missing, vec!["tca", "vignetting"]);
        let xml = file_v1(&[lens_v1(&r, "Leica", "Summilux-M 1:1.4/50 ASPH.", "Leica M")]);
        assert!(xml.contains("<lensdatabase version=\"1\">") && xml.contains("<distortion model=\"") && xml.contains("focal=\"50\""));
        assert!(r.dist[0].best.max_px < 0.2, "{}", r.dist[0].best.max_px);
        assert!(xml.contains("<model lang=\"en\">Leica Summilux-M 50mm f/1.4 ASPH.</model>"));
    }

    #[test]
    fn acm_xml_uses_lensfun_scale_and_fixes_apex_apertures() {
        let x = r#"<lensdatabase version="2"><lens><maker>Leica</maker><model>Summilux-M 50mm f/1.4 Asph.</model><mount>Leica M</mount><cropfactor>1</cropfactor>
<calibration><distortion focal="50" model="acm" k1="0.003586" k2="0.067574" k3="0.267957"/>
<vignetting focal="50" model="acm" aperture="2.970854" distance="1000" alpha1="-0.5"/></calibration></lens></lensdatabase>"#;
        let c = &from_lensfun_xml_str(x, "t").unwrap()[0];
        let s = FF_DIAG / (2.0 * 50.0 * 1.5f64.hypot(1.0));
        assert!((s - 12.0 / 50.0).abs() < 1e-12);
        assert!((c.dist[0].c[0] - 0.003586 * s * s).abs() < 1e-15);
        assert_eq!(c.vign[0].aperture, 2.8);
        assert!(c.notes.iter().any(|n| n.contains("APEX")));
    }

    #[test]
    fn numbers_print_like_lensfun() {
        assert_eq!(num(0.00349), "0.00349");
        assert_eq!(num(-1.25e-5), "-0.0000125");
        assert_eq!(num(50.0), "50");
        assert_eq!(num(1.0000960001), "1.000096");
    }
}
