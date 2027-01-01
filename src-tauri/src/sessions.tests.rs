use super::*;
use crate::db::Db;

const HOUR: i64 = 3_600_000;
const T0: i64 = 1_794_657_600_000;

fn db_with_game() -> Db {
    let db = Db::memory().unwrap();
    db.lock()
        .execute(
            "INSERT INTO games(id,title,store,playtimeSeconds,playtimeMinutes) VALUES('a','Hollow Knight','Steam',0,0)",
            [],
        )
        .unwrap();
    db
}

fn playtime(conn: &Connection) -> (i64, i64) {
    conn.query_row(
        "SELECT playtimeSeconds,playtimeMinutes FROM games WHERE id='a'",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .unwrap()
}

fn tracked(conn: &Connection, start: i64, seconds: i64) -> i64 {
    let id = start_session(conn, "a", start, seconds, "launch")
        .unwrap()
        .unwrap();
    db::add_tracked_playtime(conn, "a", seconds, start).unwrap();
    db::close_session(conn, id, start + seconds * 1000, seconds).unwrap();
    id
}

#[test]
fn start_end_and_duration_are_stored() {
    let db = db_with_game();
    let conn = db.lock();
    let id = start_session(&conn, "a", T0, 15, "detected")
        .unwrap()
        .unwrap();
    let e = entry(&conn, id).unwrap().unwrap();
    assert_eq!((e.started_at, e.ended_at, e.seconds), (T0, None, 15));
    db::close_session(&conn, id, T0 + 3_600_000, 3600).unwrap();
    let e = entry(&conn, id).unwrap().unwrap();
    assert_eq!(
        (e.ended_at, e.seconds, e.source.as_str()),
        (Some(T0 + HOUR), 3600, "detected")
    );
    assert_eq!(e.game_title, "Hollow Knight");
    assert!(!e.edited && !e.interrupted);
}

#[test]
fn repeated_start_events_reuse_the_session() {
    let db = db_with_game();
    let conn = db.lock();
    let a = start_session(&conn, "a", T0, 10, "launch").unwrap();
    let b = start_session(&conn, "a", T0, 20, "launch").unwrap();
    assert_eq!(a, b);
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM play_sessions", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 1);
    assert_eq!(entry(&conn, a.unwrap()).unwrap().unwrap().seconds, 20);
    assert_eq!(
        start_session(&conn, "ghost", T0, 10, "launch").unwrap(),
        None
    );
}

#[test]
fn open_sessions_are_recovered_as_interrupted_at_the_last_saved_tick() {
    let db = db_with_game();
    let conn = db.lock();
    let id = start_session(&conn, "a", T0, 125, "launch")
        .unwrap()
        .unwrap();
    let done = tracked(&conn, T0 - 5 * HOUR, 600);
    migrate(&conn).unwrap();
    let e = entry(&conn, id).unwrap().unwrap();
    assert_eq!(
        (e.ended_at, e.seconds, e.interrupted),
        (Some(T0 + 125_000), 125, true)
    );
    assert!(!entry(&conn, done).unwrap().unwrap().interrupted);
    assert_eq!(recover_interrupted(&conn).unwrap(), 0);
}

#[test]
fn migration_adds_columns_to_older_libraries() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE games(id TEXT PRIMARY KEY,title TEXT);
             CREATE TABLE game_screenshots(id TEXT PRIMARY KEY,gameId TEXT,file TEXT,addedAt INTEGER);
             CREATE TABLE play_sessions(id INTEGER PRIMARY KEY,gameId TEXT NOT NULL,startedAt INTEGER NOT NULL,endedAt INTEGER,seconds INTEGER NOT NULL DEFAULT 0,source TEXT NOT NULL);
             INSERT INTO play_sessions(gameId,startedAt,endedAt,seconds,source) VALUES('a',1000,61000,60,'launch');",
    )
    .unwrap();
    migrate(&conn).unwrap();
    migrate(&conn).unwrap();
    let (edited, interrupted): (i64, i64) = conn
        .query_row("SELECT edited,interrupted FROM play_sessions", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!((edited, interrupted), (0, 0));
}

