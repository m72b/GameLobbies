use super::*;
use crate::localscan::tests::TempDir;
use crate::roots::RootGuard;
use crate::types::{GamePageCustom, GamePatch};

struct Fixture {
    db: Db,
    dir: TempDir,
}

impl Fixture {
    fn new(name: &str) -> Self {
        Self {
            db: Db::memory().unwrap(),
            dir: TempDir::new(name),
        }
    }

    fn add_root(&self, kind: &str, rel: &str) -> LibraryRoot {
        let path = self.dir.dir(rel);
        crate::roots::add(
            &self.db.lock(),
            kind,
            &path.to_string_lossy(),
            &RootGuard::default(),
        )
        .unwrap()
    }

    fn scan(&self) -> ScanSummary {
        let roots = crate::roots::list(&self.db.lock()).unwrap();
        scan_roots(&self.db, &roots, false, &mut |_| {}).unwrap()
    }

    fn games(&self) -> Vec<Game> {
        db::all_games(&self.db.lock()).unwrap()
    }

    fn game(&self, title: &str) -> Game {
        self.games().into_iter().find(|g| g.title == title).unwrap()
    }
}

#[test]
fn scans_add_rom_and_pc_games_with_default_emulators_and_are_idempotent() {
    let f = Fixture::new("local-scan");
    f.dir.file("Emu/mGBA/mGBA.exe");
    f.dir.file("Emu/Dolphin/Dolphin.exe");
    f.dir.file("Roms/GBA/Pokemon Emerald (USA).gba");
    f.dir.file("Roms/GameCube/Zelda (USA).rvz");
    f.dir.file("Roms/PS2/Okami (USA).iso");
    f.dir.file("Roms/PC/Celeste/Celeste.exe");
    f.dir.file("Roms/Odd/thing.bin");
    f.add_root("emulators", "Emu");
    let games_root = f.add_root("games", "Roms");
    let first = f.scan();
    assert!(first.roots.iter().all(|r| r.ok));
    assert_eq!(first.emulators.added, 2);
    assert_eq!(first.games.added, 4);
    assert_eq!(first.games.skipped, 1);
    assert_eq!(first.review, 1, "Odd is unsupported");
    assert!(first.unsupported_samples.iter().any(|s| s.contains("Odd")));

    let raw = db::emulator_profiles(&f.db.lock()).unwrap();
    let profiles = emulators::refresh_available(raw);
    let mgba = profiles.iter().find(|p| p.name == "mGBA").unwrap();
    let pokemon = f.game("Pokemon Emerald");
    let route = &pokemon.routes[0];
    assert_eq!(pokemon.store, "Emulator");
    assert_eq!(route.source_id, "rom");
    assert_eq!(route.system.as_deref(), Some("gba"));
    assert_eq!(route.emulator_id, None);
    assert_eq!(
        crate::launch::emulator_for_route(&profiles, route)
            .unwrap()
            .id,
        mgba.id
    );
    assert_eq!(route.installed, Some(true));
    assert!(route.launch_target.ends_with("Pokemon Emerald (USA).gba"));
    assert_eq!(
        route.app_id.as_deref(),
        Some(key_of(Path::new(&route.launch_target)).as_str())
    );
    assert!(route.install_path.as_deref().unwrap().ends_with("GBA"));
    assert_eq!(
        f.game("Okami").routes[0].emulator_id,
        None,
        "no PS2 emulator"
    );
    let celeste = f.game("Celeste");
    assert_eq!(
        (celeste.store.as_str(), celeste.routes[0].source_id.as_str()),
        ("Custom", "local")
    );

    {
        let conn = f.db.lock();
        db::save_game(
            &conn,
            &GamePatch {
                favorite: Some(true),
                title: Some("Pokemon Emerald Version".into()),
                cover: Some("lobby-cover://p.png".into()),
                playtime_seconds: Some(3_600),
                ..GamePatch::new(pokemon.id.clone())
            },
        )
        .unwrap();
    }
    let second = f.scan();
    assert_eq!(
        second.games,
        GameCounts {
            skipped: 1,
            roms_matched: 2,
            needs_review: 1,
            ..Default::default()
        }
    );
    assert_eq!((second.emulators.added, second.emulators.updated), (0, 0));
    assert_eq!(f.games().len(), 4);
    let kept = f.game("Pokemon Emerald Version");
    assert!(kept.favorite);
    assert_eq!(kept.cover.as_deref(), Some("lobby-cover://p.png"));
    assert_eq!(kept.playtime_seconds, Some(3_600));
    assert_eq!(kept.id, pokemon.id);
    assert_eq!(second.review, 1);
    let root = crate::roots::get(&f.db.lock(), &games_root.id)
        .unwrap()
        .unwrap();
    assert!(root.last_scan_at.is_some());
    assert_eq!(root.last_result.unwrap()["ok"], true);
}

#[test]
fn missing_files_offline_roots_and_root_removal() {
    let f = Fixture::new("local-missing");
    let kept = f.dir.file("Roms/SNES/Kept (USA).sfc");
    let plain = f.dir.file("Roms/SNES/Plain (USA).sfc");
    f.dir.file("Roms/SNES/Other (USA).sfc");
    let root = f.add_root("games", "Roms");
    f.scan();
    assert_eq!(f.games().len(), 3);
    let kept_game = f.game("Kept");
    db::save_game(
        &f.db.lock(),
        &GamePatch {
            favorite: Some(true),
            ..GamePatch::new(kept_game.id.clone())
        },
    )
    .unwrap();
    std::fs::remove_file(&kept).unwrap();
    std::fs::remove_file(&plain).unwrap();
    let summary = f.scan();
    assert_eq!(summary.games.removed_or_uninstalled, 2);
    let titles: Vec<String> = f.games().into_iter().map(|g| g.title).collect();
    assert_eq!(titles, ["Kept", "Other"]);
    let k = f.game("Kept");
    assert_eq!(k.routes[0].installed, Some(false));
    assert_eq!(k.routes[0].install_path, None);
    std::fs::write(&kept, b"x").unwrap();
    f.scan();
    assert_eq!(f.game("Kept").routes[0].installed, Some(true));
    assert_eq!(f.game("Kept").id, kept_game.id);

    let roms = f.dir.path().join("Roms");
    let moved = f.dir.path().join("Roms-offline");
    std::fs::rename(&roms, &moved).unwrap();
    let summary = f.scan();
    assert!(!summary.roots[0].ok && summary.roots[0].error.is_some());
    assert!(f
        .games()
        .iter()
        .all(|g| g.routes[0].installed == Some(true)));
    let listed = crate::roots::list(&f.db.lock()).unwrap();
    assert!(!crate::roots::with_online(listed)[0].online);
    std::fs::rename(&moved, &roms).unwrap();

    remove_root(&mut f.db.lock(), &root.id).unwrap();
    let games = f.games();
    assert_eq!(games.len(), 1);
    assert_eq!(games[0].title, "Kept");
    assert_eq!(games[0].routes[0].installed, Some(false));
    assert!(crate::roots::list(&f.db.lock()).unwrap().is_empty());
}

#[test]
fn customized_pages_count_as_user_data() {
    let f = Fixture::new("local-custom");
    let file = f.dir.file("Roms/N64/Mario 64 (USA).z64");
    f.dir.file("Roms/N64/Other.z64");
    f.add_root("games", "Roms");
    f.scan();
    let g = f.game("Mario 64");
    db::put_page_custom(
        &f.db.lock(),
        &g.id,
        &GamePageCustom {
            logo_scale: 1.5,
            ..Default::default()
        },
    )
    .unwrap();
    std::fs::remove_file(file).unwrap();
    f.scan();
    assert_eq!(f.game("Mario 64").routes[0].installed, Some(false));
}

