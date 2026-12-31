use super::*;
use crate::localscan::tests::TempDir;

fn profile(id: &str, source: &str, detected: Option<&str>, exe: &str) -> EmulatorProfile {
    EmulatorProfile {
        id: id.into(),
        name: id.into(),
        executable: exe.into(),
        args: "{rom}".into(),
        rom_folders: vec![],
        extensions: vec![],
        systems: vec!["gba".into(), "gb".into()],
        enabled: true,
        source: source.into(),
        detected_as: detected.map(Into::into),
        available: true,
        needs_configuration: false,
        added_at: 0,
    }
}

fn listed(conn: &Connection) -> Vec<EmulatorProfile> {
    refresh_available(db::emulator_profiles(conn).unwrap())
}

#[test]
fn discovery_dedupes_keeps_edits_and_honours_tombstones() {
    let dir = TempDir::new("emu-discovery");
    for f in [
        "Dolphin/Dolphin.exe",
        "Dolphin/DolphinTool.exe",
        "pcsx2/pcsx2-qt.exe",
        "RetroArch/retroarch.exe",
        "a/b/c/mGBA/mGBA.exe",
        "a/b/c/d/e/Ryujinx/Ryujinx.exe",
        ".hidden/xemu.exe",
    ] {
        dir.file(f);
    }
    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    let root = normalize_path(&dir.path().to_string_lossy()).unwrap();
    let none = std::collections::HashSet::new();
    let found = discover(
        dir.path(),
        &none,
        &HashSet::new(),
        ScanLimits::EMULATORS_QUICK,
        &mut |_, _| {},
    )
    .unwrap();
    let names: Vec<_> = found.found.iter().map(|f| f.known.id).collect();
    assert_eq!(
        names,
        ["mgba", "dolphin", "pcsx2", "retroarch"],
        "{names:?}"
    );

    let counts = apply_discovered(&conn, &found).unwrap();
    assert_eq!((counts.added, counts.updated), (4, 0));
    assert!(db::emulator_profiles(&conn)
        .unwrap()
        .iter()
        .all(|p| !p.available));
    let list = listed(&conn);
    assert_eq!(unavailable_in_root(&list, &root), 0);
    let retro = list.iter().find(|p| p.name == "RetroArch").unwrap();
    assert!(retro.needs_configuration && retro.available);
    assert_eq!(retro.source, "discovered");
    assert!(retro.added_at > 0);

    let mut dolphin = list.iter().find(|p| p.name == "Dolphin").unwrap().clone();
    dolphin.name = "My Dolphin".into();
    dolphin.args = "-e {rom}".into();
    dolphin.systems = vec!["gc".into()];
    dolphin.enabled = false;
    db::save_emulator(&conn, &dolphin).unwrap();
    let pcsx2 = list.iter().find(|p| p.name == "PCSX2").unwrap();
    assert!(db::remove_emulator(&conn, &pcsx2.id).unwrap());

    let ignored = db::ignore_keys(&conn, db::IGNORE_EMULATOR).unwrap();
    let again = discover(
        dir.path(),
        &ignored,
        &HashSet::new(),
        ScanLimits::EMULATORS_QUICK,
        &mut |_, _| {},
    )
    .unwrap();
    assert_eq!(again.found.len(), 3);
    let counts = apply_discovered(&conn, &again).unwrap();
    assert_eq!((counts.added, counts.updated), (0, 0));
    apply_discovered(&conn, &found).unwrap();
    let list = listed(&conn);
    assert_eq!(list.len(), 3);
    let kept = list.iter().find(|p| p.id == dolphin.id).unwrap();
    assert_eq!(
        (kept.name.as_str(), kept.args.as_str(), kept.enabled),
        ("My Dolphin", "-e {rom}", false)
    );
    assert_eq!(kept.systems, ["gc"]);
    assert_eq!(kept.added_at, dolphin.added_at, "addedAt never changes");

    std::fs::remove_file(dir.path().join("a/b/c/mGBA/mGBA.exe")).unwrap();
    let after = discover(
        dir.path(),
        &ignored,
        &HashSet::new(),
        ScanLimits::EMULATORS_QUICK,
        &mut |_, _| {},
    )
    .unwrap();
    apply_discovered(&conn, &after).unwrap();
    let list = listed(&conn);
    assert_eq!(list.len(), 3);
    assert_eq!(unavailable_in_root(&list, &root), 1);
    assert!(!list.iter().find(|p| p.name == "mGBA").unwrap().available);

    let db2 = db::Db::memory().unwrap();
    let conn2 = db2.lock();
    let exe = dir.path().join("Dolphin").join("dolphin.EXE");
    let manual = profile("manual", "manual", None, &exe.to_string_lossy());
    db::save_emulator(&conn2, &manual).unwrap();
    let counts = apply_discovered(&conn2, &again).unwrap();
    assert_eq!((counts.added, counts.updated), (2, 1));
    let list = listed(&conn2);
    assert_eq!(list.len(), 3);
    let m = list.iter().find(|p| p.id == "manual").unwrap();
    assert_eq!(m.detected_as.as_deref(), Some("dolphin"));
    assert_eq!(m.systems, ["gba", "gb"], "user systems kept");
}

