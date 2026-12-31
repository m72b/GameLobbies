use super::*;
use crate::accounts::http::tests::{ok, store_server, store_server_any};
use crate::accounts::http::MAX_RESPONSE_BYTES;

const KEY: &str = "0123456789abcdef0123456789abcdef";
const STEAM_ID: &str = "76561197960287930";
const NOW: i64 = 1_800_000_000_000;

fn assert_no_credentials(text: &str) {
    assert!(!text.contains(KEY), "key leaked: {text}");
    assert!(!text.contains(STEAM_ID), "SteamID leaked: {text}");
    assert!(!text.contains("key="), "query leaked: {text}");
}

fn response(status: u16, body: &str) -> String {
    format!(
        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

#[test]
fn a_schema_is_parsed_cleaned_and_deduplicated() {
    let body = br#"{"game":{"gameName":"X","gameVersion":"1","availableGameStats":{"achievements":[
            {"name":"ACH_1","defaultvalue":0,"displayName":"  First \n win ","hidden":0,"description":"Win once.","icon":"https://cdn.akamai.steamstatic.com/steamcommunity/public/images/apps/1/a.jpg","icongray":"http://media.steampowered.com/steamcommunity/public/images/apps/1/b.jpg"},
            {"name":"ACH_2","displayName":"Secret","hidden":1,"icon":"https://evil.example/a.jpg","icongray":"x"},
            {"name":"ACH_1","displayName":"Duplicate","hidden":1},
            {"name":"","displayName":"No id"},
            {"displayName":"No name either"},
            {"name":"ACH_3","displayName":"   ","description":"  \n  "}
        ]}}}"#;
    let got = parse_schema(body).unwrap();
    assert_eq!(got.len(), 3);
    assert_eq!(got[0].id, "ACH_1");
    assert_eq!(got[0].name, "First win");
    assert_eq!(got[0].description.as_deref(), Some("Win once."));
    assert!(!got[0].hidden);
    assert_eq!(
        got[0].icon.as_deref(),
        Some("https://cdn.akamai.steamstatic.com/steamcommunity/public/images/apps/1/a.jpg")
    );
    assert_eq!(
        got[0].icon_locked.as_deref(),
        Some("https://media.steampowered.com/steamcommunity/public/images/apps/1/b.jpg")
    );
    assert_eq!(got[1].id, "ACH_2");
    assert!(got[1].hidden);
    assert_eq!(got[1].description, None);
    assert_eq!(
        (got[1].icon.as_deref(), got[1].icon_locked.as_deref()),
        (None, None)
    );
    assert_eq!(got[2].name, "ACH_3");
    assert_eq!(got[2].description, None);
}

#[test]
fn long_names_and_descriptions_are_capped() {
    let long = "x".repeat(900);
    let id = "i".repeat(257);
    let body = format!(
        r#"{{"game":{{"availableGameStats":{{"achievements":[
            {{"name":"{id}","displayName":"skipped"}},
            {{"name":"OK","displayName":"{long}","description":"{long}"}}]}}}}}}"#
    );
    let got = parse_schema(body.as_bytes()).unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].name.chars().count(), 200);
    assert_eq!(got[0].description.as_ref().unwrap().chars().count(), 500);
}

#[test]
fn games_without_achievements_are_an_empty_list() {
    for body in [
        &br#"{"game":{}}"#[..],
        br#"{"game":{"gameName":"X","availableGameStats":{}}}"#,
        br#"{"game":{"availableGameStats":{"achievements":[]}}}"#,
        br#"{"game":{"availableGameStats":{"stats":[{"name":"s"}]}}}"#,
    ] {
        assert_eq!(parse_schema(body).unwrap(), Vec::new());
    }
}

