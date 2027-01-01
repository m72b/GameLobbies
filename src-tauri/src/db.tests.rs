use super::*;

fn route(source: &str, app: &str, installed: bool) -> GameRoute {
    GameRoute {
        source_id: source.into(),
        store: "Steam".into(),
        app_id: Some(app.into()),
        launch_target: format!("steam://run/{app}"),
        installed: Some(installed),
        install_states: Some([("steam-installed".to_string(), installed)].into()),
        ..Default::default()
    }
}

fn game(id: &str, title: &str, routes: Vec<GameRoute>) -> Game {
    Game {
        id: id.into(),
        title: title.into(),
        store: "Steam".into(),
        routes,
        ..Default::default()
    }
}

#[test]
fn imports_merge_by_route_identity_and_keep_user_data() {
    let db = Db::memory().unwrap();
    let mut conn = db.lock();
    upsert_imported_games(
        &mut conn,
        &[game(
            "steam:570",
            "Dota 2",
            vec![route("steam", "570", true)],
        )],
    )
    .unwrap();
    save_game(
        &conn,
        &GamePatch {
            favorite: Some(true),
            ..GamePatch::new("steam:570")
        },
    )
    .unwrap();
    let mut owned = route("steam", "570", false);
    owned.owned = Some(true);
    owned.install_states = None;
    owned.playtime_minutes = Some(90);
    upsert_imported_games(
        &mut conn,
        &[Game {
            playtime_minutes: 90,
            ..game("other", "Dota 2", vec![owned])
        }],
    )
    .unwrap();
    let games = all_games(&conn).unwrap();
    assert_eq!(games.len(), 1);
    let g = &games[0];
    assert!(g.favorite);
    assert_eq!(g.playtime_minutes, 90);
    assert_eq!(g.routes.len(), 1);
    assert_eq!(g.routes[0].owned, Some(true));
    assert_eq!(
        g.routes[0].installed,
        Some(true),
        "install state kept from the installed scan"
    );
}

#[test]
fn uninstalled_games_without_user_data_are_removed_but_empty_scans_are_ignored() {
    let db = Db::memory().unwrap();
    let mut conn = db.lock();
    let a = game("steam:1", "A", vec![route("steam", "1", true)]);
    let b = game("steam:2", "B", vec![route("steam", "2", true)]);
    upsert_imported_games(&mut conn, &[a.clone(), b]).unwrap();
    reconcile_installed_source(&mut conn, "steam-installed", &[]).unwrap();
    assert_eq!(all_games(&conn).unwrap().len(), 2);
    reconcile_installed_source(&mut conn, "steam-installed", &[a]).unwrap();
    let games = all_games(&conn).unwrap();
    assert_eq!(
        games.iter().map(|g| g.id.as_str()).collect::<Vec<_>>(),
        ["steam:1"]
    );
}

#[test]
fn merge_sums_playtime_and_moves_routes() {
    let db = Db::memory().unwrap();
    let mut conn = db.lock();
    save_game(
        &conn,
        &GamePatch::from(&Game {
            playtime_minutes: 10,
            ..game("a", "A", vec![route("steam", "1", true)])
        }),
    )
    .unwrap();
    save_game(
        &conn,
        &GamePatch::from(&Game {
            playtime_minutes: 5,
            ..game("b", "A", vec![route("gog-galaxy", "9", false)])
        }),
    )
    .unwrap();
    let games = merge_games(&mut conn, "a", "b").unwrap();
    assert_eq!(games.len(), 1);
    assert_eq!(games[0].playtime_minutes, 15);
    assert_eq!(games[0].routes.len(), 2);
    assert!(merge_games(&mut conn, "a", "a").is_err());
}

#[test]
fn settings_patch_and_reset() {
    let db = Db::memory().unwrap();
    let conn = db.lock();
    let mut patch = Map::new();
    patch.insert("posterWidth".into(), 200.into());
    patch.insert("themeUrl".into(), "https://x.example/t.json".into());
    let s = put_settings(&conn, patch).unwrap();
    assert_eq!(s.poster_width, 200);
    let mut reset = Map::new();
    reset.insert("themeUrl".into(), Value::Null);
    let s = put_settings(&conn, reset).unwrap();
    assert_eq!(s.theme_url, None);
    assert_eq!(get_settings(&conn).unwrap().poster_width, 200);
}

#[test]
fn older_settings_default_cover_auto_fetch_on() {
    let stored: Settings = serde_json::from_value(serde_json::json!({
        "scanIntervalHours": 0, "posterWidth": 172, "showBadges": true,
        "animations": true, "tracking": true, "theme": serde_json::to_value(ThemeTokens::default()).unwrap()
    }))
    .unwrap();
    assert!(stored.steam_grid_db_auto_fetch);
    assert!(stored.show_only_installed);
    assert!(stored.steam_grid_db_styles.is_empty());
    assert!(!stored.steam_grid_db_animated);
    assert!(!stored.steam_grid_db_nsfw);
    assert!(!stored.steam_grid_db_humor);
    assert_eq!(stored, Settings::default());
    let db = Db::memory().unwrap();
    let conn = db.lock();
    let mut patch = Map::new();
    patch.insert("steamGridDbAutoFetch".into(), false.into());
    assert!(!put_settings(&conn, patch).unwrap().steam_grid_db_auto_fetch);
    assert!(!get_settings(&conn).unwrap().steam_grid_db_auto_fetch);

    let mut patch = Map::new();
    patch.insert("showOnlyInstalled".into(), false.into());
    patch.insert("steamGridDbStyles".into(), serde_json::json!(["material"]));
    patch.insert("steamGridDbAnimated".into(), true.into());
    let s = put_settings(&conn, patch).unwrap();
    assert!(!s.show_only_installed && s.steam_grid_db_animated);
    let s = get_settings(&conn).unwrap();
    assert_eq!(s.steam_grid_db_styles, ["material"]);
    assert!(!s.steam_grid_db_nsfw && !s.steam_grid_db_humor);
}

