use super::*;
use crate::types::{Backup, Game, GamePatch, GameRoute};
use crate::{db, links, validation};
use serde_json::json;

fn route(source: &str, store: &str, target: &str) -> GameRoute {
    GameRoute {
        source_id: source.into(),
        store: store.into(),
        launch_target: target.into(),
        installed: Some(true),
        ..Default::default()
    }
}

fn add_game(conn: &Connection, id: &str, store: &str, target: &str) {
    let game = Game {
        id: id.into(),
        title: format!("Game {id}"),
        store: store.into(),
        routes: vec![route(&store.to_lowercase(), store, target)],
        ..Default::default()
    };
    db::save_game(conn, &GamePatch::from(&game)).unwrap();
}

fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn members(conn: &Connection, id: &str) -> Vec<String> {
    let mut ids = list(conn)
        .unwrap()
        .into_iter()
        .find(|c| c.id == id)
        .unwrap()
        .game_ids;
    ids.sort();
    ids
}

fn memberships(conn: &Connection, game: &str) -> Vec<String> {
    let mut names: Vec<String> = list(conn)
        .unwrap()
        .into_iter()
        .filter(|c| c.game_ids.iter().any(|g| g == game))
        .map(|c| c.name)
        .collect();
    names.sort();
    names
}

#[test]
fn names_are_trimmed_and_checked() {
    assert_eq!(clean_name("  Co-op night  ").unwrap(), "Co-op night");
    assert_eq!(
        clean_name("Spiele für Kinder ").unwrap(),
        "Spiele für Kinder"
    );
    assert_eq!(
        clean_name(&"x".repeat(MAX_NAME_CHARS)).unwrap().len(),
        MAX_NAME_CHARS
    );
    for bad in [
        "",
        "   ",
        &"x".repeat(MAX_NAME_CHARS + 1),
        "two\nlines",
        "tab\there",
        "nul\0byte",
        "bell\u{7}",
        "flip\u{202e}text",
        "zero\u{200e}width",
        "bom\u{feff}x",
    ] {
        assert!(clean_name(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn names_are_unique_whatever_the_case() {
    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    let favourites = create(&conn, "Favourites").unwrap();
    assert!(create(&conn, "favourites").is_err());
    assert!(create(&conn, " FAVOURITES ").is_err());
    let school = create(&conn, "École").unwrap();
    assert!(create(&conn, "école").is_err(), "not only ASCII letters");
    assert!(rename(&conn, &school, "FAVOURITES").is_err());
    rename(&conn, &school, "ÉCOLE").unwrap();
    rename(&conn, &favourites, "favourites").unwrap();
    let names: Vec<String> = list(&conn).unwrap().into_iter().map(|c| c.name).collect();
    assert_eq!(names, ["favourites", "ÉCOLE"]);
    assert!(rename(&conn, "collection:missing", "Anything").is_err());
    assert!(rename(&conn, &school, "").is_err());
}

#[test]
fn there_is_a_limit_on_collections() {
    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    for i in 0..MAX_COLLECTIONS {
        create(&conn, &format!("Collection {i}")).unwrap();
    }
    let error = create(&conn, "One too many").unwrap_err().to_string();
    assert!(error.contains("at most"), "{error}");
    assert_eq!(list(&conn).unwrap().len(), MAX_COLLECTIONS);
}

#[test]
fn a_game_can_be_in_several_collections_and_its_set_can_be_replaced() {
    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    add_game(&conn, "a", "Steam", "steam://run/1");
    add_game(&conn, "b", "GOG", "goggalaxy://openGameView/2");
    let co_op = create(&conn, "Co-op").unwrap();
    let short = create(&conn, "Short").unwrap();
    set_for_game(&conn, "a", &[co_op.clone(), short.clone()]).unwrap();
    set_for_game(&conn, "b", std::slice::from_ref(&short)).unwrap();
    assert_eq!(memberships(&conn, "a"), ["Co-op", "Short"]);
    assert_eq!(members(&conn, &short), ["a", "b"]);
    set_for_game(&conn, "a", &[co_op.clone(), co_op.clone()]).unwrap();
    assert_eq!(memberships(&conn, "a"), ["Co-op"]);
    assert_eq!(members(&conn, &short), ["b"]);
    set_for_game(&conn, "a", &[]).unwrap();
    assert!(memberships(&conn, "a").is_empty());
    assert!(set_for_game(&conn, "a", &ids(&["collection:nope"])).is_err());
    assert!(set_for_game(&conn, "ghost", std::slice::from_ref(&co_op)).is_err());
    assert_eq!(
        members(&conn, &short),
        ["b"],
        "a refused change leaves everything as it was"
    );
}

#[test]
fn deleting_a_collection_leaves_the_games_alone() {
    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    add_game(&conn, "a", "Steam", "steam://run/1");
    let one = create(&conn, "One").unwrap();
    let two = create(&conn, "Two").unwrap();
    set_for_game(&conn, "a", &[one.clone(), two.clone()]).unwrap();
    delete(&conn, &one).unwrap();
    assert_eq!(memberships(&conn, "a"), ["Two"]);
    assert!(db::get_game(&conn, "a").unwrap().is_some());
    assert!(delete(&conn, &one).is_err());
    let left: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM collection_games WHERE collectionId=?",
            [&one],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(left, 0);
}

#[test]
fn removing_a_game_takes_it_out_of_its_collections() {
    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    add_game(&conn, "a", "Steam", "steam://run/1");
    add_game(&conn, "b", "GOG", "goggalaxy://openGameView/2");
    let id = create(&conn, "Mine").unwrap();
    set_for_game(&conn, "a", std::slice::from_ref(&id)).unwrap();
    set_for_game(&conn, "b", std::slice::from_ref(&id)).unwrap();
    db::remove_game(&conn, "a").unwrap();
    assert_eq!(members(&conn, &id), ["b"]);
}

#[test]
fn collection_membership_counts_as_a_customised_game() {
    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    add_game(&conn, "plain", "Steam", "steam://run/1");
    add_game(&conn, "grouped", "GOG", "goggalaxy://openGameView/2");
    let id = create(&conn, "Mine").unwrap();
    set_for_game(&conn, "grouped", &[id]).unwrap();
    let flags: std::collections::HashMap<String, bool> = db::games_with_user_data(&conn)
        .unwrap()
        .into_iter()
        .map(|(game, user)| (game.id, user))
        .collect();
    assert!(!flags["plain"]);
    assert!(flags["grouped"]);
}

fn linkable(conn: &mut Connection) {
    add_game(conn, "a", "Steam", "steam://run/10");
    add_game(
        conn,
        "b",
        "Epic Games",
        "com.epicgames.launcher://apps/x?action=launch",
    );
}

#[test]
fn linking_joins_the_collections_of_both_games() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    linkable(&mut conn);
    let shared = create(&conn, "Shared").unwrap();
    let only_a = create(&conn, "Only a").unwrap();
    let only_b = create(&conn, "Only b").unwrap();
    set_for_game(&conn, "a", &[shared.clone(), only_a]).unwrap();
    set_for_game(&conn, "b", &[shared.clone(), only_b]).unwrap();
    links::link(&mut conn, &ids(&["a", "b"]), None).unwrap();
    let kept = db::all_games(&conn).unwrap();
    assert_eq!(kept.len(), 1);
    let id = kept[0].id.clone();
    assert_eq!(memberships(&conn, &id), ["Only a", "Only b", "Shared"]);
    assert_eq!(members(&conn, &shared), [id]);
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM collection_games", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(
        rows, 3,
        "nothing is left behind for the game that went away"
    );
}

#[test]
fn unlinking_keeps_both_games_in_the_collections_they_were_in() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    linkable(&mut conn);
    let one = create(&conn, "One").unwrap();
    let two = create(&conn, "Two").unwrap();
    set_for_game(&conn, "a", &[one]).unwrap();
    set_for_game(&conn, "b", &[two]).unwrap();
    links::link(&mut conn, &ids(&["a", "b"]), None).unwrap();
    let kept = db::all_games(&conn).unwrap().remove(0);
    let epic = kept
        .routes
        .iter()
        .position(|r| r.source_id == "epic games")
        .unwrap();
    let route = links::RouteRef {
        index: epic,
        source_id: kept.routes[epic].source_id.clone(),
        launch_target: kept.routes[epic].launch_target.clone(),
    };
    let split = links::unlink(&mut conn, &kept.id, &route).unwrap();
    assert_ne!(split, kept.id);
    assert_eq!(memberships(&conn, &kept.id), ["One", "Two"]);
    assert_eq!(memberships(&conn, &split), ["One", "Two"]);
}

fn backup_json(conn: &Connection) -> serde_json::Value {
    let backup = Backup {
        games: db::all_games(conn).unwrap(),
        settings: None,
        emulators: None,
        game_page_custom: None,
        game_notes: None,
        game_added: None,
        play_sessions: None,
        launchers: None,
        game_links: None,
        collections: Some(export_backup(conn).unwrap()),
        backlog: None,
        reviews: None,
        beat_times: None,
        game_achievement_sources: None,
        retro_matches: None,
        blocked_games: None,
    };
    serde_json::to_value(&backup).unwrap()
}

#[test]
fn collections_survive_a_backup_and_skip_games_that_are_gone() {
    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    add_game(&conn, "a", "Steam", "steam://run/1");
    add_game(&conn, "b", "GOG", "goggalaxy://openGameView/2");
    let co_op = create(&conn, "Co-op").unwrap();
    create(&conn, "Empty for now").unwrap();
    set_for_game(&conn, "a", std::slice::from_ref(&co_op)).unwrap();
    set_for_game(&conn, "b", &[co_op]).unwrap();
    let mut json = backup_json(&conn);
    assert_eq!(json["collections"].as_array().unwrap().len(), 2);
    json["collections"][0]["gameIds"]
        .as_array_mut()
        .unwrap()
        .push("not-in-this-library".into());
    let parsed = validation::backup(&json).unwrap();

    let other = db::Db::memory().unwrap();
    let mut fresh = other.lock();
    db::restore_backup(&mut fresh, &parsed).unwrap();
    let restored = list(&fresh).unwrap();
    assert_eq!(restored.len(), 2);
    let co_op = restored.iter().find(|c| c.name == "Co-op").unwrap();
    let mut game_ids = co_op.game_ids.clone();
    game_ids.sort();
    assert_eq!(game_ids, ["a", "b"], "the unknown game was skipped");
    assert!(restored.iter().any(|c| c.name == "Empty for now"));

    db::restore_backup(&mut fresh, &parsed).unwrap();
    assert_eq!(
        list(&fresh).unwrap().len(),
        2,
        "importing twice changes nothing"
    );
}

#[test]
fn an_import_merges_with_collections_of_the_same_name() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    add_game(&conn, "a", "Steam", "steam://run/1");
    add_game(&conn, "b", "GOG", "goggalaxy://openGameView/2");
    let id = create(&conn, "Co-op").unwrap();
    set_for_game(&conn, "a", std::slice::from_ref(&id)).unwrap();
    let mut json = backup_json(&conn);
    json["collections"] = json!([{ "name": "CO-OP", "gameIds": ["b"] }]);
    let parsed = validation::backup(&json).unwrap();
    db::restore_backup(&mut conn, &parsed).unwrap();
    let all = list(&conn).unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].name, "Co-op", "the existing name is kept");
    assert_eq!(members(&conn, &id), ["a", "b"]);
}