#[test]
fn duplicates_are_reported_never_merged_and_can_be_resolved() {
    let f = Fixture::new("local-dupes");
    f.dir.file("A/GBA/Metroid Fusion (USA).gba");
    f.dir.file("A/GBA/Metroid Fusion (Europe).gba");
    f.dir.file("B/GBA/Metroid Fusion (Japan).gba");
    f.dir.file("A/GBA/Zelda (USA).gba");
    f.dir.file("A/GBA/Zelda (Europe).zip");
    f.dir.file("A/NES/Zelda (USA).nes");
    f.add_root("games", "A");
    f.add_root("games", "B");
    let summary = f.scan();
    assert_eq!(f.games().len(), 6, "nothing merged");
    assert_eq!(
        summary.review, 2,
        "Metroid x3 and GBA Zelda x2; NES Zelda differs"
    );
    let items = review::list(&f.db.lock(), false).unwrap();
    let metroid = items
        .iter()
        .find(|i| i.details["title"].as_str().unwrap().starts_with("Metroid"))
        .unwrap()
        .clone();
    let zelda = items.iter().find(|i| i.id != metroid.id).unwrap().clone();
    assert_eq!(metroid.details["games"].as_array().unwrap().len(), 3);

    assert_eq!(f.scan().review, 2);
    assert_eq!(review::list(&f.db.lock(), false).unwrap().len(), 2);

    resolve(&f.db, &zelda.id, &Resolution::KeepSeparate).unwrap();
    assert_eq!(f.scan().review, 1);
    assert!(resolve(&f.db, &zelda.id, &Resolution::Dismiss).is_err());

    let japan = metroid.details["games"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|g| g["paths"].as_array().unwrap())
        .filter_map(Value::as_str)
        .find(|p| p.contains("Japan"))
        .unwrap()
        .to_string();
    assert!(resolve(
        &f.db,
        &metroid.id,
        &Resolution::Ignore {
            path: "C:\\elsewhere.gba".into()
        }
    )
    .is_err());
    resolve(
        &f.db,
        &metroid.id,
        &Resolution::Ignore {
            path: japan.clone(),
        },
    )
    .unwrap();
    assert_eq!(f.games().len(), 5);
    f.scan();
    assert_eq!(f.games().len(), 5, "ignore list honoured by rescans");
    let ignored = db::ignores(&f.db.lock(), db::IGNORE_PATH).unwrap();
    assert_eq!(ignored.len(), 1);

    let items = review::list(&f.db.lock(), false).unwrap();
    assert_eq!(items.len(), 1);
    let ids = duplicate_ids(&items[0]);
    link_default(&f, &ids[1], &ids[0]);
    assert_eq!(f.games().len(), 4);
    let linked = db::get_game(&f.db.lock(), &ids[1]).unwrap().unwrap();
    assert_eq!(linked.routes.len(), 2);
    assert_eq!(f.scan().review, 0, "a linked game is not a duplicate");
    assert_eq!(f.games().len(), 4, "rescans keep the link");
}

fn link_default(f: &Fixture, keep: &str, other: &str) {
    crate::links::link(
        &mut f.db.lock(),
        &[keep.to_string(), other.to_string()],
        None,
    )
    .unwrap();
}

#[test]
fn ambiguous_pc_games_wait_for_a_choice() {
    let f = Fixture::new("local-ambiguous");
    f.dir.file("Games/PC/Mystery/alpha.exe");
    let beta = f.dir.file("Games/PC/Mystery/beta.exe");
    f.add_root("games", "Games");
    let summary = f.scan();
    assert_eq!(summary.games.added, 0);
    assert!(f.games().is_empty(), "never guessed");
    let items = review::list(&f.db.lock(), false).unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].kind, AMBIGUOUS_EXE);
    assert!(resolve(
        &f.db,
        &items[0].id,
        &Resolution::ChooseExe {
            executable: "C:\\other.exe".into()
        }
    )
    .is_err());
    assert!(resolve(&f.db, &items[0].id, &Resolution::KeepSeparate).is_err());
    resolve(
        &f.db,
        &items[0].id,
        &Resolution::ChooseExe {
            executable: beta.to_string_lossy().to_uppercase(),
        },
    )
    .unwrap();
    let games = f.games();
    assert_eq!(games.len(), 1);
    assert_eq!(games[0].title, "Mystery");
    assert!(games[0].routes[0].launch_target.ends_with("beta.exe"));
    let again = f.scan();
    assert_eq!(
        (again.games.added, again.games.updated, again.review),
        (0, 0, 0)
    );
    assert_eq!(f.games().len(), 1);
}

#[test]
fn unreadable_and_truncated_scans_never_remove() {
    let f = Fixture::new("local-partial");
    f.dir.file("Roms/GB/Tetris.gb");
    f.dir.file("Roms/GB/Sub/Kirby.gb");
    let root = f.add_root("games", "Roms");
    f.scan();
    assert_eq!(f.games().len(), 2);
    let sub = f.dir.path().join("Roms/GB/Sub");
    let scan = GameScan {
        roms: vec![localscan::RomGame {
            system: "gb",
            path: f.dir.path().join("Roms/GB/Tetris.gb"),
            title: "Tetris".into(),
            format: ".gb".into(),
            other_discs: vec![],
        }],
        unreadable: vec![sub.to_string_lossy().into()],
        ..Default::default()
    };
    let (counts, _) = apply_game_scan(&mut f.db.lock(), &root, &scan, true).unwrap();
    assert_eq!(counts.removed_or_uninstalled, 0);
    assert_eq!(counts.failed, 1);
    assert_eq!(f.games().len(), 2);
    assert_eq!(
        review::list(&f.db.lock(), false).unwrap()[0].kind,
        UNREADABLE
    );
    let truncated = GameScan {
        unreadable: vec![],
        truncated: true,
        ..scan
    };
    apply_game_scan(&mut f.db.lock(), &root, &truncated, true).unwrap();
    assert_eq!(f.games().len(), 2);
}

