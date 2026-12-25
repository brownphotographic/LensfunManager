//! Front-end-neutral "fit" command: read LCP files and/or a Lensfun v2 XML,
//! fit format-1 models, and report. Read-only except for `--emit`, which
//! the caller writes wherever it chooses.

use crate::fit::{self, Corrections, Curves, FitReport};
use crate::lcp;
use serde::Serialize;
use std::fmt::Write;
use std::path::{Path, PathBuf};

pub const DEFAULT_SIZE: (u32, u32) = (6000, 4000);

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum SourceChoice {
    #[default]
    Lcp,
    Xml,
    Both,
}

#[derive(Debug, Clone, Default)]
pub struct ConvertInput {
    /// LCP files under this folder are skipped (the library's own copies).
    pub exclude: Option<PathBuf>,
    /// LCP files or folders (searched recursively for *.lcp).
    pub lcp: Vec<PathBuf>,
    pub xml: Option<PathBuf>,
    pub source: SourceChoice,
    /// Only lenses whose name contains this (case-insensitive).
    pub lens_filter: Option<String>,
    pub corrections: Option<Corrections>,
    /// Image size for pixel errors; default: the LCP's own, else 6000x4000.
    pub size: Option<(u32, u32)>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LensResult {
    pub name: String,
    pub lcp: Option<FitReport>,
    pub xml: Option<FitReport>,
    /// Per focal: largest difference between the LCP and XML curves (px).
    pub source_diff: Vec<(f64, f64)>,
    /// Which one --emit uses.
    pub primary: Option<crate::fit::SourceKind>,
}

impl LensResult {
    pub fn primary_report(&self) -> Option<&FitReport> {
        match self.primary {
            Some(crate::fit::SourceKind::Xml) => self.xml.as_ref(),
            _ => self.lcp.as_ref().or(self.xml.as_ref()),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ConvertReport {
    pub source: SourceChoice,
    pub corrections: Corrections,
    pub results: Vec<LensResult>,
    pub errors: Vec<String>,
}

pub fn collect_lcps(paths: &[PathBuf]) -> Vec<PathBuf> {
    fn walk(p: &Path, out: &mut Vec<PathBuf>) {
        if p.is_dir() {
            let mut v: Vec<PathBuf> = std::fs::read_dir(p).map(|r| r.flatten().map(|e| e.path()).collect()).unwrap_or_default();
            v.sort();
            for c in v {
                walk(&c, out);
            }
        } else if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lcp")) {
            out.push(p.to_path_buf());
        }
    }
    let mut out = Vec::new();
    for p in paths {
        if p.is_file() {
            out.push(p.clone());
        } else {
            walk(p, &mut out);
        }
    }
    out
}

fn tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut digit = None;
    for ch in s.to_lowercase().chars() {
        let is_d = ch.is_ascii_digit();
        if ch.is_alphanumeric() {
            if digit.is_some_and(|d| d != is_d) && !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            cur.push(ch);
            digit = Some(is_d);
        } else if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out.retain(|t| !["leica", "camera", "ag", "mm", "f", "raw", "adobe"].contains(&t.as_str()));
    out.sort();
    out.dedup();
    out
}

/// 0..1 name similarity; 0 when a distinguishing word differs.
pub fn similarity(a: &str, b: &str) -> f64 {
    let (x, y) = (tokens(a), tokens(b));
    if x.is_empty() || y.is_empty() {
        return 0.0;
    }
    // A distinguishing word in only one name ("apo", "noctilux") means a
    // different lens, however similar the rest.
    let word = |t: &String| t.len() >= 3 && t.chars().all(char::is_alphabetic) && !["asph", "aspherical"].contains(&t.as_str());
    if x.iter().filter(|t| word(t)).any(|t| !y.contains(t)) || y.iter().filter(|t| word(t)).any(|t| !x.contains(t)) {
        return 0.0;
    }
    let inter = x.iter().filter(|t| y.contains(t)).count() as f64;
    inter / (x.len() + y.len()) as f64 * 2.0
}

/// Best XML lens for an LCP profile, by name and shared focal lengths.
fn match_xml<'a>(c: &Curves, xml: &'a [Curves]) -> Option<&'a Curves> {
    let names: Vec<&str> = std::iter::once(c.model.as_str()).chain(c.names.iter().map(String::as_str)).collect();
    xml.iter()
        .map(|x| {
            let xn: Vec<&str> = std::iter::once(x.model.as_str()).chain(x.names.iter().map(String::as_str)).collect();
            let s = names.iter().flat_map(|a| xn.iter().map(move |b| similarity(a, b))).fold(0.0, f64::max);
            let shares_focal = c.dist.iter().any(|d| x.dist.iter().any(|e| (d.focal - e.focal).abs() < 0.01));
            (x, if shares_focal { s } else { 0.0 })
        })
        .filter(|(_, s)| *s >= 0.75)
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(x, _)| x)
}

