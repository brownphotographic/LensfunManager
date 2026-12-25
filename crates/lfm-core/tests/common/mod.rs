//! The fixture sysroot shared by the integration tests.
#![allow(dead_code)]
use lfm_core::ctx::{Ctx, FakeRunner};
use std::fs;
use std::path::Path;

pub const CAMERA_DB: &str = r#"<lensdatabase version="1">
    <mount><name>Leica M</name></mount>
    <camera><maker>Leica Camera AG</maker><model>Leica M10-R</model><mount>Leica M</mount><cropfactor>1</cropfactor></camera>
</lensdatabase>"#;

pub const PROFILE_V2: &str = r#"<lensdatabase version="2">
    <lens>
        <maker>Leica</maker>
        <model>Summilux-M 50mm f/1.4 Asph.</model>
        <mount>Leica M</mount>
        <cropfactor>1.0</cropfactor>
        <calibration><distortion focal="50.0" model="acm" k1="0.003586" k2="0.067574" k3="0.267957" /></calibration>
    </lens>
</lensdatabase>"#;

pub fn w(p: &Path, s: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, s).unwrap();
}

/// A fake liblensfun: only its string table matters to libinfo.
pub fn fake_lib(p: &Path, datadir: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    let mut b = b"\x7fELF\x00\x00".to_vec();
    for s in ["version_1", datadir, "/var/lib/lensfun-updates"] {
        b.extend_from_slice(s.as_bytes());
        b.push(0);
    }
    fs::write(p, b).unwrap();
}

pub fn fixture() -> (tempfile::TempDir, Ctx) {
    let t = tempfile::tempdir().unwrap();
    let r = t.path();
    let home = r.join("home/user");
    // System Lensfun 0.3.4 + DB
    fake_lib(&r.join("usr/lib64/liblensfun.so.0.3.4"), "/usr/share/lensfun");
    std::os::unix::fs::symlink("liblensfun.so.0.3.4", r.join("usr/lib64/liblensfun.so.1")).unwrap();
    w(&r.join("usr/share/lensfun/version_1/rf-leica.xml"), CAMERA_DB);
    w(&r.join("usr/share/lensfun/version_1/timestamp.txt"), "1645386247");
    // Native RT + darktable
    w(&r.join("usr/bin/rawtherapee"), "");
    w(&r.join("usr/bin/darktable"), "");
    w(&r.join("usr/lib64/darktable/plugins/liblens.so"), "");
    w(&r.join("usr/share/rawtherapee/options"), "[Lensfun]\nDBDirectory=\n");
    w(&home.join(".config/RawTherapee/options"), "[General]\n[Lensfun]\nDBDirectory=\n");
    // Extracted ART bundle
    let art = home.join("AppImages/squashfs-root");
    w(&art.join("ART"), "");
    w(&art.join("AboutThisBuild.txt"), "Version: 1.26.7\nBranch: 1.26.7\n");
    w(&art.join("options"), "[Lensfun]\nDBDirectory=share/lensfun\n");
    fake_lib(&art.join("lib/liblensfun.so.1"), "/usr/local/share/lensfun");
    w(&art.join("share/lensfun/rf-leica.xml"), CAMERA_DB);
    w(&home.join(".config/ART/options"), "[Lensfun]\nDBDirectory=share/lensfun\n");
    w(
        &home.join(".local/share/applications/us.pixls.ART.desktop"),
        &format!("[Desktop Entry]\nName=ART\nExec={}/ART %f\n", art.display()),
    );
    // User profile, symlinked like the real setup
    let lib = home.join("Documents/LensFun Custom/leica-lcps.xml");
    w(&lib, PROFILE_V2);
    fs::create_dir_all(home.join(".local/share/lensfun/version_2")).unwrap();
    std::os::unix::fs::symlink(&lib, home.join(".local/share/lensfun/leica-lcps.xml")).unwrap();

    let runner = FakeRunner::default()
        .with("ldd /usr/bin/rawtherapee", "\tliblensfun.so.1 => /usr/lib64/liblensfun.so.1 (0x1)\n")
        .with("ldd /usr/lib64/darktable/plugins/liblens.so", "\tliblensfun.so.1 => /usr/lib64/liblensfun.so.1 (0x1)\n")
        .with("rpm -qf --qf %{NAME}-%{VERSION}-%{RELEASE}.%{ARCH} /usr/lib64/liblensfun.so.1", "lensfun-0.3.4-14.fc45.x86_64")
        .with("rpm -qf --qf %{VERSION} /usr/bin/rawtherapee", "5.13")
        .with("rpm -qf --qf %{VERSION} /usr/bin/darktable", "5.6.1");
    let ctx = Ctx::fixture(r, runner);
    (t, ctx)
}