#[test]
fn single_files_and_emulator_assignment() {
    let none = HashMap::new();
    let game_for_file = |path: &Path| match game_for_file(path, &none) {
        Ok(LocalFile::Game(game)) => Ok(game),
        Ok(LocalFile::NeedsConfirmation(p)) => Err(anyhow!("needs confirmation: {p:?}")),
        Err(e) => Err(e),
    };
    let f = Fixture::new("local-single");
    let rom = f.dir.file("Stuff/Sony 2/Game.iso");
    let iso = f.dir.file("Stuff/Game.iso");
    let gba = f.dir.file("Stuff/Game.gba");
    let exe = f.dir.file("Stuff/Tool/Game.exe");
    let txt = f.dir.file("Stuff/notes.txt");
    assert_eq!(
        game_for_file(&rom).unwrap().routes[0].system.as_deref(),
        Some("ps2")
    );
    assert_eq!(
        game_for_file(&iso).unwrap().routes[0].system,
        None,
        "ambiguous .iso"
    );
    assert_eq!(
        game_for_file(&gba).unwrap().routes[0].system.as_deref(),
        Some("gba")
    );
    let pc = game_for_file(&exe).unwrap();
    assert_eq!(
        (pc.store.as_str(), pc.routes[0].source_id.as_str()),
        ("Custom", "local")
    );
    assert!(pc.routes[0]
        .install_path
        .as_deref()
        .unwrap()
        .ends_with("Tool"));
    assert!(game_for_file(&txt).is_err());
    assert!(game_for_file(Path::new("relative.gba")).is_err());
    assert!(pickable_extensions().contains(&"nsp".to_string()));

    let conn = f.db.lock();
    let game = game_for_file(&gba).unwrap();
    db::save_game(&conn, &GamePatch::from(&game)).unwrap();
    let profile = emulators::new_profile(
        &f.dir.file("e/mGBA.exe"),
        catalog::known_emulator("mgba").unwrap(),
    );
    db::save_emulator(&conn, &profile).unwrap();
    assert!(set_emulator(&conn, &game.id, 0, Some("missing")).is_err());
    assert!(set_emulator(&conn, &game.id, 3, None).is_err());
    assert!(set_emulator(&conn, "ghost", 0, None).is_err());
    set_emulator(&conn, &game.id, 0, Some(&profile.id)).unwrap();
    let stored = db::get_game(&conn, &game.id).unwrap().unwrap();
    assert_eq!(
        stored.routes[0].emulator_id.as_deref(),
        Some(profile.id.as_str())
    );
    db::remove_emulator(&conn, &profile.id).unwrap();
    assert_eq!(
        db::get_game(&conn, &game.id).unwrap().unwrap().routes[0].emulator_id,
        None
    );
    db::save_game(&conn, &GamePatch::from(&pc)).unwrap();
    assert!(
        set_emulator(&conn, &pc.id, 0, None).is_err(),
        "not a ROM route"
    );
}
#[test]
fn mass_removals_are_held_back_and_reported() {
    let f = Fixture::new("local-mass");
    let mut files = Vec::new();
    for i in 0..30 {
        files.push(f.dir.file(&format!("Roms/NES/Game {i:02}.nes")));
    }
    let root = f.add_root("games", "Roms");
    f.scan();
    assert_eq!(f.games().len(), 30);
    for file in &files[..21] {
        std::fs::remove_file(file).unwrap();
    }
    let summary = f.scan();
    assert_eq!(summary.games.removals_held, 21);
    assert_eq!(summary.games.removed_or_uninstalled, 0);
    assert!(summary.roots[0].warning.as_deref().unwrap().contains("21"));
    assert_eq!(f.games().len(), 30);
    let stored = crate::roots::get(&f.db.lock(), &root.id).unwrap().unwrap();
    let last = stored.last_result.unwrap();
    assert_eq!(last["games"]["removalsHeld"], 21);
    assert!(last["warning"].is_string());
    for file in &files[..21] {
        std::fs::write(file, b"x").unwrap();
    }
    for file in &files[..10] {
        std::fs::remove_file(file).unwrap();
    }
    let summary = f.scan();
    assert_eq!(summary.games.removals_held, 0);
    assert_eq!(summary.games.removed_or_uninstalled, 10);
    assert_eq!(f.games().len(), 20);
}

#[test]
fn a_root_that_vanishes_before_removals_are_applied_changes_nothing() {
    let f = Fixture::new("local-vanish");
    f.dir.file("Roms/GB/Tetris.gb");
    let kirby = f.dir.file("Roms/GB/Kirby.gb");
    let root = f.add_root("games", "Roms");
    f.scan();
    std::fs::remove_file(&kirby).unwrap();
    let scan = localscan::scan_games(
        Path::new(&root.path),
        &ScanInputs::default(),
        &mut |_, _| {},
    )
    .unwrap();
    let roms = f.dir.path().join("Roms");
    let moved = f.dir.path().join("Roms-gone");
    std::fs::rename(&roms, &moved).unwrap();
    let readable = root_still_readable(&roms);
    let (counts, warning) = apply_game_scan(&mut f.db.lock(), &root, &scan, readable).unwrap();
    std::fs::rename(&moved, &roms).unwrap();
    assert_eq!(counts.removed_or_uninstalled, 0);
    assert!(warning.is_some());
    assert_eq!(f.games().len(), 2);
}

#[test]
fn a_chosen_emulator_is_user_data() {
    let f = Fixture::new("local-chosen-emu");
    let file = f.dir.file("Roms/GBA/Chosen.gba");
    f.dir.file("Roms/GBA/Other.gba");
    f.add_root("games", "Roms");
    f.scan();
    let chosen = f.game("Chosen");
    {
        let conn = f.db.lock();
        let profile = emulators::new_profile(
            &f.dir.file("e/mGBA.exe"),
            catalog::known_emulator("mgba").unwrap(),
        );
        db::save_emulator(&conn, &profile).unwrap();
        set_emulator(&conn, &chosen.id, 0, Some(&profile.id)).unwrap();
    }
    std::fs::remove_file(file).unwrap();
    f.scan();
    let kept = f.game("Chosen");
    assert_eq!(kept.routes[0].installed, Some(false), "kept, not installed");
    assert!(kept.routes[0].emulator_id.is_some());
}

#[test]
fn url_shortcuts_store_validated_links_only() {
    let f = Fixture::new("local-url");
    let good = f.dir.write(
        "Stuff/Portal.url",
        b"[InternetShortcut]\r\nURL=steam://rungameid/400\r\n",
    );
    let bad = f.dir.write(
        "Stuff/Phish.url",
        b"[InternetShortcut]\nURL=https://evil.example/\n",
    );
    let local = f.dir.write(
        "Stuff/Calc.url",
        b"[InternetShortcut]\nURL=file:///C:/Windows/System32/calc.exe\n",
    );
    let none = HashMap::new();
    let Ok(LocalFile::Game(game)) = game_for_file(&good, &none) else {
        panic!("a store link is accepted")
    };
    let route = &game.routes[0];
    assert_eq!(route.launch_target, "steam://rungameid/400");
    assert_eq!(route.app_id.as_deref(), Some(key_of(&good).as_str()));
    assert_eq!(route.install_path, None);
    assert!(game_for_file(&bad, &none).is_err());
    assert!(game_for_file(&local, &none).is_err());
}