pub fn run(input: &ConvertInput) -> ConvertReport {
    let corrections = input.corrections.unwrap_or_default();
    let mut errors = Vec::new();
    let filter = input.lens_filter.as_ref().map(|f| f.to_lowercase());
    let keep = |c: &Curves| {
        filter.as_ref().is_none_or(|f| std::iter::once(&c.model).chain(c.names.iter()).any(|n| n.to_lowercase().contains(f.as_str())))
    };
    let xml: Vec<Curves> = match (&input.xml, input.source) {
        (Some(p), SourceChoice::Xml | SourceChoice::Both) => match fit::from_lensfun_xml(&p.display().to_string()) {
            Ok(v) => v,
            Err(e) => {
                errors.push(e);
                Vec::new()
            }
        },
        (None, SourceChoice::Xml | SourceChoice::Both) => {
            errors.push("an XML source needs --xml FILE".into());
            Vec::new()
        }
        _ => Vec::new(),
    };
    let mut results = Vec::new();
    let size_for = |p: Option<(u32, u32)>| input.size.or(p).unwrap_or(DEFAULT_SIZE);
    if input.source == SourceChoice::Xml {
        for c in xml.iter().filter(|c| keep(c)) {
            results.push(LensResult {
                name: c.model.clone(),
                lcp: None,
                xml: Some(fit::fit(c, corrections, size_for(None))),
                source_diff: Vec::new(),
                primary: Some(fit::SourceKind::Xml),
            });
        }
    } else {
        if input.lcp.is_empty() {
            errors.push("an LCP source needs --lcp FILE|FOLDER".into());
        }
        // Parse all, then merge files that are the same lens (zooms that
        // Adobe profiled one focal length per file).
        let mut lenses: Vec<(fit::Curves, String, (u32, u32))> = Vec::new();
        for path in collect_lcps(&input.lcp).into_iter().filter(|p| input.exclude.as_ref().is_none_or(|x| !p.starts_with(x))) {
            let prof = match lcp::parse(&path) {
                Ok(p) => p,
                Err(e) => {
                    errors.push(format!("{}: {e}", path.display()));
                    continue;
                }
            };
            let c = fit::from_lcp(&prof);
            if !keep(&c) {
                continue;
            }
            // Same folder too: Adobe files third-party lenses per mount
            // (Voigtlander/Leica, Voigtlander/Sony) under identical names.
            let dir_of = |f: &str| Path::new(f).parent().map(Path::to_path_buf);
            let same = |a: &fit::Curves| {
                a.maker.eq_ignore_ascii_case(&c.maker)
                    && a.model.eq_ignore_ascii_case(&c.model)
                    && (a.crop - c.crop).abs() < 0.01
                    && (a.aspect - c.aspect).abs() < 0.01
                    && dir_of(&a.file) == dir_of(&c.file)
            };
            match lenses.iter_mut().find(|(a, _, _)| same(a)) {
                Some((a, _, _)) => {
                    // Keep the file with the most focal lengths as the base.
                    if c.dist.len() > a.dist.len() {
                        let mut c2 = c.clone();
                        c2.merged = std::iter::once(a.file.clone()).chain(a.merged.iter().cloned()).collect();
                        fit::merge_curves(&mut c2, a);
                        *a = c2;
                    } else {
                        a.merged.push(c.file.clone());
                        fit::merge_curves(a, &c);
                    }
                }
                None => lenses.push((c, fit::zoom_base(prof.display_name()), size_for(prof.image_size))),
            }
        }
        for (c, name, size) in &lenses {
            let x = (input.source == SourceChoice::Both).then(|| match_xml(c, &xml)).flatten();
            results.push(LensResult {
                name: name.clone(),
                source_diff: x.map(|x| fit::compare_sources(c, x, *size)).unwrap_or_default(),
                xml: x.map(|x| fit::fit(x, corrections, *size)),
                lcp: Some(fit::fit(c, corrections, *size)),
                primary: Some(fit::SourceKind::Lcp),
            });
        }
    }
    ConvertReport { source: input.source, corrections, results, errors }
}

fn worst(r: &FitReport) -> Option<&fit::DistFit> {
    r.dist.iter().max_by(|a, b| a.best.max_px.total_cmp(&b.best.max_px))
}