fn legendary_route(app: &str, installed: bool, also_launcher: Option<bool>) -> GameRoute {
    let mut states = std::collections::BTreeMap::new();
    states.insert("epic-legendary".to_string(), installed);
    if let Some(launcher) = also_launcher {
        states.insert("epic-installed".to_string(), launcher);
    }
    GameRoute {
        source_id: "epic".into(),
        store: "Epic Games".into(),
        app_id: Some(app.into()),
        launch_target: if installed {
            r"C:\Tools\legendary.exe".into()
        } else {
            format!("com.epicgames.launcher://apps/{app}?action=install&silent=true")
        },
        launch_args: installed.then(|| format!("[\"launch\",\"{app}\"]")),
        install_path: installed.then(|| format!(r"D:\Games\{app}")),
        owned: Some(true),
        installed: Some(installed || also_launcher == Some(true)),
        install_states: Some(states),
        ..Default::default()
    }
}

#[test]
fn startup_cleanup_keeps_a_newly_stored_steam_owned_games_key() {
    let conn = Connection::open_in_memory().unwrap();
    migrate(&conn, None).unwrap();
    let key = crate::secrets::STEAM_OWNED_API_KEY;
    let id = crate::secrets::STEAM_OWNED_STEAM_ID;
    write_secret(&conn, key, b"sealed key").unwrap();
    write_secret(&conn, id, b"sealed id").unwrap();
    crate::steam_owned::save_import_state(
        &conn,
        &crate::steam_owned::ImportState {
            app_ids: vec!["10".into()],
            ..Default::default()
        },
    )
    .unwrap();
    write_secret(&conn, "steam-api-key-dpapi", b"old").unwrap();
    conn.execute(
        "INSERT INTO library_connections(key,value) VALUES('main',?)",
        [serde_json::json!({ "steamId": "76561190000000000" }).to_string()],
    )
    .unwrap();
    for version in [0, SCHEMA_VERSION] {
        conn.pragma_update(None, "user_version", version).unwrap();
        migrate(&conn, None).unwrap();
        assert_eq!(read_secret(&conn, "steam-api-key-dpapi").unwrap(), None);
        assert_eq!(
            read_secret(&conn, key).unwrap().as_deref(),
            Some(&b"sealed key"[..])
        );
        assert_eq!(
            read_secret(&conn, id).unwrap().as_deref(),
            Some(&b"sealed id"[..])
        );
        assert_eq!(
            crate::steam_owned::load_import_state(&conn)
                .unwrap()
                .app_ids,
            ["10"]
        );
    }
}

#[test]
fn dropping_steam_owned_games_only_touches_the_listed_owned_routes() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrate(&conn, None).unwrap();
    let owned = |app: &str| GameRoute {
        owned: Some(true),
        install_states: None,
        ..route("steam", app, false)
    };
    for g in [
        game("steam:1", "Owned only", vec![owned("1")]),
        game("steam:2", "Favourite", vec![owned("2")]),
        game("steam:3", "Installed", vec![route("steam", "3", true)]),
        game("steam:4", "Not listed", vec![owned("4")]),
        game(
            "x",
            "Two routes",
            vec![owned("5"), route("epic", "five", true)],
        ),
    ] {
        save_game(&conn, &GamePatch::from(&g)).unwrap();
    }
    conn.execute("UPDATE games SET favorite=1 WHERE id='steam:2'", [])
        .unwrap();
    let ids: HashSet<String> = ["1", "2", "3", "5"].map(String::from).into();
    assert_eq!(drop_steam_owned(&mut conn, &ids).unwrap(), 1);
    assert!(get_game(&conn, "steam:1").unwrap().is_none());
    let fav = get_game(&conn, "steam:2").unwrap().unwrap();
    assert_eq!(fav.routes[0].owned, None, "kept for the user's data");
    assert!(fav.favorite);
    assert_eq!(
        get_game(&conn, "steam:3").unwrap().unwrap().routes[0],
        route("steam", "3", true)
    );
    assert_eq!(
        get_game(&conn, "steam:4").unwrap().unwrap().routes[0].owned,
        Some(true)
    );
    let x = get_game(&conn, "x").unwrap().unwrap();
    assert_eq!(x.routes.len(), 1);
    assert_eq!(x.routes[0].source_id, "epic");
    assert_eq!(
        installed_steam_app_ids(&conn).unwrap(),
        ["3".to_string()].into()
    );
}

