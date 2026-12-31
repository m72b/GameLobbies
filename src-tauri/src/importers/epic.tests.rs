use super::*;
use serde_json::json;

#[test]
fn parses_launcher_manifests() {
    let game = parse_item(&json!({ "AppName": "Fortnite Game", "DisplayName": " Fortnite ", "InstallLocation": "C:/Epic/Fortnite" }), "x.item").unwrap();
    assert_eq!(game.id, "epic:Fortnite Game");
    assert_eq!(game.title, "Fortnite");
    assert_eq!(
        game.routes[0].launch_target,
        "com.epicgames.launcher://apps/Fortnite%20Game?action=launch&silent=true"
    );
    assert!(parse_item(&json!({ "InstallLocation": "x" }), "x.item").is_err());
}

#[test]
fn dll_only_install_folders_are_not_installed() {
    use crate::localscan::tests::TempDir;
    let dir = TempDir::new("epic-dll");
    dir.file("dlls/a.dll");
    dir.file("ok/bin/Game.exe");
    let item = |sub: &str| {
        let path = dir.path().join(sub).to_string_lossy().into_owned();
        parse_item(
            &json!({ "AppName": "A", "DisplayName": "A", "InstallLocation": path }),
            "x.item",
        )
        .unwrap()
    };
    assert!(!has_executable(&item("dlls")));
    assert!(has_executable(&item("ok")));
    assert!(has_executable(&item("missing")));
}
