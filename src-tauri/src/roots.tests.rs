use super::*;
use crate::localscan::tests::TempDir;

fn guard() -> RootGuard {
    RootGuard {
        containers: vec![
            r"c:\program files".into(),
            r"c:\program files (x86)".into(),
            r"c:\users\me".into(),
        ],
        trees: vec![r"c:\windows".into(), r"c:\users\me\appdata\roaming".into()],
        emulator_trees: vec![],
    }
}

#[test]
fn root_paths_are_normalized_and_bad_ones_rejected() {
    let g = guard();
    assert_eq!(
        normalize_root_path(" d:/Roms//PS2/ ", &g).unwrap(),
        (r"D:\Roms\PS2".into(), r"d:\roms\ps2".into())
    );
    assert_eq!(normalize_root_path("e:\\", &g).unwrap().0, r"E:\");
    assert!(normalize_root_path(r"C:\Program Files\RetroArch", &g).is_ok());
    assert!(normalize_root_path(r"C:\Users\me\Emulators", &g).is_ok());
    for bad in [
        "",
        "   ",
        "Roms",
        r"Roms\PS2",
        r"\Roms",
        "D:Roms",
        r"\\server\share\roms",
        "//server/share",
        r"\\?\D:\Roms",
        r"\\.\D:\Roms",
        r"D:\Roms\..\Other",
        r"D:\Roms\.\PS2",
        "D:\\Roms\0x",
        "D:\\Roms\nx",
        r"D:\Roms\a:stream",
        r"D:\Roms\what?",
        r"D:\Roms\CON",
        r"D:\Roms\nul.txt",
        r"D:\Roms\com1",
        r"D:\Roms\trailing.",
        r"D:\Roms\trailing \x",
        r"C:\",
        r"C:\Windows",
        r"c:\windows\system32",
        r"C:\Program Files",
        r"C:\Program Files (x86)",
        r"C:\Users",
        r"C:\Users\me",
        r"C:\Users\me\AppData\Roaming",
        r"C:\Users\me\AppData\Roaming\Emu",
        r"C:\Users\me\AppData",
    ] {
        assert!(
            normalize_root_path(bad, &g).is_err(),
            "{bad:?} should be rejected"
        );
    }
    let long = format!(r"D:\{}", "a".repeat(MAX_ROOT_CHARS));
    assert!(normalize_root_path(&long, &g).is_err());
}

#[test]
fn roots_are_unique_not_nested_and_must_exist() {
    let db = crate::db::Db::memory().unwrap();
    let conn = db.lock();
    let dir = TempDir::new("roots");
    let roms = dir.dir("Roms");
    let ps2 = dir.dir("Roms/PS2");
    let emus = dir.dir("Emulators");
    let other = dir.dir("Other");
    let file = dir.file("file.txt");
    let g = RootGuard::default();
    let added = add(&conn, "games", &roms.to_string_lossy(), &g).unwrap();
    assert!(added.enabled);
    assert!(!added.online, "online is only filled in outside the lock");
    assert!(with_online(vec![added.clone()])[0].online);
    assert_eq!(added.kind, "games");
    let upper = roms.to_string_lossy().to_uppercase();
    assert!(
        add(&conn, "games", &upper, &g).is_err(),
        "duplicate (case-insensitive)"
    );
    assert!(add(&conn, "games", &format!("{}\\", roms.display()), &g).is_err());
    assert!(
        add(&conn, "games", &ps2.to_string_lossy(), &g).is_err(),
        "nested inside"
    );
    assert!(
        add(&conn, "games", &dir.path().to_string_lossy(), &g).is_err(),
        "contains"
    );
    assert!(
        add(&conn, "emulators", &roms.to_string_lossy(), &g).is_err(),
        "same folder"
    );
    let inside = add(&conn, "emulators", &ps2.to_string_lossy(), &g).unwrap();
    assert_eq!(inside.kind, "emulators", "emulators inside a games root");
    assert!(add(&conn, "emulators", &emus.to_string_lossy(), &g).is_ok());
    let nested_emus = dir.dir("Emulators/Dolphin");
    assert!(add(&conn, "emulators", &nested_emus.to_string_lossy(), &g).is_err());
    assert!(
        add(&conn, "games", &emus.to_string_lossy(), &g).is_err(),
        "games on an emulator root (same folder)"
    );
    let games_in_emus = dir.dir("Emulators/My Roms");
    assert!(add(&conn, "games", &games_in_emus.to_string_lossy(), &g).is_ok());
    assert!(
        add(&conn, "emulators", &dir.path().to_string_lossy(), &g).is_err(),
        "contains an emulator root"
    );
    assert!(add(&conn, "games", &other.to_string_lossy(), &g).is_ok());
    assert!(
        add(&conn, "games", &file.to_string_lossy(), &g).is_err(),
        "a file"
    );
    let missing = dir.path().join("missing");
    assert!(add(&conn, "games", &missing.to_string_lossy(), &g).is_err());
    assert!(add(&conn, "other", &emus.to_string_lossy(), &g).is_err());
    assert_eq!(list(&conn).unwrap().len(), 5);
    let all = list(&conn).unwrap();
    let root = |kind: &str, path: &Path| {
        all.iter()
            .find(|r| r.kind == kind && root_key(r) == crate::localscan::key_of(path))
            .unwrap()
            .clone()
    };
    let roms_root = root("games", &roms);
    assert_eq!(
        nested_roots(&roms_root, &all),
        [crate::localscan::key_of(&ps2)].into()
    );
    let emus_root = root("emulators", &emus);
    assert_eq!(
        nested_roots(&emus_root, &all),
        [crate::localscan::key_of(&games_in_emus)].into()
    );
    assert!(nested_roots(&root("emulators", &ps2), &all).is_empty());
    set_enabled(&conn, &added.id, false).unwrap();
    assert!(!get(&conn, &added.id).unwrap().unwrap().enabled);
    assert!(set_enabled(&conn, "nope", true).is_err());
    let own = RootGuard::from_environment(&emus);
    assert!(normalize_root_path(&emus.to_string_lossy(), &own).is_err());
}

#[test]
fn emulator_roots_refuse_downloads_desktop_and_temp() {
    let dir = TempDir::new("roots-emu-guard");
    let downloads = dir.dir("me/Downloads");
    let inside = dir.dir("me/Downloads/Dolphin");
    let desktop = dir.dir("me/Desktop");
    let fine = dir.dir("me/Emulators");
    let key = |p: &Path| normalize_path(&p.to_string_lossy()).unwrap();
    let g = RootGuard {
        emulator_trees: vec![key(&downloads), key(&desktop)],
        ..Default::default()
    };
    for bad in [&downloads, &inside, &desktop, &dir.path().join("me")] {
        assert!(
            prepare("emulators", &bad.to_string_lossy(), &g).is_err(),
            "{bad:?}"
        );
    }
    assert!(prepare("emulators", &fine.to_string_lossy(), &g).is_ok());
    assert!(prepare("games", &inside.to_string_lossy(), &g).is_ok());
    let real = RootGuard::from_environment(Path::new(r"C:\NoSuchGameLobbiesData"));
    assert!(prepare("emulators", &fine.to_string_lossy(), &real).is_err());
}

#[test]
fn launcher_folders_refuse_downloads_desktop_and_temp() {
    let dir = TempDir::new("roots-launcher-guard");
    let downloads = dir.dir("me/Downloads");
    let inside = dir.dir("me/Downloads/Arcade");
    let desktop = dir.dir("me/Desktop");
    let fine = dir.dir("me/Games/Arcade");
    let key = |p: &Path| normalize_path(&p.to_string_lossy()).unwrap();
    let g = RootGuard {
        emulator_trees: vec![key(&downloads), key(&desktop)],
        ..Default::default()
    };
    for bad in [&downloads, &inside, &desktop, &dir.path().join("me")] {
        let e = prepare_launcher_folder(&bad.to_string_lossy(), &g).unwrap_err();
        assert!(e.to_string().contains("Downloads"), "{bad:?}: {e}");
        assert!(prepare("games", &bad.to_string_lossy(), &g).is_ok());
    }
    assert!(prepare_launcher_folder(&fine.to_string_lossy(), &g).is_ok());
    let real = RootGuard::from_environment(Path::new(r"C:\NoSuchGameLobbiesData"));
    assert!(prepare_launcher_folder(&fine.to_string_lossy(), &real).is_err());
}

#[cfg(windows)]
#[test]
fn links_are_refused_and_resolved_before_the_guard() {
    let dir = TempDir::new("roots-links");
    let real = dir.dir("Real");
    let protected = dir.dir("Protected Folder");
    let link = dir.path().join("Link");
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&link)
        .arg(&protected)
        .output()
        .unwrap();
    assert!(made.status.success());
    let g = RootGuard {
        trees: vec![normalize_path(&protected.to_string_lossy()).unwrap()],
        ..Default::default()
    };
    let err = prepare("games", &link.to_string_lossy(), &g).unwrap_err();
    assert!(err.to_string().contains("link"), "{err}");
    dir.dir("Protected Folder/Sub");
    assert!(prepare("games", &link.join("Sub").to_string_lossy(), &g).is_err());
    let short = RootGuard {
        trees: vec![
            normalize_path(&crate::platform::short_path(&protected).to_string_lossy()).unwrap(),
        ],
        ..Default::default()
    };
    assert!(prepare("games", &link.join("Sub").to_string_lossy(), &short).is_err());
    assert!(prepare("games", &protected.join("Sub").to_string_lossy(), &short).is_err());
    let short_sub = crate::platform::short_path(&protected.join("Sub"));
    assert!(prepare("games", &short_sub.to_string_lossy(), &g).is_err());
    assert!(prepare("games", &real.to_string_lossy(), &short).is_ok());
    let ok = prepare("games", &real.to_string_lossy(), &g).unwrap();
    assert_eq!(ok.1, normalize_path(&real.to_string_lossy()).unwrap());
    std::fs::remove_dir(&link).unwrap();
    assert!(!crate::platform::is_remote_drive(&real.to_string_lossy()));
}