#[cfg(windows)]
#[test]
fn lnk_shortcuts_need_confirmation_of_target_and_arguments() {
    use crate::platform::create_shortcut;
    let f = Fixture::new("local-lnk");
    let tool = f.dir.file("Bin/tool.exe");
    let tool_text = tool.to_string_lossy().into_owned();
    f.dir.dir("Games/PC/Server");
    let lnk = f.dir.path().join("Games/PC/Server/Join.lnk");
    create_shortcut(&lnk, &tool_text, "+connect 10.0.0.1").unwrap();
    let plain = f.dir.path().join("Games/PC/Tool.lnk");
    create_shortcut(&plain, &tool_text, "").unwrap();
    f.add_root("games", "Games");
    let summary = f.scan();
    let games = f.games();
    assert_eq!(games.len(), 1);
    assert_eq!(
        key_of(Path::new(&games[0].routes[0].launch_target)),
        key_of(&tool)
    );
    assert_eq!(summary.review, 1);
    let items = review::list(&f.db.lock(), false).unwrap();
    let item = &items[0];
    assert_eq!(item.kind, SHORTCUT);
    assert_eq!(item.details["arguments"], "+connect 10.0.0.1");
    assert_eq!(
        key_of(Path::new(item.details["target"].as_str().unwrap())),
        key_of(&tool)
    );
    let prompt = shortcut_confirmation_prompt(item).unwrap();
    assert!(
        prompt.contains(&format!(
            "Shortcut: {}\n",
            item.details["shortcut"].as_str().unwrap()
        )),
        "{prompt}"
    );
    assert!(prompt.contains(r"Server\Join.lnk"), "{prompt}");
    assert!(
        prompt.contains(item.details["target"].as_str().unwrap()),
        "{prompt}"
    );
    assert!(prompt.contains("Arguments: +connect 10.0.0.1"), "{prompt}");
    let not_a_shortcut = review::ReviewItem {
        kind: AMBIGUOUS_EXE.into(),
        ..item.clone()
    };
    assert!(shortcut_confirmation_prompt(&not_a_shortcut).is_err());
    assert_eq!(f.scan().review, 1);
    assert_eq!(f.games().len(), 1);
    create_shortcut(&lnk, &tool_text, "+connect 10.0.0.2").unwrap();
    assert!(resolve(&f.db, &item.id, &Resolution::ConfirmShortcut).is_err());
    assert_eq!(f.games().len(), 1);
    f.scan();
    let item = review::list(&f.db.lock(), false).unwrap()[0].clone();
    assert_eq!(item.details["arguments"], "+connect 10.0.0.2");
    resolve(&f.db, &item.id, &Resolution::ConfirmShortcut).unwrap();
    let server = f.game("Server");
    assert_eq!(
        key_of(Path::new(&server.routes[0].launch_target)),
        key_of(&lnk)
    );
    let again = f.scan();
    assert_eq!(
        (again.games.added, again.games.updated, again.review),
        (0, 0, 0)
    );
    assert_eq!(f.games().len(), 2);

    let confirmed = db::shortcut_confirmations(&f.db.lock()).unwrap();
    let other = f.dir.path().join("Other.lnk");
    create_shortcut(&other, &tool_text, "-x").unwrap();
    assert!(matches!(
        game_for_file(&other, &confirmed).unwrap(),
        LocalFile::NeedsConfirmation(_)
    ));
    let Ok(LocalFile::Game(g)) = game_for_file(&plain, &confirmed) else {
        panic!("plain shortcut")
    };
    assert_eq!(key_of(Path::new(&g.routes[0].launch_target)), key_of(&tool));
    let Ok(LocalFile::Game(g)) = game_for_file(&lnk, &confirmed) else {
        panic!("confirmed shortcut")
    };
    assert_eq!(key_of(Path::new(&g.routes[0].launch_target)), key_of(&lnk));
}
#[cfg(windows)]
#[test]
fn a_hidden_system_library_scans_as_a_parent_and_as_a_system_folder_root() {
    let f = Fixture::new("local-library");
    crate::localscan::tests::sample_library(&f.dir);
    f.add_root("games", "Game Library");
    let summary = f.scan();
    assert!(summary.roots[0].ok && !summary.roots[0].truncated);
    assert_eq!(summary.roots[0].notice, None);
    assert_eq!(summary.games.added, 9, "6 ROM/folder games and 3 PC games");
    let titles: Vec<String> = f.games().into_iter().map(|g| g.title).collect();
    for title in [
        "Cairn",
        "ObraDinn",
        "Rogue Legacy",
        "Sly Cooper: Thieves in Time",
        "Sly 3 Honor Among Thieves",
    ] {
        assert!(titles.contains(&title.to_string()), "{title} in {titles:?}");
    }
    let items = review::list(&f.db.lock(), false).unwrap();
    assert!(items.iter().any(|i| i.kind == DUPLICATE));
    let cairn = f.game("Cairn");
    db::save_game(
        &f.db.lock(),
        &GamePatch {
            title: Some("Cairn (my copy)".into()),
            ..GamePatch::new(cairn.id.clone())
        },
    )
    .unwrap();
    let again = f.scan();
    assert_eq!((again.games.added, again.games.updated), (0, 0));
    assert_eq!(f.game("Cairn (my copy)").id, cairn.id);

    let g = Fixture::new("local-library-system");
    crate::localscan::tests::sample_library(&g.dir);
    g.add_root("games", "Game Library/Sony Playstation");
    g.add_root("games", "Game Library/PC Game");
    let summary = g.scan();
    assert_eq!(summary.games.added, 5, "2 PlayStation games and 3 PC games");
    assert!(g.games().iter().any(|game| game.title == "ObraDinn"));
}

#[test]
fn truncation_is_a_notice_not_an_error() {
    let quick = truncation_notice(r"C:\Retro\Emulators", "emulators", 200_000, false);
    assert!(quick.contains("more than 200,000"), "{quick}");
    assert!(quick.contains("quick scan stopped early"));
    assert!(quick.contains("Emulators found so far were kept"));
    assert!(quick.contains("full scan can take several minutes"));
    assert!(!quick.contains("cut short"));
    let full = truncation_notice(r"D:\Roms", "games", 3_000_000, true);
    assert!(full.contains("more than 3,000,000") && full.contains("even the full scan"));
    assert!(full.contains("Games found so far were kept"));
    assert_eq!(group_thousands(999), "999");
    assert_eq!(group_thousands(1_000), "1,000");
}
#[cfg(windows)]
#[test]
fn short_form_paths_match_their_long_form() {
    use crate::platform::short_path;
    let f = Fixture::new("local-short-form");
    f.dir.file("Long Games Folder/PC/Mystery Game/alpha.exe");
    let beta = f.dir.file("Long Games Folder/PC/Mystery Game/beta.exe");
    let tetris = f.dir.file("Long Games Folder/GB/Tetris.gb");
    f.dir
        .file("Long Games Folder/GB/Unreadable Subfolder/Kirby.gb");
    let root = f.add_root("games", "Long Games Folder");
    f.scan();
    assert_eq!(f.games().len(), 2);
    let short_beta = short_path(&beta);
    assert_eq!(key_of(&short_beta), key_of(&beta));
    let item = review::list(&f.db.lock(), false)
        .unwrap()
        .into_iter()
        .find(|i| i.kind == AMBIGUOUS_EXE)
        .unwrap();
    resolve(
        &f.db,
        &item.id,
        &Resolution::ChooseExe {
            executable: short_beta.to_string_lossy().into(),
        },
    )
    .unwrap();
    assert!(f.game("Mystery Game").routes[0]
        .launch_target
        .ends_with("beta.exe"));
    let mystery = f.dir.path().join("Long Games Folder/PC/Mystery Game");
    let sub = f
        .dir
        .path()
        .join("Long Games Folder/GB/Unreadable Subfolder");
    let scan = GameScan {
        roms: vec![localscan::RomGame {
            system: "gb",
            path: tetris,
            title: "Tetris".into(),
            format: ".gb".into(),
            other_discs: vec![],
        }],
        pcs: vec![localscan::PcGame {
            folder: Some(mystery.clone()),
            source: mystery.clone(),
            target: beta.to_string_lossy().into(),
            file: beta.clone(),
            title: "Mystery Game".into(),
        }],
        unreadable: vec![short_path(&sub).to_string_lossy().into()],
        ..Default::default()
    };
    let (counts, _) = apply_game_scan(&mut f.db.lock(), &root, &scan, true).unwrap();
    assert_eq!(counts.removed_or_uninstalled, 0);
    assert_eq!(f.game("Kirby").routes[0].installed, Some(true));
    assert_eq!(
        path_key(&short_path(&sub).to_string_lossy()),
        path_key(&sub.to_string_lossy())
    );
}
fn scan_only(f: &Fixture, root: &LibraryRoot) -> ScanSummary {
    let fresh = crate::roots::get(&f.db.lock(), &root.id).unwrap().unwrap();
    scan_roots(&f.db, &[fresh], false, &mut |_| {}).unwrap()
}

fn installed_titles(f: &Fixture) -> Vec<String> {
    let mut titles: Vec<String> = f
        .games()
        .into_iter()
        .filter(|g| g.routes.iter().any(|r| r.installed == Some(true)))
        .map(|g| g.title)
        .collect();
    titles.sort();
    titles
}

