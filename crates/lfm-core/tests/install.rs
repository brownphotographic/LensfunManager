mod common;
use common::{fixture, w};
use lfm_core::convert::SourceChoice;
use lfm_core::fit::Corrections;
use lfm_core::install::{self, Choice, Choices, Item, RowState, Status};
use lfm_core::library::{self, Library};
use std::fs;

const SUMMILUX: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="r"><rdf:Description xmlns:photoshop="p" xmlns:stCamera="c">
<photoshop:CameraProfiles><rdf:Seq><rdf:li><rdf:Description stCamera:Make="Leica Camera AG" stCamera:CameraRawProfile="True"
 stCamera:Lens="Leica Summilux-M 50mm f/1.4 ASPH." stCamera:LensPrettyName="Leica SUMMILUX-M 50 mm f/1.4 ASPH." stCamera:SensorFormatFactor="1"
 stCamera:FocalLength="50" stCamera:FocusDistance="10000" stCamera:ApertureValue="6">
<stCamera:AlternateLensNames><rdf:Seq><rdf:li>Summilux-M 1:1.4/50 ASPH.</rdf:li></rdf:Seq></stCamera:AlternateLensNames>
<stCamera:PerspectiveModel stCamera:Version="2" stCamera:RadialDistortParam1="0.003586" stCamera:RadialDistortParam2="0.067574" stCamera:RadialDistortParam3="0.267957"/>
</rdf:Description></rdf:li></rdf:Seq></photoshop:CameraProfiles></rdf:Description></rdf:RDF></x:xmpmeta>"#;


const STOCK_RF: &str = r#"<lensdatabase version="1">
    <mount><name>Leica M</name></mount>
    <camera><maker>Leica Camera AG</maker><model>Leica M10-R</model><mount>Leica M</mount><cropfactor>1</cropfactor></camera>
    <lens>
        <maker>Leica Camera AG</maker>
        <model>Summilux-M 1:1.4/50 ASPH.</model>
        <mount>Leica M</mount>
        <cropfactor>1</cropfactor>
    </lens>
    <lens>
        <maker>Leica Camera AG</maker>
        <model>Elmarit-M 1:2.8/28 Asph.</model>
        <mount>Leica M</mount>
        <cropfactor>1</cropfactor>
    </lens>
</lensdatabase>"#;

