use super::*;
use crate::localscan::tests::TempDir;

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn route() -> GameRoute {
    GameRoute {
        source_id: local::LOCAL_SOURCE.into(),
        store: "Custom".into(),
        launch_target: r"D:\Games\X\x.exe".into(),
        ..Default::default()
    }
}

#[cfg(windows)]
#[test]
fn any_file_type_is_accepted_and_scripts_are_fingerprinted() {
    let dir = TempDir::new("launch-types");
    let exe = Shortcut::read(text(&dir.file("G/game.exe"))).unwrap();
    assert!(exe.is_program() && exe.hash.is_none());
    for name in ["G/start.bat", "G/start.CMD", "G/game.jar", "G/run.ahk"] {
        let link = Shortcut::read(text(&dir.file(name))).unwrap();
        assert!(!link.is_program() && link.hash.is_some(), "{name}");
        assert!(link.prompt("x").contains("SHA-256"), "{name}");
        assert_eq!(link.folder(), dir.path().join("G"));
    }
    for bad in [r"\\server\share\x.bat", "start.bat", r"C:\missing\x.bat"] {
        assert!(Shortcut::read(bad.into()).is_err(), "{bad}");
    }
    assert!(Shortcut::read(text(&dir.path().join("G"))).is_err());
}

#[cfg(windows)]
#[test]
fn an_edited_script_or_shortcut_must_be_chosen_again() {
    let dir = TempDir::new("launch-types-edit");
    let script = dir.file("G/start.bat");
    let exe = dir.file("G/game.exe");
    let (to_script, to_exe) = (dir.path().join("s.lnk"), dir.path().join("e.lnk"));
    platform::create_shortcut(&to_script, &text(&script), "-a").unwrap();
    platform::create_shortcut(&to_exe, &text(&exe), "-a").unwrap();
    let direct = Shortcut::read(text(&script)).unwrap();
    let linked = Shortcut::read(text(&to_script)).unwrap();
    let program = Shortcut::read(text(&to_exe)).unwrap();
    assert_eq!((linked.args.as_str(), linked.hash.is_some()), ("-a", true));
    for link in [&direct, &linked, &program] {
        link.check_unchanged().unwrap();
    }
    std::fs::write(&script, "calc").unwrap();
    std::fs::write(&exe, "a game update").unwrap();
    assert!(direct.check_unchanged().is_err());
    assert!(linked.check_unchanged().is_err());
    program.check_unchanged().unwrap();
    platform::create_shortcut(&to_exe, &text(&exe), "-b").unwrap();
    assert!(program.check_unchanged().is_err());
}

#[cfg(windows)]
#[test]
fn shortcuts_the_confirmation_could_not_show_truthfully_are_refused() {
    let dir = TempDir::new("launch-types-spoof");
    let outer = dir.path().join("outer.lnk");
    for target in ["G/inner.lnk", "G/inner.url"] {
        platform::create_shortcut(&outer, &text(&dir.file(target)), "").unwrap();
        assert!(Shortcut::read(text(&outer)).is_err(), "{target}");
    }
    assert!(showable("-a  -b \"C:\\My Game\" "));
    assert!(!showable(&format!("-a{}& calc", " ".repeat(200))));
    assert!(!showable(&"x".repeat(MAX_ARGUMENTS + 1)));
}

#[test]
fn launch_types_follow_their_route_to_another_game() {
    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    let route = route();
    let file = r#"{"path":"D:\\a.exe","exe":"D:\\a.exe"}"#;
    store(&conn, "a", &route, "type:Direct", file).unwrap();
    store(&conn, "a", &route, SELECTED, "Direct").unwrap();
    hand_over(&conn, "a", "b", &route, false).unwrap();
    assert!(types(&conn, "a", &route).unwrap().is_empty());
    assert_eq!(
        selected(&conn, "b", &route).unwrap().as_deref(),
        Some("Direct")
    );
    hand_over(&conn, "b", "c", &route, true).unwrap();
    for id in ["b", "c"] {
        assert_eq!(types(&conn, id, &route).unwrap().len(), 1, "{id}");
    }
}

#[test]
fn internet_shortcuts_must_be_store_links() {
    let dir = TempDir::new("launch-types-url");
    let path = dir.file("play.url");
    std::fs::write(&path, "[InternetShortcut]\nURL=steam://run/570\n").unwrap();
    #[cfg(windows)]
    assert_eq!(Shortcut::read(text(&path)).unwrap().exe, "steam://run/570");
    for bad in [
        "https://example.com",
        r"file:///C:/Windows/System32/calc.exe",
    ] {
        std::fs::write(&path, format!("[InternetShortcut]\nURL={bad}\n")).unwrap();
        assert!(Shortcut::read(text(&path)).is_err(), "{bad}");
    }
}

#[test]
fn play_uses_the_selected_launch_type_only_while_it_exists() {
    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    let route = route();
    let file = r#"{"path":"D:\\a.bat","exe":"D:\\a.bat","args":"","cwd":"","hash":"x"}"#;
    for name in ["Launcher", "Direct"] {
        store(&conn, "g", &route, &format!("{TYPE}{name}"), file).unwrap();
    }
    store(&conn, "g", &route, CONFIGURE, file).unwrap();
    let found = types(&conn, "g", &route).unwrap();
    let names: Vec<_> = found.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["Launcher", "Direct"]);
    assert_eq!(selected(&conn, "g", &route).unwrap(), None);
    store(&conn, "g", &route, SELECTED, "Direct").unwrap();
    assert_eq!(
        selected(&conn, "g", &route).unwrap().as_deref(),
        Some("Direct")
    );
    clear(&conn, "g", &route, "type:Direct").unwrap();
    assert_eq!(selected(&conn, "g", &route).unwrap(), None);
    assert!(check_new_name(&found, "launcher").is_err());
    assert!(check_new_name(&found, "Mods").is_ok());
}
