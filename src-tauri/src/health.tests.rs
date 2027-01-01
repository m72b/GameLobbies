use super::*;
use crate::localscan::tests::TempDir;
use crate::roots::RootGuard;

fn rom(path: &Path, system: &str) -> GameRoute {
    GameRoute {
        source_id: ROM_SOURCE.into(),
        store: "Emulator".into(),
        app_id: Some(key_of(path)),
        launch_target: path.to_string_lossy().into_owned(),
        install_path: path.parent().map(|p| p.to_string_lossy().into_owned()),
        installed: Some(true),
        system: Some(system.into()),
        ..Default::default()
    }
}

fn pc(path: &Path) -> GameRoute {
    GameRoute {
        source_id: LOCAL_SOURCE.into(),
        store: "Custom".into(),
        app_id: Some(key_of(path.parent().unwrap())),
        launch_target: path.to_string_lossy().into_owned(),
        install_path: path.parent().map(|p| p.to_string_lossy().into_owned()),
        installed: Some(true),
        system: Some("pc".into()),
        ..Default::default()
    }
}

fn game(id: &str, title: &str, routes: Vec<GameRoute>) -> Game {
    Game {
        id: id.into(),
        title: title.into(),
        store: "Custom".into(),
        routes,
        ..Default::default()
    }
}

fn store_route(store: &str, app: &str) -> GameRoute {
    GameRoute {
        source_id: store.to_lowercase(),
        store: store.into(),
        app_id: Some(app.into()),
        launch_target: format!("{}://run/{app}", store.to_lowercase()),
        installed: Some(true),
        ..Default::default()
    }
}

fn save(db: &Db, games: &[Game]) {
    db::upsert_imported_games(&mut db.lock(), games).unwrap();
}

fn open_items(db: &Db, kind: &str) -> Vec<ReviewItem> {
    review::list(&db.lock(), false)
        .unwrap()
        .into_iter()
        .filter(|i| i.kind == kind)
        .collect()
}

fn add_root(db: &Db, dir: &Path) -> LibraryRoot {
    roots::add(
        &db.lock(),
        "games",
        &dir.to_string_lossy(),
        &RootGuard::default(),
    )
    .unwrap()
}

#[test]
fn a_deleted_executable_is_reported_and_store_and_present_files_are_not() {
    let dir = TempDir::new("health-missing");
    let here = dir.file("Here\\here.exe");
    let gone = dir.path().join("Gone").join("gone.exe");
    let db = Db::memory().unwrap();
    let mut store = store_route("Steam", "10");
    store.installed = Some(false);
    save(
        &db,
        &[
            game("local:1", "Here", vec![pc(&here)]),
            game("local:2", "Gone", vec![pc(&gone)]),
            game("steam:10", "Stored", vec![store]),
        ],
    );
    let summary = refresh(&db, false).unwrap();
    assert_eq!((summary.missing, summary.offline), (1, 0));
    let items = open_items(&db, MISSING_FILE);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].details["gameId"], "local:2");
    assert_eq!(items[0].details["status"], "missing");
    std::fs::create_dir_all(gone.parent().unwrap()).unwrap();
    std::fs::write(&gone, b"x").unwrap();
    refresh(&db, false).unwrap();
    assert!(open_items(&db, MISSING_FILE).is_empty());
}

#[test]
fn a_missing_drive_is_not_a_missing_file() {
    let free = ('D'..='Z')
        .map(|c| format!("{c}:\\"))
        .find(|root| !Path::new(root).exists());
    let Some(root) = free else { return };
    let path = PathBuf::from(format!("{root}Games\\Foo\\foo.exe"));
    if cfg!(windows) {
        assert_eq!(presence(&path), Presence::DriveNotConnected);
        let db = Db::memory().unwrap();
        save(&db, &[game("local:1", "Foo", vec![pc(&path)])]);
        let summary = refresh(&db, true).unwrap();
        assert_eq!((summary.missing, summary.offline), (0, 1));
        assert_eq!(
            open_items(&db, MISSING_FILE)[0].details["status"],
            "offline"
        );
        let id = open_items(&db, MISSING_FILE)[0].id.clone();
        assert!(repair_context(&db, &id).is_err());
    }
    let dir = TempDir::new("health-present");
    assert_eq!(
        presence(&dir.path().join("nope.exe")),
        Presence::Missing,
        "an online volume with a missing file"
    );
}

