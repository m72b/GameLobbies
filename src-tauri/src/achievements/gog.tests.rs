use super::super::{account_changed, build_view, resolve_source, Cache, ProblemKind, Provider};
use super::*;
use crate::accounts::http::tests::{ok, store_server};
use crate::types::GameRoute;
use std::sync::atomic::{AtomicUsize, Ordering};

const T0: i64 = 1_800_000_000_000;
const PATH: &str = "/gameplay/clients/1207658924/users/42/achievements";
const LIST: &str = r#"{"total_count":3,"limit":1000,"page_token":"x","achievements_mode":"all_visible","items":[
        {"achievement_id":"1","achievement_key":"FIRST","name":"First","description":"Do it.","image_url_unlocked":"https://images.gog.com/a.jpg","image_url_locked":"https://evil.example/b.jpg","visible":true,"date_unlocked":"2019-05-12T18:03:22+0000","rarity":50.5},
        {"achievement_id":"2","achievement_key":"SECRET","name":"Secret","description":"","visible":false,"date_unlocked":null,"rarity":1.2},
        {"achievement_id":"3","achievement_key":"FIRST","name":"Again","visible":true,"date_unlocked":null,"rarity":2}]}"#;

fn source() -> Source {
    Source {
        provider: Provider::Gog,
        external_id: "1207658924".into(),
        manual: false,
    }
}

fn client() -> Client {
    Client {
        http: StoreHttp::local(Default::default()).with_bearer("ACCESSaccess0123456789"),
        user_id: "42".into(),
    }
}

fn route(source: &str, id: &str) -> GameRoute {
    GameRoute {
        source_id: source.into(),
        store: "GOG".into(),
        app_id: Some(id.into()),
        launch_target: "x".into(),
        ..Default::default()
    }
}

fn reply(code: u16) -> String {
    format!("HTTP/1.1 {code} X\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}")
}

async fn run(db: &Db, state: &AchievementsState, base: &str, mode: Mode, now: i64) -> bool {
    let endpoints = Endpoints::local(base);
    let ctx = Ctx {
        db,
        state,
        endpoints: &endpoints,
        clock: &move || now,
    };
    refresh(&ctx, &source(), || async { Ok(Some(client())) }, mode)
        .await
        .unwrap()
}

fn cache(db: &Db) -> Cache {
    load_cache(&db.lock(), Provider::Gog, "1207658924").unwrap()
}

#[test]
fn unlock_times_are_read_in_every_usual_form() {
    let at = 1_557_684_202_000;
    for text in [
        "2019-05-12T18:03:22+0000",
        "2019-05-12T18:03:22Z",
        "2019-05-12T18:03:22",
        "2019-05-12T18:03:22.123+00:00",
        "2019-05-12T20:03:22+02:00",
        "2019-05-12T13:03:22-0500",
    ] {
        assert_eq!(parse_time(text), Some(at), "{text}");
    }
    for bad in [
        "",
        "yesterday",
        "2019-02-30T00:00:00Z",
        "2019-05-12T18:03:22+1",
        "2019-05-12T18:03:22 é",
        "2019-05-12T18:03:2é",
    ] {
        assert_eq!(parse_time(bad), None, "{bad}");
    }
}

#[test]
fn a_list_is_parsed_and_cleaned() {
    let a = parse_page(LIST.as_bytes(), T0).unwrap().answer;
    assert_eq!(a.definitions.len(), 2, "a repeated key counts once");
    assert_eq!(
        a.definitions[0].icon.as_deref(),
        Some("https://images.gog.com/a.jpg")
    );
    assert_eq!(a.definitions[0].icon_locked, None, "only GOG's image hosts");
    assert!(!a.definitions[0].hidden && a.definitions[1].hidden);
    assert_eq!(a.definitions[1].description, None);
    assert_eq!(
        a.unlocks,
        [Unlock {
            id: "FIRST".into(),
            at: Some(1_557_684_202_000)
        }]
    );
    assert_eq!(a.percents["FIRST"], 50.5);
    let odd = br#"{"items":[{"achievement_key":"A","date_unlocked":"soon"}]}"#;
    assert_eq!(
        parse_page(odd, T0).unwrap().answer.unlocks,
        [Unlock {
            id: "A".into(),
            at: None
        }]
    );
    for bad in [&b"<html>"[..], b"{}", br#"{"items":{}}"#] {
        assert!(parse_page(bad, T0).is_err());
    }
}

