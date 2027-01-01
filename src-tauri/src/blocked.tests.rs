use super::*;
use crate::accounts::apply::{apply_account, FetchOutcome, OwnedGame};
use crate::accounts::AccountStore;
use crate::types::{Backup, GamePatch};
use crate::{links, validation};
use serde_json::json;

fn ps_game(id: &str, title: &str) -> OwnedGame {
    OwnedGame {
        store_id: id.into(),
        title: title.into(),
        launch: None,
        playtime_seconds: None,
        last_played_ms: None,
    }
}

fn ps_list(
    games: &[(&str, &str)],
) -> std::result::Result<FetchOutcome, crate::accounts::http::FetchError> {
    let games: Vec<OwnedGame> = games.iter().map(|(id, t)| ps_game(id, t)).collect();
    Ok(FetchOutcome {
        owned_ids: games.iter().map(|g| g.store_id.clone()).collect(),
        games,
        complete: true,
        playtime_checked: HashSet::new(),
    })
}

fn sync_ps(conn: &mut Connection, games: &[(&str, &str)], now: i64) -> String {
    let status =
        apply_account(conn, AccountStore::Playstation, &ps_list(games), now, None).unwrap();
    assert!(status.ok, "{}", status.message);
    status.message
}

fn ps_ids(conn: &Connection) -> Vec<String> {
    crate::accounts::load_account(conn, AccountStore::Playstation)
        .unwrap()
        .sync
        .unwrap_or_default()
        .ids
}

fn steam_game(app_id: &str, title: &str) -> Game {
    crate::steam_owned::owned_game(&crate::steam_owned::OwnedApp {
        app_id: app_id.into(),
        name: title.into(),
    })
}

