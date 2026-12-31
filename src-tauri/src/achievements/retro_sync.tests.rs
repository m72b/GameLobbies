use super::*;
use crate::accounts::http::tests::{ok, store_server, store_server_any};
use crate::achievements::retro_db::{MatchBy, MatchRow, MatchStatus};
use crate::achievements::{
    build_retro_view, AchievementsState, AchievementsView, ProgressState, RetroFlags,
};
use crate::types::{Game, GamePatch, GameRoute};
use std::sync::atomic::AtomicI64;

pub(crate) const KEY: &str = "TeStKeY0123456789abcdefXYZ";
pub(crate) const USER: &str = "Player1";
pub(crate) const T0: i64 = 1_800_000_000_000;
pub(crate) const MIN: i64 = 60_000;
type Seen = Arc<Mutex<Vec<String>>>;

pub(crate) fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

pub(crate) fn rom_game(id: &str, title: &str, path: &str, system: &str) -> Game {
    Game {
        id: id.into(),
        title: title.into(),
        store: "Emulator".into(),
        routes: vec![GameRoute {
            source_id: "rom".into(),
            store: "Emulator".into(),
            launch_target: path.into(),
            app_id: Some(path.to_ascii_lowercase()),
            installed: Some(true),
            system: Some(system.into()),
            ..Default::default()
        }],
        ..Default::default()
    }
}

pub(crate) fn put(conn: &rusqlite::Connection, g: &Game) {
    crate::db::save_game(conn, &GamePatch::from(g)).unwrap();
}

pub(crate) fn game_path(id: u32) -> &'static str {
    leak(format!(
        "/API/API_GetGameInfoAndUserProgress.php?g={id}&u={USER}&y={KEY}"
    ))
}