fn tca_worst(r: &FitReport) -> Option<f64> {
    r.tca.iter().map(|t| t.red.max_px.max(t.blue.max_px)).max_by(f64::total_cmp)
}

fn f2(v: f64) -> String {
    if v < 0.005 { "<0.01".into() } else { format!("{v:.2}") }
}

fn detail(o: &mut String, label: &str, r: &FitReport) {
    let _ = writeln!(o, "  {label}: {}  ({} x {} px)", r.file, r.size.0, r.size.1);
    if !r.dist.is_empty() {
        let _ = writeln!(o, "    distortion   focal  model   max px  rms px  (correction up to)  alternatives (max px)");
        for d in &r.dist {
            let alt: Vec<String> = d.others.iter().map(|m| format!("{} {}", m.model, f2(m.max_px))).collect();
            let _ = writeln!(
                o,
                "                 {:>5}  {:<7} {:>6}  {:>6}  ({:>6} px)        {}{}",
                fit::num(d.focal),
                d.best.model,
                f2(d.best.max_px),
                f2(d.best.rms_px),
                format!("{:.1}", d.correction_px),
                alt.join(", "),
                if d.tangential_px >= 0.1 { format!("  tangential ~{:.2} px not representable", d.tangential_px) } else { String::new() }
            );
        }
        if let Some(d) = r.dist.iter().find(|d| (d.scale - 1.0).abs() > 1e-6) {
            let _ = writeln!(o, "                 (the fitted model's frame is zoomed {:+.3}% against the source at {} mm - uniform, so auto-scale absorbs it; errors are measured after it)", (1.0 / d.scale - 1.0) * 100.0, fit::num(d.focal));
        }
    }
    if !r.tca.is_empty() {
        let w = tca_worst(r).unwrap_or(0.0);
        let c = r.tca.iter().map(|t| t.correction_px).fold(0.0, f64::max);
        let _ = writeln!(o, "    TCA          {} focal(s), poly3, worst max error {} px (correction up to {:.2} px)", r.tca.len(), f2(w), c);
    }
    if !r.vign.is_empty() {
        let _ = writeln!(o, "    vignetting   {} entries, pa - exact conversion (no fitting error)", r.vign.len());
    }
    if r.center_px >= 0.5 {
        let _ = writeln!(o, "    centre       optical centre offset {:.1} px (written as <center>){}", r.center_px, if r.center_spread_px >= 0.5 { format!("; varies by {:.1} px across focals - averaged", r.center_spread_px) } else { String::new() });
    }
    if !r.missing.is_empty() {
        let _ = writeln!(o, "    not in source: {}", r.missing.join(", "));
    }
    for n in &r.notes {
        let _ = writeln!(o, "    note: {n}");
    }
}

pub fn text(rep: &ConvertReport) -> String {
    let mut o = String::new();
    let c = rep.corrections;
    let sel: Vec<&str> = [(c.distortion, "distortion"), (c.tca, "TCA"), (c.vignetting, "vignetting")].iter().filter(|x| x.0).map(|x| x.1).collect();
    let src = match rep.source {
        SourceChoice::Lcp => "Adobe LCP (applied as ART/RawTherapee do)",
        SourceChoice::Xml => "Lensfun v2 acm XML (applied as Lensfun >=0.3.95 does)",
        SourceChoice::Both => "Adobe LCP, compared with the Lensfun v2 acm XML",
    };
    let _ = writeln!(o, "Lensfun Manager fit {}\n\nsource      : {src}\ncorrections : {}\ntarget      : Lensfun format 1 (0.3.x): ptlens/poly5/poly3 distortion, poly3 TCA, pa vignetting\nerrors are the largest/RMS distance, in pixels, between where the source and the fitted model put a point, over the whole frame\n", env!("CARGO_PKG_VERSION"), sel.join(", "));
    for r in &rep.results {
        let _ = writeln!(o, "━━ {} ━━", r.name);
        if let Some(l) = &r.lcp {
            if !l.names.is_empty() {
                let _ = writeln!(o, "  names in the profile: {}", l.names.join(" | "));
            }
            detail(&mut o, "from LCP", l);
        }
        if let Some(x) = &r.xml {
            detail(&mut o, if r.lcp.is_some() { "from XML" } else { "from" }, x);
        }
        if r.lcp.is_some() && rep.source == SourceChoice::Both {
            if r.xml.is_none() {
                let _ = writeln!(o, "  XML: no matching lens found");
            } else if !r.source_diff.is_empty() {
                let w = r.source_diff.iter().map(|d| d.1).fold(0.0, f64::max);
                let _ = writeln!(o, "  LCP vs XML curves differ by up to {} px{}", f2(w), if w >= 0.1 { " - the XML (as Lensfun >=0.3.95 reads acm) does not match how ART/RT apply the LCP" } else { "" });
            }
        }
        o.push('\n');
    }
    if rep.results.len() > 1 {
        let _ = writeln!(o, "SUMMARY ({} lenses)\n  {:<52} {:>6} {:>8} {:>8} {:>6}", rep.results.len(), "lens", "focals", "dist px", "TCA px", "vign");
        for r in &rep.results {
            let Some(p) = r.primary_report() else { continue };
            let d = worst(p).map(|d| format!("{} {}", f2(d.best.max_px), d.best.model)).unwrap_or_else(|| "-".into());
            let t = tca_worst(p).map(f2).unwrap_or_else(|| "-".into());
            let name: String = r.name.chars().take(52).collect();
            let _ = writeln!(o, "  {:<52} {:>6} {:>8} {:>8} {:>6}", name, p.dist.len().max(p.tca.len()), d, t, p.vign.len());
        }
    }
    for e in &rep.errors {
        let _ = writeln!(o, "error: {e}");
    }
    o
}

