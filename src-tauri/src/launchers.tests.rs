use super::*;
use crate::db::Db;
use crate::localscan::tests::TempDir;

fn launcher(exe: &str, kind: &str) -> CustomLauncher {
    CustomLauncher {
        id: "heroic".into(),
        name: "Heroic".into(),
        icon_kind: "builtin".into(),
        icon_value: "rocket".into(),
        color: "#4F8CFF".into(),
        executable: exe.into(),
        args_template: "--start {target}".into(),
        target_kind: kind.into(),
        target_kinds: vec![],
        working_dir: None,
        start_mode: Default::default(),
        sort_order: 0,
        created_at: 1,
        available: false,
    }
}

fn input(kind: &str) -> LauncherInput {
    LauncherInput {
        id: None,
        name: "Heroic".into(),
        icon_kind: "builtin".into(),
        icon_value: "rocket".into(),
        color: "#4f8cff".into(),
        args_template: "--start {target}".into(),
        target_kind: kind.into(),
        target_kinds: vec![],
        working_dir: "executable".into(),
        use_executable_pick: true,
        no_program: false,
        use_folder_pick: false,
        start_mode: None,
    }
}

fn ctx<'a>(
    stored: Option<&'a CustomLauncher>,
    exe: Option<&str>,
    icons: &'a dyn Fn(&str) -> bool,
) -> SaveContext<'a> {
    SaveContext {
        stored,
        executable_pick: exe.map(Into::into),
        folder_pick: None,
        has_games: false,
        used_kinds: vec![],
        icon_exists: icons,
    }
}

const EXE: &str = r"D:\Launchers\Heroic\Heroic.exe";

#[test]
fn the_executable_comes_only_from_a_pick_or_the_stored_value() {
    let none = |_: &str| false;
    let mut no_pick = input("identifier");
    no_pick.use_executable_pick = false;
    assert!(accept_renderer_launcher(no_pick.clone(), ctx(None, Some(EXE), &none)).is_err());
    assert!(accept_renderer_launcher(input("identifier"), ctx(None, None, &none)).is_err());
    let accepted =
        accept_renderer_launcher(input("identifier"), ctx(None, Some(EXE), &none)).unwrap();
    assert!(accepted.used_executable_pick);
    assert_eq!(accepted.launcher.executable, EXE);
    assert!(check_id(&accepted.launcher.id).is_ok());
    let stored = accepted.launcher;
    let mut edit = input("identifier");
    edit.id = Some(stored.id.clone());
    edit.use_executable_pick = false;
    edit.name = "Heroic Games".into();
    let kept = accept_renderer_launcher(
        edit.clone(),
        ctx(Some(&stored), Some(r"C:\Other\x.exe"), &none),
    )
    .unwrap();
    assert_eq!(kept.launcher.executable, EXE);
    assert_eq!(kept.launcher.id, stored.id);
    assert!(!kept.used_executable_pick);
    for bad in [
        r"\\server\share\x.exe",
        r"D:\Launchers\run.bat",
        r"D:\Launchers\run.cmd",
        r"D:\Launchers\run.ps1",
        "x.exe",
        "steam://run/1",
        r"C:x.exe",
    ] {
        assert!(
            accept_renderer_launcher(input("identifier"), ctx(None, Some(bad), &none)).is_err(),
            "{bad}"
        );
    }
    assert!(accept_renderer_launcher(edit, ctx(None, Some(EXE), &none)).is_err());
    let raw = serde_json::json!({
        "name": "x", "iconKind": "builtin", "iconValue": "rocket", "color": "#000000",
        "targetKind": "file", "workingDir": "executable", "executable": EXE
    });
    assert!(serde_json::from_value::<LauncherInput>(raw).is_err());
}

#[test]
fn working_folders_icons_and_target_kinds_follow_the_rules() {
    let none = |_: &str| false;
    let mut folder = input("file");
    folder.working_dir = "folder".into();
    assert!(accept_renderer_launcher(folder.clone(), ctx(None, Some(EXE), &none)).is_err());
    folder.use_folder_pick = true;
    let mut c = ctx(None, Some(EXE), &none);
    c.folder_pick = Some(r"D:\Mods".into());
    let saved = accept_renderer_launcher(folder, c).unwrap().launcher;
    assert_eq!(saved.working_dir.as_deref(), Some(r"D:\Mods"));
    let mut bad_dir = input("file");
    bad_dir.working_dir = "C:\\Windows".into();
    assert!(accept_renderer_launcher(bad_dir, ctx(None, Some(EXE), &none)).is_err());

    let mut icon = input("file");
    icon.icon_value = "not-an-icon".into();
    assert!(accept_renderer_launcher(icon.clone(), ctx(None, Some(EXE), &none)).is_err());
    icon.icon_kind = "image".into();
    icon.icon_value = format!("launcher-icon-{}.png", "a".repeat(32));
    assert!(accept_renderer_launcher(icon.clone(), ctx(None, Some(EXE), &none)).is_err());
    let all = |_: &str| true;
    assert!(accept_renderer_launcher(icon.clone(), ctx(None, Some(EXE), &all)).is_ok());
    for bad in [
        "../library.sqlite".to_string(),
        "hero-g-1.png".to_string(),
        "launcher-icon-x.svg".to_string(),
        format!("launcher-icon-{}.svg", "a".repeat(32)),
        format!("launcher-icon-{}.png\\..\\x", "a".repeat(32)),
        format!("LAUNCHER-ICON-{}.png", "a".repeat(32)),
    ] {
        icon.icon_value = bad.clone();
        assert!(
            accept_renderer_launcher(icon.clone(), ctx(None, Some(EXE), &all)).is_err(),
            "{bad}"
        );
    }

    let stored = validate(launcher(EXE, "identifier")).unwrap();
    let mut change = input("file");
    change.id = Some(stored.id.clone());
    change.use_executable_pick = false;
    let mut c = ctx(Some(&stored), None, &none);
    c.has_games = true;
    c.used_kinds = vec![TargetKind::Identifier];
    assert!(accept_renderer_launcher(change.clone(), c).is_err());
    let mut c = ctx(Some(&stored), None, &none);
    c.has_games = true;
    c.used_kinds = vec![TargetKind::Identifier];
    let mut both = change.clone();
    both.target_kinds = vec!["identifier".into(), "file".into(), "file".into()];
    let saved = accept_renderer_launcher(both, c).unwrap().launcher;
    assert_eq!(
        saved.target_kinds,
        ["file", "identifier"],
        "canonical order, no repeats"
    );
    assert_eq!(saved.target_kind, "file");
    assert!(accept_renderer_launcher(change, ctx(Some(&stored), None, &none)).is_ok());
    let mut none_kind = input("file");
    none_kind.target_kind = String::new();
    assert!(accept_renderer_launcher(none_kind, ctx(None, Some(EXE), &none)).is_err());
    let mut bad_kind = input("url");
    bad_kind.use_executable_pick = true;
    assert!(accept_renderer_launcher(bad_kind, ctx(None, Some(EXE), &none)).is_err());
}

#[test]
fn colours_must_be_six_digit_hex() {
    assert_eq!(check_color("#4F8CFF").unwrap(), "#4f8cff");
    assert_eq!(check_color("#000000").unwrap(), "#000000");
    for bad in [
        "",
        "#fff",
        "#ffff",
        "#4f8cff00",
        "4f8cff",
        "#4f8cfg",
        "red",
        "#4f8cff;background:url(x)",
        " #4f8cff",
        "#４f8cff",
    ] {
        assert!(check_color(bad).is_err(), "{bad}");
    }
}

#[test]
fn names_ids_and_icons_are_checked() {
    assert_eq!(check_name("  Heroic  ").unwrap(), "Heroic");
    assert!(check_name("").is_err());
    assert!(check_name("a\nb").is_err());
    assert!(check_name(&"x".repeat(MAX_NAME_CHARS + 1)).is_err());
    assert!(check_id("abc-123_X").is_ok());
    let long = "x".repeat(65);
    for bad in ["", "a b", "a/b", "a:b", long.as_str()] {
        assert!(check_id(bad).is_err(), "{bad}");
    }
    for name in BUILTIN_ICONS {
        assert!(check_icon("builtin", name).is_ok());
    }
    assert!(check_icon("builtin", "skull-and-bones").is_err());
    assert!(check_icon("svg", "rocket").is_err());
    assert!(check_icon("image", "rocket").is_err());
}

#[test]
fn identifiers_are_short_plain_and_never_options_or_paths() {
    for (raw, want) in [
        (
            "1a2b3c4d-0000-1111-2222-333344445555",
            "1a2b3c4d-0000-1111-2222-333344445555",
        ),
        ("  Hollow Knight  ", "Hollow Knight"),
        ("legendary:Fortnite@main#1", "legendary:Fortnite@main#1"),
        (
            "Tom and Jerry (1999), 'Gold'+!",
            "Tom and Jerry (1999), 'Gold'+!",
        ),
        ("a.b_c", "a.b_c"),
        ("x-", "x-"),
        ("user@host", "user@host"),
        ("Game: Subtitle", "Game: Subtitle"),
        ("1:2", "1:2"),
    ] {
        assert_eq!(check_identifier(raw).unwrap(), want, "{raw}");
    }
    for bad in [
        "",
        "   ",
        "-fullscreen",
        "--exec=calc",
        " -x",
        "/c",
        "/S",
        "a/b",
        r"a\b",
        r"\\server\share",
        r"C:\Windows\System32\calc.exe",
        "..",
        "a..b",
        "game\n--x",
        "game\t",
        "game\r",
        "\u{0}",
        "a\"b",
        "a;b",
        "a|b",
        "a<b",
        "a>b",
        "a%PATH%",
        "a^b",
        "a`b",
        "a$b",
        "a*b",
        "a?b",
        "a=b",
        "a{target}",
        "Tom & Jerry",
        "&",
        "@args.txt",
        " @x",
        "@",
        "C:evil.exe",
        "c:",
        "Z:x y",
        "a\u{FF3C}b",
        "a\u{2215}b",
        "a\u{FF0F}b",
        "C\u{FF1A}x",
        "a\u{FF0E}\u{FF0E}b",
        "\u{FF0D}x",
        "Pokémon",
    ] {
        assert!(check_identifier(bad).is_err(), "{bad:?}");
    }
    assert!(check_identifier(&"a".repeat(MAX_IDENTIFIER_CHARS)).is_ok());
    assert!(check_identifier(&"a".repeat(MAX_IDENTIFIER_CHARS + 1)).is_err());
}