#[test]
fn upgrade_removes_store_accounts_and_legendary_routes_once() {
    let conn = Connection::open_in_memory().unwrap();
    migrate(&conn, None).unwrap();
    conn.pragma_update(None, "user_version", 0).unwrap();
    write_secret(&conn, "steam-api-key-dpapi", b"sealed").unwrap();
    write_secret(&conn, "steamgriddb-api-key-dpapi", b"keep").unwrap();
    conn.execute(
        "INSERT INTO library_connections(key,value) VALUES('main',?)",
        [serde_json::json!({
            "steamId": "76561190000000000",
            "legendaryPath": r"C:\Tools\legendary.exe",
            "gogDatabasePath": r"D:\galaxy.db"
        })
        .to_string()],
    )
    .unwrap();
    let steam = route("steam", "10", true);
    save_game(
        &conn,
        &GamePatch::from(&game(
            "epic:A",
            "Both",
            vec![legendary_route("A", true, Some(true)), steam.clone()],
        )),
    )
    .unwrap();
    save_game(
        &conn,
        &GamePatch::from(&game(
            "epic:B",
            "Legendary only",
            vec![legendary_route("B", true, None)],
        )),
    )
    .unwrap();
    save_game(
        &conn,
        &GamePatch::from(&game(
            "epic:C",
            "Owned",
            vec![legendary_route("C", false, None)],
        )),
    )
    .unwrap();

    migrate(&conn, None).unwrap();
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, 1);
    assert_eq!(read_secret(&conn, "steam-api-key-dpapi").unwrap(), None);
    assert!(read_secret(&conn, "steamgriddb-api-key-dpapi")
        .unwrap()
        .is_some());
    let raw: String = conn
        .query_row(
            "SELECT value FROM library_connections WHERE key='main'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        !raw.contains("steamId") && !raw.contains("legendary"),
        "{raw}"
    );
    assert_eq!(
        get_connection_values(&conn).unwrap().gog_database_path,
        r"D:\galaxy.db"
    );

    let a = get_game(&conn, "epic:A").unwrap().unwrap();
    let epic = &a.routes[0];
    assert_eq!(
        epic.launch_target,
        "com.epicgames.launcher://apps/A?action=launch&silent=true"
    );
    assert_eq!(epic.launch_args, None);
    assert_eq!(
        epic.installed,
        Some(true),
        "still installed through the launcher"
    );
    assert!(!epic
        .install_states
        .as_ref()
        .unwrap()
        .contains_key("epic-legendary"));
    assert_eq!(a.routes[1], steam, "other routes are untouched");
    let b = get_game(&conn, "epic:B").unwrap().unwrap();
    assert_eq!(
        (b.routes[0].installed, b.routes[0].install_path.as_deref()),
        (Some(false), None)
    );
    assert!(b.routes[0]
        .launch_target
        .ends_with("action=install&silent=true"));
    let c = get_game(&conn, "epic:C").unwrap().unwrap();
    assert!(c.routes[0]
        .launch_target
        .ends_with("action=install&silent=true"));
    assert_eq!(c.routes[0].owned, Some(true));

    write_secret(&conn, "steam-api-key-dpapi", b"x").unwrap();
    save_game(
        &conn,
        &GamePatch::from(&game(
            "epic:D",
            "Again",
            vec![legendary_route("D", true, None)],
        )),
    )
    .unwrap();
    migrate(&conn, None).unwrap();
    assert_eq!(read_secret(&conn, "steam-api-key-dpapi").unwrap(), None);
    let d = get_game(&conn, "epic:D").unwrap().unwrap();
    assert_eq!(d.routes[0].launch_args, None);
    assert_eq!(get_game(&conn, "epic:A").unwrap().unwrap(), a);
}

#[test]
fn migrated_legendary_only_games_survive_the_next_epic_scan() {
    let db = Db::memory().unwrap();
    let mut conn = db.lock();
    conn.pragma_update(None, "user_version", 0).unwrap();
    save_game(
        &conn,
        &GamePatch::from(&game(
            "epic:B",
            "Legendary only",
            vec![legendary_route("B", true, None)],
        )),
    )
    .unwrap();
    migrate(&conn, None).unwrap();
    let other = GameRoute {
        source_id: "epic".into(),
        store: "Epic Games".into(),
        app_id: Some("Other".into()),
        launch_target: crate::importers::epic::launch_uri("Other", "launch"),
        installed: Some(true),
        install_states: Some([("epic-installed".to_string(), true)].into()),
        ..Default::default()
    };
    let scanned = vec![game("epic:Other", "Other", vec![other])];
    upsert_imported_games(&mut conn, &scanned).unwrap();
    reconcile_installed_source(&mut conn, "epic-installed", &scanned).unwrap();
    let b = get_game(&conn, "epic:B").unwrap().expect("kept as owned");
    assert_eq!(
        (b.routes[0].owned, b.routes[0].installed),
        (Some(true), Some(false))
    );
    assert!(b.routes[0]
        .launch_target
        .ends_with("action=install&silent=true"));
}

