use super::*;
use crate::accounts::http::{MAX_NAME_CHARS, MAX_RESPONSE_BYTES};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const KEY: &str = "0123456789abcdef0123456789abcdef";
const STEAM_ID: &str = "76561197960287930";

type Seen = Arc<Mutex<Vec<String>>>;

async fn serve(status: u16, body: String) -> (String, Seen) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen: Seen = Arc::default();
    let log = seen.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let body = body.clone();
            let log = log.clone();
            tokio::spawn(async move {
                let mut raw = Vec::new();
                let mut buf = [0u8; 4096];
                while !raw.windows(4).any(|w| w == b"\r\n\r\n") {
                    match socket.read(&mut buf).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => raw.extend_from_slice(&buf[..n]),
                    }
                }
                let head = String::from_utf8_lossy(&raw).to_string();
                log.lock()
                    .unwrap()
                    .push(head.lines().next().unwrap_or_default().to_string());
                let out = format!(
                    "HTTP/1.1 {status} X\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(out.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    (format!("http://127.0.0.1:{port}"), seen)
}

fn assert_no_credentials(text: &str) {
    assert!(!text.contains(KEY), "key leaked: {text}");
    assert!(!text.contains(STEAM_ID), "SteamID leaked: {text}");
    assert!(!text.contains("key="), "query leaked: {text}");
}

fn apps(list: &[(&str, &str)]) -> OwnedList {
    OwnedList {
        ids: list.iter().map(|(id, _)| id.to_string()).collect(),
        apps: list
            .iter()
            .map(|(id, name)| OwnedApp {
                app_id: id.to_string(),
                name: name.to_string(),
            })
            .collect(),
        playtime: Default::default(),
        last_played: Default::default(),
    }
}

#[test]
fn responses_are_parsed_cleaned_and_deduplicated() {
    let body = br#"{"response":{"game_count":5,"games":[
            {"appid":10,"name":"  Counter-Strike \n","playtime_forever":5},
            {"appid":10,"name":"Duplicate"},
            {"appid":0,"name":"Zero"},
            {"appid":20},
            {"appid":30,"name":"Bidi\u202e text\u0007"},
            {"appid":40,"name":"   "}
        ]}}"#;
    let got = parse_owned(body).unwrap();
    assert_eq!(
        got.apps,
        apps(&[("10", "Counter-Strike"), ("30", "Bidi text")]).apps
    );
    let mut ids: Vec<_> = got.ids.iter().cloned().collect();
    ids.sort();
    assert_eq!(ids, ["10", "20", "30", "40"]);
    let long = format!(
        r#"{{"response":{{"games":[{{"appid":1,"name":"{}"}}]}}}}"#,
        "x".repeat(500)
    );
    assert_eq!(
        parse_owned(long.as_bytes()).unwrap().apps[0].name.len(),
        MAX_NAME_CHARS
    );
}

#[test]
fn private_profiles_and_bad_bodies_are_errors() {
    for body in [
        &br#"{"response":{}}"#[..],
        br#"{"response":{"game_count":0,"games":[]}}"#,
        br#"{}"#,
    ] {
        assert_eq!(parse_owned(body), Err(FetchError::Private));
    }
    assert!(matches!(
        parse_owned(b"<html>"),
        Err(FetchError::Invalid(_))
    ));
    assert!(FetchError::Private
        .message()
        .starts_with("Steam profile game details are private"));
    assert!(FetchError::Rejected.message().starts_with("Key rejected"));
}

#[tokio::test]
async fn the_request_uses_the_documented_endpoint_and_parses_the_games() {
    let (base, seen) = serve(
        200,
        r#"{"response":{"game_count":1,"games":[{"appid":570,"name":"Dota 2"}]}}"#.into(),
    )
    .await;
    let got = fetch_owned(&Endpoint::local(&base), KEY, STEAM_ID)
        .await
        .unwrap();
    assert_eq!(got, apps(&[("570", "Dota 2")]));
    let line = seen.lock().unwrap()[0].clone();
    assert!(
        line.starts_with("GET /IPlayerService/GetOwnedGames/v1/?"),
        "{line}"
    );
    for part in [
        format!("key={KEY}"),
        format!("steamid={STEAM_ID}"),
        "include_appinfo=1".into(),
        "include_played_free_games=1".into(),
        "format=json".into(),
    ] {
        assert!(line.contains(&part), "{part} missing in {line}");
    }
}