#[test]
fn options_that_run_other_programs_are_refused_in_launcher_templates() {
    for bad in crate::launch::tests::DEBUGGING_TEMPLATES {
        let template = bad.replace("{rom}", TARGET);
        let e = check_launcher_template(&template, EXE)
            .unwrap_err()
            .to_string();
        assert!(e.contains("not allowed"), "{template}: {e}");
        assert!(!e.contains("emulator"), "{e}");
    }
    assert!(check_launcher_template("--start {target}", EXE).is_ok());
    let e = check_launcher_template("\"{target}", EXE)
        .unwrap_err()
        .to_string();
    assert!(e.contains("launcher") && !e.contains("emulator"), "{e}");
}

#[test]
fn launch_changes_are_confirmed_and_cosmetic_ones_are_not() {
    let stored = validate(launcher(EXE, "identifier")).unwrap();
    assert!(needs_confirmation(None, &stored), "a new launcher");
    let mut same = stored.clone();
    assert!(!needs_confirmation(Some(&stored), &same), "unchanged");
    same.name = "Heroic Games".into();
    same.color = "#000000".into();
    same.icon_value = "star".into();
    same.sort_order = 3;
    assert!(
        !needs_confirmation(Some(&stored), &same),
        "name, icon, colour"
    );
    let changes: [fn(&mut CustomLauncher); 4] = [
        |l: &mut CustomLauncher| l.executable = r"D:\Other\x.exe".into(),
        |l: &mut CustomLauncher| l.args_template = "--run {target}".into(),
        |l: &mut CustomLauncher| l.target_kinds = vec!["file".into()],
        |l: &mut CustomLauncher| l.working_dir = Some(r"D:\Mods".into()),
    ];
    let mut more = stored.clone();
    more.target_kinds = vec!["file".into(), "identifier".into()];
    assert!(needs_confirmation(Some(&stored), &more));
    for change in changes {
        let mut next = stored.clone();
        change(&mut next);
        assert!(needs_confirmation(Some(&stored), &next));
    }

    let mut shown = stored.clone();
    shown.args_template = r#"-p "My Profile" {target} --fullscreen"#.into();
    let text = confirmation_prompt(&shown).unwrap();
    assert!(text.contains("Name: Heroic"), "{text}");
    assert!(text.contains(EXE), "{text}");
    assert!(
        text.contains("  1. -p\n  2. My Profile\n  3. {target}\n  4. --fullscreen"),
        "{text}"
    );
    assert!(text.contains("{target} is the game's identifier"), "{text}");
    assert!(
        text.contains(r"D:\Launchers\Heroic"),
        "working folder: {text}"
    );
    shown.args_template = "--silent".into();
    shown.working_dir = Some(r"D:\Mods".into());
    let text = confirmation_prompt(&shown).unwrap();
    assert!(text.contains("  1. --silent\n  2. {target}"), "{text}");
    assert!(text.contains(r"  D:\Mods"), "{text}");
    let raw = CustomLauncher {
        executable: "D:\\Launchers\\\u{202e}exe.gnp\\Heroic.exe".into(),
        args_template: "--a\u{7}b {target}".into(),
        working_dir: Some("D:\\Mods\n\u{2066}x".into()),
        ..shown.clone()
    };
    let text = confirmation_prompt(&raw).unwrap();
    assert!(
        text.starts_with(
            "Save this launcher?\n\nProgram:\n  D:\\Launchers\\<U+202E>exe.gnp\\Heroic.exe\n\nAny game in your library can then be linked to this launcher without asking again; it runs this command with that game's own store id.\n\nArguments (one per line; {target} is the game's identifier):\n  1. --a<U+0007>b\n  2. {target}\n\nWorking folder:\n  D:\\Mods<U+000A><U+2066>x\n\nName: Heroic\n"
        ),
        "{text}"
    );
    assert!(!text.contains(['\u{202e}', '\u{2066}', '\u{7}']));
}

#[test]
fn bad_templates_are_refused_with_the_emulator_rules() {
    let exe = r"D:\Launchers\Heroic\Heroic.exe";
    for good in [
        "",
        "{target}",
        "--start {target}",
        "\"{target}\" --fullscreen",
        "/silent {target}",
        r"--config config\heroic.json {target}",
        r"--config D:\Launchers\Heroic\config.json {target}",
        "-p Default {target} {target}",
        "--set-volume=50 {target}",
    ] {
        assert!(check_launcher_template(good, exe).is_ok(), "{good}");
    }
    for bad in [
        r"-L C:\Users\Me\Downloads\evil.dll {target}",
        r"-L D:\Launchers\Other\x.dll {target}",
        r"-L D:\Launchers\Heroic\..\Other\x.dll {target}",
        r"-L ..\evil.dll {target}",
        r"-L cores\..\..\evil.dll {target}",
        r"-L \evil.dll {target}",
        "-L /Users/me/evil.dll {target}",
        r"-L \\attacker\share\evil.dll {target}",
        "-L //attacker/share/evil.dll {target}",
        "-L C:evil.dll {target}",
        r"-LC:\evil.dll {target}",
        r"--core=C:\evil.dll {target}",
        "--script=https://evil.example/x.lua {target}",
        "{target} & calc.exe",
        "{target} | calc",
        "{target} > out.txt",
        "%COMSPEC% /c calc",
        "^& calc",
        "`calc`",
        "{target}\ncalc.exe",
        "{target}\tx",
        "-L /evil.dll {target}",
        "-L C\u{FF1A}\u{FF3C}Users\u{FF3C}Me\u{FF3C}evil.dll {target}",
        "-L \u{2215}Users\u{2215}evil.dll {target}",
        "\u{FF02}-L C:\\x.dll\u{FF02} {target}",
        "\"{target}",
        "-x{target}",
        "/x{target}",
        "@{target}",
        "--id={target}",
        "moshortcut://{target}",
        "{target}.json",
        "{rom}",
        "{romdir}",
        "{Target}",
        "{target",
        "target}",
        "{{target}}",
        "{}",
    ] {
        assert!(
            check_launcher_template(bad, exe).is_err(),
            "{bad} should be refused"
        );
    }
    assert!(check_launcher_template(&"a ".repeat(1_500), exe).is_err());
    assert!(check_launcher_template("{target}", "heroic.exe").is_err());
}

