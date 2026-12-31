use super::*;
use crate::db::Db;
use crate::types::{Game, GamePatch};

fn setup() -> Db {
    let db = Db::memory().unwrap();
    {
        let conn = db.lock();
        for id in ["steam:1", "b"] {
            db::save_game(
                &conn,
                &GamePatch::from(&Game {
                    id: id.into(),
                    title: id.into(),
                    store: "Steam".into(),
                    ..Default::default()
                }),
            )
            .unwrap();
        }
    }
    db
}

#[test]
fn steam_requests_are_single_flight_and_back_off_after_failures() {
    let mut gate = SteamGate::default();
    let t0 = 1_000_000;
    assert!(gate.begin("a", t0));
    assert!(!gate.begin("a", t0));
    assert!(gate.begin("b", t0));
    gate.finish("b", true, t0);
    assert!(gate.begin("b", t0 + 1));
    gate.finish("b", true, t0 + 1);
    gate.finish("a", false, t0 + 5);
    assert!(!gate.begin("a", t0 + 6));
    assert!(!gate.begin("a", t0 + 5 + STEAM_RETRY_AFTER_MS - 1));
    assert!(gate.begin("a", t0 + 5 + STEAM_RETRY_AFTER_MS));
    gate.finish("a", true, t0 + 7 + STEAM_RETRY_AFTER_MS);
    assert!(gate.begin("a", t0 + 8 + STEAM_RETRY_AFTER_MS));
}

#[test]
fn a_dropped_slot_frees_the_game_and_counts_as_a_failure_unless_it_succeeded() {
    let mut ok = SteamSlot::take("slot-ok").unwrap();
    assert!(SteamSlot::take("slot-ok").is_none());
    ok.succeeded();
    drop(ok);
    let mut again = SteamSlot::take("slot-ok").unwrap();
    again.succeeded();
    drop(again);
    let failed = SteamSlot::take("slot-failed").unwrap();
    drop(failed);
    assert!(SteamSlot::take("slot-failed").is_none());
}

#[test]
fn rating_notes_save_load_and_clear() {
    let db = setup();
    let c = db.lock();
    assert_eq!(load(&c, "b").unwrap(), GameNotes::default());
    set_rating(&c, "b", Some(3.5)).unwrap();
    set_notes(&c, "b", "line one\nline two").unwrap();
    let n = load(&c, "b").unwrap();
    assert_eq!(n.rating, Some(3.5));
    assert_eq!(n.notes, "line one\nline two");
    set_rating(&c, "b", None).unwrap();
    let n = load(&c, "b").unwrap();
    assert_eq!((n.rating, n.notes.as_str()), (None, "line one\nline two"));
    set_notes(&c, "b", "").unwrap();
    let rows: i64 = c
        .query_row("SELECT COUNT(*) FROM game_notes", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0);
    assert!(set_rating(&c, "missing", Some(1.0)).is_err());
}

#[test]
fn validation_limits() {
    let db = setup();
    let c = db.lock();
    for bad in [0.0, 0.25, 5.5, -1.0, f64::NAN, f64::INFINITY, 4.9] {
        assert!(set_rating(&c, "b", Some(bad)).is_err(), "{bad}");
    }
    for good in [0.5, 1.0, 4.5, 5.0] {
        assert!(set_rating(&c, "b", Some(good)).is_ok());
    }
    assert!(set_notes(&c, "b", &"x".repeat(MAX_NOTES_CHARS)).is_ok());
    assert!(set_notes(&c, "b", &"x".repeat(MAX_NOTES_CHARS + 1)).is_err());
    assert!(set_notes(&c, "b", "a\0b").is_err());
    for bad in [
        "2025-02-30",
        "2025-13-01",
        "2025-1-01",
        "20250101",
        "1969-12-31",
        "2025-00-10",
        "abcd-ef-gh",
        "2025-02-29",
    ] {
        assert!(valid_date(bad).is_err(), "{bad}");
    }
    assert!(valid_date("2024-02-29").is_ok());
    assert!(save_memory(&c, "b", None, "2025-01-01", "   ", None).is_err());
    let long = "x".repeat(MAX_MEMORY_CHARS + 1);
    assert!(save_memory(&c, "b", None, "2025-01-01", &long, None).is_err());
    let max = "x".repeat(MAX_MEMORY_CHARS);
    assert!(save_memory(&c, "b", None, "2025-01-01", &max, None).is_ok());
    assert!(save_input(&c, "b", "sometimes", "", "").is_err());
    let long = "x".repeat(MAX_PREFERRED_CHARS + 1);
    assert!(save_input(&c, "b", "full", &long, "").is_err());
    let long = "x".repeat(MAX_INPUT_NOTES_CHARS + 1);
    assert!(save_input(&c, "b", "full", "Xbox", &long).is_err());
}

