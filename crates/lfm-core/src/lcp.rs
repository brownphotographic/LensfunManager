//! Adobe Lens Correction Profile (LCP) reader.
//!
//! Semantics follow ART's LCP code (`src/engine/lcp.cc`), which Phase A
//! verified by rendering. See the README section "Adobe LCP vs Lensfun
//! coordinates":
//! - radius r = d / fx, with fx = FocalLengthX * max(W, H) px, or, when
//!   FocalLengthX is absent, fx = (f * SensorFormatFactor / 35) * max(W, H);
//! - centre ImageX/YCenter in fractions of width/height (default 0.5);
//! - `ApertureValue` is APEX (f-number N = 2^(AV/2));
//! - colour-fringing models sit inside the perspective model.

use crate::xmldom::{self, Node};
use serde::Serialize;
use std::path::Path;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Radial {
    /// FocalLengthX in units of max(W, H), if the file gives it.
    pub fx: Option<f64>,
    pub cx: f64,
    pub cy: f64,
    /// RadialDistortParam1..3 (or VignetteModelParam1..3), then the two
    /// tangential terms (RadialDistortParam4/5 or TangentialDistortParam1/2).
    pub k: [f64; 5],
    /// ScaleFactor (colour models only; 1 otherwise).
    pub scale: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Tca {
    pub green: Option<Radial>,
    pub red: Radial,
    pub blue: Radial,
}

#[derive(Debug, Clone, Serialize)]
pub struct LcpEntry {
    pub focal: f64,
    /// The entry had no FocalLength; it was taken from the lens name.
    pub focal_from_name: bool,
    /// f-number (converted from APEX).
    pub aperture: Option<f64>,
    /// Metres; Adobe's 10000 means infinity.
    pub distance: Option<f64>,
    pub fisheye: bool,
    pub dist: Option<Radial>,
    pub tca: Option<Tca>,
    pub vign: Option<Radial>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LcpProfile {
    pub path: String,
    pub make: String,
    /// Camera model the profile was made for, if specific.
    pub camera: Option<String>,
    /// `stCamera:Lens`: the EXIF-style lens name Adobe matches on.
    pub lens: String,
    pub lens_pretty: String,
    /// `stCamera:AlternateLensNames`: more EXIF spellings of the same lens.
    pub alternate_names: Vec<String>,
    pub raw: bool,
    pub crop: f64,
    /// ImageWidth x ImageLength, when the file states it.
    pub image_size: Option<(u32, u32)>,
    pub entries: Vec<LcpEntry>,
    pub warnings: Vec<String>,
}

impl LcpProfile {
    /// Long / short side of the calibration sensor (3:2 unless stated).
    pub fn aspect(&self) -> f64 {
        match self.image_size {
            Some((w, h)) if w > 0 && h > 0 => (w.max(h) as f64) / (w.min(h) as f64),
            _ => 1.5,
        }
    }

    pub fn display_name(&self) -> &str {
        if self.lens_pretty.is_empty() { &self.lens } else { &self.lens_pretty }
    }
}

pub fn apex_to_fnumber(av: f64) -> f64 {
    let n = 2f64.powf(av / 2.0);
    (n * 100.0).round() / 100.0
}

fn num(f: &std::collections::BTreeMap<String, String>, k: &str) -> Option<f64> {
    f.get(k).and_then(|v| v.trim().parse().ok())
}

fn radial(n: &Node, vignette: bool) -> Radial {
    let f = n.fields();
    let p = |i: usize| {
        let key = if vignette { format!("VignetteModelParam{i}") } else { format!("RadialDistortParam{i}") };
        num(&f, &key).unwrap_or(0.0)
    };
    let t = |a: &str, b: &str| num(&f, a).or_else(|| num(&f, b)).unwrap_or(0.0);
    Radial {
        fx: num(&f, "FocalLengthX"),
        cx: num(&f, "ImageXCenter").unwrap_or(0.5),
        cy: num(&f, "ImageYCenter").unwrap_or(0.5),
        k: [p(1), p(2), p(3), t("RadialDistortParam4", "TangentialDistortParam1"), t("RadialDistortParam5", "TangentialDistortParam2")],
        scale: num(&f, "ScaleFactor").unwrap_or(1.0),
    }
}

/// Focal length from a lens name: "50 mm", "50mm", "1:1.4/50", "HC 3,5_35".
pub fn focal_from_name(name: &str) -> Option<f64> {
    let b = name.as_bytes();
    let read_num = |mut i: usize| -> Option<f64> {
        let s = i;
        while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
            i += 1;
        }
        name[s..i].parse().ok().filter(|v: &f64| *v > 0.0)
    };
    let lower = name.to_ascii_lowercase();
    for (p, _) in lower.match_indices("mm") {
        let mut s = p;
        while s > 0 && lower.as_bytes()[s - 1] == b' ' {
            s -= 1;
        }
        let e = s;
        while s > 0 && (b[s - 1].is_ascii_digit() || b[s - 1] == b'.') {
            s -= 1;
        }
        if s < e {
            if let Ok(v) = name[s..e].parse::<f64>() {
                return Some(v);
            }
        }
    }
    for sep in ['/', '_'] {
        if let Some(p) = name.rfind(sep) {
            if let Some(v) = read_num(p + 1) {
                return Some(v);
            }
        }
    }
    None
}

pub fn parse(path: &Path) -> Result<LcpProfile, String> {
    let src = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse_str(&src, &path.display().to_string())
}

pub fn parse_str(src: &str, path: &str) -> Result<LcpProfile, String> {
    let root = xmldom::parse(src)?;
    let profiles = root.find("CameraProfiles").ok_or("not an LCP file (no CameraProfiles)")?;
    let seq = profiles.find("Seq").ok_or("LCP has no profile list")?;
    let lis: Vec<&Node> = seq.children.iter().filter(|c| c.name == "li").collect();
    if lis.is_empty() {
        return Err("LCP has no calibration entries".into());
    }
    let first = lis[0].fields();
    let s = |k: &str| first.get(k).cloned().unwrap_or_default();
    let mut prof = LcpProfile {
        path: path.to_string(),
        make: s("Make"),
        camera: first.get("Model").cloned().filter(|v| !v.is_empty()),
        lens: s("Lens"),
        lens_pretty: s("LensPrettyName"),
        alternate_names: Vec::new(),
        raw: s("CameraRawProfile").eq_ignore_ascii_case("true"),
        crop: num(&first, "SensorFormatFactor").unwrap_or(1.0),
        image_size: match (num(&first, "ImageWidth"), num(&first, "ImageLength")) {
            (Some(w), Some(h)) => Some((w as u32, h as u32)),
            _ => None,
        },
        entries: Vec::new(),
        warnings: Vec::new(),
    };
    if let Some(alt) = lis[0].find("AlternateLensNames") {
        let mut names = Vec::new();
        alt.find_all("li", &mut names);
        prof.alternate_names = names.iter().map(|n| n.text.trim().to_string()).filter(|t| !t.is_empty()).collect();
    }
    let name_focal = focal_from_name(&prof.lens).or_else(|| focal_from_name(&prof.lens_pretty));
    for li in lis {
        let f = li.fields();
        let (focal, from_name) = match num(&f, "FocalLength") {
            Some(v) => (v, false),
            None => match name_focal {
                Some(v) => (v, true),
                None => {
                    prof.warnings.push(format!("line {}: entry has no focal length and none is in the lens name - skipped", li.line));
                    continue;
                }
            },
        };
        let persp = li.find("PerspectiveModel");
        let fish = li.find("FisheyeModel");
        let model = persp.or(fish);
        let tca = model.and_then(|m| {
            let (r, b) = (m.find("ChromaticRedGreenModel")?, m.find("ChromaticBlueGreenModel")?);
            Some(Tca { green: m.find("ChromaticGreenModel").map(|g| radial(g, false)), red: radial(r, false), blue: radial(b, false) })
        });
        prof.entries.push(LcpEntry {
            focal,
            focal_from_name: from_name,
            aperture: num(&f, "ApertureValue").map(apex_to_fnumber),
            distance: num(&f, "FocusDistance").map(|d| if d >= 10000.0 { 1000.0 } else { d }),
            fisheye: fish.is_some() && persp.is_none(),
            dist: model.map(|m| radial(m, false)),
            tca,
            vign: model.and_then(|m| m.find("VignetteModel")).map(|v| radial(v, true)),
        });
    }
    if prof.entries.iter().any(|e| e.focal_from_name) {
        prof.warnings.push(format!("focal length not stated in the file; {} mm taken from the lens name", name_focal.unwrap_or(0.0)));
    }
    Ok(prof)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUMMILUX: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="r"><rdf:Description xmlns:photoshop="p" xmlns:stCamera="c">
<photoshop:CameraProfiles><rdf:Seq><rdf:li><rdf:Description stCamera:Make="Leica Camera AG" stCamera:CameraRawProfile="True"
 stCamera:Lens="Leica Summilux-M 50mm f/1.4 ASPH." stCamera:LensPrettyName="Leica SUMMILUX-M 50 mm f/1.4 ASPH." stCamera:SensorFormatFactor="1"
 stCamera:FocalLength="50" stCamera:FocusDistance="10000" stCamera:ApertureValue="6">
<stCamera:AlternateLensNames><rdf:Seq><rdf:li>Summilux-M 1:1.4/50 ASPH.</rdf:li></rdf:Seq></stCamera:AlternateLensNames>
<stCamera:PerspectiveModel stCamera:Version="2" stCamera:RadialDistortParam1="0.003586" stCamera:RadialDistortParam2="0.067574" stCamera:RadialDistortParam3="0.267957"/>
</rdf:Description></rdf:li></rdf:Seq></photoshop:CameraProfiles></rdf:Description></rdf:RDF></x:xmpmeta>"#;

    const NESTED: &str = r#"<x><CameraProfiles><Seq><li><Description Make="Leica Camera AG" Lens="ELMARIT-S 45" SensorFormatFactor="0.8" FocalLength="45" FocusDistance="0.6" ApertureValue="2.970854">
<PerspectiveModel><Description RadialDistortParam1="-0.051121" RadialDistortParam2="0.072116" RadialDistortParam3="0.020766">
<ChromaticRedGreenModel ScaleFactor="1.000096" RadialDistortParam1="-0.000666" RadialDistortParam2="0.000372" RadialDistortParam3="0.000318"/>
<ChromaticBlueGreenModel ScaleFactor="0.999997" RadialDistortParam1="0.000636"/>
<VignetteModel FocalLengthX="1.2" VignetteModelParam1="-0.5" VignetteModelParam2="0.1"/>
</Description></PerspectiveModel></Description></li>
<li><FocalLength>45</FocalLength><PerspectiveModel><RadialDistortParam1>0.01</RadialDistortParam1></PerspectiveModel></li></Seq></CameraProfiles></x>"#;

    #[test]
    fn reads_the_summilux() {
        let p = parse_str(SUMMILUX, "t").unwrap();
        assert_eq!(p.alternate_names, vec!["Summilux-M 1:1.4/50 ASPH."]);
        assert!(p.raw);
        assert_eq!(p.entries.len(), 1);
        let e = &p.entries[0];
        assert_eq!((e.focal, e.aperture, e.distance), (50.0, Some(8.0), Some(1000.0)));
        assert_eq!(e.dist.as_ref().unwrap().k, [0.003586, 0.067574, 0.267957, 0.0, 0.0]);
        assert_eq!(e.dist.as_ref().unwrap().fx, None);
        assert!(e.tca.is_none() && e.vign.is_none());
    }

    #[test]
    fn reads_nested_models_and_element_spelling() {
        let p = parse_str(NESTED, "t").unwrap();
        assert_eq!(p.crop, 0.8);
        let e = &p.entries[0];
        assert_eq!(e.aperture, Some(2.8));
        let t = e.tca.as_ref().unwrap();
        assert_eq!(t.red.scale, 1.000096);
        assert_eq!(t.blue.k[0], 0.000636);
        let v = e.vign.as_ref().unwrap();
        assert_eq!((v.fx, v.k[0], v.k[1]), (Some(1.2), -0.5, 0.1));
        assert_eq!(p.entries[1].dist.as_ref().unwrap().k[0], 0.01);
    }

    #[test]
    fn focal_from_names() {
        assert_eq!(focal_from_name("Apo-Summicron-M 1:2/35 ASPH."), Some(35.0));
        assert_eq!(focal_from_name("Leica APO-SUMMICRON-M 35mm f/2 ASPH."), Some(35.0));
        assert_eq!(focal_from_name("Leica SUMMILUX-M 50 mm f/1.4 ASPH."), Some(50.0));
        assert_eq!(focal_from_name("Leica S HC 3,5_35"), Some(35.0));
    }
}
