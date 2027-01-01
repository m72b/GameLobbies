use super::*;
use crate::accounts::http::tests::{ok, store_server};

fn entry(name: &str, concept: Value, title: &str, platform: &str) -> Value {
    json!({
        "__typename": "GameLibraryTitle",
        "conceptId": concept,
        "entitlementId": format!("EP0000-{title}-SYNTHETIC0000000"),
        "image": { "__typename": "Media", "url": "https://image.example/icon0.png" },
        "isActive": true,
        "isDownloadable": true,
        "isPreOrder": false,
        "membership": "NONE",
        "name": name,
        "platform": platform,
        "productId": format!("EP0000-{title}-SYNTHETIC0000000"),
        "titleId": title
    })
}

fn page(games: &[Value], offset: usize, last: bool) -> String {
    json!({ "data": { "purchasedTitlesRetrieve": {
        "__typename": "GameList",
        "games": games,
        "pageInfo": { "isLast": last, "offset": offset, "size": games.len(), "totalCount": 999 }
    } } })
    .to_string()
}

fn ids(out: &FetchOutcome) -> Vec<&str> {
    out.games.iter().map(|g| g.store_id.as_str()).collect()
}

#[test]
fn ps4_and_ps5_versions_merge_by_concept_and_every_entry_is_owned_only() {
    let purchased = vec![
        entry("Synthetic Racer", json!("100001"), "CUSA00001_00", "PS4"),
        entry("Synthetic Racer PS5", json!(100001), "PPSA00001_00", "PS5"),
        entry("Lonely Title", Value::Null, "CUSA00002_00", "PS4"),
        entry("Lonely Title", Value::Null, "PPSA00002_00", "PS5"),
        entry("Concept Later", Value::Null, "CUSA00003_00", "PS4"),
        entry("Concept Later", json!("100003"), "PPSA00003_00", "PS5"),
    ];
    let out = outcome(&purchased, &[], true);
    assert_eq!(
        ids(&out),
        ["concept-100001", "concept-100003", "title-CUSA00002_00"]
    );
    let racer = &out.games[0];
    assert_eq!(racer.title, "Synthetic Racer PS5");
    assert!(out.complete);
    for game in &out.games {
        let link = game.launch.as_deref().unwrap();
        assert_eq!(link, format!("owned-only:playstation:{}", game.store_id));
        assert!(crate::launch::is_owned_only(link));
        assert!(crate::launch::validate_launch_uri(link).is_err());
        assert!(
            crate::launch::owned_only_message("X", "PlayStation", link).contains("console game")
        );
    }
    assert_eq!(out.owned_ids.len(), 3);
}

#[test]
fn only_explicit_fields_skip_entries() {
    let mut plus = entry("Monthly Game", json!("200001"), "CUSA10001_00", "PS4");
    plus["membership"] = json!("PS_PLUS");
    let mut pre = entry("Coming Soon", json!("200002"), "PPSA10002_00", "PS5");
    pre["isPreOrder"] = json!(true);
    let mut gone = entry("Expired", json!("200003"), "PPSA10003_00", "PS5");
    gone["isActive"] = json!(false);
    let odd = entry("Odd Name Demo", json!("200004"), "PPSA10004_00", "PS5");
    let no_name = entry("   ", json!("200005"), "PPSA10005_00", "PS5");
    let no_id = json!({ "name": "No Id At All", "conceptId": null, "titleId": "../x" });
    let from_product =
        json!({ "name": "From Product", "productId": "UP0000-CUSA20006_00-SYNTHETIC" });
    let zero = json!({ "name": "Zero Concept", "conceptId": "0000", "titleId": "CUSA20007_00" });
    let out = outcome(
        &[plus, pre, gone, odd, no_name, no_id, from_product, zero],
        &[],
        true,
    );
    assert_eq!(
        ids(&out),
        ["concept-200004", "title-CUSA20006_00", "title-CUSA20007_00"]
    );
}

#[test]
fn played_games_are_added_and_merge_with_bought_ones() {
    let bought = vec![entry("Bought Game", json!("300001"), "PPSA30001_00", "PS5")];
    let played = vec![
        json!({ "name": "Bought Game", "conceptId": 300001, "titleId": "PPSA30001_00", "platform": "PS5", "lastPlayedDateTime": "2026-01-01T00:00:00.000Z" }),
        json!({ "name": "Disc Game", "conceptId": 300002, "titleId": "CUSA30002_00", "platform": "PS4", "membership": "PS_PLUS" }),
    ];
    let out = outcome(&bought, &played, false);
    assert_eq!(ids(&out), ["concept-300001", "concept-300002"]);
    assert!(!out.complete);
}