#[test]
fn invalid_schemas_are_errors() {
    for body in [
        &b""[..],
        b"<html>",
        b"[]",
        br#"{}"#,
        br#"{"game":[]}"#,
        br#"{"game":{"availableGameStats":{"achievements":{"a":1}}}}"#,
        br#"{"game":{"availableGameStats":5}}"#,
    ] {
        assert!(
            matches!(parse_schema(body), Err(FetchError::Invalid(_))),
            "{}",
            String::from_utf8_lossy(body)
        );
    }
    let many = format!(
        r#"{{"game":{{"availableGameStats":{{"achievements":[{}]}}}}}}"#,
        (0..=MAX_ENTRIES)
            .map(|i| format!(r#"{{"name":"A{i}","displayName":"a"}}"#))
            .collect::<Vec<_>>()
            .join(",")
    );
    assert!(matches!(
        parse_schema(many.as_bytes()),
        Err(FetchError::Invalid(_))
    ));
}

#[test]
fn icons_must_be_https_images_from_steam_hosts() {
    let ok = |s: &str| clean_icon(s);
    assert_eq!(
        ok("https://steamcdn-a.akamaihd.net/a/b.jpg").as_deref(),
        Some("https://steamcdn-a.akamaihd.net/a/b.jpg")
    );
    assert_eq!(
        ok("http://cdn.cloudflare.steamstatic.com/a.jpg").as_deref(),
        Some("https://cdn.cloudflare.steamstatic.com/a.jpg")
    );
    assert_eq!(
        ok("https://CDN.AKAMAI.STEAMSTATIC.COM/a.jpg").as_deref(),
        Some("https://cdn.akamai.steamstatic.com/a.jpg")
    );
    for bad in [
        "",
        "a.jpg",
        "ftp://cdn.akamai.steamstatic.com/a.jpg",
        "https://evil.example/a.jpg",
        "https://steamstatic.com/a.jpg",
        "https://evilsteamstatic.com/a.jpg",
        "https://cdn.akamai.steamstatic.com.evil.example/a.jpg",
        "https://user@cdn.akamai.steamstatic.com/a.jpg",
        "https://user:pw@cdn.akamai.steamstatic.com/a.jpg",
        "https://cdn.akamai.steamstatic.com:8443/a.jpg",
        "http://cdn.akamai.steamstatic.com:8080/a.jpg",
        "https://127.0.0.1/a.jpg",
        "https://media.steampowered.com.evil.example/a.jpg",
        "https://store.steampowered.com/a.jpg",
        "javascript:alert(1)",
        "data:image/png;base64,AAAA",
    ] {
        assert_eq!(ok(bad), None, "{bad}");
    }
    assert_eq!(
        ok(&format!(
            "https://cdn.akamai.steamstatic.com/{}",
            "a".repeat(600)
        )),
        None
    );
}

#[test]
fn player_progress_counts_unlocked_entries_with_believable_times() {
    let body = br#"{"playerstats":{"steamID":"1","gameName":"X","success":true,"achievements":[
            {"apiname":"A","achieved":1,"unlocktime":1700000000},
            {"apiname":"B","achieved":0,"unlocktime":0},
            {"apiname":"C","achieved":1,"unlocktime":0},
            {"apiname":"D","achieved":1,"unlocktime":100},
            {"apiname":"E","achieved":0,"unlocktime":1700000000},
            {"apiname":"F","achieved":1,"unlocktime":99999999999},
            {"apiname":"","achieved":1},
            {"achieved":1}
        ]}}"#;
    let got = parse_player(body, NOW).unwrap().unwrap();
    let ids: Vec<_> = got.iter().map(|u| u.id.as_str()).collect();
    assert_eq!(ids, ["A", "C", "D", "F"]);
    assert_eq!(got[0].at, Some(1_700_000_000_000));
    assert_eq!((got[1].at, got[2].at, got[3].at), (None, None, None));
}

#[test]
fn duplicate_player_entries_unlock_with_the_earliest_time() {
    let body = br#"{"playerstats":{"success":true,"achievements":[
            {"apiname":"A","achieved":0,"unlocktime":1600000000},
            {"apiname":"A","achieved":1,"unlocktime":1700000500},
            {"apiname":"A","achieved":1,"unlocktime":1700000100},
            {"apiname":"A","achieved":1,"unlocktime":0},
            {"apiname":"B","achieved":1,"unlocktime":0},
            {"apiname":"B","achieved":1,"unlocktime":1700000200},
            {"apiname":"C","achieved":0},
            {"apiname":"C","achieved":0}
        ]}}"#;
    let got = parse_player(body, NOW).unwrap().unwrap();
    assert_eq!(
        got,
        vec![
            Unlock {
                id: "A".into(),
                at: Some(1_700_000_100_000)
            },
            Unlock {
                id: "B".into(),
                at: Some(1_700_000_200_000)
            },
        ]
    );
}