pub(crate) fn game_body(id: u32, unlocks: &[(u32, bool, bool)]) -> String {
    let defs: Vec<String> = [(101u32, 5u32), (102, 10), (103, 25)]
        .iter()
        .map(|(aid, points)| {
            let mut entry = format!(
                r#""{aid}":{{"ID":{aid},"NumAwarded":"{n}","NumAwardedHardcore":1,"Title":"Achievement {aid}","Description":"Do {aid}.","Points":{points},"BadgeName":"{aid}0","DisplayOrder":{aid}"#,
                n = aid - 100
            );
            if let Some((_, soft, hard)) = unlocks.iter().find(|(u, _, _)| u == aid) {
                if *soft || *hard {
                    entry.push_str(r#","DateEarned":"2027-01-15 07:00:00""#);
                }
                if *hard {
                    entry.push_str(r#","DateEarnedHardcore":"2027-01-15 07:30:00""#);
                }
            }
            entry.push('}');
            entry
        })
        .collect();
    format!(
        r#"{{"ID":{id},"Title":"Sonic the Hedgehog","ConsoleID":1,"ConsoleName":"Mega Drive","ImageIcon":"/Images/067895.png","NumDistinctPlayers":10,"Achievements":{{{}}},"NumAwardedToUser":{}}}"#,
        defs.join(","),
        unlocks.len()
    )
}

pub(crate) struct Fx {
    pub db: Db,
    pub state: AchievementsState,
    pub clock: AtomicI64,
    pub creds: Mutex<RetroCredentials>,
}

impl Fx {
    pub fn new() -> Self {
        let db = Db::memory().unwrap();
        {
            let conn = db.lock();
            put(
                &conn,
                &rom_game("rom:sonic", "Sonic", r"C:\Roms\Sonic (USA).md", "genesis"),
            );
            put(
                &conn,
                &rom_game("rom:other", "Other", r"C:\Roms\Other.md", "genesis"),
            );
            retro_db::set_state(
                &conn,
                "account",
                Some(&retro_db::account_tag(Provider::RetroAchievements, USER)),
            )
            .unwrap();
            retro_db::save_auto_match(&conn, "rom:sonic", &matched(1)).unwrap();
        }
        Fx {
            db,
            state: AchievementsState::default(),
            clock: AtomicI64::new(T0),
            creds: Mutex::new(RetroCredentials {
                username: Some(USER.into()),
                key: Some(KEY.into()),
            }),
        }
    }

    pub fn now(&self) -> i64 {
        self.clock.load(Ordering::SeqCst)
    }

    pub fn advance(&self, ms: i64) {
        self.clock.fetch_add(ms, Ordering::SeqCst);
    }

    pub fn creds_now(&self) -> RetroCredentials {
        let _conn = self.db.lock_within(std::time::Duration::from_secs(2));
        lock(&self.creds).clone()
    }

    pub fn retro(&self) -> &RetroState {
        &self.state.retro
    }

    pub async fn refresh(&self, base: &str, id: u32, mode: Mode) -> Refreshed {
        let api = Api::local(base);
        let clock = || self.now();
        let creds = || self.creds_now();
        let ctx = RetroCtx {
            db: &self.db,
            state: self.retro(),
            api: &api,
            clock: &clock,
            creds: &creds,
        };
        refresh_game(&ctx, id, mode).await.unwrap()
    }

    pub async fn overview(&self, base: &str, mode: Mode) -> bool {
        let api = Api::local(base);
        let clock = || self.now();
        let creds = || self.creds_now();
        let ctx = RetroCtx {
            db: &self.db,
            state: self.retro(),
            api: &api,
            clock: &clock,
            creds: &creds,
        };
        refresh_overview(&ctx, mode).await.unwrap()
    }

    pub fn view(&self, game_id: &str) -> AchievementsView {
        let conn = self.db.lock();
        build_retro_view(
            &conn,
            &self.state,
            game_id,
            RetroFlags {
                key_set: true,
                user_set: true,
                enabled: retro_db::enabled(&conn).unwrap(),
            },
            self.now(),
        )
        .unwrap()
    }
}

pub(crate) fn matched(id: u32) -> MatchRow {
    MatchRow {
        status: MatchStatus::Matched,
        by: Some(MatchBy::Hash),
        retro_id: Some(id),
        candidates: Vec::new(),
        reason: None,
        rom_key: None,
        updated_at: T0,
    }
}

fn kind(v: &AchievementsView) -> Option<ProblemKind> {
    v.problem.as_ref().map(|p| p.kind)
}

fn requests(seen: &Seen) -> usize {
    seen.lock().unwrap().len()
}

async fn server(body: String) -> (String, Seen) {
    store_server(vec![(game_path(1), ok(&body, ""))]).await
}

#[tokio::test]
async fn a_refresh_shows_definitions_points_and_both_progress_modes() {
    let fx = Fx::new();
    let v = fx.view("rom:sonic");
    assert_eq!((v.checked, v.progress), (false, ProgressState::Unknown));
    assert_eq!(v.retro_match.as_ref().unwrap().status, MatchStatus::Matched);
    let (base, seen) = server(game_body(1, &[(101, true, true), (102, true, false)])).await;
    let r = fx.refresh(&base, 1, Mode::Auto).await;
    assert!(r.asked && r.changed);
    assert!(r.notices.is_empty(), "the first load never announces");
    assert_eq!(requests(&seen), 1);
    let v = fx.view("rom:sonic");
    assert!(v.checked);
    assert_eq!((v.total, v.unlocked, v.percent), (3, 2, 66));
    assert_eq!(v.progress, ProgressState::Recorded);
    let hard = v.hardcore.unwrap();
    assert_eq!((hard.unlocked, hard.percent), (1, 33));
    let points = v.points.unwrap();
    assert_eq!(
        (points.earned, points.earned_hardcore, points.total),
        (15, 5, 40)
    );
    assert_eq!(v.title.as_deref(), Some("Sonic the Hedgehog"));
    assert_eq!(v.console_name.as_deref(), Some("Mega Drive"));
    assert_eq!(
        v.game_url.as_deref(),
        Some("https://retroachievements.org/game/1")
    );
    let source = v.source.as_ref().unwrap();
    assert_eq!(
        (source.provider, source.external_id.as_str(), source.manual),
        (Provider::RetroAchievements, "1", false)
    );
    let a = &v.achievements[0];
    assert_eq!(
        a.icon.as_deref(),
        Some("https://media.retroachievements.org/Badge/1010.png")
    );
    assert_eq!(
        a.icon_locked.as_deref(),
        Some("https://media.retroachievements.org/Badge/1010_lock.png")
    );
    assert!(a.unlocked && a.hardcore && a.hardcore_at.is_some() && a.unlocked_at.is_some());
    assert_eq!(a.points, Some(5));
    assert_eq!(a.global_percent, Some(10.0));
    assert!(v.achievements[1].unlocked && !v.achievements[1].hardcore);
    assert!(!v.achievements[2].unlocked);
    let json = serde_json::to_value(&v).unwrap();
    assert_eq!(json["provider"], "retroachievements");
    assert_eq!(json["providers"], serde_json::json!(["retroachievements"]));
    assert_eq!(json["match"]["status"], "matched");
    assert_eq!(json["match"]["by"], "hash");
    assert_eq!(json["points"]["earnedHardcore"], 5);
    assert!(json["achievements"][0]["hardcoreAt"].is_i64());
    let text = json.to_string();
    assert!(!text.contains(KEY) && !text.contains("y="));
}

#[tokio::test]
async fn page_opens_use_a_15_minute_cache_while_sessions_and_refresh_always_ask() {
    let fx = Fx::new();
    let (base, seen) = server(game_body(1, &[])).await;
    fx.refresh(&base, 1, Mode::Auto).await;
    assert!(!fx.refresh(&base, 1, Mode::Auto).await.asked);
    assert_eq!(requests(&seen), 1);
    fx.advance(16 * MIN);
    assert!(fx.refresh(&base, 1, Mode::Auto).await.asked);
    assert!(fx.refresh(&base, 1, Mode::Session).await.asked);
    assert!(fx.refresh(&base, 1, Mode::Manual).await.asked);
    assert!(
        !fx.refresh(&base, 1, Mode::Manual).await.asked,
        "5 s between manual refreshes"
    );
    fx.advance(6_000);
    assert!(fx.refresh(&base, 1, Mode::Manual).await.asked);
    assert_eq!(requests(&seen), 5);
}

#[tokio::test]
async fn failed_and_degraded_answers_never_replace_good_data() {
    let fx = Fx::new();
    let (good, _) = server(game_body(1, &[(101, true, false)])).await;
    fx.refresh(&good, 1, Mode::Auto).await;
    let before = fx.view("rom:sonic");
    let (empty, _) =
        server(r#"{"ID":1,"Title":"Sonic","Achievements":[],"NumAwardedToUser":0}"#.into()).await;
    fx.refresh(&empty, 1, Mode::Manual).await;
    let after = fx.view("rom:sonic");
    assert_eq!(
        after.achievements, before.achievements,
        "an empty set where a set was cached is degraded"
    );
    assert_eq!(kind(&after), Some(ProblemKind::Unavailable));
    fx.advance(6_000);
    let (anonymous, _) = server(
        r#"{"ID":1,"Title":"Sonic","Achievements":{"101":{"ID":101,"Title":"A","Points":5}}}"#
            .into(),
    )
    .await;
    fx.refresh(&anonymous, 1, Mode::Manual).await;
    let v = fx.view("rom:sonic");
    assert_eq!(
        (v.unlocked, v.progress),
        (1, ProgressState::Recorded),
        "missing player data keeps progress"
    );
    fx.advance(6_000);
    let (broken, _) =
        store_server_any("HTTP/1.1 500 X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into())
            .await;
    fx.refresh(&broken, 1, Mode::Manual).await;
    let v = fx.view("rom:sonic");
    assert_eq!((v.unlocked, kind(&v)), (1, Some(ProblemKind::Unavailable)));
    fx.advance(6_000);
    fx.refresh(&good, 1, Mode::Manual).await;
    assert_eq!(
        kind(&fx.view("rom:sonic")),
        None,
        "a good answer clears the problem"
    );
}

#[tokio::test]
async fn no_set_no_data_and_zero_unlocked_are_three_different_states() {
    let fx = Fx::new();
    let v = fx.view("rom:sonic");
    assert_eq!(
        (v.checked, v.total, v.progress),
        (false, 0, ProgressState::Unknown)
    );
    let (none, _) =
        server(r#"{"ID":1,"Title":"Sonic","Achievements":[],"NumAwardedToUser":0}"#.into()).await;
    fx.refresh(&none, 1, Mode::Auto).await;
    let v = fx.view("rom:sonic");
    assert_eq!((v.checked, v.total), (true, 0));
    assert_eq!(v.points.map(|p| p.total), Some(0));
    let fx = Fx::new();
    let (zero, _) = server(game_body(1, &[])).await;
    fx.refresh(&zero, 1, Mode::Auto).await;
    let v = fx.view("rom:sonic");
    assert_eq!(
        (v.checked, v.total, v.unlocked, v.progress),
        (true, 3, 0, ProgressState::None)
    );
    let fx = Fx::new();
    let (anonymous, _) = server(
        r#"{"ID":1,"Title":"Sonic","Achievements":{"101":{"ID":101,"Title":"A","Points":5}}}"#
            .into(),
    )
    .await;
    fx.refresh(&anonymous, 1, Mode::Auto).await;
    let v = fx.view("rom:sonic");
    assert_eq!(
        (v.checked, v.total, v.progress),
        (true, 1, ProgressState::Unknown)
    );
}

#[tokio::test]
async fn rate_limits_honour_retry_after_and_otherwise_pause_10_minutes_or_60_seconds() {
    let fx = Fx::new();
    let (limited, _) = store_server_any(
        "HTTP/1.1 429 X\r\nRetry-After: 120\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            .into(),
    )
    .await;
    fx.refresh(&limited, 1, Mode::Auto).await;
    assert_eq!(kind(&fx.view("rom:sonic")), Some(ProblemKind::RateLimited));
    let (good, seen) = server(game_body(1, &[])).await;
    fx.advance(100_000);
    assert!(!fx.refresh(&good, 1, Mode::Manual).await.asked);
    assert!(!fx.refresh(&good, 1, Mode::Session).await.asked);
    fx.advance(21_000);
    assert!(fx.refresh(&good, 1, Mode::Session).await.asked);
    assert_eq!(requests(&seen), 1);
    let fx = Fx::new();
    let (limited, _) =
        store_server_any("HTTP/1.1 429 X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into())
            .await;
    fx.refresh(&limited, 1, Mode::Auto).await;
    fx.advance(61_000);
    assert!(!fx.refresh(&good, 1, Mode::Auto).await.asked);
    assert!(
        fx.refresh(&good, 1, Mode::Manual).await.asked,
        "manual waits 60 s"
    );
    let fx = Fx::new();
    fx.refresh(&limited, 1, Mode::Auto).await;
    fx.advance(10 * MIN + 1_000);
    assert!(
        fx.refresh(&good, 1, Mode::Auto).await.asked,
        "automatic waits 10 minutes"
    );
    let fx = Fx::new();
    let (huge, _) = store_server_any(
        "HTTP/1.1 429 X\r\nRetry-After: 86400\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            .into(),
    )
    .await;
    fx.refresh(&huge, 1, Mode::Auto).await;
    fx.advance(3_600_000 + 1_000);
    assert!(
        fx.refresh(&good, 1, Mode::Auto).await.asked,
        "Retry-After is capped at an hour"
    );
}

#[tokio::test]
async fn repeated_network_failures_back_off_for_automatic_work_only() {
    let fx = Fx::new();
    let offline = "http://127.0.0.1:1";
    assert!(fx.refresh(offline, 1, Mode::Session).await.asked);
    assert_eq!(kind(&fx.view("rom:sonic")), Some(ProblemKind::Network));
    let routes = (2..=5)
        .map(|id| (game_path(id), ok(&game_body(id, &[]), "")))
        .collect();
    let (good, seen) = store_server(routes).await;
    fx.advance(30_000);
    assert!(
        !fx.refresh(&good, 2, Mode::Session).await.asked,
        "one failure waits a minute"
    );
    fx.advance(31_000);
    assert!(fx.refresh(offline, 3, Mode::Session).await.asked);
    fx.advance(61_000);
    assert!(
        !fx.refresh(&good, 2, Mode::Session).await.asked,
        "the second failure waits 2 minutes"
    );
    assert!(
        fx.refresh(&good, 4, Mode::Manual).await.asked,
        "the user can always try"
    );
    assert!(
        fx.refresh(&good, 2, Mode::Session).await.asked,
        "a success ends the backoff"
    );
    assert!(
        !fx.refresh(offline, 1, Mode::Session).await.asked,
        "a failed game waits 10 minutes"
    );
    assert_eq!(requests(&seen), 2);
}
#[tokio::test]
async fn a_rejected_key_stops_automatic_work_until_the_credentials_change() {
    let fx = Fx::new();
    let (rejected, _) = store_server_any(
        "HTTP/1.1 401 X\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}".into(),
    )
    .await;
    fx.refresh(&rejected, 1, Mode::Auto).await;
    assert_eq!(kind(&fx.view("rom:sonic")), Some(ProblemKind::Rejected));
    let (good, seen) = server(game_body(1, &[])).await;
    fx.advance(30 * MIN);
    assert!(!fx.refresh(&good, 1, Mode::Session).await.asked);
    fx.retro().forget_failures();
    assert!(fx.refresh(&good, 1, Mode::Session).await.asked);
    assert_eq!(requests(&seen), 1);
    let (unknown, unknown_seen) =
        store_server_any("HTTP/1.1 404 X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into())
            .await;
    let api = Api::local(&unknown);
    let clock = || fx.now();
    let creds = || fx.creds_now();
    let ctx = RetroCtx {
        db: &fx.db,
        state: fx.retro(),
        api: &api,
        clock: &clock,
        creds: &creds,
    };
    let last = test_connection(&ctx, false).await.unwrap();
    assert!(!last.ok);
    assert_eq!(
        last.message,
        "RetroAchievements does not know this username."
    );
    assert_eq!(kind(&fx.view("rom:sonic")), Some(ProblemKind::UnknownUser));
    assert_eq!(
        retro_db::last_check(&fx.db.lock()).unwrap(),
        Some(last.clone())
    );
    let asked = unknown_seen.lock().unwrap().len();
    let throttled = test_connection(&ctx, false).await.unwrap();
    assert_eq!(
        unknown_seen.lock().unwrap().len(),
        asked,
        "5 s between tests"
    );
    assert!(!throttled.ok);
    test_connection(&ctx, true).await.unwrap();
    assert_eq!(
        unknown_seen.lock().unwrap().len(),
        asked + 1,
        "saving always tests"
    );
}

#[tokio::test]
async fn progress_belongs_to_the_account_it_was_loaded_for() {
    let fx = Fx::new();
    let (base, _) = server(game_body(1, &[(101, true, false)])).await;
    fx.refresh(&base, 1, Mode::Auto).await;
    assert_eq!(fx.view("rom:sonic").unlocked, 1);
    {
        let conn = fx.db.lock();
        let other = retro_db::account_tag(Provider::RetroAchievements, "SomeoneElse");
        retro_db::set_state(&conn, "account", Some(&other)).unwrap();
    }
    let v = fx.view("rom:sonic");
    assert_eq!(
        (v.checked, v.unlocked, v.progress),
        (true, 0, ProgressState::Unknown),
        "checked on read"
    );
    {
        let conn = fx.db.lock();
        let mine = retro_db::account_tag(Provider::RetroAchievements, "player1");
        retro_db::set_state(&conn, "account", Some(&mine)).unwrap();
    }
    assert_eq!(
        fx.view("rom:sonic").unlocked,
        1,
        "names are not case sensitive"
    );
    retro_db::clear_account_data(&fx.db.lock()).unwrap();
    assert_eq!(fx.view("rom:sonic").progress, ProgressState::Unknown);
    assert!(
        fx.view("rom:sonic").checked,
        "definitions are not account data"
    );
}

#[tokio::test]
async fn an_answer_for_a_replaced_account_is_discarded() {
    let fx = Fx::new();
    let (base, _) = server(game_body(1, &[(101, true, false)])).await;
    let api = Api::local(&base);
    let calls = AtomicI64::new(0);
    let clock = || {
        if calls.fetch_add(1, Ordering::SeqCst) == 1 {
            fx.retro().account_changed();
        }
        fx.now()
    };
    let creds = || fx.creds_now();
    let ctx = RetroCtx {
        db: &fx.db,
        state: fx.retro(),
        api: &api,
        clock: &clock,
        creds: &creds,
    };
    let r = refresh_game(&ctx, 1, Mode::Auto).await.unwrap();
    assert!(r.asked && r.notices.is_empty());
    let cache = retro_db::load_cache(&fx.db.lock(), 1).unwrap();
    assert!(cache.definitions.is_some());
    assert_eq!(
        cache.progress, None,
        "the old account's progress is not stored"
    );
}

#[tokio::test]
async fn turning_it_off_stops_every_request_and_keeps_what_was_cached() {
    let fx = Fx::new();
    let (base, seen) = server(game_body(1, &[(101, true, false)])).await;
    fx.refresh(&base, 1, Mode::Auto).await;
    retro_db::set_state(&fx.db.lock(), "enabled", Some("0")).unwrap();
    fx.advance(60 * MIN);
    for mode in [Mode::Auto, Mode::Session, Mode::Manual] {
        assert!(!fx.refresh(&base, 1, mode).await.asked);
    }
    assert!(!fx.overview(&base, Mode::Manual).await);
    assert_eq!(requests(&seen), 1);
    let v = fx.view("rom:sonic");
    assert_eq!((v.unlocked, kind(&v)), (1, Some(ProblemKind::Disabled)));
    assert!(v.problem.unwrap().message.contains("turned off"));
}

#[tokio::test]
async fn offline_the_cached_data_stays_available() {
    let fx = Fx::new();
    let (base, _) = server(game_body(1, &[(101, true, true)])).await;
    fx.refresh(&base, 1, Mode::Auto).await;
    fx.advance(16 * MIN);
    fx.refresh("http://127.0.0.1:1", 1, Mode::Auto).await;
    let v = fx.view("rom:sonic");
    assert_eq!(
        (v.total, v.unlocked, kind(&v)),
        (3, 1, Some(ProblemKind::Network))
    );
    assert_eq!(v.hardcore.unwrap().unlocked, 1);
    assert!(v.problem.unwrap().message.contains("RetroAchievements"));
}

#[tokio::test]
async fn without_credentials_nothing_is_asked() {
    let fx = Fx::new();
    let (base, seen) = server(game_body(1, &[])).await;
    *lock(&fx.creds) = RetroCredentials {
        username: Some(USER.into()),
        key: None,
    };
    assert!(!fx.refresh(&base, 1, Mode::Manual).await.asked);
    *lock(&fx.creds) = RetroCredentials {
        username: None,
        key: Some(KEY.into()),
    };
    assert!(!fx.refresh(&base, 1, Mode::Manual).await.asked);
    assert_eq!(requests(&seen), 0);
    assert!(
        format!(
            "{:?}",
            RetroCredentials {
                username: Some(USER.into()),
                key: Some(KEY.into())
            }
        ) == "RetroCredentials(hidden)"
    );
}

#[tokio::test]
async fn new_unlocks_become_candidates_and_a_later_hardcore_unlock_counts_again() {
    let fx = Fx::new();
    let (first, _) = server(game_body(1, &[(101, true, false)])).await;
    assert!(fx.refresh(&first, 1, Mode::Auto).await.notices.is_empty());
    fx.advance(6_000);
    let (second, _) = server(game_body(1, &[(101, true, true), (102, true, false)])).await;
    let r = fx.refresh(&second, 1, Mode::Manual).await;
    let got: Vec<(&str, bool)> = r
        .notices
        .iter()
        .map(|c| (c.id.as_str(), c.hardcore))
        .collect();
    assert_eq!(got, [("101", true), ("102", false)]);
    assert_eq!(
        r.account,
        Some(retro_db::account_tag(Provider::RetroAchievements, USER)),
        "the fetch's account"
    );
    assert_eq!(r.notices[1].points, Some(10));
    assert_eq!(
        r.notices[1].icon.as_deref(),
        Some("https://media.retroachievements.org/Badge/1020.png")
    );
    fx.advance(6_000);
    assert!(fx
        .refresh(&second, 1, Mode::Manual)
        .await
        .notices
        .is_empty());
}

#[tokio::test]
async fn retro_and_steam_never_share_throttles_rejections_or_generations() {
    let fx = Fx::new();
    let (limited, _) =
        store_server_any("HTTP/1.1 429 X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into())
            .await;
    fx.refresh(&limited, 1, Mode::Auto).await;
    let steam_key = crate::achievements::AppKey {
        provider: Provider::Steam,
        id: "570".into(),
    };
    assert_eq!(fx.state.problem_for(&steam_key, fx.now()), None);
    let steam_gen = fx.state.generation();
    fx.retro().account_changed();
    assert_eq!(fx.state.generation(), steam_gen);
    let retro_gen = fx.retro().generation();
    crate::achievements::credentials_changed(&fx.state, &fx.db.lock(), true).unwrap();
    assert_eq!(fx.retro().generation(), retro_gen);
    assert_ne!(fx.state.generation(), steam_gen);
    let fx = Fx::new();
    let (base, _) = server(game_body(1, &[(101, true, false)])).await;
    fx.refresh(&base, 1, Mode::Auto).await;
    crate::achievements::credentials_changed(&fx.state, &fx.db.lock(), true).unwrap();
    assert_eq!(
        fx.view("rom:sonic").unlocked,
        1,
        "a Steam account change leaves RetroAchievements alone"
    );
}

fn completion_path(offset: usize) -> &'static str {
    leak(format!(
        "/API/API_GetUserCompletionProgress.php?u={USER}&c=500&o={offset}&y={KEY}"
    ))
}

fn recent_path() -> &'static str {
    leak(format!(
        "/API/API_GetUserRecentAchievements.php?u={USER}&m=10080&y={KEY}"
    ))
}

pub(crate) async fn overview_server() -> (String, Seen) {
    store_server(vec![
        (
            completion_path(0),
            ok(r#"{"Count":2,"Total":2,"Results":[{"GameID":1,"Title":"Sonic the Hedgehog","ImageIcon":"/Images/067895.png","ConsoleID":1,"ConsoleName":"Mega Drive","MaxPossible":3,"NumAwarded":3,"NumAwardedHardcore":1,"MostRecentAwardedDate":"2027-01-15T07:00:00+00:00","HighestAwardKind":"completed"},{"GameID":7,"Title":"Elsewhere","ImageIcon":"/Images/1.png","ConsoleID":7,"ConsoleName":"NES","MaxPossible":10,"NumAwarded":2,"NumAwardedHardcore":0,"MostRecentAwardedDate":"2027-01-10T07:00:00+00:00","HighestAwardKind":null}]}"#, ""),
        ),
        (
            recent_path(),
            ok(r#"[{"Date":"2027-01-15 07:00:00","HardcoreMode":0,"AchievementID":103,"Title":"Achievement 103","Description":"Do 103.","BadgeName":"1030","Points":25,"GameTitle":"Sonic the Hedgehog","GameIcon":"/Images/067895.png","GameID":1,"ConsoleName":"Mega Drive"}]"#, ""),
        ),
    ])
    .await
}

#[tokio::test]
async fn the_overview_is_paged_cached_for_15_minutes_and_bound_to_the_account() {
    let fx = Fx::new();
    let (base, seen) = overview_server().await;
    assert!(fx.overview(&base, Mode::Auto).await);
    assert_eq!(requests(&seen), 2);
    assert!(!fx.overview(&base, Mode::Auto).await);
    fx.advance(16 * MIN);
    assert!(fx.overview(&base, Mode::Auto).await);
    assert!(fx.overview(&base, Mode::Manual).await);
    assert_eq!(requests(&seen), 6);
    let account = retro_db::account(&fx.db.lock()).unwrap().unwrap();
    let o = retro_db::load_overview(&fx.db.lock(), &account)
        .unwrap()
        .unwrap();
    assert_eq!((o.games.len(), o.recent.len()), (2, 1));
    assert_eq!(o.fetched_at, fx.now());
    retro_db::clear_account_data(&fx.db.lock()).unwrap();
    assert!(retro_db::load_overview(&fx.db.lock(), &account)
        .unwrap()
        .is_none());
}

#[test]
#[should_panic(expected = "deadlock")]
fn the_fixture_fails_when_credentials_are_read_under_the_database_lock() {
    let fx = Fx::new();
    let _held = fx.db.lock();
    fx.creds_now();
}

#[test]
fn a_failing_overview_is_not_started_again_by_every_dashboard_read() {
    let state = RetroState::default();
    let now = 1_800_000_000_000;
    assert!(state.overview_due(now));
    for later in [0, 1, 500, OVERVIEW_RETRY_MS - 1] {
        assert!(!state.overview_due(now + later));
    }
    assert!(state.overview_due(now + OVERVIEW_RETRY_MS));
    let key = state.epoch();
    state.record_error(
        key,
        OVERVIEW_SCOPE,
        &RetroError::Rejected,
        Mode::Auto,
        now + OVERVIEW_RETRY_MS,
    );
    assert!(!state.overview_due(now + 100 * OVERVIEW_RETRY_MS));
    state.account_changed();
    assert!(state.overview_due(now + 100 * OVERVIEW_RETRY_MS));
}

#[test]
fn page_kicks_are_limited_and_forgotten() {
    let state = RetroState::default();
    assert!(state.page_kick_due("a", 1_000));
    assert!(!state.page_kick_due("a", 1_000 + PAGE_KICK_GAP_MS - 1));
    assert!(state.page_kick_due("b", 1_000 + PAGE_KICK_GAP_MS));
    assert_eq!(lock(&state.page_kicks).len(), 1);
    assert!(state.page_kick_due("a", 1_000 + PAGE_KICK_GAP_MS));
}