#[test]
fn signed_out_odd_or_hostile_answers_are_errors() {
    let denied = br#"{"errors":[{"message":"Access denied! You need to be authorized to perform this action!"}],"data":{"purchasedTitlesRetrieve":null}}"#;
    assert_eq!(
        parse_list(denied, PURCHASED_FIELD),
        Err(FetchError::Rejected)
    );
    let stale = br#"{"errors":[{"message":"PersistedQueryNotFound","extensions":{"code":"PERSISTED_QUERY_NOT_FOUND"}}]}"#;
    assert!(matches!(
        parse_list(stale, PURCHASED_FIELD),
        Err(FetchError::Invalid(_))
    ));
    let other = br#"{"errors":[{"message":"Something broke"}],"data":null}"#;
    assert!(matches!(
        parse_list(other, PURCHASED_FIELD),
        Err(FetchError::Invalid(_))
    ));
    for bad in [
        &b"<html>sign in</html>"[..],
        br#"{"data":{}}"#,
        br#"{"data":{"purchasedTitlesRetrieve":{"games":"many"}}}"#,
        br#"[]"#,
    ] {
        assert!(matches!(
            parse_list(bad, PURCHASED_FIELD),
            Err(FetchError::Invalid(_))
        ));
    }
    let (games, info) = parse_list(page(&[], 0, true).as_bytes(), PURCHASED_FIELD).unwrap();
    assert!(games.is_empty());
    assert_eq!(info.unwrap().is_last, Some(true));
    let long = "x".repeat(5000);
    let out = outcome(&[json!({ "name": long, "conceptId": "1" })], &[], true);
    assert!(out.games[0].title.chars().count() <= crate::accounts::http::MAX_NAME_CHARS);
}

#[test]
fn requests_are_the_web_library_queries_on_sony_hosts_only() {
    let url = purchased_url(&graphql(), 200, PAGE_SIZE);
    assert_eq!(url.host_str(), Some("web.np.playstation.com"));
    assert_eq!(url.path(), "/api/graphql/v1/op");
    let q: HashMap<String, String> = url.query_pairs().into_owned().collect();
    assert_eq!(q["operationName"], "getPurchasedGameList");
    let vars: Value = serde_json::from_str(&q["variables"]).unwrap();
    assert_eq!(vars["start"], 200);
    assert_eq!(vars["size"], PAGE_SIZE);
    let ext: Value = serde_json::from_str(&q["extensions"]).unwrap();
    assert_eq!(ext["persistedQuery"]["sha256Hash"], PURCHASED_HASH);
    let played = played_url(&graphql());
    let q: HashMap<String, String> = played.query_pairs().into_owned().collect();
    assert_eq!(q["operationName"], "getUserGameList");
    assert!(q["variables"].contains("ps5_native_game"));
    let start = Url::parse(START_URL).unwrap();
    assert!(crate::accounts::signin::navigation_allowed(
        &start,
        LOGIN_HOSTS
    ));
    assert!(!signed_in_page(&start));
    for page in [
        "https://my.account.sony.com/central/signin/?client_id=x",
        "https://ca.account.sony.com/api/authz/v3/oauth/authorize?x=1",
        "https://io.playstation.com/central/auth/login",
        "https://www.playstation.com/en-us/",
    ] {
        assert!(
            crate::accounts::signin::navigation_allowed(&Url::parse(page).unwrap(), LOGIN_HOSTS),
            "{page}"
        );
    }
    for bad in [
        "https://playstation.com.evil.example/",
        "https://sony.com/",
        "https://evil-account.sony.com/",
        "http://www.playstation.com/",
        "https://www.playstation.com:8443/",
        "https://xn--playstaton-0cb.com/",
    ] {
        assert!(
            !crate::accounts::signin::navigation_allowed(&Url::parse(bad).unwrap(), LOGIN_HOSTS),
            "{bad}"
        );
    }
    assert!(signed_in_page(
        &Url::parse("https://www.playstation.com/en-gb/home").unwrap()
    ));
    assert!(!signed_in_page(
        &Url::parse("https://store.playstation.com/").unwrap()
    ));
    for host in API_HOSTS {
        assert!(crate::accounts::cookies::domain_allowed(
            host,
            COOKIE_DOMAINS
        ));
    }
    assert!(!crate::accounts::cookies::domain_allowed(
        "sony.com",
        COOKIE_DOMAINS
    ));
    assert!(!crate::accounts::cookies::domain_allowed(
        "ca.account.sony.com",
        COOKIE_DOMAINS
    ));
}

