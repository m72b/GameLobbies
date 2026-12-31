use super::*;
use crate::accounts::http::tests::{ok, store_server};
use crate::achievements::lock;
use crate::achievements::retro_sync::tests::{leak, put, rom_game, Fx, KEY};
use crate::achievements::retro_sync::RetroCredentials;
use std::path::PathBuf;
use std::sync::atomic::AtomicUsize;
use std::sync::Mutex;

type Seen = Arc<Mutex<Vec<String>>>;

const HASH_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const HASH_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const HASH_C: &str = "cccccccccccccccccccccccccccccccc";
const HASH_D: &str = "dddddddddddddddddddddddddddddddd";
const HOUR: i64 = 3_600_000;

fn list_path(console: u32) -> &'static str {
    leak(format!(
        "/API/API_GetGameList.php?i={console}&h=1&f=1&y={KEY}"
    ))
}

const LIST: &str = r#"[{"Title":"Sonic the Hedgehog","ID":1,"ConsoleID":1,"ConsoleName":"Mega Drive","ImageIcon":"/Images/067895.png","NumAchievements":23,"Points":300,"Hashes":["AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"]},{"Title":"Streets of Rage","ID":2,"ConsoleID":1,"ConsoleName":"Mega Drive","NumAchievements":10,"Points":100,"Hashes":["bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"]},{"Title":"Streets of Rage (Hack)","ID":3,"ConsoleID":1,"ConsoleName":"Mega Drive","NumAchievements":5,"Points":50,"Hashes":["bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"]},{"Title":"Exact Title","ID":4,"ConsoleID":1,"ConsoleName":"Mega Drive","NumAchievements":1,"Points":1,"Hashes":["dddddddddddddddddddddddddddddddd"]},{"Title":"Sonic the Hedgehog 2","ID":5,"ConsoleID":1,"ConsoleName":"Mega Drive","NumAchievements":30,"Points":400,"Hashes":[]}]"#;

struct Rig {
    fx: Fx,
    dir: PathBuf,
    calls: Arc<AtomicUsize>,
    base: String,
    seen: Seen,
    events: Arc<Mutex<Vec<String>>>,
}

fn temp_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gl-ra-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

impl Rig {
    async fn new(files: &[(&str, &str, &str)]) -> Self {
        let fx = Fx::new();
        let dir = temp_dir();
        {
            let conn = fx.db.lock();
            crate::db::remove_game(&conn, "rom:sonic").unwrap();
            crate::db::remove_game(&conn, "rom:other").unwrap();
            for (id, title, content) in files {
                let path = dir.join(format!("{}.md", id.replace(':', "_")));
                std::fs::write(&path, content).unwrap();
                put(
                    &conn,
                    &rom_game(id, title, &path.to_string_lossy(), "genesis"),
                );
            }
        }
        let (base, seen) = store_server(vec![(list_path(1), ok(LIST, ""))]).await;
        Rig {
            fx,
            dir,
            calls: Arc::default(),
            base,
            seen,
            events: Arc::default(),
        }
    }