#[test]
fn the_target_is_exactly_one_argument() {
    for target in [
        r"D:\Games\Simple",
        r"D:\My Games\Game (USA) [!]",
        r#"D:\Games\Quote"d & more"#,
        r"D:\Games\100% & ^done %PATH%",
        r#"D:\Games\" --evil "x"#,
        r"D:\Games\{target}",
        "Tom & Jerry (1999)",
        "a b c",
    ] {
        assert_eq!(
            build_argv("--start {target} -x", target).unwrap(),
            ["--start", target, "-x"],
            "{target}"
        );
        assert_eq!(
            build_argv("--fullscreen", target).unwrap(),
            ["--fullscreen", target]
        );
        assert_eq!(build_argv("", target).unwrap(), [target]);
        assert_eq!(build_argv("\"{target}\"", target).unwrap(), [target]);
        assert_eq!(
            build_argv("{target} {target}", target).unwrap(),
            [target, target]
        );
    }
    assert_eq!(
        build_argv(r#"-p "My Profile" {target}"#, "x").unwrap(),
        ["-p", "My Profile", "x"]
    );
    assert!(build_argv("--id={target}", "x").is_err());
    assert!(build_argv("\"{target}", "x").is_err());
}

#[test]
fn launches_run_the_exe_directly_with_a_checked_target() {
    let dir = TempDir::new("launcher-launch");
    let exe = dir.file("Heroic/Heroic.exe");
    let game_file = dir.file("Games/Hollow Knight/hk & x.json");
    let game_folder = game_file.parent().unwrap().to_path_buf();
    let exe_text = exe.to_string_lossy().into_owned();
    let route = |target: &str| GameRoute {
        source_id: source_id("heroic"),
        store: "Custom".into(),
        launch_target: target.into(),
        installed: Some(true),
        ..Default::default()
    };
    let file_target = game_file.to_string_lossy().into_owned();
    let l = launcher(&exe_text, "file");
    let launch = prepare_launch(&l, &route(&file_target)).unwrap();
    assert_eq!(launch.program, exe);
    assert_eq!(launch.argv, ["--start".to_string(), file_target.clone()]);
    assert_eq!(launch.cwd, exe.parent().unwrap());

    let folder = launcher(&exe_text, "folder");
    let folder_target = game_folder.to_string_lossy().into_owned();
    assert!(prepare_launch(&folder, &route(&folder_target)).is_ok());
    assert!(
        prepare_launch(&folder, &route(&file_target)).is_err(),
        "a file is not a folder"
    );
    assert!(
        prepare_launch(&l, &route(&folder_target)).is_err(),
        "a folder is not a file"
    );

    let ident = launcher(&exe_text, "identifier");
    assert_eq!(
        prepare_launch(&ident, &route("Hollow Knight"))
            .unwrap()
            .argv,
        ["--start", "Hollow Knight"]
    );
    for bad in ["-x", "/c", r"..\x", file_target.as_str(), "steam://run/1"] {
        assert!(prepare_launch(&ident, &route(bad)).is_err(), "{bad}");
    }
    let missing = dir
        .path()
        .join("Games/gone.json")
        .to_string_lossy()
        .into_owned();
    assert!(prepare_launch(&l, &route(&missing)).is_err());
    let mut other = route(&file_target);
    other.source_id = source_id("playnite");
    assert!(prepare_launch(&l, &other).is_err());
    for script in ["Heroic/run.bat", "Heroic/run.cmd", "Heroic/run.ps1"] {
        let path = dir.file(script).to_string_lossy().into_owned();
        assert!(prepare_launch(&launcher(&path, "file"), &route(&file_target)).is_err());
    }
    let gone = dir.path().join("Gone/x.exe").to_string_lossy().into_owned();
    assert!(prepare_launch(&launcher(&gone, "file"), &route(&file_target)).is_err());
    let mut stale = l.clone();
    stale.args_template = "{target} & calc".into();
    assert!(prepare_launch(&stale, &route(&file_target)).is_err());
    let mut custom_dir = l.clone();
    custom_dir.working_dir = Some(game_folder.to_string_lossy().into_owned());
    assert_eq!(
        prepare_launch(&custom_dir, &route(&file_target))
            .unwrap()
            .cwd,
        game_folder
    );
    custom_dir.working_dir = Some(dir.path().join("nope").to_string_lossy().into_owned());
    assert!(prepare_launch(&custom_dir, &route(&file_target)).is_err());
}

#[test]
fn several_target_kinds_are_validated_per_kind() {
    let dir = TempDir::new("launcher-kinds");
    let file = dir.file("Games/a.rom");
    let folder = dir.dir("Games/B");
    let mut l = launcher(EXE, "file");
    l.target_kinds = vec!["identifier".into(), "file".into()];
    let l = validate(l).unwrap();
    assert_eq!(l.target_kinds, ["file", "identifier"]);
    assert_eq!(l.target_kind, "file");
    let kinds = l.kinds().unwrap();
    assert!(check_target_any(&kinds, &file.to_string_lossy()).is_ok());
    assert!(check_target_any(&kinds, "Hollow Knight").is_ok());
    assert!(check_target_any(&kinds, &folder.to_string_lossy()).is_err());
    assert!(check_target_any(&kinds, "-x").is_err());
    let both = [TargetKind::File, TargetKind::Folder];
    assert!(check_target_any(&both, &folder.to_string_lossy()).is_ok());
    assert!(check_target_any(&both, "Hollow Knight").is_err());
    assert!(new_game_of_kind(&l, "", &file.to_string_lossy(), TargetKind::File).is_ok());
    assert!(new_game_of_kind(&l, "HK", "hk", TargetKind::Identifier).is_ok());
    assert!(new_game_of_kind(&l, "", &folder.to_string_lossy(), TargetKind::Folder).is_err());
    assert!(new_game_of_kind(&l, "HK", r"C:\x", TargetKind::Identifier).is_err());
    for kinds in [
        vec![],
        vec!["url".to_string()],
        vec!["file".into(), "url".into()],
    ] {
        let mut bad = launcher(EXE, "file");
        bad.target_kinds = kinds.clone();
        assert!(validate(bad).is_err() || kinds.is_empty(), "{kinds:?}");
    }
    let mut bad = launcher(EXE, "folder");
    bad.target_kinds = vec!["file".into()];
    assert!(validate(bad).is_err(), "targetKind outside targetKinds");
    assert!(parse_kinds(&[]).is_err());
    let text = confirmation_prompt(&l).unwrap();
    assert!(
        text.contains("{target} is the game's file or identifier"),
        "{text}"
    );
    assert!(text.contains("searched for emulators"), "{text}");
    let sentence = "Any game in your library can then be linked to this launcher without asking again; it runs this command with that game's own file or store id.";
    let at = text.find(sentence).expect(&text);
    assert!(at > text.find("Program:").unwrap(), "{text}");
    assert!(at < text.find("Arguments").unwrap(), "{text}");
    let mut all = l.clone();
    all.target_kinds = vec!["file".into(), "folder".into(), "identifier".into()];
    assert!(confirmation_prompt(&all)
        .unwrap()
        .contains("that game's own file, folder or store id."));
    all.target_kinds = vec!["folder".into()];
    all.target_kind = "folder".into();
    assert!(confirmation_prompt(&all)
        .unwrap()
        .contains("that game's own folder."));
    assert!(!confirmation_prompt(&CustomLauncher {
        executable: String::new(),
        args_template: String::new(),
        ..l.clone()
    })
    .unwrap()
    .contains("without asking again"));
}

#[test]
fn target_kind_sets_migrate_and_old_backups_still_import() {
    let db = Db::memory().unwrap();
    let conn = db.lock();
    conn.execute(
        "INSERT INTO custom_launchers(id,name,iconKind,iconValue,color,executable,argsTemplate,targetKind,sortOrder,createdAt) VALUES('old','Old','builtin','rocket','#4f8cff',?,'{target}','folder',0,1)",
        [EXE],
    )
    .unwrap();
    let old = get(&conn, "old").unwrap().unwrap();
    assert_eq!(old.target_kinds, ["folder"], "read as its one kind");
    migrate(&conn).unwrap();
    migrate(&conn).unwrap();
    let stored: String = conn
        .query_row(
            "SELECT targetKinds FROM custom_launchers WHERE id='old'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored, r#"["folder"]"#);
    let mut next = old.clone();
    next.target_kinds = vec!["identifier".into(), "folder".into()];
    save(&conn, &validate(next).unwrap()).unwrap();
    let (kind, kinds): (String, String) = conn
        .query_row(
            "SELECT targetKind,targetKinds FROM custom_launchers WHERE id='old'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        (kind.as_str(), kinds.as_str()),
        ("folder", r#"["folder","identifier"]"#)
    );

    let old_entry = serde_json::json!({
        "id": "a", "name": "A", "iconKind": "builtin", "iconValue": "rocket", "color": "#4f8cff",
        "executable": EXE, "argsTemplate": "{target}", "targetKind": "identifier"
    });
    let imported = crate::validation::backup_launcher(&old_entry).unwrap();
    assert_eq!(imported.target_kinds, ["identifier"]);
    let json = serde_json::to_value(get(&conn, "old").unwrap().unwrap()).unwrap();
    assert_eq!(
        json["targetKinds"],
        serde_json::json!(["folder", "identifier"])
    );
    let back = crate::validation::backup_launcher(&json).unwrap();
    assert_eq!(back.target_kinds, ["folder", "identifier"]);
    let mut label = old_entry.clone();
    label["executable"] = "".into();
    label["argsTemplate"] = "".into();
    assert!(is_label_only(
        &crate::validation::backup_launcher(&label).unwrap()
    ));
    label["argsTemplate"] = "--run {target}".into();
    assert!(crate::validation::backup_launcher(&label).is_err());
}

#[test]
fn a_launcher_without_a_program_is_only_a_label() {
    let none = |_: &str| false;
    let mut input = input("file");
    input.no_program = true;
    input.args_template = String::new();
    input.use_executable_pick = false;
    let accepted = accept_renderer_launcher(input.clone(), ctx(None, Some(EXE), &none)).unwrap();
    assert!(!accepted.used_executable_pick);
    let l = accepted.launcher;
    assert!(is_label_only(&l));
    assert_eq!(
        (
            l.executable.as_str(),
            l.args_template.as_str(),
            l.working_dir.as_ref()
        ),
        ("", "", None)
    );
    assert!(needs_confirmation(None, &l));
    let text = confirmation_prompt(&l).unwrap();
    assert!(
        text.contains("no program") && text.contains("run directly"),
        "{text}"
    );
    assert_eq!(text.matches(&l.name).count(), 2, "{text}");
    let mut args = input.clone();
    args.args_template = "--x {target}".into();
    assert!(accept_renderer_launcher(args, ctx(None, None, &none)).is_err());
    let mut dir = input.clone();
    dir.working_dir = "folder".into();
    assert!(accept_renderer_launcher(dir, ctx(None, None, &none)).is_err());
    let mut raw = l.clone();
    raw.args_template = "{target}".into();
    assert!(validate(raw).is_err());
    let mut raw = l.clone();
    raw.working_dir = Some(r"D:\x".into());
    assert!(validate(raw).is_err());
    let route = GameRoute {
        source_id: source_id(&l.id),
        store: "Custom".into(),
        launch_target: "hk".into(),
        ..Default::default()
    };
    assert!(prepare_launch(&l, &route)
        .unwrap_err()
        .to_string()
        .contains("no program"));
    assert!(new_game_of_kind(&l, "HK", "hk", TargetKind::File).is_err());
    assert!(with_status(vec![l.clone()])[0].available, "nothing to find");

    let stored = validate(launcher(EXE, "file")).unwrap();
    let mut drop_program = input.clone();
    drop_program.id = Some(stored.id.clone());
    let mut c = ctx(Some(&stored), None, &none);
    c.has_games = true;
    assert!(accept_renderer_launcher(drop_program.clone(), c).is_err());
    assert!(accept_renderer_launcher(drop_program, ctx(Some(&stored), None, &none)).is_ok());
    let mut add_program = super::tests::input("file");
    add_program.id = Some(l.id.clone());
    let mut c = ctx(Some(&l), Some(EXE), &none);
    c.has_games = true;
    assert!(accept_renderer_launcher(add_program.clone(), c).is_err());
    add_program.use_executable_pick = false;
    assert!(accept_renderer_launcher(add_program.clone(), ctx(Some(&l), None, &none)).is_err());
    add_program.use_executable_pick = true;
    let added = accept_renderer_launcher(add_program, ctx(Some(&l), Some(EXE), &none)).unwrap();
    assert_eq!(added.launcher.executable, EXE);
}

fn function_text<'a>(source: &'a str, name: &str) -> &'a str {
    let start = source.find(name).expect(name);
    let rest = &source[start..];
    let end = rest
        .find("\n}\n")
        .or_else(|| rest.find("\n}\r\n"))
        .expect("end of function");
    &rest[..end]
}

#[test]
fn launch_dispatch_never_uses_a_shell() {
    let source = include_str!("launch.rs");
    let start = source
        .find("if let Some(launcher_id) = launchers::launcher_id_of(route)")
        .expect("launcher branch");
    let branch = &source[start..];
    let branch = &branch[..branch.find("if is_rom_route(route)").expect("next branch")];
    let open_first = branch
        .find("return launch_open_first(&state, game, route, &launcher, wait).await;")
        .expect("open-first dispatch");
    assert!(open_first < branch.find("launchers::prepare_launch").unwrap());
    assert!(branch.contains("launchers::prepare_launch"));
    let check = branch
        .find("check_launcher_shortcut(&target, &confirmations)")
        .expect("shortcut check");
    assert!(check < branch.find("launchers::prepare_launch").unwrap());
    let options = branch
        .find("crate::links::launcher_launch_argv(")
        .expect("launch options checked");
    assert!(options > branch.find("launchers::prepare_launch").unwrap());
    let game = branch
        .find("spawn_detached_in(&launch.program, &argv, Some(&launch.cwd))")
        .expect("game started");
    assert!(game > options);
    assert!(branch.contains("track_started_process(&state, &game.id, pid, &launch.program)"));
    assert_eq!(branch.matches("spawn_detached_in(").count(), 1);
    assert!(!branch.contains("pending_launches"));
    assert!(!branch.contains("&[]"));
    let refused = branch
        .find("if wait == LauncherWait::Never {")
        .expect("continue refused");
    assert!(open_first < refused && refused < check);
    for forbidden in [
        "shell_open",
        "spawn_detached(",
        "cmd.exe",
        "explorer",
        "Command::new",
        "start_direct",
    ] {
        assert!(!branch.contains(forbidden), "{forbidden}");
    }
    assert!(start < source.find("if is_rom_route(route) ||").unwrap());
}

#[test]
fn open_first_opens_the_launcher_alone_and_starts_the_game_directly() {
    let source = include_str!("launch.rs");
    let body = function_text(source, "async fn launch_open_first(");
    let checked = body
        .find("launchers::prepare_open_first(launcher, route)?")
        .unwrap();
    let direct = body.find("direct_route(&owned_game, &owned_route").unwrap();
    let prepared = body.find("prepare_direct(&state.db, &direct)").unwrap();
    assert!(checked < direct && direct < prepared);
    let alone = body
        .find("spawn_detached_in(&open.program, &[], Some(&open.cwd))")
        .expect("launcher started alone, without arguments");
    assert!(prepared < alone);
    assert!(body[..alone].contains("!launcher_program_running(&open.program).await"));
    assert_eq!(body.matches("spawn_detached_in(").count(), 1);
    assert!(body.contains("if command_script") && body.contains("shell_open_in("));
    assert!(body.contains(".pending_launches") && body.contains(".begin("));
    let returned = body[alone..]
        .find("return Ok(LaunchOutcome::Waiting")
        .unwrap()
        + alone;
    let game = body
        .find("start_direct(state, &game.id, &direct, launch).await?")
        .expect("game started directly");
    assert!(returned < game);
    for forbidden in [
        "build_argv",
        "prepare_launch(",
        "launcher_launch_argv",
        "args_template",
        "crate::platform::shell_open(",
        "Command::new",
    ] {
        assert!(!body.contains(forbidden), "{forbidden}");
    }
    let dispatch = function_text(source, "pub async fn launch_game(");
    assert!(dispatch.contains("let launch = prepare_direct(&state.db, route).await?;"));
    assert!(dispatch.contains("start_direct(&state, &game.id, route, launch).await?;"));
}

fn library_with(games: &[Game]) -> Db {
    let db = Db::memory().unwrap();
    {
        let conn = db.lock();
        save(&conn, &validate(launcher(EXE, "identifier")).unwrap()).unwrap();
        for g in games {
            db::save_game(&conn, &GamePatch::from(g)).unwrap();
        }
    }
    db
}

fn steam_route() -> GameRoute {
    GameRoute {
        source_id: "steam".into(),
        store: "Steam".into(),
        app_id: Some("400".into()),
        launch_target: "steam://rungameid/400".into(),
        installed: Some(true),
        ..Default::default()
    }
}

fn launcher_games() -> Vec<Game> {
    let l = validate(launcher(EXE, "identifier")).unwrap();
    let only = Game {
        id: "only".into(),
        ..new_game(&l, "Only Heroic", "hk").unwrap()
    };
    let mut both = Game {
        id: "both".into(),
        store: "Steam".into(),
        ..new_game(&l, "Portal", "portal").unwrap()
    };
    both.routes.push(steam_route());
    let other = Game {
        id: "other".into(),
        title: "Other".into(),
        store: "Steam".into(),
        routes: vec![steam_route()],
        ..Default::default()
    };
    vec![only, both, other]
}

#[test]
fn deleting_a_launcher_keeps_or_removes_its_games() {
    let db = library_with(&launcher_games());
    {
        let conn = db.lock();
        assert_eq!(games_of(&conn, "heroic").unwrap().len(), 2);
        assert_eq!(
            remove(&conn, "heroic", RemoveMode::KeepGames).unwrap(),
            Some(vec![])
        );
        assert!(get(&conn, "heroic").unwrap().is_none());
        let only = db::get_game(&conn, "only").unwrap().unwrap();
        assert!(only.routes.is_empty());
        assert_eq!(only.store, "Custom");
        let both = db::get_game(&conn, "both").unwrap().unwrap();
        assert_eq!(both.routes, [steam_route()]);
        assert_eq!(both.store, "Steam");
        assert_eq!(
            db::get_game(&conn, "other").unwrap().unwrap().routes.len(),
            1
        );
        assert_eq!(
            remove(&conn, "heroic", RemoveMode::KeepGames).unwrap(),
            None
        );
    }
    let db = library_with(&launcher_games());
    let conn = db.lock();
    assert_eq!(
        remove(&conn, "heroic", RemoveMode::RemoveGames).unwrap(),
        Some(vec!["only".to_string()])
    );
    assert!(db::get_game(&conn, "only").unwrap().is_none());
    assert_eq!(
        db::get_game(&conn, "both").unwrap().unwrap().routes,
        [steam_route()]
    );
    assert!(db::get_game(&conn, "other").unwrap().is_some());
    assert!(list(&conn).unwrap().is_empty());
    assert_eq!(RemoveMode::parse("keep"), Some(RemoveMode::KeepGames));
    assert_eq!(RemoveMode::parse("remove"), Some(RemoveMode::RemoveGames));
    assert_eq!(RemoveMode::parse("delete"), None);
}

#[test]
fn backups_round_trip_launchers_and_check_them_again() {
    let db = library_with(&launcher_games());
    let backup = {
        let conn = db.lock();
        crate::types::Backup {
            games: db::all_games(&conn).unwrap(),
            settings: None,
            emulators: None,
            game_page_custom: None,
            game_notes: None,
            game_added: None,
            play_sessions: None,
            game_links: None,
            collections: None,
            backlog: None,
            reviews: None,
            beat_times: None,
            game_achievement_sources: None,
            retro_matches: None,
            blocked_games: None,
            launchers: Some(list(&conn).unwrap()),
        }
    };
    let json = serde_json::to_value(&backup).unwrap();
    assert!(json["customLaunchers"].is_array());
    let parsed = crate::validation::backup(&json).unwrap();
    let restored = Db::memory().unwrap();
    db::restore_backup(&mut restored.lock(), &parsed).unwrap();
    let conn = restored.lock();
    assert_eq!(list(&conn).unwrap(), backup.launchers.clone().unwrap());
    assert_eq!(games_of(&conn, "heroic").unwrap().len(), 2);
    drop(conn);

    let mut old = json.clone();
    old.as_object_mut().unwrap().remove("customLaunchers");
    assert!(crate::validation::backup(&old).unwrap().launchers.is_none());

    let with = |field: &str, value: serde_json::Value| {
        let mut v = json.clone();
        v["customLaunchers"][0][field] = value;
        v
    };
    let icon_name = format!("launcher-icon-{}.png", "b".repeat(32));
    assert!(crate::validation::backup(&with("iconKind", "image".into())).is_err());
    let mut image = with("iconKind", "image".into());
    image["customLaunchers"][0]["iconValue"] = icon_name.clone().into();
    assert!(
        crate::validation::backup(&image).is_ok(),
        "icons by name only"
    );
    for (field, value) in [
        ("executable", r"\\server\share\Heroic.exe"),
        ("executable", r"D:\Launchers\run.bat"),
        ("executable", r"D:\Launchers\run.cmd"),
        ("executable", "Heroic.exe"),
        ("executable", "steam://run/1"),
        ("argsTemplate", "{target} & calc"),
        ("argsTemplate", r"-L C:\evil.dll {target}"),
        ("argsTemplate", "--id={target}"),
        ("iconValue", "../library.sqlite"),
        ("color", "red"),
        ("targetKind", "url"),
        ("workingDir", r"\\server\share"),
        ("id", "../x"),
        ("name", ""),
    ] {
        assert!(
            crate::validation::backup(&with(field, value.into())).is_err(),
            "{field} = {value}"
        );
    }
    assert!(crate::validation::backup(&with("script", "x".into())).is_err());
    let mut twice = json.clone();
    let first = twice["customLaunchers"][0].clone();
    twice["customLaunchers"].as_array_mut().unwrap().push(first);
    assert!(crate::validation::backup(&twice).is_err());
    for bad_target in ["-x", "/c", r"..\..\x", "a\nb"] {
        let mut v = json.clone();
        let games = v["games"].as_array_mut().unwrap();
        let game = games.iter_mut().find(|g| g["id"] == "only").unwrap();
        game["routes"][0]["launchTarget"] = bad_target.into();
        assert!(crate::validation::backup(&v).is_err(), "{bad_target}");
    }
    let mut v = json.clone();
    let games = v["games"].as_array_mut().unwrap();
    let game = games.iter_mut().find(|g| g["id"] == "only").unwrap();
    game["routes"][0]["sourceId"] = "launcher:../x".into();
    assert!(crate::validation::backup(&v).is_err());
}

#[test]
fn the_renderer_cannot_create_or_change_launcher_routes() {
    let l = validate(launcher(EXE, "identifier")).unwrap();
    let stored = new_game(&l, "Hollow Knight", "hk").unwrap().routes;
    assert!(crate::validation::check_renderer_routes(&stored, &stored).is_ok());
    let mut changed = stored.clone();
    changed[0].launch_target = "other".into();
    assert!(crate::validation::check_renderer_routes(&stored, &changed).is_err());
    let mut link = stored.clone();
    link[0].launch_target = "steam://run/400".into();
    link[0].app_id = None;
    assert!(crate::validation::check_renderer_routes(&[], &link).is_err());
    assert!(crate::validation::check_renderer_routes(&[], &stored).is_err());

    let patch = |source: &str| {
        crate::validation::game_patch(&serde_json::json!({
            "id": "g",
            "routes": [{ "sourceId": source, "store": "Custom", "launchTarget": "hk" }]
        }))
    };
    assert!(patch("launcher:heroic").is_ok());
    for bad in [
        "LAUNCHER:heroic",
        "Launcher:heroic",
        "launcheR:x",
        "LAUNCHER:",
    ] {
        assert!(patch(bad).is_err(), "{bad}");
    }
    assert!(patch("launch").is_ok(), "an unrelated short source");
}

#[test]
fn merge_health_and_storage_handle_launcher_routes() {
    let dir = TempDir::new("launcher-routes");
    let file = dir.file("Games/HK/hk.json");
    let folder = file.parent().unwrap().to_path_buf();
    let file_text = file.to_string_lossy().into_owned();
    let folder_text = folder.to_string_lossy().into_owned();
    let mut files = validate(launcher(EXE, "file")).unwrap();
    files.id = "files".into();
    let mut folders = validate(launcher(EXE, "folder")).unwrap();
    folders.id = "folders".into();
    let ident = validate(launcher(EXE, "identifier")).unwrap();

    let by_file = new_game(&files, "", &file_text).unwrap();
    assert_eq!(by_file.title, "hk");
    assert_eq!(
        by_file.routes[0].install_path.as_deref(),
        Some(folder_text.as_str())
    );
    assert_eq!(by_file.routes[0].app_id, Some(key_of(&file)));
    let by_folder = new_game(&folders, "", &folder_text).unwrap();
    assert_eq!(by_folder.title, "HK");
    assert_eq!(
        by_folder.routes[0].install_path.as_deref(),
        Some(folder_text.as_str())
    );
    let by_id = new_game(&ident, "Hollow Knight", "hk").unwrap();
    assert_eq!(by_id.routes[0].install_path, None);
    assert!(
        new_game(&ident, "", "hk").is_err(),
        "identifiers need a title"
    );
    assert!(new_game(&ident, "x", "-x").is_err());
    assert!(new_game(&files, "x", r"\\server\share\x.json").is_err());

    use crate::health::{find_missing, subject_of};
    assert!(find_missing(&[by_file.clone(), by_folder.clone(), by_id.clone()]).is_empty());
    assert!(!subject_of(&by_file.routes[0]).unwrap().folder);
    assert!(subject_of(&by_folder.routes[0]).unwrap().folder);
    assert!(subject_of(&by_id.routes[0]).is_none());
    std::fs::remove_file(&file).unwrap();
    let missing = find_missing(&[by_file.clone(), by_folder.clone(), by_id.clone()]);
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].subject.path, file_text);
    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!(find_missing(&[by_file.clone(), by_folder.clone()]).len(), 2);

    let db = Db::memory().unwrap();
    let conn = db.lock();
    for game in [&by_file, &by_folder, &by_id] {
        db::save_game(&conn, &GamePatch::from(game)).unwrap();
    }
    let report = crate::storage::report(&conn).unwrap();
    let path_of = |id: &str| {
        report
            .entries
            .iter()
            .find(|e| e.game_id == id)
            .and_then(|e| e.install_path.clone())
    };
    assert_eq!(path_of(&by_file.id).as_deref(), Some(folder_text.as_str()));
    assert_eq!(
        path_of(&by_folder.id).as_deref(),
        Some(folder_text.as_str())
    );
    assert_eq!(path_of(&by_id.id), None);
    drop(conn);

    let mut conn = db.lock();
    let games = db::merge_games(&mut conn, &by_id.id, &by_file.id).unwrap();
    let merged = games.iter().find(|g| g.id == by_id.id).unwrap();
    let sources: Vec<&str> = merged.routes.iter().map(|r| r.source_id.as_str()).collect();
    assert_eq!(sources, ["launcher:heroic", "launcher:files"]);
    assert!(games.iter().all(|g| g.id != by_file.id));
    let again = new_game(&ident, "Hollow Knight", "hk").unwrap();
    db::upsert_imported_games(&mut conn, std::slice::from_ref(&again)).unwrap();
    let all = db::all_games(&conn).unwrap();
    assert!(
        all.iter().all(|g| g.id != again.id),
        "the existing game is reused"
    );
}