#[test]
fn the_schema_version_is_set_with_the_cleanup_and_a_backup_is_kept() {
    let dir = std::env::temp_dir().join(format!("gl-db-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("library.sqlite");
    {
        let db = Db::open(&file).unwrap();
        let conn = db.lock();
        conn.pragma_update(None, "user_version", 0).unwrap();
        write_secret(&conn, "steam-api-key-dpapi", b"sealed").unwrap();
    }
    {
        let db = Db::open(&file).unwrap();
        let conn = db.lock();
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        assert_eq!(read_secret(&conn, "steam-api-key-dpapi").unwrap(), None);
    }
    let backups: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| {
            n.starts_with("library.sqlite.pre-store-accounts-migration-") && n.ends_with(".bak")
        })
        .collect();
    assert_eq!(backups.len(), 1, "one backup before the change");
    let old = Connection::open(dir.join(&backups[0])).unwrap();
    assert!(read_secret(&old, "steam-api-key-dpapi").unwrap().is_some());
    drop(old);
    drop(Db::open(&file).unwrap());
    let count = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".bak"))
        .count();
    assert_eq!(count, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_cleanup_leaves_the_version_unchanged() {
    let conn = Connection::open_in_memory().unwrap();
    migrate(&conn, None).unwrap();
    conn.pragma_update(None, "user_version", 0).unwrap();
    write_secret(&conn, "steam-api-key-dpapi", b"sealed").unwrap();
    save_game(
        &conn,
        &GamePatch::from(&game("epic:X", "X", vec![legendary_route("X", true, None)])),
    )
    .unwrap();
    conn.execute_batch(
        "CREATE TRIGGER no_route_updates BEFORE UPDATE OF routes ON games BEGIN SELECT RAISE(ABORT,'blocked'); END;",
    )
    .unwrap();
    assert!(migrate(&conn, None).is_err());
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, 0, "rolled back together with the changes");
    assert!(read_secret(&conn, "steam-api-key-dpapi").unwrap().is_some());
}

#[test]
fn newer_schemas_open_without_upgrade_steps_and_downgrades_heal() {
    let conn = Connection::open_in_memory().unwrap();
    migrate(&conn, None).unwrap();
    conn.pragma_update(None, "user_version", SCHEMA_VERSION + 1)
        .unwrap();
    write_secret(&conn, "steam-api-key-dpapi", b"sealed").unwrap();
    migrate(&conn, None).unwrap();
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, SCHEMA_VERSION + 1);
    assert!(read_secret(&conn, "steam-api-key-dpapi").unwrap().is_some());
    conn.pragma_update(None, "user_version", SCHEMA_VERSION)
        .unwrap();
    save_game(
        &conn,
        &GamePatch::from(&game(
            "epic:Y",
            "Y",
            vec![legendary_route("Y", true, Some(true))],
        )),
    )
    .unwrap();
    migrate(&conn, None).unwrap();
    assert_eq!(read_secret(&conn, "steam-api-key-dpapi").unwrap(), None);
    let y = get_game(&conn, "epic:Y").unwrap().unwrap();
    assert_eq!(y.routes[0].launch_args, None);
    assert!(y.routes[0]
        .launch_target
        .ends_with("action=launch&silent=true"));
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, SCHEMA_VERSION);
}

#[test]
fn old_backups_with_store_accounts_still_import() {
    let raw = serde_json::json!({
        "games": [{
            "id": "epic:A", "title": "Legendary game", "store": "Epic Games", "playtimeMinutes": 0,
            "hidden": false, "favorite": false,
            "routes": [{
                "sourceId": "epic", "store": "Epic Games", "appId": "A",
                "launchTarget": "C:/Tools/legendary.exe", "launchArgs": "[\"launch\",\"A\"]",
                "installed": true, "installStates": {"epic-legendary": true}
            }]
        }],
        "settings": {
            "scanIntervalHours": 0, "posterWidth": 172, "showBadges": true, "animations": true,
            "tracking": true, "steamId": "76561190000000000", "steamApiKey": "k", "legendaryPath": "C:/x.exe",
            "theme": { "name": "Default", "bg": "#101113", "surface": "#181a1d", "surface2": "#22252a", "accent": "#75d18a", "text": "#f2f3f4", "muted": "#969ba3", "radius": "10px", "gap": "9px", "font": "Inter, Segoe UI, sans-serif", "hover": "lift" }
        },
        "connections": {"steamId": "76561190000000000", "legendaryPath": "C:/x.exe"}
    });
    let parsed = crate::validation::backup(&raw).unwrap();
    let mut conn = Connection::open_in_memory().unwrap();
    migrate(&conn, None).unwrap();
    assert_eq!(restore_backup(&mut conn, &parsed).unwrap(), 1);
    let g = get_game(&conn, "epic:A").unwrap().unwrap();
    assert_eq!(g.routes[0].launch_args, None);
    assert!(g.routes[0]
        .launch_target
        .starts_with("com.epicgames.launcher://apps/A"));
    assert_eq!(read_secret(&conn, "steam-api-key-dpapi").unwrap(), None);
    let mut bad = raw.clone();
    bad["surprise"] = serde_json::json!(1);
    assert!(crate::validation::backup(&bad).is_err());
}

#[test]
fn store_detection_merges_per_store() {
    let conn = Connection::open_in_memory().unwrap();
    migrate(&conn, None).unwrap();
    assert!(store_detection(&conn).unwrap().is_empty());
    let entry = |found| StoreDetection {
        found,
        error: None,
        scanned_at: 5,
    };
    put_store_detection(
        &conn,
        &[
            ("steam".to_string(), entry(3)),
            ("gog".to_string(), entry(0)),
        ]
        .into(),
    )
    .unwrap();
    put_store_detection(&conn, &[("steam".to_string(), entry(4))].into()).unwrap();
    let all = store_detection(&conn).unwrap();
    assert_eq!((all["steam"].found, all["gog"].found), (4, 0));
}

