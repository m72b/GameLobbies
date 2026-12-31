use super::*;
use crate::accounts::http::tests::{ok, store_server};
use crate::types::{GamePatch, GameRoute};
use std::sync::atomic::AtomicI64;

type Seen = Arc<Mutex<Vec<String>>>;

const KEY: &str = "0123456789abcdef0123456789abcdef";
const STEAM_ID: &str = "76561197960287930";
const T0: i64 = 1_800_000_000_000;
const MIN: i64 = 60_000;
const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;

// ---------------------------------------------------------------------------
// Fixtures

fn game(id: &str, app: Option<&str>, installed: bool, owned: bool) -> Game {
    Game {
        id: id.into(),
        title: format!("Game {id}"),
        store: "Steam".into(),
        routes: vec![GameRoute {
            source_id: if app.is_some() { "steam" } else { "local" }.into(),
            store: if app.is_some() { "Steam" } else { "Local" }.into(),
            launch_target: match app {
                Some(a) => format!("steam://run/{a}"),
                None => r"C:\Games\x.exe".into(),
            },
            app_id: app.map(str::to_string),
            installed: Some(installed),
            owned: owned.then_some(true),
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn put(conn: &Connection, g: &Game) {
    db::save_game(conn, &GamePatch::from(g)).unwrap();
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn schema_path(app: &str) -> &'static str {
    leak(format!(
        "/ISteamUserStats/GetSchemaForGame/v2/?key={KEY}&appid={app}&l=english&format=json"
    ))
}
fn player_path(app: &str) -> &'static str {
    leak(format!(
        "/ISteamUserStats/GetPlayerAchievements/v1/?key={KEY}&steamid={STEAM_ID}&appid={app}&l=english&format=json"
    ))
}
fn percents_path(app: &str) -> &'static str {
    leak(format!(
        "/ISteamUserStats/GetGlobalAchievementPercentagesForApp/v2/?gameid={app}&format=json"
    ))
}

fn schema_body(n: usize) -> String {
    let list: Vec<String> = (1..=n)
        .map(|i| {
            format!(
                r#"{{"name":"A{i}","displayName":"Achievement {i}","hidden":{},"description":"Do {i}."}}"#,
                u8::from(i == 2)
            )
        })
        .collect();
    format!(
        r#"{{"game":{{"availableGameStats":{{"achievements":[{}]}}}}}}"#,
        list.join(",")
    )
}

fn player_body(unlocked: &[(&str, i64)]) -> String {
    let list: Vec<String> = unlocked
        .iter()
        .map(|(id, at)| format!(r#"{{"apiname":"{id}","achieved":1,"unlocktime":{at}}}"#))
        .collect();
    format!(
        r#"{{"playerstats":{{"success":true,"achievements":[{}]}}}}"#,
        list.join(",")
    )
}

const PERCENTS: &str = r#"{"achievementpercentages":{"achievements":[{"name":"A1","percent":"50.5"},{"name":"A2","percent":"1.2"},{"name":"A3","percent":9}]}}"#;

fn reply(code: u16, body: &str) -> String {
    format!(
        "HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

async fn server(app: &str, schema: String, player: String, percents: String) -> (String, Seen) {
    store_server(vec![
        (schema_path(app), schema),
        (player_path(app), player),
        (percents_path(app), percents),
    ])
    .await
}

async fn good(app: &str) -> (String, Seen) {
    server(
        app,
        ok(&schema_body(3), ""),
        ok(
            &player_body(&[("A1", 1_700_000_000), ("ZZZ", 1_700_000_000)]),
            "",
        ),
        ok(PERCENTS, ""),
    )
    .await
}

fn count(seen: &Seen, needle: &str) -> usize {
    seen.lock()
        .unwrap()
        .iter()
        .filter(|h| h.lines().next().unwrap_or_default().contains(needle))
        .count()
}

const SCHEMA: &str = "getschemaforgame";
const PLAYER: &str = "getplayerachievements";
const GLOBAL: &str = "globalachievementpercentages";

struct Fx {
    db: Db,
    state: AchievementsState,
    clock: AtomicI64,
}

impl Fx {
    fn new() -> Self {
        let db = Db::memory().unwrap();
        {
            let conn = db.lock();
            put(&conn, &game("steam:570", Some("570"), true, false));
            put(&conn, &game("steam:730", Some("730"), true, false));
            put(&conn, &game("local:x", None, true, false));
        }
        Fx {
            db,
            state: AchievementsState::default(),
            clock: AtomicI64::new(T0),
        }
    }

    fn now(&self) -> i64 {
        self.clock.load(Ordering::SeqCst)
    }

    fn advance(&self, ms: i64) {
        self.clock.fetch_add(ms, Ordering::SeqCst);
    }

    fn source(app: &str) -> Source {
        Source {
            provider: Provider::Steam,
            external_id: app.into(),
            manual: false,
        }
    }

    fn creds() -> Credentials {
        Credentials {
            key: Some(KEY.into()),
            steam_id: Some(STEAM_ID.into()),
        }
    }

    async fn run(&self, base: &str, app: &str, mode: Mode) -> bool {
        self.run_with(base, app, &Self::creds, mode).await
    }

    async fn run_with(
        &self,
        base: &str,
        app: &str,
        read: &(dyn Fn() -> Credentials + Send + Sync),
        mode: Mode,
    ) -> bool {
        let remote = Remote::Steam(steam::Api::new(steam::Endpoint::local(base)).unwrap());
        let clock = || self.clock.load(Ordering::SeqCst);
        let ctx = Ctx {
            db: &self.db,
            state: &self.state,
            remote: &remote,
            clock: &clock,
        };
        refresh(&ctx, &Self::source(app), read, mode).await.unwrap()
    }

    fn cache(&self, app: &str) -> Cache {
        load_cache(&self.db.lock(), Provider::Steam, app).unwrap()
    }

    fn view(&self, game_id: &str) -> AchievementsView {
        build_view(
            &self.db.lock(),
            &self.state,
            game_id,
            true,
            true,
            self.now(),
        )
        .unwrap()
    }
}

fn problem(v: &AchievementsView) -> Option<ProblemKind> {
    v.problem.as_ref().map(|p| p.kind)
}

fn assert_no_credentials(text: &str) {
    assert!(!text.contains(KEY), "key leaked: {text}");
    assert!(!text.contains(STEAM_ID), "SteamID leaked: {text}");
    assert!(!text.contains("key="), "query leaked: {text}");
}

// ---------------------------------------------------------------------------
// Math and views

#[test]
fn completion_is_rounded_down_and_full_only_when_everything_is_unlocked() {
    assert_eq!(completion(0, 0), 0);
    assert_eq!(completion(0, 10), 0);
    assert_eq!(completion(1, 3), 33);
    assert_eq!(completion(2, 3), 66);
    assert_eq!(completion(199, 200), 99);
    assert_eq!(completion(200, 200), 100);
    assert_eq!(completion(1, 1), 100);
    assert_eq!(completion(5, 3), 100, "never above the total");
}

#[tokio::test]
async fn a_refresh_stores_everything_and_the_view_shows_it() {
    let fx = Fx::new();
    let (base, seen) = good("570").await;
    // Nothing cached yet.
    let v = fx.view("steam:570");
    assert_eq!(
        (v.checked, v.total, v.progress, v.updated_at),
        (false, 0, ProgressState::Unknown, None)
    );
    assert!(fx.run(&base, "570", Mode::Auto).await);
    let v = fx.view("steam:570");
    assert!(v.checked);
    assert_eq!((v.total, v.unlocked, v.percent), (3, 1, 33));
    assert_eq!(v.progress, ProgressState::Recorded);
    assert_eq!(v.updated_at, Some(T0));
    assert_eq!(problem(&v), None);
    let a = &v.achievements;
    assert_eq!(a[0].id, "A1");
    assert!(a[0].unlocked);
    assert_eq!(a[0].unlocked_at, Some(1_700_000_000_000));
    assert_eq!(a[0].global_percent, Some(50.5));
    assert!(a[1].hidden && !a[1].unlocked);
    assert_eq!(a[2].global_percent, Some(9.0));
    assert_eq!(a[2].description.as_deref(), Some("Do 3."));
    assert_eq!(
        (
            count(&seen, SCHEMA),
            count(&seen, PLAYER),
            count(&seen, GLOBAL)
        ),
        (1, 1, 1)
    );
    // Fresh: nothing is asked again.
    assert!(!fx.run(&base, "570", Mode::Auto).await);
    assert_eq!(seen.lock().unwrap().len(), 3);
    // Progress goes stale first.
    fx.advance(16 * MIN);
    assert!(fx.run(&base, "570", Mode::Auto).await);
    assert_eq!(
        (
            count(&seen, SCHEMA),
            count(&seen, PLAYER),
            count(&seen, GLOBAL)
        ),
        (1, 2, 1)
    );
    // A day later percentages are stale too; a week later the definitions.
    fx.advance(DAY);
    assert!(fx.run(&base, "570", Mode::Auto).await);
    assert_eq!(
        (
            count(&seen, SCHEMA),
            count(&seen, PLAYER),
            count(&seen, GLOBAL)
        ),
        (1, 3, 2)
    );
    fx.advance(7 * DAY);
    assert!(fx.run(&base, "570", Mode::Auto).await);
    assert_eq!(count(&seen, SCHEMA), 2);
}

#[tokio::test]
async fn nothing_unlocked_is_told_apart_from_never_fetched() {
    let fx = Fx::new();
    let (base, _) = server(
        "570",
        ok(&schema_body(2), ""),
        ok(r#"{"playerstats":{"success":true}}"#, ""),
        ok(PERCENTS, ""),
    )
    .await;
    assert!(fx.run(&base, "570", Mode::Auto).await);
    let v = fx.view("steam:570");
    assert_eq!(v.progress, ProgressState::None);
    assert_eq!((v.total, v.unlocked, v.percent), (2, 0, 0));
}

#[test]
fn unknown_player_ids_are_ignored_and_everything_unlocked_is_100() {
    let fx = Fx::new();
    {
        let conn = fx.db.lock();
        let defs: Vec<Definition> = ["A", "B"]
            .iter()
            .map(|id| Definition {
                id: id.to_string(),
                name: id.to_string(),
                description: None,
                hidden: false,
                icon: None,
                icon_locked: None,
            })
            .collect();
        store_definitions(&conn, Provider::Steam, "570", &defs, T0).unwrap();
        let unlock = |id: &str| Unlock {
            id: id.into(),
            at: None,
        };
        store_progress(
            &conn,
            &fx.state,
            fx.state.generation(),
            Provider::Steam,
            "570",
            (Origin::Account, &[unlock("A"), unlock("X"), unlock("Y")]),
            T0,
        )
        .unwrap();
    }
    let v = fx.view("steam:570");
    assert_eq!((v.total, v.unlocked, v.percent), (2, 1, 50));
    {
        let conn = fx.db.lock();
        store_progress(
            &conn,
            &fx.state,
            fx.state.generation(),
            Provider::Steam,
            "570",
            (
                Origin::Account,
                &[
                    Unlock {
                        id: "A".into(),
                        at: None,
                    },
                    Unlock {
                        id: "B".into(),
                        at: Some(5),
                    },
                ],
            ),
            T0,
        )
        .unwrap();
    }
    let v = fx.view("steam:570");
    assert_eq!((v.unlocked, v.percent), (2, 100));
    assert_eq!(v.achievements[0].unlocked_at, None);
}

#[test]
fn the_view_json_has_the_documented_shape() {
    let fx = Fx::new();
    let json = serde_json::to_value(fx.view("steam:570")).unwrap();
    assert_eq!(json["gameId"], "steam:570");
    assert_eq!(json["source"]["provider"], "steam");
    assert_eq!(json["source"]["externalId"], "570");
    assert_eq!(json["source"]["manual"], false);
    assert_eq!(json["progress"], "unknown");
    assert!(json["updatedAt"].is_null() && json["problem"].is_null());
    for k in [
        "keySet",
        "steamIdSet",
        "checked",
        "total",
        "unlocked",
        "percent",
    ] {
        assert!(json.get(k).is_some(), "{k}");
    }
    assert_eq!(json["achievements"], serde_json::json!([]));
    // No app: no source.
    let json = serde_json::to_value(fx.view("local:x")).unwrap();
    assert!(json["source"].is_null());
    // Missing credentials are computed from what is stored.
    let conn = fx.db.lock();
    let v = build_view(&conn, &fx.state, "steam:570", false, false, T0).unwrap();
    assert_eq!(
        serde_json::to_value(&v).unwrap()["problem"]["kind"],
        "missingKey"
    );
    let v = build_view(&conn, &fx.state, "steam:570", true, false, T0).unwrap();
    assert_eq!(problem(&v), Some(ProblemKind::MissingSteamId));
    let v = build_view(&conn, &fx.state, "local:x", false, false, T0).unwrap();
    assert_eq!(problem(&v), None, "no app, nothing to complain about");
    assert!(build_view(&conn, &fx.state, "nope", true, true, T0).is_err());
}

#[test]
fn messages_are_plain_and_never_use_dashes() {
    for kind in [
        ProblemKind::MissingKey,
        ProblemKind::MissingSteamId,
        ProblemKind::Rejected,
        ProblemKind::Private,
        ProblemKind::RateLimited,
        ProblemKind::Network,
        ProblemKind::Unavailable,
    ] {
        let m = problem_message(kind);
        assert!(!m.is_empty());
        assert!(!m.contains(['-', '\u{2013}', '\u{2014}']), "{m}");
        assert_no_credentials(m);
    }
    let private = problem_message(ProblemKind::Private);
    assert!(private.contains("Privacy Settings") && private.contains("Game details"));
    assert!(private.contains("Public"));
    let debug = format!("{:?}", Fx::creds());
    assert_no_credentials(&debug);
}

// ---------------------------------------------------------------------------
// Cache

#[test]
fn migration_adds_the_tables_to_an_existing_library_without_touching_games() {
    let fx = Fx::new();
    let conn = fx.db.lock();
    conn.execute_batch("DROP TABLE achievement_cache; DROP TABLE game_achievement_source;")
        .unwrap();
    let before = db::all_games(&conn).unwrap();
    migrate(&conn).unwrap();
    migrate(&conn).unwrap();
    assert_eq!(db::all_games(&conn).unwrap(), before);
    for table in ["achievement_cache", "game_achievement_source"] {
        let n: i64 = conn
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0);
    }
}

#[test]
fn the_cache_round_trips_and_unreadable_json_reads_as_absent() {
    let fx = Fx::new();
    let conn = fx.db.lock();
    assert_eq!(
        load_cache(&conn, Provider::Steam, "570").unwrap(),
        Cache::default()
    );
    let defs = vec![Definition {
        id: "A".into(),
        name: "A".into(),
        description: Some("d".into()),
        hidden: true,
        icon: Some("https://cdn.akamai.steamstatic.com/a.jpg".into()),
        icon_locked: None,
    }];
    store_definitions(&conn, Provider::Steam, "570", &defs, 10).unwrap();
    let percents: Percents = [("A".to_string(), 12.5)].into();
    store_percents(&conn, Provider::Steam, "570", &percents, 20).unwrap();
    store_progress(
        &conn,
        &fx.state,
        0,
        Provider::Steam,
        "570",
        (
            Origin::ThisPc,
            &[Unlock {
                id: "A".into(),
                at: Some(5),
            }],
        ),
        30,
    )
    .unwrap();
    let c = load_cache(&conn, Provider::Steam, "570").unwrap();
    assert_eq!(c.definitions, Some(defs));
    assert_eq!(c.percents, Some(percents));
    assert_eq!(c.progress.as_ref().unwrap()[0].at, Some(5));
    assert_eq!(
        (c.definitions_at, c.percents_at, c.progress_at),
        (10, 20, 30)
    );
    // One app, one row; other apps are separate.
    assert_eq!(
        load_cache(&conn, Provider::Steam, "730").unwrap(),
        Cache::default()
    );
    conn.execute(
        "UPDATE achievement_cache SET definitions='{oops',percents='[1,2',progress='nope'",
        [],
    )
    .unwrap();
    assert_eq!(
        load_cache(&conn, Provider::Steam, "570").unwrap(),
        Cache::default()
    );
}

#[test]
fn freshness_treats_a_clock_that_went_backwards_as_stale() {
    assert!(fresh(100, 50, 120));
    assert!(!fresh(100, 50, 150));
    assert!(!fresh(0, 50, 10));
    assert!(!fresh(200, 50, 150), "from the future");
}

fn cache_with(defs: Option<(usize, i64)>, percents: Option<i64>, progress: Option<i64>) -> Cache {
    let def = |_| Definition {
        id: "A".into(),
        name: "A".into(),
        description: None,
        hidden: false,
        icon: None,
        icon_locked: None,
    };
    Cache {
        definitions: defs.map(|(n, _)| (0..n).map(def).collect()),
        definitions_at: defs.map_or(0, |(_, at)| at),
        percents: percents.map(|_| Percents::new()),
        percents_at: percents.unwrap_or(0),
        progress: progress.map(|_| Vec::new()),
        progress_at: progress.unwrap_or(0),
        origin: progress.map(|_| Origin::Account),
    }
}

#[test]
fn plans_follow_the_freshness_rules() {
    let key = AppKey {
        provider: Provider::Steam,
        id: "570".into(),
    };
    let plan = |mode: Mode, cache: &Cache, steam_id: bool| {
        AchievementsState::default().plan(mode, &key, cache, steam_id, T0)
    };
    let p = |d, c, g| Plan {
        definitions: d,
        percents: c,
        progress: g,
    };
    let fresh_cache = cache_with(Some((2, T0 - DAY)), Some(T0 - HOUR), Some(T0 - MIN));
    let empty = Cache::default();
    assert_eq!(plan(Mode::Auto, &empty, true), p(true, true, true));
    assert_eq!(plan(Mode::Auto, &empty, false), p(true, true, false));
    assert_eq!(plan(Mode::Auto, &fresh_cache, true), Plan::default());
    // Each part goes stale on its own.
    let stale = |d: i64, c: i64, g: i64| cache_with(Some((2, T0 - d)), Some(T0 - c), Some(T0 - g));
    assert_eq!(
        plan(Mode::Auto, &stale(DAY, HOUR, 16 * MIN), true),
        p(false, false, true)
    );
    assert_eq!(
        plan(Mode::Auto, &stale(DAY, 25 * HOUR, MIN), true),
        p(false, true, false)
    );
    assert_eq!(
        plan(Mode::Auto, &stale(8 * DAY, HOUR, MIN), true),
        p(true, false, false)
    );
    // A play session always refreshes progress, the rest only when stale.
    assert_eq!(
        plan(Mode::Session, &fresh_cache, true),
        p(false, false, true)
    );
    assert_eq!(plan(Mode::Session, &fresh_cache, false), Plan::default());
    // The button: progress and percentages always, definitions when over an hour old.
    assert_eq!(plan(Mode::Manual, &fresh_cache, true), p(true, true, true));
    let recent = cache_with(Some((2, T0 - 30 * MIN)), Some(T0 - MIN), Some(T0 - MIN));
    assert_eq!(plan(Mode::Manual, &recent, true), p(false, true, true));
    // A game known to have no achievements has nothing else to ask for.
    let none = cache_with(Some((0, T0 - DAY)), None, None);
    assert_eq!(plan(Mode::Auto, &none, true), Plan::default());
    assert_eq!(plan(Mode::Session, &none, true), Plan::default());
    // Clock went backwards: everything is stale.
    let future = cache_with(Some((2, T0 + 5_000)), Some(T0 + 5_000), Some(T0 + 5_000));
    assert_eq!(plan(Mode::Auto, &future, true), p(true, true, true));
}

// ---------------------------------------------------------------------------
// Refreshing

#[tokio::test]
async fn a_failed_request_keeps_the_cache_and_is_not_retried_for_ten_minutes() {
    let fx = Fx::new();
    let (base, _) = good("570").await;
    fx.run(&base, "570", Mode::Auto).await;
    let before = fx.cache("570");
    fx.advance(16 * MIN);
    let (bad, seen) = server(
        "570",
        ok(&schema_body(3), ""),
        reply(500, "boom"),
        ok(PERCENTS, ""),
    )
    .await;
    assert!(fx.run(&bad, "570", Mode::Auto).await);
    let v = fx.view("steam:570");
    assert_eq!(problem(&v), Some(ProblemKind::Unavailable));
    assert_eq!((v.total, v.unlocked), (3, 1), "still shows what it had");
    assert_eq!(fx.cache("570").progress, before.progress);
    assert_eq!(fx.cache("570").progress_at, before.progress_at);
    assert_no_credentials(&serde_json::to_string(&v).unwrap());
    let asked = seen.lock().unwrap().len();
    // Held back for ten minutes, then tried again.
    fx.advance(9 * MIN);
    assert!(!fx.run(&bad, "570", Mode::Auto).await);
    assert_eq!(seen.lock().unwrap().len(), asked);
    fx.advance(2 * MIN);
    let (base, _) = good("570").await;
    assert!(fx.run(&base, "570", Mode::Auto).await);
    assert_eq!(problem(&fx.view("steam:570")), None, "a success clears it");
    assert_eq!(fx.cache("570").progress_at, fx.now());
}

#[tokio::test]
async fn an_unreachable_steam_is_a_network_problem_that_keeps_the_data() {
    let fx = Fx::new();
    let (base, _) = good("570").await;
    fx.run(&base, "570", Mode::Auto).await;
    fx.advance(16 * MIN);
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let dead = format!("http://127.0.0.1:{port}");
    assert!(fx.run(&dead, "570", Mode::Auto).await);
    let v = fx.view("steam:570");
    assert_eq!(problem(&v), Some(ProblemKind::Network));
    assert_eq!(v.unlocked, 1);
}

#[tokio::test]
async fn an_empty_schema_does_not_replace_cached_definitions() {
    let fx = Fx::new();
    let (base, _) = good("570").await;
    fx.run(&base, "570", Mode::Auto).await;
    fx.advance(8 * DAY);
    for empty in [ok(r#"{"game":{}}"#, ""), reply(403, "{}")] {
        let (degraded, seen) =
            server("570", empty, ok(&player_body(&[]), ""), ok(PERCENTS, "")).await;
        assert!(fx.run(&degraded, "570", Mode::Manual).await);
        assert_eq!(fx.cache("570").definitions.unwrap().len(), 3);
        assert_eq!(
            problem(&fx.view("steam:570")),
            Some(ProblemKind::Unavailable)
        );
        assert_eq!(seen.lock().unwrap().len(), 1, "nothing else is asked");
        fx.advance(HOUR);
    }
    // A smaller list is fine.
    let (smaller, _) = server(
        "570",
        ok(&schema_body(2), ""),
        ok(&player_body(&[]), ""),
        ok(PERCENTS, ""),
    )
    .await;
    fx.advance(DAY);
    assert!(fx.run(&smaller, "570", Mode::Auto).await);
    assert_eq!(fx.cache("570").definitions.unwrap().len(), 2);
}

#[tokio::test]
async fn a_game_without_achievements_is_remembered_and_asks_nothing_else() {
    let fx = Fx::new();
    let (base, seen) = server("570", ok(r#"{"game":{}}"#, ""), ok("{}", ""), ok("{}", "")).await;
    assert!(fx.run(&base, "570", Mode::Auto).await);
    assert_eq!(seen.lock().unwrap().len(), 1);
    let v = fx.view("steam:570");
    assert!(v.checked);
    assert_eq!((v.total, v.percent), (0, 0));
    assert_eq!(problem(&v), None);
    assert_eq!(v.progress, ProgressState::Unknown);
    assert!(!fx.run(&base, "570", Mode::Auto).await);
    // Steam's own answer for such games: 403 with an empty object.
    let (base, _) = server("730", reply(403, "{}"), reply(403, "{}"), reply(403, "{}")).await;
    assert!(fx.run(&base, "730", Mode::Auto).await);
    assert_eq!(fx.cache("730").definitions, Some(Vec::new()));
}

#[tokio::test]
async fn rate_limits_pause_every_game_and_manual_refreshes_less_so() {
    let fx = Fx::new();
    let (limited, _) = server("570", reply(429, ""), reply(429, ""), reply(429, "")).await;
    assert!(fx.run(&limited, "570", Mode::Auto).await);
    assert_eq!(
        problem(&fx.view("steam:570")),
        Some(ProblemKind::RateLimited)
    );
    assert_eq!(
        problem(&fx.view("steam:730")),
        Some(ProblemKind::RateLimited)
    );
    let (base, seen) = good("730").await;
    // Automatic: another game waits ten minutes; manual: a minute.
    fx.advance(MIN - 1);
    assert!(!fx.run(&base, "730", Mode::Manual).await);
    fx.advance(2);
    assert!(!fx.run(&base, "730", Mode::Auto).await);
    assert!(!fx.run(&base, "730", Mode::Session).await);
    assert!(seen.lock().unwrap().is_empty());
    assert!(fx.run(&base, "730", Mode::Manual).await);
    assert!(!seen.lock().unwrap().is_empty());
    // The page of the game that loaded no longer shows the limit; the others still do.
    assert_eq!(problem(&fx.view("steam:730")), None);
    assert_eq!(
        problem(&fx.view("steam:570")),
        Some(ProblemKind::RateLimited)
    );
    fx.advance(10 * MIN);
    assert_eq!(problem(&fx.view("steam:570")), None);
}

#[tokio::test]
async fn a_rejected_key_stops_automatic_requests_until_the_credentials_change() {
    let fx = Fx::new();
    let html = reply(
        403,
        "<html>Please verify your <pre>key=</pre> parameter</html>",
    );
    let (rejected, _) = server("570", html.clone(), html.clone(), html).await;
    assert!(fx.run(&rejected, "570", Mode::Auto).await);
    let v = fx.view("steam:570");
    assert_eq!(problem(&v), Some(ProblemKind::Rejected));
    assert_no_credentials(&serde_json::to_string(&v).unwrap());
    let (base, seen) = good("730").await;
    // Every game's automatic refresh is blocked, however much time passes.
    fx.advance(30 * DAY);
    assert!(!fx.run(&base, "730", Mode::Auto).await);
    assert!(!fx.run(&base, "730", Mode::Session).await);
    assert!(seen.lock().unwrap().is_empty());
    // Saving credentials forgets it.
    credentials_changed(&fx.state, &fx.db.lock(), false).unwrap();
    assert_eq!(problem(&fx.view("steam:570")), None);
    assert!(fx.run(&base, "730", Mode::Auto).await);
    // A manual refresh goes through (and clears the memory when it works).
    let (rejected, _) = server("570", reply(401, ""), reply(401, ""), reply(401, "")).await;
    fx.run(&rejected, "570", Mode::Auto).await;
    assert_eq!(problem(&fx.view("steam:730")), Some(ProblemKind::Rejected));
    let (base570, _) = good("570").await;
    assert!(fx.run(&base570, "570", Mode::Manual).await);
    assert_eq!(problem(&fx.view("steam:570")), None);
}

#[tokio::test]
async fn the_manual_refresh_ignores_freshness_but_is_throttled() {
    let fx = Fx::new();
    let (base, seen) = good("570").await;
    fx.run(&base, "570", Mode::Auto).await;
    fx.advance(1_000);
    assert!(fx.run(&base, "570", Mode::Manual).await);
    // Definitions are under an hour old: only progress and percentages.
    assert_eq!(
        (
            count(&seen, SCHEMA),
            count(&seen, PLAYER),
            count(&seen, GLOBAL)
        ),
        (1, 2, 2)
    );
    // Within five seconds the cache answers, without an error.
    fx.advance(3_000);
    assert!(!fx.run(&base, "570", Mode::Manual).await);
    assert_eq!(seen.lock().unwrap().len(), 5);
    fx.advance(3_000);
    assert!(fx.run(&base, "570", Mode::Manual).await);
    assert_eq!(count(&seen, PLAYER), 3);
    // After an hour the definitions are fetched again too.
    fx.advance(HOUR + 1);
    assert!(fx.run(&base, "570", Mode::Manual).await);
    assert_eq!(count(&seen, SCHEMA), 2);
}

#[tokio::test]
async fn a_clock_that_went_backwards_makes_the_cache_stale() {
    let fx = Fx::new();
    let (base, seen) = good("570").await;
    fx.run(&base, "570", Mode::Auto).await;
    fx.advance(-HOUR);
    assert!(fx.run(&base, "570", Mode::Auto).await);
    assert_eq!(seen.lock().unwrap().len(), 6);
}

#[tokio::test]
async fn concurrent_callers_share_one_fetch() {
    let fx = Fx::new();
    let (base, seen) = good("570").await;
    let (a, b, c) = tokio::join!(
        fx.run(&base, "570", Mode::Auto),
        fx.run(&base, "570", Mode::Auto),
        fx.run(&base, "570", Mode::Auto)
    );
    assert_eq!([a, b, c].iter().filter(|r| **r).count(), 1);
    assert_eq!(
        (
            count(&seen, SCHEMA),
            count(&seen, PLAYER),
            count(&seen, GLOBAL)
        ),
        (1, 1, 1)
    );
}

#[tokio::test]
async fn a_cancelled_refresh_frees_the_app() {
    let fx = Fx::new();
    // A server that never answers.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let hung = format!("http://{}", listener.local_addr().unwrap());
    let started = tokio::time::timeout(
        std::time::Duration::from_millis(300),
        fx.run(&hung, "570", Mode::Auto),
    )
    .await;
    assert!(started.is_err(), "still waiting when cancelled");
    drop(listener);
    let (base, _) = good("570").await;
    let done = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        fx.run(&base, "570", Mode::Auto),
    )
    .await;
    assert_eq!(done, Ok(true));
}

#[tokio::test]
async fn percentages_failing_never_fail_the_rest() {
    let fx = Fx::new();
    let (base, seen) = store_server(vec![
        (schema_path("570"), ok(&schema_body(3), "")),
        (
            player_path("570"),
            ok(&player_body(&[("A1", 1_700_000_000)]), ""),
        ),
    ])
    .await;
    assert!(fx.run(&base, "570", Mode::Auto).await);
    let v = fx.view("steam:570");
    assert_eq!(problem(&v), None);
    assert_eq!(v.unlocked, 1);
    assert_eq!(v.achievements[0].global_percent, None);
    assert_eq!(fx.cache("570").percents, None);
    // Not retried at once; ten minutes later only the percentages are asked again.
    fx.advance(MIN);
    assert!(!fx.run(&base, "570", Mode::Auto).await);
    fx.advance(10 * MIN);
    assert!(fx.run(&base, "570", Mode::Auto).await);
    assert_eq!(
        (
            count(&seen, SCHEMA),
            count(&seen, PLAYER),
            count(&seen, GLOBAL)
        ),
        (1, 1, 2)
    );
}

#[tokio::test]
async fn a_private_profile_explains_how_to_fix_it_and_keeps_old_progress() {
    let fx = Fx::new();
    let (base, _) = good("570").await;
    fx.run(&base, "570", Mode::Auto).await;
    fx.advance(16 * MIN);
    let (private, _) = server(
        "570",
        ok(&schema_body(3), ""),
        reply(
            403,
            r#"{"playerstats":{"error":"Profile is not public","success":false}}"#,
        ),
        ok(PERCENTS, ""),
    )
    .await;
    assert!(fx.run(&private, "570", Mode::Auto).await);
    let v = fx.view("steam:570");
    assert_eq!(problem(&v), Some(ProblemKind::Private));
    assert!(v.problem.unwrap().message.contains("Game details"));
    assert_eq!(v.unlocked, 1);
}

#[tokio::test]
async fn a_game_with_no_recorded_stats_has_nothing_unlocked() {
    let fx = Fx::new();
    let (base, _) = server(
        "570",
        ok(&schema_body(3), ""),
        reply(
            400,
            r#"{"playerstats":{"error":"Requested app has no stats","success":false}}"#,
        ),
        ok(PERCENTS, ""),
    )
    .await;
    assert!(fx.run(&base, "570", Mode::Auto).await);
    let v = fx.view("steam:570");
    assert_eq!(v.progress, ProgressState::None);
    assert_eq!(problem(&v), None);
}

#[tokio::test]
async fn missing_credentials_are_reported_and_a_missing_steam_id_still_loads_the_schema() {
    let fx = Fx::new();
    let (base, seen) = good("570").await;
    // No key: nothing is requested at all.
    assert!(
        !fx.run_with(&base, "570", &Credentials::default, Mode::Manual)
            .await
    );
    assert!(seen.lock().unwrap().is_empty());
    // A key without a SteamID: definitions and percentages, no player request.
    let key_only = || Credentials {
        key: Some(KEY.into()),
        steam_id: None,
    };
    assert!(fx.run_with(&base, "570", &key_only, Mode::Auto).await);
    assert_eq!(
        (
            count(&seen, SCHEMA),
            count(&seen, PLAYER),
            count(&seen, GLOBAL)
        ),
        (1, 0, 1)
    );
    let conn = fx.db.lock();
    let v = build_view(&conn, &fx.state, "steam:570", true, false, T0).unwrap();
    assert_eq!(problem(&v), Some(ProblemKind::MissingSteamId));
    assert_eq!((v.total, v.progress), (3, ProgressState::Unknown));
}

#[tokio::test]
async fn the_global_request_never_carries_the_key() {
    let fx = Fx::new();
    let (base, seen) = good("570").await;
    fx.run(&base, "570", Mode::Auto).await;
    let seen = seen.lock().unwrap().clone();
    let global = seen.iter().find(|h| h.contains(GLOBAL)).unwrap();
    assert!(!global.contains(&KEY.to_lowercase()) && !global.contains(STEAM_ID));
    assert!(!global.lines().next().unwrap().contains("key"));
}

// ---------------------------------------------------------------------------
// Accounts

#[tokio::test]
async fn an_account_change_drops_progress_and_a_stale_fetch_is_discarded() {
    let fx = Fx::new();
    let (base, _) = good("570").await;
    fx.run(&base, "570", Mode::Auto).await;
    assert!(fx.cache("570").progress.is_some());
    // Only the key changed: progress stays.
    let g0 = fx.state.generation();
    credentials_changed(&fx.state, &fx.db.lock(), false).unwrap();
    assert_eq!(fx.state.generation(), g0);
    assert!(fx.cache("570").progress.is_some());
    // The SteamID changed: progress goes, definitions and percentages stay.
    credentials_changed(&fx.state, &fx.db.lock(), true).unwrap();
    assert_ne!(fx.state.generation(), g0);
    let c = fx.cache("570");
    assert_eq!((c.progress, c.progress_at), (None, 0));
    assert!(c.definitions.is_some() && c.percents.is_some());
    assert_eq!(fx.view("steam:570").progress, ProgressState::Unknown);

    // The account changes while a fetch runs: it stores no progress.
    fx.advance(DAY);
    let changed_meanwhile = || {
        credentials_changed(&fx.state, &fx.db.lock(), true).unwrap();
        Fx::creds()
    };
    assert!(
        fx.run_with(&base, "570", &changed_meanwhile, Mode::Manual)
            .await
    );
    assert_eq!(fx.cache("570").progress, None);
    // One that reads the current one does.
    fx.advance(MIN);
    assert!(fx.run(&base, "570", Mode::Manual).await);
    assert!(fx.cache("570").progress.is_some());
}

/// A fetch still using the old key or account says nothing about the new one.
#[tokio::test]
async fn failures_of_replaced_credentials_are_forgotten() {
    let private = r#"{"playerstats":{"error":"Profile is not public","success":false}}"#;
    for (schema, player) in [
        (reply(401, ""), reply(401, "")),
        (ok(&schema_body(3), ""), reply(403, private)),
    ] {
        let fx = Fx::new();
        let (old, _) = server("570", schema, player, ok(PERCENTS, "")).await;
        let saved_meanwhile = || {
            credentials_changed(&fx.state, &fx.db.lock(), true).unwrap();
            Fx::creds()
        };
        assert!(fx.run_with(&old, "570", &saved_meanwhile, Mode::Auto).await);
        assert_eq!(problem(&fx.view("steam:570")), None);
        // Automatic requests go on with the new credentials.
        let (base, _) = good("570").await;
        assert!(fx.run(&base, "570", Mode::Auto).await);
        assert_eq!(fx.view("steam:570").unlocked, 1);
    }
}

/// One refresh of app 570 with the given player answer and Steam client folder.
async fn ask(dir: &std::path::Path, fx: &Fx, player: String, mode: Mode) {
    let (base, _) = server("570", ok(&schema_body(3), ""), player, ok(PERCENTS, "")).await;
    let api = steam::Api::new(steam::Endpoint::local(&base)).unwrap();
    let remote = Remote::Steam(api.with_stats_dir(dir));
    let ctx = Ctx {
        db: &fx.db,
        state: &fx.state,
        remote: &remote,
        clock: &|| fx.now(),
    };
    refresh(&ctx, &Fx::source("570"), &Fx::creds, mode)
        .await
        .unwrap();
}

/// Family sharing: the Web API calls the game private, the Steam client has the progress.
#[tokio::test]
async fn a_borrowed_game_uses_what_the_steam_client_recorded() {
    use steam_local::tests as files;
    let private = r#"{"playerstats":{"error":"Profile is not public","success":false}}"#;
    let all_locked =
        r#"{"playerstats":{"success":true,"achievements":[{"apiname":"A1","achieved":0}]}}"#;
    let tmp = files::TempDir::new();
    let put = |name: String, bytes: Vec<u8>| std::fs::write(tmp.0.join(name), bytes).unwrap();
    // No local record either: the problem is shown.
    let fx = Fx::new();
    ask(&tmp.0, &fx, reply(403, private), Mode::Auto).await;
    let v = fx.view("steam:570");
    assert_eq!(problem(&v), Some(ProblemKind::Private));
    assert_eq!(v.progress_origin, None);
    // Only another account ran it here.
    put("UserGameStatsSchema_570.bin".into(), files::schema("570"));
    put(
        "UserGameStats_9_570.bin".into(),
        files::user(0b10, &[("1", 1_700_000_000)]),
    );
    fx.advance(HOUR);
    ask(&tmp.0, &fx, reply(403, private), Mode::Auto).await;
    let v = fx.view("steam:570");
    assert_eq!(problem(&v), None);
    assert_eq!(v.progress_origin, Some(Origin::OtherAccount));
    assert_eq!((v.unlocked, v.achievements[1].unlocked), (1, true));
    assert_eq!(v.achievements[1].unlocked_at, Some(1_700_000_000_000));
    // Played once on the own account, nothing unlocked: the other account's progress goes.
    let own = format!("UserGameStats_{}_570.bin", files::OWN);
    put(own.clone(), files::empty_user());
    fx.advance(HOUR);
    ask(&tmp.0, &fx, reply(403, private), Mode::Auto).await;
    let v = fx.view("steam:570");
    assert_eq!(
        (v.progress, v.progress_origin, problem(&v)),
        (ProgressState::None, Some(Origin::ThisPc), None)
    );
    // The own account's record wins, also when the Web API answers that nothing is unlocked.
    put(own.clone(), files::user(0b101, &[]));
    for player in [reply(403, private), ok(all_locked, "")] {
        fx.advance(HOUR);
        ask(&tmp.0, &fx, player, Mode::Auto).await;
        let v = fx.view("steam:570");
        assert_eq!(
            (v.unlocked, v.progress_origin, problem(&v)),
            (2, Some(Origin::ThisPc), None)
        );
    }
    // The own file is gone (Steam reinstalled): another account doesn't replace what is known.
    std::fs::remove_file(tmp.0.join(&own)).unwrap();
    fx.advance(HOUR);
    ask(&tmp.0, &fx, reply(403, private), Mode::Auto).await;
    let v = fx.view("steam:570");
    assert_eq!((v.unlocked, v.progress_origin), (2, Some(Origin::ThisPc)));
    // Online progress is preferred as soon as Steam gives any.
    fx.advance(HOUR);
    let online = ok(&player_body(&[("A1", 1_700_000_000)]), "");
    ask(&tmp.0, &fx, online, Mode::Auto).await;
    let v = fx.view("steam:570");
    assert_eq!((v.unlocked, v.progress_origin), (1, Some(Origin::Account)));
    // Never unlocked anything: nothing recorded, not a privacy problem.
    let fresh = Fx::new();
    put(own, files::empty_user());
    ask(&tmp.0, &fresh, reply(403, private), Mode::Auto).await;
    let v = fresh.view("steam:570");
    assert_eq!((v.progress, problem(&v)), (ProgressState::None, None));
}

/// The first test builds created the cache table without the origin column.
#[test]
fn an_older_cache_table_gains_the_origin_column() {
    let fx = Fx::new();
    let conn = fx.db.lock();
    conn.execute_batch(
        r#"ALTER TABLE achievement_cache DROP COLUMN progressFrom;
           INSERT INTO achievement_cache(provider,externalId,progress,progressAt) VALUES('steam','570','[{"id":"A1","at":null}]',5);"#,
    )
    .unwrap();
    migrate(&conn).unwrap();
    migrate(&conn).unwrap();
    let c = load_cache(&conn, Provider::Steam, "570").unwrap();
    assert_eq!(
        (c.progress.unwrap().len(), c.origin),
        (1, Some(Origin::Account))
    );
}

/// A caller that waited for its turn uses the credentials saved by then.
#[tokio::test]
async fn credentials_are_read_when_it_is_the_callers_turn() {
    let fx = Fx::new();
    let (base, seen) = good("570").await;
    let removed = std::sync::atomic::AtomicBool::new(false);
    let read = || {
        if removed.load(Ordering::SeqCst) {
            Credentials::default()
        } else {
            Fx::creds()
        }
    };
    let slot = fx.state.lock_app(&AppKey::of(&Fx::source("570"))).await;
    let waiting = fx.run_with(&base, "570", &read, Mode::Auto);
    let remove = async {
        tokio::task::yield_now().await;
        removed.store(true, Ordering::SeqCst);
        drop(slot);
    };
    let (asked, ()) = tokio::join!(waiting, remove);
    assert!(!asked);
    assert!(seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn answers_without_data_keep_the_cached_progress_and_percentages() {
    let fx = Fx::new();
    let (base, _) = good("570").await;
    fx.run(&base, "570", Mode::Auto).await;
    fx.advance(2 * DAY);
    let no_stats = r#"{"playerstats":{"error":"Requested app has no stats","success":false}}"#;
    let (degraded, _) = server(
        "570",
        ok(&schema_body(3), ""),
        reply(400, no_stats),
        reply(403, "{}"),
    )
    .await;
    assert!(fx.run(&degraded, "570", Mode::Auto).await);
    let v = fx.view("steam:570");
    assert_eq!(
        (v.unlocked, problem(&v)),
        (1, Some(ProblemKind::Unavailable))
    );
    assert_eq!(v.achievements[0].global_percent, Some(50.5));
    // Everything locked again is a real answer.
    let locked =
        r#"{"playerstats":{"success":true,"achievements":[{"apiname":"A1","achieved":0}]}}"#;
    let (reset, _) = server(
        "570",
        ok(&schema_body(3), ""),
        ok(locked, ""),
        ok(PERCENTS, ""),
    )
    .await;
    assert!(fx.run(&reset, "570", Mode::Manual).await);
    let v = fx.view("steam:570");
    assert_eq!((v.progress, problem(&v)), (ProgressState::None, None));
}

#[test]
fn a_damaged_choice_reads_as_none_and_stays_out_of_backups() {
    let fx = Fx::new();
    let conn = fx.db.lock();
    set_source(&conn, "local:x", "620").unwrap();
    set_source(&conn, "steam:570", "730").unwrap();
    conn.execute(
        "UPDATE game_achievement_source SET externalId=?1 WHERE gameId=?2",
        ["6 2x", "steam:570"],
    )
    .unwrap();
    assert_eq!(manual_source(&conn, "steam:570").unwrap(), None);
    let out = export_sources(&conn).unwrap();
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].game_id, "local:x");
}

// ---------------------------------------------------------------------------
// Choosing the app

#[test]
fn app_ids_are_canonical_u32_numbers() {
    for good in ["1", "570", "4294967295"] {
        assert!(valid_app_id(good), "{good}");
    }
    for bad in [
        "",
        "0",
        "0570",
        "4294967296",
        "-1",
        "5 7",
        "57a",
        "+5",
        "99999999999",
    ] {
        assert!(!valid_app_id(bad), "{bad}");
    }
}

#[test]
fn a_chosen_app_can_be_typed_or_pasted_as_a_steam_link() {
    for good in [
        "570",
        " 570\n",
        "0570",
        "https://store.steampowered.com/app/570/Dota_2/",
        "http://store.steampowered.com/app/570",
        "https://www.store.steampowered.com/app/570/",
        "https://steamcommunity.com/app/570/discussions/",
        "https://www.steamcommunity.com/app/570",
        "https://store.steampowered.com/app/570?snr=1_4",
        "https://store.steampowered.com/agecheck/app/570/",
    ] {
        assert_eq!(parse_app_input(good).unwrap(), "570", "{good}");
    }
    assert_eq!(parse_app_input("4294967295").unwrap(), "4294967295");
    for bad in [
        "",
        "  ",
        "abc",
        "0",
        "4294967296",
        "-5",
        "570abc",
        "https://evil.example/app/570",
        "https://store.steampowered.com.evil.example/app/570",
        "https://notsteamcommunity.com/app/570",
        "https://store.steampowered.com/sub/570",
        "https://user@store.steampowered.com/app/570",
        "https://store.steampowered.com:8080/app/570",
        "ftp://store.steampowered.com/app/570",
        "https://store.steampowered.com/app/",
        "https://store.steampowered.com/app/0",
        "https://store.steampowered.com/app/x570",
        "store.steampowered.com/app/570",
        "javascript:570",
    ] {
        let e = parse_app_input(bad).unwrap_err().to_string();
        assert!(!e.is_empty(), "{bad}");
        assert!(!e.contains(bad) || bad.is_empty() || bad.len() < 3, "{bad}");
    }
}

#[test]
fn the_chosen_app_wins_and_clearing_goes_back_to_the_games_own() {
    let fx = Fx::new();
    let conn = fx.db.lock();
    let source = |id: &str| {
        let g = db::get_game(&conn, id).unwrap().unwrap();
        resolve_source(&conn, &g).unwrap()
    };
    let own = source("steam:570").unwrap();
    assert_eq!(
        (own.external_id.as_str(), own.manual, own.provider),
        ("570", false, Provider::Steam)
    );
    assert_eq!(source("local:x"), None);
    // A local copy of a game owned elsewhere can show Steam's list.
    set_source(&conn, "local:x", "https://store.steampowered.com/app/220/").unwrap();
    let s = source("local:x").unwrap();
    assert_eq!((s.external_id.as_str(), s.manual), ("220", true));
    // The choice wins over the Steam route.
    set_source(&conn, "steam:570", "730").unwrap();
    assert_eq!(source("steam:570").unwrap().external_id, "730");
    set_source(&conn, "steam:570", "731").unwrap();
    assert_eq!(source("steam:570").unwrap().external_id, "731");
    clear_source(&conn, "steam:570").unwrap();
    assert_eq!(source("steam:570").unwrap().external_id, "570");
    clear_source(&conn, "local:x").unwrap();
    assert_eq!(source("local:x"), None);
    // Bad input and unknown games are errors, and nothing is stored.
    assert!(set_source(&conn, "local:x", "nonsense").is_err());
    assert!(set_source(&conn, "nope", "570").is_err());
    assert!(clear_source(&conn, "nope").is_err());
    assert!(export_sources(&conn).unwrap().is_empty());
    // A Steam route with an app id that is not canonical is not used.
    put(&conn, &game("odd", Some("0570"), true, false));
    put(&conn, &game("big", Some("4294967296"), true, false));
    assert_eq!(source("odd"), None);
    assert_eq!(source("big"), None);
}

#[tokio::test]
async fn a_chosen_app_for_a_local_game_shows_steams_list_through_the_cache() {
    let fx = Fx::new();
    set_source(&fx.db.lock(), "local:x", "570").unwrap();
    let (base, _) = good("570").await;
    fx.run(&base, "570", Mode::Auto).await;
    // Two entries of one app share the cache.
    let (a, b) = (fx.view("steam:570"), fx.view("local:x"));
    assert_eq!(a.achievements, b.achievements);
    assert!(!a.source.unwrap().manual);
    assert!(b.source.unwrap().manual);
    assert_eq!(b.unlocked, 1);
}

#[test]
fn removing_a_game_removes_its_choice_and_a_choice_counts_as_user_data() {
    let fx = Fx::new();
    let mut conn = fx.db.lock();
    set_source(&conn, "local:x", "570").unwrap();
    db::remove_game(&conn, "local:x").unwrap();
    assert!(export_sources(&conn).unwrap().is_empty());
    // An owned game that is not installed goes when it is dropped, unless the user set an app.
    for (id, app, choose) in [("steam:20", "20", false), ("steam:30", "30", true)] {
        put(&conn, &game(id, Some(app), false, true));
        if choose {
            set_source(&conn, id, "31").unwrap();
        }
    }
    let ids: HashSet<String> = ["20".to_string(), "30".to_string()].into();
    db::drop_steam_owned(&mut conn, &ids).unwrap();
    assert!(db::get_game(&conn, "steam:20").unwrap().is_none());
    assert!(db::get_game(&conn, "steam:30").unwrap().is_some());
}

// ---------------------------------------------------------------------------
// Backup

fn backup_json(games: &[&str], extra: serde_json::Value) -> serde_json::Value {
    let list: Vec<_> = games
        .iter()
        .map(|id| {
            serde_json::json!({ "id": id, "title": id, "store": "Steam", "playtimeMinutes": 0,
            "hidden": false, "favorite": false,
            "routes": [{ "sourceId": "steam", "store": "Steam", "appId": "570", "launchTarget": "steam://run/570", "installed": true }] })
        })
        .collect();
    let mut v = serde_json::json!({ "games": list });
    if !extra.is_null() {
        v["gameAchievementSources"] = extra;
    }
    v
}

#[test]
fn choices_survive_a_backup_and_old_backups_still_import() {
    let fx = Fx::new();
    {
        let conn = fx.db.lock();
        set_source(&conn, "steam:570", "220").unwrap();
        set_source(&conn, "steam:730", "730").unwrap();
    }
    let exported = export_sources(&fx.db.lock()).unwrap();
    assert_eq!(exported.len(), 2);
    let backup = crate::types::Backup {
        games: db::all_games(&fx.db.lock())
            .unwrap()
            .into_iter()
            .filter(|g| g.id.starts_with("steam:"))
            .collect(),
        settings: None,
        emulators: None,
        game_page_custom: None,
        game_notes: None,
        game_added: None,
        play_sessions: None,
        launchers: None,
        game_links: None,
        game_achievement_sources: Some(exported.clone()),
        retro_matches: None,
    };
    let json = serde_json::to_value(&backup).unwrap();
    assert_eq!(json["gameAchievementSources"][0]["gameId"], "steam:570");
    let parsed = crate::validation::backup(&json).unwrap();
    assert_eq!(parsed.game_achievement_sources.as_ref(), Some(&exported));
    let fresh = Db::memory().unwrap();
    {
        let mut conn = fresh.lock();
        db::restore_backup(&mut conn, &parsed).unwrap();
        assert_eq!(export_sources(&conn).unwrap(), exported);
    }
    // The cache is never part of it.
    assert!(!json.to_string().contains("achievement_cache"));
    // An old backup has no section and keeps what the library has.
    let old =
        crate::validation::backup(&backup_json(&["steam:570"], serde_json::Value::Null)).unwrap();
    assert!(old.game_achievement_sources.is_none());
    let mut conn = fresh.lock();
    db::restore_backup(&mut conn, &old).unwrap();
    assert_eq!(export_sources(&conn).unwrap(), exported);
    // Rows for games that are not in the library are skipped, unless parked.
    let section = serde_json::json!([
        { "gameId": "steam:570", "provider": "steam", "externalId": "10" },
        { "gameId": "ghost", "provider": "steam", "externalId": "20" },
        { "gameId": "parked", "provider": "steam", "externalId": "30" }
    ]);
    let list = validate_backup(&section).unwrap();
    let parked: HashSet<String> = ["parked".to_string()].into();
    restore_sources(&conn, &list, &parked).unwrap();
    let ids: Vec<_> = export_sources(&conn)
        .unwrap()
        .into_iter()
        .map(|s| (s.game_id, s.external_id))
        .collect();
    assert!(ids.contains(&("steam:570".into(), "10".into())));
    assert!(ids.contains(&("parked".into(), "30".into())));
    assert!(!ids.iter().any(|(g, _)| g == "ghost"));
}

#[test]
fn a_backups_choices_are_checked_strictly() {
    let row = |g: &str, p: &str, e: &str| serde_json::json!({"gameId": g, "provider": p, "externalId": e});
    assert!(validate_backup(&serde_json::json!([row("a", "steam", "570")])).is_ok());
    assert!(validate_backup(&serde_json::json!([])).is_ok());
    for bad in [
        serde_json::json!({}),
        serde_json::json!("x"),
        serde_json::json!([row("a", "steam", "570"), row("a", "steam", "730")]),
        serde_json::json!([row("", "steam", "570")]),
        serde_json::json!([row("a", "gog", "570")]),
        serde_json::json!([row("a", "steam", "0570")]),
        serde_json::json!([row("a", "steam", "abc")]),
        serde_json::json!([row("a", "steam", "4294967296")]),
        serde_json::json!([row(&"x".repeat(513), "steam", "570")]),
        serde_json::json!([{"gameId": "a", "provider": "steam", "externalId": "570", "extra": 1}]),
        serde_json::json!([{"gameId": "a", "provider": "steam"}]),
        serde_json::json!([5]),
    ] {
        assert!(validate_backup(&bad).is_err(), "{bad}");
        let doc = backup_json(&["steam:570"], bad);
        assert!(crate::validation::backup(&doc).is_err());
    }
}

#[test]
fn steam_views_carry_the_provider_fields_with_steam_values() {
    let fx = Fx::new();
    let json = serde_json::to_value(fx.view("steam:570")).unwrap();
    assert_eq!(json["provider"], "steam");
    assert_eq!(json["providers"], serde_json::json!(["steam"]));
    for key in [
        "gameUrl",
        "title",
        "consoleName",
        "points",
        "hardcore",
        "match",
    ] {
        assert!(
            json.get(key).is_some_and(serde_json::Value::is_null),
            "{key}"
        );
    }
    let json = serde_json::to_value(fx.view("local:x")).unwrap();
    assert_eq!(json["providers"], serde_json::json!(["steam"]));
}

#[tokio::test]
async fn steam_achievements_keep_their_values_and_gain_neutral_fields() {
    let fx = Fx::new();
    let (base, _) = good("570").await;
    fx.run(&base, "570", Mode::Auto).await;
    let json = serde_json::to_value(fx.view("steam:570")).unwrap();
    let a = &json["achievements"][0];
    assert_eq!(a["id"], "A1");
    assert_eq!(a["unlocked"], true);
    assert_eq!(a["unlockedAt"], 1_700_000_000_000i64);
    assert_eq!(a["globalPercent"], 50.5);
    assert!(a["points"].is_null() && a["hardcoreAt"].is_null());
    assert_eq!(a["hardcore"], false);
    assert_eq!(json["percent"], 33);
}

#[test]
fn rom_games_offer_retroachievements_first_unless_they_have_a_steam_app() {
    let fx = Fx::new();
    let conn = fx.db.lock();
    let mut rom = game("rom:x", None, true, false);
    rom.routes[0].source_id = "rom".into();
    rom.routes[0].launch_target = r"C:\Roms\x.md".into();
    rom.routes[0].system = Some("genesis".into());
    put(&conn, &rom);
    assert_eq!(
        providers_for(&conn, &rom).unwrap(),
        [Provider::RetroAchievements]
    );
    set_source(&conn, "rom:x", "570").unwrap();
    assert_eq!(
        providers_for(&conn, &rom).unwrap(),
        [Provider::Steam, Provider::RetroAchievements]
    );
    let steam = db::get_game(&conn, "steam:570").unwrap().unwrap();
    assert_eq!(providers_for(&conn, &steam).unwrap(), [Provider::Steam]);
    set_retro_source(&conn, "steam:570", "https://retroachievements.org/game/9").unwrap();
    assert_eq!(
        providers_for(&conn, &steam).unwrap(),
        [Provider::Steam, Provider::RetroAchievements]
    );
    let v = build_retro_view(&conn, &fx.state, "steam:570", RetroFlags::default(), T0).unwrap();
    assert!(v.source.as_ref().unwrap().manual);
    assert_eq!(problem(&v), Some(ProblemKind::Disabled));
    clear_retro_source(&conn, "steam:570").unwrap();
    let v = build_retro_view(
        &conn,
        &fx.state,
        "steam:570",
        RetroFlags {
            key_set: true,
            user_set: true,
            enabled: true,
        },
        T0,
    )
    .unwrap();
    assert_eq!(
        v.retro_match.unwrap().status,
        retro_db::MatchStatus::Removed
    );
    assert!(v.source.is_none() && v.game_url.is_none());
}

#[tokio::test]
async fn steam_unlock_notices_skip_the_first_load_and_other_accounts() {
    let fx = Fx::new();
    let (first, _) = good("570").await;
    fx.run(&first, "570", Mode::Auto).await;
    assert!(
        fx.state.take_pending("570").is_empty(),
        "the first load is silent"
    );
    let (second, _) = server(
        "570",
        ok(&schema_body(3), ""),
        ok(
            &player_body(&[("A1", 1_700_000_000), ("A3", 1_799_999_000)]),
            "",
        ),
        ok(PERCENTS, ""),
    )
    .await;
    fx.advance(16 * MIN);
    fx.run(&second, "570", Mode::Auto).await;
    let pending = fx.state.take_pending("570");
    assert_eq!(pending.len(), 1);
    let ids: Vec<&str> = pending[0]
        .candidates
        .iter()
        .map(|c| c.id.as_str())
        .collect();
    assert_eq!(ids, ["A3"]);
    assert_eq!(
        pending[0].account,
        retro_db::account_tag(Provider::Steam, STEAM_ID)
    );
    assert!(!pending[0].account.contains(STEAM_ID));
    let game = db::get_game(&fx.db.lock(), "steam:570").unwrap().unwrap();
    fx.state.lock_pending_for_test(pending);
    let notices = flush_steam_notices(&fx.db.lock(), &fx.state, &game, "570", T0).unwrap();
    assert_eq!(notices.len(), 1);
    assert_eq!(
        (notices[0].provider, notices[0].game_id.as_deref()),
        (Provider::Steam, Some("steam:570"))
    );
    fx.state.lock_pending_for_test(Vec::new());
    credentials_changed(&fx.state, &fx.db.lock(), true).unwrap();
    let (third, _) = server(
        "570",
        ok(&schema_body(3), ""),
        ok(
            &player_body(&[
                ("A1", 1_700_000_000),
                ("A2", 1_799_999_000),
                ("A3", 1_799_999_000),
            ]),
            "",
        ),
        ok(PERCENTS, ""),
    )
    .await;
    fx.advance(16 * MIN);
    fx.run(&third, "570", Mode::Auto).await;
    assert!(
        fx.state.take_pending("570").is_empty(),
        "nothing after an account change"
    );
}