#[test]
fn the_product_id_comes_from_a_gog_route() {
    let game = |routes| Game {
        routes,
        ..Default::default()
    };
    assert_eq!(
        product_id(&game(vec![
            route("local", "7"),
            route("gog-galaxy", "1207658924")
        ])),
        Some("1207658924")
    );
    assert_eq!(
        product_id(&game(vec![route("gog-account", "5")])),
        Some("5")
    );
    for (source, id) in [("steam", "5"), ("gog-galaxy", "../5"), ("gog-galaxy", "")] {
        assert_eq!(product_id(&game(vec![route(source, id)])), None);
    }
}

#[test]
fn steam_comes_first_then_gog() {
    let db = Db::memory().unwrap();
    let conn = db.lock();
    let gog = Game {
        id: "gog:5".into(),
        routes: vec![route("gog-galaxy", "5")],
        ..Default::default()
    };
    let found = resolve_source(&conn, &gog).unwrap().unwrap();
    assert_eq!(
        (found.provider, found.external_id.as_str(), found.manual),
        (Provider::Gog, "5", false)
    );
    let both = Game {
        routes: vec![route("gog-galaxy", "5"), route("steam", "570")],
        ..gog
    };
    let found = resolve_source(&conn, &both).unwrap().unwrap();
    assert_eq!(found.provider, Provider::Steam);
}

#[tokio::test]
async fn one_request_brings_everything_and_is_cached() {
    let db = Db::memory().unwrap();
    let state = AchievementsState::default();
    let (base, seen) = store_server(vec![(PATH, ok(LIST, ""))]).await;
    assert!(run(&db, &state, &base, Mode::Auto, T0).await);
    assert!(!run(&db, &state, &base, Mode::Auto, T0 + 60_000).await);
    let c = cache(&db);
    assert_eq!(c.definitions.unwrap().len(), 2);
    assert_eq!(c.progress.unwrap().len(), 1);
    assert_eq!(c.origin, Some(Origin::Account));
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert!(seen[0].contains("authorization: bearer"));
    assert!(seen.iter().all(|h| h.starts_with("get ")), "read only");
}