#[test]
fn a_moved_file_is_found_by_name_under_a_library_folder() {
    let dir = TempDir::new("health-moved");
    let library = dir.dir("Library");
    let moved = dir.file("Library\\Sorted\\Zelda\\zelda.exe");
    dir.file("Library\\Other\\readme.txt");
    let old = dir.path().join("Old").join("Zelda").join("zelda.exe");
    let db = Db::memory().unwrap();
    add_root(&db, &library);
    save(&db, &[game("local:1", "Zelda", vec![pc(&old)])]);
    let summary = refresh(&db, true).unwrap();
    assert_eq!(summary.with_suggestions, 1);
    let item = open_items(&db, MISSING_FILE).remove(0);
    let found: Vec<String> = serde_json::from_value(item.details["candidates"].clone()).unwrap();
    assert_eq!(found, vec![moved.to_string_lossy().into_owned()]);

    refresh(&db, false).unwrap();
    let item = open_items(&db, MISSING_FILE).remove(0);
    assert_eq!(item.details["candidates"].as_array().unwrap().len(), 1);
    let ctx = repair_context(&db, &item.id).unwrap();
    let path = suggested_path(&ctx, 0).unwrap();
    let fresh = prepare_relocation(&ctx, &path).unwrap();
    apply_relocation(&db, &item.id, &ctx, &path, fresh).unwrap();
    let route = db::get_game(&db.lock(), "local:1")
        .unwrap()
        .unwrap()
        .routes
        .remove(0);
    assert_eq!(route.launch_target, moved.to_string_lossy());
    assert_eq!(
        route.install_path.as_deref(),
        Some(moved.parent().unwrap().to_string_lossy().as_ref())
    );
    assert!(route.install_states.is_some());
    refresh(&db, false).unwrap();
    assert!(open_items(&db, MISSING_FILE).is_empty());
    assert!(moved.exists());
}

#[test]
fn a_suggestion_outside_the_library_folders_is_refused() {
    let dir = TempDir::new("health-suggest");
    let library = dir.dir("Library");
    dir.file("Library\\a\\foo.exe");
    let outside = dir.file("Elsewhere\\foo.exe");
    let old = dir.path().join("Old").join("foo.exe");
    let db = Db::memory().unwrap();
    let root = add_root(&db, &library);
    save(&db, &[game("local:1", "Foo", vec![pc(&old)])]);
    refresh(&db, true).unwrap();
    let id = open_items(&db, MISSING_FILE)[0].id.clone();
    let mut ctx = repair_context(&db, &id).unwrap();
    assert!(suggested_path(&ctx, 0).is_ok());
    ctx.target.candidates = vec![outside.to_string_lossy().into_owned()];
    assert!(suggested_path(&ctx, 0).is_err());
    ctx.target.candidates = vec![dir
        .file("Library\\a\\other.exe")
        .to_string_lossy()
        .into_owned()];
    assert!(suggested_path(&ctx, 0).is_err(), "name must match");
    assert!(suggested_path(&ctx, 1).is_err());
    let listed = dir.path().join("Library").join("a").join("foo.exe");
    assert!(ensure_still_suggested(&ctx, &listed).is_err());
    ctx.target.candidates = vec![listed.to_string_lossy().into_owned()];
    assert!(ensure_still_suggested(&ctx, &listed).is_ok());
    assert!(ensure_still_suggested(&ctx, &outside).is_err());
    roots::set_enabled(&db.lock(), &root.id, false).unwrap();
    let ctx = repair_context(&db, &id).unwrap();
    assert!(suggested_path(&ctx, 0).is_err());
}

#[test]
fn a_picked_file_must_have_the_same_extension() {
    let dir = TempDir::new("health-pick");
    let original = Subject {
        path: dir
            .path()
            .join("Old")
            .join("game.exe")
            .to_string_lossy()
            .into_owned(),
        folder: false,
    };
    let exe = dir.file("New\\Game.EXE");
    let txt = dir.file("New\\game.txt");
    let lnk = dir.file("New\\game.lnk");
    assert!(check_replacement(&original, &exe).is_ok());
    assert!(check_replacement(&original, &txt).is_err());
    assert!(check_replacement(&original, &lnk).is_err());
    assert!(check_replacement(&original, &dir.path().join("New\\none.exe")).is_err());
    assert!(check_replacement(&original, Path::new("relative.exe")).is_err());
    assert!(check_replacement(&original, &dir.dir("New\\Dir.exe")).is_err());
    let folder = Subject {
        path: original.path.clone(),
        folder: true,
    };
    assert!(check_replacement(&folder, &dir.dir("New")).is_ok());
    assert!(check_replacement(&folder, &exe).is_err());

    let old = dir.path().join("Old").join("game.exe");
    let db = Db::memory().unwrap();
    save(&db, &[game("local:1", "Game", vec![pc(&old)])]);
    refresh(&db, false).unwrap();
    let id = open_items(&db, MISSING_FILE)[0].id.clone();
    let ctx = repair_context(&db, &id).unwrap();
    assert!(prepare_relocation(&ctx, &txt).is_err());
    let before = db::get_game(&db.lock(), "local:1").unwrap().unwrap().routes;
    assert_eq!(before[0].launch_target, old.to_string_lossy());
    assert_eq!(open_items(&db, MISSING_FILE).len(), 1);
}