#[test]
fn a_games_root_may_contain_the_emulator_root_and_each_scan_skips_the_other() {
    let f = Fixture::new("local-nested");
    f.dir.file("Game Library/Nintendo 64/Mario 64.z64");
    f.dir.file("Game Library/Sega Genesis/Sonic.md");
    f.dir
        .file("Game Library/Launcher/Emulators/Dolphin/Dolphin.exe");
    f.dir
        .file("Game Library/Launcher/Emulators/Dolphin/Sys/Wii/banner.iso");
    f.dir
        .file("Game Library/Launcher/Emulators/Nintendo 64/Hidden.z64");
    f.dir.file("Game Library/Launcher/Launcher.DesktopApp.exe");
    f.dir.file("Game Library/Comic Books/00390/Volume 01.cbz");
    let emus = f.add_root("emulators", "Game Library/Launcher/Emulators");
    let games = f.add_root("games", "Game Library");

    let first = f.scan();
    assert!(first
        .roots
        .iter()
        .all(|r| r.ok && !r.truncated && r.unreadable == 0));
    assert_eq!(first.emulators.added, 1);
    assert_eq!(first.games.added, 2);
    assert_eq!(installed_titles(&f), ["Mario 64", "Sonic"]);
    let items = review::list(&f.db.lock(), false).unwrap();
    assert!(
        items
            .iter()
            .all(|i| !i.details.to_string().contains("Launcher")),
        "no review item for the folder holding the emulator root: {items:?}"
    );
    for game in f.games() {
        let states = game.routes[0].install_states.clone().unwrap();
        assert_eq!(
            states.keys().collect::<Vec<_>>(),
            [&db::root_state_key(&games.id)]
        );
    }
    let profiles = db::emulator_profiles(&f.db.lock()).unwrap();
    assert_eq!(profiles.len(), 1);
    assert_eq!(profiles[0].name, "Dolphin");

    let only_emus = scan_only(&f, &emus);
    assert_eq!(only_emus.emulators.added, 0);
    assert_eq!(installed_titles(&f), ["Mario 64", "Sonic"]);
    let only_games = scan_only(&f, &games);
    assert_eq!(
        (
            only_games.games.added,
            only_games.games.removed_or_uninstalled
        ),
        (0, 0)
    );
    assert_eq!(db::emulator_profiles(&f.db.lock()).unwrap().len(), 1);

    crate::roots::set_enabled(&f.db.lock(), &emus.id, false).unwrap();
    f.scan();
    assert_eq!(installed_titles(&f), ["Mario 64", "Sonic"]);

    remove_root(&mut f.db.lock(), &emus.id).unwrap();
    assert_eq!(installed_titles(&f), ["Mario 64", "Sonic"]);
    assert_eq!(db::emulator_profiles(&f.db.lock()).unwrap().len(), 1);
}

#[test]
fn an_emulator_root_may_contain_a_games_root_and_never_searches_it() {
    let f = Fixture::new("local-nested-reverse");
    f.dir.file("Box/Dolphin/Dolphin.exe");
    f.dir.file("Box/Games/Nintendo 64/Mario 64.z64");
    f.dir.file("Box/Games/Nintendo 64/rpcs3.exe");
    f.dir.file("Box/Games/PC/Some Game/Game.exe");
    let games = f.add_root("games", "Box/Games");
    let emus = f.add_root("emulators", "Box");
    let summary = f.scan();
    assert!(summary
        .roots
        .iter()
        .all(|r| r.ok && !r.truncated && r.unreadable == 0));
    let profiles = db::emulator_profiles(&f.db.lock()).unwrap();
    let ids: Vec<&str> = profiles
        .iter()
        .filter_map(|p| p.detected_as.as_deref())
        .collect();
    assert_eq!(
        ids,
        ["dolphin"],
        "rpcs3.exe inside the games root is not an emulator"
    );
    assert_eq!(installed_titles(&f), ["Mario 64", "Some Game"]);
    scan_only(&f, &emus);
    scan_only(&f, &games);
    assert_eq!(installed_titles(&f), ["Mario 64", "Some Game"]);
    remove_root(&mut f.db.lock(), &emus.id).unwrap();
    assert_eq!(installed_titles(&f), ["Mario 64", "Some Game"]);
    remove_root(&mut f.db.lock(), &games.id).unwrap();
    assert!(installed_titles(&f).is_empty());
    assert_eq!(db::emulator_profiles(&f.db.lock()).unwrap().len(), 1);
}

fn save_launcher(f: &Fixture, exe: Option<&Path>, kinds: &[&str]) -> CustomLauncher {
    let l = launchers::validate(CustomLauncher {
        id: if exe.is_some() { "prog" } else { "app" }.into(),
        name: if exe.is_some() { "Playnite" } else { "Arcade" }.into(),
        icon_kind: "builtin".into(),
        icon_value: "rocket".into(),
        color: "#4f8cff".into(),
        executable: exe
            .map(|e| e.to_string_lossy().into_owned())
            .unwrap_or_default(),
        args_template: if exe.is_some() {
            "--start {target}"
        } else {
            ""
        }
        .into(),
        target_kind: kinds[0].into(),
        target_kinds: kinds.iter().map(|k| k.to_string()).collect(),
        working_dir: None,
        start_mode: Default::default(),
        sort_order: 0,
        created_at: 1,
        available: false,
    })
    .unwrap();
    launchers::save(&f.db.lock(), &l).unwrap();
    l
}

fn launcher_root(f: &Fixture, l: &CustomLauncher, rel: &str) -> LibraryRoot {
    let path = f.dir.dir(rel);
    crate::roots::add_for_launcher(
        &f.db.lock(),
        &l.id,
        &path.to_string_lossy(),
        &RootGuard::default(),
    )
    .unwrap()
}

fn app_folder(f: &Fixture) {
    for rel in [
        "App/App.exe",
        "App/Celeste/Celeste.exe",
        "App/Hades/x64/Hades.exe",
        "App/Witcher/bin/x64/witcher3.exe",
        "App/Games/Ori/ori.exe",
        "App/Games/Hollow Knight/hollow_knight.exe",
        "App/Tools/red.exe",
        "App/Tools/blue.exe",
        "App/Emulators/Dolphin/Dolphin.exe",
        "App/Emulators/DuckStation/duckstation-qt.exe",
        "App/Emulators/mGBA/mGBA.exe",
        "App/Roms/GBA/Pokemon Emerald (USA).gba",
        "App/Roms/Metroid Fusion.gba",
        "App/Roms/Crash Bandicoot.chd",
        "App/Roms/Wind Waker.rvz",
        "App/Roms/readme.md",
        "App/Empty/data.bin",
    ] {
        f.dir.file(rel);
    }
    f.dir.write(
        "App/Portal.url",
        b"[InternetShortcut]\r\nURL=steam://rungameid/400\r\n",
    );
    let red = f.dir.path().join("App/Tools/red.exe");
    crate::platform::create_shortcut(
        &f.dir.path().join("App/Server.lnk"),
        &red.to_string_lossy(),
        "+connect 10.0.0.1",
    )
    .unwrap();
}

fn open_items(f: &Fixture) -> Vec<review::ReviewItem> {
    review::list(&f.db.lock(), false).unwrap()
}

fn item(f: &Fixture, kind: &str) -> review::ReviewItem {
    open_items(f).into_iter().find(|i| i.kind == kind).unwrap()
}

fn titles(f: &Fixture) -> Vec<String> {
    let mut t: Vec<String> = f.games().into_iter().map(|g| g.title).collect();
    t.sort();
    t
}

