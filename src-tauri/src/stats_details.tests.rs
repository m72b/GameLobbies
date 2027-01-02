use super::*;
use crate::db::Db;
use rusqlite::params;

fn route(source: &str, app_id: &str) -> GameRoute {
    GameRoute {
        source_id: source.into(),
        store: "Steam".into(),
        app_id: Some(app_id.into()),
        launch_target: format!("{source}-{app_id}"),
        ..Default::default()
    }
}

fn game(id: &str, seconds: i64, routes: Vec<GameRoute>) -> Game {
    Game {
        id: id.into(),
        title: id.to_uppercase(),
        store: "Steam".into(),
        playtime_seconds: Some(seconds),
        playtime_minutes: seconds / 60,
        routes,
        ..Default::default()
    }
}

fn put(conn: &mut Connection, games: &[Game]) {
    db::upsert_imported_games(conn, games).unwrap();
    for g in games {
        conn.execute(
            "UPDATE games SET playtimeSeconds=?,playtimeMinutes=?,hidden=? WHERE id=?",
            params![
                g.playtime_seconds.unwrap_or(0),
                g.playtime_minutes,
                g.hidden,
                g.id
            ],
        )
        .unwrap();
    }
}

fn rate(conn: &Connection, id: &str, rating: f64) {
    conn.execute(
        "INSERT OR REPLACE INTO game_notes(gameId,rating,notes,updatedAt) VALUES(?,?,'',1)",
        params![id, rating],
    )
    .unwrap();
}

fn igdb(conn: &Connection, id: &str, json: &str) {
    conn.execute(
        "INSERT INTO game_metadata(gameId,igdbId,json,fetchedAt,source) VALUES(?,1,?,1,'auto')",
        params![id, json],
    )
    .unwrap();
}

fn wiki(conn: &Connection, id: &str, status: &str, json: &str) {
    conn.execute(
        "INSERT INTO wikimedia_match(gameId,qid,status,matchedBy,source,json,candidates,fetchedAt) VALUES(?,'Q1',?,'','auto',?,NULL,1)",
        params![id, status, json],
    )
    .unwrap();
}

fn finish(conn: &Connection, id: &str, date: Option<&str>) {
    conn.execute(
        "INSERT INTO game_completions(gameId,outcome,date,sessionId,finishSeconds,full,note,createdAt) VALUES(?,'completed',?,NULL,NULL,0,'',1)",
        params![id, date],
    )
    .unwrap();
}

#[test]
fn clearly_equal_genres_merge_and_others_stay_as_stored() {
    assert_eq!(genre_name("role-playing video game"), "Role-playing (RPG)");
    assert_eq!(genre_name("Role-playing (RPG)"), "Role-playing (RPG)");
    assert_eq!(genre_name("Adventure game"), "Adventure");
    assert_eq!(genre_name("first-person shooter"), "first-person shooter");
    let list = names(
        &serde_json::json!(["Adventure", "adventure game", " Indie ", 5, "", "indie"])
            .as_array()
            .unwrap()
            .clone(),
        true,
    );
    assert_eq!(list, ["Adventure", "Indie"]);
}

#[test]
fn years_come_from_milliseconds_or_the_start_of_a_date_and_odd_ones_are_dropped() {
    assert_eq!(year_of_ms(1_100_563_200_000), Some(2004));
    assert_eq!(year_of_ms(0), Some(1970));
    assert_eq!(year_of_ms(951_782_400_000), Some(2000), "29 February 2000");
    assert_eq!(
        year_of_ms(978_307_199_999),
        Some(2000),
        "the last moment of 2000"
    );
    assert_eq!(year_of_ms(-1), Some(1969));
    assert_eq!(year_of_ms(i64::MAX), None);
    assert_eq!(year_of_ms(i64::MIN), None);
    assert_eq!(year_of_text("1993-12-10"), Some(1993));
    assert_eq!(year_of_text("1985"), Some(1985));
    assert_eq!(year_of_text("85"), None);
    assert_eq!(year_of_text("abcd"), None);
    assert_eq!(year_of_text("0001-01-01"), None);
}

#[test]
fn a_platform_is_named_only_when_every_way_to_play_agrees() {
    let pc = game("a", 0, vec![route("steam", "1"), route("epic", "x")]);
    assert_eq!(game_platform(&pc).as_deref(), Some("PC"));
    let ps = game("b", 0, vec![route("playstation-account", "concept-1")]);
    assert_eq!(game_platform(&ps).as_deref(), Some("PlayStation"));
    let mut rom = route("rom", "r");
    rom.system = Some("ps2".into());
    assert_eq!(
        game_platform(&game("c", 0, vec![rom.clone()])).as_deref(),
        Some("PlayStation 2")
    );
    assert_eq!(
        game_platform(&game("d", 0, vec![route("steam", "1"), rom])),
        None
    );
    assert_eq!(game_platform(&game("e", 0, vec![route("rom", "r")])), None);
    let mut own = route("local", "x");
    own.launcher_id = Some("l1".into());
    assert_eq!(game_platform(&game("f", 0, vec![own])), None);
    let mut odd = route("rom", "r");
    odd.system = Some("not-a-system".into());
    assert_eq!(game_platform(&game("g", 0, vec![odd])), None);
    assert_eq!(game_platform(&game("h", 0, vec![])), None);
}

