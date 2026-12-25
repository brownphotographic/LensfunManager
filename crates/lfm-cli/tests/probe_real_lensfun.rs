//! Drives the real `__probe` child against the system liblensfun, if present.
//! Verifies the FFI, the 0.3.x struct layout, per-file error capture and the
//! ART lens search strategy with the user's actual camera/lens strings.

use lfm_core::probe::{self, LensStrategy, ProbePlan, ProbeSpec};
use std::path::{Path, PathBuf};

fn system_lib() -> Option<PathBuf> {
    ["/usr/lib64/liblensfun.so.1", "/usr/lib/liblensfun.so.1", "/usr/lib/x86_64-linux-gnu/liblensfun.so.1"]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.exists())
        .filter(|p| std::fs::read(p).map(|b| b.windows(9).any(|w| w == b"version_1")).unwrap_or(false))
}

fn exe() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_lensfun-manager"))
}

const DB: &str = r#"<lensdatabase version="1">
    <mount><name>Leica M</name></mount>
    <camera><maker>Leica Camera AG</maker><model>Leica M10-R</model><mount>Leica M</mount><cropfactor>1</cropfactor></camera>
    <lens><maker>Leica</maker><model>Summilux-M 1:1.4/50 ASPH.</model><model lang="en">Summilux-M 50 mm f/1.4 Asph.</model><mount>Leica M</mount><cropfactor>1</cropfactor></lens>
    <lens><maker>Leica</maker><model>Summicron-M 1:2/35 ASPH.</model><mount>Leica M</mount><cropfactor>1</cropfactor></lens>
</lensdatabase>"#;

#[test]
fn probe_matches_like_art() {
    let Some(lib) = system_lib() else {
        eprintln!("skipped: no Lensfun 0.3.x on this system");
        return;
    };
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join("db");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("db.xml"), DB).unwrap();
    let v2 = t.path().join("v2.xml");
    std::fs::write(&v2, r#"<lensdatabase version="2"></lensdatabase>"#).unwrap();
    let acm = t.path().join("acm.xml");
    std::fs::write(
        &acm,
        r#"<lensdatabase version="1"><lens><maker>X</maker><model>Y 50mm</model><mount>Leica M</mount><cropfactor>1</cropfactor><calibration><distortion focal="50" model="acm" k1="0" k2="0" k3="0"/></calibration></lens></lensdatabase>"#,
    )
    .unwrap();

    let spec = ProbeSpec {
        lib,
        plan: ProbePlan::Dir(dir),
        data_home: Some(t.path().join("empty-home")),
        file_checks: vec![v2.clone(), acm.clone()],
        extra_files: vec![],
        camera: Some(("Leica Camera AG".into(), "LEICA M10-R".into())),
        lens: Some(("Summilux-M 1:1.4/50 ASPH.".into(), LensStrategy::SplitMaker)),
        list_filter: vec!["summi".into()],
        layout_03: true,
    };
    let r = probe::run(exe(), &spec);
    assert!(r.error.is_none(), "{:?}", r.error);
    assert_eq!(r.lens_count, 2);
    assert_eq!(r.camera_count, 1);
    let cam = r.camera.as_ref().expect("camera found");
    assert_eq!(cam.model, "Leica M10-R");
    assert_eq!(cam.mount, "Leica M");
    assert_eq!(r.lens_hits.first().map(|h| h.model.as_str()), Some("Summilux-M 1:1.4/50 ASPH."));
    assert_eq!(r.listed.len(), 2);
    // v2 file: whole file rejected with Lensfun's own message.
    assert_eq!(r.file_checks[0].code, 1);
    assert!(r.file_checks[0].messages.iter().any(|m| m.contains("newest supported is only 1")), "{:?}", r.file_checks[0].messages);
    // acm in a v1 file: hard parse error, the lens is not added.
    assert_eq!(r.file_checks[1].code, 1);
    assert_eq!(r.file_checks[1].lenses, 0);
    assert!(r.file_checks[1].messages.iter().any(|m| m.contains("model=acm")), "{:?}", r.file_checks[1].messages);
}
