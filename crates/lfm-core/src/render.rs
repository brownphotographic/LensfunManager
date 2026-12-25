//! Human-readable rendering of a doctor `Report`.

use crate::doctor::{Report, Severity, XmlStatus};
use crate::lookup::Readness;
use std::fmt::Write;

fn sev(s: Severity) -> &'static str {
    match s {
        Severity::Error => "✗",
        Severity::Warning => "!",
        Severity::Info => "·",
        Severity::Ok => "✓",
    }
}

pub fn text(r: &Report) -> String {
    let mut o = String::new();
    let _ = writeln!(o, "Lensfun Manager doctor {}\n", r.tool_version);
    let ov = &r.overview;
    let mark = |st: &str| match st {
        "ok" => "✓",
        "bad" => "✗",
        _ => "·",
    };
    let _ = writeln!(o, "{}  {}", match ov.status.as_str() { "ready" => "READY", "action" => "TO DO", _ => "PROBLEM" }, ov.headline);
    for l in &ov.apps {
        let _ = writeln!(o, "  {} {:<34} {}", mark(&l.state), l.app, l.line);
    }
    for (i, st) in ov.steps.iter().enumerate() {
        let _ = writeln!(o, "  {}. {}: {}", i + 1, st.title, st.detail);
    }
    for n in &ov.notes {
        let _ = writeln!(o, "  note: {n}");
    }
    let _ = writeln!(o, "\n─── technical details ───\n");

    if let Some(i) = &r.image {
        let _ = writeln!(o, "PHOTO  {}", i.file.display());
        let _ = writeln!(o, "  Make/Model : {} / {}", i.make, i.model);
        let _ = writeln!(o, "  Lens       : {:?}  (LensMake {:?})", i.lens, i.lens_make);
        if let Some(f) = i.focal {
            let _ = writeln!(o, "  Focal      : {f} mm");
        }
        o.push('\n');
    }
    if !r.folder_scan.is_empty() {
        let _ = writeln!(o, "FOLDER SCAN - distinct camera/lens strings");
        for (id, n) in &r.folder_scan {
            let _ = writeln!(o, "  {n:>5} × {} {} | {:?}", id.make, id.model, id.lens);
        }
        o.push('\n');
    }
    if let Some(x) = &r.xml {
        let _ = writeln!(o, "PROFILE  {}{}", x.shown, if x.auto_selected { "  (picked automatically - none was chosen)" } else { "" });
        if x.resolved != x.shown {
            let _ = writeln!(o, "  -> {}", x.resolved);
        }
        let _ = writeln!(
            o,
            "  format version {}, {} lenses, {} cameras, models: {}",
            x.summary_version.map(|v| v.to_string()).unwrap_or("?".into()),
            x.lenses,
            x.cameras,
            x.calib_models.join(", ")
        );
        if let Some(e) = &x.parse_error {
            let _ = writeln!(o, "  XML error: {e}");
        }
        for c in &x.candidates {
            let _ = writeln!(o, "  matching entry (line {}): {} | mount {} | crop {:?}", c.line, c.models.join(" / "), c.mounts.join(","), c.cropfactor);
        }
        o.push('\n');
    }

    for a in &r.apps {
        let i = &a.install;
        let _ = writeln!(o, "━━ {} ━━", a.label);
        let _ = writeln!(o, "  location : {}", i.location);
        for l in &i.launchers {
            let _ = writeln!(o, "  launcher : {} (\"{}\")", l.desktop_file.display(), l.name);
        }
        if let Some(l) = &i.lib {
            let b = a.build.as_ref();
            let _ = writeln!(
                o,
                "  lensfun  : {} - {} {}; DB format ≤ {}; compiled-in system dir {}",
                l.shown,
                l.version.clone().unwrap_or_else(|| "0.3.x".into()),
                l.provenance,
                b.map(|b| b.max_db.to_string()).unwrap_or("?".into()),
                b.map(|b| b.conf_datadir.clone()).unwrap_or("?".into()),
            );
        }
        for f in &i.options_files {
            let _ = writeln!(o, "  options  : {f}");
        }
        if let Some(s) = &i.db_setting {
            let _ = writeln!(o, "  DBDirectory = {:?}  (from {})", s.value, s.source);
        }
        let _ = writeln!(o, "  rule     : {}", i.rule_source);
        let _ = writeln!(o, "  directories:");
        for s in &a.sources {
            let mark = match s.readness {
                Readness::Read => "READ    ",
                Readness::NotRead => "not read",
                Readness::FallbackOnly => "fallback",
            };
            let _ = writeln!(
                o,
                "    [{mark}] {:<16} {}{}",
                s.role,
                s.shown,
                if !s.exists {
                    " (missing)".to_string()
                } else {
                    format!(" ({} xml, format {:?}, ts {})", s.file_count, s.formats, s.timestamp)
                }
            );
            let _ = writeln!(o, "               {}", s.why);
            for g in &s.rejected_groups {
                let _ = writeln!(
                    o,
                    "               - {} files REJECTED (e.g. {}): {}",
                    g.count,
                    g.examples.join(", "),
                    g.reason
                );
            }
            for f in &s.files {
                let _ = writeln!(
                    o,
                    "               {} {}{} v{} {} lenses{}",
                    if f.is_target { "▶" } else { "-" },
                    f.name,
                    f.symlink_target.as_ref().map(|t| format!(" -> {t}")).unwrap_or_default(),
                    f.db_version.map(|v| v.to_string()).unwrap_or("?".into()),
                    f.lenses,
                    f.rejected.as_ref().map(|r| format!(" - REJECTED: {r}")).unwrap_or_default()
                );
            }
        }
        if let Some(p) = &a.probe {
            let _ = writeln!(o, "  live probe (this app's own liblensfun):");
            if let Some(e) = &p.error {
                let _ = writeln!(o, "    failed: {e}");
            } else {
                let _ = writeln!(
                    o,
                    "    loaded {} lenses, {} cameras{}",
                    p.lens_count,
                    p.camera_count,
                    if p.fallback_used { " (via fallback dir)" } else { "" }
                );
                for fc in &p.file_checks {
                    let _ = writeln!(
                        o,
                        "    file {} -> {}",
                        fc.path.display(),
                        if fc.code == 0 { format!("OK, {} lenses", fc.lenses) } else { format!("ERROR {}", fc.code) }
                    );
                    for m in &fc.messages {
                        let _ = writeln!(o, "        {m}");
                    }
                }
                if !p.listed.is_empty() {
                    let _ = writeln!(o, "    loaded lenses matching the lens family:");
                    for l in p.listed.iter().take(12) {
                        let _ = writeln!(o, "        {} | {} [{}]", l.maker, l.model, l.mounts.join(","));
                    }
                }
            }
        } else if let Some(s) = &a.probe_skipped {
            let _ = writeln!(o, "  live probe skipped: {s}");
        }
        if let Some(au) = &a.auto {
            let _ = writeln!(o, "  auto-match from EXIF:");
            let _ = writeln!(
                o,
                "    camera {:?} -> {}",
                format!("{} / {}", au.camera_query.0, au.camera_query.1),
                au.camera.as_ref().map(|c| format!("{} {} [{}] crop {}", c.maker, c.model, c.mount, c.cropfactor)).unwrap_or("NOT FOUND".into())
            );
            let _ = writeln!(o, "    lens   {:?} tried: {}", au.lens_query, au.attempts.join(" | "));
            let _ = writeln!(
                o,
                "    => {}",
                match &au.selected {
                    Some(h) => format!("{} {} (score {}){}", h.maker, h.model, h.score, if au.selected_is_target { " - YOUR PROFILE" } else { "" }),
                    None => "nothing selected".into(),
                }
            );
        }
        for w in &a.whatifs {
            let _ = writeln!(
                o,
                "  what-if: {} -> {}",
                w.label,
                match &w.selected {
                    Some(h) => format!("{} (score {}){}", h.model, h.score, if w.selected_is_target { " ✓ yours" } else { " ✗ not yours" }),
                    None => "no match ✗".into(),
                }
            );
        }
        let _ = writeln!(
            o,
            "  deploy target: {} [{}; format {}]",
            a.deploy.dir.clone().unwrap_or_else(|| "(none writable)".into()),
            a.deploy.method,
            a.deploy.format
        );
        if let Some(XmlStatus::Rejected { .. } | XmlStatus::NotRead { .. } | XmlStatus::NotPresent) = &a.xml_status {
            // shown in findings
        }
        o.push('\n');
    }

    let _ = writeln!(o, "CENTRAL LIBRARY  {} ({})", r.library.dir, if r.library.exists { format!("{} profiles", r.library.profiles) } else { "not created yet - choose it on the Profiles tab".into() });
    o.push('\n');

    let _ = writeln!(o, "FINDINGS");
    let mut fs = r.findings.clone();
    fs.sort_by_key(|f| f.severity);
    for f in &fs {
        let _ = writeln!(o, " {} {}{}", sev(f.severity), f.app.as_ref().map(|a| format!("[{a}] ")).unwrap_or_default(), f.title);
        if !f.detail.is_empty() {
            let _ = writeln!(o, "     {}", f.detail);
        }
        if let Some(fix) = &f.fix {
            let _ = writeln!(o, "     fix: {fix}");
        }
    }
    o.push('\n');
    let _ = writeln!(o, "DIAGNOSIS");
    for s in &r.summary {
        let _ = writeln!(o, " • {s}");
    }
    o
}
