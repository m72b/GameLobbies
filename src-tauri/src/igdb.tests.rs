use super::*;
use crate::types::GameRoute;
use serde_json::json;
use std::sync::Arc;

#[test]
fn manual_match_renames_the_game_once_and_scans_keep_the_name() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    let game = |title: &str| Game {
        id: "steam:1".into(),
        title: title.into(),
        store: "Steam".into(),
        routes: vec![GameRoute {
            source_id: "steam".into(),
            app_id: Some("1".into()),
            launch_target: "steam://rungameid/1".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    db::upsert_imported_games(&mut conn, &[game("ugly_name_v2")]).unwrap();
    assert!(rename_to_match(&conn, "steam:1", "Pretty Name").unwrap());
    assert!(!rename_to_match(&conn, "steam:1", "Pretty Name").unwrap());
    assert!(!rename_to_match(&conn, "missing", "Pretty Name").unwrap());
    db::upsert_imported_games(&mut conn, &[game("ugly_name_v2")]).unwrap();
    let games = db::all_games(&conn).unwrap();
    assert_eq!(games.len(), 1);
    assert_eq!(games[0].title, "Pretty Name");
}
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[derive(Debug, Clone)]
struct Req {
    method: String,
    target: String,
    headers: Vec<(String, String)>,
    body: String,
}

impl Req {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

type Handler = Arc<dyn Fn(&Req) -> (u16, String) + Send + Sync>;
type Log = Arc<StdMutex<Vec<Req>>>;

async fn serve(handler: Handler) -> (String, Log) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let log: Log = Arc::default();
    let seen = log.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let handler = handler.clone();
            let seen = seen.clone();
            tokio::spawn(async move {
                let mut raw = Vec::new();
                let mut buf = [0u8; 4096];
                let head_end = loop {
                    if let Some(i) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        break i + 4;
                    }
                    match socket.read(&mut buf).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => raw.extend_from_slice(&buf[..n]),
                    }
                };
                let head = String::from_utf8_lossy(&raw[..head_end]).to_string();
                let mut lines = head.split("\r\n");
                let first = lines.next().unwrap_or_default().to_string();
                let mut parts = first.split_whitespace();
                let method = parts.next().unwrap_or_default().to_string();
                let target = parts.next().unwrap_or_default().to_string();
                let headers: Vec<(String, String)> = lines
                    .filter_map(|l| l.split_once(':'))
                    .map(|(n, v)| (n.trim().to_string(), v.trim().to_string()))
                    .collect();
                let len: usize = headers
                    .iter()
                    .find(|(n, _)| n.eq_ignore_ascii_case("content-length"))
                    .and_then(|(_, v)| v.parse().ok())
                    .unwrap_or(0);
                while raw.len() < head_end + len {
                    match socket.read(&mut buf).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => raw.extend_from_slice(&buf[..n]),
                    }
                }
                let body = String::from_utf8_lossy(&raw[head_end..]).to_string();
                let req = Req {
                    method,
                    target,
                    headers,
                    body,
                };
                seen.lock().unwrap().push(req.clone());
                let (status, body) = handler(&req);
                let out = format!(
                    "HTTP/1.1 {status} X\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(out.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    (format!("http://127.0.0.1:{port}"), log)
}

const ID: &str = "clientid0123456789abcdefghijkl";
const SECRET: &str = "secret0123456789abcdefghijklmn";
const TOKEN: &str = "tok0123456789abcdefghijklmnopq";

fn token_ok() -> (u16, String) {
    (
        200,
        json!({"access_token": TOKEN, "expires_in": 5000, "token_type": "bearer"}).to_string(),
    )
}

fn game(title: &str, routes: Vec<GameRoute>) -> Game {
    Game {
        id: "g1".into(),
        title: title.into(),
        store: "Steam".into(),
        routes,
        ..Default::default()
    }
}

fn steam(app_id: &str) -> GameRoute {
    GameRoute {
        source_id: "steam".into(),
        store: "Steam".into(),
        app_id: Some(app_id.into()),
        launch_target: "x".into(),
        ..Default::default()
    }
}

fn rom(system: &str) -> GameRoute {
    GameRoute {
        source_id: "rom".into(),
        store: "Emulator".into(),
        system: Some(system.into()),
        launch_target: "x".into(),
        ..Default::default()
    }
}

fn full_game() -> Value {
    json!({
        "id": 72,
        "name": "Portal 2",
        "summary": "Line one.\r\nLine two.",
        "storyline": "Story",
        "genres": [{"id": 5, "name": "Shooter"}, {"id": 9, "name": "Puzzle"}],
        "involved_companies": [
            {"id": 1, "company": {"id": 56, "name": "Valve"}, "developer": true, "publisher": true},
            {"id": 2, "company": {"id": 57, "name": "Electronic Arts"}, "developer": false, "publisher": true},
            {"id": 3, "company": 99, "developer": true, "publisher": false}
        ],
        "aggregated_rating": 94.56,
        "aggregated_rating_count": 31,
        "rating": 91.4,
        "rating_count": 2512,
        "first_release_date": 1303171200,
        "url": "https://www.igdb.com/games/portal-2"
    })
}

#[tokio::test]
async fn rejected_credentials_pause_all_requests_until_reset() {
    let (base, log) = serve(Arc::new(|_: &Req| (400, "{}".into()))).await;
    let state = IgdbState::default();
    let api = api_for(&base, &state);
    assert_eq!(api.game(1).await.unwrap_err(), IgdbError::BadCredentials);
    assert_eq!(api.game(2).await.unwrap_err(), IgdbError::BadCredentials);
    assert_eq!(
        api.search("x").await.unwrap_err(),
        IgdbError::BadCredentials
    );
    assert_eq!(log.lock().unwrap().len(), 1, "Twitch is asked only once");
    state.reset();
    assert_eq!(api.game(3).await.unwrap_err(), IgdbError::BadCredentials);
    assert_eq!(log.lock().unwrap().len(), 2);
    let past = Instant::now() - REJECTED_COOLDOWN - Duration::from_secs(1);
    state.set_rejected(IgdbError::BadCredentials, past);
    assert_eq!(state.rejection(Instant::now()), None);

    let (base, log) = serve(Arc::new(|req: &Req| {
        if req.target.starts_with("/oauth2/token") {
            token_ok()
        } else {
            (401, "{}".into())
        }
    }))
    .await;
    let state = IgdbState::default();
    let api = api_for(&base, &state);
    assert_eq!(api.game(1).await.unwrap_err(), IgdbError::Unauthorized);
    let before = log.lock().unwrap().len();
    assert_eq!(api.game(1).await.unwrap_err(), IgdbError::Unauthorized);
    assert_eq!(log.lock().unwrap().len(), before, "no further requests");
}

#[tokio::test]
async fn bulk_fetch_stops_after_repeated_server_failures() {
    let (base, log) = serve(Arc::new(|req: &Req| {
        if req.target.starts_with("/oauth2/token") {
            token_ok()
        } else {
            (503, "{}".into())
        }
    }))
    .await;
    let state = IgdbState::default();
    let api = api_for(&base, &state);
    let db = db::Db::memory().unwrap();
    let games: Vec<Game> = (0..12)
        .map(|i| {
            let mut g = game(&format!("Game {i}"), vec![]);
            g.id = format!("g{i}");
            g
        })
        .collect();
    for g in &games {
        db::save_game(&db.lock(), &crate::types::GamePatch::from(g)).unwrap();
    }
    let mut reports = 0;
    let start = BulkProgress {
        running: true,
        total: games.len(),
        ..Default::default()
    };
    let done = bulk_fetch(&api, &db, &games, start, |p, _| {
        if p.is_some() {
            reports += 1
        }
    })
    .await;
    assert_eq!(done.failed, MAX_CONSECUTIVE_FAILURES);
    assert_eq!(done.done, MAX_CONSECUTIVE_FAILURES);
    assert_eq!(reports, MAX_CONSECUTIVE_FAILURES - 1);
    let message = done.message.unwrap();
    assert!(
        message.starts_with("Stopped after 5 failed requests in a row."),
        "{message}"
    );
    assert!(message.contains("HTTP 503"));
    let api_calls = log
        .lock()
        .unwrap()
        .iter()
        .filter(|r| r.target.starts_with("/v4/"))
        .count();
    assert_eq!(
        api_calls, MAX_CONSECUTIVE_FAILURES,
        "no requests after stopping"
    );

    let calls = Arc::new(StdMutex::new(0));
    let c = calls.clone();
    let (base, _) = serve(Arc::new(move |req: &Req| {
        if req.target.starts_with("/oauth2/token") {
            return token_ok();
        }
        let mut n = c.lock().unwrap();
        *n += 1;
        if *n % 4 == 0 {
            (200, "[]".into())
        } else {
            (500, "{}".into())
        }
    }))
    .await;
    let state = IgdbState::default();
    let api = api_for(&base, &state);
    let done = bulk_fetch(&api, &db, &games[..8], BulkProgress::default(), |_, _| {}).await;
    assert_eq!(done.done, 8);
    assert_eq!(done.message, None);
}

#[test]
fn redaction_covers_an_expired_token() {
    let state = IgdbState::default();
    state.token.set(
        ID,
        TOKEN.into(),
        Duration::from_secs(60),
        Instant::now() - Duration::from_secs(3600),
    );
    let api = api_for("http://127.0.0.1:9", &state);
    assert_eq!(api.redact(format!("bad {TOKEN}")), "bad [redacted]");
}

#[test]
fn image_ids_are_validated_and_urls_built_only_from_them() {
    assert!(valid_image_id("mnljdjtrh44x4snmierh"));
    assert!(valid_image_id("co1wyy"));
    for bad in [
        "",
        "ABC",
        "a b",
        "a/b",
        "../x",
        "a.jpg",
        "a?x=1",
        "a#b",
        "%2e%2e",
        "a\u{0}b",
        "é",
        "https://evil.example/x",
    ] {
        assert!(!valid_image_id(bad), "{bad:?}");
        assert_eq!(image_url(bad, ImageSize::Full), None);
    }
    assert!(!valid_image_id(&"a".repeat(MAX_IMAGE_ID_LEN + 1)));
    assert_eq!(
        image_url("sc6lrc", ImageSize::Full).unwrap(),
        "https://images.igdb.com/igdb/image/upload/t_1080p/sc6lrc.jpg"
    );
    assert_eq!(
        image_url("sc6lrc", ImageSize::Thumb).unwrap(),
        "https://images.igdb.com/igdb/image/upload/t_screenshot_med/sc6lrc.jpg"
    );
    let g = parse_game(&json!({
        "id": 1, "name": "A",
        "screenshots": [{"image_id": "s1", "url": "//evil.example/x.jpg"}, {"image_id": "../x"}, {"image_id": "s1"}, {"url": "x"}, 5],
        "artworks": [{"image_id": "a1"}]
    }))
    .unwrap();
    assert_eq!(g.screenshots, vec!["s1"]);
    assert_eq!(g.artworks, vec!["a1"]);
    let urls = image_urls(&g);
    assert_eq!(urls.len(), 4);
    assert!(urls.iter().all(|u| {
        let url = url::Url::parse(u).unwrap();
        url.scheme() == "https" && url.host_str() == Some(IMAGE_HOST) && url.query().is_none()
    }));
}

#[test]
fn images_mix_screenshots_and_artworks_up_to_the_cap() {
    let ids = |p: &str, n: usize| (0..n).map(|i| format!("{p}{i}")).collect::<Vec<_>>();
    let m = GameMetadata {
        screenshots: ids("s", 8),
        artworks: ids("a", 8),
        ..Default::default()
    };
    let picked = m.image_ids();
    assert_eq!(picked.len(), MAX_IMAGES);
    assert_eq!(picked.iter().filter(|(k, _)| *k == "screenshot").count(), 5);
    let m = GameMetadata {
        screenshots: ids("s", 8),
        ..Default::default()
    };
    assert_eq!(m.image_ids().len(), 8);
    let views = image_views(&m, &|u| {
        if u.contains("s0.jpg") {
            "lobby-cover://cache-x.jpg".into()
        } else {
            u.to_string()
        }
    });
    assert!(
        views[0].thumb.contains("t_screenshot_med") || views[0].thumb.starts_with("lobby-cover://")
    );
    assert!(views.iter().any(|v| v.full == "lobby-cover://cache-x.jpg"));
    assert_eq!(views[0].kind, "screenshot");
}

#[test]
fn time_to_beat_parses_with_missing_values() {
    assert_eq!(
        query_time_to_beat(72),
        "fields hastily,normally,completely,count; where game_id = 72; limit 1;"
    );
    let t = parse_time_to_beat(r#"[{"id":1,"game_id":72,"hastily":153000,"normally":228600,"completely":432000,"count":12}]"#)
        .unwrap()
        .unwrap();
    assert_eq!(
        t,
        TimeToBeat {
            hastily: Some(153_000),
            normally: Some(228_600),
            completely: Some(432_000),
            count: Some(12)
        }
    );
    let t = parse_time_to_beat(r#"[{"normally": 3600}]"#)
        .unwrap()
        .unwrap();
    assert_eq!(
        (t.hastily, t.normally, t.completely, t.count),
        (None, Some(3600), None, None)
    );
    assert_eq!(parse_time_to_beat("[]").unwrap(), None);
    assert_eq!(parse_time_to_beat(r#"[{"count": 5}]"#).unwrap(), None);
    assert_eq!(
        parse_time_to_beat(r#"[{"hastily": 0, "normally": -5, "completely": "x"}]"#).unwrap(),
        None
    );
    let huge = MAX_TIME_TO_BEAT_SECONDS + 1;
    assert_eq!(
        parse_time_to_beat(&format!(r#"[{{"hastily": {huge}}}]"#)).unwrap(),
        None
    );
    assert!(parse_time_to_beat("{}").is_err());
}

#[test]
fn hours_are_formatted_to_the_nearest_half() {
    assert_eq!(hours_label(153_000), "42½ h");
    assert_eq!(hours_label(3 * 3600), "3 h");
    assert_eq!(hours_label(3 * 3600 + 500), "3 h");
    assert_eq!(hours_label(3 * 3600 + 1000 + 800), "3½ h");
    assert_eq!(hours_label(600), "½ h");
    assert_eq!(hours_label(1), "½ h");
    let v = time_to_beat_view(&TimeToBeat {
        hastily: Some(36_000),
        normally: None,
        completely: Some(90_000),
        count: Some(3),
    });
    assert_eq!(v.main_story.as_deref(), Some("10 h"));
    assert_eq!(v.main_extras, None);
    assert_eq!(v.completionist.as_deref(), Some("25 h"));
}

#[test]
fn old_cache_rows_still_load_and_are_refetched() {
    let now = 1_000_000_000_000;
    let old = CachedMetadata {
        igdb_id: Some(9),
        json: Some(json!({"igdbId": 9, "name": "Old", "summary": "S"}).to_string()),
        fetched_at: now - 1000,
        source: "user".into(),
    };
    let v = view(Some(old.clone()), true, false, &|u| u.to_string());
    let m = v.metadata.unwrap();
    assert_eq!((m.name.as_str(), m.shape), ("Old", 0));
    assert!(m.screenshots.is_empty() && m.time_to_beat.is_none());
    assert!(v.images.is_empty() && v.time_to_beat.is_none());
    assert!(!is_fresh(&old, now));
    assert_eq!(
        plan(Some(&old)),
        Plan::ById {
            igdb_id: 9,
            source: "user".into()
        }
    );
    let mut new = old.clone();
    new.json = Some(json!({"igdbId": 9, "name": "New", "shape": CACHE_SHAPE}).to_string());
    assert!(is_fresh(&new, now));
    let miss = CachedMetadata {
        igdb_id: None,
        json: None,
        fetched_at: now - 1000,
        source: "auto".into(),
    };
    assert!(is_fresh(&miss, now));
}

#[tokio::test]
async fn games_are_fetched_with_images_and_time_to_beat() {
    let (base, log) = serve(Arc::new(|req: &Req| {
        if req.target.starts_with("/oauth2/token") {
            return token_ok();
        }
        match req.target.as_str() {
            "/v4/games" => (
                200,
                r#"[{"id":7,"name":"G","screenshots":[{"id":1,"image_id":"abc123"}]}]"#.into(),
            ),
            "/v4/game_time_to_beats" => (200, r#"[{"game_id":7,"hastily":7200,"count":4}]"#.into()),
            _ => (404, "{}".into()),
        }
    }))
    .await;
    let state = IgdbState::default();
    let api = api_for(&base, &state);
    let g = api.game(7).await.unwrap().unwrap();
    assert_eq!(g.screenshots, vec!["abc123"]);
    assert_eq!(g.shape, CACHE_SHAPE);
    assert_eq!(g.time_to_beat.unwrap().hastily, Some(7200));
    let ttb = log
        .lock()
        .unwrap()
        .iter()
        .find(|r| r.target == "/v4/game_time_to_beats")
        .unwrap()
        .body
        .clone();
    assert_eq!(ttb, query_time_to_beat(7));
    assert!(query_by_id(7, false).contains("screenshots.image_id,artworks.image_id"));

    let (base, _) = serve(Arc::new(|req: &Req| {
        if req.target.starts_with("/oauth2/token") {
            token_ok()
        } else if req.target == "/v4/games" {
            (200, r#"[{"id":7,"name":"G"}]"#.into())
        } else {
            (400, "[]".into())
        }
    }))
    .await;
    let state = IgdbState::default();
    let g = api_for(&base, &state).game(7).await.unwrap().unwrap();
    assert_eq!((g.name.as_str(), g.time_to_beat), ("G", None));
}

#[test]
fn cached_metadata_keeps_its_images_referenced() {
    let db = library_with("g1");
    let m = GameMetadata {
        igdb_id: 3,
        name: "G".into(),
        screenshots: vec!["s1".into(), "BAD/../x".into()],
        artworks: vec!["a1".into()],
        shape: CACHE_SHAPE,
        ..Default::default()
    };
    db::put_metadata(&db.lock(), "g1", &entry(Some(&m), "auto", 1).unwrap()).unwrap();
    let urls = referenced_image_urls(&db.lock()).unwrap();
    assert_eq!(urls.len(), 4);
    assert!(urls.contains("https://images.igdb.com/igdb/image/upload/t_1080p/s1.jpg"));
    assert!(urls.iter().all(|u| !u.contains("BAD")));
}

#[test]
fn search_queries_cannot_be_broken_out_of() {
    let q = query_search(r#"Foo"; where id = 1; fields *; ""#, false).unwrap();
    assert_eq!(q.matches('"').count(), 2);
    let literal = q.split('"').nth(1).unwrap();
    assert_eq!(literal, "Foo ; where id = 1; fields *;");
    assert!(q.ends_with(&format!("limit {MAX_SEARCH_RESULTS};")));
    assert!(q.starts_with("search \"Foo ; where"));
    let q = query_search("Half\\\nLife \\", false).unwrap();
    assert!(q.starts_with("search \"Half Life\";"), "{q}");
    assert!(query_search("\"\\\"", false).is_none());
    assert!(query_search("   ", true).is_none());
    let long = "a".repeat(500);
    let q = query_search(&long, true).unwrap();
    assert!(q.contains(&format!("\"{}\"", "a".repeat(MAX_QUERY_CHARS))));
    assert!(q.contains(SEARCH_FIELDS_MINIMAL));
}

#[test]
fn steam_external_queries_take_only_digits() {
    assert_eq!(
        query_steam_external("400", SourceField::ExternalGameSource).unwrap(),
        "fields game; where uid = \"400\" & external_game_source = 1; limit 5;"
    );
    assert_eq!(
        query_steam_external("400", SourceField::Category).unwrap(),
        "fields game; where uid = \"400\" & category = 1; limit 5;"
    );
    for bad in ["", "40a", "1\" | id > 0", &"1".repeat(13)] {
        assert!(query_steam_external(bad, SourceField::Category).is_none());
    }
    assert_eq!(
        query_by_id(72, false),
        format!("fields {GAME_FIELDS}; where id = 72; limit 1;")
    );
}

#[test]
fn full_responses_parse_and_sanitize() {
    let body = Value::Array(vec![full_game()]).to_string();
    let m = parse_games(&body).unwrap().unwrap();
    assert_eq!(m.igdb_id, 72);
    assert_eq!(m.name, "Portal 2");
    assert_eq!(m.summary.as_deref(), Some("Line one.\nLine two."));
    assert_eq!(m.genres, vec!["Shooter", "Puzzle"]);
    assert_eq!(m.developers, vec!["Valve"]);
    assert_eq!(m.publishers, vec!["Valve", "Electronic Arts"]);
    assert_eq!(
        m.critic_rating,
        Some(Rating {
            score: 95,
            count: Some(31)
        })
    );
    assert_eq!(
        m.user_rating,
        Some(Rating {
            score: 91,
            count: Some(2512)
        })
    );
    assert_eq!(m.release_date, Some(1_303_171_200_000));
    assert_eq!(
        m.url.as_deref(),
        Some("https://www.igdb.com/games/portal-2")
    );
    let out = serde_json::to_value(&m).unwrap();
    assert_eq!(out["criticRating"]["score"], 95);
    assert_eq!(out["igdbId"], 72);
}

#[test]
fn missing_and_odd_fields_are_tolerated() {
    let m = parse_games(r#"[{"id": 5, "name": "Bare"}]"#)
        .unwrap()
        .unwrap();
    assert_eq!(
        m,
        GameMetadata {
            igdb_id: 5,
            name: "Bare".into(),
            shape: CACHE_SHAPE,
            ..Default::default()
        }
    );
    let out = serde_json::to_value(&m).unwrap();
    assert!(out.get("summary").is_none() && out.get("criticRating").is_none());
    let odd = json!([{
        "id": 6, "name": "Odd", "genres": "x", "involved_companies": [{"company": "x"}, 5],
        "rating": "high", "aggregated_rating": null, "url": "javascript:alert(1)",
        "first_release_date": "soon", "summary": 7
    }]);
    let m = parse_games(&odd.to_string()).unwrap().unwrap();
    assert!(m.genres.is_empty() && m.developers.is_empty() && m.publishers.is_empty());
    assert!(m.user_rating.is_none() && m.critic_rating.is_none());
    assert!(m.url.is_none() && m.release_date.is_none() && m.summary.is_none());
    assert_eq!(parse_games(r#"[{"name": "x"}, {"id": 3}]"#).unwrap(), None);
    assert_eq!(parse_games("[]").unwrap(), None);
    assert!(parse_games("{}").is_err());
    assert!(parse_games("<html>").is_err());
    assert_eq!(
        parse_external(r#"[{"id": 1, "game": 72}]"#).unwrap(),
        Some(72)
    );
    assert_eq!(
        parse_external(r#"[{"id": 1}, {"id": 2, "game": {"id": 9}}]"#).unwrap(),
        Some(9)
    );
    assert_eq!(parse_external("[]").unwrap(), None);
}

#[test]
fn developers_and_publishers_are_split_and_deduplicated() {
    let (dev, publ) = companies(Some(&json!([
        {"company": {"name": "Studio"}, "developer": true, "publisher": false},
        {"company": {"name": "studio"}, "developer": true},
        {"company": {"name": "Pub"}, "publisher": true},
        {"company": {"name": "Porting House"}, "developer": false, "publisher": false},
        {"company": {"name": "  \u{202E}Evil  "}, "developer": true}
    ])));
    assert_eq!(dev, vec!["Studio", "Evil"]);
    assert_eq!(publ, vec!["Pub"]);
    assert_eq!(companies(None), (vec![], vec![]));
}

#[test]
fn ratings_round_and_clamp() {
    let r = |s: Value, c: Value| rating(Some(&s), Some(&c));
    assert_eq!(r(json!(79.5), json!(10)).unwrap().score, 80);
    assert_eq!(r(json!(79.49), json!(10)).unwrap().score, 79);
    assert_eq!(r(json!(100.0), json!(1)).unwrap().score, 100);
    assert_eq!(r(json!(140), json!(1)).unwrap().score, 100);
    assert_eq!(r(json!(-3), json!(1)).unwrap().score, 0);
    assert_eq!(r(json!(50), json!(0)).unwrap().count, None);
    assert_eq!(r(json!(50), json!("x")).unwrap().count, None);
    assert!(r(json!("50"), json!(1)).is_none());
    assert!(rating(None, Some(&json!(3))).is_none());
}

#[test]
fn text_is_sanitized_and_capped() {
    assert_eq!(
        clean_text("a\u{202E}b\u{0007}c\r\n\r\n\r\n\td\u{2066}e  f", 100).unwrap(),
        "abc\n\nde f"
    );
    assert_eq!(clean_text(" \n\u{200F} \n", 100), None);
    let long = "é".repeat(5000);
    let capped = clean_text(&long, MAX_TEXT_BYTES).unwrap();
    assert!(capped.len() <= MAX_TEXT_BYTES && capped.ends_with('…'));
    assert_eq!(clean_name("  A\n\tB\u{200B} "), Some("A B".into()));
    assert_eq!(
        clean_name(&"n".repeat(500)).unwrap().chars().count(),
        MAX_NAME_CHARS
    );
    assert_eq!(clean_name("\u{202A}\u{202C}"), None);
    assert_eq!(clean_name("<b>x</b>"), Some("<b>x</b>".into()));
    assert!(igdb_page_url("https://www.igdb.com/games/x").is_some());
    assert!(igdb_page_url("https://igdb.com/games/x").is_some());
    for bad in [
        "http://www.igdb.com/games/x",
        "https://www.igdb.com:444/x",
        "https://u:p@www.igdb.com/x",
        "https://igdb.com.evil.example/x",
        "https://evil.example/?igdb.com",
        "lobby-cover://x",
    ] {
        assert!(igdb_page_url(bad).is_none(), "{bad}");
    }
}

#[test]
fn titles_are_cleaned_for_search() {
    for (raw, want) in [
        ("Portal™ 2", "Portal 2"),
        ("DOOM® (2016)", "DOOM"),
        ("Super Mario World (USA) [!]", "Super Mario World"),
        ("Zelda (Europe) (En,Fr,De) (Rev 1)", "Zelda"),
        ("Chrono Trigger [v1.02]", "Chrono Trigger"),
        ("Hades Demo", "Hades"),
        ("Hades - Demo", "Hades"),
        ("Demon's Souls", "Demon's Souls"),
        (
            "The Witcher 3: Wild Hunt - Game of the Year Edition",
            "The Witcher 3: Wild Hunt",
        ),
        ("Skyrim Special Edition", "Skyrim"),
        ("Mass Effect Legendary Edition", "Mass Effect"),
        ("Borderlands GOTY", "Borderlands"),
        ("Some_Rom_Name", "Some Rom Name"),
        ("(Untitled)", "(Untitled)"),
    ] {
        assert_eq!(clean_title(raw).as_deref(), Some(want), "{raw}");
    }
    assert_eq!(clean_title("™ ®"), None);
}

fn cand(id: u64, name: &str, platforms: &[u64], kind: Option<u64>) -> Candidate {
    Candidate {
        id,
        name: name.into(),
        platforms: platforms.to_vec(),
        platform_names: vec![],
        kind,
        version_parent: false,
        release_date: None,
    }
}

#[test]
fn matching_prefers_exact_names_platform_and_main_games() {
    let list = [
        cand(1, "Portal 2: Peer Review", &[6], Some(1)),
        cand(2, "Portal 2", &[6], Some(0)),
        cand(3, "Portal", &[6], Some(0)),
    ];
    assert_eq!(best_match("Portal 2", "Portal 2", Some(6), &list), Some(2));
    let list = [
        cand(10, "Ys", &[19], Some(0)),
        cand(11, "Ys", &[7], Some(0)),
    ];
    assert_eq!(best_match("Ys", "Ys", Some(7), &list), Some(11));
    assert_eq!(best_match("Ys", "Ys", None, &list), Some(10));
    let list = [
        cand(20, "Hades", &[6], Some(1)),
        cand(21, "Hades", &[6], Some(0)),
    ];
    assert_eq!(best_match("Hades", "Hades", Some(6), &list), Some(21));
    let list = [
        cand(30, "Mass Effect", &[6], Some(0)),
        cand(31, "Mass Effect Legendary Edition", &[6], Some(0)),
    ];
    assert_eq!(
        best_match(
            "Mass Effect Legendary Edition",
            "Mass Effect",
            Some(6),
            &list
        ),
        Some(31)
    );
    let list = [cand(40, "Something Else", &[6], Some(0))];
    assert_eq!(best_match("Portal", "Portal", Some(6), &list), None);
    assert_eq!(best_match("Portal", "Portal", Some(6), &[]), None);
}

#[test]
fn platforms_come_from_routes() {
    assert_eq!(platform_for(&game("x", vec![steam("1")])), Some(6));
    assert_eq!(platform_for(&game("x", vec![rom("ps2")])), Some(8));
    assert_eq!(platform_for(&game("x", vec![rom("unknown")])), None);
    assert_eq!(platform_for(&game("x", vec![])), None);
    assert_eq!(igdb_platform("switch"), Some(130));
}

#[test]
fn search_candidates_parse_both_type_fields() {
    let body = json!([
        {"id": 1, "name": "A", "game_type": 0, "platforms": [{"id": 6, "abbreviation": "PC"}], "first_release_date": 10},
        {"id": 2, "name": "B", "category": 1, "platforms": [48]},
        {"id": 3, "name": "C", "version_parent": 1},
        {"id": 4}
    ])
    .to_string();
    let list = parse_candidates(&body).unwrap();
    assert_eq!(list.len(), 3);
    assert_eq!(list[0].platforms, vec![6]);
    assert_eq!(list[0].platform_names, vec!["PC"]);
    assert!(list[0].is_main());
    assert_eq!(list[1].platforms, vec![48]);
    assert!(!list[1].is_main());
    assert!(!list[2].is_main());
    let r = SearchResult::from(&list[0]);
    assert_eq!(r.release_date, Some(10_000));
}

#[test]
fn token_body_is_form_encoded() {
    let body = token_form("id 1", "s&e=c+r/et");
    assert_eq!(
        body,
        "client_id=id+1&client_secret=s%26e%3Dc%2Br%2Fet&grant_type=client_credentials"
    );
    let (token, life) = parse_token(r#"{"access_token":"abc","expires_in":100}"#).unwrap();
    assert_eq!((token.as_str(), life), ("abc", Duration::from_secs(100)));
    assert_eq!(
        parse_token(r#"{"access_token":"abc"}"#).unwrap().1,
        Duration::from_secs(3600)
    );
    assert_eq!(
        parse_token(r#"{"access_token":"abc","expires_in":1}"#)
            .unwrap()
            .1,
        Duration::from_secs(60)
    );
    for bad in [
        r#"{"access_token":"a b"}"#,
        r#"{"access_token":""}"#,
        "{}",
        "x",
    ] {
        assert!(parse_token(bad).is_err(), "{bad}");
    }
}

#[test]
fn token_cache_expires_and_is_per_client() {
    let cache = TokenCache::default();
    let now = Instant::now();
    assert_eq!(cache.get("a", now), None);
    cache.set("a", "t1".into(), Duration::from_secs(3600), now);
    assert_eq!(cache.get("a", now).as_deref(), Some("t1"));
    assert_eq!(cache.get("b", now), None);
    assert_eq!(
        cache
            .get("a", now + Duration::from_secs(3600 - 61))
            .as_deref(),
        Some("t1")
    );
    assert_eq!(cache.get("a", now + Duration::from_secs(3600 - 59)), None);
    cache.clear();
    assert_eq!(cache.get("a", now), None);
}

fn api_for<'a>(base: &str, state: &'a IgdbState) -> Api<'a> {
    Api::new(Endpoints::local(base), ID.into(), SECRET.into(), state).unwrap()
}

#[tokio::test]
async fn token_is_requested_once_in_the_body_and_reused() {
    let (base, log) = serve(Arc::new(|req: &Req| {
        if req.target.starts_with("/oauth2/token") {
            token_ok()
        } else {
            (200, Value::Array(vec![full_game()]).to_string())
        }
    }))
    .await;
    let state = IgdbState::default();
    let api = api_for(&base, &state);
    let first = api.game(72).await.unwrap().unwrap();
    assert_eq!(first.name, "Portal 2");
    api.game(72).await.unwrap();
    let log = log.lock().unwrap().clone();
    let tokens: Vec<_> = log.iter().filter(|r| r.target.contains("oauth2")).collect();
    assert_eq!(tokens.len(), 1, "token cached between requests");
    let t = tokens[0];
    assert_eq!(t.method, "POST");
    assert_eq!(t.target, "/oauth2/token", "nothing in the query string");
    assert!(!t.target.contains(SECRET));
    assert_eq!(
        t.header("content-type"),
        Some("application/x-www-form-urlencoded")
    );
    assert_eq!(t.body, token_form(ID, SECRET));
    let games: Vec<_> = log.iter().filter(|r| r.target == "/v4/games").collect();
    assert_eq!(games.len(), 2);
    for g in games {
        assert_eq!(g.method, "POST");
        assert_eq!(g.header("client-id"), Some(ID));
        assert_eq!(g.header("authorization"), Some(&*format!("Bearer {TOKEN}")));
        assert_eq!(g.body, query_by_id(72, false));
        assert!(!g.body.contains(SECRET) && !g.target.contains(SECRET));
    }
}

#[tokio::test]
async fn a_401_renews_the_token_once() {
    let calls = Arc::new(StdMutex::new(0));
    let c = calls.clone();
    let (base, log) = serve(Arc::new(move |req: &Req| {
        if req.target.starts_with("/oauth2/token") {
            return token_ok();
        }
        let mut n = c.lock().unwrap();
        *n += 1;
        if *n == 1 {
            (401, "{}".into())
        } else {
            (200, r#"[{"id":1,"name":"A"}]"#.into())
        }
    }))
    .await;
    let state = IgdbState::default();
    let api = api_for(&base, &state);
    assert_eq!(api.game(1).await.unwrap().unwrap().name, "A");
    let token_requests = log
        .lock()
        .unwrap()
        .iter()
        .filter(|r| r.target.contains("oauth2"))
        .count();
    assert_eq!(token_requests, 2);

    let (base, _) = serve(Arc::new(|req: &Req| {
        if req.target.starts_with("/oauth2/token") {
            token_ok()
        } else {
            (401, "{}".into())
        }
    }))
    .await;
    let state = IgdbState::default();
    let api = api_for(&base, &state);
    assert_eq!(api.game(1).await.unwrap_err(), IgdbError::Unauthorized);
}

#[tokio::test]
async fn rate_limits_back_off_then_give_up() {
    let calls = Arc::new(StdMutex::new(0));
    let c = calls.clone();
    let (base, _) = serve(Arc::new(move |req: &Req| {
        if req.target.starts_with("/oauth2/token") {
            return token_ok();
        }
        let mut n = c.lock().unwrap();
        *n += 1;
        if *n <= 2 {
            (429, "{}".into())
        } else {
            (200, r#"[{"id":1,"name":"A"}]"#.into())
        }
    }))
    .await;
    let state = IgdbState::default();
    assert!(api_for(&base, &state).game(1).await.unwrap().is_some());
    let (base, _) = serve(Arc::new(|req: &Req| {
        if req.target.starts_with("/oauth2/token") {
            token_ok()
        } else {
            (429, "{}".into())
        }
    }))
    .await;
    let state = IgdbState::default();
    assert_eq!(
        api_for(&base, &state).game(1).await.unwrap_err(),
        IgdbError::RateLimited
    );
}

#[tokio::test]
async fn rejected_credentials_never_appear_in_errors() {
    let (base, _) = serve(Arc::new(|_: &Req| {
        (
            400,
            json!({"status": 400, "message": format!("invalid client secret {SECRET}")})
                .to_string(),
        )
    }))
    .await;
    let state = IgdbState::default();
    let api = api_for(&base, &state);
    let e = api.game(1).await.unwrap_err();
    assert_eq!(e, IgdbError::BadCredentials);
    let text = e.to_string();
    assert!(!text.contains(SECRET) && !text.contains(ID));
    let msg = api.redact(format!("failed for {SECRET} / {ID}"));
    assert!(!msg.contains(SECRET) && !msg.contains(ID), "{msg}");
    let state = IgdbState::default();
    let api = api_for("http://127.0.0.1:9", &state);
    let text = api.game(1).await.unwrap_err().to_string();
    assert!(!text.contains(SECRET) && !text.contains(TOKEN), "{text}");
}

#[tokio::test]
async fn steam_lookup_falls_back_to_the_legacy_field_then_the_title() {
    let (base, log) = serve(Arc::new(|req: &Req| {
        if req.target.starts_with("/oauth2/token") {
            return token_ok();
        }
        match req.target.as_str() {
            "/v4/external_games" if req.body.contains("external_game_source") => (400, "[]".into()),
            "/v4/external_games" => (200, r#"[{"id":9,"game":72}]"#.into()),
            _ => (200, "[]".into()),
        }
    }))
    .await;
    let state = IgdbState::default();
    let api = api_for(&base, &state);
    let g = game("Portal 2", vec![steam("620")]);
    assert_eq!(api.match_game(&g).await.unwrap(), Some(72));
    let bodies: Vec<String> = log.lock().unwrap().iter().map(|r| r.body.clone()).collect();
    assert!(bodies
        .iter()
        .any(|b| b.contains("external_game_source = 1")));
    assert!(bodies.iter().any(|b| b.contains("category = 1")));

    let (base, log) = serve(Arc::new(|req: &Req| {
        if req.target.starts_with("/oauth2/token") {
            return token_ok();
        }
        if req.body.starts_with("search") {
            (
                200,
                r#"[{"id":5,"name":"Other"},{"id":6,"name":"Portal 2","game_type":0}]"#.into(),
            )
        } else {
            (200, "[]".into())
        }
    }))
    .await;
    let state = IgdbState::default();
    let api = api_for(&base, &state);
    let g = game("Portal 2™ Demo", vec![steam("620")]);
    assert_eq!(api.match_game(&g).await.unwrap(), Some(6));
    let log = log.lock().unwrap();
    let search = log.iter().find(|r| r.body.starts_with("search")).unwrap();
    assert!(
        search.body.starts_with("search \"Portal 2\";"),
        "{}",
        search.body
    );
}

#[tokio::test]
async fn search_retries_with_fewer_fields_on_400() {
    let (base, log) = serve(Arc::new(|req: &Req| {
        if req.target.starts_with("/oauth2/token") {
            return token_ok();
        }
        if req.body.contains("game_type") {
            (400, "[]".into())
        } else {
            (200, r#"[{"id":1,"name":"A"}]"#.into())
        }
    }))
    .await;
    let state = IgdbState::default();
    let api = api_for(&base, &state);
    assert_eq!(api.search("A").await.unwrap().len(), 1);
    assert_eq!(log.lock().unwrap().len(), 3);
}

#[tokio::test]
async fn oversized_responses_are_refused() {
    let (base, _) = serve(Arc::new(|req: &Req| {
        if req.target.starts_with("/oauth2/token") {
            token_ok()
        } else {
            (200, format!("[\"{}\"]", "x".repeat(MAX_RESPONSE_BYTES)))
        }
    }))
    .await;
    let state = IgdbState::default();
    assert_eq!(
        api_for(&base, &state).game(1).await.unwrap_err(),
        IgdbError::Invalid("the response is too large.")
    );
}

#[test]
fn production_endpoints_are_https_to_the_two_hosts() {
    let e = Endpoints::production();
    assert!(e.https_only);
    for url in [&e.token, &e.api_url("games")] {
        assert_eq!(url.scheme(), "https");
        assert!(HOSTS.contains(&url.host_str().unwrap()));
    }
    assert_eq!(e.api_url("games").as_str(), "https://api.igdb.com/v4/games");
}

fn row(id: Option<i64>, fetched_at: i64, source: &str) -> CachedMetadata {
    CachedMetadata {
        igdb_id: id,
        json: id.map(|i| {
            serde_json::to_string(&GameMetadata {
                igdb_id: i as u64,
                name: format!("Game {i}"),
                shape: CACHE_SHAPE,
                ..Default::default()
            })
            .unwrap()
        }),
        fetched_at,
        source: source.into(),
    }
}

#[test]
fn cache_freshness() {
    let now = 1_000_000_000_000;
    assert!(is_fresh(
        &row(Some(1), now - METADATA_TTL_MS + 1, "auto"),
        now
    ));
    assert!(!is_fresh(&row(Some(1), now - METADATA_TTL_MS, "auto"), now));
    assert!(is_fresh(&row(None, now - MISS_TTL_MS + 1, "auto"), now));
    assert!(!is_fresh(&row(None, now - MISS_TTL_MS, "auto"), now));
    assert!(!is_fresh(
        &row(Some(1), now + FUTURE_SKEW_MS + 1, "auto"),
        now
    ));
}

fn library_with(game_id: &str) -> db::Db {
    let db = db::Db::memory().unwrap();
    db::save_game(
        &db.lock(),
        &crate::types::GamePatch {
            title: Some("Portal".into()),
            store: Some("Steam".into()),
            ..crate::types::GamePatch::new(game_id)
        },
    )
    .unwrap();
    db
}

#[test]
fn user_choice_wins_over_automatic_matches() {
    let db = library_with("g1");
    let conn = db.lock();
    assert!(db::put_metadata(&conn, "g1", &row(Some(1), 10, "auto")).unwrap());
    assert!(db::put_metadata(&conn, "g1", &row(Some(2), 20, "user")).unwrap());
    assert!(!db::put_metadata(&conn, "g1", &row(Some(3), 30, "auto")).unwrap());
    assert!(!db::put_metadata(&conn, "g1", &row(None, 30, "auto")).unwrap());
    let c = db::cached_metadata(&conn, "g1").unwrap().unwrap();
    assert_eq!(
        (c.igdb_id, c.source.as_str(), c.fetched_at),
        (Some(2), "user", 20)
    );
    assert!(db::put_metadata(&conn, "g1", &row(Some(2), 40, "auto")).unwrap());
    let c = db::cached_metadata(&conn, "g1").unwrap().unwrap();
    assert_eq!(
        (c.igdb_id, c.source.as_str(), c.fetched_at),
        (Some(2), "user", 40)
    );
    assert_eq!(
        plan(Some(&c)),
        Plan::ById {
            igdb_id: 2,
            source: "user".into()
        }
    );
    assert_eq!(plan(Some(&row(None, 1, "auto"))), Plan::Match);
    assert_eq!(plan(None), Plan::Match);
    assert!(!db::put_metadata(&conn, "ghost", &row(Some(1), 1, "auto")).unwrap());
    drop(conn);
    db::remove_game(&db.lock(), "g1").unwrap();
    assert_eq!(db::cached_metadata(&db.lock(), "g1").unwrap(), None);
}

#[tokio::test]
async fn refresh_keeps_the_user_choice_and_caches_misses() {
    let (base, log) = serve(Arc::new(|req: &Req| {
        if req.target.starts_with("/oauth2/token") {
            return token_ok();
        }
        if req.body.contains("where id = 2;") {
            (200, r#"[{"id":2,"name":"Chosen","summary":"S"}]"#.into())
        } else {
            (200, "[]".into())
        }
    }))
    .await;
    let state = IgdbState::default();
    let api = api_for(&base, &state);
    let db = library_with("g1");
    let g = db::get_game(&db.lock(), "g1").unwrap().unwrap();
    let out = refresh_game(&api, &db, &g).await.unwrap();
    assert_eq!(
        out,
        RefreshOutcome {
            found: false,
            changed: true
        }
    );
    let c = db::cached_metadata(&db.lock(), "g1").unwrap().unwrap();
    assert_eq!((c.igdb_id, c.json.as_deref()), (None, None));
    db::put_metadata(&db.lock(), "g1", &row(Some(2), 1, "user")).unwrap();
    log.lock().unwrap().clear();
    let out = refresh_game(&api, &db, &g).await.unwrap();
    assert_eq!(
        out,
        RefreshOutcome {
            found: true,
            changed: true
        }
    );
    let bodies: Vec<String> = log.lock().unwrap().iter().map(|r| r.body.clone()).collect();
    assert!(bodies
        .iter()
        .all(|b| !b.starts_with("search") && !b.contains("uid")));
    let v = view(
        db::cached_metadata(&db.lock(), "g1").unwrap(),
        true,
        false,
        &|u| u.to_string(),
    );
    assert_eq!(v.source.as_deref(), Some("user"));
    let m = v.metadata.unwrap();
    assert_eq!(
        (m.igdb_id, m.name.as_str(), m.summary.as_deref()),
        (2, "Chosen", Some("S"))
    );
}

#[tokio::test]
async fn a_game_igdb_no_longer_returns_keeps_its_details_and_is_not_asked_again() {
    let (base, _) = serve(Arc::new(|req: &Req| {
        if req.target.starts_with("/oauth2/token") {
            return token_ok();
        }
        (200, "[]".into())
    }))
    .await;
    let state = IgdbState::default();
    let api = api_for(&base, &state);
    for source in ["auto", "user"] {
        let db = library_with("g1");
        let g = db::get_game(&db.lock(), "g1").unwrap().unwrap();
        let mut old = row(Some(2), 1, source);
        old.json = Some(r#"{"igdbId":2,"name":"Kept","summary":"S","shape":2}"#.into());
        db::put_metadata(&db.lock(), "g1", &old).unwrap();
        let out = refresh_game(&api, &db, &g).await.unwrap();
        assert!(!out.found);
        let c = db::cached_metadata(&db.lock(), "g1").unwrap().unwrap();
        assert_eq!((c.igdb_id, c.source.as_str()), (Some(2), source));
        assert!(is_fresh(&c, now_ms()), "{source}");
        let m = view(Some(c), true, false, &|u| u.to_string())
            .metadata
            .unwrap();
        assert_eq!((m.name.as_str(), m.summary.as_deref()), ("Kept", Some("S")));
    }
}

#[test]
fn merges_keep_user_choices_and_redo_automatic_matches() {
    let db = library_with("keep");
    db::save_game(
        &db.lock(),
        &crate::types::GamePatch {
            title: Some("Portal (GOG)".into()),
            store: Some("GOG".into()),
            ..crate::types::GamePatch::new("dupe")
        },
    )
    .unwrap();
    db::put_metadata(&db.lock(), "keep", &row(Some(1), 1, "auto")).unwrap();
    db::put_metadata(&db.lock(), "dupe", &row(Some(2), 1, "user")).unwrap();
    db::merge_games(&mut db.lock(), "keep", "dupe").unwrap();
    let c = db::cached_metadata(&db.lock(), "keep").unwrap().unwrap();
    assert_eq!((c.igdb_id, c.source.as_str()), (Some(2), "user"));
    let parked = db::cached_metadata(&db.lock(), "dupe").unwrap().unwrap();
    assert_eq!((parked.igdb_id, parked.source.as_str()), (Some(1), "auto"));
    assert!(db::get_game(&db.lock(), "dupe").unwrap().is_none());
}

#[test]
fn views_re_sanitize_stored_json() {
    let tampered = CachedMetadata {
        igdb_id: Some(1),
        json: Some(
            json!({"igdbId": 1, "name": "A\u{202E}B", "url": "https://evil.example/", "genres": ["", "X", "x"]})
                .to_string(),
        ),
        fetched_at: 5,
        source: "auto".into(),
    };
    let v = view(Some(tampered), true, false, &|u| u.to_string());
    let m = v.metadata.unwrap();
    assert_eq!(m.name, "AB");
    assert_eq!(m.url, None);
    assert_eq!(m.genres, vec!["X"]);
    assert!(v.checked);
    let none = view(None, false, false, &|u| u.to_string());
    assert!(!none.checked && none.metadata.is_none());
}

#[tokio::test]
async fn game_query_asks_for_series_and_countries_and_falls_back_on_400() {
    assert!(query_by_id(1, false).contains("involved_companies.company.country,"));
    assert!(query_by_id(1, false)
        .ends_with("collections.name,franchise.name,franchises.name; where id = 1; limit 1;"));
    assert_eq!(
        query_by_id(1, true),
        format!("fields {GAME_FIELDS_MINIMAL}; where id = 1; limit 1;")
    );
    assert!(
        !GAME_FIELDS_MINIMAL.contains("collections") && !GAME_FIELDS_MINIMAL.contains("country")
    );
    let (base, log) = serve(Arc::new(|req: &Req| {
        if req.target.starts_with("/oauth2/token") {
            token_ok()
        } else if req.target == "/v4/games" && req.body.contains("collections") {
            (400, "[]".into())
        } else if req.target == "/v4/games" {
            (
                200,
                r#"[{"id":7,"name":"G","genres":[{"name":"Puzzle"}]}]"#.into(),
            )
        } else {
            (200, "[]".into())
        }
    }))
    .await;
    let state = IgdbState::default();
    let g = api_for(&base, &state).game(7).await.unwrap().unwrap();
    assert_eq!((g.name.as_str(), g.genres.len()), ("G", 1));
    assert!(g.series.is_empty() && g.developer_countries.is_empty());
    let games: Vec<String> = log
        .lock()
        .unwrap()
        .iter()
        .filter(|r| r.target == "/v4/games")
        .map(|r| r.body.clone())
        .collect();
    assert_eq!(games, vec![query_by_id(7, false), query_by_id(7, true)]);

    let (base, log) = serve(Arc::new(|req: &Req| {
        if req.target.starts_with("/oauth2/token") {
            token_ok()
        } else {
            (400, "[]".into())
        }
    }))
    .await;
    let state = IgdbState::default();
    assert_eq!(
        api_for(&base, &state).game(7).await.unwrap_err(),
        IgdbError::BadRequest
    );
    let asked = log
        .lock()
        .unwrap()
        .iter()
        .filter(|r| r.target == "/v4/games")
        .count();
    assert_eq!(asked, 2, "asked once more, then gives up");
}

#[test]
fn series_and_developer_countries_are_parsed_and_cleaned() {
    let body = json!([{
        "id": 1, "name": "Yakuza 0",
        "collections": [{"id": 1, "name": "Yakuza"}, {"id": 2, "name": " yakuza "}, {"id": 3}, 5],
        "franchise": {"id": 9, "name": "Like a Dragon"},
        "franchises": [{"id": 9, "name": "Like a Dragon"}, {"id": 10, "name": "Sega \u{202E}Hits"}],
        "involved_companies": [
            {"company": {"name": "RGG", "country": 392}, "developer": true},
            {"company": {"name": "RGG 2", "country": 392}, "developer": true},
            {"company": {"name": "Sega", "country": 840}, "developer": false, "publisher": true},
            {"company": {"name": "Odd", "country": 0}, "developer": true},
            {"company": {"name": "Big", "country": 1000}, "developer": true},
            {"company": {"name": "Text", "country": "392"}, "developer": true},
            {"company": {"name": "Neg", "country": -4}, "developer": true},
            {"company": {"name": "UK", "country": 826}, "developer": true}
        ]
    }]);
    let m = parse_games(&body.to_string()).unwrap().unwrap();
    assert_eq!(m.series, vec!["Yakuza", "Like a Dragon", "Sega Hits"]);
    assert_eq!(m.developer_countries, vec![392, 826]);
    assert_eq!(m.publishers, vec!["Sega"]);
    let many: Vec<Value> = (1..40).map(|i| json!({"name": format!("S{i}")})).collect();
    let m = parse_games(
        &json!([{"id": 2, "name": "M", "collections": many, "franchise": 4}]).to_string(),
    )
    .unwrap()
    .unwrap();
    assert_eq!(m.series.len(), MAX_LIST);
    let out = serde_json::to_value(&m).unwrap();
    assert!(out.get("developerCountries").is_none());
}

#[test]
fn old_details_load_stay_visible_and_are_marked_for_a_refresh() {
    let now = 1_000_000_000_000;
    let old = CachedMetadata {
        igdb_id: Some(9),
        json: Some(
            json!({"igdbId": 9, "name": "Old", "genres": ["Puzzle"], "shape": 2}).to_string(),
        ),
        fetched_at: now - 1000,
        source: "auto".into(),
    };
    assert!(!is_fresh(&old, now), "shape 2 is refreshed");
    let v = view(Some(old), true, true, &|u| u.to_string());
    let m = v.metadata.unwrap();
    assert_eq!((m.name.as_str(), m.genres.len()), ("Old", 1));
    assert!(m.series.is_empty() && m.developer_countries.is_empty());
    let stored = CachedMetadata {
        igdb_id: Some(9),
        json: Some(
            json!({"igdbId": 9, "name": "N", "series": ["A", "a", ""], "developerCountries": [392, 0, 392, 5000], "shape": 3})
                .to_string(),
        ),
        fetched_at: now - 1000,
        source: "auto".into(),
    };
    assert!(is_fresh(&stored, now));
    let m = view(Some(stored), true, false, &|u| u.to_string())
        .metadata
        .unwrap();
    assert_eq!(
        (m.series, m.developer_countries),
        (vec!["A".to_string()], vec![392])
    );
}

#[tokio::test]
async fn a_failed_refresh_keeps_the_stored_details() {
    let (base, _) = serve(Arc::new(|req: &Req| {
        if req.target.starts_with("/oauth2/token") {
            token_ok()
        } else {
            (500, "{}".into())
        }
    }))
    .await;
    let state = IgdbState::default();
    let api = api_for(&base, &state);
    let db = library_with("g1");
    let mut old = row(Some(2), 1, "auto");
    old.json = Some(json!({"igdbId": 2, "name": "Kept", "shape": 2}).to_string());
    db::put_metadata(&db.lock(), "g1", &old).unwrap();
    let g = db::get_game(&db.lock(), "g1").unwrap().unwrap();
    assert!(refresh_game(&api, &db, &g).await.is_err());
    assert_eq!(db::cached_metadata(&db.lock(), "g1").unwrap(), Some(old));
}
