use super::*;
use crate::types::{Game, GamePatch, GameRoute};
use crate::{links, validation};
use serde_json::json;

fn add(conn: &Connection, id: &str) {
    let game = Game {
        id: id.into(),
        title: format!("Game {id}"),
        store: "Steam".into(),
        routes: vec![GameRoute {
            source_id: "steam".into(),
            store: "Steam".into(),
            app_id: Some(id.into()),
            launch_target: format!("steam://rungameid/{id}"),
            ..Default::default()
        }],
        ..Default::default()
    };
    db::save_game(conn, &GamePatch::from(&game)).unwrap();
}

fn times(main: Option<i64>, extras: Option<i64>, complete: Option<i64>) -> BeatTimes {
    BeatTimes {
        main_seconds: main,
        extras_seconds: extras,
        complete_seconds: complete,
    }
}

fn unlink_b(conn: &mut Connection) -> String {
    let game = db::get_game(conn, "a").unwrap().unwrap();
    let index = game
        .routes
        .iter()
        .position(|r| r.app_id.as_deref() == Some("b"))
        .unwrap();
    let route = links::RouteRef {
        index,
        source_id: "steam".into(),
        launch_target: game.routes[index].launch_target.clone(),
    };
    links::unlink(conn, "a", &route).unwrap()
}

#[test]
fn times_are_saved_replaced_and_removed_when_all_are_empty() {
    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    add(&conn, "a");
    assert_eq!(load(&conn, "a").unwrap(), None);
    let first = times(Some(46 * 3600), None, Some(90 * 3600));
    assert_eq!(save(&conn, "a", &first).unwrap(), Some(first));
    migrate(&conn).unwrap();
    assert_eq!(load(&conn, "a").unwrap(), Some(first));
    let second = times(None, Some(60), None);
    save(&conn, "a", &second).unwrap();
    assert_eq!(load(&conn, "a").unwrap(), Some(second));
    assert_eq!(save(&conn, "a", &BeatTimes::default()).unwrap(), None);
    assert_eq!(load(&conn, "a").unwrap(), None);
    assert!(export_backup(&conn).unwrap().is_empty());
}

#[test]
fn times_out_of_range_or_for_unknown_games_are_refused_and_keep_the_saved_ones() {
    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    add(&conn, "a");
    let mine = times(Some(3600), None, None);
    save(&conn, "a", &mine).unwrap();
    for bad in [
        times(Some(59), None, None),
        times(None, Some(MAX_SECONDS + 1), None),
        times(None, None, Some(-3600)),
        times(Some(0), Some(3600), None),
    ] {
        assert!(save(&conn, "a", &bad).is_err(), "{bad:?}");
    }
    assert!(save(
        &conn,
        "a",
        &times(Some(MIN_SECONDS), None, Some(MAX_SECONDS))
    )
    .is_ok());
    assert!(save(&conn, "gone", &mine).is_err());
    assert!(save(&conn, "", &mine).is_err());
    assert_eq!(load(&conn, "gone").unwrap(), None);
    for sql in [
        "INSERT INTO game_beat_times(gameId,updatedAt) VALUES('x',1)",
        "INSERT INTO game_beat_times(gameId,mainSeconds,updatedAt) VALUES('x',59,1)",
        "INSERT INTO game_beat_times(gameId,mainSeconds,updatedAt) VALUES('x',100.5,1)",
        "INSERT INTO game_beat_times(gameId,mainSeconds,updatedAt) VALUES('x','lots',1)",
    ] {
        assert!(conn.execute(sql, []).is_err(), "{sql}");
    }
}

#[test]
fn the_kept_games_times_win_and_each_game_gets_its_own_back_on_unlinking() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    add(&conn, "a");
    add(&conn, "b");
    let a = times(Some(10 * 3600), None, None);
    let b = times(None, Some(20 * 3600), Some(30 * 3600));
    save(&conn, "a", &a).unwrap();
    save(&conn, "b", &b).unwrap();
    let both = vec!["a".to_string(), "b".to_string()];
    links::link(&mut conn, &both, None).unwrap();
    assert_eq!(
        load(&conn, "a").unwrap(),
        Some(a),
        "never mixed field by field"
    );
    let split = unlink_b(&mut conn);
    assert_eq!(load(&conn, "a").unwrap(), Some(a));
    assert_eq!(load(&conn, &split).unwrap(), Some(b));
}

#[test]
fn a_member_with_times_fills_a_kept_game_without_them_until_unlinked() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    add(&conn, "a");
    add(&conn, "b");
    save(&conn, "b", &times(Some(5 * 3600), None, None)).unwrap();
    let both = vec!["a".to_string(), "b".to_string()];
    let preview = links::preview(&conn, &both, None).unwrap();
    links::link(&mut conn, &both, Some(&preview.defaults)).unwrap();
    assert_eq!(
        load(&conn, "a").unwrap(),
        Some(times(Some(5 * 3600), None, None))
    );
    let edited = times(Some(6 * 3600), Some(8 * 3600), None);
    save(&conn, "a", &edited).unwrap();
    let split = unlink_b(&mut conn);
    assert_eq!(load(&conn, "a").unwrap(), None);
    assert_eq!(load(&conn, &split).unwrap(), Some(edited));
}

