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

fn text(conn: &Connection, id: &str) -> String {
    load(conn, id).unwrap().text
}

#[test]
fn a_review_is_saved_replaced_and_removed_when_empty() {
    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    add(&conn, "a");
    assert_eq!(load(&conn, "a").unwrap(), GameReview::default());
    save(&conn, "a", "Great.\n\n<b>Really</b>").unwrap();
    assert_eq!(text(&conn, "a"), "Great.\n\n<b>Really</b>");
    assert!(load(&conn, "a").unwrap().updated_at.is_some());
    migrate(&conn).unwrap();
    save(&conn, "a", "Better").unwrap();
    assert_eq!(text(&conn, "a"), "Better");
    save(&conn, "a", "  \n").unwrap();
    assert!(export_backup(&conn).unwrap().is_empty());
}

#[test]
fn bad_reviews_are_refused_and_keep_the_saved_one() {
    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    add(&conn, "a");
    save(&conn, "a", "Mine").unwrap();
    assert!(save(&conn, "a", &"x".repeat(MAX_REVIEW_CHARS + 1)).is_err());
    assert!(save(&conn, "a", "a\0b").is_err());
    assert!(save(&conn, "gone", "Hi").is_err());
    assert_eq!(text(&conn, "a"), "Mine");
}

#[test]
fn linked_games_keep_both_reviews_and_removing_forgets_them() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    add(&conn, "a");
    add(&conn, "b");
    save(&conn, "a", "Review A").unwrap();
    save(&conn, "b", "Review B").unwrap();
    let both = vec!["a".to_string(), "b".to_string()];
    let preview = links::preview(&conn, &both, None).unwrap();
    assert!(preview.conflicts.review);
    let choices = links::LinkChoices {
        review_from: Some("b".into()),
        ..preview.defaults
    };
    links::link(&mut conn, &both, Some(&choices)).unwrap();
    assert_eq!(text(&conn, "a"), "Review B");
    save(&conn, "a", "Review B, edited").unwrap();

    let game = db::get_game(&conn, "a").unwrap().unwrap();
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
    let split = links::unlink(&mut conn, "a", &route).unwrap();
    assert_eq!(text(&conn, "a"), "Review A");
    assert_eq!(text(&conn, &split), "Review B, edited");
    db::remove_game(&conn, "a").unwrap();
    assert_eq!(text(&conn, "a"), "");
}

#[test]
fn reviews_are_part_of_backups_and_old_backups_load() {
    let game = json!({ "id": "a", "title": "A", "store": "Steam", "routes": [] });
    let old = validation::backup(&json!({ "games": [] })).unwrap();
    assert!(old.reviews.is_none());
    let new = json!({ "games": [], "reviews": [{ "gameId": "a", "text": "Hi" }, { "gameId": "gone", "text": "x" }] });
    let parsed = validation::backup(&new).unwrap();
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    add(&conn, "a");
    db::restore_backup(&mut conn, &parsed).unwrap();
    assert_eq!(text(&conn, "a"), "Hi");
    assert_eq!(export_backup(&conn).unwrap().len(), 1);
    for bad in [
        json!([{ "gameId": "", "text": "x" }]),
        json!([{ "gameId": "a", "text": "x", "extra": 1 }]),
        json!([{ "gameId": "a", "text": "x".repeat(MAX_REVIEW_CHARS + 1) }]),
        json!({ "a": "x" }),
    ] {
        assert!(validation::backup(&json!({ "games": [game], "reviews": bad })).is_err());
    }
}
