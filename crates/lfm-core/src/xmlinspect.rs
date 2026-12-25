//! Structural read of a Lensfun XML file: format version, entries, and which
//! calibration models it uses - enough to predict whether a given Lensfun
//! version will accept it, without loading Lensfun itself.

use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;
use serde::Serialize;
use std::collections::BTreeSet;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct LensEntry {
    pub maker: Vec<String>,
    /// `<model>` texts, untranslated first; `lang` variants as `"en: ..."`.
    pub models: Vec<String>,
    pub mounts: Vec<String>,
    pub cropfactor: Option<f64>,
    /// Focal lengths that have a distortion calibration.
    pub distortion_focals: Vec<f64>,
    pub has_tca: bool,
    pub has_vignetting: bool,
    pub line: usize,
}

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct CameraEntry {
    pub maker: Vec<String>,
    pub models: Vec<String>,
    pub mount: Option<String>,
    pub cropfactor: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct XmlSummary {
    /// `<lensdatabase version="N">`; Lensfun treats a missing attribute as 0.
    pub db_version: Option<i64>,
    pub lenses: Vec<LensEntry>,
    pub cameras: Vec<CameraEntry>,
    pub mounts: usize,
    /// `"distortion:acm"`, `"tca:linear"`, `"vignetting:pa"`...
    pub calib_models: BTreeSet<String>,
    pub parse_error: Option<String>,
}

/// Calibration models each database format accepts. Source: Lensfun 0.3.4
/// `libs/lensfun/database.cpp` `_xml_start_element` (format 1) and Lensfun
/// master `database.cpp` (format 2 adds `acm` for all three).
pub fn allowed_models(db_format: i64) -> &'static [&'static str] {
    if db_format >= 2 {
        &[
            "distortion:none", "distortion:poly3", "distortion:poly5", "distortion:ptlens", "distortion:acm",
            "tca:none", "tca:linear", "tca:poly3", "tca:acm",
            "vignetting:none", "vignetting:pa", "vignetting:acm",
        ]
    } else {
        &[
            "distortion:none", "distortion:poly3", "distortion:poly5", "distortion:ptlens",
            "tca:none", "tca:linear", "tca:poly3",
            "vignetting:none", "vignetting:pa",
        ]
    }
}

impl XmlSummary {
    /// Models this file uses that a Lensfun with `max_db` cannot parse.
    /// In 0.3.x an unknown model is a hard parse error that stops the file.
    pub fn unsupported_models(&self, max_db: i64) -> Vec<String> {
        let ok = allowed_models(max_db);
        self.calib_models.iter().filter(|m| !ok.contains(&m.as_str())).cloned().collect()
    }

    pub fn find_lens(&self, needle: &str) -> Vec<&LensEntry> {
        let n = needle.to_lowercase();
        self.lenses.iter().filter(|l| l.models.iter().any(|m| m.to_lowercase().contains(&n))).collect()
    }
}

fn attr(e: &BytesStart, name: &[u8]) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.as_ref() == name)
        .and_then(|a| a.unescape_value().ok().map(|v| v.into_owned()))
}

pub fn inspect_file(path: &Path) -> XmlSummary {
    match std::fs::read(path) {
        Ok(bytes) => inspect_bytes(&bytes),
        Err(e) => XmlSummary { parse_error: Some(format!("cannot read: {e}")), ..Default::default() },
    }
}