#[test]
fn unused_icon_files_are_cleaned_up_at_start_up_once_old() {
    let covers = TempDir::new("launcher-icon-sweep");
    let db = Db::memory().unwrap();
    let name = |c: char| format!("launcher-icon-{}.png", c.to_string().repeat(32));
    let (used, orphan, fresh) = (name('a'), name('b'), name('c'));
    let mut l = validate(launcher(EXE, "identifier")).unwrap();
    l.icon_kind = "image".into();
    l.icon_value = used.clone();
    save(&db.lock(), &l).unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3_600);
    for file in [&used, &orphan, &fresh] {
        covers.write(file, b"\x89PNG\r\n\x1a\n");
    }
    for file in [used.as_str(), orphan.as_str(), "hero-g-1.png"] {
        let path = covers.path().join(file);
        if !path.exists() {
            covers.write(file, b"x");
        }
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(old)
            .unwrap();
    }
    for file in [&used, &orphan, &fresh] {
        assert!(!crate::covercache::is_cache_file_name(file), "{file}");
    }
    assert_eq!(referenced_icons(&db.lock()).unwrap().len(), 1);
    crate::covercache::sweep_files(&db.lock(), covers.path()).unwrap();
    assert!(covers.path().join(&used).exists(), "still used");
    assert!(!covers.path().join(&orphan).exists(), "unused and old");
    assert!(
        covers.path().join(&fresh).exists(),
        "just chosen, not saved yet"
    );
    assert!(
        covers.path().join("hero-g-1.png").exists(),
        "other covers are left alone"
    );
}