#[test]
fn edits_are_validated() {
    let db = db_with_game();
    let conn = db.lock();
    let now = T0 + 10 * HOUR;
    let first = tracked(&conn, T0, 3600);
    let second = tracked(&conn, T0 + 2 * HOUR, 1800);
    let open = start_session(&conn, "a", T0 + 9 * HOUR, 60, "launch")
        .unwrap()
        .unwrap();
    let msg = |r: Result<SessionEntry>| format!("{:#}", r.unwrap_err());
    assert!(msg(update(&conn, first, T0, T0, now)).contains("after the start"));
    assert!(msg(update(&conn, first, T0, T0 - 1000, now)).contains("after the start"));
    assert!(msg(update(&conn, first, T0, now + 1000, now)).contains("future"));
    assert!(msg(update(&conn, first, T0, T0 + 2 * HOUR + 1, now)).contains("overlap"));
    assert!(msg(update(&conn, second, T0 + 2 * HOUR, now, now)).contains("overlap"));
    assert!(msg(update(&conn, open, T0 + 9 * HOUR, now, now)).contains("still running"));
    assert!(msg(update(&conn, 999, T0, T0 + 1000, now)).contains("no longer exists"));
    assert!(msg(update(&conn, first, 1000, 5000, now)).contains("2000"));
    let e = update(&conn, first, T0 + HOUR, T0 + 2 * HOUR, now).unwrap();
    assert_eq!((e.seconds, e.edited), (3600, true));
}

#[test]
fn edits_and_deletes_keep_playtime_consistent() {
    let db = db_with_game();
    let conn = db.lock();
    conn.execute(
        "UPDATE games SET playtimeSeconds=600,playtimeMinutes=10",
        [],
    )
    .unwrap();
    let first = tracked(&conn, T0, 3600);
    let second = tracked(&conn, T0 + 2 * HOUR, 1800);
    assert_eq!(playtime(&conn), (6000, 100));
    let now = T0 + 10 * HOUR;
    update(&conn, first, T0, T0 + HOUR / 2, now).unwrap();
    assert_eq!(playtime(&conn), (4200, 70));
    update(&conn, first, T0, T0 + HOUR + HOUR / 2, now).unwrap();
    assert_eq!(playtime(&conn), (7800, 130));
    assert_eq!(delete(&conn, second).unwrap(), "a");
    assert_eq!(playtime(&conn), (6000, 100));
    assert!(entry(&conn, second).unwrap().is_none());
    conn.execute("UPDATE games SET playtimeSeconds=100,playtimeMinutes=1", [])
        .unwrap();
    delete(&conn, first).unwrap();
    assert_eq!(playtime(&conn), (0, 0));
    let open = start_session(&conn, "a", now, 60, "launch")
        .unwrap()
        .unwrap();
    assert!(format!("{:#}", delete(&conn, open).unwrap_err()).contains("still running"));
}

fn add_shot(conn: &Connection, id: &str, game: &str) {
    conn.execute(
        "INSERT INTO game_screenshots(id,gameId,file,hash,width,height,addedAt) VALUES(?1,?2,?3,?1,1,1,1)",
        params![id, game, format!("{}/{}.png", "0123456789abcdef", "0".repeat(32))],
    )
    .unwrap();
}