fn target(url: &Url) -> &'static str {
    Box::leak(format!("{}?{}", url.path(), url.query().unwrap()).into_boxed_str())
}

fn local_base(server: &str) -> Url {
    Url::parse(&format!("{server}/api/graphql/v1/op")).unwrap()
}

fn shape() -> Url {
    local_base("http://127.0.0.1")
}

fn full_page(from: usize) -> Vec<Value> {
    (0..PAGE_SIZE)
        .map(|i| {
            entry(
                &format!("Game {}", from + i),
                json!((from + i).to_string()),
                "CUSA40000_00",
                "PS4",
            )
        })
        .collect()
}

#[tokio::test]
async fn pages_are_read_until_the_last_one_with_the_apollo_header() {
    let second = vec![entry("Last Game", json!("499999"), "PPSA49999_00", "PS5")];
    let played = r#"{"data":{"gameLibraryTitlesRetrieve":{"games":[{"name":"Played Only","conceptId":499998,"titleId":"PPSA49998_00"}]}}}"#;
    let (server, seen) = store_server(vec![
        (
            target(&purchased_url(&shape(), 0, PAGE_SIZE)),
            ok(&page(&full_page(400000), 0, false), ""),
        ),
        (
            target(&purchased_url(&shape(), PAGE_SIZE, PAGE_SIZE)),
            ok(&page(&second, PAGE_SIZE, true), ""),
        ),
        (target(&played_url(&shape())), ok(played, "")),
    ])
    .await;
    let http = StoreHttp::local(Default::default());
    let out = fetch(&http, &local_base(&server)).await.unwrap();
    assert_eq!(out.games.len(), PAGE_SIZE + 2);
    assert!(out.complete);
    let heads = seen.lock().unwrap().clone();
    assert_eq!(heads.len(), 3);
    assert!(heads
        .iter()
        .all(|h| h.contains("x-apollo-operation-name: pn_psn")));
}

#[tokio::test]
async fn a_failed_later_page_or_played_list_never_counts_as_complete() {
    let http = StoreHttp::local(Default::default());
    let (server, _) = store_server(vec![(
        target(&purchased_url(&shape(), 0, PAGE_SIZE)),
        ok(&page(&full_page(500000), 0, false), ""),
    )])
    .await;
    let out = fetch(&http, &local_base(&server)).await.unwrap();
    assert_eq!(out.games.len(), PAGE_SIZE);
    assert!(!out.complete);

    let one = vec![entry("Only Game", json!("600001"), "PPSA60001_00", "PS5")];
    let (server, _) = store_server(vec![
        (
            target(&purchased_url(&shape(), 0, PAGE_SIZE)),
            ok(&page(&one, 0, true), ""),
        ),
        (
            target(&purchased_url(&shape(), 0, 1)),
            ok(&page(&one, 0, true), ""),
        ),
    ])
    .await;
    let base = local_base(&server);
    let out = fetch(&http, &base).await.unwrap();
    assert_eq!(ids(&out), ["concept-600001"]);
    assert!(!out.complete, "the played list was not answered");
    assert_eq!(probe(&http, &base).await, Ok(None));

    let full_played =
        json!({ "data": { "gameLibraryTitlesRetrieve": { "games": full_page(700000) } } });
    let (server, _) = store_server(vec![
        (
            target(&purchased_url(&shape(), 0, PAGE_SIZE)),
            ok(&page(&one, 0, true), ""),
        ),
        (
            target(&played_url(&shape())),
            ok(&full_played.to_string(), ""),
        ),
    ])
    .await;
    let out = fetch(&http, &local_base(&server)).await.unwrap();
    assert_eq!(out.games.len(), PLAYED_LIMIT + 1);
    assert!(!out.complete, "a full played list may be cut off");

    let (server, _) = store_server(Vec::new()).await;
    assert!(
        fetch(&http, &local_base(&server)).await.is_err(),
        "a failed first page is an error"
    );
    let denied =
        r#"{"errors":[{"message":"Access denied"}],"data":{"purchasedTitlesRetrieve":null}}"#;
    let (server, _) = store_server(vec![(
        target(&purchased_url(&shape(), 0, 1)),
        ok(denied, ""),
    )])
    .await;
    assert_eq!(
        probe(&http, &local_base(&server)).await,
        Err(FetchError::Rejected)
    );
}

