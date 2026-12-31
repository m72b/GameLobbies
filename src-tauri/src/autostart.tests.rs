use super::*;
use std::path::PathBuf;

#[test]
fn the_run_value_quotes_the_exe_path_and_adds_the_flag() {
    let exe = PathBuf::from(r"C:\Users\Some One\AppData\Local\GameLobbies\GameLobbies.exe");
    assert_eq!(
        run_value(&exe),
        r#""C:\Users\Some One\AppData\Local\GameLobbies\GameLobbies.exe" --autostart"#
    );
    assert_eq!(
        run_value(Path::new(r"\\?\C:\Apps\gl.exe")),
        r#""C:\Apps\gl.exe" --autostart"#
    );
    assert_eq!(VALUE_NAME, "GameLobbies");
    assert_eq!(OLD_VALUE_NAME, "Game Lobby");
}

#[test]
fn the_value_of_the_old_name_is_always_removed() {
    let exe = Path::new(r"C:\Users\me\AppData\Local\GameLobbies\GameLobbies.exe");
    let old = r#""C:\Users\me\AppData\Local\Game Lobby\game-lobby.exe" --autostart"#;
    assert_eq!(plan(true, None, exe), Plan::Write(run_value(exe)));
    assert_eq!(plan_old(Some(old)), Plan::Remove);
    assert_eq!(plan(true, Some(&run_value(exe)), exe), Plan::Keep);
    assert_eq!(plan(false, None, exe), Plan::Keep);
    assert_eq!(plan_old(Some("anything")), Plan::Remove);
    assert_eq!(plan_old(None), Plan::Keep);
}

#[test]
fn the_old_value_is_removed_only_after_the_new_one_is_in_place() {
    let source = include_str!("autostart.rs");
    let body = &source[source.find("pub fn reconcile").unwrap()..];
    let body = &body[..body.find("\n}\n").or_else(|| body.find("\n}\r\n")).unwrap()];
    let write_new = body.find("registry::write(VALUE_NAME").unwrap();
    let remove_old = body.find("registry::remove(OLD_VALUE_NAME").unwrap();
    assert!(write_new < remove_old);
    assert!(body[write_new..remove_old].contains(")?;"));
}

#[test]
fn reconcile_plan_follows_the_setting() {
    let exe = Path::new(r"C:\Apps\gl.exe");
    let good = run_value(exe);
    assert_eq!(plan(true, None, exe), Plan::Write(good.clone()));
    assert_eq!(plan(true, Some(&good), exe), Plan::Keep);
    assert_eq!(
        plan(true, Some(r#""C:\Old\gl.exe" --autostart"#), exe),
        Plan::Write(good.clone())
    );
    assert_eq!(
        plan(true, Some(r"C:\Apps\gl.exe"), exe),
        Plan::Write(good.clone())
    );
    assert_eq!(plan(false, Some(&good), exe), Plan::Remove);
    assert_eq!(plan(false, Some("something else"), exe), Plan::Remove);
    assert_eq!(plan(false, None, exe), Plan::Keep);
}

#[test]
fn the_autostart_flag_is_recognised_only_as_a_whole_argument() {
    assert!(started_by_autostart(["GameLobbies.exe", "--autostart"]));
    assert!(!started_by_autostart(["GameLobbies.exe"]));
    assert!(!started_by_autostart(["GameLobbies.exe", "--autostarted"]));
    assert!(!started_by_autostart(Vec::<String>::new()));
}

#[test]
fn only_the_current_user_hive_is_used() {
    let source = include_str!("autostart.rs");
    let code = &source[..source.find("#[cfg(test)]").unwrap()];
    assert!(code.contains("HKEY_CURRENT_USER"));
    assert!(!code.contains("HKEY_LOCAL_MACHINE"));
}
