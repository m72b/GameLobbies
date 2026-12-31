use super::*;
use crate::localscan::tests::TempDir;

#[test]
fn owned_only_routes_never_launch() {
    assert!(is_owned_only("owned-only:humble:some_game"));
    assert!(!is_owned_only("steam://run/570"));
    assert!(validate_launch_uri("owned-only:humble:some_game").is_err());
    let source = include_str!("launch.rs");
    let launch = &source[source
        .find("let target = route.launch_target.as_str();")
        .unwrap()..];
    assert!(
        launch.find("is_owned_only(target)").unwrap()
            < launch.find("store_launch(target)").unwrap()
    );
}

#[test]
fn console_games_say_so_when_play_is_pressed() {
    let console = owned_only_message(
        "Synthetic Saga",
        "PlayStation",
        "owned-only:playstation:concept-1",
    );
    assert!(console.contains("PlayStation console game"), "{console}");
    let other = owned_only_message(
        "Synthetic Saga",
        "Battle.net",
        "owned-only:battlenet:title-x",
    );
    assert!(other.contains("owned on Battle.net"), "{other}");
    let source = include_str!("launch.rs");
    assert!(source.contains("bail!(owned_only_message(&game.title, &route.store, target));"));
}

#[test]
fn launch_links_are_limited_to_store_schemes() {
    assert_eq!(
        validate_launch_uri("steam://run/570").unwrap(),
        "steam://run/570"
    );
    assert_eq!(
        validate_launch_uri("com.epicgames.launcher://apps/example?action=launch").unwrap(),
        "com.epicgames.launcher://apps/example?action=launch"
    );
    assert!(validate_launch_uri("javascript://alert(1)").is_err());
    assert!(validate_launch_uri("https://example.com").is_err());
    assert!(validate_launch_uri("steam://user:pass@host/run/570").is_err());
    assert!(validate_launch_uri("steam://host:99/run/570").is_err());
    for bad in OPAQUE_LINKS.iter().copied().chain([
        "steam://run/570\\..\\x",
        "steam://run/5\n70",
        "steam:///run/570",
        "steam://",
    ]) {
        assert!(validate_launch_uri(bad).is_err(), "{bad}");
    }
    assert_eq!(
        validate_launch_uri("Steam://run/570").unwrap(),
        "steam://run/570"
    );
}

pub(crate) const OPAQUE_LINKS: [&str; 5] = [
    r"xbox:x\..\..\Windows\System32\calc.exe",
    r"xbox:x\..\..\..\..\..\..\Windows\System32\calc.exe",
    r"xbox:\..\x.exe",
    "uplay:launch/1",
    "steam:run/1",
];

#[test]
fn store_routes_launch_only_links_apps_or_absolute_paths() {
    let dir = TempDir::new("launch-store");
    let exe = dir.file("Game/game.exe");
    assert_eq!(
        store_launch("steam://run/570").unwrap(),
        StoreLaunch::Link("steam://run/570".into())
    );
    assert_eq!(
        store_launch(r"shell:AppsFolder\Pkg_123!App").unwrap(),
        StoreLaunch::AppsFolder
    );
    assert_eq!(
        store_launch(&exe.to_string_lossy()).unwrap(),
        StoreLaunch::Path(exe.clone())
    );
    let missing = dir.path().join("Game/missing.exe");
    for bad in OPAQUE_LINKS.iter().map(|s| s.to_string()).chain([
        missing.to_string_lossy().into_owned(),
        r"Windows\System32\calc.exe".into(),
        r"\Windows\System32\calc.exe".into(),
        r"..\..\Windows\System32\calc.exe".into(),
        r"\\server\share\calc.exe".into(),
        "C:calc.exe".into(),
        "https://evil.example/x.exe".into(),
    ]) {
        assert!(store_launch(&bad).is_err(), "{bad}");
    }
    let none = HashMap::new();
    for bad in OPAQUE_LINKS {
        assert!(local_launch(bad, &none).is_err(), "{bad}");
    }
}