#[test]
fn install_plan_apply_sync_uninstall() {
    let (t, ctx) = fixture();
    let home = t.path().join("home/user");
    // ART's bundle carries a stock Summilux with our exact maker + name.
    let art = home.join("AppImages/squashfs-root");
    w(&art.join("share/lensfun/rf-leica.xml"), STOCK_RF);
    w(&art.join("share/lensfun/timestamp.txt"), "1796670971");
    let opts = home.join(".config/ART/options");
    let opts_before = "[General]\nTheme=dark\n\n[Lensfun]\nDBDirectory=share/lensfun\nUseDistortion=true\n";
    w(&opts, opts_before);

    // Library with the Summilux.
    let lcp = t.path().join("summilux.lcp");
    fs::write(&lcp, SUMMILUX).unwrap();
    let mut lib = Library::open(&home.join("Lens Library")).unwrap();
    let input = library::import_input(vec![lcp], None, SourceChoice::Lcp, Corrections::default(), Some((7864, 5200)));
    let (cands, _) = library::preview(&lib, &input);
    lib.add(&cands).unwrap();
    lib.build().unwrap();
    let build = home.join(".local/share/lensfun-manager/installed/v1/lensfun-manager.xml");

    // ---- before install, the doctor says what to do next ----
    library::save_config(&ctx, &library::Config { library_dir: Some(home.join("Lens Library")) }).unwrap();
    let ov = lfm_core::doctor::run(&ctx, &lfm_core::doctor::DoctorInput::default()).overview;
    assert_eq!(ov.status, "action");
    assert_eq!(ov.steps.len(), 1, "{ov:#?}");
    assert_eq!((ov.steps[0].title.as_str(), ov.steps[0].tab.as_deref()), ("Install into your apps", Some("install")));
    assert!(ov.apps.iter().all(|a| a.state == "bad"));
    fs::remove_file(home.join(".config/lensfun-manager/config.json")).unwrap();

    // ---- plan: nothing written yet ----
    let p = install::plan_install(&ctx, &lib, &Choices::new()).unwrap();
    assert!(p.blockers.is_empty(), "{:?}", p.blockers);
    let kinds: Vec<_> = p.actions.iter().map(|a| (std::mem::discriminant(&a.item), a.status)).collect();
    assert_eq!(kinds.len(), 4, "{:#?}", p.actions);
    let artdb = home.join(".local/share/lensfun-manager/art-db");
    let link = home.join(".local/share/lensfun/lensfun-manager.xml");
    assert!(matches!(&p.actions[0].item, Item::Copy { path, .. } if *path == build), "the installed file comes first");
    assert!(matches!(&p.actions[1].item, Item::ArtDb { dir, .. } if *dir == artdb));
    assert!(!p.actions[1].details.iter().any(|d| d.contains("left out")), "by default the built-in Summilux stays");
    assert!(matches!(&p.actions[2].item, Item::Option { file, new, .. } if *file == opts && new == "/home/user/.local/share/lensfun-manager/art-db"));
    assert!(matches!(&p.actions[3].item, Item::Link { path, target } if *path == link && *target == build));
    assert_eq!(p.actions[3].apps.len(), 2, "RT and darktable share the link");
    // One profile row: new, replacing ART's built-in one, so skipped by default.
    assert_eq!(p.profiles.len(), 1);
    assert_eq!((p.profiles[0].state, p.profiles[0].default), (RowState::New, Choice::Nothing));
    assert_eq!(p.profiles[0].replaces_builtin.as_deref(), Some("Leica Camera AG Summilux-M 1:1.4/50 ASPH."));
    let id = p.profiles[0].id.clone();
    // The user ticks it: install mine over the built-in.
    let mine: Choices = [(id.clone(), Choice::Library)].into();
    let pm = install::plan_install(&ctx, &lib, &mine).unwrap();
    assert_eq!(pm.fingerprint, p.fingerprint);
    assert!(pm.actions[1].details.iter().any(|d| d.contains("left out, replaced by yours: Leica Camera AG Summilux-M 1:1.4/50 ASPH.")), "{:?}", pm.actions[1].details);
    assert!(p.actions.iter().all(|a| a.status == Status::Create || a.status == Status::Update));
    assert!(!artdb.exists() && !link.exists() && fs::read_to_string(&opts).unwrap() == opts_before);

    // ---- ART running blocks it ----
    w(&t.path().join("proc/4242/comm"), ".ART.bin\n");
    let blocked = install::plan_install(&ctx, &lib, &Choices::new()).unwrap();
    assert!(blocked.blockers[0].contains("ART is running"));
    assert!(install::apply(&ctx, &lib, false, &blocked.fingerprint, &Choices::new()).is_err());
    fs::remove_dir_all(t.path().join("proc")).unwrap();

    // ---- a stale fingerprint is refused ----
    assert!(install::apply(&ctx, &lib, false, "stale", &Choices::new()).unwrap_err().contains("changed"));

    // ---- apply ----
    let r = install::apply(&ctx, &lib, false, &p.fingerprint, &mine).unwrap();
    assert_eq!(r.done.len(), 4, "{r:?}");
    assert_eq!(fs::read_link(&link).unwrap(), build);
    let merged = fs::read_to_string(artdb.join("rf-leica.xml")).unwrap();
    assert!(merged.contains("Elmarit-M 1:2.8/28 Asph.") && !merged.contains("<model>Summilux-M 1:1.4/50 ASPH.</model>"));
    assert_eq!(fs::read_to_string(artdb.join("lensfun-manager.xml")).unwrap(), fs::read_to_string(&build).unwrap());
    assert_eq!(fs::read_to_string(&build).unwrap(), fs::read_to_string(lib.build_path(1)).unwrap(), "all chosen: same as the library");
    assert_eq!(
        fs::read_to_string(&opts).unwrap(),
        opts_before.replace("DBDirectory=share/lensfun", "DBDirectory=/home/user/.local/share/lensfun-manager/art-db")
    );
    let state = install::load_state(&ctx).unwrap();
    let backup = state.items.iter().find_map(|i| match i { Item::Option { backup, .. } => backup.clone(), _ => None }).unwrap();
    assert_eq!(fs::read_to_string(backup).unwrap(), opts_before);
    // The user's own file in the same folder is untouched.
    assert!(fs::symlink_metadata(home.join(".local/share/lensfun/leica-lcps.xml")).unwrap().file_type().is_symlink());

    // ---- the doctor's verdict: every app reads the library ----
    library::save_config(&ctx, &library::Config { library_dir: Some(home.join("Lens Library")) }).unwrap();
    let ov = lfm_core::doctor::run(&ctx, &lfm_core::doctor::DoctorInput::default()).overview;
    assert_eq!(ov.status, "ready", "{ov:#?}");
    assert!(ov.apps.iter().all(|a| a.state == "ok" && a.line.starts_with("Reads your library")), "{ov:#?}");
    assert!(ov.steps.is_empty());

    // ---- re-plan: ART now reads the merged folder; nothing to do ----
    let again = install::plan_install(&ctx, &lib, &Choices::new()).unwrap();
    assert!(again.actions.iter().all(|a| a.status == Status::Unchanged), "{:#?}", again.actions);
    assert_eq!(again.changes(), 0);

    // ---- library changes wait for Install: the apps keep the installed version ----
    let installed_before = fs::read_to_string(&build).unwrap();
    let merged_before = fs::read_to_string(artdb.join("rf-leica.xml")).unwrap();
    lib.update(&id, None, Some("Summilux-M 50 renamed".into()), None, None, None).unwrap();
    lib.build().unwrap();
    assert_eq!(fs::read_to_string(&build).unwrap(), installed_before, "not live before Install");
    assert_eq!(fs::read_to_string(artdb.join("rf-leica.xml")).unwrap(), merged_before);
    assert_eq!(install::pending(&ctx, &lib), 1);
    let ch = install::plan_install(&ctx, &lib, &Choices::new()).unwrap();
    assert_eq!(ch.profiles[0].state, RowState::Changed);
    assert!(ch.changes() > 0, "the Install button shows");

    // "Keep installed": nothing changes, and the old version stays.
    let keep: Choices = [(id.clone(), Choice::Installed)].into();
    let k = install::plan_install(&ctx, &lib, &keep).unwrap();
    assert_eq!(k.changes(), 0, "{:#?}", k.actions);
    assert_eq!(k.fingerprint, ch.fingerprint, "choices are not part of the fingerprint");
    install::apply(&ctx, &lib, false, &ch.fingerprint, &keep).unwrap();
    assert_eq!(fs::read_to_string(&build).unwrap(), installed_before);

    // "Overwrite": the new version goes in, and the stock entry is back.
    install::apply(&ctx, &lib, false, &ch.fingerprint, &Choices::new()).unwrap();
    assert!(fs::read_to_string(&build).unwrap().contains("Summilux-M 50 renamed"));
    let merged = fs::read_to_string(artdb.join("rf-leica.xml")).unwrap();
    assert!(merged.contains("<model>Summilux-M 1:1.4/50 ASPH.</model>"), "no longer replaced, so the stock entry is back");
    assert_eq!(install::pending(&ctx, &lib), 0);

    // "Skip"/"Remove": nothing of ours is installed.
    let p2 = install::plan_install(&ctx, &lib, &Choices::new()).unwrap();
    assert_eq!(p2.profiles[0].state, RowState::Same);
    install::apply(&ctx, &lib, false, &p2.fingerprint, &[(id.clone(), Choice::Nothing)].into()).unwrap();
    assert!(!fs::read_to_string(&build).unwrap().contains("<lens>"));
    assert_eq!(install::pending(&ctx, &lib), 1, "it is in the library but not installed");
    install::apply(&ctx, &lib, false, &install::plan_install(&ctx, &lib, &Choices::new()).unwrap().fingerprint, &Choices::new()).unwrap();

    // ---- a file that isn't ours is never replaced ----
    fs::remove_file(&link).unwrap();
    fs::write(&link, "user's own").unwrap();
    let foreign = install::plan_install(&ctx, &lib, &Choices::new()).unwrap();
    let a = foreign.actions.iter().find(|a| matches!(a.item, Item::Link { .. })).unwrap();
    assert_eq!(a.status, Status::Update, "recorded as ours, so it may be replaced");
    let mut st = install::load_state(&ctx).unwrap();
    st.items.retain(|i| !matches!(i, Item::Link { .. }));
    fs::write(home.join(".local/share/lensfun-manager/install.json"), serde_json::to_string(&st).unwrap()).unwrap();
    let foreign = install::plan_install(&ctx, &lib, &Choices::new()).unwrap();
    let a = foreign.actions.iter().find(|a| matches!(a.item, Item::Link { .. })).unwrap();
    assert_eq!(a.status, Status::Blocked);
    install::apply(&ctx, &lib, false, &foreign.fingerprint, &Choices::new()).unwrap();
    assert_eq!(fs::read_to_string(&link).unwrap(), "user's own");

    // ---- uninstall restores the options line and removes only ours ----
    let u = install::plan_uninstall(&ctx);
    assert!(u.blockers.is_empty());
    install::apply(&ctx, &lib, true, &u.fingerprint, &Choices::new()).unwrap();
    assert_eq!(fs::read_to_string(&opts).unwrap(), opts_before);
    assert!(!artdb.exists());
    assert!(!build.exists(), "the installed file is ours: removed");
    assert_eq!(fs::read_to_string(&link).unwrap(), "user's own", "not ours: kept");
    assert!(install::load_state(&ctx).is_none());
    assert!(lib.build_path(1).exists(), "the library itself is untouched");
}
