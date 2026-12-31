use super::*;
use crate::save_backups::tests::{ctl, Fixture};
use std::path::PathBuf;

fn exported(f: &Fixture) -> (PathBuf, Snapshot) {
    f.write("a/slot 1.sav", "one");
    f.write("a/deep/ünï.sav", "two");
    f.write("b/world.dat", "three");
    let snapshot = f.back_up(&f.mapping("m1", &["a", "b"]));
    let target = f.root.join("out.zip");
    export(&f.store, &snapshot.id, &target, &ctl()).unwrap();
    (target, snapshot)
}

fn zip_with(f: &Fixture, entries: &[(&str, &[u8])]) -> PathBuf {
    let path = f.root.join(format!("{}.zip", uuid::Uuid::new_v4()));
    let mut zip = ZipWriter::new(std::fs::File::create(&path).unwrap());
    for (name, bytes) in entries {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
    path
}

fn manifest_for(files: Vec<(&str, &[u8])>) -> Manifest {
    use sha2::{Digest, Sha256};
    let files: Vec<files::ManifestFile> = files
        .into_iter()
        .map(|(path, bytes)| files::ManifestFile {
            root: "main".into(),
            path: path.into(),
            size: bytes.len() as u64,
            sha256: files::hex(&Sha256::digest(bytes)),
            modified: 1,
        })
        .collect();
    Manifest {
        format: files::FORMAT.into(),
        version: files::VERSION,
        snapshot_id: uuid::Uuid::new_v4().to_string(),
        created_at: 5,
        reason: "manual".into(),
        game: files::ManifestGame::default(),
        roots: vec![files::ManifestRoot { id: "main".into() }],
        fingerprint: files::fingerprint(&files),
        files,
    }
}

fn refused(f: &Fixture, archive: &Path) -> String {
    let error = match import(&f.db, &f.store, archive, "g1", "Test Game", &ctl()) {
        Ok(_) => panic!("the archive was accepted"),
        Err(e) => format!("{e:#}"),
    };
    assert!(f.tmp_is_empty());
    assert!(backups::snapshots(&f.db.lock(), None).unwrap().is_empty());
    error
}

#[test]
fn an_exported_backup_can_be_imported_on_another_pc_and_restored() {
    let here = Fixture::new();
    let (archive, original) = exported(&here);
    let there = Fixture::new();
    let imported = import(&there.db, &there.store, &archive, "g1", "Test Game", &ctl()).unwrap();
    let snapshot = imported.snapshot;
    assert_ne!(snapshot.id, original.id);
    assert_eq!((snapshot.files, snapshot.bytes), (3, 11));
    assert_eq!(snapshot.created_at, original.created_at);
    assert!(snapshot.pinned);
    assert_eq!(snapshot.reason, "import");
    assert_eq!(imported.origin.title, "Test Game");
    there.mapping("m1", &["saves two", "saves one"]);
    let guess =
        crate::save_restore::plan(&there.db, &there.store, &snapshot.id, "m1", None, &ctl())
            .unwrap();
    assert!(guess.folders_unsure);
    let pairs: crate::save_restore::Folders = [("folder-1", "folder-2"), ("folder-2", "folder-1")]
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .into();
    let plan = crate::save_restore::plan(
        &there.db,
        &there.store,
        &snapshot.id,
        "m1",
        Some(&pairs),
        &ctl(),
    )
    .unwrap();
    assert_eq!(plan.add, 3);
    let data = there.data();
    crate::save_restore::restore(
        &crate::save_restore::Place {
            db: &there.db,
            store: &there.store,
            data_dir: &data,
        },
        &snapshot.id,
        "m1",
        &crate::save_restore::Confirmed {
            plan_id: &plan.plan_id,
            different_route: false,
            folders: Some(&pairs),
        },
        &ctl(),
        &|| Ok(()),
    )
    .unwrap();
    assert_eq!(there.read("saves one/slot 1.sav").as_deref(), Some("one"));
    assert_eq!(there.read("saves one/deep/ünï.sav").as_deref(), Some("two"));
    assert_eq!(there.read("saves two/world.dat").as_deref(), Some("three"));
}

#[test]
fn an_archive_names_no_folder_of_this_pc() {
    let f = Fixture::new();
    let (archive, _) = exported(&f);
    let mut zip = ZipArchive::new(std::fs::File::open(archive).unwrap()).unwrap();
    let mut text = String::new();
    zip.by_name(MANIFEST)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    assert!(!text.contains("gl-saves-test") && !text.contains(":\\\\"));
}

#[test]
fn paths_that_leave_the_folder_are_refused() {
    let f = Fixture::new();
    for path in [
        "../evil.txt",
        "a/../../evil.txt",
        "C:/evil.txt",
        "a\\evil.txt",
        "nul",
    ] {
        let manifest = manifest_for(vec![(path, b"x")]);
        let json = serde_json::to_vec(&manifest).unwrap();
        let name = format!("files/main/{path}");
        let archive = zip_with(&f, &[(MANIFEST, &json), (&name, b"x")]);
        let error = refused(&f, &archive);
        assert!(error.contains("isn't allowed"), "{path}: {error}");
    }
    assert!(!f.root.join("evil.txt").exists());
}

#[test]
fn archives_that_do_not_match_their_list_are_refused() {
    let f = Fixture::new();
    let good = manifest_for(vec![("a.sav", b"data")]);
    let json = serde_json::to_vec(&good).unwrap();
    let entry = "files/main/a.sav";
    let cases: Vec<Vec<(&str, &[u8])>> = vec![
        vec![(MANIFEST, &json)],
        vec![
            (MANIFEST, &json),
            (entry, b"data"),
            ("files/main/extra", b"x"),
        ],
        vec![(MANIFEST, &json), (entry, b"dat!")],
        vec![
            (MANIFEST, &json),
            (entry, b"data and much more than listed"),
        ],
        vec![(MANIFEST, &json), ("files/main/other.sav", b"data")],
        vec![(entry, b"data")],
        vec![(MANIFEST, b"{}"), (entry, b"data")],
    ];
    for entries in cases {
        refused(&f, &zip_with(&f, &entries));
    }
    let mut newer = serde_json::to_value(&good).unwrap();
    newer["version"] = 99.into();
    let newer = newer.to_string();
    let archive = zip_with(&f, &[(MANIFEST, newer.as_bytes()), (entry, b"data")]);
    assert!(refused(&f, &archive).contains("newer version"));
    let text = f.write("not.zip", "hello");
    assert!(refused(&f, &text).contains(".zip"));
    let ok = zip_with(&f, &[(MANIFEST, &json), (entry, b"data")]);
    import(&f.db, &f.store, &ok, "g1", "Test Game", &ctl()).unwrap();
}

#[test]
fn a_damaged_backup_is_not_exported() {
    let f = Fixture::new();
    f.write("a/1.sav", "one");
    let snapshot = f.back_up(&f.mapping("m1", &["a"]));
    let manifest = f.store.manifest(&snapshot.id).unwrap();
    std::fs::write(f.store.file(&snapshot.id, &manifest.files[0]), "bad").unwrap();
    let target = f.write("out.zip", "an older export");
    assert!(export(&f.store, &snapshot.id, &target, &ctl()).is_err());
    assert_eq!(f.read("out.zip").as_deref(), Some("an older export"));
    let leftovers = std::fs::read_dir(&f.root)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
        .count();
    assert_eq!(leftovers, 0);
}