#[tokio::test]
async fn failures_map_to_fixed_messages_without_credentials() {
    for (status, body, expected) in [
        (401, "", FetchError::Rejected),
        (403, "<html>Forbidden</html>", FetchError::Rejected),
        (429, "", FetchError::RateLimited),
        (500, "", FetchError::Status(500)),
        (200, r#"{"response":{}}"#, FetchError::Private),
    ] {
        let (base, _) = serve(status, body.into()).await;
        let e = fetch_owned(&Endpoint::local(&base), KEY, STEAM_ID)
            .await
            .unwrap_err();
        assert_eq!(e, expected);
        assert_no_credentials(&e.message());
    }
    let (base, _) = serve(200, "x".repeat(MAX_RESPONSE_BYTES + 1)).await;
    let e = fetch_owned(&Endpoint::local(&base), KEY, STEAM_ID)
        .await
        .unwrap_err();
    assert!(matches!(e, FetchError::Invalid(_)));
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let e = fetch_owned(
        &Endpoint::local(&format!("http://127.0.0.1:{port}")),
        KEY,
        STEAM_ID,
    )
    .await
    .unwrap_err();
    assert!(matches!(e, FetchError::Network(_)), "{e:?}");
    assert_no_credentials(&e.message());
}

#[tokio::test]
async fn production_requests_only_go_to_the_steam_api_over_https() {
    let endpoint = Endpoint::production();
    assert_eq!(endpoint.url.scheme(), "https");
    assert_eq!(endpoint.url.host_str(), Some(HOST));
    let bad = Endpoint {
        url: url::Url::parse("http://api.steampowered.com/x").unwrap(),
        https_only: true,
    };
    assert!(matches!(
        fetch_owned(&bad, KEY, STEAM_ID).await,
        Err(FetchError::Invalid(_))
    ));
}

#[test]
fn scans_are_throttled() {
    let now = 10 * REFRESH_AFTER_MS;
    let at = |attempted_at: i64, ok: bool, rejected: bool| ImportState {
        attempted_at,
        status: Some(ImportStatus {
            ok,
            message: String::new(),
            checked_at: attempted_at,
            needs_new_credentials: rejected,
        }),
        ..Default::default()
    };
    assert!(is_due(&ImportState::default(), now));
    assert!(!is_due(&at(now - REFRESH_AFTER_MS + 1, true, false), now));
    assert!(is_due(&at(now - REFRESH_AFTER_MS, true, false), now));
    assert!(!is_due(&at(now - RETRY_AFTER_MS + 1, false, false), now));
    assert!(is_due(&at(now - RETRY_AFTER_MS, false, false), now));
    assert!(!is_due(&at(now - 5 * REFRESH_AFTER_MS, false, true), now));
    assert!(is_due(&at(now + 1000, true, false), now));
}

fn installed(app: &str, title: &str) -> Game {
    single_route_game(
        format!("steam:{app}"),
        title.into(),
        "Steam",
        Some(steam::cover(app)),
        GameRoute {
            source_id: "steam".into(),
            store: "Steam".into(),
            launch_target: format!("steam://run/{app}"),
            app_id: Some(app.into()),
            install_path: Some(format!(r"C:\Steam\steamapps\common\{app}")),
            installed: Some(true),
            install_states: crate::importers::states("steam-installed", true),
            ..Default::default()
        },
    )
}

#[test]
fn owned_games_are_merged_without_duplicates_or_overwriting_user_data() {
    let database = db::Db::memory().unwrap();
    let mut conn = database.lock();
    db::upsert_imported_games(&mut conn, &[installed("570", "Dota 2")]).unwrap();
    db::upsert_imported_games(
        &mut conn,
        &[owned_game(&apps(&[("10", "Counter-Strike")]).apps[0])],
    )
    .unwrap();
    conn.execute(
        "UPDATE games SET title='CS 1.6',favorite=1,cover='lobby-cover://mine.png',playtimeSeconds=600 WHERE id='steam:10'",
        [],
    )
    .unwrap();
    let before_570 = db::get_game(&conn, "steam:570").unwrap().unwrap();

    let status = apply(
        &mut conn,
        &Ok(apps(&[
            ("570", "Dota 2 (Steam)"),
            ("10", "Counter-Strike"),
            ("20", "Team Fortress"),
        ])),
        1000,
    )
    .unwrap();
    assert!(status.ok);
    assert_eq!(status.message, "3 owned games on Steam · 2 not installed");

    assert_eq!(
        db::get_game(&conn, "steam:570").unwrap().unwrap(),
        before_570
    );
    let cs = db::get_game(&conn, "steam:10").unwrap().unwrap();
    assert_eq!(cs.title, "CS 1.6");
    assert!(cs.favorite);
    assert_eq!(cs.cover.as_deref(), Some("lobby-cover://mine.png"));
    assert_eq!(cs.playtime_seconds, Some(600));
    assert_eq!(cs.routes.len(), 1);
    let tf = db::get_game(&conn, "steam:20").unwrap().unwrap();
    assert_eq!(tf.title, "Team Fortress");
    assert_eq!(
        tf.cover.as_deref(),
        Some("https://cdn.akamai.steamstatic.com/steam/apps/20/library_600x900.jpg")
    );
    let route = &tf.routes[0];
    assert_eq!(
        (route.owned, route.installed, route.launch_target.as_str()),
        (Some(true), Some(false), "steam://run/20")
    );
    assert!(crate::validation::renderer_link_ok(&route.launch_target));
    assert_eq!(
        crate::launch::validate_launch_uri(&route.launch_target).unwrap(),
        "steam://run/20"
    );
    assert_eq!(db::game_count(&conn).unwrap(), 3);

    db::reconcile_installed_source(&mut conn, "steam-installed", &[installed("570", "Dota 2")])
        .unwrap();
    let tf = db::get_game(&conn, "steam:20").unwrap().unwrap();
    assert_eq!(
        (tf.routes[0].owned, tf.routes[0].installed),
        (Some(true), Some(false))
    );
}

#[test]
fn failures_keep_the_previous_list_and_record_a_status() {
    let database = db::Db::memory().unwrap();
    let mut conn = database.lock();
    apply(&mut conn, &Ok(apps(&[("10", "A"), ("20", "B")])), 1000).unwrap();
    for e in [
        FetchError::Private,
        FetchError::Rejected,
        FetchError::Network("x"),
    ] {
        let status = apply(&mut conn, &Err(e.clone()), 2000).unwrap();
        assert!(!status.ok);
        assert_eq!(status.message, e.message());
        assert_eq!(status.needs_new_credentials, e == FetchError::Rejected);
        let state = load_import_state(&conn).unwrap();
        assert_eq!(state.app_ids, ["10", "20"]);
        assert_eq!(state.attempted_at, 2000);
        assert_eq!(db::game_count(&conn).unwrap(), 2);
    }
}

#[test]
fn games_no_longer_owned_and_a_removed_import_are_cleaned_up() {
    let database = db::Db::memory().unwrap();
    let mut conn = database.lock();
    db::upsert_imported_games(&mut conn, &[owned_game(&apps(&[("99", "Legacy")]).apps[0])])
        .unwrap();
    apply(
        &mut conn,
        &Ok(apps(&[("10", "A"), ("20", "B"), ("30", "C")])),
        1000,
    )
    .unwrap();
    conn.execute("UPDATE games SET favorite=1 WHERE id='steam:30'", [])
        .unwrap();
    apply(&mut conn, &Ok(apps(&[("10", "A"), ("30", "C")])), 2000).unwrap();
    assert!(db::get_game(&conn, "steam:20").unwrap().is_none());
    assert_eq!(load_import_state(&conn).unwrap().app_ids, ["10", "30"]);

    assert_eq!(undo(&mut conn).unwrap(), 1);
    assert!(db::get_game(&conn, "steam:10").unwrap().is_none());
    let kept = db::get_game(&conn, "steam:30").unwrap().unwrap();
    assert!(kept.favorite);
    assert_eq!(kept.routes[0].owned, None);
    assert!(db::get_game(&conn, "steam:99").unwrap().is_some());
    assert_eq!(load_import_state(&conn).unwrap(), ImportState::default());
}

fn many(n: usize) -> OwnedList {
    let list: Vec<(String, String)> = (1..=n)
        .map(|i| (i.to_string(), format!("Game {i}")))
        .collect();
    let refs: Vec<(&str, &str)> = list.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    apps(&refs)
}

#[test]
fn nameless_entries_change_nothing() {
    let body = br#"{"response":{"games":[{"appid":10},{"appid":20,"name":""}]}}"#;
    assert!(matches!(parse_owned(body), Err(FetchError::Invalid(_))));
    let database = db::Db::memory().unwrap();
    let mut conn = database.lock();
    apply(&mut conn, &Ok(apps(&[("10", "A"), ("20", "B")])), 1000).unwrap();
    let status = apply(&mut conn, &parse_owned(body), 2000).unwrap();
    assert!(!status.ok);
    assert_eq!(db::game_count(&conn).unwrap(), 2);
    assert_eq!(load_import_state(&conn).unwrap().app_ids, ["10", "20"]);
    let mut partial = apps(&[("10", "A")]);
    partial.ids.insert("20".into());
    apply(&mut conn, &Ok(partial), 3000).unwrap();
    assert!(db::get_game(&conn, "steam:20").unwrap().is_some());
    assert_eq!(load_import_state(&conn).unwrap().app_ids, ["10", "20"]);
}

#[test]
fn a_far_smaller_list_is_held_back_until_a_second_fetch_agrees() {
    let database = db::Db::memory().unwrap();
    let mut conn = database.lock();
    apply(&mut conn, &Ok(many(100)), 1000).unwrap();
    assert_eq!(db::game_count(&conn).unwrap(), 100);
    let status = apply(&mut conn, &Ok(apps(&[("1", "Game 1")])), 2000).unwrap();
    assert!(status.ok);
    assert_eq!(status.message, HELD_BACK_MESSAGE);
    assert_eq!(db::game_count(&conn).unwrap(), 100);
    let state = load_import_state(&conn).unwrap();
    assert_eq!(state.app_ids.len(), 100);
    assert_eq!(state.pending_gone.len(), 99);
    apply(&mut conn, &Ok(many(100)), 3000).unwrap();
    assert!(load_import_state(&conn).unwrap().pending_gone.is_empty());
    assert_eq!(db::game_count(&conn).unwrap(), 100);
    apply(&mut conn, &Ok(apps(&[("1", "Game 1")])), 4000).unwrap();
    assert_eq!(db::game_count(&conn).unwrap(), 100);
    let status = apply(
        &mut conn,
        &Ok(apps(&[("1", "Game 1")])),
        4000 + 6 * 60 * 60 * 1000,
    )
    .unwrap();
    assert_eq!(status.message, "1 owned game on Steam · 1 not installed");
    assert_eq!(db::game_count(&conn).unwrap(), 1);
    let state = load_import_state(&conn).unwrap();
    assert_eq!(state.app_ids, ["1"]);
    assert!(state.pending_gone.is_empty());
}

const SIX_HOURS: i64 = 6 * 60 * 60 * 1000;

#[test]
fn a_second_fetch_within_six_hours_does_not_confirm_a_mass_removal() {
    let database = db::Db::memory().unwrap();
    let mut conn = database.lock();
    apply(&mut conn, &Ok(many(100)), 1000).unwrap();
    let tiny = apps(&[("1", "Game 1")]);
    apply(&mut conn, &Ok(tiny.clone()), 2000).unwrap();
    let state = load_import_state(&conn).unwrap();
    assert_eq!((state.pending_since, state.pending_gone.len()), (2000, 99));
    for at in [3000, 2000 + SIX_HOURS - 1] {
        let status = apply(&mut conn, &Ok(tiny.clone()), at).unwrap();
        assert_eq!(status.message, HELD_BACK_MESSAGE);
        assert_eq!(db::game_count(&conn).unwrap(), 100);
        assert_eq!(load_import_state(&conn).unwrap().pending_since, 2000);
    }
    apply(&mut conn, &Ok(many(100)), 4000).unwrap();
    let state = load_import_state(&conn).unwrap();
    assert!(state.pending_gone.is_empty());
    assert_eq!(state.pending_since, 0);
}

#[test]
fn two_different_partial_responses_do_not_confirm_each_other() {
    let database = db::Db::memory().unwrap();
    let mut conn = database.lock();
    apply(&mut conn, &Ok(many(100)), 1000).unwrap();
    let part = |from: usize| {
        let list: Vec<(String, String)> = (from..from + 10)
            .map(|i| (i.to_string(), format!("Game {i}")))
            .collect();
        let refs: Vec<(&str, &str)> = list.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        apps(&refs)
    };
    apply(&mut conn, &Ok(part(1)), 2000).unwrap();
    let status = apply(&mut conn, &Ok(part(51)), 2000 + SIX_HOURS).unwrap();
    assert_eq!(status.message, HELD_BACK_MESSAGE);
    assert_eq!(db::game_count(&conn).unwrap(), 100);
    assert_eq!(
        load_import_state(&conn).unwrap().pending_since,
        2000 + SIX_HOURS
    );
}

#[test]
fn an_agreeing_fetch_after_six_hours_applies_the_removal() {
    let database = db::Db::memory().unwrap();
    let mut conn = database.lock();
    apply(&mut conn, &Ok(many(100)), 1000).unwrap();
    let tiny = apps(&[("1", "Game 1")]);
    apply(&mut conn, &Ok(tiny.clone()), 2000).unwrap();
    let status = apply(&mut conn, &Ok(tiny), 2000 + SIX_HOURS).unwrap();
    assert_eq!(status.message, "1 owned game on Steam · 1 not installed");
    assert_eq!(db::game_count(&conn).unwrap(), 1);
    let state = load_import_state(&conn).unwrap();
    assert_eq!(state.app_ids, ["1"]);
    assert!(state.pending_gone.is_empty());
    assert_eq!(state.pending_since, 0);
}

#[test]
fn a_route_the_import_did_not_create_is_never_tracked() {
    let database = db::Db::memory().unwrap();
    let mut conn = database.lock();
    let mut pre = owned_game(&apps(&[("77", "Mine")]).apps[0]);
    pre.routes[0].owned = None;
    db::upsert_imported_games(&mut conn, &[pre]).unwrap();
    apply(&mut conn, &Ok(apps(&[("10", "A"), ("77", "Mine")])), 1000).unwrap();
    assert_eq!(load_import_state(&conn).unwrap().app_ids, ["10"]);
    apply(&mut conn, &Ok(apps(&[("10", "A")])), 2000).unwrap();
    assert!(db::get_game(&conn, "steam:77").unwrap().is_some());
}
#[test]
fn a_manual_igdb_match_is_user_data() {
    let database = db::Db::memory().unwrap();
    let mut conn = database.lock();
    apply(
        &mut conn,
        &Ok(apps(&[("10", "A"), ("20", "B"), ("30", "C")])),
        1000,
    )
    .unwrap();
    for (id, source) in [("steam:10", "user"), ("steam:20", "auto")] {
        conn.execute(
            "INSERT INTO game_metadata(gameId,igdbId,json,fetchedAt,source) VALUES(?,1,NULL,0,?)",
            [id, source],
        )
        .unwrap();
    }
    apply(&mut conn, &Ok(apps(&[("30", "C")])), 2000).unwrap();
    let kept = db::get_game(&conn, "steam:10").unwrap().unwrap();
    assert_eq!(kept.routes[0].owned, None);
    assert!(db::get_game(&conn, "steam:20").unwrap().is_none());
}

#[test]
fn installed_games_are_never_tracked_or_dropped() {
    let database = db::Db::memory().unwrap();
    let mut conn = database.lock();
    db::upsert_imported_games(&mut conn, &[installed("570", "Dota 2")]).unwrap();
    apply(
        &mut conn,
        &Ok(apps(&[("570", "Dota 2"), ("10", "A")])),
        1000,
    )
    .unwrap();
    assert_eq!(load_import_state(&conn).unwrap().app_ids, ["10"]);
    apply(&mut conn, &Ok(apps(&[("10", "A")])), 2000).unwrap();
    assert!(db::get_game(&conn, "steam:570").unwrap().unwrap().routes[0].installed == Some(true));
    assert_eq!(undo(&mut conn).unwrap(), 1);
    assert!(db::get_game(&conn, "steam:570").unwrap().is_some());
}

#[test]
fn rtime_last_played_is_parsed_into_ms_and_stored_with_the_playtime() {
    let body = br#"{"response":{"games":[
            {"appid":10,"name":"CS","playtime_forever":90,"rtime_last_played":1700000000},
            {"appid":20,"name":"Never","playtime_forever":5,"rtime_last_played":0},
            {"appid":30,"name":"Old","playtime_forever":5,"rtime_last_played":12},
            {"appid":40,"name":"Text","playtime_forever":5,"rtime_last_played":"1700000000"},
            {"appid":50,"name":"Future","playtime_forever":5,"rtime_last_played":4000000000},
            {"appid":60,"name":"Missing","playtime_forever":5}
        ]}}"#;
    let list = parse_owned(body).unwrap();
    assert_eq!(list.last_played["10"], 1_700_000_000_000);
    assert_eq!(list.last_played.len(), 2);
    let database = db::Db::memory().unwrap();
    let mut conn = database.lock();
    let now = 1_800_000_000_000;
    apply(&mut conn, &Ok(list), now).unwrap();
    let stored: Vec<(String, Option<i64>)> = {
        let mut stmt = conn
            .prepare("SELECT appId,lastPlayed FROM store_playtime ORDER BY appId")
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    assert_eq!(
        stored.iter().find(|r| r.0 == "10").unwrap().1,
        Some(1_700_000_000_000)
    );
    assert_eq!(stored.iter().find(|r| r.0 == "50").unwrap().1, None);
    assert_eq!(stored.len(), 6);
}

