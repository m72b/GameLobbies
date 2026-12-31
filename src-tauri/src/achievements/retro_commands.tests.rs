use super::*;
use crate::accounts::http::tests::{ok, store_server};
use crate::achievements::retro_sync::tests::{game_body, leak, T0};
use crate::achievements::{build_retro_view, AchievementsState, ProgressState, RetroFlags};
use std::sync::Mutex;

const KEY: &str = "WiReKeY0123456789abcdefXYZ";
const USER: &str = "Player1";

#[test]
fn matching_is_only_requested_with_an_account_and_once_at_a_time() {
    let db = Db::memory().unwrap();
    assert!(!ready(&db.lock()));
    crate::db::write_secret(&db.lock(), crate::secrets::RETRO_API_KEY, b"x").unwrap();
    assert!(!ready(&db.lock()), "a key alone is not enough");
    crate::db::write_secret(&db.lock(), crate::secrets::RETRO_USERNAME, b"x").unwrap();
    assert!(ready(&db.lock()));
    retro_db::set_state(&db.lock(), "enabled", Some("0")).unwrap();
    assert!(!ready(&db.lock()), "turned off");
    let state = RetroState::default();
    assert!(request_pass(&state, None));
    assert!(!request_pass(&state, Some("rom:a")), "one worker");
    assert_eq!(
        super::super::lock(&state.priority).as_deref(),
        Some("rom:a")
    );
    assert!(state.worker_dirty.load(Ordering::SeqCst));
    assert!(state.page_kick_due("rom:a", T0));
    assert!(
        !state.page_kick_due("rom:a", T0 + 59_000),
        "a page asks at most once a minute"
    );
    assert!(state.page_kick_due("rom:b", T0 + 59_000));
    assert!(state.page_kick_due("rom:a", T0 + 61_000));
}

fn nes_rom(dir: &std::path::Path) -> std::path::PathBuf {
    let mut bytes = b"NES\x1a\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00".to_vec();
    bytes.extend((0..16_384u32).map(|i| (i % 251) as u8));
    let path = dir.join("Wire Test (USA).nes");
    std::fs::write(&path, bytes).unwrap();
    path
}

#[cfg(windows)]
#[tokio::test]
async fn saving_credentials_scanning_matching_refreshing_and_the_dashboard_work_together() {
    tokio::time::timeout(Duration::from_secs(60), wiring())
        .await
        .expect("the wiring hung");
}