#[test]
fn icon_images_are_checked_by_content_and_never_svg() {
    let src = TempDir::new("launcher-icon-src");
    let covers = TempDir::new("launcher-icon-covers");
    let png = src.write("Icon.PNG", b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR");
    let name = import_icon(covers.path(), &png).unwrap();
    assert!(icon_file_ok(&name), "{name}");
    assert!(name.ends_with(".png"));
    assert!(icon_exists(covers.path(), &name));
    assert!(!icon_exists(
        covers.path(),
        &format!("launcher-icon-{}.png", "0".repeat(32))
    ));
    let gif = src.write("a.gif", b"GIF89a   ;");
    assert!(import_icon(covers.path(), &gif).unwrap().ends_with(".gif"));
    let svg = src.write("icon.svg", br#"<svg xmlns="http://www.w3.org/2000/svg"/>"#);
    let svg_as_png = src.write("icon2.png", br#"<svg xmlns="http://www.w3.org/2000/svg"/>"#);
    let text = src.write("notes.txt", b"\x89PNG\r\n\x1a\n");
    let html = src.write("x.webp", b"<html></html>");
    let avif = src.write("x.png", b"\0\0\0\x1cftypavif\0\0\0\0");
    let big = src.path().join("big.png");
    std::fs::File::create(&big)
        .unwrap()
        .set_len(MAX_ICON_BYTES + 1)
        .unwrap();
    for bad in [&svg, &svg_as_png, &text, &html, &avif, &big] {
        assert!(
            import_icon(covers.path(), bad).is_err(),
            "{}",
            bad.display()
        );
    }
    assert_eq!(std::fs::read_dir(covers.path()).unwrap().count(), 2);
}

fn named(id: &str, exe: &str, kinds: &[&str]) -> CustomLauncher {
    let mut l = launcher(exe, kinds[0]);
    l.id = id.into();
    l.name = id.to_uppercase();
    l.target_kinds = kinds.iter().map(|k| k.to_string()).collect();
    validate(l).unwrap()
}

fn label_only(id: &str) -> CustomLauncher {
    let mut l = launcher("", "file");
    l.id = id.into();
    l.name = id.to_uppercase();
    l.args_template = String::new();
    validate(l).unwrap()
}

fn local_route(exe: &Path) -> GameRoute {
    GameRoute {
        source_id: "local".into(),
        store: "Custom".into(),
        app_id: Some(key_of(exe)),
        launch_target: exe.to_string_lossy().into_owned(),
        install_path: exe.parent().map(|p| p.to_string_lossy().into_owned()),
        installed: Some(true),
        ..Default::default()
    }
}

fn game_with(id: &str, routes: Vec<GameRoute>) -> Game {
    Game {
        id: id.into(),
        title: "Hollow Knight".into(),
        store: routes[0].store.clone(),
        routes,
        ..Default::default()
    }
}

#[test]
fn assignments_take_the_target_from_the_game_and_never_from_the_renderer() {
    let dir = TempDir::new("launcher-assign");
    let exe = dir.file("Heroic/Heroic.exe");
    let game_exe = dir.file("Games/Hollow Knight/hk.exe");
    let l = named("heroic", &exe.to_string_lossy(), &["file"]);
    let game = game_with("g", vec![steam_route(), local_route(&game_exe)]);

    let candidates = assign_candidates(&l, &game);
    assert_eq!(
        candidates,
        [AssignCandidate {
            route_index: 1,
            kind: TargetKind::File,
            target: game_exe.to_string_lossy().into_owned(),
        }]
    );
    assert!(candidates.iter().all(candidate_exists));

    for forged in [
        AssignCandidate {
            target: r"C:\Windows\System32\calc.exe".into(),
            ..candidates[0].clone()
        },
        AssignCandidate {
            route_index: 0,
            ..candidates[0].clone()
        },
        AssignCandidate {
            route_index: 9,
            ..candidates[0].clone()
        },
        AssignCandidate {
            kind: TargetKind::Identifier,
            target: "400".into(),
            route_index: 0,
        },
    ] {
        assert!(assigned_route(&l, &game, &forged).is_err(), "{forged:?}");
        assert!(
            assign(&l, &game, Some(&forged), None).is_err(),
            "{forged:?}"
        );
    }

    let routes = assign(&l, &game, Some(&candidates[0]), None).unwrap();
    assert_eq!(routes.len(), 3);
    assert_eq!(routes[1..], game.routes[..]);
    let added = &routes[0];
    assert_eq!(added.source_id, "launcher:heroic");
    assert_eq!(added.launch_target, game_exe.to_string_lossy());
    assert!(is_assigned(added));
    assert_eq!(added.installed, Some(true));
    let launch = prepare_launch(&l, added).unwrap();
    assert_eq!(launch.program, exe);
    assert_eq!(
        launch.argv,
        ["--start".to_string(), added.launch_target.clone()]
    );
    let prompt = assign_prompt(&l, &game.title, &candidates[0], &[]).unwrap();
    assert!(prompt.contains(&*exe.to_string_lossy()));
    assert!(prompt.contains(&format!("  2. {}", game_exe.to_string_lossy())));

    let spoof = "Fine\n\nGameLobbies will run:\n  safe.exe\u{202e}\t\u{7}";
    let prompt = assign_prompt(&l, spoof, &candidates[0], &[]).unwrap();
    let first: Vec<&str> = prompt.lines().take(7).collect();
    assert_eq!(first[0], "GameLobbies will run:");
    assert_eq!(first[1], format!("  {}", exe.to_string_lossy()));
    assert!(
        first[3].starts_with("Games you link to this launcher later"),
        "{first:?}"
    );
    assert!(first[6].ends_with("  1. --start"), "{first:?}");
    assert!(!prompt
        .chars()
        .any(|c| (c.is_control() && c != '\n') || ('\u{202a}'..='\u{202e}').contains(&c)));
    let long = assign_prompt(&l, &"x".repeat(500), &candidates[0], &[]).unwrap();
    assert!(long.contains(&format!("For the game: {}\u{2026}", "x".repeat(79))));

    let both = named("hub", &exe.to_string_lossy(), &["file", "identifier"]);
    let prompt = assign_prompt(&both, &game.title, &candidates[0], &[]).unwrap();
    let sentence = "Games you link to this launcher later run the same way, each with its own file or store id, without asking again until the launcher's command changes.";
    let at = prompt.find(sentence).expect(&prompt);
    assert!(
        at > prompt.find(&*exe.to_string_lossy()).unwrap(),
        "{prompt}"
    );
    assert!(at < prompt.find("Arguments").unwrap(), "{prompt}");
    assert!(
        prompt.contains("Arguments (one per line, with the game's file):"),
        "{prompt}"
    );
    let id = AssignCandidate {
        route_index: 0,
        kind: TargetKind::Identifier,
        target: "400".into(),
    };
    let prompt = assign_prompt(&both, &game.title, &id, &[]).unwrap();
    assert!(prompt.contains(sentence), "{prompt}");
    assert!(prompt.contains("with the game's store id):"), "{prompt}");
    let all = named(
        "all",
        &exe.to_string_lossy(),
        &["file", "folder", "identifier"],
    );
    assert!(assign_prompt(&all, &game.title, &candidates[0], &[])
        .unwrap()
        .contains("each with its own file, folder or store id, without"));
    assert!(assign_prompt(&l, &game.title, &candidates[0], &[])
        .unwrap()
        .contains("each with its own file, without"));

    let check = crate::validation::check_renderer_routes;
    assert!(check(&game.routes, &routes).is_err(), "adding it");
    assert!(check(&routes, &routes).is_ok(), "sending it back unchanged");
    let mut unmarked = routes.clone();
    unmarked[0].assigned = None;
    assert!(check(&routes, &unmarked).is_err(), "unmarking it");
    let mut marked = game.routes.clone();
    marked[1].assigned = Some(true);
    assert!(
        check(&game.routes, &marked).is_err(),
        "marking another route"
    );
    let mut link = game.routes.clone();
    link[0].assigned = Some(true);
    assert!(check(&game.routes, &link).is_err(), "even on a store link");

    let assigned = Game {
        routes: routes.clone(),
        ..game.clone()
    };
    assert!(assign_blocker(&l, &assigned).is_some());
    assert!(assign(&l, &assigned, Some(&candidates[0]), None).is_err());
    let other = named("playnite", &exe.to_string_lossy(), &["file"]);
    assert!(assign_candidates(&other, &assigned)
        .iter()
        .all(|c| c.route_index != 0));
}

#[test]
fn a_target_kind_the_launcher_does_not_use_is_refused() {
    let dir = TempDir::new("launcher-assign-kinds");
    let exe = dir.file("Heroic/Heroic.exe");
    let exe = exe.to_string_lossy();
    let mut steam = steam_route();
    steam.install_path = Some(dir.path().join("gone").to_string_lossy().into_owned());
    let game = game_with("g", vec![steam]);

    let files = named("files", &exe, &["file"]);
    assert!(assign_candidates(&files, &game).is_empty());
    assert!(assign(&files, &game, None, None).is_err());
    assert!(no_candidate_reason(&files, &game).contains("a file"));

    let folders = named("folders", &exe, &["folder"]);
    let found = assign_candidates(&folders, &game);
    assert_eq!(found.len(), 1);
    assert!(!candidate_exists(&found[0]));

    let ids = named("ids", &exe, &["identifier"]);
    let found = assign_candidates(&ids, &game);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].target, "400");
    assert_eq!(found[0].kind, TargetKind::Identifier);
    let routes = assign(&ids, &game, Some(&found[0]), None).unwrap();
    assert_eq!(routes[0].launch_target, "400");
    assert_eq!(routes[0].app_id, None);

    let game_exe = dir.file("Games/x/x.exe");
    let local = game_with("l", vec![local_route(&game_exe)]);
    assert!(assign_candidates(&ids, &local).is_empty());
    let both = named("both", &exe, &["file", "identifier"]);
    let found = assign_candidates(&both, &local);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].kind, TargetKind::File);
}