#[test]
fn your_games_are_the_played_rated_or_finished_ones() {
    let db = Db::memory().unwrap();
    let mut conn = db.lock();
    put(
        &mut conn,
        &[
            game("played", 600, vec![route("steam", "1")]),
            game("rated", 0, vec![route("steam", "2")]),
            game("finished", 0, vec![route("steam", "3")]),
            game("session", 0, vec![route("steam", "4")]),
            game("untouched", 0, vec![route("steam", "5")]),
        ],
    );
    rate(&conn, "rated", 4.5);
    finish(&conn, "finished", Some("2024-05-01"));
    finish(&conn, "finished", None);
    db::insert_session(&conn, "session", 1_700_000_000_000, 0, "launch").unwrap();
    db::insert_session(&conn, "played", 1_700_000_100_000, 600, "launch").unwrap();
    let d = details(&conn, false).unwrap();
    let ids: Vec<&str> = d.games.iter().map(|g| g.id.as_str()).collect();
    assert_eq!(ids, ["finished", "played", "rated", "session"]);
    assert_eq!(d.games[0].finished, 2);
    let played = ids.iter().position(|id| *id == "played").unwrap() as i64;
    assert_eq!(
        d.sessions,
        [[played, 1_700_000_100_000, 600]],
        "only sessions with time, pointing at their game"
    );
}

#[test]
fn ratings_make_a_histogram_and_an_average_and_odd_values_are_left_out() {
    let db = Db::memory().unwrap();
    let mut conn = db.lock();
    let ids = ["a", "b", "c", "d", "e", "f"];
    put(
        &mut conn,
        &ids.iter()
            .enumerate()
            .map(|(i, id)| game(id, 60, vec![route("steam", &i.to_string())]))
            .collect::<Vec<_>>(),
    );
    rate(&conn, "a", 0.5);
    rate(&conn, "b", 5.0);
    rate(&conn, "c", 5.0);
    rate(&conn, "d", 3.5);
    rate(&conn, "e", 3.3);
    rate(&conn, "f", 9.0);
    let d = details(&conn, false).unwrap();
    assert_eq!(d.ratings.counts, [1, 0, 0, 0, 0, 0, 1, 0, 0, 2]);
    assert_eq!(d.ratings.rated, 4);
    assert_eq!(d.ratings.average, Some(3.5));
    assert_eq!(d.games.iter().filter(|g| g.rating.is_some()).count(), 4);
}

