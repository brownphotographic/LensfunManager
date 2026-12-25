//! Whole-doctor run against a fixture sysroot that mirrors the machine this
//! was developed on: native RawTherapee + darktable on system Lensfun 0.3.4,
//! an extracted ART bundle with DBDirectory=share/lensfun, and a v2/acm
//! profile symlinked into ~/.local/share/lensfun. No probe (static rules).

use lfm_core::doctor::{self, DoctorInput, XmlStatus};
use lfm_core::lookup::{LoadPlan, Readness};

mod common;
use common::{fixture, w};

#[test]
fn diagnoses_the_three_apps() {
    let (t, ctx) = fixture();
    let xml = t.path().join("home/user/.local/share/lensfun/leica-lcps.xml");
    let input = DoctorInput {
        xml: Some(xml),
        camera: Some(("Leica Camera AG".into(), "LEICA M10-R".into())),
        lens: Some("Summilux-M 1:1.4/50 ASPH.".into()),
        ..Default::default()
    };
    let r = doctor::run(&ctx, &input);
    let names: Vec<_> = r.apps.iter().map(|a| a.label.as_str()).collect();
    assert_eq!(names, vec!["ART 1.26.7 (extracted AppImage)", "RawTherapee 5.13 (native)", "darktable 5.6.1 (native)"]);

    // ART: relative DBDirectory -> only the bundled dir; user dir not read.
    let art = &r.apps[0];
    assert!(matches!(&art.install.plan, LoadPlan::Dir(d) if d.shown.ends_with("squashfs-root/share/lensfun")));
    assert!(matches!(art.xml_status, Some(XmlStatus::NotRead { .. })), "{:?}", art.xml_status);
    assert!(!art.deploy.reachable_now, "bundle dir must not be a deploy target");
    let build = art.build.as_ref().unwrap();
    assert_eq!(build.conf_datadir, "/usr/local/share/lensfun");

    // RT/darktable: default lookup reads the user dir, but v2 is rejected.
    for a in &r.apps[1..] {
        assert_eq!(a.install.lib.as_ref().unwrap().version.as_deref(), Some("0.3.4"));
        match &a.xml_status {
            Some(XmlStatus::Rejected { reason, .. }) => assert!(reason.contains("database version 2"), "{reason}"),
            other => panic!("{}: {other:?}", a.label),
        }
        let read: Vec<_> = a.sources.iter().filter(|s| s.readness == Readness::Read).map(|s| s.role.as_str()).collect();
        assert_eq!(read, vec!["system DB", "user dir"], "{}", a.label);
        assert!(a.sources.iter().any(|s| s.role == "user versioned dir"));
        assert_eq!(a.deploy.dir.as_deref(), Some("~/.local/share/lensfun"));
        assert_eq!(a.deploy.format, 1);
    }

    // Plain verdict: nothing set up yet -> one step, to the Library tab; the
    // rejected v2 file is explained as harmless.
    assert_eq!(r.overview.status, "action");
    assert_eq!(r.overview.steps[0].tab.as_deref(), Some("library"));
    assert!(r.overview.notes.iter().any(|n| n.starts_with("leica-lcps.xml") && n.contains("harmless")), "{:?}", r.overview.notes);

    // Name mismatch is flagged with the exact alias fix.
    assert!(r.findings.iter().any(|f| f.fix.as_deref() == Some("Add <model>Summilux-M 1:1.4/50 ASPH.</model> as the entry's primary model name.")));
    // Text rendering doesn't panic and mentions every app.
    let txt = lfm_core::render::text(&r);
    for n in names {
        assert!(txt.contains(n));
    }
}

#[test]
fn rejected_user_files_are_findings_without_xml_and_unread_dirs_stay_quiet() {
    let (t, ctx) = fixture();
    // Fill the never-read version_2 dir like a stray lensfun-update-data copy.
    let v2 = t.path().join("home/user/.local/share/lensfun/version_2");
    for i in 0..30 {
        w(&v2.join(format!("db{i}.xml")), r#"<lensdatabase version="2"></lensdatabase>"#);
    }
    let r = doctor::run(&ctx, &DoctorInput::default());
    // With no lens given and a single profile in the user dir, it's checked automatically.
    assert!(r.xml.as_ref().is_some_and(|x| x.auto_selected && x.shown.ends_with("leica-lcps.xml")));
    for a in &r.apps {
        let vd = a.sources.iter().find(|s| s.role == "user versioned dir").expect("versioned dir reported");
        assert!(vd.files.is_empty() && vd.rejected_groups.is_empty(), "{}: unread dir must not list files", a.label);
    }
    // Reported once, not per app.
    assert_eq!(r.findings.iter().filter(|f| f.title.contains("version_2 is never read")).count(), 1);
    // RT and darktable read the user dir: its rejected profile is an error finding and in the summary.
    for name in ["RawTherapee 5.13 (native)", "darktable 5.6.1 (native)"] {
        assert!(
            r.findings.iter().any(|f| f.app.as_deref() == Some(name) && f.title == "Your XML is read but rejected"),
            "{name}"
        );
    }
    assert!(r.summary.iter().any(|s| s.starts_with("RawTherapee") && s.contains("leica-lcps.xml is read but rejected")));
    let txt = lfm_core::render::text(&r);
    assert!(!txt.contains("db7.xml"), "unread files leaked into the text report");
}