#[test]
fn a_second_copy_of_a_known_emulator_is_added_disabled() {
    let dir = TempDir::new("emu-second-copy");
    dir.file("Dolphin/Dolphin.exe");
    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    let none = std::collections::HashSet::new();
    apply_discovered(
        &conn,
        &discover(
            dir.path(),
            &none,
            &HashSet::new(),
            ScanLimits::EMULATORS_QUICK,
            &mut |_, _| {},
        )
        .unwrap(),
    )
    .unwrap();
    let first = listed(&conn);
    assert!(first[0].enabled);
    dir.file("Other/dolphin.exe");
    let counts = apply_discovered(
        &conn,
        &discover(
            dir.path(),
            &none,
            &HashSet::new(),
            ScanLimits::EMULATORS_QUICK,
            &mut |_, _| {},
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(counts.added, 1);
    let list = listed(&conn);
    let copy = list.iter().find(|p| p.id != first[0].id).unwrap();
    assert!(!copy.enabled, "the new copy is disabled");
    assert_eq!(default_for_system(&list, "gc").unwrap().id, first[0].id);
}

#[test]
fn default_emulator_selection_is_deterministic() {
    let dir = TempDir::new("emu-default");
    let exe = |n: &str| dir.file(n).to_string_lossy().into_owned();
    let mut profiles = vec![
        with_status(profile(
            "retro",
            "discovered",
            Some("retroarch"),
            &exe("r/retroarch.exe"),
        )),
        with_status(profile(
            "mesen",
            "discovered",
            Some("mesen"),
            &exe("m/Mesen.exe"),
        )),
        with_status(profile(
            "mgba",
            "discovered",
            Some("mgba"),
            &exe("g/mGBA.exe"),
        )),
    ];
    profiles[0].args = "-L cores\\CORE_NAME_libretro.dll {rom}".into();
    profiles[0] = with_status(profiles[0].clone());
    assert!(profiles[0].needs_configuration);
    assert_eq!(default_for_system(&profiles, "gb").unwrap().id, "mgba");
    profiles[1].added_at = 1;
    profiles[2].added_at = 2;
    assert_eq!(default_for_system(&profiles, "gb").unwrap().id, "mesen");
    profiles[1].added_at = 0;
    profiles[2].added_at = 0;
    let mut twins = vec![
        with_status(profile(
            "emu:zzz",
            "discovered",
            Some("mgba"),
            &exe("b/mGBA.exe"),
        )),
        with_status(profile(
            "emu:aaa",
            "discovered",
            Some("mgba"),
            &exe("a/mGBA.exe"),
        )),
    ];
    twins[0].name = "mGBA".into();
    twins[1].name = "mGBA".into();
    assert_eq!(default_for_system(&twins, "gba").unwrap().id, "emu:aaa");
    twins.reverse();
    assert_eq!(default_for_system(&twins, "gba").unwrap().id, "emu:aaa");

    profiles[2].enabled = false;
    assert_eq!(default_for_system(&profiles, "gb").unwrap().id, "mesen");
    profiles[1].executable = dir.path().join("gone.exe").to_string_lossy().into();
    profiles[1] = with_status(profiles[1].clone());
    assert!(!profiles[1].available);
    assert!(
        default_for_system(&profiles, "gb").is_none(),
        "RetroArch unconfigured"
    );
    profiles[0].args = "-L cores\\mgba_libretro.dll {rom}".into();
    profiles[0] = with_status(profiles[0].clone());
    assert_eq!(default_for_system(&profiles, "gb").unwrap().id, "retro");
    profiles.push(with_status(profile(
        "mine",
        "manual",
        None,
        &exe("x/my.exe"),
    )));
    assert_eq!(default_for_system(&profiles, "gba").unwrap().id, "mine");
    assert!(default_for_system(&profiles, "ps3").is_none());
    assert!(!executable_ok("mGBA.exe"));
    assert!(!executable_ok(&exe("x/run.bat")));
    assert!(!executable_path_ok(r"\\server\share\emu.exe"));
    assert!(executable_path_ok(r"D:\Emu\Dolphin.EXE"));
}
const LAUNCHER: &[(&str, &[&str])] = &[
    ("Azahar", &["azahar.exe"]),
    ("BizHawk", &["EmuHawk.exe", "dll/"]),
    ("BlueMSX", &["blueMSX.exe"]),
    ("BSNES HD", &["bsnes_hd.exe"]),
    ("Cemu", &["Cemu.exe"]),
    ("Citra", &["citra-qt.exe", "citra.exe"]),
    ("Citron", &["citron.exe"]),
    ("Citron Neo", &["citron.exe"]),
    ("DeSmuME X432R", &["DeSmuME_X432R_x64.exe"]),
    ("Dolphin", &["Dolphin.exe", "User/"]),
    (
        "DuckStation",
        &[
            "duckstation-nogui-x64-ReleaseLTCG.exe",
            "duckstation-qt-x64-ReleaseLTCG.exe",
        ],
    ),
    ("Eden", &["eden.exe"]),
    ("Eglantine", &["eden-cli.exe", "eglantine.exe"]),
    ("FCEUX", &["fceux64.exe"]),
    ("Final Burn Neo", &["fbneo64.exe"]),
    ("Kega Fusion", &["Fusion.exe"]),
    ("KytyPS5", &["kyty_emulator.exe"]),
    ("Lichii", &["eden-cli.exe", "lichii.exe"]),
    ("Lichii Frizti", &["lichii.exe"]),
    ("Lichii Sharkiix", &["lichii.exe"]),
    ("Mednafen", &["mednafen.exe"]),
    ("melonDS", &["melonDS.exe"]),
    ("Mesen", &["Backups/", "Mesen.exe"]),
    ("Mesen 2", &["Mesen.exe"]),
    ("mGBA", &["mGBA.exe"]),
    ("Orchid", &["eden-cli.exe", "orchid.exe"]),
    ("PCSX2", &["pcsx2-qtx64-avx2.exe"]),
    ("PokeDinner", &["eden-cli.exe", "eglantine.exe"]),
    ("PPSSPP", &["PPSSPPWindows64.exe"]),
    ("Project64", &["Project64.exe"]),
    ("Redream", &["redream.exe"]),
    ("RetroArch", &["cores/", "retroarch.exe"]),
    ("RPCS3", &["dev_hdd0/", "rpcs3.exe"]),
    ("Ryubing", &["Ryujinx.exe"]),
    ("Ryujinx", &["Ryujinx.exe"]),
    ("Selevet", &["selevet.exe"]),
    ("ShadPS4", &["shadPS4.exe"]),
    ("ShadPS4 GR2fork", &["GR2Launcher.exe"]),
    ("SharpEmu", &["SharpEmu.exe"]),
    ("Snes9x", &["snes9x-x64.exe"]),
    ("Visualboy Advance", &["visualboyadvance-m.exe"]),
    ("Vita3K", &["Vita3K.exe"]),
    ("Xemu", &["xemu.exe"]),
    ("Xenia", &["Emulators/", "XeniaManager.exe"]),
    ("Xenia/Emulators", &["Xenia Canary/"]),
    (
        "Xenia/Emulators/Xenia Canary",
        &["cache/", "xenia_canary.exe"],
    ),
    ("Yuzu", &["yuzu.exe"]),
    ("Shared", &["shaders/", "Tools/"]),
    ("Shared/Tools", &["updater.exe"]),
];

fn launcher(dir: &TempDir) -> PathBuf {
    let root = dir.dir("Launcher/Emulators");
    for (folder, entries) in LAUNCHER {
        for entry in *entries {
            match entry.strip_suffix('/') {
                Some(sub) => {
                    dir.dir(&format!("Launcher/Emulators/{folder}/{sub}"));
                }
                None => {
                    dir.file(&format!("Launcher/Emulators/{folder}/{entry}"));
                }
            }
        }
    }
    for i in 0..400 {
        dir.file(&format!(
            "Launcher/Emulators/RPCS3/dev_hdd0/game/BLUS{i:05}/USRDIR/EBOOT.BIN"
        ));
    }
    for i in 0..400 {
        dir.file(&format!(
            "Launcher/Emulators/RetroArch/cores/core{i:03}_libretro.dll"
        ));
    }
    for i in 0..300 {
        dir.file(&format!("Launcher/Emulators/Shared/shaders/s{i:03}/x.glsl"));
    }
    dir.file("Launcher/Emulators/Mesen/Backups/Mesen.2.1.exe");
    dir.file("Launcher/Emulators/RetroArch/cores/retroarch.exe");
    root
}

#[test]
fn a_launcher_style_emulator_root_is_scanned_quickly_and_completely() {
    let dir = TempDir::new("emu-launcher");
    let root = launcher(&dir);
    let none = HashSet::new();
    let found = discover(
        &root,
        &none,
        &HashSet::new(),
        ScanLimits::EMULATORS_QUICK,
        &mut |_, _| {},
    )
    .unwrap();
    assert!(!found.truncated);
    assert!(found.unreadable.is_empty());
    let top = LAUNCHER.iter().filter(|(f, _)| !f.contains('/')).count();
    let listed: usize = LAUNCHER.iter().map(|(_, entries)| entries.len()).sum();
    assert_eq!(found.visited, top + listed);
    assert!(found.visited < 150);
    let mut ids: Vec<&str> = found.found.iter().map(|f| f.known.id).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(found.found.len(), 41, "{:?}", found.found);
    for id in [
        "azahar",
        "bizhawk",
        "bsnes",
        "cemu",
        "citra",
        "citron",
        "desmume",
        "dolphin",
        "duckstation",
        "eden",
        "eglantine",
        "fceux",
        "fbneo",
        "kega-fusion",
        "lichii",
        "mednafen",
        "melonds",
        "mesen",
        "mgba",
        "orchid",
        "pcsx2",
        "ppsspp",
        "project64",
        "redream",
        "retroarch",
        "rpcs3",
        "ryujinx",
        "selevet",
        "shadps4",
        "snes9x",
        "vbam",
        "vita3k",
        "xemu",
        "xenia-canary",
        "yuzu",
    ] {
        assert!(ids.contains(&id), "{id} missing");
    }
    let path_of = |id: &str| {
        found
            .found
            .iter()
            .find(|f| f.known.id == id)
            .unwrap()
            .path
            .clone()
    };
    assert!(
        path_of("duckstation").to_string_lossy().contains("-qt-"),
        "GUI build preferred"
    );
    assert!(path_of("citra").ends_with("citra-qt.exe"));
    assert!(path_of("xenia-canary").ends_with("Xenia Canary/xenia_canary.exe"));
    assert!(path_of("retroarch").ends_with("RetroArch/retroarch.exe"));

    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    let counts = apply_discovered(&conn, &found).unwrap();
    assert_eq!(counts.added, 41);
    let list = refresh_available(db::emulator_profiles(&conn).unwrap());
    let by_name = |name: &str| {
        list.iter()
            .find(|p| p.name == name)
            .unwrap_or_else(|| panic!("{name}"))
    };
    for (enabled, disabled) in [
        ("Ryubing", "Ryujinx"),
        ("Citron", "Citron Neo"),
        ("Lichii", "Lichii Frizti"),
        ("Lichii", "Lichii Sharkiix"),
        ("Mesen", "Mesen 2"),
        ("Eglantine", "PokeDinner"),
    ] {
        assert!(by_name(enabled).enabled, "{enabled}");
        assert!(!by_name(disabled).enabled, "{disabled}");
    }
    assert_eq!(by_name("BSNES HD").detected_as.as_deref(), Some("bsnes"));
    assert_eq!(
        by_name("FinalBurn Neo").detected_as.as_deref(),
        Some("fbneo")
    );
    assert!(by_name("FinalBurn Neo").needs_configuration);
    assert!(by_name("RetroArch").needs_configuration);
    let added: HashSet<i64> = list.iter().map(|p| p.added_at).collect();
    assert_eq!(added.len(), 1, "one scan, one addedAt");
    let default = |system: &str| default_for_system(&list, system).map(|p| p.name.clone());
    assert_eq!(default("gba").as_deref(), Some("mGBA"));
    assert_eq!(default("ps1").as_deref(), Some("DuckStation"));
    assert_eq!(default("ps2").as_deref(), Some("PCSX2"));
    assert_eq!(default("switch").as_deref(), Some("Ryubing"));
    assert_eq!(default("snes").as_deref(), Some("Snes9x"));
    assert_eq!(default("n3ds").as_deref(), Some("Azahar"));
    assert_eq!(default("xbox360").as_deref(), Some("Xenia Canary"));
    assert_eq!(
        default("arcade"),
        None,
        "FinalBurn Neo and RetroArch need setup"
    );

    let tiny = ScanLimits {
        max_depth: 5,
        max_entries: 60,
    };
    let cut = discover(&root, &none, &HashSet::new(), tiny, &mut |_, _| {}).unwrap();
    assert!(cut.truncated);
    assert!(!cut.found.is_empty() && cut.found.len() < 41);
    let all = discover(
        &root,
        &none,
        &HashSet::new(),
        ScanLimits::EMULATORS_FULL,
        &mut |_, _| {},
    )
    .unwrap();
    assert!(!all.truncated);
    assert_eq!(all.found.len(), 41);
}

#[test]
fn new_executables_and_arguments_are_confirmed_natively() {
    let stored = profile("mgba", "manual", None, r"D:\Emu\mGBA\mGBA.exe");
    assert!(needs_confirmation(None, &stored), "a new profile");
    let mut same = stored.clone();
    assert!(!needs_confirmation(Some(&stored), &same), "unchanged");
    same.name = "mGBA (dev)".into();
    same.enabled = false;
    same.systems = vec!["gba".into()];
    assert!(
        !needs_confirmation(Some(&stored), &same),
        "name, systems, enabled"
    );
    let mut args = stored.clone();
    args.args = "-f {rom}".into();
    assert!(needs_confirmation(Some(&stored), &args));
    let mut exe = stored.clone();
    exe.executable = r"D:\Emu\Other\x.exe".into();
    assert!(needs_confirmation(Some(&stored), &exe));

    let mut shown = stored.clone();
    shown.args = r#"-L "cores\a b.dll" --fullscreen"#.into();
    let text = confirmation_prompt(&shown).unwrap();
    assert!(
        text.contains("Name: mgba") && text.contains(r"D:\Emu\mGBA\mGBA.exe"),
        "{text}"
    );
    assert!(
        text.contains("  1. -L\n  2. cores\\a b.dll\n  3. --fullscreen\n  4. {rom}"),
        "{text}"
    );
    shown.args = "--path={rom}".into();
    let text = confirmation_prompt(&shown).unwrap();
    assert!(text.contains("  1. --path={rom}\n\n"), "{text}");
    shown.args = "\"open".into();
    assert!(confirmation_prompt(&shown).is_err());
}

#[test]
fn options_that_run_other_programs_are_refused_at_launch_too() {
    let dir = TempDir::new("emu-debug-flags");
    let exe = dir.file("mGBA/mGBA.exe");
    let rom = dir.file("Roms/x.gba");
    let mut p = with_status(profile("mgba", "manual", None, &exe.to_string_lossy()));
    let route = crate::types::GameRoute {
        source_id: "rom".into(),
        store: "Emulator".into(),
        launch_target: rom.to_string_lossy().into(),
        system: Some("gba".into()),
        ..Default::default()
    };
    assert!(crate::launch::prepare_emulator_launch(&p, &route).is_ok());
    p.args = "--gpu-launcher=calc.exe {rom}".into();
    assert!(crate::launch::prepare_emulator_launch(&p, &route).is_err());
}

#[test]
fn renderer_saves_keep_the_executable_and_check_new_arguments() {
    let exe = r"D:\Emulators\mGBA\mGBA.exe";
    let stored = profile("mgba", "discovered", Some("mgba"), exe);
    let none = |_: &str| None;
    let edit = |f: &dyn Fn(&mut EmulatorProfile)| {
        let mut p = stored.clone();
        f(&mut p);
        p
    };

    let (saved, used) = accept_renderer_profile(
        Some(&stored),
        edit(&|p| {
            p.name = "Mine".into();
            p.executable = "d:/emulators/mgba/MGBA.EXE".into();
            p.systems = vec!["gba".into()];
            p.extensions = vec![".gba".into()];
            p.enabled = false;
            p.args = "-f {rom}".into();
        }),
        none,
    )
    .unwrap();
    assert!(!used);
    assert_eq!(saved.executable, exe);
    assert_eq!(
        (saved.name.as_str(), saved.args.as_str()),
        ("Mine", "-f {rom}")
    );

    let calc = r"C:\Windows\System32\calc.exe";
    let swapped = edit(&|p| p.executable = calc.into());
    assert!(accept_renderer_profile(Some(&stored), swapped.clone(), none).is_err());
    assert!(accept_renderer_profile(None, swapped.clone(), none).is_err());
    let climb = edit(&|p| p.executable = r"D:\Emulators\mGBA\..\..\Windows\calc.exe".into());
    assert!(accept_renderer_profile(Some(&stored), climb, none).is_err());

    let picked = r"D:\Emulators\mGBA 2\mGBA.exe";
    let pick =
        |raw: &str| (normalize_path(raw) == normalize_path(picked)).then(|| picked.to_string());
    let moved = edit(&|p| p.executable = r"d:\emulators\MGBA 2\mgba.exe".into());
    let (saved, used) = accept_renderer_profile(Some(&stored), moved, pick).unwrap();
    assert!(used);
    assert_eq!(saved.executable, picked);
    let new = edit(&|p| {
        p.id = "new".into();
        p.executable = picked.into();
    });
    assert!(accept_renderer_profile(None, new, pick).is_ok());
    assert!(accept_renderer_profile(None, swapped, pick).is_err());

    let evil = edit(&|p| p.args = r"-L C:\Users\Me\Downloads\evil.dll {rom}".into());
    assert!(accept_renderer_profile(Some(&stored), evil.clone(), none).is_err());
    let mut new_evil = evil.clone();
    new_evil.executable = picked.into();
    assert!(accept_renderer_profile(None, new_evil, pick).is_err());
    let shell = edit(&|p| p.args = "{rom} & calc".into());
    assert!(accept_renderer_profile(Some(&stored), shell, none).is_err());

    let legacy = EmulatorProfile {
        args: r"-L C:\Shared\cores\x.dll {rom}".into(),
        ..stored.clone()
    };
    let toggled = EmulatorProfile {
        enabled: false,
        ..legacy.clone()
    };
    let (saved, _) = accept_renderer_profile(Some(&legacy), toggled, none).unwrap();
    assert_eq!(saved.args, legacy.args);
    assert!(!saved.enabled);
    let repointed = EmulatorProfile {
        executable: picked.into(),
        ..legacy.clone()
    };
    assert!(accept_renderer_profile(Some(&legacy), repointed, pick).is_err());
    let fine = EmulatorProfile {
        executable: picked.into(),
        ..stored.clone()
    };
    assert!(accept_renderer_profile(Some(&stored), fine, pick).is_ok());
}

#[test]
fn profiles_are_named_after_their_folder_when_it_differs() {
    let known = |id: &str| catalog::known_emulator(id).unwrap();
    let name = |path: &str, id: &str| profile_name(Path::new(path), known(id));
    assert_eq!(name(r"C:\E\Ryubing\Ryujinx.exe", "ryujinx"), "Ryubing");
    assert_eq!(name(r"C:\E\Ryujinx\Ryujinx.exe", "ryujinx"), "Ryujinx");
    assert_eq!(name(r"C:\E\Citron Neo\citron.exe", "citron"), "Citron Neo");
    assert_eq!(name(r"C:\E\dolphin\Dolphin.exe", "dolphin"), "Dolphin");
    assert_eq!(name(r"C:\E\RPCS3\bin\rpcs3.exe", "rpcs3"), "RPCS3");
    assert_eq!(
        name(r"C:\E\Final Burn Neo\fbneo64.exe", "fbneo"),
        "FinalBurn Neo"
    );
    assert_eq!(name(r"C:\rpcs3.exe", "rpcs3"), "RPCS3");
}