#[test]
fn secrets_can_be_written_and_deleted() {
    let db = Db::memory().unwrap();
    let conn = db.lock();
    write_secret(&conn, "k", b"sealed").unwrap();
    assert_eq!(
        read_secret(&conn, "k").unwrap().as_deref(),
        Some(&b"sealed"[..])
    );
    delete_secret(&conn, "k").unwrap();
    assert_eq!(read_secret(&conn, "k").unwrap(), None);
    delete_secret(&conn, "missing").unwrap();
}

#[test]
fn existing_databases_gain_session_tables_and_open_sessions_are_closed() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(&format!(
        "{GAMES_TABLE};
             CREATE TABLE settings(key TEXT PRIMARY KEY,value TEXT NOT NULL);
             INSERT INTO games(id,title,store,playtimeSeconds) VALUES('a','A','Steam',120);"
    ))
    .unwrap();
    migrate(&conn, None).unwrap();
    let tables: HashSet<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type IN ('table','index')")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    for name in ["play_sessions", "play_sessions_game", "game_art"] {
        assert!(tables.contains(name), "{name} missing");
    }
    assert_eq!(get_game(&conn, "a").unwrap().unwrap().playtime_minutes, 2);
    let id = insert_session(&conn, "a", 1_000, 42, "detected")
        .unwrap()
        .unwrap();
    assert_eq!(play_sessions(&conn, "a", 10).unwrap()[0].ended_at, None);
    migrate(&conn, None).unwrap();
    let s = &play_sessions(&conn, "a", 10).unwrap()[0];
    assert_eq!((s.id, s.seconds, s.ended_at), (id, 42, Some(43_000)));
    assert_eq!(
        insert_session(&conn, "ghost", 1, 10, "launch").unwrap(),
        None
    );
}

fn art(url: &str) -> CachedArt {
    CachedArt {
        hero: vec![format!("https://cdn2.steamgriddb.com/hero/{url}.png")],
        logo: vec![],
        prefs: "p".into(),
        fetched_at: 5,
    }
}

#[test]
fn sessions_and_art_follow_remove_merge_and_reset() {
    let db = Db::memory().unwrap();
    let mut conn = db.lock();
    for id in ["a", "b", "c"] {
        save_game(&conn, &GamePatch::from(&game(id, id, vec![]))).unwrap();
        insert_session(&conn, id, 1_000, 60, "launch").unwrap();
        put_cached_art(&conn, id, &art(id)).unwrap();
    }
    put_cached_art(&conn, "ghost", &art("ghost")).unwrap();
    assert_eq!(cached_art(&conn, "ghost").unwrap(), None);
    assert_eq!(cached_art(&conn, "a").unwrap(), Some(art("a")));

    remove_game(&conn, "c").unwrap();
    assert!(play_sessions(&conn, "c", 10).unwrap().is_empty());
    assert_eq!(cached_art(&conn, "c").unwrap(), None);

    merge_games(&mut conn, "a", "b").unwrap();
    assert_eq!(play_sessions(&conn, "a", 10).unwrap().len(), 2);
    assert!(play_sessions(&conn, "b", 10).unwrap().is_empty());
    assert_eq!(cached_art(&conn, "b").unwrap(), None);
    assert_eq!(
        cached_art(&conn, "a").unwrap(),
        None,
        "refetched after a merge"
    );

    reset_playtime(&mut conn).unwrap();
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM play_sessions", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn sessions_list_newest_first_and_stats_cover_two_weeks() {
    let db = Db::memory().unwrap();
    let conn = db.lock();
    let now = 100 * TWO_WEEKS_MS;
    let cutoff = now - TWO_WEEKS_MS;
    save_game(
        &conn,
        &GamePatch {
            playtime_seconds: Some(10_000),
            ..GamePatch::from(&game("a", "A", vec![]))
        },
    )
    .unwrap();
    let old = insert_session(&conn, "a", cutoff - 50_000_000, 600, "launch")
        .unwrap()
        .unwrap();
    close_session(&conn, old, cutoff - 49_400_000, 600).unwrap();
    let straddling = insert_session(&conn, "a", cutoff - 40_000, 100, "detected")
        .unwrap()
        .unwrap();
    close_session(&conn, straddling, cutoff + 60_000, 100).unwrap();
    let recent = insert_session(&conn, "a", now - 3_600_000, 1_200, "detected")
        .unwrap()
        .unwrap();
    update_session(&conn, recent, 1_500).unwrap();
    update_session(&conn, recent, 900).unwrap();

    let list = play_sessions(&conn, "a", 10).unwrap();
    assert_eq!(
        list.iter().map(|s| s.id).collect::<Vec<_>>(),
        [recent, straddling, old]
    );
    assert_eq!((list[0].seconds, list[0].ended_at), (1_500, None));
    assert_eq!(play_sessions(&conn, "a", 1).unwrap().len(), 1);

    let stats = play_stats(&conn, "a", now).unwrap();
    assert_eq!(
        stats,
        PlayStats {
            total_seconds: 10_000,
            last_two_weeks_seconds: 1_500 + 60,
            session_count: 3,
            first_played: Some(cutoff - 50_000_000),
            last_played: Some(now - 3_600_000),
            store: None,
        }
    );
    let json = serde_json::to_value(&stats).unwrap();
    assert!(json.get("lastTwoWeeksSeconds").is_some());
    assert_eq!(
        play_stats(&conn, "none", now).unwrap(),
        PlayStats::default()
    );

    assert_eq!(seconds_after(10, None, 5, 0), 5);
    assert_eq!(seconds_after(0, Some(1_000), 1, 1_000), 0);
    assert_eq!(seconds_after(0, None, 10, 5_000), 5);
}