#[test]
fn a_player_without_a_list_has_nothing_recorded() {
    for body in [
        &br#"{"playerstats":{"success":true}}"#[..],
        br#"{"playerstats":{"success":true,"achievements":[]}}"#,
        br#"{"playerstats":{"success":false,"error":"Requested app has no stats"}}"#,
    ] {
        assert_eq!(parse_player(body, NOW).unwrap(), None);
    }
    assert_eq!(
        parse_player(
            br#"{"playerstats":{"success":true,"achievements":[{"apiname":"A","achieved":0}]}}"#,
            NOW
        )
        .unwrap(),
        Some(Vec::new())
    );
    assert_eq!(
        parse_player(
            br#"{"playerstats":{"success":false,"error":"Profile is not public"}}"#,
            NOW
        ),
        Err(FetchError::Private)
    );
    for body in [
        &b"<html>"[..],
        br#"{}"#,
        br#"{"playerstats":[]}"#,
        br#"{"playerstats":{"success":false,"error":"boom"}}"#,
        br#"{"playerstats":{"success":true,"achievements":"x"}}"#,
    ] {
        assert!(
            matches!(parse_player(body, NOW), Err(FetchError::Invalid(_))),
            "{}",
            String::from_utf8_lossy(body)
        );
    }
}

#[test]
fn percentages_accept_strings_and_numbers_and_ignore_bad_values() {
    let body = br#"{"achievementpercentages":{"achievements":[
            {"name":"A","percent":"73.9"},
            {"name":"B","percent":12.5},
            {"name":"C","percent":"abc"},
            {"name":"D","percent":"101"},
            {"name":"E","percent":-1},
            {"name":"F","percent":"NaN"},
            {"name":"G","percent":"inf"},
            {"name":"A","percent":"5"},
            {"name":"H","percent":0},
            {"name":"I","percent":100},
            {"name":"J"},
            {"name":"","percent":"1"}
        ]}}"#;
    let got = parse_percents(body).unwrap();
    assert_eq!(got.len(), 4);
    assert_eq!(got["A"], 73.9);
    assert_eq!(got["B"], 12.5);
    assert_eq!(got["H"], 0.0);
    assert_eq!(got["I"], 100.0);
    assert_eq!(
        parse_percents(br#"{"achievementpercentages":{}}"#).unwrap(),
        Percents::new()
    );
    for body in [&b"{}"[..], b"nope", br#"{"achievementpercentages":[]}"#] {
        assert!(matches!(parse_percents(body), Err(FetchError::Invalid(_))));
    }
}

#[test]
fn failures_are_classified_by_status_and_body() {
    let html = br#"<html><body><h1>Forbidden</h1>Access is denied. Retrying will not help. Please verify your <pre>key=</pre> parameter.</body></html>"#;
    let private = br#"{"playerstats":{"error":"Profile is not public","success":false}}"#;
    let no_stats = br#"{"playerstats":{"error":"Requested app has no stats","success":false}}"#;
    type Row<'a> = (Call, u16, &'a [u8], Result<(), FetchError>);
    let table: [Row; 17] = [
        (Call::Schema, 401, b"", Err(FetchError::Rejected)),
        (Call::Schema, 403, html, Err(FetchError::Rejected)),
        (Call::Player, 403, html, Err(FetchError::Rejected)),
        (Call::Player, 403, private, Err(FetchError::Private)),
        (Call::Player, 400, private, Err(FetchError::Private)),
        (Call::Player, 400, no_stats, Ok(())),
        (Call::Player, 403, no_stats, Ok(())),
        (Call::Schema, 403, b"{}", Ok(())),
        (Call::Percents, 403, b"{}", Ok(())),
        (Call::Player, 403, b"{}", Err(FetchError::Status(403))),
        (Call::Schema, 403, b"nope", Err(FetchError::Status(403))),
        (Call::Schema, 403, b"", Err(FetchError::Status(403))),
        (Call::Schema, 400, b"{}", Ok(())),
        (Call::Schema, 429, b"", Err(FetchError::RateLimited)),
        (Call::Player, 500, b"", Err(FetchError::Status(500))),
        (Call::Percents, 404, b"{}", Err(FetchError::Status(404))),
        (Call::Percents, 503, b"", Err(FetchError::Status(503))),
    ];
    for (call, status, body, expected) in table {
        assert_eq!(
            classify(call, status, body),
            expected,
            "{call:?} {status} {}",
            String::from_utf8_lossy(body)
        );
    }
}

