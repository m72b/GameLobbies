use super::*;
use crate::db::Db;

fn route(source: &str, app_id: Option<&str>, installed: bool, path: Option<&str>) -> GameRoute {
    GameRoute {
        source_id: source.into(),
        store: if source == STEAM { "Steam" } else { "Custom" }.into(),
        app_id: app_id.map(str::to_string),
        launch_target: "x".into(),
        installed: Some(installed),
        install_path: path.map(str::to_string),
        ..Default::default()
    }
}

fn game(id: &str, store: &str, seconds: i64, routes: Vec<GameRoute>) -> Game {
    Game {
        id: id.into(),
        title: id.into(),
        store: store.into(),
        playtime_seconds: Some(seconds),
        playtime_minutes: seconds / 60,
        routes,
        ..Default::default()
    }
}

fn put(conn: &mut Connection, game: &Game) {
    let mut game = game.clone();
    for (i, r) in game.routes.iter_mut().enumerate() {
        r.launch_target = format!("{}-{i}", game.id);
    }
    let game = &game;
    db::upsert_imported_games(conn, std::slice::from_ref(game)).unwrap();
    conn.execute(
        "UPDATE games SET playtimeSeconds=?,playtimeMinutes=?,lastPlayed=?,hidden=?,favorite=? WHERE id=?",
        params![
            game.playtime_seconds.unwrap_or(0),
            game.playtime_minutes,
            game.last_played,
            game.hidden,
            game.favorite,
            game.id
        ],
    )
    .unwrap();
}

fn setup() -> Db {
    Db::memory().unwrap()
}

#[test]
fn an_empty_library_gives_zeros_and_empty_lists() {
    let db = setup();
    let s = summarize(&db.lock(), false).unwrap();
    assert_eq!(s.counts, Counts::default());
    assert_eq!(s.playtime, Playtime::default());
    assert_eq!(s.completion, Completion::default());
    assert!(s.top.is_empty() && s.library.is_empty() && s.store_sources.is_empty());
}

#[test]
fn counts_playtime_average_and_completion() {
    let db = setup();
    let mut conn = db.lock();
    let mut a = game(
        "a",
        "Steam",
        3600,
        vec![route(STEAM, Some("1"), true, None)],
    );
    a.favorite = true;
    let b = game(
        "b",
        "Epic Games",
        7200,
        vec![route("epic", Some("b"), false, None)],
    );
    let c = game("c", "GOG", 0, vec![route("gog", Some("c"), false, None)]);
    let mut d = game("d", "GOG", 0, vec![route("gog", Some("d"), false, None)]);
    d.last_played = Some(5);
    for g in [&a, &b, &c, &d] {
        put(&mut conn, g);
    }
    let s = summarize(&conn, false).unwrap();
    assert_eq!(
        s.counts,
        Counts {
            all: 4,
            installed: 1,
            not_installed: 3,
            hidden: 0,
            favorite: 1
        }
    );
    assert_eq!(s.playtime.total_seconds, 10_800);
    assert_eq!(s.playtime.average_seconds, 5_400);
    assert_eq!(s.playtime.played_games, 2);
    assert_eq!(
        s.completion,
        Completion {
            played: 3,
            not_played: 1
        }
    );
    assert_eq!(
        s.top.iter().map(|t| t.game_id.as_str()).collect::<Vec<_>>(),
        ["b", "a"]
    );
    assert_eq!(s.top[0].percent, 66.7);
    assert_eq!(s.top[1].percent, 33.3);
}

#[test]
fn a_recorded_session_counts_as_played_even_without_time() {
    let db = setup();
    let mut conn = db.lock();
    put(
        &mut conn,
        &game("a", "GOG", 0, vec![route("gog", Some("a"), false, None)]),
    );
    conn.execute(
        "INSERT INTO play_sessions(gameId,startedAt,endedAt,seconds,source) VALUES('a',1,1,0,'launch')",
        [],
    )
    .unwrap();
    let s = summarize(&conn, false).unwrap();
    assert_eq!(
        s.completion,
        Completion {
            played: 1,
            not_played: 0
        }
    );
    assert_eq!(s.playtime.average_seconds, 0);
}