#[test]
fn details_come_from_igdb_first_then_wikidata_and_broken_data_is_ignored() {
    let db = Db::memory().unwrap();
    let mut conn = db.lock();
    put(
        &mut conn,
        &[
            game("both", 60, vec![route("steam", "1")]),
            game("wiki", 60, vec![route("steam", "2")]),
            game("broken", 60, vec![route("steam", "3")]),
            game("missed", 60, vec![route("steam", "4")]),
        ],
    );
    igdb(
        &conn,
        "both",
        r#"{"igdbId":1,"name":"Both","genres":["Adventure","Puzzle"],"developers":[],"publishers":["Pub"],"releaseDate":1100563200000}"#,
    );
    wiki(
        &conn,
        "both",
        "matched",
        r#"{"qid":"Q1","label":"Both","genres":["platform game"],"developers":["Dev Studio"],"release":"1999-01-01"}"#,
    );
    wiki(
        &conn,
        "wiki",
        "matched",
        r#"{"qid":"Q2","label":"Wiki","genres":["role-playing video game","Adventure game"],"release":"1997"}"#,
    );
    igdb(&conn, "broken", "{not json");
    wiki(&conn, "broken", "matched", r#"{"genres":"Adventure"}"#);
    wiki(
        &conn,
        "missed",
        "none",
        r#"{"qid":"Q3","label":"Missed","genres":["Puzzle"]}"#,
    );
    let d = details(&conn, false).unwrap();
    let get = |id: &str| d.games.iter().find(|g| g.id == id).unwrap();
    assert_eq!(get("both").genres, ["Adventure", "Puzzle"]);
    assert_eq!(
        get("both").developers,
        ["Dev Studio"],
        "filled from Wikidata"
    );
    assert_eq!(get("both").publishers, ["Pub"]);
    assert_eq!(get("both").year, Some(2004));
    assert_eq!(get("wiki").genres, ["Role-playing (RPG)", "Adventure"]);
    assert_eq!(get("wiki").year, Some(1997));
    assert!(get("broken").genres.is_empty() && get("broken").year.is_none());
    assert!(
        get("missed").genres.is_empty(),
        "only matched Wikidata items"
    );
    assert_eq!(d.with_genres, 2);
    assert_eq!(d.with_year, 2);
    assert_eq!(
        d.genres
            .iter()
            .map(|g| (g.name.as_str(), g.games))
            .collect::<Vec<_>>(),
        [("Adventure", 2), ("Puzzle", 1), ("Role-playing (RPG)", 1)]
    );
}

#[test]
fn groups_count_games_and_average_only_the_rated_ones() {
    let db = Db::memory().unwrap();
    let mut conn = db.lock();
    put(
        &mut conn,
        &[
            game("a", 60, vec![route("steam", "1")]),
            game("b", 60, vec![route("steam", "2")]),
            game("c", 60, vec![route("playstation-account", "3")]),
        ],
    );
    for (id, year) in [("a", "1995"), ("b", "1999"), ("c", "2003")] {
        wiki(
            &conn,
            id,
            "matched",
            &format!(
                r#"{{"qid":"Q1","label":"x","developers":["Studio","studio"],"publishers":["P {id}"],"release":"{year}"}}"#
            ),
        );
    }
    rate(&conn, "a", 4.0);
    rate(&conn, "b", 3.0);
    let d = details(&conn, false).unwrap();
    assert_eq!(
        d.developers,
        [GroupStat {
            name: "Studio".into(),
            games: 3,
            rated: 2,
            average: Some(3.5)
        }]
    );
    assert_eq!(d.publishers.len(), 3);
    assert_eq!(
        d.decades,
        [
            DecadeStat {
                decade: 2000,
                games: 1,
                rated: 0,
                average: None
            },
            DecadeStat {
                decade: 1990,
                games: 2,
                rated: 2,
                average: Some(3.5)
            }
        ]
    );
    assert_eq!(
        d.platforms
            .iter()
            .map(|p| (p.name.as_str(), p.games))
            .collect::<Vec<_>>(),
        [("PC", 2), ("PlayStation", 1)]
    );
    assert_eq!(d.platform_unknown, 0);
}

#[test]
fn hidden_games_are_left_out_unless_asked_for() {
    let db = Db::memory().unwrap();
    let mut conn = db.lock();
    let mut h = game("h", 60, vec![route("steam", "1")]);
    h.hidden = true;
    put(&mut conn, &[h, game("v", 60, vec![route("steam", "2")])]);
    rate(&conn, "h", 5.0);
    db::insert_session(&conn, "h", 1_700_000_000_000, 60, "launch").unwrap();
    let without = details(&conn, false).unwrap();
    assert_eq!(without.games.len(), 1);
    assert!(without.sessions.is_empty());
    assert_eq!(without.ratings.rated, 0);
    let with = details(&conn, true).unwrap();
    assert!(with.include_hidden);
    assert_eq!(with.games.len(), 2);
    assert_eq!(with.sessions.len(), 1);
    assert_eq!(with.ratings.rated, 1);
}

#[test]
fn an_empty_library_gives_empty_details() {
    let db = Db::memory().unwrap();
    let d = details(&db.lock(), false).unwrap();
    assert!(d.games.is_empty() && d.sessions.is_empty() && d.genres.is_empty());
    assert_eq!(d.ratings.counts, [0; 10]);
    assert_eq!(d.ratings.average, None);
}

#[test]
fn a_large_library_is_summarized_quickly() {
    let db = Db::memory().unwrap();
    let mut conn = db.lock();
    let games: Vec<Game> = (0..3000)
        .map(|i| {
            game(
                &format!("g{i:04}"),
                3600 + i,
                vec![route("steam", &i.to_string())],
            )
        })
        .collect();
    put(&mut conn, &games);
    let tx = conn.transaction().unwrap();
    for i in 0..3000i64 {
        let id = format!("g{i:04}");
        tx.execute(
            "INSERT INTO game_metadata(gameId,igdbId,json,fetchedAt,source) VALUES(?,1,?,1,'auto')",
            params![id, format!(r#"{{"igdbId":{i},"name":"G","genres":["Adventure","Indie","Puzzle"],"developers":["Dev {}"],"publishers":["Pub {}"],"releaseDate":{}}}"#, i % 97, i % 41, 946_684_800_000 + i * 86_400_000)],
        )
        .unwrap();
        if i % 3 == 0 {
            tx.execute(
                "INSERT INTO game_notes(gameId,rating,notes,updatedAt) VALUES(?,?,'',1)",
                params![id, 0.5 * ((i % 10) + 1) as f64],
            )
            .unwrap();
        }
    }
    for s in 0..20_000i64 {
        tx.execute(
            "INSERT INTO play_sessions(gameId,startedAt,endedAt,seconds,source) VALUES(?,?,?,?,'launch')",
            params![format!("g{:04}", s % 3000), 1_600_000_000_000 + s * 3_600_000, 1_600_000_000_000 + s * 3_600_000 + 1_800_000, 1800],
        )
        .unwrap();
    }
    tx.commit().unwrap();
    let started = std::time::Instant::now();
    let d = details(&conn, false).unwrap();
    let details_ms = started.elapsed().as_millis();
    let started = std::time::Instant::now();
    stats::summarize(&conn, false).unwrap();
    let summary_ms = started.elapsed().as_millis();
    println!(
        "stats for 3000 games and 20000 sessions: details {details_ms} ms, summary {summary_ms} ms"
    );
    assert_eq!(d.games.len(), 3000);
    assert_eq!(d.sessions.len(), 20_000);
    assert_eq!(d.ratings.rated, 1000);
}

#[test]
fn the_same_games_under_two_series_names_show_once() {
    let game = |series: &[&str]| StatsGame {
        series: series.iter().map(|s| s.to_string()).collect(),
        ..Default::default()
    };
    let games = [
        game(&["Souls", "FromSoftware"]),
        game(&["Souls", "FromSoftware"]),
        game(&["Halo", "Xbox"]),
        game(&["Halo", "Xbox"]),
        game(&["Xbox"]),
    ];
    let mut series = group(&games, |g| &g.series);
    drop_same_series(&mut series, &games);
    let names: Vec<&str> = series.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Xbox", "Halo", "Souls"]);
}

#[test]
fn series_and_countries_are_grouped_and_older_details_counted() {
    let db = Db::memory().unwrap();
    let mut conn = db.lock();
    put(
        &mut conn,
        &[
            game("y0", 60, vec![route("steam", "1")]),
            game("y1", 60, vec![route("steam", "2")]),
            game("solo", 60, vec![route("steam", "3")]),
            game("old", 60, vec![route("steam", "4")]),
            game("wiki", 60, vec![route("steam", "5")]),
            game("odd", 60, vec![route("steam", "6")]),
        ],
    );
    igdb(
        &conn,
        "y0",
        r#"{"igdbId":1,"name":"Y0","series":["Yakuza","Like a Dragon"],"developerCountries":[392],"shape":3}"#,
    );
    igdb(
        &conn,
        "y1",
        r#"{"igdbId":2,"name":"Y1","series":["yakuza"],"developerCountries":[392,826,392],"shape":3}"#,
    );
    igdb(
        &conn,
        "solo",
        r#"{"igdbId":3,"name":"Solo","series":["Alone"],"developerCountries":[840],"shape":3}"#,
    );
    igdb(
        &conn,
        "old",
        r#"{"igdbId":4,"name":"Old","genres":["Puzzle"],"shape":2}"#,
    );
    wiki(
        &conn,
        "wiki",
        "matched",
        r#"{"qid":"Q1","label":"W","developers":["Dev"]}"#,
    );
    igdb(
        &conn,
        "odd",
        r#"{"igdbId":6,"name":"Odd","series":[5,""],"developerCountries":[0,1000,"392",-1,3.5],"shape":3}"#,
    );
    rate(&conn, "y0", 4.0);
    rate(&conn, "y1", 3.0);
    let d = details(&conn, false).unwrap();
    assert_eq!(
        d.series,
        [GroupStat {
            name: "Yakuza".into(),
            games: 2,
            rated: 2,
            average: Some(3.5)
        }],
        "a series needs two of your games"
    );
    assert_eq!(
        d.countries,
        [
            CountryStat {
                code: 392,
                games: 2,
                rated: 2,
                average: Some(3.5)
            },
            CountryStat {
                code: 826,
                games: 1,
                rated: 1,
                average: Some(3.0)
            },
            CountryStat {
                code: 840,
                games: 1,
                rated: 0,
                average: None
            }
        ]
    );
    let get = |id: &str| d.games.iter().find(|g| g.id == id).unwrap();
    assert_eq!(get("y1").countries, [392, 826]);
    assert!(get("odd").series.is_empty() && get("odd").countries.is_empty());
    assert!(get("wiki").series.is_empty() && get("wiki").countries.is_empty());
    assert_eq!((d.with_series, d.with_countries), (3, 3));
    assert_eq!(d.older_details, 1, "only the matched game with shape 2");
}
