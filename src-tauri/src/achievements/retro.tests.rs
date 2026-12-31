use super::*;
use crate::accounts::http::tests::{ok, store_server, store_server_any};

const KEY: &str = "TeStKeY0123456789abcdefXYZ";
const USER: &str = "Player1";
const NOW: i64 = 1_800_000_000_000;

pub(crate) const GAME: &str = r#"{"ID":1,"Title":"Sonic the Hedgehog","ConsoleID":"1","ConsoleName":"Mega Drive","ImageIcon":"/Images/067895.png","NumAchievements":3,"NumDistinctPlayers":"200","Achievements":{"9":{"ID":"9","NumAwarded":"100","NumAwardedHardcore":50,"Title":"Ring Collector","Description":"Collect 100 rings.","Points":"5","BadgeName":"250336","DisplayOrder":2,"type":"progression","DateEarned":"2023-12-27 16:04:50","DateEarnedHardcore":"2023-12-27 16:04:50"},"10":{"ID":10,"NumAwarded":20,"Title":"Fast","Description":"","Points":10,"BadgeName":"../evil","DisplayOrder":1,"type":null,"DateEarned":"2023-12-28 10:00:00"},"11":{"ID":11,"NumAwarded":0,"Title":"Perfect","Points":25,"BadgeName":"00011","DisplayOrder":3}},"NumAwardedToUser":2,"NumAwardedToUserHardcore":1,"UserCompletion":"66.67%"}"#;