#[test]
fn playtime_forever_is_parsed_into_seconds_for_named_and_unnamed_apps() {
    let body = br#"{"response":{"games":[
            {"appid":10,"name":"CS","playtime_forever":90},
            {"appid":20,"playtime_forever":5},
            {"appid":30,"name":"Never played","playtime_forever":0},
            {"appid":40,"name":"No field"},
            {"appid":50,"name":"Odd","playtime_forever":-3},
            {"appid":60,"name":"Text","playtime_forever":"12"},
            {"appid":70,"name":"Huge","playtime_forever":99999999999}
        ]}}"#;
    let got = parse_owned(body).unwrap();
    let mut times: Vec<_> = got.playtime.iter().map(|(k, v)| (k.as_str(), *v)).collect();
    times.sort();
    assert_eq!(
        times,
        [
            ("10", 5400),
            ("20", 300),
            ("70", MAX_PLAYTIME_MINUTES as i64 * 60)
        ]
    );
}

#[test]
fn store_playtime_is_saved_apart_from_tracked_playtime_and_never_double_counted() {
    let database = db::Db::memory().unwrap();
    let mut conn = database.lock();
    db::upsert_imported_games(&mut conn, &[installed("570", "Dota 2")]).unwrap();
    conn.execute(
        "UPDATE games SET playtimeSeconds=7200 WHERE id='steam:570'",
        [],
    )
    .unwrap();
    let mut list = apps(&[("570", "Dota 2"), ("10", "Counter-Strike")]);
    list.playtime = [("570".to_string(), 3600), ("10".to_string(), 600)].into();
    assert!(apply(&mut conn, &Ok(list), 1000).unwrap().ok);

    assert_eq!(
        db::get_game(&conn, "steam:570")
            .unwrap()
            .unwrap()
            .playtime_seconds,
        Some(7200)
    );
    assert_eq!(
        db::get_game(&conn, "steam:10")
            .unwrap()
            .unwrap()
            .playtime_seconds,
        Some(0)
    );
    let stored: i64 = conn
        .query_row(
            "SELECT SUM(seconds) FROM store_playtime WHERE source='steam'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored, 4200);
    let stats = crate::stats::summarize(&conn, false).unwrap();
    assert_eq!(stats.playtime.total_seconds, 7800);

    assert!(
        !apply(&mut conn, &Err(FetchError::RateLimited), 2000)
            .unwrap()
            .ok
    );
    let count = |c: &Connection| -> i64 {
        c.query_row("SELECT COUNT(*) FROM store_playtime", [], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(count(&conn), 2);
    let mut later = apps(&[("570", "Dota 2"), ("10", "Counter-Strike")]);
    later.playtime = [("10".to_string(), 1200)].into();
    apply(&mut conn, &Ok(later), 3000).unwrap();
    assert_eq!(count(&conn), 1);

    undo(&mut conn).unwrap();
    assert_eq!(count(&conn), 0);
}

#[test]
fn store_playtime_is_not_part_of_backups() {
    let database = db::Db::memory().unwrap();
    let mut conn = database.lock();
    let mut list = apps(&[("10", "Counter-Strike")]);
    list.playtime = [("10".to_string(), 600)].into();
    apply(&mut conn, &Ok(list), 1000).unwrap();
    let games = db::all_games(&conn).unwrap();
    assert_eq!(games[0].playtime_seconds, Some(0));
    let backup = crate::types::Backup {
        games,
        settings: None,
        emulators: None,
        game_page_custom: None,
        game_notes: None,
        game_added: None,
        play_sessions: None,
        launchers: None,
        game_links: None,
        collections: None,
        backlog: None,
        reviews: None,
        beat_times: None,
        game_achievement_sources: None,
        retro_matches: None,
        blocked_games: None,
    };
    let value = serde_json::to_value(&backup).unwrap();
    assert!(value
        .as_object()
        .unwrap()
        .keys()
        .all(|k| !k.to_lowercase().contains("storeplaytime")));
}