#[test]
fn existing_databases_gain_the_links_table_and_keep_routes_without_names() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(&format!(
        "{GAMES_TABLE};
             CREATE TABLE settings(key TEXT PRIMARY KEY,value TEXT NOT NULL);
             INSERT INTO games(id,title,store,routes) VALUES('a','A','Steam','[{{\"sourceId\":\"steam\",\"store\":\"Steam\",\"appId\":\"1\",\"launchTarget\":\"steam://rungameid/1\"}}]');"
    ))
    .unwrap();
    conn.pragma_update(None, "user_version", SCHEMA_VERSION)
        .unwrap();
    migrate(&conn, None).unwrap();
    let columns: Vec<String> = conn
        .prepare("SELECT name FROM pragma_table_info('game_links')")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(columns, ["memberId", "gameId", "linkedAt", "snapshot"]);
    let confirmed: Vec<String> = conn
        .prepare("SELECT name FROM pragma_table_info('launch_args_confirmed')")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(confirmed, ["exeKey", "argv", "confirmedAt"]);
    let launcher_confirmed: Vec<String> = conn
        .prepare("SELECT name FROM pragma_table_info('launcher_confirmed')")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(
        launcher_confirmed,
        [
            "launcherId",
            "exeKey",
            "template",
            "cwdKey",
            "targetKinds",
            "confirmedAt",
            "startMode"
        ]
    );
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM launcher_confirmed", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0);
    migrate(&conn, None).unwrap();
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        version, SCHEMA_VERSION,
        "an added table needs no new version"
    );
    let game = get_game(&conn, "a").unwrap().unwrap();
    assert_eq!(game.routes[0].name, None);
    set_routes(
        &conn,
        "a",
        vec![GameRoute {
            name: Some("Demo".into()),
            ..game.routes[0].clone()
        }],
    )
    .unwrap();
    let raw: String = conn
        .query_row("SELECT routes FROM games WHERE id='a'", [], |r| r.get(0))
        .unwrap();
    assert!(raw.contains("\"name\":\"Demo\""));
    migrate(&conn, None).unwrap();
    assert_eq!(
        get_game(&conn, "a").unwrap().unwrap().routes[0]
            .name
            .as_deref(),
        Some("Demo")
    );
}

#[test]
fn existing_databases_gain_the_page_custom_table() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(&format!(
        "{GAMES_TABLE};
             CREATE TABLE settings(key TEXT PRIMARY KEY,value TEXT NOT NULL);
             CREATE TABLE game_art(gameId TEXT PRIMARY KEY,hero TEXT NOT NULL DEFAULT '[]',logo TEXT NOT NULL DEFAULT '[]',prefs TEXT NOT NULL DEFAULT '',fetchedAt INTEGER NOT NULL);
             INSERT INTO games(id,title,store) VALUES('a','A','Steam');
             INSERT INTO game_art(gameId,hero,fetchedAt) VALUES('a','[\"https://cdn2.steamgriddb.com/h.png\"]',5);"
    ))
    .unwrap();
    migrate(&conn, None).unwrap();
    let columns: Vec<String> = conn
        .prepare("SELECT name FROM pragma_table_info('game_page_custom')")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(
        columns,
        [
            "gameId",
            "hero",
            "logo",
            "logoPosition",
            "logoScale",
            "updatedAt"
        ]
    );
    assert_eq!(cached_art(&conn, "a").unwrap().unwrap().hero.len(), 1);
    assert_eq!(page_custom(&conn, "a").unwrap(), GamePageCustom::default());
    let custom = GamePageCustom {
        hero: Some("https://cdn2.steamgriddb.com/hero/a.png".into()),
        logo_scale: 1.25,
        ..Default::default()
    };
    assert!(put_page_custom(&conn, "a", &custom).unwrap());
    migrate(&conn, None).unwrap();
    assert_eq!(page_custom(&conn, "a").unwrap(), custom);
    conn.execute(
        "UPDATE game_page_custom SET logoPosition='sideways',logoScale=99,logo='' WHERE gameId='a'",
        [],
    )
    .unwrap();
    let read = page_custom(&conn, "a").unwrap();
    assert_eq!(
        (read.logo, read.logo_position, read.logo_scale),
        (None, LogoPosition::BottomLeft, 1.0)
    );
    assert!(!put_page_custom(&conn, "ghost", &custom).unwrap());
    assert_eq!(
        page_custom(&conn, "ghost").unwrap(),
        GamePageCustom::default()
    );
}

fn custom_hero(n: &str) -> GamePageCustom {
    GamePageCustom {
        hero: Some(format!("https://cdn2.steamgriddb.com/hero/{n}.png")),
        ..Default::default()
    }
}