#[test]
fn duplicates_by_title_store_id_and_file_but_not_different_roms() {
    let dir = TempDir::new("health-dupes");
    let exe = dir.file("PC\\Hades\\hades.exe");
    let usa = dir.file("Roms\\Zelda (USA).sfc");
    let eur = dir.file("Roms\\Zelda (Europe).sfc");
    let games = vec![
        game("steam:1", "Hades", vec![store_route("Steam", "1145360")]),
        game("epic:1", "HADES™", vec![store_route("Epic", "abc")]),
        game("gog:1", "Other name", vec![store_route("Steam", "1145360")]),
        game("local:a", "Mine", vec![pc(&exe)]),
        game("local:b", "Also mine", vec![pc(&exe)]),
        game("rom:1", "Zelda (USA)", vec![rom(&usa, "snes")]),
        game("rom:2", "Zelda (Europe)", vec![rom(&eur, "snes")]),
    ];
    let pairs = find_duplicate_games(&games);
    let find = |a: &str, b: &str| pairs.iter().find(|p| p.a == a && p.b == b);
    let title = find("epic:1", "steam:1").expect("title match");
    assert!(title.reasons.contains("title"));
    let store = find("gog:1", "steam:1").expect("same store id");
    assert!(store.reasons.contains("store-id"));
    assert!(find("local:a", "local:b")
        .unwrap()
        .reasons
        .contains("same-file"));
    assert!(find("rom:1", "rom:2").is_none());
    assert_eq!(pairs.len(), 3);

    let cross = vec![
        game("steam:2", "Tetris", vec![store_route("Steam", "2")]),
        game("rom:3", "Tetris", vec![rom(&usa, "nes")]),
    ];
    assert!(find_duplicate_games(&cross).is_empty());

    let console = |id: &str| GameRoute {
        source_id: "playstation-account".into(),
        store: "PlayStation".into(),
        app_id: Some(id.into()),
        launch_target: format!("owned-only:playstation:{id}"),
        owned: Some(true),
        installed: Some(false),
        ..Default::default()
    };
    let pc_and_console = vec![
        game("steam:3", "Synthetic Saga", vec![store_route("Steam", "3")]),
        game(
            "playstation:concept-1",
            "Synthetic Saga",
            vec![console("concept-1")],
        ),
        game(
            "playstation:concept-2",
            "Synthetic Saga",
            vec![console("concept-2")],
        ),
    ];
    let pairs = find_duplicate_games(&pc_and_console);
    assert_eq!(pairs.len(), 3, "one pair for every two copies: {pairs:?}");

    let named = |title: &str| {
        let games = [
            game(
                "steam:4",
                "Synthetic Saga 5",
                vec![store_route("Steam", "4")],
            ),
            game("playstation:concept-4", title, vec![console("concept-4")]),
        ];
        find_duplicate_games(&games).len()
    };
    for title in [
        "Synthetic Saga 5 PS4 & PS5",
        "SYNTHETIC SAGA\u{2122} 5 PS4\u{2122} & PS5\u{2122}",
        "Synthetic Saga 5 - PlayStation 5 Version",
        "Synthetic Saga 5 (PlayStation\u{ae}5)",
        "Synthetic Saga 5 for PS5",
    ] {
        assert_eq!(named(title), 1, "{title}");
    }
    for title in [
        "Synthetic Saga",
        "Synthetic Saga 4",
        "PS5",
        "Synthetic Saga 5 VR",
    ] {
        assert_eq!(named(title), 0, "{title}");
    }
}

