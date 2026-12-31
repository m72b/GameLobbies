use super::*;

fn file(root: &str, path: &str) -> ManifestFile {
    ManifestFile {
        root: root.into(),
        path: path.into(),
        size: 1,
        sha256: "a".repeat(64),
        modified: 1,
    }
}

fn manifest(files: Vec<ManifestFile>) -> Manifest {
    Manifest {
        format: FORMAT.into(),
        version: VERSION,
        snapshot_id: uuid::Uuid::new_v4().to_string(),
        created_at: 1,
        reason: "manual".into(),
        game: ManifestGame::default(),
        roots: vec![ManifestRoot { id: "main".into() }],
        fingerprint: fingerprint(&files),
        files,
    }
}

#[test]
fn only_plain_relative_paths_are_allowed() {
    for good in [
        "a",
        "a/b.sav",
        "Slot 1/save (2).dat",
        "ünï/☃",
        ".hidden",
        "a..b",
    ] {
        check_relative(good).unwrap_or_else(|_| panic!("{good}"));
    }
    for bad in [
        "", "/a", "a/", "a//b", ".", "..", "a/../b", "../a", "a\\b", "C:/x", "C:", "a:b", "nul",
        "CON.txt", "a/com1", "lpt9.sav", "COM¹", "a.", "a ", "a/b./c", "x\0", "x\n", "a*", "a?",
        "a|b", "<a>",
    ] {
        assert!(check_relative(bad).is_err(), "{bad:?}");
    }
    assert!(check_relative(&"x".repeat(1_025)).is_err());
    assert!(check_relative(&vec!["d"; 70].join("/")).is_err());
}

#[test]
fn a_manifest_must_be_consistent() {
    assert!(check_manifest(&manifest(vec![file("main", "a"), file("main", "b/c")])).is_ok());
    for bad in [
        vec![],
        vec![file("other", "a")],
        vec![file("main", "../a")],
        vec![file("main", "A.sav"), file("main", "a.SAV")],
        vec![file("main", "a"), file("main", "A/b")],
    ] {
        assert!(check_manifest(&manifest(bad)).is_err());
    }
    let mut tampered = manifest(vec![file("main", "a")]);
    tampered.files[0].size = 2;
    assert!(check_manifest(&tampered).is_err());
    let mut roots = manifest(vec![file("main", "a")]);
    roots.roots.push(ManifestRoot { id: "../x".into() });
    assert!(check_manifest(&roots).is_err());
    let mut huge = manifest(vec![file("main", "a"), file("main", "b")]);
    huge.files[0].size = u64::MAX;
    huge.fingerprint = fingerprint(&huge.files);
    assert!(check_manifest(&huge).is_err());
}

#[test]
fn unknown_manifest_versions_are_explained() {
    let mut value = serde_json::to_value(manifest(vec![file("main", "a")])).unwrap();
    let parse = |v: &serde_json::Value| parse_manifest(v.to_string().as_bytes());
    assert!(parse(&value).is_ok());
    value["version"] = 2.into();
    assert!(parse(&value)
        .unwrap_err()
        .to_string()
        .contains("newer version"));
    value["version"] = "1".into();
    assert!(parse(&value).is_err());
    value["format"] = "something".into();
    assert!(parse(&value).is_err());
    assert!(parse_manifest(b"not json").is_err());
}

#[test]
fn the_fingerprint_ignores_order_and_time_only() {
    let a = file("main", "a");
    let b = file("main", "b");
    let base = fingerprint(&[a.clone(), b.clone()]);
    assert_eq!(base, fingerprint(&[b.clone(), a.clone()]));
    let later = ManifestFile {
        modified: 99,
        ..a.clone()
    };
    assert_eq!(base, fingerprint(&[later, b.clone()]));
    let other = ManifestFile {
        sha256: "b".repeat(64),
        ..a
    };
    assert_ne!(base, fingerprint(&[other, b]));
}

#[test]
fn exclusions_match_names_and_paths() {
    let rules = clean_exclusions(&[
        " *.log ".into(),
        "cache\\".into(),
        "Logs/old*".into(),
        "".into(),
    ])
    .unwrap();
    assert_eq!(rules, ["*.log", "cache", "Logs/old*"]);
    for out in [
        "a.LOG",
        "x/b.log",
        "Cache/a.bin",
        "x/cache/y/z",
        "logs/old1/a.txt",
    ] {
        assert!(excluded(&rules, out), "{out}");
    }
    for kept in ["a.sav", "caches/a", "logs/new.txt", "x/logs/old1"] {
        assert!(!excluded(&rules, kept), "{kept}");
    }
    for bad in ["*", "**", "*.*", "a\nb"] {
        assert!(clean_exclusions(&[bad.into()]).is_err(), "{bad:?}");
    }
    assert!(clean_exclusions(&["x".repeat(201)]).is_err());
}

#[test]
fn too_little_space_is_reported_with_numbers() {
    let place = Path::new("X:\\store");
    assert!(enough_space(None, u64::MAX, place).is_ok());
    assert!(enough_space(Some(SPACE_MARGIN + 10), 10, place).is_ok());
    let error = enough_space(Some(1024 * 1024), 5 * 1024 * 1024, place)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("69 MB are needed and 1 MB are free"),
        "{error}"
    );
}

#[cfg(windows)]
#[test]
fn free_space_is_read_for_folders_that_do_not_exist_yet() {
    assert!(free_space(&std::env::temp_dir().join("not").join("there")).unwrap() > 0);
}
