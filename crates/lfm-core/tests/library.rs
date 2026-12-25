use lfm_core::convert::SourceChoice;
use lfm_core::fit::Corrections;
use lfm_core::library::{self, Library};

const SUMMILUX: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="r"><rdf:Description xmlns:photoshop="p" xmlns:stCamera="c">
<photoshop:CameraProfiles><rdf:Seq><rdf:li><rdf:Description stCamera:Make="Leica Camera AG" stCamera:CameraRawProfile="True"
 stCamera:Lens="Leica Summilux-M 50mm f/1.4 ASPH." stCamera:LensPrettyName="Leica SUMMILUX-M 50 mm f/1.4 ASPH." stCamera:SensorFormatFactor="1"
 stCamera:FocalLength="50" stCamera:FocusDistance="10000" stCamera:ApertureValue="6">
<stCamera:AlternateLensNames><rdf:Seq><rdf:li>Summilux-M 1:1.4/50 ASPH.</rdf:li></rdf:Seq></stCamera:AlternateLensNames>
<stCamera:PerspectiveModel stCamera:Version="2" stCamera:RadialDistortParam1="0.003586" stCamera:RadialDistortParam2="0.067574" stCamera:RadialDistortParam3="0.267957"/>
</rdf:Description></rdf:li></rdf:Seq></photoshop:CameraProfiles></rdf:Description></rdf:RDF></x:xmpmeta>"#;

#[test]
fn import_build_rename_replace_remove() {
    let src_dir = tempfile::tempdir().unwrap();
    let lcp = src_dir.path().join("summilux.lcp");
    std::fs::write(&lcp, SUMMILUX).unwrap();
    let root = tempfile::tempdir().unwrap();
    // A folder with unrelated files of the user's is fine and left alone.
    std::fs::write(root.path().join("mine.xml"), "keep").unwrap();

    let mut lib = Library::open(root.path()).unwrap();
    assert!(!lib.exists);
    let input = library::import_input(vec![lcp.clone()], None, SourceChoice::Lcp, Corrections::default(), Some((7864, 5200)));
    let (cands, errs) = library::preview(&lib, &input);
    assert!(errs.is_empty(), "{errs:?}");
    assert_eq!(cands.len(), 1);
    let c = &cands[0];
    assert_eq!(c.model, "Summilux-M 1:1.4/50 ASPH.", "EXIF name from AlternateLensNames");
    assert_eq!((c.mount.as_str(), c.mount_guessed, c.maker.as_str()), ("Leica M", true, "Leica Camera AG"));
    assert!(c.summary.worst_px.unwrap() < 0.3);
    assert_eq!(c.summary.missing, vec!["tca", "vignetting"]);

    let ids = lib.add(&cands).unwrap();
    assert!(lib.exists && root.path().join(library::MANIFEST).exists());
    let p = lib.profile(&ids[0]).unwrap().clone();
    assert!(root.path().join(&p.source.file).exists(), "source copied into the library");

    let b = lib.build().unwrap();
    assert_eq!((b.lenses, b.errors.len()), (1, 0));
    let v1 = std::fs::read_to_string(&b.v1).unwrap();
    assert!(v1.contains("<lensdatabase version=\"1\">") && v1.contains("<model>Summilux-M 1:1.4/50 ASPH.</model>") && v1.contains("<mount>Leica M</mount>"));
    assert!(std::fs::read_to_string(&b.v2).unwrap().contains("version=\"2\""));
    assert!(!lib.build().unwrap().changed, "rebuilding unchanged is a no-op");

    // Renaming keeps the old name as an alias.
    lib.update(&ids[0], None, Some("Summilux-M 50 test".into()), None, None, None).unwrap();
    let p2 = lib.profile(&ids[0]).unwrap();
    assert_eq!(p2.model, "Summilux-M 50 test");
    assert_eq!(p2.other_names[0], "Summilux-M 1:1.4/50 ASPH.");
    lib.update(&ids[0], None, Some("Summilux-M 1:1.4/50 ASPH.".into()), None, None, None).unwrap();

    // No mount -> left out of the build, with a reason.
    lib.update(&ids[0], None, None, None, Some(String::new()), None).unwrap();
    let b = lib.build().unwrap();
    assert_eq!(b.lenses, 0);
    assert!(b.errors[0].1.contains("no mount"));
    lib.update(&ids[0], None, None, None, Some("Leica M".into()), None).unwrap();

    // Importing the same lens again is flagged and replaces it.
    let (again, _) = library::preview(&lib, &input);
    assert_eq!(again[0].duplicate_of.as_deref(), Some(ids[0].as_str()));
    lib.add(&again).unwrap();
    assert_eq!(lib.manifest.profiles.len(), 1);

    // Reopen from disk.
    let mut lib = Library::open(root.path()).unwrap();
    assert_eq!(lib.manifest.profiles.len(), 1);
    lib.remove(&ids[0]).unwrap();
    assert!(!root.path().join(&p.source.file).exists(), "our copy is removed");
    assert_eq!(std::fs::read_to_string(root.path().join("mine.xml")).unwrap(), "keep");
}

#[test]
fn an_lcp_folder_is_never_used_as_the_library() {
    let src = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(src.path().join("Lens/Leica")).unwrap();
    std::fs::write(src.path().join("Lens/Leica/summilux.lcp"), SUMMILUX).unwrap();
    let e = Library::check_new(src.path()).unwrap_err();
    assert!(e.contains("contains LCP files"), "{e}");
    // Adding into it is refused too, and nothing is written.
    let mut lib = Library::open(src.path()).unwrap();
    let input = library::import_input(vec![src.path().to_path_buf()], None, SourceChoice::Lcp, Corrections::default(), None);
    let (cands, _) = library::preview(&lib, &input);
    assert!(lib.add(&cands).is_err());
    assert!(!src.path().join(library::MANIFEST).exists() && !src.path().join("sources").exists());
}

#[test]
fn importing_a_parent_folder_skips_the_librarys_own_copies() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("summilux.lcp"), SUMMILUX).unwrap();
    let mut lib = Library::open(&root.path().join("library")).unwrap();
    let input = library::import_input(vec![root.path().to_path_buf()], None, SourceChoice::Lcp, Corrections::default(), None);
    let (cands, _) = library::preview(&lib, &input);
    lib.add(&cands).unwrap();
    // The copy now sits in library/sources/; re-importing the parent finds one lens, not two.
    let (again, _) = library::preview(&lib, &input);
    assert_eq!(again.len(), 1);
    assert!(again[0].duplicate_of.is_some());
}

#[test]
fn building_an_empty_library_writes_nothing_and_adding_still_works() {
    let root = tempfile::tempdir().unwrap();
    let src = tempfile::tempdir().unwrap();
    std::fs::write(src.path().join("s.lcp"), SUMMILUX).unwrap();
    let dir = root.path().join("library");
    let mut lib = Library::open(&dir).unwrap();
    assert!(lib.build().is_err());
    assert!(!dir.join("build").exists(), "no build/ before the first profile");
    let input = library::import_input(vec![src.path().to_path_buf()], None, SourceChoice::Lcp, Corrections::default(), None);
    let (cands, _) = library::preview(&lib, &input);
    lib.add(&cands).unwrap();
    assert!(lib.build().is_ok());
}