fn reply(code: u16, body: &str) -> String {
    format!(
        "HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

#[test]
fn a_game_answer_is_parsed_leniently() {
    let p = parse_game(GAME.as_bytes(), NOW).unwrap();
    assert_eq!(p.meta.id, 1);
    assert_eq!(p.meta.console_id, 1);
    assert_eq!(p.meta.console_name.as_deref(), Some("Mega Drive"));
    assert_eq!(p.meta.icon.as_deref(), Some("/Images/067895.png"));
    assert_eq!(p.meta.players, 200);
    let ids: Vec<&str> = p.definitions.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(ids, ["10", "9", "11"], "sorted by display order");
    let ring = &p.definitions[1];
    assert_eq!((ring.points, ring.badge.as_deref()), (5, Some("250336")));
    assert_eq!(ring.kind.as_deref(), Some("progression"));
    assert_eq!(
        p.definitions[0].badge, None,
        "a badge with a path is dropped"
    );
    assert_eq!(p.definitions[0].description, None);
    assert_eq!(p.definitions[2].badge.as_deref(), Some("00011"));
    assert_eq!(p.percents.get("9"), Some(&50.0));
    assert_eq!(p.percents.get("11"), Some(&0.0));
    let unlocks = p.unlocks.unwrap();
    assert_eq!(unlocks.len(), 2);
    let hard = unlocks.iter().find(|u| u.id == "9").unwrap();
    assert!(hard.hardcore);
    assert_eq!(hard.at, parse_date("2023-12-27 16:04:50", NOW));
    assert_eq!(hard.hardcore_at, hard.at);
    let soft = unlocks.iter().find(|u| u.id == "10").unwrap();
    assert!(!soft.hardcore && soft.hardcore_at.is_none() && soft.at.is_some());
    assert!(
        unlocks.iter().all(|u| u.id != "11"),
        "no date means not earned"
    );
}

#[test]
fn a_game_without_achievements_and_an_answer_without_player_data_are_told_apart() {
    let none = parse_game(
        br#"{"ID":"5","Title":"Homebrew","Achievements":[],"NumAwardedToUser":0}"#,
        NOW,
    )
    .unwrap();
    assert!(none.definitions.is_empty());
    assert_eq!(none.unlocks, Some(Vec::new()));
    let anonymous = parse_game(
        br#"{"ID":5,"Title":"X","Achievements":{"1":{"ID":1,"Title":"A","Points":1}}}"#,
        NOW,
    )
    .unwrap();
    assert_eq!(anonymous.definitions.len(), 1);
    assert_eq!(
        anonymous.unlocks, None,
        "no player fields: progress unknown"
    );
    let only_hardcore = parse_game(
        br#"{"ID":5,"Title":"X","Achievements":[{"ID":1,"Title":"A","Points":1,"DateEarnedHardcore":"2024-01-01 00:00:00"}]}"#,
        NOW,
    )
    .unwrap();
    let u = &only_hardcore.unlocks.unwrap()[0];
    assert!(u.hardcore && u.at.is_some() && u.at == u.hardcore_at);
    let bad_date = parse_game(
        br#"{"ID":5,"Title":"X","Achievements":[{"ID":1,"Title":"A","DateEarned":"soon"}]}"#,
        NOW,
    )
    .unwrap();
    let u = &bad_date.unlocks.unwrap()[0];
    assert_eq!(u.at, None, "earned, time unknown");
}

#[test]
fn empty_answers_mean_unknown_games_or_users() {
    for body in ["", "null", "[]", "{}", " "] {
        assert_eq!(
            parse_game(body.as_bytes(), NOW),
            Err(RetroError::NotFound),
            "{body:?}"
        );
        assert_eq!(
            parse_profile(body.as_bytes()),
            Err(RetroError::UnknownUser),
            "{body:?}"
        );
    }
    assert_eq!(parse_completion(b"null", NOW), Err(RetroError::UnknownUser));
    assert_eq!(parse_recent(b"[]", NOW), Ok(Vec::new()));
    assert_eq!(parse_game_list(b"[]", 1), Ok(Vec::new()));
    assert!(matches!(
        parse_game(b"<html>", NOW),
        Err(RetroError::Unreadable(_))
    ));
    assert!(matches!(
        parse_game(br#"{"ID":1,"Achievements":"x"}"#, NOW),
        Err(RetroError::Unreadable(_))
    ));
}

#[test]
fn profiles_completion_recent_and_lists_parse() {
    let p = parse_profile(br#"{"User":"Player1","ULID":"00003EMFWR7XB8SDPEHB3K56ZQ","TotalPoints":"12","TotalSoftcorePoints":3}"#).unwrap();
    assert_eq!(
        (p.user.as_str(), p.points, p.softcore_points),
        ("Player1", 12, 3)
    );
    assert_eq!(p.ulid.as_deref(), Some("00003EMFWR7XB8SDPEHB3K56ZQ"));
    let c = parse_completion(
        br#"{"Count":2,"Total":"2","Results":[{"GameID":"1","Title":"A","ImageIcon":"/Images/1.png","ConsoleID":1,"ConsoleName":"Mega Drive","MaxPossible":"10","NumAwarded":10,"NumAwardedHardcore":"4","MostRecentAwardedDate":"2023-10-27T02:52:34+00:00","HighestAwardKind":"beaten-hardcore"},{"GameID":0,"Title":"bad"}]}"#,
        NOW,
    )
    .unwrap();
    assert_eq!(c.total, Some(2));
    assert_eq!(c.results.len(), 1);
    let g = &c.results[0];
    assert_eq!(
        (g.game_id, g.max_possible, g.awarded, g.awarded_hardcore),
        (1, 10, 10, 4)
    );
    assert_eq!(g.last_award_at, parse_date("2023-10-27 02:52:34", NOW));
    assert_eq!(g.award.as_deref(), Some("beaten-hardcore"));
    let r = parse_recent(
        br#"[{"Date":"2023-12-27 16:04:50","HardcoreMode":"1","AchievementID":"7","Title":"T","Description":"D","BadgeName":"108302","Points":"3","GameTitle":"G","GameIcon":"/Images/2.png","GameID":2,"ConsoleName":"NES"},{"Date":"","AchievementID":8,"GameID":2}]"#,
        NOW,
    )
    .unwrap();
    assert_eq!(r.len(), 1, "an entry without a date is skipped");
    assert!(r[0].hardcore && r[0].points == 3 && r[0].achievement_id == "7");
    let list = parse_game_list(
        br#"[{"Title":"Super Mario Bros.","ID":"1446","ConsoleID":7,"ConsoleName":"NES","ImageIcon":"/Images/1.png","NumAchievements":"74","Points":645,"Hashes":["811B027EAF99C2DEF7B933C5208636DE","811b027eaf99c2def7b933c5208636de","nothex","../x"]},{"Title":"","ID":2},{"Title":"Dup","ID":1446}]"#,
        7,
    )
    .unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].hashes, ["811b027eaf99c2def7b933c5208636de"]);
    assert_eq!((list[0].achievements, list[0].points), (74, 645));
}

#[test]
fn numbers_may_be_strings_and_the_reverse() {
    use serde_json::json;
    assert_eq!(int(Some(&json!("12"))), Some(12));
    assert_eq!(int(Some(&json!(" 7 "))), Some(7));
    assert_eq!(int(Some(&json!(3.9))), Some(3));
    assert_eq!(int(Some(&json!("2.5"))), Some(2));
    assert_eq!(int(Some(&json!("x"))), None);
    assert_eq!(int(Some(&json!(null))), None);
    assert_eq!(int(None), None);
    let p = parse_game(
        br#"{"ID":1,"Title":123,"ConsoleName":7,"Achievements":[]}"#,
        NOW,
    )
    .unwrap();
    assert_eq!(p.meta.title, "123");
}

#[test]
fn dates_are_utc_and_bounded() {
    assert_eq!(
        parse_date("2000-01-01 00:00:00", NOW),
        Some(946_684_800_000)
    );
    assert_eq!(
        parse_date("2023-10-27T02:52:34+00:00", NOW),
        parse_date("2023-10-27 02:52:34", NOW)
    );
    assert_eq!(
        parse_date("2023-10-27T04:52:34+02:00", NOW),
        parse_date("2023-10-27 02:52:34", NOW)
    );
    assert_eq!(
        parse_date("2023-10-27T02:52:34.123Z", NOW),
        parse_date("2023-10-27 02:52:34", NOW)
    );
    for bad in [
        "",
        "1999-12-31 23:59:59",
        "2023-13-01 00:00:00",
        "2023/10/27 02:52:34",
        "2100-01-01 00:00:00",
        "2023-10-27 02:52:34 junk",
    ] {
        assert_eq!(parse_date(bad, NOW), None, "{bad}");
    }
}

#[test]
fn status_codes_are_classified() {
    assert_eq!(classify(Call::Game, 401, None), RetroError::Rejected);
    assert_eq!(classify(Call::Profile, 403, None), RetroError::Rejected);
    assert_eq!(
        classify(Call::Game, 429, Some(30)),
        RetroError::RateLimited(Some(30))
    );
    assert_eq!(classify(Call::Profile, 404, None), RetroError::UnknownUser);
    assert_eq!(
        classify(Call::Completion, 404, None),
        RetroError::UnknownUser
    );
    assert_eq!(classify(Call::Game, 404, None), RetroError::NotFound);
    assert_eq!(classify(Call::Profile, 422, None), RetroError::UnknownUser);
    assert_eq!(classify(Call::Game, 422, None), RetroError::BadRequest);
    assert_eq!(
        classify(Call::Game, 503, None),
        RetroError::Unavailable(503)
    );
    assert_eq!(
        classify(Call::Game, 302, None),
        RetroError::Unavailable(302)
    );
    assert_eq!(retry_after_seconds("30"), Some(30));
    assert_eq!(retry_after_seconds("999999"), Some(MAX_RETRY_AFTER_S));
    assert_eq!(retry_after_seconds("Wed, 21 Oct 2015 07:28:00 GMT"), None);
    assert!(RetroError::Network("x").is_transient() && RetroError::Unavailable(500).is_transient());
    assert!(!RetroError::Rejected.is_transient());
}

#[test]
fn messages_are_fixed_plain_sentences() {
    for e in [
        RetroError::Rejected,
        RetroError::UnknownUser,
        RetroError::NotFound,
        RetroError::BadRequest,
        RetroError::RateLimited(Some(5)),
        RetroError::Network("the request timed out."),
        RetroError::Unavailable(500),
        RetroError::Unreadable("it is not the expected JSON."),
    ] {
        let m = e.message();
        assert!(m.ends_with('.'), "{m}");
        assert!(!m.contains(['\u{2013}', '\u{2014}']), "{m}");
        assert!(!m.contains(KEY) && !m.contains("y="), "{m}");
    }
    assert!(!format!("{:?}", Api::local("http://127.0.0.1:1")).contains("127.0.0.1"));
}

#[test]
fn images_are_built_from_validated_parts() {
    assert_eq!(
        badge_url("250336", false).as_deref(),
        Some("https://media.retroachievements.org/Badge/250336.png")
    );
    assert_eq!(
        badge_url("250336", true).as_deref(),
        Some("https://media.retroachievements.org/Badge/250336_lock.png")
    );
    assert_eq!(badge_url("../x", false), None);
    assert_eq!(badge_url("", false), None);
    assert_eq!(
        image_url("/Images/067895.png").as_deref(),
        Some("https://media.retroachievements.org/Images/067895.png")
    );
    for bad in [
        "/Images/../a.png",
        "https://evil/Images/1.png",
        "/Images/1.jpg",
        "/Images/.png",
        "Images/1.png",
    ] {
        assert_eq!(image_url(bad), None, "{bad}");
    }
    assert_eq!(game_url(14402), "https://retroachievements.org/game/14402");
}

#[test]
fn a_game_can_be_typed_or_pasted_as_a_link() {
    assert_eq!(parse_game_input(" 14402 ").unwrap(), 14402);
    assert_eq!(parse_game_input("0014402").unwrap(), 14402);
    assert_eq!(
        parse_game_input("https://retroachievements.org/game/14402").unwrap(),
        14402
    );
    assert_eq!(
        parse_game_input("https://www.retroachievements.org/game/14402/hashes?x=1").unwrap(),
        14402
    );
    for bad in [
        "",
        "0",
        "abc",
        "99999999999",
        "https://retroachievements.org/user/14402",
        "https://evil.example/game/14402",
        "https://retroachievements.org.evil.example/game/1",
        "https://user:pass@retroachievements.org/game/1",
        "ftp://retroachievements.org/game/1",
    ] {
        let e = parse_game_input(bad).unwrap_err().to_string();
        assert!(!e.contains("evil"), "{e}");
    }
}

fn game_path(id: u32) -> &'static str {
    leak(format!(
        "/API/API_GetGameInfoAndUserProgress.php?g={id}&u={USER}&y={KEY}"
    ))
}

#[tokio::test]
async fn the_key_goes_only_in_y_to_the_configured_host() {
    let (base, seen) = store_server(vec![(game_path(1), ok(GAME, ""))]).await;
    let api = Api::local(&base);
    let p = api.game(USER, KEY, 1, NOW).await.unwrap();
    assert_eq!(p.meta.id, 1);
    let log = seen.lock().unwrap().clone();
    assert_eq!(log.len(), 1);
    let line = log[0].lines().next().unwrap();
    assert!(
        line.contains(&format!("&y={}", KEY.to_ascii_lowercase())),
        "{line}"
    );
    assert_eq!(
        log[0].matches(&KEY.to_ascii_lowercase()).count(),
        1,
        "only once, only in the query"
    );
    assert!(!log[0].contains("authorization"));
    assert!(Api::production().is_ok());
}

#[tokio::test]
async fn http_failures_never_carry_the_key_or_the_address() {
    let cases = [
        (reply(401, r#"{"message":"Unauthenticated."}"#), RetroError::Rejected),
        ("HTTP/1.1 429 X\r\nRetry-After: 30\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string(), RetroError::RateLimited(Some(30))),
        ("HTTP/1.1 503 X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string(), RetroError::Unavailable(503)),
        (format!("HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/?y={KEY}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"), RetroError::Unavailable(302)),
        (ok("null", ""), RetroError::UnknownUser),
    ];
    for (response, expected) in cases {
        let (base, seen) = store_server_any(response).await;
        let api = Api::local(&base);
        let e = api.profile(USER, KEY).await.unwrap_err();
        assert_eq!(e, expected);
        assert_eq!(seen.lock().unwrap().len(), 1, "redirects are not followed");
        for text in [e.message(), format!("{e:?}")] {
            assert!(!text.contains(KEY) && !text.contains(&base), "{text}");
        }
    }
    let e = Api::local("http://127.0.0.1:1")
        .profile(USER, KEY)
        .await
        .unwrap_err();
    assert!(matches!(e, RetroError::Network(_)));
    assert!(!e.message().contains(KEY) && !e.message().contains("127.0.0.1"));
}

#[tokio::test]
async fn requests_are_spaced_by_the_shared_gate() {
    let (base, _) = store_server_any(ok(r#"{"User":"Player1"}"#, "")).await;
    let api = Api::local_with_gap(&base, Duration::from_millis(300));
    let started = Instant::now();
    api.profile(USER, KEY).await.unwrap();
    api.profile(USER, KEY).await.unwrap();
    api.profile(USER, KEY).await.unwrap();
    assert!(
        started.elapsed() >= Duration::from_millis(600),
        "{:?}",
        started.elapsed()
    );
}

#[tokio::test]
async fn completion_pages_until_the_total_and_stops_at_a_bound() {
    let page = |offset: usize, n: usize| {
        let results: Vec<String> = (0..n)
            .map(|i| format!(r#"{{"GameID":{},"Title":"G","MaxPossible":5,"NumAwarded":1,"NumAwardedHardcore":0}}"#, offset + i + 1))
            .collect();
        ok(
            &format!(
                r#"{{"Count":{n},"Total":700,"Results":[{}]}}"#,
                results.join(",")
            ),
            "",
        )
    };
    let path = |o: usize| {
        leak(format!(
            "/API/API_GetUserCompletionProgress.php?u={USER}&c=500&o={o}&y={KEY}"
        ))
    };
    let (base, seen) =
        store_server(vec![(path(0), page(0, 500)), (path(500), page(500, 200))]).await;
    let games = Api::local(&base).completion(USER, KEY, NOW).await.unwrap();
    assert_eq!(games.len(), 700);
    assert_eq!(seen.lock().unwrap().len(), 2);
}

async fn slow_list_server(delay: Duration) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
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
                let body = if head.contains("API_GetGameList") {
                    tokio::time::sleep(delay).await;
                    "[]"
                } else {
                    r#"{"User":"Player1"}"#
                };
                let _ = socket.write_all(ok(body, "").as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    format!("http://127.0.0.1:{port}")
}

#[tokio::test]
async fn a_page_request_does_not_wait_for_a_list_download_and_lists_go_one_at_a_time() {
    let delay = Duration::from_millis(700);
    let base = slow_list_server(delay).await;
    let api = Arc::new(Api::local_with_gap(&base, Duration::from_millis(100)));
    let started = Instant::now();
    let first = {
        let api = api.clone();
        tokio::spawn(async move { api.game_list(KEY, 1).await })
    };
    let second = {
        let api = api.clone();
        tokio::spawn(async move { api.game_list(KEY, 2).await })
    };
    tokio::time::sleep(Duration::from_millis(50)).await;
    api.profile(USER, KEY).await.unwrap();
    assert!(started.elapsed() < delay, "{:?}", started.elapsed());
    first.await.unwrap().unwrap();
    second.await.unwrap().unwrap();
    assert!(started.elapsed() >= delay * 2, "{:?}", started.elapsed());
}