#[test]
fn removing_a_game_forgets_its_times_and_a_parked_members_times() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    add(&conn, "a");
    add(&conn, "b");
    save(&conn, "a", &times(Some(3600), None, None)).unwrap();
    save(&conn, "b", &times(Some(7200), None, None)).unwrap();
    links::link(&mut conn, &["a".to_string(), "b".to_string()], None).unwrap();
    assert_eq!(
        load(&conn, "b").unwrap(),
        Some(times(Some(7200), None, None))
    );
    db::remove_game(&conn, "a").unwrap();
    assert_eq!(load(&conn, "a").unwrap(), None);
    assert_eq!(load(&conn, "b").unwrap(), None);
}

#[test]
fn times_are_part_of_backups_and_old_backups_load() {
    let old = validation::backup(&json!({ "games": [] })).unwrap();
    assert!(old.beat_times.is_none());
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    add(&conn, "a");
    add(&conn, "b");
    save(&conn, "a", &times(Some(3600), None, Some(7200))).unwrap();
    let exported = export_backup(&conn).unwrap();
    let text = serde_json::to_value(&exported).unwrap();
    assert_eq!(
        text,
        json!([{ "gameId": "a", "mainSeconds": 3600, "completeSeconds": 7200 }])
    );
    conn.execute("DELETE FROM game_beat_times", []).unwrap();
    save(&conn, "b", &times(Some(60), None, None)).unwrap();
    let first = text[0].clone();
    let backup = json!({ "games": [], "beatTimes": [
        first,
        { "gameId": "b", "extrasSeconds": 600, "mainSeconds": null },
        { "gameId": "gone", "mainSeconds": 600 }
    ] });
    let parsed = validation::backup(&backup).unwrap();
    db::restore_backup(&mut conn, &parsed).unwrap();
    assert_eq!(
        load(&conn, "a").unwrap(),
        Some(times(Some(3600), None, Some(7200)))
    );
    assert_eq!(
        load(&conn, "b").unwrap(),
        Some(times(None, Some(600), None))
    );
    assert_eq!(load(&conn, "gone").unwrap(), None);
    db::restore_backup(&mut conn, &parsed).unwrap();
    assert_eq!(export_backup(&conn).unwrap().len(), 2);
}

#[test]
fn hostile_backup_entries_are_refused() {
    let game = json!({ "id": "a", "title": "A", "store": "Steam", "routes": [] });
    for bad in [
        json!([{ "gameId": "", "mainSeconds": 600 }]),
        json!([{ "gameId": "a" }]),
        json!([{ "gameId": "a", "mainSeconds": null }]),
        json!([{ "gameId": "a", "mainSeconds": 59 }]),
        json!([{ "gameId": "a", "mainSeconds": MAX_SECONDS + 1 }]),
        json!([{ "gameId": "a", "mainSeconds": -600 }]),
        json!([{ "gameId": "a", "mainSeconds": 600.5 }]),
        json!([{ "gameId": "a", "mainSeconds": "600" }]),
        json!([{ "gameId": "a", "mainSeconds": 600, "extra": 1 }]),
        json!([{ "gameId": "a", "mainSeconds": 600 }, { "gameId": "a", "mainSeconds": 700 }]),
        json!([{ "gameId": "a".repeat(100_000), "mainSeconds": 600 }]),
        json!({ "a": 600 }),
        json!("600"),
    ] {
        assert!(
            validation::backup(&json!({ "games": [game], "beatTimes": bad })).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn repair_keeps_the_times_and_drops_impossible_rows() {
    let dir = std::env::temp_dir().join(format!(
        "game-lobby-beat-times-test-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("library.sqlite");
    {
        let db = db::Db::open(&file).unwrap();
        let conn = db.lock();
        add(&conn, "a");
        save(&conn, "a", &times(Some(3600), Some(5400), None)).unwrap();
        conn.pragma_update(None, "ignore_check_constraints", "ON")
            .unwrap();
        conn.execute(
            "INSERT INTO game_beat_times(gameId,mainSeconds,updatedAt) VALUES('b',-5,1)",
            [],
        )
        .unwrap();
    }
    let dest = dir.join("repaired.sqlite");
    let report =
        crate::dbrepair::repair_library(&file, &dest, &crate::dbrepair::RepairOptions::default())
            .unwrap();
    let table = report.table("game_beat_times").unwrap();
    assert_eq!((table.copied, table.rejected), (1, 1), "{table:?}");
    let repaired = db::Db::open(&dest).unwrap();
    assert_eq!(
        load(&repaired.lock(), "a").unwrap(),
        Some(times(Some(3600), Some(5400), None))
    );
    drop(repaired);
    let _ = std::fs::remove_dir_all(&dir);
}