#[cfg(test)]
mod tests {
    /// An R zoom profiled one focal length per file, with no stCamera:Lens.
    fn r_zoom(focal: u32, k1: f64) -> String {
        format!(
            r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="r"><rdf:Description xmlns:photoshop="p" xmlns:stCamera="c">
<photoshop:CameraProfiles><rdf:Seq><rdf:li><rdf:Description stCamera:Make="Leica Camera AG" stCamera:CameraRawProfile="True"
 stCamera:LensPrettyName="Leica VARIO-ELMAR-R 35-70 mm f/4, {focal} mm" stCamera:SensorFormatFactor="1"
 stCamera:FocalLength="{focal}" stCamera:FocusDistance="10000" stCamera:ApertureValue="6">
<stCamera:PerspectiveModel stCamera:Version="2" stCamera:RadialDistortParam1="{k1}" stCamera:RadialDistortParam2="0" stCamera:RadialDistortParam3="0"/>
</rdf:Description></rdf:li></rdf:Seq></photoshop:CameraProfiles></rdf:Description></rdf:RDF></x:xmpmeta>"#
        )
    }

    #[test]
    fn per_focal_files_merge_into_one_named_lens() {
        let d = tempfile::tempdir().unwrap();
        for (f, k) in [(35, -0.02), (50, -0.01), (70, 0.005)] {
            std::fs::write(d.path().join(format!("r{f}.lcp")), r_zoom(f, k)).unwrap();
        }
        let r = run(&ConvertInput { lcp: vec![d.path().to_path_buf()], xml: None, source: SourceChoice::Lcp, lens_filter: None, corrections: None, size: Some((6000, 4000)), exclude: None });
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert_eq!(r.results.len(), 1, "one lens, not three");
        let l = r.results[0].lcp.as_ref().unwrap();
        assert_eq!(l.model, "Leica VARIO-ELMAR-R 35-70 mm f/4", "name from LensPrettyName, per-focal suffix dropped");
        assert_eq!(l.dist.iter().map(|d| d.focal as u32).collect::<Vec<_>>(), vec![35, 50, 70]);
        assert_eq!(l.merged.len(), 2);
    }

    #[test]
    fn zoom_suffix() {
        assert_eq!(fit::zoom_base("Tri-Elmar-M 1:4/16-18-21 ASPH., 16 mm"), "Tri-Elmar-M 1:4/16-18-21 ASPH.");
        assert_eq!(fit::zoom_base("Leica S HC 3,5-4,5/50-110"), "Leica S HC 3,5-4,5/50-110");
        assert_eq!(fit::zoom_base("Summilux-M 1:1.4/50 ASPH."), "Summilux-M 1:1.4/50 ASPH.");
    }

    use super::*;

    #[test]
    fn name_similarity_pairs_converter_names() {
        assert!(similarity("Leica Summilux-M 50mm f/1.4 ASPH.", "Summilux-M 50mm f/1.4 Asph.") >= 0.75);
        assert!(similarity("Leica Summilux-M 50mm f/1.4 ASPH.", "Summicron-M 50mm f/2") < 0.75);
        assert_eq!(similarity("Leica APO-SUMMICRON-M 35mm f/2 ASPH.", "Summicron-M 35mm f/2 Asph."), 0.0);
    }
}