#[test]
fn memories_add_edit_delete_and_screenshot_links() {
    let db = setup();
    let c = db.lock();
    c.execute(
        "INSERT INTO game_screenshots(id,gameId,file,hash,width,height,addedAt) VALUES('s1','b','d/f.png','h',1,1,0),('s2','steam:1','d/g.png','h2',1,1,0)",
        [],
    )
    .unwrap();
    save_memory(&c, "b", None, "2025-01-02", "first", Some("s1")).unwrap();
    save_memory(&c, "b", None, "2025-03-04", "second", None).unwrap();
    assert!(save_memory(&c, "b", None, "2025-03-04", "x", Some("s2")).is_err());
    let list = load(&c, "b").unwrap().memories;
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].text, "second");
    assert_eq!(list[1].screenshot_id.as_deref(), Some("s1"));
    save_memory(&c, "b", Some(list[0].id), "2025-03-05", "edited", None).unwrap();
    assert_eq!(load(&c, "b").unwrap().memories[0].text, "edited");
    assert!(save_memory(&c, "steam:1", Some(list[0].id), "2025-03-05", "x", None).is_err());
    c.execute("DELETE FROM game_screenshots WHERE id='s1'", [])
        .unwrap();
    assert_eq!(load(&c, "b").unwrap().memories[1].screenshot_id, None);
    delete_memory(&c, "b", list[0].id).unwrap();
    assert_eq!(load(&c, "b").unwrap().memories.len(), 1);
}

#[test]
fn memory_count_is_capped() {
    let db = setup();
    let c = db.lock();
    for _ in 0..MAX_MEMORIES_PER_GAME {
        save_memory(&c, "b", None, "2025-01-01", "m", None).unwrap();
    }
    assert!(save_memory(&c, "b", None, "2025-01-01", "m", None).is_err());
}

#[test]
fn parses_steam_controller_support_from_fixtures() {
    let full = r#"{"570":{"success":true,"data":{"type":"game","controller_support":"full"}}}"#;
    let partial = r#"{"570":{"success":true,"data":{"controller_support":"partial"}}}"#;
    let none = r#"{"570":{"success":true,"data":{"type":"game"}}}"#;
    let failed = r#"{"570":{"success":false}}"#;
    let odd = r#"{"570":{"success":true,"data":{"controller_support":"<script>"}}}"#;
    assert_eq!(parse_controller_support(full, "570").unwrap(), Some("full"));
    assert_eq!(
        parse_controller_support(partial, "570").unwrap(),
        Some("partial")
    );
    assert_eq!(parse_controller_support(none, "570").unwrap(), None);
    assert_eq!(parse_controller_support(failed, "570").unwrap(), None);
    assert_eq!(parse_controller_support(odd, "570").unwrap(), None);
    assert!(parse_controller_support(full, "571").is_err());
    assert!(parse_controller_support("not json", "570").is_err());
    let cat_partial = r#"{"1778820":{"success":true,"data":{"categories":[{"id":2},{"id":18,"description":"Partial Controller Support"}]}}}"#;
    let cat_full = r#"{"7":{"success":true,"data":{"categories":[{"id":18},{"id":28}]}}}"#;
    let cat_none = r#"{"7":{"success":true,"data":{"categories":[{"id":2},{"id":"28"}]}}}"#;
    assert_eq!(
        parse_controller_support(cat_partial, "1778820").unwrap(),
        Some("partial")
    );
    assert_eq!(
        parse_controller_support(cat_full, "7").unwrap(),
        Some("full")
    );
    assert_eq!(parse_controller_support(cat_none, "7").unwrap(), None);
}

#[test]
fn steam_fills_in_but_never_overwrites_a_manual_choice() {
    let db = setup();
    let c = db.lock();
    apply_steam(&c, "steam:1", Some("partial")).unwrap();
    let i = load_input(&c, "steam:1").unwrap();
    assert_eq!(
        (i.support.as_str(), i.support_source.as_str()),
        ("partial", "steam")
    );
    assert!(i.steam_checked_at > 0);
    save_input(&c, "steam:1", "partial", "Xbox", "layout 2").unwrap();
    assert_eq!(load_input(&c, "steam:1").unwrap().support_source, "steam");
    save_input(&c, "steam:1", "none", "Xbox", "layout 2").unwrap();
    apply_steam(&c, "steam:1", Some("full")).unwrap();
    let i = load_input(&c, "steam:1").unwrap();
    assert_eq!(
        (i.support.as_str(), i.support_source.as_str()),
        ("none", "user")
    );
    assert!(!steam_due(&i, now_ms() + STEAM_TTL_MS * 2));
    save_input(&c, "steam:1", "unknown", "Xbox", "layout 2").unwrap();
    apply_steam(&c, "steam:1", Some("full")).unwrap();
    assert_eq!(load_input(&c, "steam:1").unwrap().support, "full");
    apply_steam(&c, "b", None).unwrap();
    let i = load_input(&c, "b").unwrap();
    assert_eq!(i.support, "unknown");
    assert!(!steam_due(&i, now_ms()));
    assert!(steam_due(&i, now_ms() + STEAM_TTL_MS + 1));
}

