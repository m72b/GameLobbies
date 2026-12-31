use super::fixtures::*;
use super::*;

#[test]
fn console_ids_follow_the_retroachievements_numbering() {
    let expected: [(&str, &[u32]); 14] = [
        ("nes", &[7, 81]),
        ("snes", &[3]),
        ("n64", &[2]),
        ("gb", &[4, 6]),
        ("gba", &[5]),
        ("nds", &[18, 78]),
        ("genesis", &[1, 10]),
        ("ps1", &[12]),
        ("ps2", &[21]),
        ("psp", &[41]),
        ("gc", &[16]),
        ("dreamcast", &[40]),
        ("saturn", &[39]),
        ("arcade", &[27]),
    ];
    for (system, ids) in expected {
        assert_eq!(console_ids(system), ids, "{system}");
    }
}

#[test]
fn other_systems_have_no_console_ids_and_are_not_hashable() {
    let dir = TempDir::new("mod");
    let path = dir.write("a.bin", b"x");
    for system in [
        "wii", "switch", "pc", "ps3", "xbox", "", "NES", "nes ", "unknown",
    ] {
        assert!(console_ids(system).is_empty(), "{system:?}");
        assert_eq!(
            identify(&path, system, &|| false),
            Err(Unhashable::System),
            "{system:?}"
        );
    }
}

#[test]
fn every_supported_system_has_ids_that_identify_returns() {
    let dir = TempDir::new("mod-ids");
    let path = dir.write("a.nes", &nes_file(32, true));
    let hashes = identify(&path, "nes", &|| false).unwrap();
    assert_eq!(
        hashes.iter().map(|h| h.console_id).collect::<Vec<_>>(),
        vec![7, 81]
    );
    assert!(hashes.iter().all(|h| h.md5 == hashes[0].md5));
    assert_eq!(hashes[0].md5.len(), 32);
    assert!(hashes[0]
        .md5
        .bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
}

#[test]
fn cancelling_before_any_work_returns_cancelled_without_opening_the_file() {
    let missing = std::path::Path::new("Z:\\no\\such\\folder\\a.nes");
    assert_eq!(
        identify(missing, "nes", &|| true),
        Err(Unhashable::Cancelled)
    );
}

#[test]
fn paths_without_a_usable_name_or_extension_are_unsupported() {
    assert_eq!(
        identify(std::path::Path::new(""), "nes", &never),
        Err(Unhashable::Format)
    );
    assert_eq!(
        identify(std::path::Path::new("rom"), "nes", &never),
        Err(Unhashable::Format)
    );
    assert_eq!(
        identify(std::path::Path::new("rom."), "nes", &never),
        Err(Unhashable::Format)
    );
}

#[test]
fn missing_files_are_unreadable_and_folders_are_unsupported() {
    let dir = TempDir::new("mod-missing");
    assert_eq!(
        identify(&dir.path().join("gone.gba"), "gba", &never),
        Err(Unhashable::Unreadable)
    );
    std::fs::create_dir_all(dir.path().join("folder.gba")).unwrap();
    assert_eq!(
        identify(&dir.path().join("folder.gba"), "gba", &never),
        Err(Unhashable::Format)
    );
}

#[test]
fn unsupported_formats_return_quickly_without_reading_anything() {
    let start = std::time::Instant::now();
    let missing = std::path::Path::new("Z:\\no\\such\\folder");
    for (system, name) in [
        ("ps2", "a.chd"),
        ("gc", "a.rvz"),
        ("nes", "a.7z"),
        ("n64", "a.exe"),
        ("saturn", "a.ccd"),
    ] {
        assert_eq!(
            identify(&missing.join(name), system, &never),
            Err(Unhashable::Format)
        );
    }
    assert!(start.elapsed() < std::time::Duration::from_secs(1));
}

#[test]
fn hashes_are_stable_between_runs() {
    let dir = TempDir::new("mod-stable");
    let path = dir.write("a.gb", &fill_image(40000));
    assert_eq!(
        identify(&path, "gb", &never).unwrap(),
        identify(&path, "gb", &never).unwrap()
    );
}
