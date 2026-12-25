//! What-if renditions: write the relevant lens entries from the user's XML
//! as a format-1 file (no calibration - Lensfun 0.3.4 `lfLens::Check` only
//! needs model, mount and crop factor), optionally with the EXIF lens string
//! as an extra `<model>` alias. Loading these into the app's own Lensfun
//! tells us whether *names* would auto-match once the format problem is gone.

use crate::xmlinspect::{LensEntry, XmlSummary};

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// `"en: Foo"` -> (Some("en"), "Foo")
fn split_lang(s: &str) -> (Option<&str>, &str) {
    if let Some((l, rest)) = s.split_once(": ") {
        if (2..=5).contains(&l.len()) && l.chars().all(|c| c.is_ascii_alphabetic() || c == '_') {
            return (Some(l), rest);
        }
    }
    (None, s)
}

fn tokens(s: &str) -> Vec<String> {
    s.to_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|t| !t.is_empty()).map(str::to_string).collect()
}

/// Entries plausibly meant for `lens` (shared name tokens; focal must agree
/// when known). Best-scoring entries first.
pub fn candidates<'a>(xml: &'a XmlSummary, lens: &str, focal: Option<f64>) -> Vec<&'a LensEntry> {
    let want = tokens(lens);
    let family = want.first().cloned().unwrap_or_default();
    let mut scored: Vec<(usize, &LensEntry)> = xml
        .lenses
        .iter()
        .filter_map(|l| {
            let mt: Vec<String> = l.models.iter().flat_map(|m| tokens(split_lang(m).1)).collect();
            if !mt.contains(&family) {
                return None;
            }
            if let Some(f) = focal {
                let fs = format!("{}", f.round() as i64);
                let focal_ok = l.distortion_focals.iter().any(|x| (x - f).abs() < 0.5)
                    || mt.iter().any(|t| t == &fs || t == &format!("{fs}mm"));
                if !focal_ok {
                    return None;
                }
            }
            Some((want.iter().filter(|t| mt.contains(t)).count(), l))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0));
    let best = scored.first().map(|s| s.0).unwrap_or(0);
    scored.into_iter().filter(|s| s.0 == best).map(|s| s.1).collect()
}

pub fn render_v1(entries: &[&LensEntry], alias: Option<&str>) -> String {
    let mut x = String::from("<lensdatabase version=\"1\">\n");
    for l in entries {
        x.push_str("    <lens>\n");
        for m in &l.maker {
            let (lang, v) = split_lang(m);
            match lang {
                Some(lg) => x.push_str(&format!("        <maker lang=\"{lg}\">{}</maker>\n", esc(v))),
                None => x.push_str(&format!("        <maker>{}</maker>\n", esc(v))),
            }
        }
        let mut models: Vec<String> = vec![];
        if let Some(a) = alias {
            // Untranslated <model> first: that's the name Lensfun matches on
            // and what the app displays.
            x.push_str(&format!("        <model>{}</model>\n", esc(a)));
            models.push(a.to_string());
        }
        for m in &l.models {
            let (lang, v) = split_lang(m);
            match (lang, alias.is_some()) {
                (Some(lg), _) => x.push_str(&format!("        <model lang=\"{lg}\">{}</model>\n", esc(v))),
                // With an alias the old name becomes the English display name
                // (a second untranslated <model> would replace the first).
                (None, true) => {
                    if !l.models.iter().any(|o| o.starts_with("en: ")) {
                        x.push_str(&format!("        <model lang=\"en\">{}</model>\n", esc(v)));
                    }
                }
                (None, false) => x.push_str(&format!("        <model>{}</model>\n", esc(v))),
            }
        }
        for m in &l.mounts {
            x.push_str(&format!("        <mount>{}</mount>\n", esc(m)));
        }
        x.push_str(&format!("        <cropfactor>{}</cropfactor>\n", l.cropfactor.unwrap_or(1.0)));
        x.push_str("    </lens>\n");
    }
    x.push_str("</lensdatabase>\n");
    x
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xmlinspect::inspect_bytes;

    const XML: &str = r#"<lensdatabase version="2">
<lens><maker>Leica</maker><model>Summilux-M 50mm f/1.4 Asph.</model><model lang="en">Summilux-M 50 mm f/1.4 Asph.</model><mount>Leica M</mount><cropfactor>1.0</cropfactor>
<calibration><distortion focal="50.0" model="acm" k1="0" k2="0" k3="0"/></calibration></lens>
<lens><maker>Leica</maker><model>Summilux-M 35mm f/1.4 Asph.</model><mount>Leica M</mount><cropfactor>1.0</cropfactor></lens>
<lens><maker>Leica</maker><model>Noctilux-M 50mm f/0.95</model><mount>Leica M</mount><cropfactor>1.0</cropfactor></lens>
</lensdatabase>"#;

    #[test]
    fn picks_the_50_summilux() {
        let s = inspect_bytes(XML.as_bytes());
        let c = candidates(&s, "Summilux-M 1:1.4/50 ASPH.", Some(50.0));
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].models[0], "Summilux-M 50mm f/1.4 Asph.");
    }

    #[test]
    fn renders_loadable_v1_with_alias() {
        let s = inspect_bytes(XML.as_bytes());
        let c = candidates(&s, "Summilux-M 1:1.4/50 ASPH.", Some(50.0));
        let x = render_v1(&c, Some("Summilux-M 1:1.4/50 ASPH."));
        let back = inspect_bytes(x.as_bytes());
        assert_eq!(back.db_version, Some(1));
        assert!(back.unsupported_models(1).is_empty());
        assert_eq!(back.lenses[0].models[0], "Summilux-M 1:1.4/50 ASPH.");
        assert!(back.lenses[0].models.contains(&"en: Summilux-M 50 mm f/1.4 Asph.".to_string()));
        assert_eq!(back.lenses[0].mounts, vec!["Leica M"]);
    }
}
