use super::*;
use crate::accounts::http::tests::{ok, store_server};

const CODE_TEXT: &str = "AbCdEf0123456789_-xyzAbCdEf0123456789";

#[test]
fn the_browser_opens_exactly_gogs_galaxy_sign_in() {
    let url = auth_url();
    assert_eq!(
        url.as_str(),
        "https://auth.gog.com/auth?client_id=46899977096215655&redirect_uri=https%3A%2F%2Fembed.gog.com%2Fon_login_success%3Forigin%3Dclient&response_type=code&layout=client2"
    );
    assert!(is_auth_url(&url));
    assert!(!is_auth_url(
        &Url::parse("https://auth.gog.com/auth").unwrap()
    ));
}

#[test]
fn pasted_addresses_are_checked_strictly() {
    let ok_url = format!("https://embed.gog.com/on_login_success?origin=client&code={CODE_TEXT}");
    assert_eq!(parse_pasted(&ok_url), Ok(CODE_TEXT.into()));
    assert_eq!(parse_pasted(&format!("  {ok_url}\n")), Ok(CODE_TEXT.into()));
    assert_eq!(parse_pasted(CODE_TEXT), Ok(CODE_TEXT.into()));
    for (bad, why) in [
        ("".to_string(), PasteError::Empty),
        ("x".repeat(5000), PasteError::TooLong),
        (
            format!("http://embed.gog.com/on_login_success?code={CODE_TEXT}"),
            PasteError::WrongAddress,
        ),
        (
            format!("https://embed.gog.com.evil.example/on_login_success?code={CODE_TEXT}"),
            PasteError::WrongAddress,
        ),
        (
            format!("https://evil.example/on_login_success?code={CODE_TEXT}"),
            PasteError::WrongAddress,
        ),
        (
            format!("https://embed.gog.com:444/on_login_success?code={CODE_TEXT}"),
            PasteError::WrongAddress,
        ),
        (
            format!("https://u@embed.gog.com/on_login_success?code={CODE_TEXT}"),
            PasteError::WrongAddress,
        ),
        (
            format!("https://embed.gog.com/other?code={CODE_TEXT}"),
            PasteError::WrongAddress,
        ),
        (
            format!("https://embed.gog.com/on_login_success?code={CODE_TEXT}&code={CODE_TEXT}"),
            PasteError::WrongAddress,
        ),
        (
            format!("https://embed.gog.com/on_login_success?code={CODE_TEXT}&x=1"),
            PasteError::WrongAddress,
        ),
        (
            format!("https://embed.gog.com/on_login_success?code={CODE_TEXT}#f"),
            PasteError::WrongAddress,
        ),
        (
            "https://embed.gog.com/on_login_success?code=a%20b".to_string(),
            PasteError::WrongAddress,
        ),
        (
            "https://embed.gog.com/on_login_success?origin=client".to_string(),
            PasteError::NoCode,
        ),
        ("short".to_string(), PasteError::WrongAddress),
    ] {
        assert_eq!(
            parse_pasted(&bad),
            Err(why),
            "{}",
            &bad[..bad.len().min(80)]
        );
        assert!(!why.message().contains(CODE_TEXT));
    }
}

fn token_body(access: &str) -> String {
    format!(
        r#"{{"expires_in":3600,"token_type":"bearer","access_token":"{access}","user_id":"48628349957132247","refresh_token":"REFRESHrefresh0123456789","session_id":"s"}}"#
    )
}