#[cfg(windows)]
async fn wiring() {
    let dir = std::env::temp_dir().join(format!("gl-wire-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let rom = nes_rom(&dir);
    let hashes = crate::romhash::identify(&rom, "nes", &|| false).unwrap();
    assert!(!hashes.is_empty());
    let db = Db::memory().unwrap();
    let state = AchievementsState::default();
    crate::secrets::save_retro_credentials(&db.lock(), &state.retro, USER, KEY).unwrap();
    assert!(ready(&db.lock()));
    let game = match crate::local::game_for_file(&rom, &Default::default()).unwrap() {
        crate::local::LocalFile::Game(g) => g,
        crate::local::LocalFile::NeedsConfirmation(_) => panic!("a ROM needs no confirmation"),
    };
    crate::db::upsert_imported_games(&mut db.lock(), std::slice::from_ref(&game)).unwrap();
    let game_id = crate::db::all_games(&db.lock()).unwrap()[0].id.clone();
    let mut routes: Vec<(&'static str, String)> = Vec::new();
    let mut consoles: Vec<u32> = hashes.iter().map(|h| h.console_id).collect();
    consoles.dedup();
    for (i, console) in consoles.iter().enumerate() {
        let list = if i == 0 {
            format!(
                r#"[{{"Title":"Wire Test","ID":1446,"ConsoleID":{console},"ConsoleName":"NES","NumAchievements":3,"Points":40,"Hashes":["{}"]}}]"#,
                hashes[0].md5
            )
        } else {
            "[]".to_string()
        };
        routes.push((
            leak(format!(
                "/API/API_GetGameList.php?i={console}&h=1&f=1&y={KEY}"
            )),
            ok(&list, ""),
        ));
    }
    routes.push((
        leak(format!(
            "/API/API_GetGameInfoAndUserProgress.php?g=1446&u={USER}&y={KEY}"
        )),
        ok(&game_body(1446, &[(101, true, true)]), ""),
    ));
    routes.push((
        leak(format!("/API/API_GetUserCompletionProgress.php?u={USER}&c=500&o=0&y={KEY}")),
        ok(r#"{"Count":1,"Total":1,"Results":[{"GameID":1446,"Title":"Wire Test","ConsoleID":7,"ConsoleName":"NES","MaxPossible":3,"NumAwarded":1,"NumAwardedHardcore":1}]}"#, ""),
    ));
    routes.push((
        leak(format!(
            "/API/API_GetUserRecentAchievements.php?u={USER}&m=10080&y={KEY}"
        )),
        ok("[]", ""),
    ));
    let (base, seen) = store_server(routes).await;
    let api = Api::local(&base);
    let clock = || T0;
    let creds = || read_creds(&db);
    let busy = || false;
    let events: Mutex<Vec<String>> = Mutex::default();
    let emit = |e: WorkerEvent<'_>| {
        events.lock().unwrap().push(match e {
            WorkerEvent::Status => "status".into(),
            WorkerEvent::Changed(id) => format!("changed {id}"),
        })
    };
    assert!(request_pass(&state.retro, Some(&game_id)));
    let env = WorkerEnv {
        db: &db,
        retro: &state.retro,
        api: &api,
        clock: &clock,
        creds: &creds,
        identify: Arc::new(crate::romhash::identify),
        busy: &busy,
        cancelled: Arc::new(|| false),
        pause: Duration::ZERO,
        emit: &emit,
    };
    run_worker(&env).await;
    assert!(!state.retro.worker_running.load(Ordering::SeqCst));
    let log = events.lock().unwrap().clone();
    assert!(log.contains(&format!("changed {game_id}")), "{log:?}");
    assert_eq!(log.last().map(String::as_str), Some("status"));
    let row = retro_db::load_match(&db.lock(), &game_id).unwrap().unwrap();
    assert_eq!(
        (row.status, row.retro_id),
        (retro_db::MatchStatus::Matched, Some(1446))
    );
    let ctx = RetroCtx {
        db: &db,
        state: &state.retro,
        api: &api,
        clock: &clock,
        creds: &creds,
    };
    let refreshed = retro_sync::refresh_game(&ctx, 1446, Mode::Auto)
        .await
        .unwrap();
    assert!(refreshed.changed);
    assert!(retro_sync::refresh_overview(&ctx, Mode::Auto)
        .await
        .unwrap());
    let flags = super::super::retro_flags(&db.lock()).unwrap();
    assert_eq!(
        flags,
        RetroFlags {
            key_set: true,
            user_set: true,
            enabled: true
        }
    );
    let view = build_retro_view(&db.lock(), &state, &game_id, flags, T0).unwrap();
    assert_eq!(view.providers, [Provider::RetroAchievements]);
    assert_eq!(
        (view.total, view.unlocked, view.progress),
        (3, 1, ProgressState::Recorded)
    );
    assert_eq!(view.hardcore.unwrap().unlocked, 1);
    let board = dashboard::build(&db.lock(), &state, (false, false), flags, T0).unwrap();
    let entry = board
        .games
        .iter()
        .find(|g| g.external_id == "1446")
        .unwrap();
    assert_eq!(entry.game_id.as_deref(), Some(game_id.as_str()));
    assert!(!board.refreshing);
    let log = seen.lock().unwrap().clone();
    assert!(
        log.iter().all(|h| !h.contains(&hashes[0].md5)),
        "no hash leaves the PC"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