#[test]
fn merged_local_routes_keep_launch_options_only_for_the_same_exe() {
    let with_args = GameRoute {
        source_id: "local".into(),
        store: "Custom".into(),
        app_id: Some(r"c:\games\g".into()),
        launch_target: r"C:\Games\G\g.exe".into(),
        launch_args: Some(r#"["-x"]"#.into()),
        ..Default::default()
    };
    let other = GameRoute {
        launch_target: r"C:\Games\G\other.exe".into(),
        launch_args: None,
        ..with_args.clone()
    };
    assert_eq!(route_identity(&other), route_identity(&with_args));
    assert_eq!(merge_route(&with_args, &other).launch_args, None);
    let mut routes = vec![with_args.clone()];
    merge_routes_into(&mut routes, std::slice::from_ref(&other));
    assert_eq!(routes[0].launch_target, other.launch_target);
    assert_eq!(routes[0].launch_args, None);
    let same = GameRoute {
        launch_target: "c:/games/g/G.EXE".into(),
        launch_args: None,
        ..with_args.clone()
    };
    assert_eq!(
        merge_route(&with_args, &same).launch_args,
        with_args.launch_args
    );
    let gog = GameRoute {
        source_id: "gog".into(),
        launch_target: r"C:\GOG\Galaxy.exe".into(),
        ..with_args.clone()
    };
    let moved = GameRoute {
        launch_target: r"D:\GOG\Galaxy.exe".into(),
        launch_args: None,
        ..gog.clone()
    };
    assert_eq!(merge_route(&gog, &moved).launch_args, gog.launch_args);
}

#[test]
fn page_custom_follows_remove_and_merge() {
    let db = Db::memory().unwrap();
    let mut conn = db.lock();
    for id in ["a", "b", "c", "d", "e"] {
        save_game(&conn, &GamePatch::from(&game(id, id, vec![]))).unwrap();
    }
    for id in ["a", "b", "d", "e"] {
        put_page_custom(&conn, id, &custom_hero(id)).unwrap();
    }
    remove_game(&conn, "e").unwrap();
    assert_eq!(page_custom(&conn, "e").unwrap(), GamePageCustom::default());

    merge_games(&mut conn, "a", "b").unwrap();
    assert_eq!(page_custom(&conn, "a").unwrap(), custom_hero("a"));
    assert_eq!(page_custom(&conn, "b").unwrap(), custom_hero("b"));
    merge_games(&mut conn, "c", "d").unwrap();
    assert_eq!(page_custom(&conn, "c").unwrap(), custom_hero("d"));
    let ids: Vec<String> = all_page_custom(&conn)
        .unwrap()
        .into_iter()
        .map(|e| e.game_id)
        .collect();
    assert_eq!(ids, ["a", "b", "c"]);
}

#[test]
fn page_custom_round_trips_through_backups_and_old_backups_still_restore() {
    let db = Db::memory().unwrap();
    let mut conn = db.lock();
    save_game(&conn, &GamePatch::from(&game("a", "A", vec![]))).unwrap();
    save_game(&conn, &GamePatch::from(&game("b", "B", vec![]))).unwrap();
    let custom = GamePageCustom {
        hero: Some("lobby-cover://hero-a-1.png".into()),
        logo: Some("https://cdn2.steamgriddb.com/logo/a.png".into()),
        logo_position: LogoPosition::BottomCenter,
        logo_scale: 0.75,
    };
    put_page_custom(&conn, "a", &custom).unwrap();
    let backup = Backup {
        games: all_games(&conn).unwrap(),
        settings: None,
        emulators: None,
        game_page_custom: Some(all_page_custom(&conn).unwrap()),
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
        launchers: None,
    };
    let text = serde_json::to_string(&backup).unwrap();
    let raw: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        raw["gamePageCustom"],
        serde_json::json!([{ "gameId": "a", "hero": "lobby-cover://hero-a-1.png",
            "logo": "https://cdn2.steamgriddb.com/logo/a.png",
            "logoPosition": "bottom-center", "logoScale": 0.75 }])
    );
    let parsed = crate::validation::backup(&raw).unwrap();

    let fresh = Db::memory().unwrap();
    let mut fresh = fresh.lock();
    save_game(&fresh, &GamePatch::from(&game("b", "B", vec![]))).unwrap();
    put_page_custom(&fresh, "b", &custom_hero("b")).unwrap();
    assert_eq!(restore_backup(&mut fresh, &parsed).unwrap(), 2);
    assert_eq!(page_custom(&fresh, "a").unwrap(), custom);
    assert_eq!(
        page_custom(&fresh, "b").unwrap(),
        custom_hero("b"),
        "games without an entry keep theirs"
    );

    let mut old = raw.clone();
    old.as_object_mut().unwrap().remove("gamePageCustom");
    let parsed = crate::validation::backup(&old).unwrap();
    assert!(parsed.game_page_custom.is_none());
    assert_eq!(restore_backup(&mut conn, &parsed).unwrap(), 2);
    assert_eq!(page_custom(&conn, "a").unwrap(), custom);
    let without = serde_json::to_value(Backup {
        game_page_custom: None,
        game_notes: None,
        ..parsed
    })
    .unwrap();
    assert!(without.get("gamePageCustom").is_none());

    let mut ghost = raw;
    ghost["gamePageCustom"][0]["gameId"] = "ghost".into();
    restore_backup(&mut conn, &crate::validation::backup(&ghost).unwrap()).unwrap();
    assert_eq!(
        page_custom(&conn, "ghost").unwrap(),
        GamePageCustom::default()
    );
}