#[test]
fn the_module_logs_nothing() {
    let source = include_str!("playstation.rs");
    for call in [
        "log::info",
        "log::warn",
        "log::error",
        "log::debug",
        "log::trace",
        "println!",
        "eprintln!",
        "dbg!",
    ] {
        assert!(!source.contains(call), "{call}");
    }
}

#[test]
fn console_games_are_added_beside_a_pc_copy_and_kept_when_the_list_is_partial() {
    use crate::accounts::{apply, AccountStore};
    let database = crate::db::Db::memory().unwrap();
    let mut conn = database.lock();
    let steam = crate::importers::single_route_game(
        "steam:1".into(),
        "Synthetic Saga".into(),
        "Steam",
        None,
        crate::types::GameRoute {
            source_id: "steam".into(),
            store: "Steam".into(),
            app_id: Some("1".into()),
            launch_target: "steam://rungameid/1".into(),
            installed: Some(true),
            ..Default::default()
        },
    );
    crate::db::upsert_imported_games(&mut conn, &[steam]).unwrap();
    let full = outcome(
        &[
            entry("Synthetic Saga", json!("800001"), "PPSA80001_00", "PS5"),
            entry("Other Game", json!("800002"), "PPSA80002_00", "PS5"),
        ],
        &[],
        true,
    );
    let store = AccountStore::Playstation;
    let status = apply::apply_account(&mut conn, store, &Ok(full), 1000, None).unwrap();
    assert_eq!(status.message, "2 games on PlayStation · 2 added");
    let console = crate::db::get_game(&conn, "playstation:concept-800001")
        .unwrap()
        .unwrap();
    assert_eq!(console.store, "PlayStation");
    assert_eq!(console.routes[0].source_id, "playstation-account");
    assert_eq!(console.routes[0].installed, Some(false));
    assert!(crate::db::get_game(&conn, "steam:1").unwrap().is_some());
    let partial = outcome(
        &[entry("Other Game", json!("800002"), "PPSA80002_00", "PS5")],
        &[],
        false,
    );
    apply::apply_account(&mut conn, store, &Ok(partial), 2000, None).unwrap();
    assert!(crate::db::get_game(&conn, "playstation:concept-800001")
        .unwrap()
        .is_some());
    let shorter = outcome(
        &[entry("Other Game", json!("800002"), "PPSA80002_00", "PS5")],
        &[],
        true,
    );
    for at in [2500, 2_000_000_000] {
        apply::apply_account(&mut conn, store, &Ok(shorter.clone()), at, None).unwrap();
        assert!(crate::db::get_game(&conn, "playstation:concept-800001")
            .unwrap()
            .is_some());
    }
    let rejected =
        apply::apply_account(&mut conn, store, &Err(FetchError::Rejected), 3000, None).unwrap();
    assert!(rejected.needs_sign_in);
    assert!(rejected.message.contains("Sign in again"));
    assert_eq!(apply::sign_out(&mut conn, store).unwrap(), 2);
    assert!(crate::db::get_game(&conn, "steam:1").unwrap().is_some());
}

#[test]
fn ids_do_not_depend_on_the_order_of_the_list() {
    let mut games = vec![
        entry("Same Title", Value::Null, "PPSA00009_00", "PS5"),
        entry("Same Title", Value::Null, "CUSA00009_00", "PS4"),
        entry("Zeros", json!("000123"), "CUSA00010_00", "PS4"),
        entry("Zeros", json!(123), "PPSA00010_00", "PS5"),
    ];
    let forward = outcome(&games, &[], true);
    games.reverse();
    let backward = outcome(&[], &games, true);
    assert_eq!(ids(&forward), ["concept-123", "title-CUSA00009_00"]);
    assert_eq!(ids(&forward), ids(&backward));
}