#[test]
fn hidden_games_are_left_out_unless_asked_for() {
    let db = setup();
    let mut conn = db.lock();
    let mut h = game(
        "h",
        "Steam",
        1000,
        vec![route(STEAM, Some("9"), true, None)],
    );
    h.hidden = true;
    put(&mut conn, &h);
    put(
        &mut conn,
        &game("v", "Steam", 500, vec![route(STEAM, Some("8"), true, None)]),
    );
    let without = summarize(&conn, false).unwrap();
    assert_eq!(without.counts.all, 1);
    assert_eq!(
        without.counts.hidden, 1,
        "hidden is always the library's number"
    );
    assert_eq!(without.playtime.total_seconds, 500);
    assert_eq!(
        without.library,
        [LibraryEntry {
            name: "Steam".into(),
            count: 1,
            percent: 100.0
        }]
    );
    assert_eq!(without.install_size.unknown, 1);
    let with = summarize(&conn, true).unwrap();
    assert!(with.include_hidden);
    assert_eq!(with.counts.all, 2);
    assert_eq!(with.playtime.total_seconds, 1500);
    assert_eq!(with.install_size.unknown, 2);
}

#[test]
fn the_larger_of_tracked_and_store_time_counts_and_is_never_added() {
    let db = setup();
    let mut conn = db.lock();
    put(
        &mut conn,
        &game(
            "t",
            "Steam",
            7200,
            vec![route(STEAM, Some("1"), true, None)],
        ),
    );
    put(
        &mut conn,
        &game(
            "s",
            "Steam",
            600,
            vec![route(STEAM, Some("2"), false, None)],
        ),
    );
    put(
        &mut conn,
        &game("n", "Steam", 0, vec![route(STEAM, Some("3"), false, None)]),
    );
    let store: HashMap<String, i64> = [
        ("1".into(), 3600),
        ("2".into(), 36_000),
        ("3".into(), 1800),
        ("99".into(), 5),
    ]
    .into();
    replace_store_playtime(&mut conn, STEAM, &store, &HashMap::new(), 1).unwrap();
    let s = summarize(&conn, false).unwrap();
    let by_id = |id: &str| s.top.iter().find(|t| t.game_id == id).unwrap().clone();
    assert_eq!(by_id("t").seconds, 7200);
    assert_eq!(by_id("t").store_seconds, Some(3600));
    assert_eq!(by_id("s").seconds, 36_000);
    assert_eq!(by_id("s").tracked_seconds, 600);
    assert_eq!(by_id("s").store_source.as_deref(), Some("Steam"));
    assert_eq!(
        by_id("n").seconds,
        1800,
        "store time alone makes a game played"
    );
    assert_eq!(s.playtime.total_seconds, 7200 + 36_000 + 1800);
    assert_eq!(
        s.completion,
        Completion {
            played: 3,
            not_played: 0
        }
    );
    assert_eq!(s.playtime.store_seconds, (36_000 - 600) + 1800);
    assert_eq!(s.store_sources, ["Steam"]);
    let tracked: i64 = conn
        .query_row("SELECT playtimeSeconds FROM games WHERE id='s'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(tracked, 600);
}

#[test]
fn replacing_store_playtime_drops_old_rows_and_zeros() {
    let db = setup();
    let mut conn = db.lock();
    replace_store_playtime(
        &mut conn,
        STEAM,
        &[("1".into(), 60), ("2".into(), 120)].into(),
        &HashMap::new(),
        1,
    )
    .unwrap();
    replace_store_playtime(
        &mut conn,
        STEAM,
        &[("2".into(), 180), ("3".into(), 0)].into(),
        &HashMap::new(),
        2,
    )
    .unwrap();
    let rows = app_playtime(&conn).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[&(STEAM.to_string(), "2".to_string())].seconds, 180);
    clear_store_playtime(&conn, STEAM).unwrap();
    assert!(app_playtime(&conn).unwrap().is_empty());
}

#[test]
fn the_library_counts_each_game_once_under_its_card_store() {
    let db = setup();
    let mut conn = db.lock();
    conn.execute(
        "INSERT INTO custom_launchers(id,name,iconKind,iconValue,color,executable,argsTemplate,targetKind,sortOrder,createdAt) VALUES('l1','My Launcher','builtin','rocket','#4f8cff','','{target}','folder',0,1)",
        [],
    )
    .unwrap();
    put(
        &mut conn,
        &game(
            "two",
            "Steam",
            0,
            vec![
                route(STEAM, Some("1"), false, None),
                route("gog", Some("g"), false, None),
            ],
        ),
    );
    put(
        &mut conn,
        &game("s2", "Steam", 0, vec![route(STEAM, Some("2"), false, None)]),
    );
    let mut labelled = route("local", None, true, None);
    labelled.launcher_id = Some("l1".into());
    put(&mut conn, &game("lab", "Custom", 0, vec![labelled]));
    put(
        &mut conn,
        &game("plain", "Custom", 0, vec![route("local", None, true, None)]),
    );
    let s = summarize(&conn, false).unwrap();
    let got: Vec<(&str, usize, f64)> = s
        .library
        .iter()
        .map(|e| (e.name.as_str(), e.count, e.percent))
        .collect();
    assert_eq!(
        got,
        [
            ("Steam", 2, 50.0),
            ("Custom", 1, 25.0),
            ("My Launcher", 1, 25.0)
        ]
    );
    assert_eq!(
        s.library.iter().map(|e| e.count).sum::<usize>(),
        s.counts.all
    );
}