#[test]
fn duplicates_are_refreshed_without_touching_other_items_or_decisions() {
    let dir = TempDir::new("health-dupes-only");
    let gone = dir.path().join("Gone").join("game.exe");
    let db = Db::memory().unwrap();
    save(
        &db,
        &[
            game("steam:1", "Hades", vec![store_route("Steam", "1")]),
            game("epic:1", "Hades", vec![store_route("Epic", "x")]),
            game("steam:2", "Celeste", vec![store_route("Steam", "2")]),
            game("epic:2", "Celeste", vec![store_route("Epic", "y")]),
            game("local:1", "Lost", vec![pc(&gone)]),
        ],
    );
    refresh(&db, false).unwrap();
    assert_eq!(open_items(&db, MISSING_FILE).len(), 1);
    let items = open_items(&db, HEALTH_DUPLICATE);
    assert_eq!(items.len(), 2);
    keep_separate(&db, &items[0].id).unwrap();
    refresh_duplicates(&db.lock()).unwrap();
    assert_eq!(open_items(&db, HEALTH_DUPLICATE).len(), 1);
    merge_pair(&db, &items[1].id, None).unwrap();
    refresh_duplicates(&db.lock()).unwrap();
    assert!(open_items(&db, HEALTH_DUPLICATE).is_empty());
    assert_eq!(open_items(&db, MISSING_FILE).len(), 1);
}

#[test]
fn duplicate_routes_need_the_same_target_and_different_roms_are_kept() {
    let dir = TempDir::new("health-routes");
    let exe = dir.file("PC\\Hades\\hades.exe");
    let mut second = pc(&exe);
    second.app_id = Some("other-source".into());
    let usa = dir.file("Roms\\Zelda (USA).sfc");
    let eur = dir.file("Roms\\Zelda (Europe).sfc");
    let hades = game("local:1", "Hades", vec![pc(&exe), second]);
    let zelda = game("rom:1", "Zelda", vec![rom(&usa, "snes"), rom(&eur, "snes")]);
    assert_eq!(find_duplicate_routes(&hades).len(), 1);
    assert!(find_duplicate_routes(&zelda).is_empty());

    let db = Db::memory().unwrap();
    save(&db, &[hades.clone(), zelda]);
    refresh(&db, false).unwrap();
    let items = open_items(&db, DUPLICATE_ROUTE);
    assert_eq!(items.len(), 1);
    merge_routes(&db, &items[0].id).unwrap();
    let merged = db::get_game(&db.lock(), "local:1").unwrap().unwrap();
    assert_eq!(merged.routes.len(), 1);
    assert_eq!(merged.routes[0].launch_target, exe.to_string_lossy());
    refresh(&db, false).unwrap();
    assert!(open_items(&db, DUPLICATE_ROUTE).is_empty());
}