fn local_game(id: &str, title: &str) -> Game {
    Game {
        id: id.into(),
        title: title.into(),
        store: "Local".into(),
        routes: vec![GameRoute {
            source_id: crate::local::LOCAL_SOURCE.into(),
            store: "Local".into(),
            launch_target: format!("C:\\Games\\{title}\\game.exe"),
            installed: Some(true),
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn has(conn: &Connection, id: &str) -> bool {
    db::get_game(conn, id).unwrap().is_some()
}

fn route(source: &str, app_id: Option<&str>, target: &str) -> GameRoute {
    GameRoute {
        source_id: source.into(),
        store: "Store".into(),
        app_id: app_id.map(str::to_owned),
        launch_target: target.into(),
        ..Default::default()
    }
}

fn blockable(route: &GameRoute) -> bool {
    key(route).is_some()
}

#[test]
fn only_entries_a_sync_or_scan_can_bring_back_are_blockable() {
    for source in [
        "steam",
        "epic",
        "gog-galaxy",
        "playstation-account",
        "xbox-appx",
        "ea-registry",
    ] {
        assert!(blockable(&route(source, Some("1"), "x://1")), "{source}");
    }
    for source in [
        "local",
        "rom",
        "custom",
        "Custom",
        "launcher:abc",
        "custom:x",
        "",
    ] {
        assert!(!blockable(&route(source, Some("1"), "x://1")), "{source}");
    }
    assert!(!blockable(&route("steam", None, "")));
    assert_eq!(
        key(&route("Steam", Some("AbC"), "steam://run/1")),
        Some(("steam".into(), "abc".into()))
    );
    let no_id = route("epic", None, "com.epicgames.launcher://Apps/Fn");
    assert_eq!(
        identity(&key(&no_id).unwrap().0, &key(&no_id).unwrap().1),
        db::route_identity(&no_id)
    );
}

#[test]
fn a_blocked_playstation_entry_stays_away_and_other_games_still_come() {
    let database = db::Db::memory().unwrap();
    let mut conn = database.lock();
    assert_eq!(
        sync_ps(&mut conn, &[("yt", "YouTube"), ("gow", "God of War")], 1000),
        "2 games on PlayStation · 2 added"
    );
    remove_game(&conn, "playstation:yt", true, 2000).unwrap();
    let listed = list(&conn).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(
        (
            listed[0].store.as_str(),
            listed[0].store_id.as_str(),
            listed[0].title.as_str()
        ),
        ("playstation-account", "yt", "YouTube")
    );
    assert_eq!(listed[0].store_name, "PlayStation");
    assert_eq!(listed[0].blocked_at, 2000);

    let message = sync_ps(
        &mut conn,
        &[
            ("yt", "YouTube"),
            ("gow", "God of War"),
            ("tlou", "The Last of Us"),
        ],
        3000,
    );
    assert_eq!(message, "3 games on PlayStation · 1 added");
    assert!(!has(&conn, "playstation:yt"));
    assert!(has(&conn, "playstation:tlou") && has(&conn, "playstation:gow"));
    let message = sync_ps(&mut conn, &[("yt", "YouTube"), ("gow", "God of War")], 4000);
    assert_eq!(message, "2 games on PlayStation · 0 added");
    assert!(!has(&conn, "playstation:yt"));

    assert!(allow(&conn, "playstation-account", "yt").unwrap());
    assert!(list(&conn).unwrap().is_empty());
    assert_eq!(
        sync_ps(&mut conn, &[("yt", "YouTube"), ("gow", "God of War")], 5000),
        "2 games on PlayStation · 1 added"
    );
    assert!(has(&conn, "playstation:yt"));
}

#[test]
fn blocked_entries_are_not_counted_in_the_sync_ids() {
    let database = db::Db::memory().unwrap();
    let mut conn = database.lock();
    sync_ps(&mut conn, &[("gow", "God of War")], 1000);
    db::save_game(
        &conn,
        &GamePatch::from(&Game {
            id: "seed".into(),
            title: "Seed".into(),
            routes: vec![route(
                "playstation-account",
                Some("music"),
                "owned-only:playstation:music",
            )],
            ..Default::default()
        }),
    )
    .unwrap();
    remove_game(&conn, "seed", true, 1500).unwrap();
    sync_ps(
        &mut conn,
        &[("gow", "God of War"), ("music", "Music")],
        2000,
    );
    assert_eq!(ps_ids(&conn), ["gow"]);
    assert!(!has(&conn, "playstation:music"));
}

#[test]
fn removing_without_blocking_behaves_as_before() {
    let database = db::Db::memory().unwrap();
    let mut conn = database.lock();
    sync_ps(&mut conn, &[("yt", "YouTube")], 1000);
    let games = remove_game(&conn, "playstation:yt", false, 2000).unwrap();
    assert!(games.is_empty());
    assert!(list(&conn).unwrap().is_empty());
    sync_ps(&mut conn, &[("yt", "YouTube")], 3000);
    assert!(
        has(&conn, "playstation:yt"),
        "a removed game comes back unless blocked"
    );
}

#[test]
fn store_scans_and_the_steam_owned_import_leave_blocked_entries_out() {
    let database = db::Db::memory().unwrap();
    let mut conn = database.lock();
    db::upsert_imported_games(
        &mut conn,
        &[steam_game("10", "Ten"), steam_game("20", "Twenty")],
    )
    .unwrap();
    remove_game(&conn, "steam:10", true, 1).unwrap();

    db::upsert_imported_games(
        &mut conn,
        &[steam_game("10", "Ten"), steam_game("30", "Thirty")],
    )
    .unwrap();
    assert!(!has(&conn, "steam:10"));
    assert!(has(&conn, "steam:30"));

    let apps: Vec<crate::steam_owned::OwnedApp> = ["10", "20", "40"]
        .iter()
        .map(|id| crate::steam_owned::OwnedApp {
            app_id: id.to_string(),
            name: format!("Game {id}"),
        })
        .collect();
    let owned = crate::steam_owned::OwnedList {
        ids: apps.iter().map(|a| a.app_id.clone()).collect(),
        apps,
        ..Default::default()
    };
    let status = crate::steam_owned::apply(&mut conn, &Ok(owned), 5000).unwrap();
    assert!(status.ok, "{}", status.message);
    assert_eq!(status.message, "3 owned games on Steam · 2 not installed");
    assert!(!has(&conn, "steam:10"));
    assert!(has(&conn, "steam:40"));
    let state = crate::steam_owned::load_import_state(&conn).unwrap();
    assert!(!state.app_ids.contains(&"10".to_string()));
}

#[test]
fn scan_filtering_keeps_entries_the_library_still_has() {
    let keys = Blocks {
        blocked: ["steam:10".to_string()].into(),
        present: HashSet::new(),
    };
    let mut two = steam_game("10", "Ten");
    two.routes.push(route(
        "epic",
        Some("ten"),
        "com.epicgames.launcher://apps/ten",
    ));
    let kept = without_blocked(
        &[steam_game("10", "Ten"), two, steam_game("20", "Twenty")],
        &keys,
    );
    assert_eq!(kept.len(), 2);
    assert_eq!(kept[0].routes.len(), 1);
    assert_eq!(kept[0].routes[0].source_id, "epic");
    assert_eq!(kept[1].id, "steam:20");

    let database = db::Db::memory().unwrap();
    let mut conn = database.lock();
    db::upsert_imported_games(&mut conn, &[steam_game("10", "Ten")]).unwrap();
    block_routes(&conn, "Ten", &steam_game("10", "Ten").routes, 1).unwrap();
    assert!(
        !Blocks::load(&conn)
            .unwrap()
            .covers("Ten", &steam_game("10", "Ten").routes[0]),
        "the library has it"
    );
    let mut update = steam_game("10", "Ten");
    update.routes[0].installed = Some(true);
    db::upsert_imported_games(&mut conn, &[update]).unwrap();
    let game = db::get_game(&conn, "steam:10").unwrap().unwrap();
    assert_eq!(
        game.routes[0].installed,
        Some(true),
        "still updated as before"
    );
    assert_eq!(lift_present(&conn).unwrap(), 1);
    assert!(list(&conn).unwrap().is_empty());
}

fn store_game(id: &str, title: &str, store: &str, source: &str, app_id: Option<&str>) -> Game {
    Game {
        id: id.into(),
        title: title.into(),
        store: store.into(),
        routes: vec![GameRoute {
            store: store.into(),
            ..route(source, app_id, "goggalaxy://openGameView/5")
        }],
        ..Default::default()
    }
}

fn sync_store(conn: &mut Connection, store: AccountStore, games: &[(&str, &str)], now: i64) {
    let status = apply_account(conn, store, &ps_list(games), now, None).unwrap();
    assert!(status.ok, "{}", status.message);
}

#[test]
fn a_blocked_gog_game_does_not_return_through_its_other_list() {
    for from_account in [true, false] {
        let database = db::Db::memory().unwrap();
        let mut conn = database.lock();
        let galaxy = [
            store_game("gog:5", "Five", "GOG", "gog-galaxy", Some("5")),
            store_game("gog:6", "Six", "GOG", "gog-galaxy", Some("6")),
        ];
        if from_account {
            sync_store(&mut conn, AccountStore::Gog, &[("5", "Five")], 1000);
        } else {
            db::upsert_imported_games(&mut conn, &galaxy[..1]).unwrap();
        }
        remove_game(&conn, "gog:5", true, 2000).unwrap();
        sync_store(
            &mut conn,
            AccountStore::Gog,
            &[("5", "Five"), ("7", "Five")],
            3000,
        );
        db::upsert_imported_games(&mut conn, &galaxy).unwrap();
        assert!(!has(&conn, "gog:5"), "from_account: {from_account}");
        assert!(has(&conn, "gog:6"));
        assert!(has(&conn, "gog:7"), "same title, other GOG game");

        let entry = list(&conn).unwrap().remove(0);
        assert!(allow(&conn, &entry.store, &entry.store_id).unwrap());
        db::upsert_imported_games(&mut conn, &galaxy).unwrap();
        assert!(has(&conn, "gog:5"));
    }
}

#[test]
fn a_blocked_battlenet_game_is_recognized_without_a_shared_id() {
    let database = db::Db::memory().unwrap();
    let mut conn = database.lock();
    let installed = store_game(
        "battlenet-registry:d4",
        "Diablo IV",
        "Battle.net",
        "battlenet-registry",
        None,
    );
    db::upsert_imported_games(&mut conn, std::slice::from_ref(&installed)).unwrap();
    remove_game(&conn, &installed.id, true, 2000).unwrap();
    sync_store(
        &mut conn,
        AccountStore::Battlenet,
        &[("Fen", "Diablo IV"), ("Pro", "Overwatch")],
        3000,
    );
    assert!(!has(&conn, "battlenet:Fen"));
    assert!(has(&conn, "battlenet:Pro"));
    db::upsert_imported_games(&mut conn, &[steam_game("10", "Diablo IV")]).unwrap();
    assert!(has(&conn, "steam:10"), "the same title in another store");
}

#[test]
fn a_blocked_playstation_entry_stays_away_under_its_other_id() {
    let database = db::Db::memory().unwrap();
    let mut conn = database.lock();
    sync_ps(
        &mut conn,
        &[("concept-1", "YouTube"), ("concept-2", "Hades")],
        1000,
    );
    remove_game(&conn, "playstation:concept-1", true, 2000).unwrap();
    sync_ps(
        &mut conn,
        &[("title-PPSA1_00", "YouTube"), ("concept-2", "Hades")],
        3000,
    );
    assert!(!has(&conn, "playstation:title-PPSA1_00"));

    block_routes(
        &conn,
        "YouTube",
        &[GameRoute {
            store: "PlayStation".into(),
            ..route("playstation-account", Some("title-ppsa1_00"), "x")
        }],
        3500,
    )
    .unwrap();
    assert_eq!(list(&conn).unwrap().len(), 2);
    assert!(allow(&conn, "playstation-account", "concept-1").unwrap());
    assert!(
        list(&conn).unwrap().is_empty(),
        "no second block is left behind"
    );
    sync_ps(&mut conn, &[("title-PPSA1_00", "YouTube")], 4000);
    assert!(has(&conn, "playstation:title-PPSA1_00"));
}

#[test]
fn removing_a_duplicate_keeps_the_one_you_kept_up_to_date() {
    let database = db::Db::memory().unwrap();
    let mut conn = database.lock();
    sync_ps(&mut conn, &[("concept-1", "Ten")], 1000);
    db::save_game(
        &conn,
        &GamePatch::from(&store_game(
            "playstation:title-2",
            "Ten",
            "PlayStation",
            "playstation-account",
            Some("title-2"),
        )),
    )
    .unwrap();
    remove_game(&conn, "playstation:title-2", true, 2000).unwrap();
    let blocks = Blocks::load(&conn).unwrap();
    let kept = db::get_game(&conn, "playstation:concept-1")
        .unwrap()
        .unwrap();
    assert!(!blocks.covers("Ten", &kept.routes[0]));
    sync_ps(&mut conn, &[("concept-1", "Ten"), ("title-2", "Ten")], 3000);
    assert_eq!(db::all_games(&conn).unwrap().len(), 1);
}

#[test]
fn a_linked_game_blocks_each_store_entry_but_not_its_own_folder() {
    let database = db::Db::memory().unwrap();
    let mut conn = database.lock();
    db::upsert_imported_games(&mut conn, &[steam_game("10", "Ten")]).unwrap();
    sync_ps(&mut conn, &[("ten", "Ten")], 1000);
    db::save_game(&conn, &GamePatch::from(&local_game("local:ten", "Ten"))).unwrap();
    let ids = vec![
        "steam:10".to_string(),
        "playstation:ten".to_string(),
        "local:ten".to_string(),
    ];
    links::link(&mut conn, &ids, None).unwrap();
    let all = db::all_games(&conn).unwrap();
    assert_eq!(all.len(), 1);
    let linked = all[0].clone();
    assert_eq!(linked.routes.len(), 3);

    remove_game(&conn, &linked.id, true, 2000).unwrap();
    let mut stores: Vec<String> = list(&conn).unwrap().into_iter().map(|b| b.store).collect();
    stores.sort();
    assert_eq!(stores, ["playstation-account", "steam"]);

    db::upsert_imported_games(
        &mut conn,
        &[steam_game("10", "Ten"), local_game("local:ten", "Ten")],
    )
    .unwrap();
    sync_ps(&mut conn, &[("ten", "Ten")], 3000);
    let left = db::all_games(&conn).unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].routes[0].source_id, "local");
}

#[test]
fn linking_and_unlinking_are_unaffected() {
    let database = db::Db::memory().unwrap();
    let mut conn = database.lock();
    db::upsert_imported_games(
        &mut conn,
        &[steam_game("10", "Ten"), steam_game("20", "Twenty")],
    )
    .unwrap();
    block_routes(&conn, "Other", &steam_game("99", "Other").routes, 1).unwrap();
    let ids = vec!["steam:10".to_string(), "steam:20".to_string()];
    links::link(&mut conn, &ids, None).unwrap();
    let game = db::all_games(&conn).unwrap().remove(0);
    let index = game
        .routes
        .iter()
        .position(|r| r.app_id.as_deref() == Some("20"))
        .unwrap();
    let route = links::RouteRef {
        index,
        source_id: "steam".into(),
        launch_target: game.routes[index].launch_target.clone(),
    };
    links::unlink(&mut conn, &game.id, &route).unwrap();
    assert_eq!(db::all_games(&conn).unwrap().len(), 2);
    assert_eq!(list(&conn).unwrap().len(), 1);
}

#[test]
fn a_block_survives_a_restart_and_a_repair() {
    let dir = std::env::temp_dir().join(format!("game-lobby-blocked-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("library.sqlite");
    {
        let database = db::Db::open(&file).unwrap();
        let mut conn = database.lock();
        sync_ps(&mut conn, &[("yt", "YouTube")], 1000);
        remove_game(&conn, "playstation:yt", true, 2000).unwrap();
    }
    {
        let database = db::Db::open(&file).unwrap();
        let mut conn = database.lock();
        assert_eq!(list(&conn).unwrap().len(), 1);
        sync_ps(&mut conn, &[("yt", "YouTube")], 3000);
        db::upsert_imported_games(&mut conn, &[steam_game("1", "One")]).unwrap();
        assert!(!has(&conn, "playstation:yt"));
        assert!(has(&conn, "steam:1"));
    }
    let dest = dir.join("repaired.sqlite");
    let options = crate::dbrepair::RepairOptions {
        drop_caches: true,
        ..Default::default()
    };
    let report = crate::dbrepair::repair_library(&file, &dest, &options).unwrap();
    assert!(report.healthy());
    let repaired = Connection::open(&dest).unwrap();
    assert_eq!(
        list(&repaired).unwrap().len(),
        1,
        "the list is user data, not a cache"
    );
    drop(repaired);
    let _ = std::fs::remove_dir_all(&dir);
}

fn backup_json(conn: &Connection) -> Value {
    let backup = Backup {
        games: db::all_games(conn).unwrap(),
        blocked_games: Some(export_backup(conn).unwrap()).filter(|e| !e.is_empty()),
        ..validation::backup(&json!({ "games": [] })).unwrap()
    };
    serde_json::to_value(&backup).unwrap()
}

#[test]
fn backups_carry_the_list_and_a_restored_game_lifts_its_block() {
    let source = db::Db::memory().unwrap();
    let mut conn = source.lock();
    sync_ps(&mut conn, &[("yt", "YouTube"), ("gow", "God of War")], 1000);
    remove_game(&conn, "playstation:yt", true, 2000).unwrap();
    block_routes(
        &conn,
        "God of War",
        &db::get_game(&conn, "playstation:gow")
            .unwrap()
            .unwrap()
            .routes,
        2500,
    )
    .unwrap();
    let raw = backup_json(&conn);
    assert_eq!(raw["blockedGames"].as_array().unwrap().len(), 2);
    let parsed = validation::backup(&raw).unwrap();

    let target = db::Db::memory().unwrap();
    let mut restored = target.lock();
    db::restore_backup(&mut restored, &parsed).unwrap();
    let listed = list(&restored).unwrap();
    assert_eq!(
        listed.len(),
        1,
        "God of War is in the library, so its block is lifted"
    );
    assert_eq!(listed[0].store_id, "yt");
    assert_eq!(listed[0].blocked_at, 2000);
    sync_ps(
        &mut restored,
        &[("yt", "YouTube"), ("gow", "God of War")],
        3000,
    );
    assert!(!has(&restored, "playstation:yt"));

    let old = validation::backup(&json!({ "games": [] })).unwrap();
    assert!(old.blocked_games.is_none());
    db::restore_backup(&mut restored, &old).unwrap();
    assert_eq!(
        list(&restored).unwrap().len(),
        1,
        "an old backup keeps the list"
    );
}

#[test]
fn hostile_backup_entries_are_refused() {
    let good = json!({ "store": "steam", "storeId": "10", "storeName": "Steam", "title": "Ten", "blockedAt": 1 });
    assert!(validation::backup(&json!({ "games": [], "blockedGames": [good] })).is_ok());
    let with = |field: &str, value: Value| {
        let mut entry = good.clone();
        entry[field] = value;
        entry
    };
    let mut bad = vec![
        json!({ "store": "steam" }),
        json!({ "a": 1 }),
        with("extra", json!(1)),
        with("store", json!("local")),
        with("store", json!("rom")),
        with("store", json!("custom")),
        with("store", json!("launcher:x")),
        with("store", json!("Steam")),
        with("store", json!("")),
        with("store", json!("s".repeat(65))),
        with("storeId", json!("")),
        with("storeId", json!("ABC")),
        with("storeId", json!("a\u{0}b")),
        with("storeId", json!("x".repeat(MAX_STORE_ID_CHARS + 1))),
        with("title", json!("t".repeat(MAX_TITLE_CHARS + 1))),
        with("title", json!("a\nb")),
        with("storeName", json!("n".repeat(MAX_STORE_NAME_CHARS + 1))),
        with("blockedAt", json!(-1)),
        with("blockedAt", json!("1")),
    ];
    for entry in bad.drain(..) {
        let backup = json!({ "games": [], "blockedGames": [entry] });
        assert!(validation::backup(&backup).is_err(), "{backup}");
    }
    assert!(validation::backup(&json!({ "games": [], "blockedGames": { "a": 1 } })).is_err());
    let many: Vec<Value> = (0..=MAX_ENTRIES).map(|_| good.clone()).collect();
    assert!(validation::backup(&json!({ "games": [], "blockedGames": many })).is_err());
}

#[test]
fn what_is_blocked_can_always_be_restored_from_a_backup() {
    let database = db::Db::memory().unwrap();
    let conn = database.lock();
    let mut routes = vec![route("steam", Some("10"), "steam://run/10")];
    routes[0].store = "Ste\tam".into();
    routes.push(route("epic", None, &"x".repeat(MAX_STORE_ID_CHARS + 1)));
    routes.push(route("gog-galaxy", Some("a\u{7}b"), "goggalaxy://x"));
    assert_eq!(block_routes(&conn, "Line\nbreak", &routes, 1).unwrap(), 1);
    let entries = export_backup(&conn).unwrap();
    assert_eq!(entries[0].title, "Line break");
    assert_eq!(entries[0].store_name, "Ste am");
    let backup = json!({ "games": [], "blockedGames": serde_json::to_value(&entries).unwrap() });
    assert_eq!(
        validation::backup(&backup).unwrap().blocked_games.unwrap(),
        entries
    );
}

#[test]
fn the_table_is_added_safely_to_an_existing_library() {
    let database = db::Db::memory().unwrap();
    let conn = database.lock();
    block_routes(&conn, "Ten", &steam_game("10", "Ten").routes, 1).unwrap();
    migrate(&conn).unwrap();
    crate::db::create_schema(&conn).unwrap();
    assert_eq!(list(&conn).unwrap().len(), 1);
}