#[test]
fn install_sizes_sum_the_known_ones_and_count_the_unknown() {
    let db = setup();
    let mut conn = db.lock();
    put(
        &mut conn,
        &game(
            "k",
            "Steam",
            0,
            vec![route(STEAM, Some("1"), true, Some("C:\\g\\k"))],
        ),
    );
    put(
        &mut conn,
        &game(
            "u",
            "Steam",
            0,
            vec![route(STEAM, Some("2"), true, Some("C:\\g\\u"))],
        ),
    );
    put(
        &mut conn,
        &game("np", "Steam", 0, vec![route(STEAM, Some("3"), true, None)]),
    );
    put(
        &mut conn,
        &game(
            "off",
            "Steam",
            0,
            vec![route(STEAM, Some("4"), false, Some("C:\\g\\off"))],
        ),
    );
    conn.execute(
        "INSERT INTO install_sizes(gameId,path,bytes,measuredAt,partial,source) VALUES('k','C:\\g\\k',1000,1,0,'scan')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO install_sizes(gameId,path,bytes,measuredAt,partial,source) VALUES('off','C:\\g\\off',5000,1,0,'scan')",
        [],
    )
    .unwrap();
    let s = summarize(&conn, false).unwrap();
    assert_eq!(s.counts.installed, 3);
    assert_eq!(
        s.install_size,
        InstallSize {
            bytes: 1000,
            known: 1,
            unknown: 2,
            partial: 0
        }
    );
}

#[test]
fn percentages_round_to_one_decimal_and_guard_zero() {
    assert_eq!(percent(1, 3), 33.3);
    assert_eq!(percent(2, 3), 66.7);
    assert_eq!(percent(5, 0), 0.0);
}

#[test]
fn the_top_list_is_capped() {
    let db = setup();
    let mut conn = db.lock();
    for i in 0..(TOP_LIMIT + 5) {
        put(
            &mut conn,
            &game(
                &format!("g{i:03}"),
                "GOG",
                100 + i as i64,
                vec![route("gog", Some(&format!("x{i}")), false, None)],
            ),
        );
    }
    let s = summarize(&conn, false).unwrap();
    assert_eq!(s.top.len(), TOP_LIMIT);
    assert_eq!(s.top[0].game_id, format!("g{:03}", TOP_LIMIT + 4));
}

fn row(seconds: i64, last_played: Option<i64>, updated_at: i64) -> StoreRow {
    StoreRow {
        seconds,
        last_played,
        updated_at,
    }
}

const H: i64 = 3600;

#[test]
fn effective_playtime_is_the_larger_figure_and_the_added_part_never_negative() {
    let t = combine(40 * H, None, &row(165 * H, None, 9));
    assert_eq!(
        (
            t.effective_seconds,
            t.added_seconds,
            t.seconds,
            t.tracked_seconds
        ),
        (165 * H, 125 * H, 165 * H, 40 * H)
    );
    assert_eq!(t.synced_at, 9);
    let t = combine(200 * H, None, &row(165 * H, None, 9));
    assert_eq!((t.effective_seconds, t.added_seconds), (200 * H, 0));
    let t = combine(165 * H, None, &row(165 * H, None, 9));
    assert_eq!((t.effective_seconds, t.added_seconds), (165 * H, 0));
    let t = combine(-5, None, &row(60, None, 9));
    assert_eq!((t.tracked_seconds, t.added_seconds), (0, 60));
}

#[test]
fn last_played_is_the_newer_of_tracked_and_steam() {
    let last = |tracked, steam| combine(0, tracked, &row(60, steam, 1)).effective_last_played;
    assert_eq!(last(Some(2_000), Some(5_000)), Some(5_000));
    assert_eq!(last(Some(9_000), Some(5_000)), Some(9_000));
    assert_eq!(last(None, Some(5_000)), Some(5_000));
    assert_eq!(last(Some(7), None), Some(7));
    assert_eq!(last(None, None), None);
    assert_eq!(last(Some(0), None), None);
}

fn steam_game(conn: &mut Connection, id: &str, tracked: i64, apps: &[&str]) {
    put(
        conn,
        &game(
            id,
            "Steam",
            tracked,
            apps.iter()
                .map(|a| route(STEAM, Some(a), false, None))
                .collect(),
        ),
    );
}