#[tokio::test]
async fn requests_use_the_documented_calls_and_the_key_stays_off_the_global_one() {
    let schema = ok(
        r#"{"game":{"availableGameStats":{"achievements":[{"name":"A","displayName":"A"}]}}}"#,
        "",
    );
    let player = ok(
        r#"{"playerstats":{"success":true,"achievements":[{"apiname":"A","achieved":1,"unlocktime":1700000000}]}}"#,
        "",
    );
    let percents = ok(
        r#"{"achievementpercentages":{"achievements":[{"name":"A","percent":"50.5"}]}}"#,
        "",
    );
    let (base, seen) = store_server(vec![
        (
            "/ISteamUserStats/GetSchemaForGame/v2/?key=0123456789abcdef0123456789abcdef&appid=570&l=english&format=json",
            schema,
        ),
        (
            "/ISteamUserStats/GetPlayerAchievements/v1/?key=0123456789abcdef0123456789abcdef&steamid=76561197960287930&appid=570&l=english&format=json",
            player,
        ),
        (
            "/ISteamUserStats/GetGlobalAchievementPercentagesForApp/v2/?gameid=570&format=json",
            percents,
        ),
    ])
    .await;
    let api = Api::new(Endpoint::local(&base)).unwrap();
    assert_eq!(api.definitions(KEY, "570").await.unwrap().len(), 1);
    let progress = api
        .progress(KEY, STEAM_ID, "570", NOW)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(progress[0].at, Some(1_700_000_000_000));
    assert_eq!(api.percents("570").await.unwrap()["A"], 50.5);
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 3);
    let global = seen
        .iter()
        .find(|l| l.contains("globalachievementpercentages"))
        .unwrap();
    let first_line = global.lines().next().unwrap();
    assert!(
        !global.contains(KEY) && !global.contains(STEAM_ID),
        "{global}"
    );
    assert!(!first_line.contains("key"), "{first_line}");
}

#[tokio::test]
async fn failing_answers_become_fixed_errors_without_credentials() {
    let html = "<html>Please verify your <pre>key=</pre> parameter</html>";
    type Case<'a> = (u16, &'a str, Result<Vec<Definition>, FetchError>);
    let cases: [Case; 6] = [
        (401, "", Err(FetchError::Rejected)),
        (403, html, Err(FetchError::Rejected)),
        (403, "{}", Ok(Vec::new())),
        (429, "", Err(FetchError::RateLimited)),
        (500, "boom", Err(FetchError::Status(500))),
        (
            200,
            "nope",
            Err(FetchError::Invalid("it is not the expected JSON.")),
        ),
    ];
    for (status, body, expected) in cases {
        let (base, _) = store_server_any(response(status, body)).await;
        let api = Api::new(Endpoint::local(&base)).unwrap();
        let got = api.definitions(KEY, "570").await;
        assert_eq!(got, expected, "{status}");
        if let Err(e) = got {
            assert_no_credentials(&format!("{e:?}"));
            assert_no_credentials(&e.message_for("Steam"));
        }
    }
    let (base, _) = store_server_any(response(
        403,
        r#"{"playerstats":{"error":"Profile is not public","success":false}}"#,
    ))
    .await;
    let api = Api::new(Endpoint::local(&base)).unwrap();
    let e = api.progress(KEY, STEAM_ID, "570", NOW).await.unwrap_err();
    assert_eq!(e, FetchError::Private);
    assert_no_credentials(&format!("{e:?}"));
    let (base, _) = store_server_any(response(
        400,
        r#"{"playerstats":{"error":"Requested app has no stats","success":false}}"#,
    ))
    .await;
    let api = Api::new(Endpoint::local(&base)).unwrap();
    assert_eq!(api.progress(KEY, STEAM_ID, "570", NOW).await.unwrap(), None);
    let (base, _) = store_server_any(response(200, &"x".repeat(MAX_RESPONSE_BYTES + 1))).await;
    let api = Api::new(Endpoint::local(&base)).unwrap();
    assert!(matches!(
        api.definitions(KEY, "570").await,
        Err(FetchError::Invalid(_))
    ));
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let api = Api::new(Endpoint::local(&format!("http://127.0.0.1:{port}"))).unwrap();
    let e = api.definitions(KEY, "570").await.unwrap_err();
    assert!(matches!(e, FetchError::Network(_)), "{e:?}");
    assert_no_credentials(&format!("{e:?}"));
    assert_no_credentials(&e.message_for("Steam"));
    assert_no_credentials(&format!("{api:?}"));
}

#[test]
fn production_requests_only_go_to_the_steam_api_over_https() {
    let endpoint = Endpoint::production();
    assert_eq!(endpoint.base.scheme(), "https");
    assert_eq!(endpoint.base.host_str(), Some(HOST));
    assert!(Api::new(endpoint).is_ok());
    let bad = Endpoint {
        base: url::Url::parse("http://api.steampowered.com/").unwrap(),
        https_only: true,
    };
    assert!(Api::new(bad).is_err());
    let other = Endpoint {
        base: url::Url::parse("https://example.com/").unwrap(),
        https_only: true,
    };
    assert!(Api::new(other).is_err());
}