#[test]
fn journal_notes_and_screenshots() {
    let db = db_with_game();
    let conn = db.lock();
    conn.execute(
        "INSERT INTO games(id,title,store) VALUES('b','Other','Steam')",
        [],
    )
    .unwrap();
    add_shot(&conn, "s1", "a");
    add_shot(&conn, "s2", "b");
    let id = tracked(&conn, T0, 600);
    let e = set_journal(
        &conn,
        id,
        "  Beat the boss\r\nfinally\u{7}  ",
        &["s1".into(), "s1".into()],
        T0,
    )
    .unwrap();
    assert_eq!(e.note.as_deref(), Some("Beat the boss\nfinally"));
    assert_eq!(e.screenshots.len(), 1);
    assert!(set_journal(&conn, id, "x", &["s2".into()], T0).is_err());
    assert!(set_journal(&conn, id, &"x".repeat(MAX_NOTE_CHARS + 1), &[], T0).is_err());
    assert!(set_journal(&conn, id, &"é".repeat(MAX_NOTE_CHARS), &[], T0).is_ok());
    let e = set_journal(&conn, id, "   ", &[], T0).unwrap();
    assert_eq!((e.note, e.screenshots.len()), (None, 0));
    set_journal(&conn, id, "keep", &["s1".into()], T0).unwrap();
    delete(&conn, id).unwrap();
    let left: i64 = conn
        .query_row(
            "SELECT (SELECT COUNT(*) FROM session_notes)+(SELECT COUNT(*) FROM session_screenshots)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(left, 0);
}

#[test]
fn pages_follow_the_cursor() {
    let db = db_with_game();
    let conn = db.lock();
    conn.execute(
        "INSERT INTO games(id,title,store) VALUES('b','Other','Steam')",
        [],
    )
    .unwrap();
    for i in 0..5 {
        tracked(&conn, T0 + i * HOUR, 60);
    }
    conn.execute(
        "INSERT INTO play_sessions(gameId,startedAt,endedAt,seconds,source) VALUES('b',?1,?2,60,'launch')",
        params![T0 + 30 * 60_000, T0 + 31 * 60_000],
    )
    .unwrap();
    let p1 = page(&conn, Some("a"), None, 2).unwrap();
    assert_eq!(p1.sessions.len(), 2);
    assert_eq!(p1.sessions[0].started_at, T0 + 4 * HOUR);
    let p2 = page(&conn, Some("a"), p1.next, 2).unwrap();
    let p3 = page(&conn, Some("a"), p2.next, 2).unwrap();
    assert_eq!((p3.sessions.len(), p3.next), (1, None));
    assert_eq!(p3.sessions[0].started_at, T0);
    let all = page(&conn, None, None, 100).unwrap();
    assert_eq!(all.sessions.len(), 6);
    assert_eq!(all.sessions[4].game_title, "Other");
}

#[test]
fn backups_round_trip_and_are_validated() {
    let db = db_with_game();
    let id;
    let exported = {
        let conn = db.lock();
        add_shot(&conn, "s1", "a");
        id = tracked(&conn, T0, 600);
        tracked(&conn, T0 + HOUR, 300);
        update(&conn, id, T0, T0 + 700_000, T0 + 2 * HOUR).unwrap();
        set_journal(&conn, id, "A note", &["s1".into()], T0).unwrap();
        start_session(&conn, "a", T0 + 3 * HOUR, 30, "launch").unwrap();
        export_all(&conn).unwrap()
    };
    assert_eq!(exported.len(), 2, "running sessions are left out");
    let json = serde_json::to_value(&exported).unwrap();
    let parsed = validate_backup(&json, T0 + 4 * HOUR).unwrap();
    assert_eq!(parsed, exported);

    let target = db_with_game();
    let conn = target.lock();
    add_shot(&conn, "s1", "a");
    assert_eq!(restore(&conn, &parsed, T0 + 4 * HOUR).unwrap(), 2);
    assert_eq!(restore(&conn, &parsed, T0 + 4 * HOUR).unwrap(), 0);
    let all = page(&conn, Some("a"), None, 10).unwrap().sessions;
    let restored = all.iter().find(|s| s.started_at == T0).unwrap();
    assert_eq!(restored.seconds, 700);
    assert!(restored.edited);
    assert_eq!(restored.note.as_deref(), Some("A note"));
    assert_eq!(restored.screenshots.len(), 1);
    assert_eq!(playtime(&conn), (0, 0));
    let mut ghost = parsed[0].clone();
    ghost.game_id = "ghost".into();
    assert_eq!(restore(&conn, &[ghost], T0).unwrap(), 0);

    let bad = |patch: serde_json::Value| {
        let mut v = serde_json::to_value(&exported[1]).unwrap();
        for (k, val) in patch.as_object().unwrap() {
            v[k] = val.clone();
        }
        validate_backup(&serde_json::json!([v]), T0 + 4 * HOUR).is_err()
    };
    assert!(bad(serde_json::json!({ "endedAt": T0 })));
    assert!(bad(serde_json::json!({ "endedAt": T0 + 400 * HOUR })));
    assert!(bad(serde_json::json!({ "seconds": 99_999 })));
    assert!(bad(serde_json::json!({ "source": "manual" })));
    assert!(bad(serde_json::json!({ "extra": 1 })));
    assert!(bad(
        serde_json::json!({ "note": "x".repeat(MAX_NOTE_CHARS + 1) })
    ));
    assert!(bad(serde_json::json!({ "gameId": "" })));
    assert!(validate_backup(&serde_json::json!({}), T0).is_err());
}

#[test]
fn calendar_and_durations() {
    assert_eq!(format_day(0, 0), "Thu 1 Jan 1970");
    assert_eq!(format_day(T0, 0), "Sat 14 Nov 2026");
    assert_eq!(format_clock(T0, 0), "12:00");
    assert_eq!(format_clock(T0, 90), "13:30");
    assert_eq!(format_day(T0 + 12 * HOUR, 60), "Sun 15 Nov 2026");
    assert_eq!(format_day(1_709_164_800_000, 0), "Thu 29 Feb 2024");
    assert_eq!(format_offset(0), "UTC");
    assert_eq!(format_offset(60), "UTC+01:00");
    assert_eq!(format_offset(-330), "UTC-05:30");
    assert_eq!(format_duration(40), "40 sec");
    assert_eq!(format_duration(2700), "45 min");
    assert_eq!(format_duration(7620), "2h 7m");
}

#[test]
fn share_summaries() {
    let summary = Summary {
        title: "Hollow Knight".into(),
        started_at: T0,
        ended_at: Some(T0 + 7_620_000),
        seconds: 7620,
        source: "launch".into(),
        platforms: vec!["Steam".into()],
        note: Some("Beat *Hornet*\nfinally".into()),
        utc_offset_minutes: 60,
        ..Default::default()
    };
    assert_eq!(
        format_summary(&summary, Format::Text),
        "Hollow Knight — play session\nDate: Sat 14 Nov 2026\nTime: 13:00 – 15:07 (UTC+01:00)\nDuration: 2h 7m\nPlatform: Steam\nStarted: Launched from GameLobbies\n\nNote:\nBeat *Hornet*\nfinally\n"
    );
    let md = format_summary(&summary, Format::Markdown);
    assert!(md.starts_with("# Hollow Knight — play session\n\n- **Date:** Sat 14 Nov 2026\n"));
    assert!(md.contains("\n## Note\n\n> Beat \\*Hornet\\*\n> finally\n"));
    let across = Summary {
        ended_at: Some(T0 + 12 * HOUR),
        emulators: vec![("Dolphin".into(), "GameCube".into())],
        platforms: vec![],
        interrupted: true,
        edited: true,
        source: "detected".into(),
        note: None,
        ..summary.clone()
    };
    let text = format_summary(&across, Format::Text);
    assert!(text.contains("Time: 13:00 – Sun 15 Nov 2026 01:00 (UTC+01:00)\n"));
    assert!(text.contains("Emulator: Dolphin (GameCube)\n"));
    assert!(text.contains("Started: Detected running\n"));
    assert!(text.contains("closed unexpectedly"));
    assert!(text.contains("Times: corrected by hand\n"));
    assert!(!text.contains("Platform"));
    assert!(!text.contains("Note:"));
}

#[test]
fn share_summary_reads_the_library() {
    let db = db_with_game();
    let conn = db.lock();
    let id = tracked(&conn, T0, 600);
    let text = share_text(&conn, id, 0, Format::Text).unwrap();
    assert!(text.starts_with("Hollow Knight — play session\n"));
    assert!(text.contains("Platform: Steam\n"));
    assert!(share_text(&conn, id, 15 * 60, Format::Text).is_err());
    assert!(share_text(&conn, 999, 0, Format::Text).is_err());
}

#[test]
fn export_names_and_extensions() {
    assert_eq!(
        export_file_name("Half-Life 2: Episode <One>", T0, 0, Format::Text),
        "Half-Life 2 Episode One 2026-11-14.txt"
    );
    assert_eq!(
        export_file_name("../..", T0, 0, Format::Markdown),
        "Play session 2026-11-14.md"
    );
    let p = |s: &str| std::path::PathBuf::from(s);
    assert_eq!(
        with_extension(p("C:/x/notes.txt"), Format::Text),
        p("C:/x/notes.txt")
    );
    assert_eq!(
        with_extension(p("C:/x/notes.TXT"), Format::Text),
        p("C:/x/notes.TXT")
    );
    assert_eq!(
        with_extension(p("C:/x/run.bat"), Format::Text),
        p("C:/x/run.bat.txt")
    );
    assert_eq!(
        with_extension(p("C:/x/notes"), Format::Markdown),
        p("C:/x/notes.md")
    );
    assert!(Format::parse("exe").is_err());
}

#[test]
fn repeated_tracker_saves_store_one_session() {
    use crate::tracker::{apply, Effect, Sessions, Source};
    let db = db_with_game();
    let conn = db.lock();
    let save = |seconds| Effect::Save {
        game_id: "a".into(),
        session_id: None,
        started_at: T0,
        seconds,
        credit: 10,
        source: Source::Launch,
    };
    let mut sessions = Sessions::default();
    apply(&conn, &mut sessions, vec![save(10), save(20)]);
    let rows = db::play_sessions(&conn, "a", 10).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].seconds, 20);
    assert_eq!(playtime(&conn).0, 20);
}