#[test]
fn additions_cover_each_game_with_a_positive_difference_and_use_the_largest_steam_route() {
    let db = setup();
    let mut conn = db.lock();
    steam_game(&mut conn, "more", 40 * H, &["1"]);
    steam_game(&mut conn, "same", 10 * H, &["2"]);
    steam_game(&mut conn, "less", 50 * H, &["3"]);
    steam_game(&mut conn, "linked", 5 * H, &["4", "5"]);
    steam_game(&mut conn, "none", 5 * H, &["6"]);
    let store: HashMap<String, i64> = [
        ("1".into(), 165 * H),
        ("2".into(), 10 * H),
        ("3".into(), 20 * H),
        ("4".into(), 30 * H),
        ("5".into(), 20 * H),
    ]
    .into();
    let last: HashMap<String, i64> = [("4".into(), 8_000), ("5".into(), 9_000)].into();
    replace_store_playtime(&mut conn, STEAM, &store, &last, 777).unwrap();

    let all = additions(&conn, None).unwrap();
    let by_id = |id: &str| all.iter().find(|a| a.game_id == id).cloned();
    assert_eq!(by_id("more").unwrap().seconds, 125 * H);
    assert_eq!(by_id("more").unwrap().synced_at, 777);
    assert!(by_id("same").is_none(), "a zero difference is hidden");
    assert!(by_id("less").is_none(), "never negative");
    assert!(by_id("none").is_none());
    let linked = by_id("linked").unwrap();
    assert_eq!(
        (linked.store_seconds, linked.seconds),
        (30 * H, 25 * H),
        "max across routes, not the sum"
    );
    assert_eq!(all.len(), 2);
    assert_eq!(additions(&conn, Some("more")).unwrap().len(), 1);
    assert!(additions(&conn, Some("same")).unwrap().is_empty());
    assert!(additions(&conn, Some("missing")).unwrap().is_empty());

    let times = store_times(&conn).unwrap();
    assert_eq!(times.len(), 4);
    assert_eq!(times["linked"].effective_seconds, 30 * H);
    assert_eq!(times["linked"].last_played, Some(9_000));
    assert_eq!(times["less"].effective_seconds, 50 * H);
    assert_eq!(times["less"].added_seconds, 0);
}

#[test]
fn reading_store_time_never_writes_to_tracked_tables() {
    let db = setup();
    let mut conn = db.lock();
    steam_game(&mut conn, "g", 600, &["1"]);
    db::insert_session(&conn, "g", 1_000_000, 600, "launch").unwrap();
    replace_store_playtime(
        &mut conn,
        STEAM,
        &[("1".into(), 9 * H)].into(),
        &[("1".into(), 5_000_000)].into(),
        3,
    )
    .unwrap();
    let snapshot = |conn: &Connection| -> (String, String) {
        let games: String = conn
            .query_row(
                "SELECT group_concat(id||':'||playtimeSeconds||':'||COALESCE(lastPlayed,''),'|') FROM games",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let sessions: String = conn
            .query_row(
                "SELECT group_concat(gameId||':'||seconds||':'||startedAt,'|') FROM play_sessions",
                [],
                |r| r.get(0),
            )
            .unwrap();
        (games, sessions)
    };
    let before = snapshot(&conn);
    store_times(&conn).unwrap();
    additions(&conn, None).unwrap();
    let stats = db::play_stats(&conn, "g", 10_000_000).unwrap();
    let page = crate::sessions::page(&conn, Some("g"), None, 10).unwrap();
    assert_eq!(snapshot(&conn), before);

    assert_eq!(stats.total_seconds, 9 * H);
    assert_eq!(stats.last_played, Some(5_000_000));
    assert_eq!(stats.session_count, 1);
    assert_eq!(stats.first_played, Some(1_000_000));
    assert_eq!(stats.store.as_ref().unwrap().added_seconds, 9 * H - 600);
    assert_eq!(page.sessions.len(), 1);
    assert_eq!(page.store_entries.len(), 1);
    assert_eq!(page.store_entries[0].seconds, 9 * H - 600);
    let later = crate::sessions::page(
        &conn,
        Some("g"),
        Some(crate::sessions::Cursor {
            started_at: 2_000_000,
            id: 99,
        }),
        10,
    )
    .unwrap();
    assert!(later.store_entries.is_empty());
}

#[test]
fn a_database_from_before_last_played_gains_the_column() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE store_playtime(source TEXT NOT NULL,appId TEXT NOT NULL,seconds INTEGER NOT NULL,updatedAt INTEGER NOT NULL,PRIMARY KEY(source,appId));INSERT INTO store_playtime VALUES('steam','1',60,5);",
    )
    .unwrap();
    migrate(&conn).unwrap();
    migrate(&conn).unwrap();
    let rows = app_playtime(&conn).unwrap();
    assert_eq!(
        rows[&(STEAM.to_string(), "1".to_string())],
        row(60, None, 5)
    );
}