#[test]
fn token_answers_are_checked() {
    let t = parse_token_response(token_body("ACCESSaccess0123456789").as_bytes(), 1000).unwrap();
    assert_eq!(
        (t.user_id.as_str(), t.expires_at),
        ("48628349957132247", 1000 + 3_600_000)
    );
    assert!(!format!("{t:?}").contains("ACCESS"));
    for bad in [
        &br#"{"access_token":"short","refresh_token":"REFRESHrefresh0123456789","user_id":"1"}"#[..],
        br#"{"access_token":"ACCESSaccess0123456789","refresh_token":"REFRESHrefresh0123456789","user_id":"x1"}"#,
        br#"{"access_token":"ACCESS access 0123456789","refresh_token":"REFRESHrefresh0123456789","user_id":"1"}"#,
        br#"{"error":"invalid_grant"}"#,
        b"<html>",
    ] {
        assert!(parse_token_response(bad, 0).is_err());
    }
    let t = parse_token_response(br#"{"expires_in":-5,"access_token":"ACCESSaccess0123456789","refresh_token":"REFRESHrefresh0123456789","user_id":7}"#, 0).unwrap();
    assert_eq!(t.expires_at, 60_000);
}

#[tokio::test]
async fn codes_and_refresh_tokens_are_exchanged_at_the_token_endpoint() {
    let http = StoreHttp::local(Default::default());
    let (base2, seen2) = crate::accounts::http::tests::store_server_any(ok(
        &token_body("ACCESSaccess0123456789"),
        "",
    ))
    .await;
    let endpoints = Endpoints::local(&base2);
    let tokens = exchange(&http, &endpoints, CODE_TEXT).await.unwrap();
    assert_eq!(tokens.access, "ACCESSaccess0123456789");
    let request = seen2.lock().unwrap()[0].clone();
    assert!(request.starts_with("get /auth/token?"), "{request}");
    for part in [
        "client_id=46899977096215655",
        "grant_type=authorization_code",
        &format!("code={}", CODE_TEXT.to_ascii_lowercase()),
        "redirect_uri=https%3a%2f%2fembed.gog.com%2fon_login_success%3forigin%3dclient",
    ] {
        assert!(request.contains(part), "{part} in {request}");
    }
    refresh(&http, &endpoints, "REFRESHrefresh0123456789")
        .await
        .unwrap();
    assert!(seen2.lock().unwrap()[1].contains("grant_type=refresh_token"));
    assert!(seen2
        .lock()
        .unwrap()
        .iter()
        .all(|h| !h.contains("authorization:")));
    let (base3, _) = crate::accounts::http::tests::store_server_any(
        "HTTP/1.1 400 X\r\nContent-Length: 27\r\nConnection: close\r\n\r\n{\"error\":\"invalid_grant\"}  ".into(),
    )
    .await;
    assert_eq!(
        exchange(&http, &Endpoints::local(&base3), CODE_TEXT).await,
        Err(FetchError::Rejected)
    );
}

#[tokio::test]
async fn the_library_titles_and_playtime_come_from_the_token_apis() {
    let products = r#"[{"id":1207658924,"title":"The Witcher","game_type":"game"},{"id":"1495134320","title":"Gwent"},{"id":5,"title":"A DLC","game_type":"dlc"}]"#;
    let (base, seen) = store_server(vec![
        (
            "/embed/userData.json",
            ok(r#"{"isLoggedIn":true,"username":"gamer"}"#, ""),
        ),
        (
            "/embed/user/data/games",
            ok(r#"{"owned":[1207658924,1495134320,5]}"#, ""),
        ),
        (
            "/api/products?ids=1207658924%2C1495134320%2C5",
            ok(products, ""),
        ),
        (
            "/gameplay/games/1207658924/users/42/sessions",
            ok(r#"{"time_sum":90,"sessions":[]}"#, ""),
        ),
    ])
    .await;
    let http = StoreHttp::local(Default::default()).with_bearer("ACCESSaccess0123456789");
    let far = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let out = fetch(&http, &Endpoints::local(&base), "42", &HashMap::new(), far)
        .await
        .unwrap();
    assert!(out.complete);
    assert_eq!(out.playtime_checked.len(), 2);
    assert_eq!(out.owned_ids.len(), 3);
    let titles: Vec<&str> = out.games.iter().map(|g| g.title.as_str()).collect();
    assert_eq!(titles, ["The Witcher", "Gwent"]);
    assert_eq!(out.games[0].playtime_seconds, Some(5400));
    assert_eq!(out.games[1].playtime_seconds, None);
    assert_eq!(
        out.games[0].launch.as_deref(),
        Some("goggalaxy://openGameView/1207658924")
    );
    let seen = seen.lock().unwrap();
    assert!(seen
        .iter()
        .all(|h| h.contains("authorization: bearer accessaccess0123456789")));
}

#[tokio::test]
async fn playtime_stops_at_the_deadline_and_goes_oldest_first() {
    let (base, seen) = store_server(vec![
        (
            "/embed/userData.json",
            ok(r#"{"isLoggedIn":true,"username":"gamer"}"#, ""),
        ),
        ("/embed/user/data/games", ok(r#"{"owned":[1,2,3]}"#, "")),
        (
            "/api/products?ids=1%2C2%2C3",
            ok(
                r#"[{"id":1,"title":"A"},{"id":2,"title":"B"},{"id":3,"title":"C"}]"#,
                "",
            ),
        ),
    ])
    .await;
    let http = StoreHttp::local(Default::default()).with_bearer("ACCESSaccess0123456789");
    let past = std::time::Instant::now();
    let out = fetch(&http, &Endpoints::local(&base), "42", &HashMap::new(), past)
        .await
        .unwrap();
    assert!(out.complete);
    assert_eq!(out.games.len(), 3);
    assert!(out.playtime_checked.is_empty());
    assert!(!seen
        .lock()
        .unwrap()
        .iter()
        .any(|h| h.contains("/gameplay/")));
    seen.lock().unwrap().clear();
    let ages: HashMap<String, i64> = [("1".to_string(), 500), ("2".to_string(), 100)].into();
    let far = std::time::Instant::now() + std::time::Duration::from_secs(60);
    fetch(&http, &Endpoints::local(&base), "42", &ages, far)
        .await
        .unwrap();
    let order: Vec<String> = seen
        .lock()
        .unwrap()
        .iter()
        .filter_map(|h| {
            h.split("/gameplay/games/")
                .nth(1)
                .map(|r| r.split('/').next().unwrap().to_string())
        })
        .collect();
    assert_eq!(order, ["3", "2", "1"]);
}

#[test]
fn hostile_answers_are_errors_not_panics() {
    assert_eq!(
        parse_basic(br#"{"isLoggedIn":false}"#),
        Err(FetchError::Rejected)
    );
    assert!(parse_basic(br#"{"isLoggedIn":true,"username":"../x"}"#).is_err());
    assert!(parse_owned(br#"{"other":[]}"#).is_err());
    let huge = format!(r#"{{"owned":[{}]}}"#, vec!["1"; MAX_GAMES + 1].join(","));
    assert!(parse_owned(huge.as_bytes()).is_err());
    let ids = parse_owned(br#"{"owned":[1,"2","../x",-1,1.5,null]}"#).unwrap();
    assert_eq!(ids.len(), 2);
    assert!(parse_products(b"{}").is_err());
    assert_eq!(
        parse_products(br#"[{"id":"x","title":"A"},{"id":1,"title":"  "},{"id":2}]"#).unwrap(),
        []
    );
    assert_eq!(
        parse_time_sum(br#"{"time_sum":99999999999}"#),
        Some(MAX_MINUTES as i64)
    );
    assert_eq!(parse_time_sum(br#"{"time_sum":-1}"#), None);
    assert_eq!(parse_time_sum(b"<html>"), None);
    let link = launch_link("1207658924").unwrap();
    assert_eq!(crate::launch::validate_launch_uri(&link).unwrap(), link);
    assert!(crate::validation::renderer_link_ok(&link));
    assert_eq!(launch_link("12a"), None);
}