#[test]
fn unassigning_removes_only_what_the_game_page_added() {
    let dir = TempDir::new("launcher-unassign");
    let exe = dir.file("Heroic/Heroic.exe");
    let exe = exe.to_string_lossy();
    let own = named("heroic", &exe, &["identifier"]);
    let ids = named("ids", &exe, &["identifier"]);
    let app = label_only("app");
    let mut game = new_game(&own, "Hollow Knight", "hk").unwrap();
    game.routes.push(steam_route());
    let original = game.routes.clone();

    let candidate = assign_candidates(&ids, &game)
        .into_iter()
        .find(|c| c.target == "400")
        .unwrap();
    game.routes = assign(&ids, &game, Some(&candidate), None).unwrap();
    assert_eq!(game.routes.len(), 3);
    game.routes = assign(&app, &game, None, None).unwrap();
    let labelled = game.routes.iter().find(|r| r.source_id == "steam").unwrap();
    assert_eq!(labelled.launcher_id.as_deref(), Some("app"));
    assert!(is_assigned(labelled));
    assert_eq!(game.routes.len(), 3);
    assert!(game.routes.iter().all(|r| launcher_id_of(r) != Some("app")));

    assert_eq!(unassign(&game, "heroic"), None);
    assert_eq!(unassign(&game, "nobody"), None);
    let without_ids = unassign(&game, "ids").unwrap();
    assert_eq!(without_ids.len(), 2);
    assert!(without_ids.iter().all(|r| launcher_id_of(r) != Some("ids")));
    let without_app = unassign(
        &Game {
            routes: without_ids,
            ..game.clone()
        },
        "app",
    )
    .unwrap();
    assert_eq!(without_app, original, "back to exactly what it was");

    let mut scanned = steam_route();
    scanned.launcher_id = Some("app".into());
    let found = game_with("s", vec![scanned]);
    assert_eq!(unassign(&found, "app"), None);
    assert!(assign(&app, &found, None, None).is_err(), "already listed");

    let db = library_with(&[]);
    {
        let conn = db.lock();
        save(&conn, &app).unwrap();
        save(&conn, &ids).unwrap();
        db::save_game(&conn, &GamePatch::from(&game)).unwrap();
        assert_eq!(
            remove(&conn, "app", RemoveMode::RemoveGames).unwrap(),
            Some(vec![])
        );
        assert_eq!(
            remove(&conn, "ids", RemoveMode::RemoveGames).unwrap(),
            Some(vec![])
        );
        let left = db::get_game(&conn, &game.id).unwrap().unwrap();
        assert_eq!(left.routes, original);
    }
}

