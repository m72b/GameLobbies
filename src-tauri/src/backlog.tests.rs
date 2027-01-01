use super::*;
use crate::types::{Backup, Game, GamePatch, GameRoute};
use crate::{links, sessions, validation};
use serde_json::json;

const HOUR: i64 = 3_600;
const DAY_MS: i64 = 86_400_000;
const START: i64 = 1_700_000_000_000;

fn add(conn: &Connection, id: &str, routes: &[(&str, &str)]) {
    let game = Game {
        id: id.into(),
        title: format!("Game {id}"),
        store: "Steam".into(),
        routes: routes
            .iter()
            .map(|(source, app)| GameRoute {
                source_id: (*source).into(),
                store: "Steam".into(),
                app_id: Some((*app).into()),
                launch_target: format!("steam://rungameid/{app}"),
                installed: Some(true),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    db::save_game(conn, &GamePatch::from(&game)).unwrap();
}

fn done(date: &str) -> CompletionInput {
    CompletionInput {
        outcome: "completed".into(),
        date: Some(date.into()),
        finish_seconds: Some(46 * HOUR),
        ..Default::default()
    }
}

fn status(conn: &Connection, id: &str) -> Option<String> {
    load(conn, id).unwrap().status
}

fn dates(conn: &Connection, id: &str) -> Vec<String> {
    load(conn, id)
        .unwrap()
        .completions
        .into_iter()
        .map(|c| c.date.unwrap_or_default())
        .collect()
}

fn choices(keep: &str, status_from: Option<&str>) -> links::LinkChoices {
    links::LinkChoices {
        keep: keep.into(),
        title_from: keep.into(),
        custom_title: None,
        cover_from: keep.into(),
        hero_from: keep.into(),
        notes_from: keep.into(),
        status_from: status_from.map(Into::into),
        review_from: None,
        igdb_from: keep.into(),
        favorite: false,
    }
}

fn pair(conn: &Connection) -> Vec<String> {
    add(conn, "a", &[("steam", "1")]);
    add(conn, "b", &[("steam", "2")]);
    vec!["a".into(), "b".into()]
}

fn unlink_b(conn: &mut Connection) -> String {
    let game = db::get_game(conn, "a").unwrap().unwrap();
    let index = game
        .routes
        .iter()
        .position(|r| r.app_id.as_deref() == Some("2"))
        .unwrap();
    let route = links::RouteRef {
        index,
        source_id: game.routes[index].source_id.clone(),
        launch_target: game.routes[index].launch_target.clone(),
    };
    links::unlink(conn, "a", &route).unwrap()
}

#[test]
fn creating_the_tables_twice_is_harmless() {
    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    add(&conn, "a", &[("steam", "1")]);
    finish(&conn, "a", &done("2026-11-03")).unwrap();
    migrate(&conn).unwrap();
    assert_eq!(dates(&conn, "a"), ["2026-11-03"]);
}

#[test]
fn only_finish_sets_a_finished_status_and_unticking_keeps_the_history() {
    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    add(&conn, "a", &[("steam", "1")]);
    assert_eq!(status(&conn, "a"), None);
    set_status(&conn, "a", Some("backlog")).unwrap();
    for bad in ["completed", "shelved", "abandoned", "", "Playing"] {
        assert!(set_status(&conn, "a", Some(bad)).is_err(), "{bad}");
    }
    assert_eq!(status(&conn, "a").as_deref(), Some("backlog"));
    finish(&conn, "a", &done("2026-11-03")).unwrap();
    assert_eq!(status(&conn, "a").as_deref(), Some("completed"));
    set_status(&conn, "a", Some("playing")).unwrap();
    finish(&conn, "a", &done("2026-12-01")).unwrap();
    assert_eq!(dates(&conn, "a"), ["2026-12-01", "2026-11-03"]);
    set_status(&conn, "a", None).unwrap();
    assert_eq!(status(&conn, "a"), None);
    assert_eq!(dates(&conn, "a").len(), 2);
    assert!(set_status(&conn, "gone", Some("backlog")).is_err());
}

#[test]
fn bad_entries_are_refused_and_change_nothing() {
    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    add(&conn, "a", &[("steam", "1")]);
    let ok = done("2026-11-03");
    for bad in [
        CompletionInput {
            outcome: "playing".into(),
            ..ok.clone()
        },
        CompletionInput {
            date: Some("3 Nov".into()),
            ..ok.clone()
        },
        CompletionInput {
            finish_seconds: Some(-1),
            ..ok.clone()
        },
        CompletionInput {
            outcome: "shelved".into(),
            full: true,
            ..ok.clone()
        },
        CompletionInput {
            note: "x".repeat(MAX_NOTE_CHARS + 1),
            ..ok.clone()
        },
        CompletionInput {
            session_id: Some(99),
            ..ok.clone()
        },
    ] {
        assert!(finish(&conn, "a", &bad).is_err(), "{bad:?}");
    }
    assert_eq!(
        load(&conn, "a").unwrap(),
        GameBacklog {
            status: None,
            completions: vec![]
        }
    );
}

#[test]
fn editing_the_newest_entry_corrects_the_status_and_deleting_does_not() {
    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    add(&conn, "a", &[("steam", "1")]);
    finish(&conn, "a", &done("2026-11-03")).unwrap();
    finish(&conn, "a", &done("2026-12-01")).unwrap();
    let all = load(&conn, "a").unwrap().completions;
    let shelved = |date: &str| CompletionInput {
        outcome: "shelved".into(),
        ..done(date)
    };
    save_completion(&conn, "a", all[1].id, &shelved("2026-11-04")).unwrap();
    assert_eq!(
        status(&conn, "a").as_deref(),
        Some("completed"),
        "an older entry"
    );
    save_completion(&conn, "a", all[0].id, &shelved("2026-12-01")).unwrap();
    assert_eq!(status(&conn, "a").as_deref(), Some("shelved"));
    delete_completion(&conn, "a", all[0].id).unwrap();
    assert_eq!(status(&conn, "a").as_deref(), Some("shelved"));
    assert_eq!(dates(&conn, "a"), ["2026-11-04"]);
    assert!(save_completion(&conn, "a", all[0].id, &done("2026-12-01")).is_err());
    add(&conn, "b", &[("steam", "2")]);
    assert!(
        save_completion(&conn, "b", all[1].id, &done("2026-12-01")).is_err(),
        "another game's entry"
    );
}

#[test]
fn a_deleted_session_leaves_its_completion_in_place() {
    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    add(&conn, "a", &[("steam", "1")]);
    let id = sessions::start_session(&conn, "a", START, HOUR, "launch")
        .unwrap()
        .unwrap();
    finish(
        &conn,
        "a",
        &CompletionInput {
            session_id: Some(id),
            ..done("2026-11-03")
        },
    )
    .unwrap();
    conn.execute("DELETE FROM play_sessions WHERE id=?", [id])
        .unwrap();
    let entry = &load(&conn, "a").unwrap().completions[0];
    assert_eq!(
        (entry.session_id, entry.finish_seconds),
        (None, Some(46 * HOUR))
    );
}

#[test]
fn playing_a_backlog_game_makes_it_playing_unless_turned_off() {
    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    add(&conn, "a", &[("steam", "1")]);
    sessions::start_session(&conn, "a", START, 60, "launch").unwrap();
    assert_eq!(status(&conn, "a"), None, "no status stays no status");
    set_status(&conn, "a", Some("backlog")).unwrap();
    sessions::start_session(&conn, "a", START, 120, "launch").unwrap();
    assert_eq!(
        status(&conn, "a").as_deref(),
        Some("backlog"),
        "the same session going on"
    );
    sessions::start_session(&conn, "a", START + DAY_MS, 60, "launch").unwrap();
    assert_eq!(status(&conn, "a").as_deref(), Some("playing"));
    finish(&conn, "a", &done("2026-11-03")).unwrap();
    sessions::start_session(&conn, "a", START + 2 * DAY_MS, 60, "launch").unwrap();
    assert_eq!(status(&conn, "a").as_deref(), Some("completed"));
    set_status(&conn, "a", Some("backlog")).unwrap();
    let patch = validation::settings_patch(&json!({ "backlogAutoPlaying": false })).unwrap();
    db::put_settings(&conn, patch).unwrap();
    sessions::start_session(&conn, "a", START + 3 * DAY_MS, 60, "launch").unwrap();
    assert_eq!(status(&conn, "a").as_deref(), Some("backlog"));
}

#[test]
fn playing_on_backloggd_changes_only_no_status_and_the_backlog() {
    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    add(&conn, "a", &[("steam", "1")]);
    assert!(playing_on_backloggd(&conn, "a").unwrap());
    assert_eq!(status(&conn, "a").as_deref(), Some("playing"));
    set_status(&conn, "a", Some("backlog")).unwrap();
    assert!(playing_on_backloggd(&conn, "a").unwrap());
    assert_eq!(status(&conn, "a").as_deref(), Some("playing"));
    assert!(!playing_on_backloggd(&conn, "a").unwrap());
    for outcome in OUTCOMES {
        finish(
            &conn,
            "a",
            &CompletionInput {
                outcome: outcome.into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(!playing_on_backloggd(&conn, "a").unwrap());
        assert_eq!(status(&conn, "a").as_deref(), Some(outcome));
    }
    set_status(&conn, "a", None).unwrap();
    let patch = validation::settings_patch(&json!({ "backlogAutoPlaying": false })).unwrap();
    db::put_settings(&conn, patch).unwrap();
    assert!(!playing_on_backloggd(&conn, "a").unwrap());
    assert_eq!(status(&conn, "a"), None);
}

#[test]
fn removing_a_game_forgets_it_and_its_data_keeps_it_from_being_cleaned_up() {
    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    add(&conn, "a", &[("steam", "1")]);
    finish(&conn, "a", &done("2026-11-03")).unwrap();
    assert_eq!(list(&conn).unwrap().len(), 1);
    db::remove_game(&conn, "a").unwrap();
    assert!(list(&conn).unwrap().is_empty());
    assert!(export_backup(&conn).unwrap().is_empty());
}

#[test]
fn linking_shows_the_conflict_combines_histories_and_unlinking_gives_both_back() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    let both = pair(&conn);
    set_status(&conn, "a", Some("playing")).unwrap();
    finish(&conn, "b", &done("2026-11-03")).unwrap();
    let preview = links::preview(&conn, &both, None).unwrap();
    assert!(preview.conflicts.status);
    assert_eq!(preview.defaults.status_from.as_deref(), Some("a"));
    assert_eq!(preview.games[1].status.as_deref(), Some("completed"));

    links::link(&mut conn, &both, Some(&choices("a", Some("b")))).unwrap();
    assert_eq!(status(&conn, "a").as_deref(), Some("completed"));
    assert_eq!(dates(&conn, "a"), ["2026-11-03"]);
    assert_eq!(
        list(&conn).unwrap().len(),
        1,
        "the parked status is not a game"
    );
    finish(&conn, "a", &done("2026-12-01")).unwrap();

    let split = unlink_b(&mut conn);
    assert_eq!(status(&conn, "a").as_deref(), Some("playing"));
    assert_eq!(dates(&conn, "a"), ["2026-12-01"], "made while linked");
    assert_eq!(status(&conn, &split).as_deref(), Some("completed"));
    assert_eq!(dates(&conn, &split), ["2026-11-03"]);
}

#[test]
fn linking_without_a_choice_keeps_the_only_status() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    let both = pair(&conn);
    set_status(&conn, "b", Some("backlog")).unwrap();
    links::link(&mut conn, &both, None).unwrap();
    assert_eq!(status(&conn, "a").as_deref(), Some("backlog"));
    unlink_b(&mut conn);
    assert_eq!(status(&conn, "a"), None);
}

fn backup_of(conn: &Connection) -> serde_json::Value {
    serde_json::to_value(Backup {
        games: db::all_games(conn).unwrap(),
        settings: None,
        emulators: None,
        game_page_custom: None,
        game_notes: None,
        game_added: None,
        play_sessions: None,
        launchers: None,
        game_links: Some(links::backup_records(conn).unwrap()),
        collections: None,
        backlog: Some(export_backup(conn).unwrap()),
        reviews: None,
        beat_times: None,
        game_achievement_sources: None,
        retro_matches: None,
        blocked_games: None,
    })
    .unwrap()
}

#[test]
fn a_backup_brings_everything_back_once_and_keeps_newer_entries() {
    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    add(&conn, "a", &[("steam", "1")]);
    finish(
        &conn,
        "a",
        &CompletionInput {
            full: true,
            note: " Great ".into(),
            ..done("2026-11-03")
        },
    )
    .unwrap();
    let json = backup_of(&conn);
    let parsed = validation::backup(&json).unwrap();

    let other = db::Db::memory().unwrap();
    let mut fresh = other.lock();
    for _ in 0..2 {
        db::restore_backup(&mut fresh, &parsed).unwrap();
    }
    let restored = load(&fresh, "a").unwrap();
    assert_eq!(restored.status.as_deref(), Some("completed"));
    assert_eq!(restored.completions.len(), 1);
    assert!(restored.completions[0].full);
    assert_eq!(restored.completions[0].note, "Great");
    finish(&fresh, "a", &done("2026-12-24")).unwrap();
    db::restore_backup(&mut fresh, &parsed).unwrap();
    assert_eq!(dates(&fresh, "a"), ["2026-12-24", "2026-11-03"]);
}

#[test]
fn restoring_never_duplicates_an_entry_that_was_edited_or_moved() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    let both = pair(&conn);
    finish(&conn, "a", &done("2026-10-01")).unwrap();
    finish(&conn, "b", &done("2026-11-03")).unwrap();
    links::link(&mut conn, &both, None).unwrap();
    let parsed = validation::backup(&backup_of(&conn)).unwrap();
    let split = unlink_b(&mut conn);
    let entry = load(&conn, "a").unwrap().completions.remove(0);
    save_completion(&conn, "a", entry.id, &done("2026-10-02")).unwrap();
    db::restore_backup(&mut conn, &parsed).unwrap();
    assert_eq!(dates(&conn, "a"), ["2026-10-02"]);
    assert_eq!(dates(&conn, &split), ["2026-11-03"]);
}

#[test]
fn a_status_that_cannot_be_saved_does_not_cost_the_session() {
    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    add(&conn, "a", &[("steam", "1")]);
    conn.execute_batch("DROP TABLE game_status").unwrap();
    let id = sessions::start_session(&conn, "a", START, 60, "launch").unwrap();
    assert!(id.is_some());
}

#[test]
fn a_backup_of_linked_games_can_still_be_unlinked() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    let both = pair(&conn);
    set_status(&conn, "a", Some("playing")).unwrap();
    set_status(&conn, "b", Some("backlog")).unwrap();
    links::link(&mut conn, &both, Some(&choices("a", Some("b")))).unwrap();
    let parsed = validation::backup(&backup_of(&conn)).unwrap();
    let other = db::Db::memory().unwrap();
    let mut fresh = other.lock();
    db::restore_backup(&mut fresh, &parsed).unwrap();
    assert_eq!(status(&fresh, "a").as_deref(), Some("backlog"));
    let split = unlink_b(&mut fresh);
    assert_eq!(status(&fresh, "a").as_deref(), Some("playing"));
    assert_eq!(status(&fresh, &split).as_deref(), Some("backlog"));
}

#[test]
fn old_backups_load_and_bad_ones_are_refused() {
    assert!(validation::backup(&json!({ "games": [] }))
        .unwrap()
        .backlog
        .is_none());
    let entry = |patch: serde_json::Value| {
        let mut e = json!({ "gameId": "a", "outcome": "completed", "createdAt": 1 });
        e.as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        json!({ "games": [], "backlog": { "completions": [e] } })
    };
    assert!(validation::backup(&entry(json!({}))).is_ok());
    for bad in [
        entry(json!({ "outcome": "playing" })),
        entry(json!({ "date": "yesterday" })),
        entry(json!({ "createdAt": -1 })),
        entry(json!({ "gameId": "" })),
        entry(json!({ "extra": 1 })),
        json!({ "games": [], "backlog": { "statuses": [{ "gameId": "a", "status": "done" }] } }),
        json!({ "games": [], "backlog": [] }),
    ] {
        assert!(validation::backup(&bad).is_err(), "{bad}");
    }
}

#[test]
fn the_panel_gets_every_session_and_the_hours_of_each_store_apart() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    add(
        &conn,
        "a",
        &[("steam", "1"), ("steam", "2"), ("gog-galaxy", "7")],
    );
    for (day, seconds) in [(0, HOUR), (2, 2 * HOUR), (1, HOUR)] {
        sessions::start_session(&conn, "a", START + day * DAY_MS, seconds, "launch").unwrap();
    }
    let hours = |list: &[(&str, i64)]| {
        list.iter()
            .map(|(id, h)| (id.to_string(), h * HOUR))
            .collect()
    };
    let none = Default::default();
    stats::replace_store_playtime(
        &mut conn,
        "steam",
        &hours(&[("1", 30), ("2", 50)]),
        &none,
        1,
    )
    .unwrap();
    stats::replace_store_playtime(&mut conn, "gog", &hours(&[("7", 12)]), &none, 1).unwrap();
    let info = finish_info(&conn, "a").unwrap();
    let starts: Vec<i64> = info
        .sessions
        .iter()
        .map(|s| (s.started_at - START) / DAY_MS)
        .collect();
    assert_eq!(starts, [2, 1, 0]);
    assert_eq!(
        info.store_seconds["steam"],
        50 * HOUR,
        "as on the game page, not added up"
    );
    assert_eq!(info.store_seconds["gog"], 12 * HOUR);
    assert!(finish_info(&conn, "gone").is_err());
}
