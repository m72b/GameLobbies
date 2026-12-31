use super::*;

#[test]
fn folder_aliases_ignore_case_spaces_and_punctuation() {
    for (name, id) in [
        ("Sony 3", "ps3"),
        ("Sony Playstation", "ps1"),
        ("Sony Playstation 2", "ps2"),
        ("Sony Playstation 3", "ps3"),
        ("Sony Playstation 4", "ps4"),
        ("Sony Playstation Portable", "psp"),
        ("sony   playstation portable", "psp"),
        ("PC Game", "pc"),
        ("PC Games", "pc"),
        ("pcgame", "pc"),
        ("PlayStation 3", "ps3"),
        ("ps3", "ps3"),
        ("PS-3", "ps3"),
        ("  playstation_3 ", "ps3"),
        ("Switch", "switch"),
        ("Nintendo Switch", "switch"),
        ("NS", "switch"),
        ("nintendo-switch", "switch"),
        ("PSX", "ps1"),
        ("Sony 2", "ps2"),
        ("PS Vita", "psvita"),
        ("GameCube", "gc"),
        ("Wii U", "wiiu"),
        ("WiiU", "wiiu"),
        ("Wii", "wii"),
        ("3DS", "n3ds"),
        ("Nintendo DS", "nds"),
        ("Game Boy Advance", "gba"),
        ("GBC", "gb"),
        ("Game Boy Color", "gb"),
        ("N64", "n64"),
        ("Super Famicom", "snes"),
        ("NES", "nes"),
        ("Mega Drive", "genesis"),
        ("Sega Genesis", "genesis"),
        ("Dreamcast", "dreamcast"),
        ("Sega Saturn", "saturn"),
        ("Xbox", "xbox"),
        ("Xbox 360", "xbox360"),
        ("MAME", "arcade"),
        ("PC", "pc"),
        ("Windows", "pc"),
    ] {
        assert_eq!(system_for_folder(name).map(|s| s.id), Some(id), "{name}");
    }
    for name in ["Wii Sports", "Sony", "Nintendo", "Roms", "", "---", "PS5"] {
        assert!(system_for_folder(name).is_none(), "{name}");
    }
}

#[test]
fn catalog_is_consistent() {
    let mut ids = std::collections::HashSet::new();
    let mut aliases = std::collections::HashMap::new();
    for s in SYSTEMS {
        assert!(ids.insert(s.id), "duplicate system {}", s.id);
        for alias in s.aliases {
            let owner = aliases.entry(alias_key(alias)).or_insert(s.id);
            assert_eq!(*owner, s.id, "alias {alias} names two systems");
        }
        for ext in s.extensions {
            assert!(ext.starts_with('.') && *ext == ext.to_lowercase(), "{ext}");
        }
    }
    let mut exes = std::collections::HashSet::new();
    for e in EMULATORS {
        assert!(!e.systems.is_empty());
        for s in e.systems {
            assert!(is_system_id(s), "{} lists unknown system {s}", e.id);
        }
        for prefix in e.prefixes {
            assert_eq!(*prefix, prefix.to_lowercase());
        }
        for exe in e.executables {
            assert!(exe.ends_with(".exe") && *exe == exe.to_lowercase());
            assert!(exes.insert(*exe), "{exe} listed twice");
        }
        assert!(
            e.default_args.contains("{rom"),
            "{} template lacks {{rom}}",
            e.id
        );
        assert!(crate::launch::tokenize_template(e.default_args).is_ok());
    }
    assert!(known_emulator("retroarch").unwrap().needs_configuration);
}

#[test]
fn every_default_template_passes_the_template_checks() {
    for e in EMULATORS {
        let exe = format!(r"D:\Emulators\{}\{}", e.name, e.executables[0]);
        crate::launch::check_template(e.default_args, &exe)
            .unwrap_or_else(|err| panic!("{}: {err:#}", e.id));
        crate::launch::check_no_debugging_options(e.default_args, "emulator")
            .unwrap_or_else(|err| panic!("{}: {err:#}", e.id));
    }
}