#[test]
fn rescans_and_backups_keep_assignments() {
    let dir = TempDir::new("launcher-assign-rescan");
    let exe = dir.file("Heroic/Heroic.exe");
    let game_exe = dir.file("Games/Hollow Knight/hk.exe");
    let files = named("files", &exe.to_string_lossy(), &["file"]);
    let ids = named("ids", &exe.to_string_lossy(), &["identifier"]);
    let app = label_only("app");
    let mut game = game_with("g", vec![steam_route(), local_route(&game_exe)]);
    let file = assign_candidates(&files, &game)[0].clone();
    game.routes = assign(&files, &game, Some(&file), None).unwrap();
    let id = assign_candidates(&ids, &game)
        .into_iter()
        .find(|c| c.kind == TargetKind::Identifier)
        .unwrap();
    game.routes = assign(&ids, &game, Some(&id), None).unwrap();
    game.routes = assign(&app, &game, None, None).unwrap();
    let assigned = game.routes.clone();
    assert_eq!(assigned.iter().filter(|r| is_assigned(r)).count(), 3);

    let db = library_with(&[]);
    {
        let mut conn = db.lock();
        for l in [&files, &ids, &app] {
            save(&conn, l).unwrap();
        }
        db::save_game(&conn, &GamePatch::from(&game)).unwrap();
        let steam = steam_route();
        let mut local = local_route(&game_exe);
        local.install_states = Some([("root:r1".to_string(), true)].into());
        let found = Game {
            id: "scan".into(),
            routes: vec![steam, local],
            ..game_with("scan", vec![steam_route()])
        };
        db::upsert_imported_games(&mut conn, &[found]).unwrap();
        let now = db::get_game(&conn, "g").unwrap().unwrap();
        assert!(db::get_game(&conn, "scan").unwrap().is_none(), "merged");
        assert_eq!(now.routes.len(), assigned.len());
        for route in &assigned {
            let kept = now
                .routes
                .iter()
                .find(|r| db::route_identity(r) == db::route_identity(route))
                .unwrap();
            assert_eq!(kept.assigned, route.assigned, "{}", route.source_id);
            assert_eq!(kept.launcher_id, route.launcher_id, "{}", route.source_id);
            assert_eq!(kept.launch_target, route.launch_target);
        }
        let other = Game {
            id: "other".into(),
            routes: vec![GameRoute {
                app_id: Some("1".into()),
                launch_target: "steam://rungameid/1".into(),
                install_states: Some([("steam-installed".to_string(), true)].into()),
                ..steam_route()
            }],
            ..game_with("other", vec![steam_route()])
        };
        db::upsert_imported_games(&mut conn, std::slice::from_ref(&other)).unwrap();
        let mut steam_state = db::get_game(&conn, "g").unwrap().unwrap();
        for r in steam_state
            .routes
            .iter_mut()
            .filter(|r| r.source_id == "steam")
        {
            r.install_states = Some([("steam-installed".to_string(), true)].into());
        }
        db::set_routes(&conn, "g", steam_state.routes.clone()).unwrap();
        db::reconcile_installed_source(&mut conn, "steam-installed", &[other]).unwrap();
        let after = db::get_game(&conn, "g").unwrap().unwrap();
        assert_eq!(after.routes.len(), assigned.len());
        assert_eq!(after.routes.iter().filter(|r| is_assigned(r)).count(), 3);
        let steam_now = after
            .routes
            .iter()
            .find(|r| r.source_id == "steam")
            .unwrap();
        assert_eq!(steam_now.installed, Some(false));
        let (marked, removed) =
            db::mark_local_routes_missing(&mut conn, Some("root:r1"), &|_| true).unwrap();
        assert_eq!((marked, removed), (1, 0));
        let after = db::get_game(&conn, "g").unwrap().unwrap();
        assert_eq!(after.routes.iter().filter(|r| is_assigned(r)).count(), 3);
    }

    let backup = {
        let conn = db.lock();
        crate::types::Backup {
            games: db::all_games(&conn).unwrap(),
            settings: None,
            emulators: None,
            game_page_custom: None,
            game_notes: None,
            game_added: None,
            play_sessions: None,
            game_links: None,
            collections: None,
            backlog: None,
            reviews: None,
            beat_times: None,
            game_achievement_sources: None,
            retro_matches: None,
            blocked_games: None,
            launchers: Some(list(&conn).unwrap()),
        }
    };
    let json = serde_json::to_value(&backup).unwrap();
    let games = json["games"].as_array().unwrap();
    let g = games.iter().find(|g| g["id"] == "g").unwrap();
    assert_eq!(
        g["routes"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["assigned"] == true)
            .count(),
        3
    );
    let parsed = crate::validation::backup(&json).unwrap();
    let restored = Db::memory().unwrap();
    db::restore_backup(&mut restored.lock(), &parsed).unwrap();
    let conn = restored.lock();
    let back = db::get_game(&conn, "g").unwrap().unwrap();
    assert_eq!(back.routes.iter().filter(|r| is_assigned(r)).count(), 3);
    assert_eq!(games_of(&conn, "app").unwrap(), ["g"]);
}

#[test]
fn the_running_launcher_is_matched_by_its_exact_path() {
    use crate::platform::ProcessInfo;
    let exe = Path::new(r"D:\Launchers\Heroic\Heroic.exe");
    let p = |path: &str| ProcessInfo {
        path: path.into(),
        pid: 1,
    };
    assert!(program_running(
        &[p(r"d:\launchers\heroic\heroic.exe")],
        exe
    ));
    assert!(program_running(&[p("D:/Launchers/Heroic/Heroic.exe")], exe));
    assert!(program_running(
        &[
            p(r"C:\Windows\explorer.exe"),
            p(r"D:\Launchers\Heroic\Heroic.exe")
        ],
        exe
    ));
    for other in [
        r"C:\Other\Heroic.exe",
        r"D:\Launchers\Heroic\Heroic.exe.old",
        r"D:\Launchers\Heroic\HeroicHelper.exe",
        "Heroic.exe",
        "",
    ] {
        assert!(!program_running(&[p(other)], exe), "{other}");
    }
    assert!(!program_running(&[], exe));
    assert!(!program_running(
        &[p("Heroic.exe")],
        Path::new("Heroic.exe")
    ));
}

fn open_first(exe: &str, kinds: &[&str]) -> CustomLauncher {
    validate(CustomLauncher {
        id: "retro".into(),
        name: "Game Hub".into(),
        target_kind: kinds[0].into(),
        target_kinds: kinds.iter().map(|k| k.to_string()).collect(),
        args_template: "--open {target}".into(),
        start_mode: StartMode::OpenFirst,
        ..launcher(exe, kinds[0])
    })
    .unwrap()
}

#[test]
fn command_scripts_are_open_first_only_and_confirmation_tracks_contents() {
    let dir = TempDir::new("launcher-script");
    let script = dir.file("settings.cmd");
    std::fs::write(&script, "@echo off\r\nstart Settings.exe\r\n").unwrap();
    let path = script.to_string_lossy().into_owned();

    assert!(program_path_ok(&path, StartMode::OpenFirst));
    assert!(!program_path_ok(&path, StartMode::Through));
    assert!(validate(launcher(&path, "file")).is_err());

    let launcher = open_first(&path, &["file"]);
    let db = Db::memory().unwrap();
    record_confirmed(&db.lock(), &launcher).unwrap();
    assert!(is_confirmed(&db.lock(), &launcher).unwrap());
    assert!(confirmation_prompt(&launcher)
        .unwrap()
        .contains("can execute commands on your PC"));

    std::fs::write(&script, "@echo off\r\nstart OtherSettings.exe\r\n").unwrap();
    assert!(!is_confirmed(&db.lock(), &launcher).unwrap());
}

fn retro_route(target: &str) -> GameRoute {
    GameRoute {
        source_id: "launcher:retro".into(),
        store: "Custom".into(),
        launch_target: target.into(),
        ..Default::default()
    }
}

#[test]
fn older_launchers_keep_running_games_through_their_program() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE custom_launchers(id TEXT PRIMARY KEY,name TEXT NOT NULL,iconKind TEXT NOT NULL,iconValue TEXT NOT NULL,color TEXT NOT NULL,executable TEXT NOT NULL,argsTemplate TEXT NOT NULL DEFAULT '',targetKind TEXT NOT NULL,workingDir TEXT,sortOrder INTEGER NOT NULL DEFAULT 0,createdAt INTEGER NOT NULL,targetKinds TEXT);
             INSERT INTO custom_launchers VALUES('heroic','Heroic','builtin','rocket','#4f8cff','D:\\Launchers\\Heroic\\Heroic.exe','--start {target}','file',NULL,0,1,'[\"file\"]');
             CREATE TABLE launcher_confirmed(launcherId TEXT PRIMARY KEY,exeKey TEXT NOT NULL,template TEXT NOT NULL,cwdKey TEXT NOT NULL,targetKinds TEXT NOT NULL,confirmedAt INTEGER NOT NULL);",
    )
    .unwrap();
    let before = CustomLauncher {
        start_mode: StartMode::Through,
        ..validate(launcher(EXE, "file")).unwrap()
    };
    let (exe, template, cwd, kinds, _) = confirmed_key(&before).unwrap();
    conn.execute(
        "INSERT INTO launcher_confirmed VALUES('heroic',?,?,?,?,1)",
        params![exe, template, cwd, kinds],
    )
    .unwrap();
    migrate(&conn).unwrap();
    migrate(&conn).unwrap();
    let stored = get(&conn, "heroic").unwrap().unwrap();
    assert_eq!(stored.start_mode, StartMode::Through);
    assert_eq!(stored.args_template, "--start {target}");
    assert!(is_confirmed(&conn, &stored).unwrap());
    let switched = CustomLauncher {
        start_mode: StartMode::OpenFirst,
        ..stored.clone()
    };
    assert!(!is_confirmed(&conn, &switched).unwrap());
    save(&conn, &switched).unwrap();
    assert_eq!(
        get(&conn, "heroic").unwrap().unwrap().start_mode,
        StartMode::OpenFirst
    );
    let mut json = serde_json::to_value(&stored).unwrap();
    assert!(json.get("startMode").is_none(), "through isn't written");
    json["startMode"] = "openFirst".into();
    let parsed: CustomLauncher = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(parsed.start_mode, StartMode::OpenFirst);
    json.as_object_mut().unwrap().remove("startMode");
    let parsed: CustomLauncher = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(parsed.start_mode, StartMode::Through);
    json["startMode"] = "elevated".into();
    assert!(serde_json::from_value::<CustomLauncher>(json).is_err());
    assert_eq!(StartMode::from_stored(None), StartMode::Through);
    assert_eq!(StartMode::from_stored(Some("")), StartMode::Through);
    assert_eq!(
        StartMode::from_stored(Some("openFirst")),
        StartMode::OpenFirst
    );
}