#[test]
fn not_duplicates_is_remembered_and_merge_keeps_playtime() {
    let db = Db::memory().unwrap();
    let mut a = game("steam:1", "Hades", vec![store_route("Steam", "1")]);
    a.playtime_seconds = Some(3600);
    a.playtime_minutes = 60;
    let mut b = game("epic:1", "Hades", vec![store_route("Epic", "x")]);
    b.playtime_seconds = Some(1800);
    b.playtime_minutes = 30;
    let mut c = game("gog:1", "Hades", vec![store_route("GOG", "y")]);
    c.playtime_seconds = Some(600);
    c.playtime_minutes = 10;
    save(&db, &[a, b, c]);
    {
        let conn = db.lock();
        for (game_id, seconds) in [("steam:1", 3600), ("epic:1", 1800), ("gog:1", 600)] {
            conn.execute(
                "INSERT INTO play_sessions(gameId,startedAt,endedAt,seconds,source) VALUES(?,?,?,?,'test')",
                rusqlite::params![game_id, 1, 1 + seconds * 1000, seconds],
            )
            .unwrap();
        }
    }
    refresh(&db, false).unwrap();
    let items = open_items(&db, HEALTH_DUPLICATE);
    assert_eq!(items.len(), 3, "one item per pair");

    let pair = items
        .iter()
        .find(|i| {
            i.details["games"][0]["gameId"] == "epic:1"
                && i.details["games"][1]["gameId"] == "gog:1"
        })
        .unwrap();
    keep_separate(&db, &pair.id).unwrap();
    refresh(&db, false).unwrap();
    refresh(&db, true).unwrap();
    assert_eq!(open_items(&db, HEALTH_DUPLICATE).len(), 2);

    let steam_epic = open_items(&db, HEALTH_DUPLICATE)
        .into_iter()
        .find(|i| {
            i.details["games"][0]["gameId"] == "epic:1"
                && i.details["games"][1]["gameId"] == "steam:1"
        })
        .unwrap();
    let (target, source) = merge_pair(&db, &steam_epic.id, Some("steam:1")).unwrap();
    assert_eq!((target.as_str(), source.as_str()), ("steam:1", "epic:1"));
    let conn = db.lock();
    let merged = db::get_game(&conn, "steam:1").unwrap().unwrap();
    assert_eq!(merged.playtime_seconds, Some(5400));
    assert!(db::get_game(&conn, "epic:1").unwrap().is_none());
    let sessions: i64 = conn
        .query_row(
            "SELECT SUM(seconds) FROM play_sessions WHERE gameId='steam:1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(sessions, 5400);
    assert_eq!(merged.routes.len(), 2);
}

#[test]
fn removing_a_route_keeps_the_last_route_and_ignoring_is_remembered() {
    let dir = TempDir::new("health-remove");
    let here = dir.file("Here\\game.exe");
    let gone = dir.path().join("Gone").join("game.exe");
    let db = Db::memory().unwrap();
    save(
        &db,
        &[
            game("local:1", "Two routes", vec![pc(&here), pc(&gone)]),
            game(
                "local:2",
                "One route",
                vec![pc(&dir.path().join("X").join("x.exe"))],
            ),
        ],
    );
    refresh(&db, false).unwrap();
    let items = open_items(&db, MISSING_FILE);
    assert_eq!(items.len(), 2);
    let two = items
        .iter()
        .find(|i| i.details["gameId"] == "local:1")
        .unwrap();
    let one = items
        .iter()
        .find(|i| i.details["gameId"] == "local:2")
        .unwrap();
    assert!(remove_route(&db, &one.id).is_err());
    remove_route(&db, &two.id).unwrap();
    let game_one = db::get_game(&db.lock(), "local:1").unwrap().unwrap();
    assert_eq!(game_one.routes.len(), 1);
    assert!(here.exists(), "no file is ever deleted");
    ignore_missing(&db, &one.id).unwrap();
    refresh(&db, true).unwrap();
    assert!(open_items(&db, MISSING_FILE).is_empty());
}

#[test]
fn relocating_keeps_the_install_path_shape() {
    let dir = TempDir::new("health-shape");
    let old = dir
        .path()
        .join("Old")
        .join("Game")
        .join("bin")
        .join("game.exe");
    let new = dir.file("New\\Game\\bin\\game.exe");
    let mut route = pc(&old);
    route.install_path = Some(
        dir.path()
            .join("Old")
            .join("Game")
            .to_string_lossy()
            .into_owned(),
    );
    route.app_id = Some(key_of(&dir.path().join("Old").join("Game")));
    let subject = subject_of(&route).unwrap();
    let moved = relocated(&route, &subject, &new, None, &[]);
    let game_dir = dir.path().join("New").join("Game");
    assert_eq!(
        moved.install_path.as_deref(),
        Some(game_dir.to_string_lossy().as_ref())
    );
    assert_eq!(moved.app_id, Some(key_of(&game_dir)));
    assert_eq!(moved.launch_target, new.to_string_lossy());
}

#[test]
fn relocating_a_file_drops_its_launch_options() {
    let dir = TempDir::new("health-args");
    let old = dir.path().join("Old").join("game.exe");
    let new = dir.file(r"New\game.exe");
    let route = GameRoute {
        launch_args: Some(r#"["-x"]"#.into()),
        ..pc(&old)
    };
    let subject = subject_of(&route).unwrap();
    let moved = relocated(&route, &subject, &new, None, &[]);
    assert_eq!(moved.launch_target, new.to_string_lossy());
    assert_eq!(
        moved.launch_args, None,
        "confirmed for the old file, not the new one"
    );
}

#[test]
fn relocating_a_folder_target_moves_the_launch_target_too() {
    let dir = TempDir::new("health-folder-target");
    let old = dir.path().join("Old").join("GameDir");
    let new = dir.dir("New/GameDir");
    let mut route = pc(&old);
    route.install_path = None;
    let subject = subject_of(&route).unwrap();
    assert!(subject.folder);
    let moved = relocated(&route, &subject, &new, None, &[]);
    assert_eq!(moved.launch_target, new.to_string_lossy());
    assert_eq!(
        moved.install_path.as_deref(),
        Some(new.to_string_lossy().as_ref())
    );
    let mut link = pc(&old.join("g.exe"));
    link.launch_target = "steam://run/1".into();
    link.install_path = Some(old.to_string_lossy().into_owned());
    let subject = subject_of(&link).unwrap();
    let moved = relocated(&link, &subject, &new, None, &[]);
    assert_eq!(moved.launch_target, "steam://run/1");
}