#[test]
fn executables_map_to_known_emulators() {
    let id = |name: &str| emulator_for_executable(name).map(|e| e.id);
    for (exe, expected) in [
        ("Dolphin.exe", "dolphin"),
        ("pcsx2-qtx64-avx2.exe", "pcsx2"),
        ("pcsx2-qt.exe", "pcsx2"),
        ("duckstation-qt-x64-ReleaseLTCG.exe", "duckstation"),
        ("duckstation-nogui-x64-ReleaseLTCG.exe", "duckstation"),
        ("PPSSPPWindows64.exe", "ppsspp"),
        ("Ryujinx.exe", "ryujinx"),
        ("citra-qt.exe", "citra"),
        ("citron.exe", "citron"),
        ("eden.exe", "eden"),
        ("eglantine.exe", "eglantine"),
        ("lichii.exe", "lichii"),
        ("orchid.exe", "orchid"),
        ("selevet.exe", "selevet"),
        ("yuzu.exe", "yuzu"),
        ("shadPS4.exe", "shadps4"),
        ("xenia_canary.exe", "xenia-canary"),
        ("retroarch.exe", "retroarch"),
        ("DeSmuME_X432R_x64.exe", "desmume"),
        ("DeSmuME.exe", "desmume"),
        ("EmuHawk.exe", "bizhawk"),
        ("fceux64.exe", "fceux"),
        ("bsnes_hd.exe", "bsnes"),
        ("Fusion.exe", "kega-fusion"),
        ("mednafen.exe", "mednafen"),
        ("redream.exe", "redream"),
        ("visualboyadvance-m.exe", "vbam"),
        ("fbneo64.exe", "fbneo"),
        ("Mesen.exe", "mesen"),
        ("Vita3K.exe", "vita3k"),
        ("Cemu.exe", "cemu"),
        ("azahar.exe", "azahar"),
        ("melonDS.exe", "melonds"),
        ("Project64.exe", "project64"),
        ("snes9x-x64.exe", "snes9x"),
        ("xemu.exe", "xemu"),
    ] {
        assert_eq!(id(exe), Some(expected), "{exe}");
    }
    for exe in [
        "DolphinTool.exe",
        "yuzu-cmd.exe",
        "eden-cli.exe",
        "dolphin.dll",
        "XeniaManager.exe",
        "GR2Launcher.exe",
        "blueMSX.exe",
        "kyty_emulator.exe",
        "SharpEmu.exe",
        "RegroupLogs.exe",
        "desmume-updater.exe",
        "desmume_uninstall.exe",
        "DeSmuME-cli.exe",
        "desmume_room.exe",
        "Mesen.2.1.exe",
    ] {
        assert_eq!(id(exe), None, "{exe}");
    }
    let (_, qt) = match_executable("duckstation-qt-x64-ReleaseLTCG.exe").unwrap();
    let (_, nogui) = match_executable("duckstation-nogui-x64-ReleaseLTCG.exe").unwrap();
    assert!(qt < nogui);
}

#[test]
fn default_emulator_preference() {
    assert!(preference("mgba", "gba").unwrap() < preference("retroarch", "gba").unwrap());
    assert!(preference("ryujinx", "switch").unwrap() < preference("yuzu", "switch").unwrap());
    assert!(preference("mgba", "gb").unwrap() < preference("mesen", "gb").unwrap());
    assert_eq!(preference("dolphin", "ps2"), None);
    assert_eq!(preference("nope", "ps2"), None);
}

#[test]
fn titles_drop_tags_and_find_discs() {
    assert_eq!(clean_title("Super Mario World (USA)"), "Super Mario World");
    assert_eq!(clean_title("Zelda (Europe) (Rev 1) [!]"), "Zelda");
    assert_eq!(
        clean_title("Final_Fantasy_VII (Disc 1)"),
        "Final Fantasy VII"
    );
    assert_eq!(clean_title("[BLUS30443] Demon's Souls"), "Demon's Souls");
    assert_eq!(clean_title("(USA)"), "(USA)");
    assert_eq!(clean_title("Game - "), "Game");
    assert_eq!(title_key("Zelda (USA)"), title_key("ZELDA (Europe)"));
    assert_eq!(
        disc_info("Final Fantasy VII (USA) (Disc 2)"),
        Some((2, "Final Fantasy VII (USA)".into()))
    );
    assert_eq!(disc_info("Game [CD3 of 4]").unwrap().0, 3);
    assert_eq!(
        disc_info("Game (Disk 1 of 2) (USA)").unwrap().1,
        "Game (USA)"
    );
    assert_eq!(disc_info("Game (USA)"), None);
}

#[test]
fn switch_updates_and_dlc_are_recognised() {
    assert!(!switch_extra_content("Zelda [01007EF00011E000][v0]"));
    assert!(switch_extra_content("Zelda [01007EF00011E800][v65536]"));
    assert!(switch_extra_content(
        "Zelda DLC Pack [01007EF00011F001][v0]"
    ));
    assert!(switch_extra_content("Zelda (Update 1.6.0)"));
    assert!(switch_extra_content("Zelda [UPD]"));
    assert!(switch_extra_content("Zelda [DLC]"));
    assert!(!switch_extra_content("Updated Adventure"));
    assert!(!switch_extra_content("Zelda"));
}

#[test]
fn extensions_are_lower_cased() {
    assert_eq!(extension_of("Game.ISO").as_deref(), Some(".iso"));
    assert_eq!(extension_of("noext"), None);
    assert_eq!(extension_of("trailing."), None);
    assert!(systems_for_extension(".nsp")
        .iter()
        .any(|s| s.id == "switch"));
    assert!(systems_for_extension(".iso").len() > 3);
}