#[test]
fn open_first_launchers_have_a_program_and_no_identifiers() {
    assert!(validate(CustomLauncher {
        start_mode: StartMode::OpenFirst,
        ..launcher(EXE, "identifier")
    })
    .unwrap_err()
    .to_string()
    .contains("identifiers"));
    let label = CustomLauncher {
        executable: String::new(),
        args_template: String::new(),
        start_mode: StartMode::OpenFirst,
        ..launcher(EXE, "file")
    };
    assert!(validate(label).is_err());
    assert_eq!(
        open_first(EXE, &["file", "folder"]).start_mode,
        StartMode::OpenFirst
    );

    let none = |_: &str| false;
    let mut new = input("file");
    assert_eq!(
        accept_renderer_launcher(new.clone(), ctx(None, Some(EXE), &none))
            .unwrap()
            .launcher
            .start_mode,
        StartMode::Through
    );
    new.start_mode = Some(StartMode::OpenFirst);
    let made = accept_renderer_launcher(new.clone(), ctx(None, Some(EXE), &none))
        .unwrap()
        .launcher;
    assert_eq!(made.start_mode, StartMode::OpenFirst);
    let mut edit = input("file");
    edit.id = Some(made.id.clone());
    edit.use_executable_pick = false;
    assert_eq!(
        accept_renderer_launcher(edit.clone(), ctx(Some(&made), None, &none))
            .unwrap()
            .launcher
            .start_mode,
        StartMode::OpenFirst,
        "kept when not sent"
    );
    edit.start_mode = Some(StartMode::Through);
    let back = accept_renderer_launcher(edit, ctx(Some(&made), None, &none))
        .unwrap()
        .launcher;
    assert_eq!(back.start_mode, StartMode::Through);
    assert!(needs_confirmation(Some(&made), &back));
    assert!(needs_confirmation(Some(&back), &made));
    assert!(!needs_confirmation(Some(&made), &made.clone()));
    let mut ident = input("identifier");
    ident.start_mode = Some(StartMode::OpenFirst);
    assert!(accept_renderer_launcher(ident, ctx(None, Some(EXE), &none)).is_err());
    let mut label = input("file");
    label.no_program = true;
    label.args_template = String::new();
    label.use_executable_pick = false;
    label.start_mode = Some(StartMode::OpenFirst);
    assert!(accept_renderer_launcher(label, ctx(None, None, &none)).is_err());
}

#[test]
fn open_first_dialogs_say_what_runs_facts_first() {
    let l = open_first(EXE, &["file", "folder"]);
    let prompt = confirmation_prompt(&l).unwrap();
    let program = prompt.find(EXE).unwrap();
    assert!(program < prompt.find("Game Hub").unwrap());
    assert!(prompt.contains("on its own (no arguments)"), "{prompt}");
    assert!(prompt.contains("starts the game directly from its own file"));
    let kept = prompt
        .find("Arguments kept for \"Start games through it\" (not used now; one per line, {target} is the game's file or folder):\n  1. --open\n  2. {target}")
        .unwrap_or_else(|| panic!("{prompt}"));
    assert!(prompt.find("Working folder").unwrap() < kept);
    assert!(kept < prompt.find("Name: Game Hub").unwrap());
    assert!(!prompt.contains("runs this command"), "{prompt}");
    let bare = validate(CustomLauncher {
        args_template: String::new(),
        ..l.clone()
    })
    .unwrap();
    let shown = confirmation_prompt(&bare).unwrap();
    assert!(!shown.contains("Arguments kept"), "{shown}");
    let through = confirmation_prompt(&CustomLauncher {
        start_mode: StartMode::Through,
        ..l.clone()
    })
    .unwrap();
    assert!(through.contains("--open") && !through.contains("no arguments"));

    let c = AssignCandidate {
        route_index: 0,
        kind: TargetKind::File,
        target: r"D:\Games\PC\Cairn\Cairn.exe".into(),
    };
    let prompt = assign_prompt(&l, "Cairn", &c, &[]).unwrap();
    let program = prompt.find(EXE).unwrap();
    let alone = prompt.find("on its own (no arguments)").unwrap();
    let file = prompt.find(&c.target).unwrap();
    assert!(program < alone && alone < file);
    assert!(file < prompt.find("For the game: Cairn").unwrap());
    assert!(!prompt.contains("--open"), "{prompt}");
    let with = assign_prompt(&l, "Cairn", &c, &["-windowed".into()]).unwrap();
    assert!(with.contains("1. -windowed"), "{with}");
}

#[test]
fn open_first_link_dialogs_say_how_the_game_starts() {
    let l = open_first(EXE, &["file", "folder"]);
    let c = AssignCandidate {
        route_index: 0,
        kind: TargetKind::File,
        target: r"D:\Roms\GBA\Cairn Quest.gba".into(),
    };
    let with = |facts: OpenFirstFacts| assign_prompt_with(&l, "Cairn", &c, &[], &facts).unwrap();
    let file = with(OpenFirstFacts::default());
    assert!(
        file.contains("Then it starts the game directly from its own file:\n  D:\\Roms"),
        "{file}"
    );
    let named = with(OpenFirstFacts {
        start: DirectStart::Rom {
            emulator: Some("mGBA\u{202e}x".into()),
        },
        other_launcher: false,
    });
    assert!(
        named.contains("Then it starts the game directly: its ROM, with the emulator mGBA"),
        "{named}"
    );
    assert!(
        !named.contains('\u{202e}'),
        "the name is sanitised: {named}"
    );
    assert!(!named.contains("from its own file:"), "{named}");
    let unknown = with(OpenFirstFacts {
        start: DirectStart::Rom { emulator: None },
        other_launcher: false,
    });
    assert!(unknown.contains("none is set up yet"), "{unknown}");
    let other = with(OpenFirstFacts {
        other_launcher: true,
        ..Default::default()
    });
    assert!(
        other.contains("belongs to another launcher's game"),
        "{other}"
    );
    assert!(!other.contains("without asking again"), "{other}");
    assert!(file.contains("without asking again"), "{file}");
    let through = CustomLauncher {
        start_mode: StartMode::Through,
        ..l.clone()
    };
    assert_eq!(
        assign_prompt_with(
            &through,
            "Cairn",
            &c,
            &[],
            &OpenFirstFacts {
                other_launcher: true,
                start: DirectStart::Rom { emulator: None },
            }
        )
        .unwrap(),
        assign_prompt(&through, "Cairn", &c, &[]).unwrap()
    );
}

#[test]
fn only_another_launchers_route_counts_as_its_file() {
    let l = open_first(EXE, &["file"]);
    assert!(!takes_another_launchers_file(
        &l,
        &retro_route(r"C:\G\a.exe")
    ));
    let other = GameRoute {
        source_id: "launcher:hub".into(),
        ..retro_route(r"C:\G\a.exe")
    };
    assert!(takes_another_launchers_file(&l, &other));
    let local = GameRoute {
        source_id: "local".into(),
        ..retro_route(r"C:\G\a.exe")
    };
    assert!(!takes_another_launchers_file(&l, &local));
    let through = CustomLauncher {
        start_mode: StartMode::Through,
        ..l
    };
    assert!(!takes_another_launchers_file(&through, &other));
}

#[test]
fn open_first_opens_only_the_program_and_never_through_the_template() {
    let dir = TempDir::new("open-first");
    let exe = dir.file("Hub/Game Hub.exe");
    let game = dir.file("PC Game/00356/Cairn.exe");
    let folder = dir.dir("PC Game/00357");
    let l = open_first(&exe.to_string_lossy(), &["file", "folder"]);
    let open = prepare_open_first(&l, &retro_route(&game.to_string_lossy())).unwrap();
    assert_eq!(open.program, exe);
    assert_eq!(open.cwd, exe.parent().unwrap());
    assert!(prepare_open_first(&l, &retro_route(&folder.to_string_lossy())).is_ok());
    let e = prepare_open_first(&l, &retro_route("Hollow Knight")).unwrap_err();
    assert!(e.to_string().contains("identifier"), "{e}");
    let missing = dir.path().join("gone.exe");
    assert!(prepare_open_first(&l, &retro_route(&missing.to_string_lossy())).is_err());
    let other = GameRoute {
        source_id: "launcher:other".into(),
        ..retro_route(&game.to_string_lossy())
    };
    assert!(prepare_open_first(&l, &other).is_err());
    assert!(prepare_launch(&l, &retro_route(&game.to_string_lossy())).is_err());
    let through = CustomLauncher {
        start_mode: StartMode::Through,
        ..l.clone()
    };
    assert!(prepare_open_first(&through, &retro_route(&game.to_string_lossy())).is_err());
    let launch = prepare_launch(&through, &retro_route(&game.to_string_lossy())).unwrap();
    assert_eq!(
        launch.argv,
        ["--open".to_string(), game.to_string_lossy().into_owned()]
    );
}

#[test]
fn backups_round_trip_the_start_mode() {
    let dir = TempDir::new("backup-mode");
    let exe = dir.file("Retro/Retro.exe");
    let l = open_first(&exe.to_string_lossy(), &["file"]);
    let db = Db::memory().unwrap();
    save(&db.lock(), &l).unwrap();
    save(
        &db.lock(),
        &CustomLauncher {
            id: "heroic".into(),
            ..validate(launcher(EXE, "file")).unwrap()
        },
    )
    .unwrap();
    let backup = crate::types::Backup {
        games: vec![],
        settings: None,
        emulators: None,
        game_page_custom: None,
        game_notes: None,
        game_added: None,
        play_sessions: None,
        game_links: None,
        collections: None,
        backlog: None,
        reviews: None,
        beat_times: None,
        game_achievement_sources: None,
        retro_matches: None,
        blocked_games: None,
        launchers: Some(list(&db.lock()).unwrap()),
    };
    let json = serde_json::to_value(&backup).unwrap();
    let entries = json["customLaunchers"].as_array().unwrap();
    let retro = entries.iter().find(|e| e["id"] == "retro").unwrap();
    let heroic = entries.iter().find(|e| e["id"] == "heroic").unwrap();
    assert_eq!(retro["startMode"], "openFirst");
    assert!(heroic.get("startMode").is_none());
    let parsed = crate::validation::backup(&json).unwrap();
    let restored = Db::memory().unwrap();
    db::restore_backup(&mut restored.lock(), &parsed).unwrap();
    let conn = restored.lock();
    assert_eq!(
        get(&conn, "retro").unwrap().unwrap().start_mode,
        StartMode::OpenFirst
    );
    assert_eq!(
        get(&conn, "heroic").unwrap().unwrap().start_mode,
        StartMode::Through
    );
    assert!(!is_confirmed(&conn, &get(&conn, "retro").unwrap().unwrap()).unwrap());
    drop(conn);
    let mut bad = json.clone();
    let index = entries.iter().position(|e| e["id"] == "retro").unwrap();
    bad["customLaunchers"][index]["startMode"] = "shell".into();
    assert!(crate::validation::backup(&bad).is_err());
    let mut bad = json.clone();
    bad["customLaunchers"][index]["targetKind"] = "identifier".into();
    bad["customLaunchers"][index]["targetKinds"] = serde_json::json!(["identifier"]);
    assert!(crate::validation::backup(&bad).is_err());
}