pub fn inspect_bytes(bytes: &[u8]) -> XmlSummary {
    let mut s = XmlSummary::default();
    let mut r = Reader::from_reader(bytes);
    r.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    let mut lens: Option<LensEntry> = None;
    let mut cam: Option<CameraEntry> = None;
    let mut text_lang: Option<String> = None;

    // Line of the first tag at or after `pos` (pos is where the previous
    // event ended, i.e. before any whitespace preceding this tag).
    let line_of = |pos: u64| {
        let start = (pos as usize).min(bytes.len());
        let tag = bytes[start..].iter().position(|b| *b == b'<').map(|i| start + i).unwrap_or(start);
        bytes[..tag].iter().filter(|b| **b == b'\n').count() + 1
    };

    loop {
        let pos = r.buffer_position();
        let ev = match r.read_event_into(&mut buf) {
            Ok(ev) => ev,
            Err(e) => {
                s.parse_error = Some(format!("line {}: {e}", line_of(r.buffer_position())));
                break;
            }
        };
        match ev {
            Event::Eof => break,
            Event::Start(ref e) | Event::Empty(ref e) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                let is_empty = matches!(ev, Event::Empty(_));
                match name.as_str() {
                    "lensdatabase" => {
                        s.db_version = Some(attr(e, b"version").and_then(|v| v.trim().parse().ok()).unwrap_or(0));
                    }
                    "lens" if stack.last().map(String::as_str) == Some("lensdatabase") => {
                        lens = Some(LensEntry { line: line_of(pos), ..Default::default() })
                    }
                    "camera" => cam = Some(CameraEntry::default()),
                    "mount" if stack.last().map(String::as_str) == Some("lensdatabase") => s.mounts += 1,
                    "distortion" | "tca" | "vignetting" => {
                        let model = attr(e, b"model").unwrap_or_else(|| "none".into());
                        s.calib_models.insert(format!("{name}:{model}"));
                        if let Some(l) = lens.as_mut() {
                            match name.as_str() {
                                "distortion" => {
                                    if let Some(f) = attr(e, b"focal").and_then(|f| f.parse().ok()) {
                                        l.distortion_focals.push(f)
                                    }
                                }
                                "tca" => l.has_tca = true,
                                _ => l.has_vignetting = true,
                            }
                        }
                    }
                    _ => {}
                }
                text_lang = attr(e, b"lang");
                if !is_empty {
                    stack.push(name);
                }
            }
            Event::Text(t) => {
                let txt = t.unescape().map(|c| c.trim().to_string()).unwrap_or_default();
                let labelled = match &text_lang {
                    Some(l) => format!("{l}: {txt}"),
                    None => txt.clone(),
                };
                let tag = stack.last().map(String::as_str).unwrap_or("");
                let parent = stack.len().checked_sub(2).map(|i| stack[i].as_str()).unwrap_or("");
                if let (Some(l), "lens") = (lens.as_mut(), parent) {
                    match tag {
                        "maker" => l.maker.push(labelled),
                        "model" => l.models.push(labelled),
                        "mount" => l.mounts.push(txt),
                        "cropfactor" => l.cropfactor = txt.parse().ok(),
                        _ => {}
                    }
                } else if let (Some(c), "camera") = (cam.as_mut(), parent) {
                    match tag {
                        "maker" => c.maker.push(labelled),
                        "model" => c.models.push(labelled),
                        "mount" => c.mount = Some(txt),
                        "cropfactor" => c.cropfactor = txt.parse().ok(),
                        _ => {}
                    }
                }
            }
            Event::End(e) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                stack.pop();
                match name.as_str() {
                    "lens" if stack.last().map(String::as_str) == Some("lensdatabase") => {
                        if let Some(l) = lens.take() {
                            s.lenses.push(l)
                        }
                    }
                    "camera" => {
                        if let Some(c) = cam.take() {
                            s.cameras.push(c)
                        }
                    }
                    _ => {}
                }
                text_lang = None;
            }
            _ => {}
        }
        buf.clear();
    }
    if s.db_version.is_none() && s.parse_error.is_none() {
        s.parse_error = Some("no <lensdatabase> root element".into());
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    const V2: &str = r#"<lensdatabase version="2">
    <lens>
        <maker>Leica</maker>
        <model>Summilux-M 50mm f/1.4 Asph.</model>
        <model lang="en">Summilux-M 50 mm f/1.4 Asph.</model>
        <mount>Leica M</mount>
        <cropfactor>1.0</cropfactor>
        <calibration>
            <distortion focal="50.0" model="acm" k1="0.003586" k2="0.067574" k3="0.267957" />
        </calibration>
    </lens>
</lensdatabase>"#;

    #[test]
    fn reads_v2_acm_file() {
        let s = inspect_bytes(V2.as_bytes());
        assert_eq!(s.db_version, Some(2));
        assert_eq!(s.lenses.len(), 1);
        let l = &s.lenses[0];
        assert_eq!(l.maker, vec!["Leica"]);
        assert_eq!(l.models, vec!["Summilux-M 50mm f/1.4 Asph.", "en: Summilux-M 50 mm f/1.4 Asph."]);
        assert_eq!(l.mounts, vec!["Leica M"]);
        assert_eq!(l.cropfactor, Some(1.0));
        assert_eq!(l.distortion_focals, vec![50.0]);
        assert_eq!(l.line, 2);
        assert_eq!(s.unsupported_models(1), vec!["distortion:acm"]);
        assert!(s.unsupported_models(2).is_empty());
        assert_eq!(s.find_lens("summilux-m 50").len(), 1);
    }

    #[test]
    fn missing_version_is_zero_and_cameras_parse() {
        let s = inspect_bytes(
            br#"<lensdatabase><camera><maker>Leica Camera AG</maker><model>Leica M10-R</model><mount>Leica M</mount><cropfactor>1</cropfactor></camera></lensdatabase>"#,
        );
        assert_eq!(s.db_version, Some(0));
        assert_eq!(s.cameras[0].mount.as_deref(), Some("Leica M"));
        assert!(s.parse_error.is_none());
    }

    #[test]
    fn reports_parse_errors_with_line() {
        let s = inspect_bytes(b"<lensdatabase version=\"1\">\n<lens>\n</camera>\n");
        assert!(s.parse_error.as_deref().unwrap().starts_with("line "), "{:?}", s.parse_error);
    }
}