#[test]
fn input_clears_when_empty() {
    let db = setup();
    let c = db.lock();
    save_input(&c, "b", "full", "Xbox", "").unwrap();
    save_input(&c, "b", "unknown", "", "").unwrap();
    let rows: i64 = c
        .query_row("SELECT COUNT(*) FROM game_input", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0);
}

#[test]
fn backup_round_trips_and_skips_unknown_games() {
    let db = setup();
    let mut backup = {
        let c = db.lock();
        set_rating(&c, "b", Some(4.5)).unwrap();
        set_notes(&c, "b", "notes").unwrap();
        save_memory(&c, "b", None, "2025-05-06", "memory", None).unwrap();
        save_input(&c, "b", "partial", "PlayStation", "use layout").unwrap();
        apply_steam(&c, "steam:1", Some("full")).unwrap();
        export_backup(&c).unwrap()
    };
    assert_eq!(backup.notes.len(), 1);
    assert_eq!(backup.input.len(), 2);
    validate_backup(&backup).unwrap();
    let json = serde_json::to_string(&backup).unwrap();
    let back: NotesBackup = serde_json::from_str(&json).unwrap();
    assert_eq!(back, backup);

    backup.notes.push(NoteBackup {
        game_id: "ghost".into(),
        rating: Some(1.0),
        notes: String::new(),
    });
    let other = setup();
    let mut c = other.lock();
    let tx = c.transaction().unwrap();
    restore_backup(&tx, &backup, &Default::default()).unwrap();
    tx.commit().unwrap();
    let n = load(&c, "b").unwrap();
    assert_eq!((n.rating, n.notes.as_str()), (Some(4.5), "notes"));
    assert_eq!(n.memories.len(), 1);
    let i = load_input(&c, "b").unwrap();
    assert_eq!(
        (
            i.support.as_str(),
            i.support_source.as_str(),
            i.preferred.as_str()
        ),
        ("partial", "user", "PlayStation")
    );
    assert_eq!(load_input(&c, "steam:1").unwrap().support_source, "steam");
    assert_eq!(load(&c, "ghost").unwrap(), GameNotes::default());
    let tx = c.transaction().unwrap();
    restore_backup(&tx, &backup, &Default::default()).unwrap();
    tx.commit().unwrap();
    assert_eq!(load(&c, "b").unwrap().memories.len(), 1);
}

#[test]
fn import_validation_rejects_bad_values() {
    let ok = NotesBackup {
        notes: vec![NoteBackup {
            game_id: "a".into(),
            rating: Some(2.5),
            notes: "n".into(),
        }],
        memories: vec![MemoryBackup {
            game_id: "a".into(),
            date: "2025-01-01".into(),
            text: "t".into(),
        }],
        input: vec![InputBackup {
            game_id: "a".into(),
            support: "full".into(),
            support_source: "steam".into(),
            preferred: "Xbox".into(),
            notes: String::new(),
        }],
    };
    validate_backup(&ok).unwrap();
    let bad = |edit: &dyn Fn(&mut NotesBackup)| {
        let mut b = ok.clone();
        edit(&mut b);
        validate_backup(&b).is_err()
    };
    assert!(bad(&|b| b.notes[0].rating = Some(7.0)));
    assert!(bad(&|b| b.notes[0].notes = "x".repeat(MAX_NOTES_CHARS + 1)));
    assert!(bad(&|b| b.memories[0].date = "yesterday".into()));
    assert!(bad(
        &|b| b.memories[0].text = "x".repeat(MAX_MEMORY_CHARS + 1)
    ));
    assert!(bad(&|b| b.input[0].support = "total".into()));
    assert!(bad(&|b| b.input[0].support_source = "plugin".into()));
    assert!(bad(&|b| b.notes[0].game_id = String::new()));
    assert!(bad(&|b| {
        b.memories = vec![b.memories[0].clone(); MAX_MEMORIES_PER_GAME + 1]
    }));
    assert!(
        serde_json::from_str::<NotesBackup>(r#"{"notes":[{"gameId":"a","exe":"x"}]}"#).is_err()
    );
}

#[test]
fn removing_a_game_removes_its_notes() {
    let db = setup();
    let c = db.lock();
    set_notes(&c, "b", "n").unwrap();
    save_memory(&c, "b", None, "2025-01-01", "m", None).unwrap();
    save_input(&c, "b", "full", "", "").unwrap();
    db::remove_game(&c, "b").unwrap();
    for t in ["game_notes", "game_memories", "game_input"] {
        let n: i64 = c
            .query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0, "{t}");
    }
}