    fn path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{}.md", id.replace(':', "_")))
    }

    async fn pass_with(&self, cancelled: Arc<Cancelled>) -> Pass {
        self.pass_full(cancelled, None).await
    }

    async fn pass_full(&self, cancelled: Arc<Cancelled>, first: Option<&str>) -> Pass {
        let api = crate::achievements::retro::Api::local(&self.base);
        let clock = || self.fx.now();
        let creds = || self.fx.creds_now();
        let calls = self.calls.clone();
        let identify: Arc<Identify> = Arc::new(
            move |path: &Path, _system: &str, cancelled: &dyn Fn() -> bool| {
                calls.fetch_add(1, Ordering::SeqCst);
                if cancelled() {
                    return Err(Unhashable::Cancelled);
                }
                let text = std::fs::read_to_string(path).map_err(|_| Unhashable::Unreadable)?;
                let text = text.trim();
                match text.split_once(':') {
                    Some(("fail", "system")) => Err(Unhashable::System),
                    Some(("fail", "damaged")) => Err(Unhashable::Damaged),
                    Some(("fail", "unreadable")) => Err(Unhashable::Unreadable),
                    Some(("c3", hash)) => Ok(vec![RomHash {
                        console_id: 3,
                        md5: hash.into(),
                    }]),
                    Some(("multi", hash)) => Ok(vec![
                        RomHash {
                            console_id: 1,
                            md5: hash.into(),
                        },
                        RomHash {
                            console_id: 1,
                            md5: HASH_B.into(),
                        },
                    ]),
                    _ => Ok(vec![RomHash {
                        console_id: 1,
                        md5: text.chars().take(32).collect(),
                    }]),
                }
            },
        );
        let busy = || false;
        let log = self.events.clone();
        let events = move |e: PassEvent<'_>| {
            let text = match e {
                PassEvent::Started(n) => format!("started {n}"),
                PassEvent::Progress(d, n) => format!("progress {d}/{n}"),
                PassEvent::Decided(id) => format!("decided {id}"),
                PassEvent::Finished => "finished".to_string(),
            };
            log.lock().unwrap().push(text);
        };
        let ctx = MatchCtx {
            retro: RetroCtx {
                db: &self.fx.db,
                state: self.fx.retro(),
                api: &api,
                clock: &clock,
                creds: &creds,
            },
            identify,
            busy: &busy,
            cancelled,
            pause: Duration::ZERO,
            events: &events,
            first: first.map(str::to_string),
        };
        run_pass(&ctx).await.unwrap()
    }

    async fn pass(&self) -> Pass {
        self.pass_with(Arc::new(|| false)).await
    }

    fn row(&self, id: &str) -> Option<MatchRow> {
        retro_db::load_match(&self.fx.db.lock(), id).unwrap()
    }

    fn hashed(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn lists(&self) -> usize {
        self.seen.lock().unwrap().len()
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[tokio::test]
async fn a_known_hash_matches_and_an_unchanged_file_is_not_hashed_again() {
    let rig = Rig::new(&[("rom:a", "Whatever I Called It", HASH_A)]).await;
    let pass = rig.pass().await;
    assert_eq!((pass.hashed, pass.decided), (1, 1));
    assert_eq!(pass.changed, ["rom:a"]);
    let row = rig.row("rom:a").unwrap();
    assert_eq!(
        (row.status, row.by, row.retro_id),
        (MatchStatus::Matched, Some(MatchBy::Hash), Some(1))
    );
    assert_eq!((rig.hashed(), rig.lists()), (1, 1));
    let again = rig.pass().await;
    assert_eq!((again.hashed, again.decided), (0, 0));
    assert_eq!(
        (rig.hashed(), rig.lists()),
        (1, 1),
        "the cached hash and list are reused"
    );
    std::fs::write(rig.path("rom:a"), format!("{HASH_A}\n\n")).unwrap();
    let changed = rig.pass().await;
    assert_eq!(changed.hashed, 1, "a changed file is hashed again");
    assert_eq!(rig.row("rom:a").unwrap().retro_id, Some(1));
}

#[tokio::test]
async fn several_games_for_one_hash_are_ambiguous_with_candidates() {
    let rig = Rig::new(&[
        ("rom:b", "Streets", HASH_B),
        ("rom:m", "Multi", &format!("multi:{HASH_A}")),
    ])
    .await;
    rig.pass().await;
    let row = rig.row("rom:b").unwrap();
    assert_eq!(
        (row.status, row.by, row.retro_id),
        (MatchStatus::Ambiguous, None, None)
    );
    assert_eq!(row.candidates, [2, 3]);
    let multi = rig.row("rom:m").unwrap();
    assert_eq!(multi.candidates, [1, 2, 3], "candidates from every hash");
    assert_eq!(rig.lists(), 1, "one list per console");
    let conn = rig.fx.db.lock();
    let v = crate::achievements::build_retro_view(
        &conn,
        &rig.fx.state,
        "rom:b",
        crate::achievements::RetroFlags {
            key_set: true,
            user_set: true,
            enabled: true,
        },
        rig.fx.now(),
    )
    .unwrap();
    let m = v.retro_match.unwrap();
    let titles: Vec<&str> = m.candidates.iter().map(|g| g.title.as_str()).collect();
    assert_eq!(titles, ["Streets of Rage", "Streets of Rage (Hack)"]);
    assert_eq!(m.candidates[0].console_name, "Mega Drive");
    assert!(v.source.is_none());
}

#[tokio::test]
async fn an_unknown_hash_is_unmatched_even_when_the_title_is_identical() {
    let rig = Rig::new(&[("rom:t", "Exact Title", HASH_C)]).await;
    rig.pass().await;
    let row = rig.row("rom:t").unwrap();
    assert_eq!((row.status, row.retro_id), (MatchStatus::Unmatched, None));
    assert_eq!(row.reason.as_deref(), Some(UNKNOWN_HASH));
    assert_eq!(rig.lists(), 1, "a fresh list is not asked again");
    rig.fx.advance(25 * HOUR);
    retro_db::forget_match(&rig.fx.db.lock(), "rom:t").unwrap();
    rig.pass().await;
    assert_eq!(rig.lists(), 2, "a miss reloads a list older than a day");
    assert_eq!(rig.hashed(), 1);
    assert_eq!(rig.row("rom:t").unwrap().status, MatchStatus::Unmatched);
}

#[tokio::test]
async fn unsupported_and_damaged_files_explain_themselves_and_the_failure_is_cached() {
    let rig = Rig::new(&[
        ("rom:u", "U", "fail:system"),
        ("rom:d", "D", "fail:damaged"),
    ])
    .await;
    rig.pass().await;
    let u = rig.row("rom:u").unwrap();
    assert_eq!(u.status, MatchStatus::Unsupported);
    assert!(u.reason.unwrap().contains("manually"));
    let d = rig.row("rom:d").unwrap();
    assert_eq!(d.status, MatchStatus::Unmatched);
    assert!(d.reason.unwrap().contains("damaged"));
    assert_eq!(rig.lists(), 0, "no list is loaded without a hash");
    retro_db::forget_match(&rig.fx.db.lock(), "rom:u").unwrap();
    rig.pass().await;
    assert_eq!(
        rig.hashed(),
        2,
        "the failure is remembered for the same file"
    );
}

#[tokio::test]
async fn a_choice_or_removal_by_the_user_is_never_overwritten() {
    let rig = Rig::new(&[("rom:a", "A", HASH_A), ("rom:r", "R", HASH_A)]).await;
    retro_db::set_user_match(&rig.fx.db.lock(), "rom:a", Some(9)).unwrap();
    retro_db::set_user_match(&rig.fx.db.lock(), "rom:r", None).unwrap();
    let pass = rig.pass().await;
    assert_eq!((pass.hashed, pass.decided), (0, 0));
    let a = rig.row("rom:a").unwrap();
    assert_eq!(
        (a.status, a.by, a.retro_id),
        (MatchStatus::Matched, Some(MatchBy::User), Some(9))
    );
    assert_eq!(rig.row("rom:r").unwrap().status, MatchStatus::Removed);
    assert!(!retro_db::save_auto_match(
        &rig.fx.db.lock(),
        "rom:a",
        &crate::achievements::retro_sync::tests::matched(1)
    )
    .unwrap());
    assert_eq!(rig.row("rom:a").unwrap().retro_id, Some(9));
    retro_db::forget_match(&rig.fx.db.lock(), "rom:r").unwrap();
    rig.pass().await;
    let r = rig.row("rom:r").unwrap();
    assert_eq!(
        (r.status, r.by, r.retro_id),
        (MatchStatus::Matched, Some(MatchBy::Hash), Some(1)),
        "rematch identifies again"
    );
}

#[tokio::test]
async fn nothing_is_hashed_without_credentials_or_while_turned_off() {
    let rig = Rig::new(&[("rom:a", "A", HASH_A)]).await;
    *lock(&rig.fx.creds) = RetroCredentials {
        username: Some("Player1".into()),
        key: None,
    };
    assert_eq!(rig.pass().await, Pass::default());
    *lock(&rig.fx.creds) = RetroCredentials {
        username: Some("Player1".into()),
        key: Some(KEY.into()),
    };
    retro_db::set_state(&rig.fx.db.lock(), "enabled", Some("0")).unwrap();
    assert_eq!(rig.pass().await, Pass::default());
    assert_eq!((rig.hashed(), rig.lists()), (0, 0));
    assert!(rig.row("rom:a").is_none());
}

#[tokio::test]
async fn a_stopped_pass_leaves_the_game_pending() {
    let rig = Rig::new(&[("rom:a", "A", HASH_A)]).await;
    let pass = rig.pass_with(Arc::new(|| true)).await;
    assert!(pass.stopped);
    assert!(rig.row("rom:a").is_none());
    let pass = rig.pass().await;
    assert_eq!(pass.decided, 1);
}

#[tokio::test]
async fn a_missing_file_gets_a_reason_and_is_checked_again_when_it_appears() {
    let rig = Rig::new(&[("rom:a", "A", HASH_A), ("rom:gone", "Gone", HASH_A)]).await;
    std::fs::remove_file(rig.path("rom:gone")).unwrap();
    rig.pass().await;
    let gone = rig.row("rom:gone").unwrap();
    assert_eq!(
        (gone.status, gone.reason.as_deref()),
        (MatchStatus::Unmatched, Some(NOT_FOUND))
    );
    let log = rig.seen.lock().unwrap().clone();
    assert_eq!(log.len(), 1);
    assert!(!log[0].contains(HASH_A), "hashes are looked up locally");
    assert!(!log[0].contains("rom:a") && !log[0].contains(".md"));
    let again = rig.pass().await;
    assert_eq!(
        (again.hashed, again.decided),
        (0, 0),
        "nothing new, nothing to do"
    );
    std::fs::write(rig.path("rom:gone"), HASH_A).unwrap();
    let back = rig.pass().await;
    assert_eq!((back.hashed, back.decided), (1, 1));
    assert_eq!(rig.row("rom:gone").unwrap().retro_id, Some(1));
}

#[tokio::test]
async fn a_launch_entry_that_is_not_a_file_is_unsupported_with_a_reason() {
    let rig = Rig::new(&[]).await;
    let mut game = rom_game(
        "launcher:x:1",
        "Folder Game",
        &rig.dir.to_string_lossy(),
        "genesis",
    );
    game.routes[0].source_id = "launcher:x".into();
    put(&rig.fx.db.lock(), &game);
    rig.pass().await;
    let row = rig.row("launcher:x:1").unwrap();
    assert_eq!(
        (row.status, row.reason.as_deref()),
        (MatchStatus::Unsupported, Some(NOT_A_FILE))
    );
    assert_eq!(rig.hashed(), 0);
    assert!(!game_needs_work(&rig.fx.db, "launcher:x:1").unwrap());
}

#[tokio::test]
async fn each_game_is_announced_when_decided_and_the_open_page_goes_first() {
    let rig = Rig::new(&[
        ("rom:a", "A", HASH_A),
        ("rom:b", "B", HASH_B),
        ("rom:t", "T", HASH_C),
    ])
    .await;
    rig.pass_full(Arc::new(|| false), Some("rom:t")).await;
    let log = rig.events.lock().unwrap().clone();
    assert_eq!(log.first().map(String::as_str), Some("started 3"));
    assert_eq!(log.get(1).map(String::as_str), Some("decided rom:t"));
    assert_eq!(log.iter().filter(|e| e.starts_with("decided")).count(), 3);
    assert_eq!(log.last().map(String::as_str), Some("finished"));
    assert!(
        log.iter().filter(|e| e.starts_with("progress")).count() <= 2,
        "at most once a second: {log:?}"
    );
    rig.events.lock().unwrap().clear();
    std::fs::write(rig.path("rom:b"), format!("{HASH_B}\n")).unwrap();
    rig.pass().await;
    let log = rig.events.lock().unwrap().clone();
    assert_eq!(log[0], "started 1", "only games that need work are counted");
}

#[tokio::test]
async fn unreadable_files_and_failed_reads_are_never_cached() {
    let rig = Rig::new(&[("rom:u", "U", "fail:unreadable")]).await;
    rig.pass().await;
    let row = rig.row("rom:u").unwrap();
    assert_eq!(
        row.reason.as_deref(),
        Some(reason_for(Unhashable::Unreadable))
    );
    let stamp = stamp_of(&rig.path("rom:u")).unwrap();
    let key = crate::localscan::path_key(&rig.path("rom:u").to_string_lossy()).unwrap();
    assert_eq!(
        retro_db::cached_hash(&rig.fx.db.lock(), &key, stamp, "genesis").unwrap(),
        None
    );
    std::fs::write(rig.path("rom:u"), "fail:unreadable").unwrap();
    rig.pass().await;
    assert_eq!(rig.hashed(), 2, "an unreadable file is tried again");
    assert!(game_needs_work(&rig.fx.db, "rom:u").unwrap());
}

#[tokio::test]
async fn rematch_forgets_the_hash_and_a_complete_pass_drops_hashes_of_removed_games() {
    let rig = Rig::new(&[("rom:a", "A", HASH_A), ("rom:b", "B", HASH_B)]).await;
    rig.pass().await;
    assert_eq!(rig.hashed(), 2);
    crate::achievements::retro_commands::forget_for_rematch(&rig.fx.db, "rom:a").unwrap();
    rig.pass().await;
    assert_eq!(rig.hashed(), 3, "a rematch hashes the file again");
    let key = crate::localscan::path_key(&rig.path("rom:b").to_string_lossy()).unwrap();
    crate::db::remove_game(&rig.fx.db.lock(), "rom:b").unwrap();
    rig.pass().await;
    let left: i64 = rig
        .fx
        .db
        .lock()
        .query_row(
            "SELECT COUNT(*) FROM retro_rom_hash WHERE pathKey=?",
            [&key],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(left, 0);
    assert!(crate::achievements::retro_commands::forget_for_rematch(&rig.fx.db, "nope").is_err());
}

#[tokio::test]
async fn a_list_failure_skips_only_that_consoles_games() {
    let rig = Rig::new(&[
        ("rom:a", "A", HASH_A),
        ("rom:z", "Z", &format!("c3:{HASH_C}")),
        ("rom:y", "Y", &format!("c3:{HASH_D}")),
    ])
    .await;
    let pass = rig.pass().await;
    assert!(!pass.stopped);
    assert_eq!(pass.skipped, 2);
    assert_eq!(rig.row("rom:a").unwrap().retro_id, Some(1));
    assert!(
        rig.row("rom:z").is_none() && rig.row("rom:y").is_none(),
        "they stay pending"
    );
    assert_eq!(rig.lists(), 2, "the failed console is asked once in a pass");
    let again = rig.pass().await;
    assert_eq!(again.skipped, 2);
    assert_eq!(
        rig.lists(),
        2,
        "a failed list is not asked again for 10 minutes"
    );
}

#[tokio::test]
async fn a_rate_limit_stops_the_pass() {
    let mut rig = Rig::new(&[("rom:a", "A", HASH_A), ("rom:b", "B", HASH_B)]).await;
    let (limited, _) = crate::accounts::http::tests::store_server_any(
        "HTTP/1.1 429 X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into(),
    )
    .await;
    rig.base = limited;
    let pass = rig.pass().await;
    assert!(pass.stopped);
    assert_eq!(pass.decided, 0);
}

#[tokio::test]
async fn search_does_not_retry_a_failed_list_for_a_minute_and_explains_an_empty_cache() {
    let rig = Rig::new(&[("rom:a", "A", HASH_A)]).await;
    let (down, seen) = crate::accounts::http::tests::store_server_any(
        "HTTP/1.1 503 X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into(),
    )
    .await;
    let api = crate::achievements::retro::Api::local(&down);
    let clock = || rig.fx.now();
    let creds = || rig.fx.creds_now();
    let ctx = RetroCtx {
        db: &rig.fx.db,
        state: rig.fx.retro(),
        api: &api,
        clock: &clock,
        creds: &creds,
    };
    let e = search(&ctx, "rom:a", "sonic")
        .await
        .unwrap_err()
        .to_string();
    assert_eq!(e, LISTS_UNAVAILABLE);
    let asked = seen.lock().unwrap().len();
    assert!(asked >= 1);
    rig.fx.advance(10_000);
    assert!(search(&ctx, "rom:a", "sonic").await.is_err());
    assert_eq!(
        seen.lock().unwrap().len(),
        asked,
        "no retry within a minute"
    );
    rig.fx.advance(61_000);
    let _ = search(&ctx, "rom:a", "sonic").await;
    assert!(seen.lock().unwrap().len() > asked);
}

#[tokio::test]
async fn search_ranks_cached_titles_and_ignores_rom_name_tags() {
    let rig = Rig::new(&[("rom:a", "Sonic the Hedgehog (USA, Europe) [!]", HASH_C)]).await;
    rig.pass().await;
    let api = crate::achievements::retro::Api::local(&rig.base);
    let clock = || rig.fx.now();
    let creds = || rig.fx.creds_now();
    let ctx = RetroCtx {
        db: &rig.fx.db,
        state: rig.fx.retro(),
        api: &api,
        clock: &clock,
        creds: &creds,
    };
    let found = search(&ctx, "rom:a", "Sonic the Hedgehog (USA, Europe) [!]")
        .await
        .unwrap();
    let ids: Vec<u32> = found.iter().map(|g| g.id).collect();
    assert_eq!(ids, [1, 5]);
    assert_eq!(
        found[0].icon.as_deref(),
        Some("https://media.retroachievements.org/Images/067895.png")
    );
    assert_eq!((found[0].achievements, found[0].points), (23, 300));
    let rage: Vec<u32> = search(&ctx, "rom:a", "streets")
        .await
        .unwrap()
        .iter()
        .map(|g| g.id)
        .collect();
    assert_eq!(rage, [2, 3]);
    assert!(search(&ctx, "rom:a", "   ").await.unwrap().is_empty());
    assert!(search(&ctx, "nope", "sonic").await.is_err());
    assert_eq!(
        rig.row("rom:a").unwrap().status,
        MatchStatus::Unmatched,
        "searching never matches"
    );
}

#[test]
fn rom_routes_and_launcher_routes_with_a_system_can_be_identified() {
    let rom = rom_game("rom:x", "X", r"C:\Roms\x.nes", "nes");
    assert!(rom_route(&rom).is_some());
    let mut pc = rom.clone();
    pc.routes[0].source_id = "local".into();
    assert!(rom_route(&pc).is_none());
    assert_eq!(system_of(&rom).as_deref(), Some("nes"));
}