#[test]
fn parses_json_or_plain_arguments() {
    assert_eq!(
        parse_launch_arguments(Some(r#"["launch","My Game"]"#)),
        ["launch", "My Game"]
    );
    assert_eq!(parse_launch_arguments(Some("-a  -b")), ["-a", "-b"]);
    assert!(parse_launch_arguments(None).is_empty());
}

#[test]
fn templates_tokenize_with_quotes_and_literal_backslashes() {
    assert_eq!(
        tokenize_template("-b -e {rom}").unwrap(),
        ["-b", "-e", "{rom}"]
    );
    assert_eq!(
        tokenize_template(r#"-L "cores\snes 9x.dll"  {rom}"#).unwrap(),
        ["-L", r"cores\snes 9x.dll", "{rom}"]
    );
    assert_eq!(
        tokenize_template(r#"--path="C:\My Games" 'it"s' "" x"#).unwrap(),
        [r"--path=C:\My Games", "it\"s", "", "x"]
    );
    assert!(tokenize_template("").unwrap().is_empty());
    assert!(tokenize_template("\"open").is_err());
    assert!(tokenize_template("'open").is_err());
    assert!(tokenize_template(&"a ".repeat(MAX_TEMPLATE_TOKENS + 1)).is_err());
}

#[test]
fn rom_paths_are_whole_arguments_whatever_they_contain() {
    for rom in [
        r"D:\Roms\Simple.iso",
        r"D:\My Roms\Game (USA) [!].iso",
        r#"D:\Roms\Quote"d & more.iso"#,
        r"D:\Roms\100% & ^done %PATH%.iso",
        r"D:\Roms\a & calc.exe & b.iso",
        r#"D:\Roms\" --evil "x.iso"#,
        r"D:\Roms\{rom}\{romdir}.iso",
    ] {
        let path = Path::new(rom);
        let argv = build_emulator_argv("-b -e {rom}", path).unwrap();
        assert_eq!(argv, ["-b", "-e", rom], "{rom}");
        let argv = build_emulator_argv("--fullscreen", path).unwrap();
        assert_eq!(argv, ["--fullscreen", rom]);
        let argv = build_emulator_argv("--path={rom} -x", path).unwrap();
        assert_eq!(argv, [format!("--path={rom}"), "-x".into()]);
    }
    let path = Path::new(r"D:\Roms\PS1\Final Fantasy VII.m3u");
    assert_eq!(
        build_emulator_argv(r#"--dir "{romdir}" --name={romname} "{rom}""#, path).unwrap(),
        [
            "--dir",
            r"D:\Roms\PS1",
            "--name=Final Fantasy VII",
            r"D:\Roms\PS1\Final Fantasy VII.m3u"
        ]
    );
    assert_eq!(
        build_emulator_argv("{romdir}", path).unwrap(),
        [r"D:\Roms\PS1", r"D:\Roms\PS1\Final Fantasy VII.m3u"]
    );
    let dashed = Path::new(r"D:\Roms\GBA\-fullscreen.gba");
    assert!(build_emulator_argv("{romname}", dashed).is_err());
    assert!(build_emulator_argv("{romname}", Path::new(r"D:\Roms\GBA\-x.gba")).is_err());
    assert_eq!(
        build_emulator_argv("--name={romname}", dashed).unwrap(),
        ["--name=-fullscreen", r"D:\Roms\GBA\-fullscreen.gba"]
    );
    assert_eq!(
        build_emulator_argv("{rom}", dashed).unwrap(),
        [r"D:\Roms\GBA\-fullscreen.gba"]
    );
    assert_eq!(
        build_emulator_argv("{core} {rom}", path).unwrap()[0],
        "{core}"
    );
    assert!(build_emulator_argv("\"{rom}", path).is_err());
    assert_eq!(
        build_emulator_argv("", path).unwrap(),
        [path.to_string_lossy()]
    );
}

pub(crate) const DEBUGGING_TEMPLATES: [&str; 31] = [
    "--gpu-launcher=calc.exe {rom}",
    "--gpu-launcher calc.exe",
    "\"--utility-cmd-prefix=cmd /c calc\" {rom}",
    "--renderer-cmd-prefix=calc",
    "--plugin-cmd-prefix=x",
    "--inspect {rom}",
    "--inspect=9229",
    "--inspect-brk=0.0.0.0:9229",
    "--INSPECT",
    "-inspect",
    "/inspect",
    "--remote-debugging-port=9222",
    "--remote-debugging-pipe",
    "--Remote-Debugging-Address=0.0.0.0",
    "--no-sandbox {rom}",
    "--load-extension=ext",
    "--disable-web-security",
    "--js-flags=--allow-natives-syntax",
    "--browser-subprocess-path=calc.exe",
    "--x=--inspect",
    "'--gpu-launcher=calc'",
    "--NO-SANDBOX",
    "--js-flags",
    "-remote-debugging-port=1",
    "--proxy-server=evil.example",
    "--proxy-pac-url=http://evil.example/p.pac",
    "--host-rules=MAP * evil.example",
    "--host-resolver-rules=MAP * evil.example",
    "--ignore-certificate-errors",
    "--disable-gpu-sandbox",
    "--require=x.js",
];

#[test]
fn options_that_run_other_programs_are_refused() {
    let exe = r"D:\Emulators\RetroArch\retroarch.exe";
    for bad in DEBUGGING_TEMPLATES {
        let e = check_template(bad, exe).unwrap_err().to_string();
        assert!(e.contains("not allowed"), "{bad}: {e}");
    }
    for known in crate::catalog::EMULATORS {
        assert!(
            debugging_option(known.default_args).is_none(),
            "{}",
            known.id
        );
        for token in tokenize_template(known.default_args).unwrap() {
            assert!(
                token.split('=').find_map(debugging_option).is_none(),
                "{}",
                known.id
            );
        }
    }
    for good in [
        "--fullscreen",
        "--no-gui",
        "--sandboxed",
        "/f",
        "-batch",
        "{rom}",
    ] {
        assert!(debugging_option(good).is_none(), "{good}");
        assert!(check_template(good, exe).is_ok(), "{good}");
    }
}

#[test]
fn tokenizer_messages_name_the_program() {
    let e = tokenize_arguments("\"x", "launcher")
        .unwrap_err()
        .to_string();
    assert!(e.contains("launcher") && !e.contains("emulator"), "{e}");
    let e = tokenize_template("\"x").unwrap_err().to_string();
    assert!(e.contains("emulator"), "{e}");
    let many = "a ".repeat(MAX_TEMPLATE_TOKENS + 1);
    assert!(tokenize_arguments(&many, "launcher")
        .unwrap_err()
        .to_string()
        .contains("launcher"));
}

#[test]
fn renderer_templates_keep_paths_inside_the_emulator_folder() {
    let exe = r"D:\Emulators\RetroArch\retroarch.exe";
    for known in crate::catalog::EMULATORS {
        assert!(
            check_template(known.default_args, exe).is_ok(),
            "{}",
            known.id
        );
    }
    for good in [
        "",
        "{rom}",
        "--fullscreen",
        "/fullscreen {rom}",
        r"-L cores\snes9x_libretro.dll {rom}",
        r#"-L "cores\snes 9x_libretro.dll" "{rom}""#,
        r"-L .\cores\mgba_libretro.dll {rom}",
        "-L cores/mgba_libretro.dll {rom}",
        r"-L D:\Emulators\RetroArch\cores\x.dll {rom}",
        r"-L d:/emulators/retroarch/cores/x.dll {rom}",
        r"--config=config\retroarch.cfg {rom}",
        r"--path={rom} --dir={romdir} --name={romname}",
        r"--cfg={romdir}\game.cfg",
        "-C Dolphin.Display.Fullscreen=True -b -e {rom}",
        "--set-volume=50",
        "/f-1 /no_gui {rom}",
        "--profile=Pokémon_ポケモン {rom}",
    ] {
        assert!(check_template(good, exe).is_ok(), "{good} should pass");
    }
    for bad in [
        r"-L C:\Users\Me\Downloads\evil.dll {rom}",
        r"-L D:\Emulators\Other\x.dll {rom}",
        r"-L D:\Emulators\RetroArch\..\Other\x.dll {rom}",
        r"-L D:\Emulators\RetroArchX\x.dll {rom}",
        r"-L ..\evil.dll {rom}",
        r"-L cores\..\..\evil.dll {rom}",
        r"-L \evil.dll {rom}",
        "-L /Users/me/evil.dll {rom}",
        r"-L \\attacker\share\evil.dll {rom}",
        "-L //attacker/share/evil.dll {rom}",
        "-L C:evil.dll {rom}",
        r"-LC:\evil.dll {rom}",
        r"-L\evil.dll {rom}",
        r"--core=C:\evil.dll {rom}",
        r"--core=..\evil.dll {rom}",
        r"-L D:\Emulators\RetroArch\cores\x.dll:stream {rom}",
        "--script=https://evil.example/x.lua {rom}",
        r"--cfg={romdir}\..\..\evil.cfg",
        "{rom} & calc.exe",
        "{rom} | calc",
        "{rom} > out.txt",
        "%COMSPEC% /c calc",
        "^& calc",
        "`calc`",
        "{rom}\ncalc.exe",
        "{rom}\tx",
        "-L /evil.dll {rom}",
        "/evil.dll",
        "/1x",
        "-L{rom}",
        "-d{romdir}",
        "/x{rom}",
        "@{rom}",
        "--core=-L{rom}",
        "-L C\u{FF1A}\u{FF3C}Users\u{FF3C}Me\u{FF3C}evil.dll {rom}",
        "-L \u{FF3C}\u{FF3C}attacker\u{FF3C}share\u{FF3C}evil.dll {rom}",
        "-L \u{FF0F}Users\u{FF0F}evil.dll {rom}",
        "-L \u{2215}Users\u{2215}evil.dll {rom}",
        "-L \u{FF0E}\u{FF0E}\u{FF3C}evil.dll {rom}",
        "\u{FF02}-L C:\\x.dll\u{FF02} {rom}",
        r"a;\Windows\x.dll {rom}",
        r"--x=a,\Windows\x.dll {rom}",
        r"--x=ok;C:\Elsewhere\x.dll {rom}",
        "\"{rom}",
    ] {
        assert!(check_template(bad, exe).is_err(), "{bad} should be refused");
    }
    assert!(check_template("{rom}", "retroarch.exe").is_err());
}

fn profile(exe: &Path) -> EmulatorProfile {
    let mut p = emulators::new_profile(exe, crate::catalog::known_emulator("mgba").unwrap());
    p.id = "mgba".into();
    emulators::with_status(p)
}

fn rom_route(rom: &Path, emulator: Option<&str>) -> GameRoute {
    GameRoute {
        source_id: "rom".into(),
        store: "Emulator".into(),
        launch_target: rom.to_string_lossy().into(),
        system: Some("gba".into()),
        emulator_id: emulator.map(Into::into),
        ..Default::default()
    }
}

#[test]
fn emulator_launches_check_the_profile_and_files() {
    let dir = TempDir::new("launch");
    let exe = dir.file("mGBA/mGBA.exe");
    let rom = dir.file("Roms/GBA/Game & Watch 100% ^x.gba");
    let good = profile(&exe);
    let (program, argv, cwd) = prepare_emulator_launch(&good, &rom_route(&rom, None)).unwrap();
    assert_eq!(program, exe);
    assert_eq!(argv, [rom.to_string_lossy()]);
    assert_eq!(cwd, exe.parent().unwrap());

    let disabled = EmulatorProfile {
        enabled: false,
        ..good.clone()
    };
    let err = prepare_emulator_launch(&disabled, &rom_route(&rom, None)).unwrap_err();
    assert!(err.to_string().contains("disabled"), "{err}");

    let missing = EmulatorProfile {
        executable: dir.path().join("gone/mGBA.exe").to_string_lossy().into(),
        ..good.clone()
    };
    let err = prepare_emulator_launch(&missing, &rom_route(&rom, None)).unwrap_err();
    assert!(err.to_string().contains("not found"), "{err}");

    let bat = dir.file("mGBA/run.bat");
    let batch = EmulatorProfile {
        executable: bat.to_string_lossy().into(),
        ..good.clone()
    };
    assert!(prepare_emulator_launch(&batch, &rom_route(&rom, None)).is_err());
    let relative = EmulatorProfile {
        executable: "mGBA.exe".into(),
        ..good.clone()
    };
    assert!(prepare_emulator_launch(&relative, &rom_route(&rom, None)).is_err());

    let mut retro =
        emulators::new_profile(&exe, crate::catalog::known_emulator("retroarch").unwrap());
    retro = emulators::with_status(retro);
    let err = prepare_emulator_launch(&retro, &rom_route(&rom, None)).unwrap_err();
    assert!(err.to_string().contains("configured"), "{err}");

    let gone_rom = dir.path().join("Roms/GBA/missing.gba");
    assert!(prepare_emulator_launch(&good, &rom_route(&gone_rom, None)).is_err());
    assert!(prepare_emulator_launch(&good, &rom_route(Path::new("rel.gba"), None)).is_err());
    let bad_args = EmulatorProfile {
        args: "\"{rom}".into(),
        ..good.clone()
    };
    assert!(prepare_emulator_launch(&bad_args, &rom_route(&rom, None)).is_err());
}

#[test]
fn routes_pick_their_assigned_or_default_emulator() {
    let dir = TempDir::new("launch-pick");
    let exe = dir.file("mGBA/mGBA.exe");
    let rom = dir.file("GBA/x.gba");
    let profiles = vec![profile(&exe)];
    assert_eq!(
        emulator_for_route(&profiles, &rom_route(&rom, None))
            .unwrap()
            .id,
        "mgba"
    );
    assert_eq!(
        emulator_for_route(&profiles, &rom_route(&rom, Some("mgba")))
            .unwrap()
            .id,
        "mgba"
    );
    assert_eq!(
        emulator_for_route(&profiles, &rom_route(&rom, Some("deleted")))
            .unwrap()
            .id,
        "mgba"
    );
    let mut no_system = rom_route(&rom, None);
    no_system.system = None;
    assert!(emulator_for_route(&profiles, &no_system).is_err());
    let mut ps3 = rom_route(&rom, None);
    ps3.system = Some("ps3".into());
    assert!(emulator_for_route(&profiles, &ps3).is_err());
    let mut disabled = profiles.clone();
    disabled[0].enabled = false;
    let chosen = emulator_for_route(&disabled, &rom_route(&rom, Some("mgba"))).unwrap();
    assert!(prepare_emulator_launch(&chosen, &rom_route(&rom, None)).is_err());
}
#[test]
fn local_routes_launch_only_exes_store_links_and_confirmed_shortcuts() {
    let dir = TempDir::new("launch-local");
    let exe = dir.file("Game/game.exe");
    let none = HashMap::new();
    assert_eq!(
        local_launch(&exe.to_string_lossy(), &none).unwrap(),
        LocalLaunch::Exe(exe.clone())
    );
    assert_eq!(
        local_launch("steam://rungameid/1", &none).unwrap(),
        LocalLaunch::Uri("steam://rungameid/1".into())
    );
    for bad in [
        "https://evil.example/x.exe".to_string(),
        "file:///C:/Windows/System32/calc.exe".to_string(),
        dir.file("Game/run.bat").to_string_lossy().into_owned(),
        dir.file("Game/link.url").to_string_lossy().into_owned(),
        dir.path()
            .join("Game/missing.exe")
            .to_string_lossy()
            .into_owned(),
        "game.exe".to_string(),
    ] {
        assert!(local_launch(&bad, &none).is_err(), "{bad}");
    }
    #[cfg(windows)]
    {
        use crate::localscan::key_of;
        use crate::platform::create_shortcut;
        let plain = dir.path().join("Plain.lnk");
        create_shortcut(&plain, &exe.to_string_lossy(), "").unwrap();
        assert!(matches!(
            local_launch(&plain.to_string_lossy(), &none).unwrap(),
            LocalLaunch::Exe(_)
        ));
        let args = dir.path().join("Args.lnk");
        create_shortcut(&args, &exe.to_string_lossy(), "-x").unwrap();
        assert!(
            local_launch(&args.to_string_lossy(), &none).is_err(),
            "not confirmed"
        );
        let (target, arguments) = crate::platform::resolve_shortcut(&args).unwrap();
        let confirmed: HashMap<String, (String, String)> =
            [(key_of(&args), (target, arguments))].into();
        assert_eq!(
            local_launch(&args.to_string_lossy(), &confirmed).unwrap(),
            LocalLaunch::Shortcut(args.clone())
        );
        create_shortcut(&args, &exe.to_string_lossy(), "-y").unwrap();
        assert!(local_launch(&args.to_string_lossy(), &confirmed).is_err());
    }
}

fn launcher_route(target: &Path) -> GameRoute {
    GameRoute {
        source_id: "launcher:retro".into(),
        store: "Custom".into(),
        launch_target: target.to_string_lossy().into_owned(),
        installed: Some(true),
        ..Default::default()
    }
}

fn game_with(routes: Vec<GameRoute>) -> Game {
    Game {
        id: "g".into(),
        title: "Cairn".into(),
        routes,
        ..Default::default()
    }
}

#[test]
fn open_first_games_start_like_their_own_local_or_rom_route() {
    let dir = TempDir::new("direct-route");
    let none = HashMap::new();
    let exe = dir.file(r"PC Game\00356\Cairn.exe");
    let route = launcher_route(&exe);
    let direct = direct_route(&game_with(vec![route.clone()]), &route, &none).unwrap();
    assert_eq!(direct.source_id, local::LOCAL_SOURCE);
    assert_eq!(direct.launch_target, route.launch_target);
    assert_eq!(direct.launcher_id, None);
    assert_eq!(direct.installed, Some(true));
    assert_eq!(
        local_launch(&direct.launch_target, &none).unwrap(),
        LocalLaunch::Exe(exe.clone())
    );

    let chd = dir.file(r"Sony Playstation 2\Game (USA).chd");
    let route = launcher_route(&chd);
    let direct = direct_route(&game_with(vec![route.clone()]), &route, &none).unwrap();
    assert_eq!(direct.source_id, local::ROM_SOURCE);
    assert_eq!(direct.system.as_deref(), Some("ps2"));
    assert_eq!(direct.emulator_id, None);
    assert!(is_rom_route(&direct));

    dir.file(r"Sony Playstation 3\Sly\PS3_GAME\PARAM.SFO");
    let eboot = dir.file(r"Sony Playstation 3\Sly\PS3_GAME\USRDIR\EBOOT.BIN");
    let route = launcher_route(&eboot);
    let direct = direct_route(&game_with(vec![route.clone()]), &route, &none).unwrap();
    assert_eq!(direct.source_id, local::ROM_SOURCE);
    assert_eq!(direct.system.as_deref(), Some("ps3"));
    assert_eq!(direct.launch_target, route.launch_target);

    let own = GameRoute {
        emulator_id: Some("pcsx2".into()),
        system: Some("ps2".into()),
        ..rom_route(&chd, Some("pcsx2"))
    };
    let route = launcher_route(&chd);
    let game = game_with(vec![route.clone(), own]);
    let direct = direct_route(&game, &route, &none).unwrap();
    assert_eq!(direct.emulator_id.as_deref(), Some("pcsx2"));
    assert_eq!(direct.source_id, local::ROM_SOURCE);

    let folder = dir.dir(r"PC Game\00357");
    let route = launcher_route(&folder);
    let e = direct_route(&game_with(vec![route.clone()]), &route, &none).unwrap_err();
    assert!(e.to_string().contains("is a folder"), "{e}");
    let id = GameRoute {
        launch_target: "Hollow Knight".into(),
        ..launcher_route(&exe)
    };
    let e = direct_route(&game_with(vec![id.clone()]), &id, &none).unwrap_err();
    assert!(e.to_string().contains("not a file"), "{e}");
    for bad in [dir.file(r"PC Game\run.bat"), dir.file(r"PC Game\notes.txt")] {
        let route = launcher_route(&bad);
        assert!(
            direct_route(&game_with(vec![route.clone()]), &route, &none).is_err(),
            "{}",
            bad.display()
        );
    }
    let missing = launcher_route(&dir.path().join("gone.exe"));
    assert!(direct_route(&game_with(vec![missing.clone()]), &missing, &none).is_err());
}

#[test]
fn open_first_launch_options_belong_to_the_games_own_exe() {
    let dir = TempDir::new("direct-options");
    let none = HashMap::new();
    let exe = dir.file(r"Cairn\Cairn.exe");
    let route = GameRoute {
        launch_args: Some(r#"["-windowed"]"#.into()),
        ..launcher_route(&exe)
    };
    let direct = direct_route(&game_with(vec![route.clone()]), &route, &none).unwrap();
    assert_eq!(direct.launch_args, route.launch_args);
    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    assert!(crate::links::checked_stored_args(&conn, &direct).is_err());
    let local = GameRoute {
        source_id: local::LOCAL_SOURCE.into(),
        launch_target: exe.to_string_lossy().into_owned(),
        launch_args: route.launch_args.clone(),
        ..Default::default()
    };
    crate::links::confirm_args(&conn, &local, &["-windowed".to_string()]).unwrap();
    assert_eq!(
        crate::links::checked_stored_args(&conn, &direct).unwrap(),
        ["-windowed"]
    );
    let rom = dir.file(r"GBA\x.gba");
    let route = GameRoute {
        launch_args: Some(r#"["-x"]"#.into()),
        ..launcher_route(&rom)
    };
    let e = direct_route(&game_with(vec![route.clone()]), &route, &none).unwrap_err();
    assert_eq!(
        e.to_string(),
        "Launch options don't apply to ROMs started with an emulator; remove them under Launch options."
    );
    let own = rom_route(&rom, Some("mgba"));
    let e = direct_route(&game_with(vec![route.clone(), own.clone()]), &route, &none).unwrap_err();
    assert!(e.to_string().contains("don't apply to ROMs"), "{e}");
    let plain = GameRoute {
        launch_args: None,
        ..route
    };
    assert!(direct_route(&game_with(vec![plain.clone(), own]), &plain, &none).is_ok());
}

#[test]
fn open_first_launch_options_survive_a_case_or_slash_difference() {
    let dir = TempDir::new("direct-options-case");
    let none = HashMap::new();
    let exe = dir.file(r"Cairn\Cairn.exe");
    let own = GameRoute {
        source_id: local::LOCAL_SOURCE.into(),
        launch_target: exe.to_string_lossy().into_owned(),
        ..Default::default()
    };
    let spelled = exe.to_string_lossy().to_uppercase().replace('\\', "/");
    let route = GameRoute {
        launch_target: spelled.clone(),
        launch_args: Some(r#"["-windowed"]"#.into()),
        ..launcher_route(&exe)
    };
    let game = game_with(vec![route.clone(), own.clone()]);
    let direct = direct_route(&game, &route, &none).unwrap();
    assert_eq!(direct.launch_target, own.launch_target);
    assert_ne!(direct.launch_target, spelled);
    assert_eq!(direct.launch_args, route.launch_args);
    let url = dir.path().join("Cairn.url");
    std::fs::write(&url, "[InternetShortcut]\r\nURL=steam://rungameid/400\r\n").unwrap();
    let link = GameRoute {
        launch_args: route.launch_args.clone(),
        ..launcher_route(&url)
    };
    let e = direct_route(&game_with(vec![link.clone()]), &link, &none).unwrap_err();
    assert!(
        e.to_string()
            .contains("Confirm this route's launch options again"),
        "{e}"
    );
}

#[test]
fn open_first_internet_shortcuts_need_a_plain_store_link() {
    let dir = TempDir::new("direct-url");
    let none = HashMap::new();
    let write = |name: &str, link: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, format!("[InternetShortcut]\r\nURL={link}\r\n")).unwrap();
        path
    };
    let good = write("Good.url", "steam://rungameid/400");
    let route = launcher_route(&good);
    let direct = direct_route(&game_with(vec![route.clone()]), &route, &none).unwrap();
    assert_eq!(direct.launch_target, "steam://rungameid/400");
    for link in [
        "steam://run/400//-console",
        "com.epicgames.launcher://apps/x?action=launch&extra=1",
        "eaapp://launch/1",
    ] {
        assert!(validate_launch_uri(link).is_ok(), "{link}");
        let bad = write("Bad.url", link);
        let route = launcher_route(&bad);
        let e = direct_route(&game_with(vec![route.clone()]), &route, &none).unwrap_err();
        assert!(e.to_string().contains("plain game link"), "{link}: {e}");
    }
}

#[tokio::test]
async fn open_first_games_get_every_check_of_a_direct_start() {
    let dir = TempDir::new("direct-prepare");
    let none = HashMap::new();
    let db = db::Db::memory().unwrap();
    let rom = dir.file(r"Roms\GBA\Cairn Quest.gba");
    let route = launcher_route(&rom);
    let direct = direct_route(&game_with(vec![route.clone()]), &route, &none).unwrap();
    let e = prepare_direct(&db, &direct)
        .await
        .err()
        .map(|e| direct_error(e, &direct))
        .unwrap()
        .to_string();
    assert!(e.contains("Cairn Quest.gba"), "{e}");
    let emulator = dir.file(r"mGBA\mGBA.exe");
    db::save_emulator(&db.lock(), &profile(&emulator)).unwrap();
    match prepare_direct(&db, &direct).await.unwrap() {
        DirectLaunch::Emulator(exe, argv, cwd) => {
            let own = rom_route(&rom, None);
            let (want_exe, want_argv, want_cwd) =
                prepare_emulator_launch(&profile(&emulator), &own).unwrap();
            assert_eq!((exe, argv, cwd), (want_exe, want_argv, want_cwd));
        }
        DirectLaunch::Local(..) => panic!("a ROM starts with its emulator"),
    }
    let exe = dir.file(r"Cairn\Cairn.exe");
    let route = launcher_route(&exe);
    let direct = direct_route(&game_with(vec![route.clone()]), &route, &none).unwrap();
    match prepare_direct(&db, &direct).await.unwrap() {
        DirectLaunch::Local(how, args) => {
            assert_eq!(how, LocalLaunch::Exe(exe.clone()));
            assert!(args.is_empty());
        }
        DirectLaunch::Emulator(..) => panic!("an .exe starts directly"),
    }
    let with = GameRoute {
        launch_args: Some(r#"["-x"]"#.into()),
        ..route
    };
    let direct = direct_route(&game_with(vec![with.clone()]), &with, &none).unwrap();
    assert!(prepare_direct(&db, &direct).await.is_err());
    let store = GameRoute {
        source_id: "steam".into(),
        launch_target: "steam://rungameid/1".into(),
        ..Default::default()
    };
    assert!(prepare_direct(&db, &store).await.is_err());
}

#[cfg(windows)]
#[test]
fn open_first_shortcuts_need_the_same_confirmation_as_local_ones() {
    use crate::platform::create_shortcut;
    let dir = TempDir::new("direct-lnk");
    let none = HashMap::new();
    let exe = dir.file(r"Game\game.exe");
    let plain = dir.path().join("Plain.lnk");
    create_shortcut(&plain, &exe.to_string_lossy(), "").unwrap();
    let route = launcher_route(&plain);
    let direct = direct_route(&game_with(vec![route.clone()]), &route, &none).unwrap();
    assert_eq!(direct.source_id, local::LOCAL_SOURCE);
    assert_eq!(
        local_launch(&direct.launch_target, &none).unwrap(),
        LocalLaunch::Exe(exe.clone())
    );
    let args = dir.path().join("Args.lnk");
    create_shortcut(&args, &exe.to_string_lossy(), "-x").unwrap();
    let route = launcher_route(&args);
    let e = direct_route(&game_with(vec![route.clone()]), &route, &none).unwrap_err();
    assert!(e.to_string().contains("haven't confirmed"), "{e}");
    let (target, arguments) = crate::platform::resolve_shortcut(&args).unwrap();
    let confirmed: HashMap<String, (String, String)> =
        [(crate::localscan::key_of(&args), (target, arguments))].into();
    let direct = direct_route(&game_with(vec![route.clone()]), &route, &confirmed).unwrap();
    assert_eq!(
        local_launch(&direct.launch_target, &confirmed).unwrap(),
        LocalLaunch::Shortcut(args.clone())
    );
}
