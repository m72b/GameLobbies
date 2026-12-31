use super::*;

#[test]
fn title_cases_itch_folder_names() {
    assert_eq!(title_case("celeste_classic"), "Celeste Classic");
    assert_eq!(title_case("a--short-hike"), "A Short Hike");
}

#[test]
fn expands_environment_variables() {
    std::env::set_var("LOBBY_TEST_DIR", r"C:\Games");
    assert_eq!(expand_path(r#""%LOBBY_TEST_DIR%\Foo""#), r"C:\Games\Foo");
    assert_eq!(expand_path("%LOBBY_MISSING_VAR%"), "%LOBBY_MISSING_VAR%");
}

#[test]
fn picks_the_best_named_executable() {
    let dir = std::env::temp_dir().join(format!("lobby-exe-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    for f in ["unins000.exe", "launcher.exe", "bin/Hollow Knight.exe"] {
        std::fs::write(dir.join(f), b"").unwrap();
    }
    let entry = RegistryEntry {
        key: "k".into(),
        values: [("displayname".into(), "Hollow Knight".into())].into(),
    };
    let exe = executable_path(&entry, &dir.to_string_lossy()).unwrap();
    assert!(exe.to_string_lossy().ends_with("Hollow Knight.exe"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(windows)]
#[test]
fn reads_the_registry_and_treats_missing_keys_as_empty() {
    let entries = query_registry(r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion").unwrap();
    assert!(entries[0].values.contains_key("productname"));
    assert!(
        query_registry(r"HKCU\SOFTWARE\GameLobbiesDefinitelyMissing")
            .unwrap()
            .is_empty()
    );
}