#[test]
fn library_backups_carry_sessions() {
    let db = db_with_game();
    let backup = {
        let conn = db.lock();
        let id = tracked(&conn, T0, 600);
        set_journal(&conn, id, "Note", &[], T0).unwrap();
        crate::types::Backup {
            games: db::all_games(&conn).unwrap(),
            settings: None,
            emulators: None,
            game_page_custom: None,
            game_notes: None,
            game_added: None,
            play_sessions: Some(export_all(&conn).unwrap()),
            game_links: None,
            collections: None,
            backlog: None,
            reviews: None,
            beat_times: None,
            game_achievement_sources: None,
            retro_matches: None,
            blocked_games: None,
            launchers: None,
        }
    };
    let json = serde_json::to_value(&backup).unwrap();
    assert_eq!(json["playSessions"][0]["note"], "Note");
    let parsed = crate::validation::backup(&json).unwrap();
    let target = Db::memory().unwrap();
    let mut conn = target.lock();
    db::restore_backup(&mut conn, &parsed).unwrap();
    let rows = page(&conn, Some("a"), None, 10).unwrap().sessions;
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (rows[0].seconds, rows[0].note.as_deref()),
        (600, Some("Note"))
    );
    assert_eq!(playtime(&conn), (600, 10));
    let mut old = json.clone();
    old.as_object_mut().unwrap().remove("playSessions");
    assert!(crate::validation::backup(&old)
        .unwrap()
        .play_sessions
        .is_none());
}