#[tokio::test]
async fn further_pages_are_followed_once() {
    let first = r#"{"total_count":2,"page_token":"p2","items":[{"achievement_key":"A"}]}"#;
    let second = r#"{"total_count":2,"page_token":"p3","items":[{"achievement_key":"A"},{"achievement_key":"B","date_unlocked":"2019-05-12T18:03:22+0000"}]}"#;
    let (base, seen) = store_server(vec![
        (PATH, ok(first, "")),
        (
            "/gameplay/clients/1207658924/users/42/achievements?page_token=p2",
            ok(second, ""),
        ),
    ])
    .await;
    let a = fetch(&client(), &Endpoints::local(&base), "1207658924", T0)
        .await
        .unwrap();
    let ids: Vec<&str> = a.definitions.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(ids, ["A", "B"]);
    assert_eq!(a.unlocks.len(), 1);
    assert_eq!(seen.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn a_refused_game_is_not_mistaken_for_a_bad_sign_in() {
    let key = AppKey::of(&source());
    for (login, expected) in [
        (
            r#"{"isLoggedIn":true,"username":"gamer"}"#,
            ProblemKind::Unavailable,
        ),
        (r#"{"isLoggedIn":false}"#, ProblemKind::Rejected),
    ] {
        let db = Db::memory().unwrap();
        let state = AchievementsState::default();
        let (base, _) = store_server(vec![
            (PATH, reply(403)),
            ("/embed/userData.json", ok(login, "")),
        ])
        .await;
        assert!(run(&db, &state, &base, Mode::Auto, T0).await);
        assert_eq!(state.problem_for(&key, T0), Some(expected));
        assert_eq!(cache(&db), Cache::default());
    }
}

#[tokio::test]
async fn a_game_gog_does_not_know_has_no_achievements() {
    let db = Db::memory().unwrap();
    let state = AchievementsState::default();
    let (base, _) = store_server(vec![(PATH, reply(404))]).await;
    assert!(run(&db, &state, &base, Mode::Auto, T0).await);
    assert_eq!(cache(&db).definitions, Some(Vec::new()));
    store_definitions(
        &db.lock(),
        Provider::Gog,
        "1207658924",
        &parse_page(LIST.as_bytes(), T0).unwrap().answer.definitions,
        T0,
    )
    .unwrap();
    assert!(run(&db, &state, &base, Mode::Session, T0 + 1).await);
    assert_eq!(cache(&db).definitions.unwrap().len(), 2);
}

#[tokio::test]
async fn an_account_change_during_a_fetch_drops_its_answer() {
    let db = Db::memory().unwrap();
    let state = AchievementsState::default();
    let (base, _) = store_server(vec![(PATH, ok(LIST, ""))]).await;
    let endpoints = Endpoints::local(&base);
    let ctx = Ctx {
        db: &db,
        state: &state,
        endpoints: &endpoints,
        clock: &|| T0,
    };
    let connect = || async {
        account_changed(&state, &db.lock(), Provider::Gog).unwrap();
        Ok(Some(client()))
    };
    assert!(refresh(&ctx, &source(), connect, Mode::Auto).await.unwrap());
    assert_eq!(cache(&db), Cache::default());
}

#[tokio::test]
async fn without_a_sign_in_nothing_is_requested_and_the_view_says_why() {
    let db = Db::memory().unwrap();
    let state = AchievementsState::default();
    let endpoints = Endpoints::local("http://127.0.0.1:9");
    let ctx = Ctx {
        db: &db,
        state: &state,
        endpoints: &endpoints,
        clock: &|| T0,
    };
    let calls = AtomicUsize::new(0);
    let connect = || async {
        calls.fetch_add(1, Ordering::SeqCst);
        Ok(None)
    };
    assert!(!refresh(&ctx, &source(), connect, Mode::Auto).await.unwrap());
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let conn = db.lock();
    let game = Game {
        id: "gog:1207658924".into(),
        title: "The Witcher".into(),
        store: "GOG".into(),
        routes: vec![route("gog-galaxy", "1207658924")],
        ..Default::default()
    };
    crate::db::save_game(&conn, &crate::types::GamePatch::from(&game)).unwrap();
    let view = build_view(&conn, &state, &game.id, false, false, T0).unwrap();
    let problem = view.problem.unwrap();
    assert_eq!(problem.kind, ProblemKind::MissingSignIn);
    assert!(problem.message.contains("GOG") && !problem.message.contains("Steam"));
}

fn put(conn: &rusqlite::Connection, id: &str, routes: Vec<GameRoute>) -> Game {
    let game = Game {
        id: id.into(),
        title: "The Witcher".into(),
        store: "GOG".into(),
        routes,
        ..Default::default()
    };
    crate::db::save_game(conn, &crate::types::GamePatch::from(&game)).unwrap();
    game
}

#[tokio::test]
async fn new_gog_unlocks_are_announced_but_not_the_first_load_or_after_an_account_change() {
    let db = Db::memory().unwrap();
    let state = AchievementsState::default();
    let ext = "1207658924";
    let (first, _) = store_server(vec![(PATH, ok(LIST, ""))]).await;
    assert!(run(&db, &state, &first, Mode::Auto, T0).await);
    assert!(
        state.take_pending(ext).is_empty(),
        "the first load is silent"
    );
    let more = LIST.replace(
        r#""date_unlocked":null,"rarity":1.2"#,
        r#""date_unlocked":"2027-01-15T07:00:00+0000","rarity":1.2"#,
    );
    assert_ne!(more, LIST);
    let (second, _) = store_server(vec![(PATH, ok(&more, ""))]).await;
    assert!(run(&db, &state, &second, Mode::Manual, T0 + 60_000).await);
    let pending = state.take_pending(ext);
    assert_eq!(pending.len(), 1);
    let ids: Vec<&str> = pending[0]
        .candidates
        .iter()
        .map(|c| c.id.as_str())
        .collect();
    assert_eq!(ids, ["SECRET"]);
    assert_eq!(
        pending[0].account,
        retro_db::account_tag(Provider::Gog, "42")
    );
    let game = put(&db.lock(), "gog:1207658924", vec![route("gog-galaxy", ext)]);
    state.lock_pending_for_test(pending);
    let notices =
        super::super::flush_notices(&db.lock(), &state, Provider::Gog, &game, ext, T0 + 60_000)
            .unwrap();
    assert_eq!(notices.len(), 1);
    assert_eq!(
        (notices[0].provider, notices[0].game_id.as_deref()),
        (Provider::Gog, Some("gog:1207658924"))
    );
    state.lock_pending_for_test(Vec::new());
    account_changed(&state, &db.lock(), Provider::Gog).unwrap();
    let (third, _) = store_server(vec![(PATH, ok(&more, ""))]).await;
    assert!(run(&db, &state, &third, Mode::Manual, T0 + 120_000).await);
    assert!(
        state.take_pending(ext).is_empty(),
        "nothing after an account change"
    );
}

#[test]
fn a_game_with_steam_and_gog_offers_both_and_each_view_shows_its_own() {
    use super::super::{build_store_view, providers_for, set_source, source_for};
    let db = Db::memory().unwrap();
    let state = AchievementsState::default();
    let conn = db.lock();
    let gog = put(&conn, "gog:5", vec![route("gog-galaxy", "5")]);
    assert_eq!(providers_for(&conn, &gog).unwrap(), [Provider::Gog]);
    assert!(source_for(&conn, &gog, Provider::Steam).unwrap().is_none());
    set_source(&conn, "gog:5", "570").unwrap();
    assert_eq!(
        providers_for(&conn, &gog).unwrap(),
        [Provider::Steam, Provider::Gog]
    );
    let both = put(
        &conn,
        "both",
        vec![route("gog-galaxy", "5"), route("steam", "570")],
    );
    assert_eq!(
        providers_for(&conn, &both).unwrap(),
        [Provider::Steam, Provider::Gog]
    );
    let view = build_store_view(&conn, &state, &both, Provider::Gog, true, true, T0).unwrap();
    assert_eq!(view.provider, Provider::Gog);
    let source = view.source.unwrap();
    assert_eq!(
        (source.provider, source.external_id.as_str()),
        (Provider::Gog, "5")
    );
    assert_eq!(view.providers, [Provider::Steam, Provider::Gog]);
    let view = build_store_view(&conn, &state, &both, Provider::Steam, true, true, T0).unwrap();
    assert_eq!(view.source.unwrap().external_id, "570");
}

#[test]
fn the_overview_lists_gog_games_with_their_progress_and_last_unlock() {
    use super::super::{dashboard, RetroFlags};
    let db = Db::memory().unwrap();
    let state = AchievementsState::default();
    let conn = db.lock();
    let empty = dashboard::build(&conn, &state, (true, true), RetroFlags::default(), T0).unwrap();
    assert!(
        empty.providers.iter().all(|p| p.provider != Provider::Gog),
        "no GOG note without GOG"
    );
    put(&conn, "gog:5", vec![route("gog-galaxy", "5")]);
    let answer = parse_page(LIST.as_bytes(), T0).unwrap().answer;
    store_definitions(&conn, Provider::Gog, "5", &answer.definitions, T0).unwrap();
    store_progress(
        &conn,
        &state,
        0,
        Provider::Gog,
        "5",
        (Origin::Account, &answer.unlocks),
        T0,
    )
    .unwrap();
    let board = dashboard::build(&conn, &state, (true, true), RetroFlags::default(), T0).unwrap();
    let game = board
        .games
        .iter()
        .find(|g| g.provider == Provider::Gog)
        .expect("the GOG game is listed");
    assert_eq!(
        (game.external_id.as_str(), game.game_id.as_deref()),
        ("5", Some("gog:5"))
    );
    assert_eq!((game.unlocked, game.total, game.percent), (1, 2, 50));
    assert_eq!(game.last_unlock_at, Some(1_557_684_202_000));
    assert_eq!(game.state, dashboard::GameState::InProgress);
    let gog = board
        .providers
        .iter()
        .find(|p| p.provider == Provider::Gog)
        .unwrap();
    assert_eq!(gog.updated_at, Some(T0));
    assert!(!gog.ready, "no GOG sign-in in this library");
    assert_eq!(
        gog.problem.as_ref().map(|p| p.kind),
        Some(ProblemKind::MissingSignIn)
    );
    assert_eq!(board.providers[1].provider, Provider::RetroAchievements);
}

#[test]
fn an_account_change_only_forgets_that_stores_progress() {
    let db = Db::memory().unwrap();
    let state = AchievementsState::default();
    let conn = db.lock();
    let unlock = [Unlock {
        id: "A".into(),
        at: None,
    }];
    for provider in [Provider::Steam, Provider::Gog] {
        store_progress(
            &conn,
            &state,
            0,
            provider,
            "5",
            (Origin::Account, &unlock),
            T0,
        )
        .unwrap();
    }
    account_changed(&state, &conn, Provider::Gog).unwrap();
    let progress = |p| load_cache(&conn, p, "5").unwrap().progress;
    assert_eq!(progress(Provider::Gog), None);
    assert_eq!(progress(Provider::Steam), Some(unlock.to_vec()));
}