#[test]
fn only_a_refusal_asks_for_a_new_sign_in() {
    let busy = br#"{"errors":[{"message":"login service temporarily unavailable"}]}"#;
    assert!(matches!(
        parse_list(busy, PURCHASED_FIELD),
        Err(FetchError::Invalid(_))
    ));
}

#[test]
fn the_sony_account_token_is_never_kept() {
    let keep = |name: &str| {
        crate::accounts::cookies::StoredCookie::from_webview(
            name,
            "abc",
            ".playstation.com",
            "/",
            true,
            true,
            None,
            COOKIE_DOMAINS,
        )
        .is_some()
    };
    assert!(keep("session"));
    assert!(!keep("npsso") && !keep("NPSSO"));
}

#[tokio::test]
async fn a_page_shorter_than_asked_for_skips_nothing() {
    let short = full_page(900000)[..50].to_vec();
    let rest = vec![entry("Last Game", json!("999999"), "PPSA99999_00", "PS5")];
    let (server, _) = store_server(vec![
        (
            target(&purchased_url(&shape(), 0, PAGE_SIZE)),
            ok(
                &page(&short, 0, false).replace("\"size\":50", "\"size\":100"),
                "",
            ),
        ),
        (
            target(&purchased_url(&shape(), 50, PAGE_SIZE)),
            ok(&page(&rest, 50, true), ""),
        ),
    ])
    .await;
    let http = StoreHttp::local(Default::default());
    let out = fetch(&http, &local_base(&server)).await.unwrap();
    assert_eq!(out.games.len(), 51);
}

#[test]
fn requests_stop_at_the_budget_and_resume_when_the_window_has_passed() {
    let start = Instant::now();
    let mut budget = Budget::default();
    for n in 0..BUDGET {
        assert!(budget.take(start + Duration::from_secs(n as u64)), "{n}");
    }
    assert!(!budget.take(start + Duration::from_secs(200)));
    assert!(!budget.take(start + BUDGET_WINDOW - Duration::from_millis(1)));
    assert!(budget.take(start + BUDGET_WINDOW));
    assert!(
        !budget.take(start + BUDGET_WINDOW),
        "only one slot was free"
    );
    assert!(budget.take(start + BUDGET_WINDOW * 3));
}

#[test]
fn a_playstation_game_merged_into_a_pc_game_is_not_added_again_and_stays_after_sign_out() {
    let db = crate::db::Db::memory().unwrap();
    let mut conn = db.lock();
    let steam = crate::importers::single_route_game(
        "steam:3".into(),
        "Synthetic Saga".into(),
        "Steam",
        None,
        crate::types::GameRoute {
            source_id: "steam".into(),
            store: "Steam".into(),
            app_id: Some("3".into()),
            launch_target: "steam://rungameid/3".into(),
            installed: Some(true),
            ..Default::default()
        },
    );
    crate::db::upsert_imported_games(&mut conn, &[steam]).unwrap();
    let list = || {
        Ok(outcome(
            &[
                json!({"name": "Synthetic Saga", "conceptId": 800001, "titleId": "CUSA00001_00", "platform": "PS4", "isActive": true, "membership": "NONE"}),
            ],
            &[],
            true,
        ))
    };
    let store = crate::accounts::AccountStore::Playstation;
    let sync = |conn: &mut rusqlite::Connection, now| {
        crate::accounts::apply::apply_account(conn, store, &list(), now, None).unwrap()
    };
    sync(&mut conn, 1_000);
    assert_eq!(crate::db::all_games(&conn).unwrap().len(), 2);
    let ids = [
        "steam:3".to_string(),
        "playstation:concept-800001".to_string(),
    ];
    let defaults = crate::links::preview(&conn, &ids, None).unwrap().defaults;
    crate::links::link(&mut conn, &ids, Some(&defaults)).unwrap();
    sync(&mut conn, 2_000);
    let games = crate::db::all_games(&conn).unwrap();
    assert_eq!(games.len(), 1, "the merged game is not added again");
    assert_eq!(games[0].routes.len(), 2);
    assert_eq!(games[0].routes[0].store, "Steam");
    crate::accounts::apply::undo_account(&mut conn, store).unwrap();
    let games = crate::db::all_games(&conn).unwrap();
    assert_eq!(games.len(), 1, "merging counts as customizing");
    assert_eq!(games[0].routes[0].store, "Steam");
    assert_eq!(games[0].routes[1].owned, None);
}