#[test]
fn a_label_only_app_folder_is_classified_and_labelled() {
    let f = Fixture::new("launcher-label");
    app_folder(&f);
    let l = save_launcher(&f, None, &["file"]);
    let root = launcher_root(&f, &l, "App");
    let summary = f.scan();
    assert!(summary.roots[0].ok, "{:?}", summary.roots[0]);
    assert_eq!(summary.emulators.added, 3, "Dolphin, DuckStation, mGBA");
    assert_eq!(
        titles(&f),
        [
            "Celeste",
            "Crash Bandicoot",
            "Hades",
            "Hollow Knight",
            "Metroid Fusion",
            "Ori",
            "Pokemon Emerald",
            "Portal",
            "Witcher"
        ],
        "emulator folders, the app's own .exe and containers are never games"
    );
    let g = summary.games;
    assert_eq!((g.added, g.routes_added, g.updated), (9, 0, 0));
    assert_eq!(g.roms_matched, 3);
    assert_eq!(g.needs_review, 4, "{:#?}", open_items(&f));
    let kinds: HashSet<String> = open_items(&f).into_iter().map(|i| i.kind).collect();
    for kind in [AMBIGUOUS_EXE, UNCERTAIN_ROM, SHORTCUT, UNSUPPORTED] {
        assert!(kinds.contains(kind), "{kind}");
    }
    assert!(summary
        .unsupported_samples
        .iter()
        .any(|s| s.contains("App.exe") && s.contains("own folder")));
    for game in f.games() {
        let route = &game.routes[0];
        assert_eq!(route.launcher_id.as_deref(), Some("app"), "{}", game.title);
        assert!(route.source_id == LOCAL_SOURCE || route.source_id == ROM_SOURCE);
        assert_eq!(
            route
                .install_states
                .as_ref()
                .unwrap()
                .get(&db::root_state_key(&root.id)),
            Some(&true)
        );
        assert_eq!(route.emulator_id, None, "scans never choose an emulator");
    }
    assert_eq!(
        f.game("Crash Bandicoot").routes[0].system.as_deref(),
        Some("ps1")
    );
    assert!(f.game("Hades").routes[0]
        .launch_target
        .ends_with(r"x64\Hades.exe"));
    assert!(f.game("Witcher").routes[0]
        .launch_target
        .ends_with(r"bin\x64\witcher3.exe"));
    assert_eq!(
        f.game("Portal").routes[0].launch_target,
        "steam://rungameid/400"
    );
    let profiles = db::emulator_profiles(&f.db.lock()).unwrap();
    for p in &profiles {
        let known = catalog::known_emulator(p.detected_as.as_deref().unwrap()).unwrap();
        assert_eq!(p.args, known.default_args);
        crate::launch::check_template(&p.args, &p.executable).unwrap();
    }

    let uncertain = item(&f, UNCERTAIN_ROM);
    assert_eq!(uncertain.details["emulators"].as_array().unwrap().len(), 1);
    let dolphin = profiles.iter().find(|p| p.name == "Dolphin").unwrap();
    let other = profiles.iter().find(|p| p.name == "mGBA").unwrap();
    assert!(resolve(
        &f.db,
        &uncertain.id,
        &Resolution::ChooseEmulator {
            emulator_id: other.id.clone()
        }
    )
    .is_err());
    resolve(
        &f.db,
        &uncertain.id,
        &Resolution::ChooseEmulator {
            emulator_id: dolphin.id.clone(),
        },
    )
    .unwrap();
    let waker = f.game("Wind Waker").routes[0].clone();
    assert_eq!(waker.emulator_id.as_deref(), Some(dolphin.id.as_str()));
    assert_eq!(waker.system.as_deref(), Some("gc"));
    assert_eq!(waker.launcher_id.as_deref(), Some("app"));
    let tools = item(&f, AMBIGUOUS_EXE);
    assert!(resolve(
        &f.db,
        &tools.id,
        &Resolution::ChooseExe {
            executable: r"C:\Windows\System32\cmd.exe".into()
        }
    )
    .is_err());
    let red = tools.details["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .find(|c| c.ends_with("red.exe"))
        .unwrap()
        .to_string();
    resolve(&f.db, &tools.id, &Resolution::ChooseExe { executable: red }).unwrap();
    let tools_game = f.game("Tools").routes[0].clone();
    assert_eq!(
        (
            tools_game.source_id.as_str(),
            tools_game.launcher_id.as_deref()
        ),
        (LOCAL_SOURCE, Some("app"))
    );

    let again = f.scan();
    let g = again.games;
    assert_eq!(
        (g.added, g.routes_added, g.updated, g.removed_or_uninstalled),
        (0, 0, 0, 0)
    );
    assert_eq!((again.emulators.added, again.emulators.updated), (0, 0));
    assert_eq!(db::emulator_profiles(&f.db.lock()).unwrap().len(), 3);
    assert_eq!(f.games().len(), 11);
    assert_eq!(
        f.game("Wind Waker").routes.len(),
        1,
        "the chosen emulator is kept"
    );
    assert_eq!(
        f.game("Wind Waker").routes[0].emulator_id.as_deref(),
        Some(dolphin.id.as_str())
    );
    assert_eq!(
        again.games.needs_review, 2,
        "Server.lnk and Empty are still open"
    );
}

#[test]
fn a_launcher_with_a_program_gets_launcher_routes_for_every_find() {
    let f = Fixture::new("launcher-program");
    app_folder(&f);
    let exe = f.dir.path().join("App/App.exe");
    let l = save_launcher(&f, Some(&exe), &["file"]);
    let root = launcher_root(&f, &l, "App");
    let summary = f.scan();
    assert_eq!(summary.emulators.added, 3);
    let g = summary.games;
    assert_eq!(g.added, 10, "{:?}", titles(&f));
    assert_eq!(
        g.needs_review, 3,
        "Tools (pick the file), Server.lnk (confirm) and Empty"
    );
    assert!(!titles(&f).contains(&"Server".to_string()));
    for game in f.games() {
        let route = &game.routes[0];
        assert_eq!(route.source_id, "launcher:prog", "{}", game.title);
        assert_eq!(route.launcher_id, None);
        assert!(
            Path::new(&route.launch_target).is_file(),
            "{}",
            route.launch_target
        );
        assert!(route
            .install_states
            .as_ref()
            .unwrap()
            .contains_key(&db::root_state_key(&root.id)));
        let launch = launchers::prepare_launch(&l, route).unwrap();
        assert_eq!(launch.argv, ["--start", route.launch_target.as_str()]);
        assert_eq!(launch.program, exe);
    }
    let portal = f.game("Portal").routes[0].clone();
    assert!(portal.launch_target.ends_with("Portal.url"));
    crate::launch::check_launcher_shortcut(&portal.launch_target, &HashMap::new()).unwrap();
    let pending = item(&f, SHORTCUT);
    let lnk = pending.details["shortcut"].as_str().unwrap().to_string();
    assert!(crate::launch::check_launcher_shortcut(&lnk, &HashMap::new()).is_err());
    resolve(&f.db, &pending.id, &Resolution::ConfirmShortcut).unwrap();
    let server = f.game("Server").routes[0].clone();
    assert_eq!(
        (server.source_id.as_str(), server.launch_target.as_str()),
        ("launcher:prog", lnk.as_str())
    );
    assert!(server
        .install_states
        .as_ref()
        .unwrap()
        .contains_key(&db::root_state_key(&root.id)));
    let confirmed = db::shortcut_confirmations(&f.db.lock()).unwrap();
    crate::launch::check_launcher_shortcut(&lnk, &confirmed).unwrap();
    let red = f.dir.path().join("App/Tools/red.exe");
    crate::platform::create_shortcut(Path::new(&lnk), &red.to_string_lossy(), "+exec evil.cfg")
        .unwrap();
    let err = crate::launch::check_launcher_shortcut(&lnk, &confirmed).unwrap_err();
    assert!(err.to_string().contains("confirm"), "{err}");
    crate::platform::create_shortcut(Path::new(&lnk), &red.to_string_lossy(), "+connect 10.0.0.1")
        .unwrap();
    assert_eq!(
        f.scan().games.added,
        0,
        "the confirmed shortcut is kept on rescan"
    );
    assert_eq!(f.game("Server").routes.len(), 1);
    assert!(
        !titles(&f).contains(&"App".to_string()),
        "the launcher's own program"
    );
    let tools = item(&f, AMBIGUOUS_EXE);
    let blue = tools.details["candidates"][0].as_str().unwrap().to_string();
    resolve(
        &f.db,
        &tools.id,
        &Resolution::ChooseExe {
            executable: blue.clone(),
        },
    )
    .unwrap();
    let route = f.game("Tools").routes[0].clone();
    assert_eq!(
        (route.source_id.as_str(), route.launch_target.as_str()),
        ("launcher:prog", blue.as_str())
    );
    assert_eq!(f.scan().games.added, 0, "idempotent");

    let f = Fixture::new("launcher-folders");
    app_folder(&f);
    let l = save_launcher(&f, Some(&exe), &["folder"]);
    launcher_root(&f, &l, "App");
    let summary = f.scan();
    assert!(f.game("Tools").routes[0].launch_target.ends_with("Tools"));
    assert!(f.game("Celeste").routes[0]
        .launch_target
        .ends_with("Celeste"));
    assert!(f
        .games()
        .iter()
        .all(|g| Path::new(&g.routes[0].launch_target).is_dir()));
    assert!(summary.games.skipped > 0);
    assert!(open_items(&f).iter().all(|i| i.kind != AMBIGUOUS_EXE));
}

#[test]
fn a_hand_picked_shortcut_with_arguments_needs_confirmation() {
    use crate::platform::create_shortcut;
    let f = Fixture::new("launcher-hand-lnk");
    let exe = f.dir.file("Launcher/Launcher.exe");
    let tool = f.dir.file("Games/Tool/tool.exe");
    let with_args = f.dir.path().join("Games/Server.lnk");
    create_shortcut(&with_args, &tool.to_string_lossy(), "+connect 1.2.3.4").unwrap();
    let plain = f.dir.path().join("Games/Plain.lnk");
    create_shortcut(&plain, &tool.to_string_lossy(), "").unwrap();
    let rom = f.dir.file("Games/x.gba");
    let none = HashMap::new();
    assert!(launcher_shortcut_pending(&rom, &none).unwrap().is_none());
    assert!(launcher_shortcut_pending(&plain, &none).unwrap().is_none());
    let bad_url = f.dir.write(
        "Games/Site.url",
        b"[InternetShortcut]\r\nURL=https://example.com/\r\n",
    );
    assert!(launcher_shortcut_pending(&bad_url, &none).is_err());
    let pending = launcher_shortcut_pending(&with_args, &none)
        .unwrap()
        .unwrap();
    assert_eq!(pending.arguments, "+connect 1.2.3.4");
    let l = save_launcher(&f, Some(&exe), &["file"]);
    request_shortcut_confirmation_for(&f.db.lock(), &pending, Some(&l.id)).unwrap();
    assert!(
        f.games().is_empty(),
        "nothing is added before the confirmation"
    );
    let item = item(&f, SHORTCUT);
    resolve(&f.db, &item.id, &Resolution::ConfirmShortcut).unwrap();
    let route = f.game("Server").routes[0].clone();
    assert_eq!(route.source_id, "launcher:prog");
    assert_eq!(route.launch_target, with_args.to_string_lossy());
    assert_eq!(
        route.install_states, None,
        "picked by hand: no folder owns it"
    );
    let confirmed = db::shortcut_confirmations(&f.db.lock()).unwrap();
    assert!(launcher_shortcut_pending(&with_args, &confirmed)
        .unwrap()
        .is_none());
}

#[test]
fn existing_games_get_another_route_and_keep_their_data() {
    let f = Fixture::new("launcher-existing");
    app_folder(&f);
    let steam = Game {
        id: "steam:504230".into(),
        title: "Celeste".into(),
        store: "Steam".into(),
        routes: vec![GameRoute {
            source_id: "steam".into(),
            store: "Steam".into(),
            app_id: Some("504230".into()),
            launch_target: "steam://rungameid/504230".into(),
            installed: Some(true),
            ..Default::default()
        }],
        ..Default::default()
    };
    let hades_exe = f.dir.path().join("App/Hades/x64/Hades.exe");
    let LocalFile::Game(hades) = game_for_file(&hades_exe, &HashMap::new()).unwrap() else {
        panic!("an .exe is a game");
    };
    let other_ori = f.dir.file("Elsewhere/Ori.exe");
    let LocalFile::Game(ori) = game_for_file(&other_ori, &HashMap::new()).unwrap() else {
        panic!("an .exe is a game");
    };
    {
        let mut conn = f.db.lock();
        db::upsert_imported_games(&mut conn, &[steam.clone(), hades.clone(), ori.clone()]).unwrap();
        db::save_game(
            &conn,
            &GamePatch {
                favorite: Some(true),
                ..GamePatch::new(ori.id.clone())
            },
        )
        .unwrap();
        db::save_game(
            &conn,
            &GamePatch {
                title: Some("Celeste (my copy)".into()),
                favorite: Some(true),
                hidden: Some(true),
                cover: Some("lobby-cover://c.png".into()),
                playtime_seconds: Some(7_200),
                ..GamePatch::new("steam:504230")
            },
        )
        .unwrap();
        crate::notes::set_notes(&conn, "steam:504230", "my notes").unwrap();
    }
    let before = db::get_game(&f.db.lock(), "steam:504230").unwrap().unwrap();
    let l = save_launcher(&f, None, &["file"]);
    let root = launcher_root(&f, &l, "App");
    let summary = f.scan();
    assert_eq!(summary.games.routes_added, 1);
    assert_eq!(summary.games.added, 8);
    let hades_now = f.game("Hades");
    assert_eq!(hades_now.id, hades.id);
    assert_eq!(hades_now.routes.len(), 2);
    assert_eq!(hades_now.routes[0], hades.routes[0]);
    assert_eq!(hades_now.routes[1].launcher_id.as_deref(), Some("app"));
    let oris: Vec<Game> = f
        .games()
        .into_iter()
        .filter(|g| g.title == ori.title)
        .collect();
    assert_eq!(oris.len(), 2, "never merged by title");
    let ori_mine = oris.iter().find(|g| g.id == ori.id).unwrap();
    assert_eq!(ori_mine.routes, ori.routes);
    assert!(ori_mine.favorite, "user data kept");
    let ori_found = oris.iter().find(|g| g.id != ori.id).unwrap().clone();
    assert!(ori_found.routes[0]
        .launch_target
        .ends_with(r"Games\Ori\ori.exe"));
    let ori_duplicate = open_items(&f)
        .into_iter()
        .find(|i| i.kind == DUPLICATE && duplicate_ids(i).contains(&ori.id))
        .expect("the same title as a game played from a file is offered as a duplicate");
    link_default(
        &f,
        &ori.id,
        &duplicate_ids(&ori_duplicate)
            .into_iter()
            .find(|i| *i != ori.id)
            .unwrap(),
    );
    refresh_duplicates(&f.db.lock()).unwrap();
    let ori_now = db::get_game(&f.db.lock(), &ori.id).unwrap().unwrap();
    assert_eq!(ori_now.routes.len(), 2);
    assert_eq!(ori_now.routes[0], ori.routes[0]);
    assert_eq!(ori_now.routes[1], ori_found.routes[0]);
    assert!(ori_now.favorite, "user data kept");
    let celeste = db::get_game(&f.db.lock(), "steam:504230").unwrap().unwrap();
    assert_eq!(celeste, before);
    assert_eq!(
        crate::notes::load(&f.db.lock(), "steam:504230")
            .unwrap()
            .notes,
        "my notes"
    );
    let found = f.game("Celeste");
    assert_eq!(found.routes[0].launcher_id.as_deref(), Some("app"));
    let duplicate = open_items(&f)
        .into_iter()
        .find(|i| i.kind == DUPLICATE && duplicate_ids(i).contains(&"steam:504230".to_string()))
        .expect("the same title as a store game is offered as a duplicate");
    let ids: HashSet<String> = duplicate_ids(&duplicate).into_iter().collect();
    assert_eq!(ids, ["steam:504230".to_string(), found.id.clone()].into());
    link_default(&f, "steam:504230", &found.id);
    let celeste = db::get_game(&f.db.lock(), "steam:504230").unwrap().unwrap();
    assert_eq!(celeste.routes.len(), 2);
    assert_eq!(celeste.routes[0], before.routes[0]);
    assert_eq!(
        (
            celeste.title.as_str(),
            celeste.cover.as_deref(),
            celeste.favorite
        ),
        ("Celeste (my copy)", Some("lobby-cover://c.png"), true)
    );
    refresh_duplicates(&f.db.lock()).unwrap();
    assert!(open_items(&f).iter().all(|i| i.kind != DUPLICATE));

    let again = f.scan().games;
    assert_eq!((again.added, again.routes_added, again.updated), (0, 0, 0));
    std::fs::remove_file(f.dir.path().join("App/Games/Ori/ori.exe")).unwrap();
    let summary = f.scan();
    assert_eq!(summary.games.removed_or_uninstalled, 1);
    let ori_now = f.game(&ori.title);
    assert_eq!(ori_now.routes[1].installed, Some(false));
    assert_eq!(
        ori_now.routes[0], ori.routes[0],
        "the hand-added route is untouched"
    );

    let keep = Fixture::new("launcher-remove-keep");
    app_folder(&keep);
    let l = save_launcher(&keep, None, &["file"]);
    let r = launcher_root(&keep, &l, "App");
    keep.scan();
    let count = keep.games().len();
    remove_launcher_root(&mut keep.db.lock(), &r.id, launchers::RemoveMode::KeepGames).unwrap();
    assert_eq!(keep.games().len(), count);
    assert!(keep.games().iter().all(|g| g.routes[0]
        .install_states
        .as_ref()
        .is_none_or(|s| !s.contains_key(&db::root_state_key(&r.id)))
        && g.routes[0].launcher_id.as_deref() == Some("app")));
    assert!(crate::roots::list(&keep.db.lock()).unwrap().is_empty());
    assert!(open_items(&keep).is_empty());

    remove_launcher_root(
        &mut f.db.lock(),
        &root.id,
        launchers::RemoveMode::RemoveGames,
    )
    .unwrap();
    let celeste = db::get_game(&f.db.lock(), "steam:504230").unwrap().unwrap();
    assert_eq!(celeste.routes, before.routes[..1]);
    let hades_now = f.game("Hades");
    assert_eq!(hades_now.routes, hades.routes, "the hand-added route stays");
    assert_eq!(f.game(&ori.title).routes, ori.routes);
    let mut expected = vec![
        "Celeste (my copy)".to_string(),
        "Hades".into(),
        ori.title.clone(),
    ];
    expected.sort();
    assert_eq!(titles(&f), expected);
}

#[test]
fn deleting_a_label_only_launcher_handles_its_folders_and_labels() {
    for mode in [
        launchers::RemoveMode::KeepGames,
        launchers::RemoveMode::RemoveGames,
    ] {
        let f = Fixture::new("launcher-delete");
        app_folder(&f);
        let l = save_launcher(&f, None, &["file"]);
        let root = launcher_root(&f, &l, "App");
        f.scan();
        let count = f.games().len();
        assert_eq!(
            launchers::games_of(&f.db.lock(), "app").unwrap().len(),
            count
        );
        launchers::remove(&f.db.lock(), "app", mode)
            .unwrap()
            .unwrap();
        assert!(crate::roots::list(&f.db.lock()).unwrap().is_empty());
        assert!(open_items(&f)
            .iter()
            .all(|i| i.root_id.as_deref() != Some(root.id.as_str())));
        match mode {
            launchers::RemoveMode::KeepGames => {
                assert_eq!(f.games().len(), count);
                for game in f.games() {
                    let route = &game.routes[0];
                    assert_eq!(route.launcher_id, None);
                    assert!(route.install_states.as_ref().unwrap().is_empty());
                    assert_eq!(route.installed, Some(true));
                }
            }
            launchers::RemoveMode::RemoveGames => assert!(f.games().is_empty()),
        }
    }
}

#[test]
fn emulators_in_downloads_are_not_discovered_from_an_app_folder() {
    let f = Fixture::new("launcher-guard");
    app_folder(&f);
    let l = save_launcher(&f, None, &["file"]);
    launcher_root(&f, &l, "App");
    let guard = RootGuard {
        emulator_trees: vec![normalize_path(&f.dir.path().to_string_lossy()).unwrap()],
        ..Default::default()
    };
    let roots = crate::roots::list(&f.db.lock()).unwrap();
    let summary = scan_roots_with(&f.db, &roots, false, &guard, &mut |_| {}).unwrap();
    assert_eq!(summary.emulators.added, 0);
    assert!(summary.roots[0]
        .warning
        .as_deref()
        .unwrap()
        .contains("Downloads"));
    assert!(!titles(&f)
        .iter()
        .any(|t| t == "Dolphin" || t == "Emulators"));
}

#[test]
fn the_scan_never_starts_a_process() {
    for (name, source) in [
        ("local.rs", include_str!("local.rs")),
        ("localscan.rs", include_str!("localscan.rs")),
        ("emulators.rs", include_str!("emulators.rs")),
        ("roots.rs", include_str!("roots.rs")),
        ("review.rs", include_str!("review.rs")),
    ] {
        let code = &source[..source.find("mod tests {").unwrap_or(source.len())];
        for forbidden in [
            "Command::new",
            "spawn_detached",
            "shell_open",
            "ShellExecute",
            "CreateProcess",
            "launch_game",
            "open_path",
            "opener",
        ] {
            assert!(!code.contains(forbidden), "{name} uses {forbidden}");
        }
    }
}

#[test]
fn ignore_and_dismiss_are_refused_on_health_items() {
    let f = Fixture::new("local-health-kinds");
    let exe = f.dir.file("Games/Hades/hades.exe");
    let details = serde_json::json!({ "path": exe.to_string_lossy() });
    for kind in crate::health::KINDS {
        review::upsert(&f.db.lock(), kind, &format!("test:{kind}"), None, &details).unwrap();
    }
    let items = review::list(&f.db.lock(), false).unwrap();
    assert_eq!(items.len(), crate::health::KINDS.len());
    let path = exe.to_string_lossy().into_owned();
    for item in &items {
        assert!(resolve(&f.db, &item.id, &Resolution::Dismiss).is_err());
        assert!(resolve(&f.db, &item.id, &Resolution::Ignore { path: path.clone() }).is_err());
    }
    assert_eq!(
        review::list(&f.db.lock(), false).unwrap().len(),
        items.len()
    );
    assert!(db::ignores(&f.db.lock(), db::IGNORE_PATH)
        .unwrap()
        .is_empty());
}