#[test]
fn scans_keep_uninstalled_games_whose_page_was_customized() {
    let db = Db::memory().unwrap();
    let mut conn = db.lock();
    let kept = game("steam:1", "Kept", vec![route("steam", "1", true)]);
    let plain = game("steam:2", "Plain", vec![route("steam", "2", true)]);
    let other = game("steam:3", "Other", vec![route("steam", "3", true)]);
    upsert_imported_games(&mut conn, &[kept, plain, other.clone()]).unwrap();
    put_page_custom(&conn, "steam:1", &custom_hero("1")).unwrap();
    reconcile_installed_source(&mut conn, "steam-installed", &[other]).unwrap();
    let ids: Vec<String> = all_games(&conn)
        .unwrap()
        .into_iter()
        .map(|g| g.id)
        .collect();
    assert_eq!(ids, ["steam:1", "steam:3"]);
    let g = get_game(&conn, "steam:1").unwrap().unwrap();
    assert_eq!(
        g.routes[0].installed,
        Some(false),
        "kept, marked not installed"
    );
    assert_eq!(page_custom(&conn, "steam:1").unwrap(), custom_hero("1"));
}

#[test]
fn old_emulator_tables_and_backups_still_work() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(&format!(
        "{GAMES_TABLE};
             CREATE TABLE settings(key TEXT PRIMARY KEY,value TEXT NOT NULL);
             CREATE TABLE emulators(id TEXT PRIMARY KEY,name TEXT NOT NULL,executable TEXT NOT NULL,args TEXT NOT NULL,romFolders TEXT NOT NULL,extensions TEXT NOT NULL);
             INSERT INTO emulators VALUES('old','Old','D:\\Emu\\old.exe','{{rom}}','[\"D:\\\\Roms\"]','[\".iso\"]');"
    ))
    .unwrap();
    migrate(&conn, None).unwrap();
    migrate(&conn, None).unwrap();
    let list = emulator_profiles(&conn).unwrap();
    assert_eq!(list.len(), 1);
    let old = &list[0];
    assert_eq!((old.enabled, old.source.as_str()), (true, "manual"));
    assert!(old.systems.is_empty() && old.detected_as.is_none());
    assert_eq!(old.rom_folders, [r"D:\Roms"]);
    for table in [
        "library_roots",
        "scan_review",
        "scan_ignore",
        "local_exe_choice",
    ] {
        let n: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?",
                [table],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1, "{table}");
    }

    let raw = serde_json::json!({ "games": [], "emulators": [
        { "id": "dolphin", "name": "Dolphin", "executable": "C:\\Emu\\Dolphin.exe", "args": "-e {rom}", "romFolders": [], "extensions": [".iso"] }
    ]});
    let parsed = crate::validation::backup(&raw).unwrap();
    let mut conn = conn;
    restore_backup(&mut conn, &parsed).unwrap();
    let restored = emulator_profile(&conn, "dolphin").unwrap().unwrap();
    assert!(restored.enabled && restored.systems.is_empty());
    let mut p = restored.clone();
    p.systems = vec!["gc".into(), "wii".into()];
    p.enabled = false;
    p.source = "discovered".into();
    p.detected_as = Some("dolphin".into());
    let text = serde_json::to_value(Backup {
        games: vec![],
        settings: None,
        emulators: Some(vec![p.clone()]),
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
        launchers: None,
    })
    .unwrap();
    let parsed = crate::validation::backup(&text).unwrap();
    restore_backup(&mut conn, &parsed).unwrap();
    let back = emulator_profile(&conn, "dolphin").unwrap().unwrap();
    assert_eq!(
        (
            back.systems.clone(),
            back.enabled,
            back.source.as_str(),
            back.detected_as.as_deref()
        ),
        (p.systems, false, "discovered", Some("dolphin"))
    );
    let bad = serde_json::json!({ "games": [], "emulators": [
        { "id": "x", "name": "X", "executable": "x.exe", "args": "", "romFolders": [], "extensions": [], "systems": ["ps9"] }
    ]});
    assert!(crate::validation::backup(&bad).is_err());
}

#[test]
fn routes_keep_their_emulator_choice_through_imports() {
    let db = Db::memory().unwrap();
    let mut conn = db.lock();
    let rom = |emulator: Option<&str>| GameRoute {
        source_id: "rom".into(),
        store: "Emulator".into(),
        app_id: Some(r"d:\roms\gba\a.gba".into()),
        launch_target: r"D:\Roms\GBA\a.gba".into(),
        installed: Some(true),
        emulator_id: emulator.map(Into::into),
        system: Some("gba".into()),
        ..Default::default()
    };
    let g = |id: &str, r| Game {
        id: id.into(),
        title: "A".into(),
        store: "Emulator".into(),
        routes: vec![r],
        ..Default::default()
    };
    upsert_imported_games(&mut conn, &[g("rom:1", rom(Some("chosen")))]).unwrap();
    upsert_imported_games(&mut conn, &[g("rom:2", rom(Some("default")))]).unwrap();
    let games = all_games(&conn).unwrap();
    assert_eq!(games.len(), 1);
    assert_eq!(games[0].routes[0].emulator_id.as_deref(), Some("chosen"));
    let value = serde_json::to_value(&games[0]).unwrap();
    assert_eq!(value["routes"][0]["emulatorId"], "chosen");
    assert!(crate::validation::game_patch(&value).is_ok());
    let mut bad = value.clone();
    bad["routes"][0]["system"] = "ps9".into();
    assert!(crate::validation::game_patch(&bad).is_err());
}