#[test]
fn old_backups_without_collections_still_import() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    add_game(&conn, "a", "Steam", "steam://run/1");
    let id = create(&conn, "Mine").unwrap();
    set_for_game(&conn, "a", std::slice::from_ref(&id)).unwrap();
    let mut json = backup_json(&conn);
    json.as_object_mut().unwrap().remove("collections");
    let parsed = validation::backup(&json).unwrap();
    assert!(parsed.collections.is_none());
    db::restore_backup(&mut conn, &parsed).unwrap();
    assert_eq!(
        members(&conn, &id),
        ["a"],
        "an old backup does not touch collections"
    );
}

#[test]
fn a_backup_with_bad_collections_is_refused() {
    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    add_game(&conn, "a", "Steam", "steam://run/1");
    let base = backup_json(&conn);
    let many: Vec<_> = (0..=MAX_COLLECTIONS)
        .map(|i| json!({ "name": format!("C{i}"), "gameIds": [] }))
        .collect();
    for bad in [
        json!("text"),
        json!({}),
        json!([5]),
        json!([{ "name": "" }]),
        json!([{ "name": "x".repeat(MAX_NAME_CHARS + 1) }]),
        json!([{ "name": "bad\nname" }]),
        json!([{ "name": "A" }, { "name": "a" }]),
        json!([{ "name": "A", "gameIds": [""] }]),
        json!([{ "name": "A", "gameIds": [5] }]),
        json!([{ "name": "A", "gameIds": ["x".repeat(600)] }]),
        json!([{ "name": "A", "extra": true }]),
        json!(many),
    ] {
        let mut json = base.clone();
        json["collections"] = bad.clone();
        assert!(validation::backup(&json).is_err(), "{bad}");
    }
    let mut json = base;
    json["collections"] = json!([{ "name": " Fine ", "gameIds": ["a", "a"] }]);
    let parsed = validation::backup(&json).unwrap();
    let list = parsed.collections.unwrap();
    assert_eq!(list[0].name, "Fine");
    assert_eq!(list[0].game_ids, ["a"], "duplicates are dropped");
}

#[test]
fn creating_the_tables_twice_is_harmless() {
    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    let version = |conn: &Connection| -> i64 {
        conn.query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap()
    };
    let before = version(&conn);
    let id = create(&conn, "Keep me").unwrap();
    migrate(&conn).unwrap();
    crate::db::create_schema(&conn).unwrap();
    assert_eq!(list(&conn).unwrap()[0].id, id);
    assert_eq!(version(&conn), before, "the schema version is untouched");
}
