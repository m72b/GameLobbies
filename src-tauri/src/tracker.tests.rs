use super::*;
use crate::types::GameRoute;

fn n(path: &str) -> String {
    normalize_path(path).unwrap()
}

fn guard() -> PathGuard {
    PathGuard {
        system: [
            r"C:\Windows",
            r"C:\Program Files",
            r"C:\Program Files (x86)",
            r"C:\ProgramData",
            r"C:\Users\me",
            r"C:\Users\me\AppData\Local",
            r"C:\Users\me\AppData\Roaming",
            r"C:\Users\me\AppData\Local\Programs",
        ]
        .map(n)
        .to_vec(),
        forbidden: vec![n(r"C:\Windows")],
        launchers: vec![
            launcher(r"C:\Program Files (x86)\Steam", &["steamapps\\common"]),
            launcher(r"D:\SteamLibrary", &["steamapps\\common"]),
            launcher(r"C:\Program Files (x86)\Epic Games\Launcher", &[]),
            launcher(r"C:\Program Files (x86)\GOG Galaxy", &["games"]),
            launcher(r"C:\Program Files\Electronic Arts\EA Desktop", &[]),
            launcher(
                r"C:\Program Files (x86)\Ubisoft\Ubisoft Game Launcher",
                &["games"],
            ),
            launcher(r"C:\Program Files (x86)\Battle.net", &[]),
        ],
        self_exe: Some(n(r"C:\Users\me\AppData\Local\GameLobbies\GameLobbies.exe")),
    }
}

#[test]
fn normalizes_windows_paths() {
    assert_eq!(n(r"C:\Games\Foo\"), r"c:\games\foo");
    assert_eq!(n("c:/Games//Foo/./bin/../x.EXE"), r"c:\games\foo\x.exe");
    assert_eq!(n(r"\\?\C:\Games\Foo"), r"c:\games\foo");
    assert_eq!(n(r"\\?\UNC\nas\share\Games\Foo"), r"\\nas\share\games\foo");
    assert_eq!(n(r"C:\"), r"c:\");
    assert_eq!(n(r"C:\.."), r"c:\");
    assert_eq!(n(r"C:\Games\Foo. \x"), r"c:\games\foo\x");
    assert_eq!(normalize_path(r"Games\Foo"), None);
    assert_eq!(normalize_path("C:"), None);
    assert_eq!(normalize_path(r"\\nas"), None);
    assert_eq!(normalize_path(""), None);
    assert!(is_within(r"c:\games\foo", r"c:\games\foo\x.exe"));
    assert!(is_within(r"c:\", r"c:\games"));
    assert!(!is_within(r"c:\games\foo", r"c:\games\foobar\x.exe"));
    assert!(!is_within(r"c:\games\foo\x", r"c:\games\foo"));
}

#[test]
fn rejects_roots_generic_system_and_launcher_folders() {
    let g = guard();
    for bad in [
        r"C:\",
        r"D:\",
        r"\\nas\share",
        r"C:\Program Files",
        r"C:\Program Files (x86)",
        r"C:\Users",
        r"C:\Users\me",
        r"C:\Users\me\AppData\Local",
        r"C:\Users\me\AppData\Local\Programs",
        r"C:\Windows",
        r"C:\Windows\System32\SomeTool",
        r"C:\Program Files (x86)\Steam",
        r"C:\Program Files (x86)\Steam\steamapps",
        r"C:\Program Files (x86)\Steam\steamapps\common",
        r"C:\Program Files (x86)\Steam\bin",
        r"D:\SteamLibrary",
        r"D:\SteamLibrary\steamapps\common",
        r"E:\SteamLibrary\steamapps\common",
        r"C:\Program Files (x86)\Epic Games",
        r"C:\Program Files (x86)\Epic Games\Launcher",
        r"C:\Program Files (x86)\Epic Games\Launcher\Portal\Binaries",
        r"C:\Program Files (x86)\GOG Galaxy",
        r"C:\Program Files (x86)\GOG Galaxy\Games",
        r"C:\Program Files\Electronic Arts\EA Desktop",
        r"C:\Program Files\Electronic Arts",
        r"C:\Program Files (x86)\Ubisoft\Ubisoft Game Launcher",
        r"C:\Program Files (x86)\Ubisoft\Ubisoft Game Launcher\games",
        r"C:\Program Files (x86)\Battle.net",
        r"D:\Games",
        r"D:\XboxGames",
        r"C:\GOG Games",
    ] {
        assert!(!g.allows_install_path(&n(bad)), "{bad} should be rejected");
    }
    for good in [
        r"C:\Program Files (x86)\Steam\steamapps\common\Portal 2",
        r"D:\SteamLibrary\steamapps\common\Hades",
        r"C:\Program Files\Epic Games\Fortnite",
        r"C:\Program Files (x86)\GOG Galaxy\Games\Witcher 3",
        r"C:\GOG Games\Cyberpunk 2077",
        r"C:\Program Files (x86)\Ubisoft\Ubisoft Game Launcher\games\Anno 1800",
        r"C:\Program Files (x86)\Overwatch",
        r"C:\Program Files\EA Games\Battlefield 2042",
        r"D:\Cyberpunk 2077",
        r"C:\XboxGames\Halo Infinite\Content",
        r"C:\Users\me\AppData\Roaming\itch\apps\celeste",
    ] {
        assert!(g.allows_install_path(&n(good)), "{good} should be allowed");
    }
}

#[test]
fn helper_executables_are_ignored() {
    for helper in [
        r"c:\games\foo\unitycrashhandler64.exe",
        r"c:\games\foo\unins000.exe",
        r"c:\games\foo\uninstall.exe",
        r"c:\games\foo\setup.exe",
        r"c:\games\foo\installer.exe",
        r"c:\games\foo\vc_redist.x64.exe",
        r"c:\games\foo\_commonredist\vcredist\2019\vc_redist.x64.exe",
        r"c:\games\foo\_commonredist\directx\jun2010\dxsetup.exe",
        r"c:\games\foo\easyanticheat\easyanticheat_eos_setup.exe",
        r"c:\games\foo\battleye\beservice_x64.exe",
        r"c:\games\foo\engine\binaries\win64\crashreportclient.exe",
        r"c:\games\foo\crashpad_handler.exe",
        r"c:\games\foo\ue4prereqsetup_x64.exe",
        r"c:\games\foo\__installer\touchup.exe",
    ] {
        assert!(is_helper_executable(helper), "{helper} is a helper");
    }
    for game in [
        r"c:\games\foo\foo.exe",
        r"c:\games\foo\bin\x64\game.exe",
        r"c:\games\foo\start_protected_game.exe",
        r"c:\games\foo\launcher.exe",
    ] {
        assert!(!is_helper_executable(game), "{game} is a game");
    }
}

fn game(id: &str, paths: &[&str]) -> Game {
    Game {
        id: id.into(),
        title: id.into(),
        store: "Custom".into(),
        routes: paths
            .iter()
            .map(|p| GameRoute {
                source_id: "custom".into(),
                store: "Custom".into(),
                launch_target: "x".into(),
                install_path: Some(p.to_string()),
                installed: Some(true),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }
}

#[test]
fn attributes_processes_to_the_most_specific_install_folder() {
    let g = guard();
    let mut uninstalled = game("old", &[r"E:\Old Game"]);
    uninstalled.routes[0].installed = Some(false);
    let targets = Targets::build(
        &[
            game("outer", &[r"D:\Games\Collection"]),
            game("inner", &[r"D:\Games\Collection\Episode 2\"]),
            game(
                "generic",
                &[r"C:\Program Files (x86)\Steam\steamapps\common"],
            ),
            game("root", &[r"D:\"]),
            game("lobby", &[r"C:\Users\me\AppData\Local\GameLobbies"]),
            uninstalled,
        ],
        &g,
        &[],
    );
    assert!(targets.has_game("outer") && targets.has_game("inner"));
    assert!(!targets.has_game("generic") && !targets.has_game("root"));
    assert!(!targets.has_game("old"));
    let processes = procs(&[
        r"D:\Games\Collection\Episode 2\ep2.exe",
        r"D:\Games\Collection\launcher.exe",
        r"C:\Program Files (x86)\Steam\steamapps\common\Other\other.exe",
        r"D:\Games\CollectionX\nope.exe",
        r"C:\Users\me\AppData\Local\GameLobbies\GameLobbies.exe",
        r"D:\random.exe",
    ]);
    let found = targets.attribute(&processes, &g, &all_pids(&processes));
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(found["inner"], r"D:\Games\Collection\Episode 2\ep2.exe");
    assert_eq!(found["outer"], r"D:\Games\Collection\launcher.exe");
    let helpers = procs(&[r"D:\Games\Collection\UnityCrashHandler64.exe"]);
    assert!(targets.candidates(&helpers, &g).is_empty());
    assert!(targets
        .attribute(&helpers, &g, &all_pids(&helpers))
        .is_empty());
    assert!(targets.has_game("lobby") && !found.contains_key("lobby"));
}

const T0: i64 = 1_700_000_000_000;

fn on() -> Policy {
    Policy {
        detect_external: true,
        ..Default::default()
    }
}

fn off() -> Policy {
    Policy::default()
}

fn procs(paths: &[&str]) -> Vec<ProcessInfo> {
    paths
        .iter()
        .enumerate()
        .map(|(i, p)| ProcessInfo {
            path: p.to_string(),
            pid: 100 + i as u32,
        })
        .collect()
}

fn all_pids(processes: &[ProcessInfo]) -> HashSet<u32> {
    processes.iter().map(|p| p.pid).collect()
}

fn seen(ids: &[&str]) -> HashMap<String, String> {
    ids.iter()
        .map(|id| (id.to_string(), format!(r"C:\Games\{id}\{id}.exe")))
        .collect()
}

fn saves(tick: &Tick) -> Vec<(i64, i64, Option<i64>)> {
    tick.effects
        .iter()
        .filter_map(|e| match e {
            Effect::Save {
                seconds,
                credit,
                session_id,
                ..
            } => Some((*seconds, *credit, *session_id)),
            _ => None,
        })
        .collect()
}

#[test]
fn detected_session_accumulates_and_closes_after_the_grace_period() {
    let mut s = Sessions::default();
    let t = s.tick(T0, &seen(&["a"]), &on());
    assert!(t.running_changed && t.effects.is_empty());
    let snap = s.snapshot(T0);
    assert_eq!(snap.len(), 1);
    assert_eq!(
        (snap[0].state, snap[0].source, snap[0].started_at),
        (RunState::Running, Source::Detected, T0)
    );
    assert_eq!(snap[0].exe.as_deref(), Some(r"C:\Games\a\a.exe"));
    assert!(s.tick(T0 + 5_000, &seen(&["a"]), &on()).effects.is_empty());
    let t = s.tick(T0 + 10_000, &seen(&["a"]), &on());
    assert_eq!(saves(&t), [(10, 10, None)]);
    assert!(t.library_changed);
    s.set_session_id("a", T0, 7);
    let t = s.tick(T0 + 15_000, &seen(&["a"]), &on());
    assert_eq!(saves(&t), [(15, 5, Some(7))]);
    assert!(!t.running_changed && !t.library_changed);
    let t = s.tick(T0 + 40_000, &seen(&["a"]), &on());
    assert_eq!(saves(&t), [(40, 25, Some(7))]);
    assert!(!t.running_changed && !t.library_changed);
    let t = s.tick(T0 + 61_000, &seen(&["a"]), &on());
    assert_eq!(saves(&t), [(61, 21, Some(7))]);
    assert!(t.running_changed && t.library_changed);
    let t = s.tick(T0 + 80_000, &seen(&[]), &on());
    assert!(t.effects.is_empty() && !t.running_changed);
    assert_eq!(s.snapshot(T0 + 80_000).len(), 1);
    let t = s.tick(T0 + 95_000, &seen(&[]), &on());
    assert_eq!(
        t.effects,
        [Effect::Close {
            session_id: 7,
            ended_at: T0 + 61_000,
            seconds: 61
        }]
    );
    assert!(t.running_changed && s.is_empty());
}

#[test]
fn only_processes_with_a_play_window_count() {
    let g = guard();
    let targets = Targets::build(
        &[
            game(
                "wallpaper",
                &[r"M:\SteamLibrary\steamapps\common\wallpaper_engine"],
            ),
            game(
                "service",
                &[r"C:\Program Files\WindowsApps\OneGameLauncher_2.2.9.0_x64"],
            ),
            game("game", &[r"D:\Games\Hades"]),
        ],
        &g,
        &[],
    );
    let processes = procs(&[
        r"M:\SteamLibrary\steamapps\common\wallpaper_engine\bin\webwallpaper64.exe",
        r"C:\Program Files\WindowsApps\OneGameLauncher_2.2.9.0_x64\Service\OneGameLauncherService.exe",
        r"D:\Games\Hades\Hades.exe",
        r"D:\Games\Hades\x64\Hades.exe",
    ]);
    assert_eq!(targets.candidates(&processes, &g).len(), 4);
    let found = targets.attribute(&processes, &g, &HashSet::from([103]));
    assert_eq!(found.len(), 1);
    assert_eq!(found["game"], r"D:\Games\Hades\x64\Hades.exe");
    assert!(targets
        .attribute(&processes, &g, &HashSet::new())
        .is_empty());
}

#[test]
fn turning_detection_off_closes_detected_sessions_at_once() {
    let mut s = Sessions::default();
    s.launch("launched", T0);
    s.tick(T0, &seen(&["launched", "external"]), &on());
    s.tick(T0 + 12_000, &seen(&["launched", "external"]), &on());
    s.set_session_id("launched", T0, 1);
    s.set_session_id("external", T0, 2);
    let t = s.tick(T0 + 14_000, &seen(&["launched", "external"]), &off());
    assert!(t.running_changed && t.library_changed);
    assert!(t.effects.contains(&Effect::Close {
        session_id: 2,
        ended_at: T0 + 12_000,
        seconds: 12
    }));
    let snap = s.snapshot(T0 + 14_000);
    assert_eq!(snap.len(), 1);
    assert_eq!(
        (snap[0].game_id.as_str(), snap[0].source),
        ("launched", Source::Launch)
    );
    s.tick(T0 + 20_000, &seen(&["launched", "external"]), &off());
    assert_eq!(s.snapshot(T0 + 20_000).len(), 1);
    let t = s.stop_all();
    assert_eq!(
        t.effects,
        [Effect::Close {
            session_id: 1,
            ended_at: T0 + 20_000,
            seconds: 20
        }]
    );
    assert!(t.running_changed && s.is_empty());
}

#[test]
fn excluded_games_are_never_tracked_and_running_ones_close() {
    let excluded = |ids: &[&str]| Policy {
        detect_external: true,
        excluded: ids.iter().map(|s| s.to_string()).collect(),
    };
    let mut s = Sessions::default();
    let t = s.tick(T0, &seen(&["a", "b"]), &excluded(&["b"]));
    assert!(t.running_changed);
    assert_eq!(s.snapshot(T0).len(), 1);
    s.tick(T0 + 10_000, &seen(&["a", "b"]), &excluded(&["b"]));
    s.set_session_id("a", T0, 5);
    let t = s.tick(T0 + 15_000, &seen(&["a", "b"]), &excluded(&["a", "b"]));
    assert_eq!(
        t.effects,
        [Effect::Close {
            session_id: 5,
            ended_at: T0 + 10_000,
            seconds: 10
        }]
    );
    assert!(s.is_empty());
    s.launch("a", T0 + 16_000);
    s.tick(T0 + 20_000, &seen(&["a"]), &excluded(&["a"]));
    assert!(s.is_empty());
    let settings = Settings {
        tracking_excluded_game_ids: vec!["a".into()],
        ..Settings::default()
    };
    let policy = Policy::from_settings(&settings);
    assert!(policy.detect_external);
    assert!(!policy.allows("a", Source::Launch));
    assert!(policy.allows("b", Source::Detected));
    assert!(!Policy::default().allows("b", Source::Detected));
    assert!(Policy::default().allows("b", Source::Launch));
}

#[test]
fn short_sessions_are_dropped() {
    let mut s = Sessions::default();
    s.tick(T0, &seen(&["a"]), &on());
    s.tick(T0 + 5_000, &seen(&["a"]), &on());
    assert!(s.tick(T0 + 20_000, &seen(&[]), &on()).effects.is_empty());
    let t = s.tick(T0 + 40_000, &seen(&[]), &on());
    assert!(t.effects.is_empty() && t.running_changed && !t.library_changed);
    assert!(s.is_empty());
}

#[test]
fn ended_lists_games_whose_stored_session_stopped() {
    let mut s = Sessions::default();
    s.tick(T0, &seen(&["a", "b", "short"]), &on());
    s.tick(T0 + 12_000, &seen(&["a", "b"]), &on());
    s.set_session_id("a", T0, 1);
    s.set_session_id("b", T0, 2);
    assert!(s
        .tick(T0 + 14_000, &seen(&["a", "b"]), &on())
        .ended
        .is_empty());
    assert!(s.tick(T0 + 20_000, &seen(&[]), &on()).ended.is_empty());
    s.tick(T0 + 22_000, &seen(&["a"]), &on());
    let t = s.tick(T0 + 50_000, &seen(&["a"]), &on());
    assert_eq!(t.ended, ["b"]);
    let t = s.stop_all();
    assert!(!t.effects.is_empty() && t.ended.is_empty());

    let mut s = Sessions::default();
    s.tick(T0, &seen(&["a", "c"]), &on());
    s.tick(T0 + 12_000, &seen(&["a", "c"]), &on());
    s.set_session_id("a", T0, 1);
    s.set_session_id("c", T0, 3);
    let excluded = Policy {
        detect_external: true,
        excluded: HashSet::from(["a".to_string()]),
    };
    let t = s.tick(T0 + 14_000, &seen(&["a", "c"]), &excluded);
    assert!(!t.effects.is_empty() && t.ended.is_empty());
    let mut s = Sessions::default();
    s.tick(T0, &seen(&["a", "c"]), &on());
    s.tick(T0 + 12_000, &seen(&["a", "c"]), &on());
    s.set_session_id("c", T0, 3);
    let t = s.merge("a", "c");
    assert!(!t.effects.is_empty() && t.ended.is_empty());

    let mut s = Sessions::default();
    s.tick(T0, &seen(&["a"]), &on());
    s.tick(T0 + 12_000, &seen(&["a"]), &on());
    s.set_session_id("a", T0, 1);
    let t = s.tick(T0 + 12_000 + EXIT_GRACE_MS + 1, &seen(&["a"]), &on());
    assert_eq!(t.ended, ["a"]);
}

#[test]
fn a_returning_process_within_the_grace_period_continues_the_session() {
    let mut s = Sessions::default();
    s.tick(T0, &seen(&["a"]), &on());
    s.tick(T0 + 20_000, &seen(&["a"]), &on());
    s.set_session_id("a", T0, 1);
    s.tick(T0 + 40_000, &seen(&[]), &on());
    let t = s.tick(T0 + 45_000, &seen(&["a"]), &on());
    assert_eq!(saves(&t), [(45, 25, Some(1))]);
    let t = s.tick(T0 + 200_000, &seen(&["a"]), &on());
    assert_eq!(
        t.effects,
        [Effect::Close {
            session_id: 1,
            ended_at: T0 + 45_000,
            seconds: 45
        }]
    );
    assert_eq!(s.snapshot(T0 + 200_000)[0].started_at, T0 + 200_000);
}

#[test]
fn launches_wait_for_the_process_and_time_out() {
    let mut s = Sessions::default();
    s.launch("a", T0);
    let snap = s.snapshot(T0 + 1_000);
    assert_eq!(
        (snap[0].state, snap[0].source, snap[0].exe.clone()),
        (RunState::Launching, Source::Launch, None)
    );
    let t = s.tick(T0 + 5_000, &seen(&["b"]), &off());
    assert!(t.running_changed, "the launch itself is announced");
    assert_eq!(s.snapshot(T0).len(), 1);
    let t = s.tick(T0 + 60_000, &seen(&["a"]), &off());
    assert_eq!(
        t.effects,
        [Effect::MarkPlayed {
            game_id: "a".into(),
            at: T0 + 60_000
        }]
    );
    assert_eq!(s.snapshot(T0 + 60_000)[0].state, RunState::Running);
    let t = s.tick(T0 + 70_000, &seen(&["a"]), &off());
    assert!(matches!(
        t.effects[0],
        Effect::Save {
            source: Source::Launch,
            ..
        }
    ));

    let mut s = Sessions::default();
    s.launch("slow", T0);
    assert!(s.tick(T0, &seen(&[]), &off()).running_changed);
    assert!(
        !s.tick(T0 + START_TIMEOUT_MS, &seen(&[]), &off())
            .running_changed
    );
    assert!(!s.is_empty());
    let t = s.tick(T0 + START_TIMEOUT_MS + 1, &seen(&[]), &off());
    assert!(t.running_changed && t.effects.is_empty() && s.is_empty());
}

#[test]
fn stopping_merging_and_resetting() {
    let mut s = Sessions::default();
    s.tick(T0, &seen(&["a", "b"]), &on());
    s.tick(T0 + 10_000, &seen(&["a", "b"]), &on());
    s.set_session_id("a", T0, 1);
    s.set_session_id("b", T0, 2);
    let t = s.merge("a", "b");
    assert_eq!(
        t.effects,
        [Effect::Close {
            session_id: 2,
            ended_at: T0 + 10_000,
            seconds: 10
        }]
    );
    assert!(s.merge("c", "a").effects.is_empty());
    let t = s.tick(T0 + 15_000, &seen(&["c"]), &on());
    assert_eq!(saves(&t), [(15, 5, Some(1))]);
    s.reset(T0 + 20_000);
    let t = s.tick(T0 + 30_000, &seen(&["c"]), &on());
    assert_eq!(saves(&t), [(10, 10, None)]);
    s.set_session_id("c", T0 + 20_000, 3);
    let t = s.stop_all();
    assert_eq!(
        t.effects,
        [Effect::Close {
            session_id: 3,
            ended_at: T0 + 30_000,
            seconds: 10
        }]
    );
    assert!(s.is_empty());
    s.launch("d", T0);
    s.forget("d");
    assert!(s.is_empty());
}

#[test]
fn effects_are_written_to_the_database() {
    let db = Db::memory().unwrap();
    let conn = db.lock();
    db::save_game(
        &conn,
        &crate::types::GamePatch::from(&game("a", &[r"D:\A"])),
    )
    .unwrap();
    let mut s = Sessions::default();
    s.tick(T0, &seen(&["a", "ghost"]), &on());
    let t = s.tick(T0 + 12_000, &seen(&["a", "ghost"]), &on());
    apply(&conn, &mut s, t.effects);
    let t = s.tick(T0 + 20_000, &seen(&["a", "ghost"]), &on());
    apply(&conn, &mut s, t.effects);
    let rows = db::play_sessions(&conn, "a", 10).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (rows[0].seconds, rows[0].ended_at, rows[0].source.as_str()),
        (20, None, "detected")
    );
    let g = db::get_game(&conn, "a").unwrap().unwrap();
    assert_eq!((g.playtime_seconds, g.last_played), (Some(20), Some(T0)));
    assert!(db::play_sessions(&conn, "ghost", 10).unwrap().is_empty());
    s.tick(T0 + 40_000, &seen(&[]), &on());
    let t = s.tick(T0 + 60_000, &seen(&[]), &on());
    apply(&conn, &mut s, t.effects);
    let rows = db::play_sessions(&conn, "a", 10).unwrap();
    assert_eq!((rows[0].seconds, rows[0].ended_at), (20, Some(T0 + 20_000)));
}

#[test]
fn running_games_serialize_for_the_renderer() {
    let mut s = Sessions::default();
    s.launch("a", T0);
    s.tick(T0, &seen(&["b"]), &on());
    let json = serde_json::to_value(s.snapshot(T0 + 3_000)).unwrap();
    assert_eq!(
        json,
        serde_json::json!([
            { "gameId": "a", "state": "launching", "startedAt": T0, "sessionSeconds": 0, "source": "launch" },
            { "gameId": "b", "state": "running", "startedAt": T0, "sessionSeconds": 3, "source": "detected", "exe": r"C:\Games\b\b.exe" }
        ])
    );
}

#[test]
fn rom_routes_and_emulator_folders_are_never_detection_targets() {
    let g = guard();
    let mut rom = game("rom", &[r"D:\Roms\GBA"]);
    rom.routes[0].source_id = "rom".into();
    let mut assigned = game("assigned", &[r"D:\Roms\SNES"]);
    assigned.routes[0].emulator_id = Some("emu".into());
    let targets = Targets::build(
        &[
            rom,
            assigned,
            game("inside-emu-root", &[r"E:\Emulators\Dolphin"]),
            game("emu-folder", &[r"F:\Tools\mGBA"]),
            game("pc", &[r"D:\Games\PC\Celeste"]),
        ],
        &g,
        &[n(r"E:\Emulators"), n(r"F:\Tools\mGBA")],
    );
    for id in ["rom", "assigned", "inside-emu-root", "emu-folder"] {
        assert!(!targets.has_game(id), "{id}");
    }
    assert!(targets.has_game("pc"));
    let processes = procs(&[
        r"F:\Tools\mGBA\mGBA.exe",
        r"E:\Emulators\Dolphin\Dolphin.exe",
    ]);
    assert!(targets
        .attribute(&processes, &g, &all_pids(&processes))
        .is_empty());
    let watched: HashMap<String, WatchedProcess> = [(
        "rom".to_string(),
        WatchedProcess {
            pid: processes[0].pid,
            exe: n(&processes[0].path),
            rom: true,
        },
    )]
    .into();
    let running = watched_running(&watched, &processes);
    assert_eq!(running.keys().collect::<Vec<_>>(), ["rom"]);
    let reused: HashMap<String, WatchedProcess> = [(
        "rom".to_string(),
        WatchedProcess {
            pid: processes[1].pid,
            exe: n(&processes[0].path),
            rom: true,
        },
    )]
    .into();
    assert!(
        watched_running(&reused, &processes).is_empty(),
        "pid reused by another exe"
    );
}

fn exe_game(id: &str, folder: Option<&str>, target: &str) -> Game {
    let mut g = game(id, &[]);
    g.routes = vec![GameRoute {
        source_id: "local".into(),
        store: "Custom".into(),
        launch_target: target.into(),
        install_path: folder.map(String::from),
        installed: Some(true),
        ..Default::default()
    }];
    g
}

#[test]
fn a_game_in_a_generic_folder_is_matched_by_its_exact_program() {
    let g = guard();
    let targets = Targets::build(
        &[
            exe_game("games-dir", Some(r"D:\Games"), r"D:\Games\foo.exe"),
            exe_game("root", Some(r"D:\"), r"D:\bar.exe"),
            exe_game("downloads", None, r"C:\Users\me\Downloads\baz.exe"),
            exe_game("folder", Some(r"D:\Games\Qux"), r"D:\Games\Qux\qux.exe"),
            exe_game("windows", None, r"C:\Windows\System32\mspaint.exe"),
            exe_game("client", None, r"C:\Program Files (x86)\Steam\steam.exe"),
            exe_game("emu", None, r"F:\Tools\mGBA\mgba.exe"),
            exe_game("uri", Some(r"D:\Games"), "steam://rungameid/1"),
            exe_game("script", Some(r"D:\Games"), r"D:\Games\start.bat"),
        ],
        &g,
        &[n(r"F:\Tools\mGBA")],
    );
    for id in ["games-dir", "root", "downloads", "folder"] {
        assert!(targets.has_game(id), "{id}");
    }
    for id in ["windows", "client", "emu", "uri", "script"] {
        assert!(!targets.has_game(id), "{id}");
    }
    assert!(!targets.is_empty());
    assert_eq!(targets.owner(&n(r"D:\Games\foo.exe")), Some("games-dir"));
    assert_eq!(targets.owner(&n(r"D:\bar.exe")), Some("root"));
    assert_eq!(targets.owner(&n(r"D:\Games\other.exe")), None);
    assert_eq!(targets.owner(&n(r"D:\Games\Qux\bin\x.exe")), Some("folder"));
    let processes = procs(&[
        r"D:\Games\foo.exe",
        r"D:\Games\other.exe",
        r"C:\Users\me\Downloads\baz.exe",
        r"D:\Games\Qux\qux.exe",
    ]);
    let found = targets.attribute(&processes, &g, &all_pids(&processes));
    let mut ids: Vec<&str> = found.keys().map(String::as_str).collect();
    ids.sort_unstable();
    assert_eq!(ids, ["downloads", "folder", "games-dir"]);
    let helper = procs(&[r"D:\Games\setup.exe"]);
    assert!(targets.candidates(&helper, &g).is_empty());
    assert!(Targets::build(&[exe_game("x", Some(r"D:\Games"), "x")], &g, &[]).is_empty());
}

#[test]
fn emulators_and_store_places_are_told_apart() {
    let g = guard();
    let targets = Targets::build(&[], &g, &[n(r"E:\Emulators")])
        .with_emulator_exes([n(r"F:\Tools\MyEmu.exe")]);
    assert!(targets.is_emulator(&n(r"D:\x\Dolphin.exe")));
    assert!(targets.is_emulator(&n(r"F:\Tools\MyEmu.exe")));
    assert!(targets.is_emulator(&n(r"E:\Emulators\any\thing.exe")));
    assert!(!targets.is_emulator(&n(r"D:\Games\foo.exe")));
    assert!(g.in_client_folder(&n(r"C:\Program Files (x86)\Steam\bin\x.exe")));
    assert!(!g.in_client_folder(&n(r"C:\Program Files (x86)\Steam\steamapps\common\A\a.exe")));
    assert!(g.in_store_library(&n(r"C:\Program Files (x86)\Steam\steamapps\common\A\a.exe")));
    assert!(!g.in_store_library(&n(r"D:\Games\a.exe")));
}

#[test]
fn seeding_starts_a_backdated_session_that_the_next_tick_stores() {
    let mut s = Sessions::default();
    assert!(!s.seed("a", T0, T0 + 50_000, r"C:\a.exe", &off()));
    assert!(s.is_empty());
    let excluded = Policy {
        detect_external: true,
        excluded: HashSet::from(["a".to_string()]),
    };
    assert!(!s.seed("a", T0, T0 + 50_000, r"C:\a.exe", &excluded));
    assert!(s.seed("a", T0, T0 + 50_000, r"C:\a.exe", &on()));
    assert!(!s.seed("a", T0 - 10_000, T0 + 50_000, r"C:\a.exe", &on()));
    let snap = s.snapshot(T0 + 50_000);
    assert_eq!(
        (snap[0].started_at, snap[0].session_seconds, snap[0].source),
        (T0, 50, Source::Detected)
    );
    let t = s.tick(T0 + 55_000, &seen(&["a"]), &on());
    assert_eq!(saves(&t), [(55, 55, None)]);
    assert!(t.running_changed || t.library_changed);
}

#[test]
fn a_game_beside_an_emulator_folder_is_matched_by_its_exact_program() {
    let g = guard();
    let targets = Targets::build(
        &[
            exe_game("beside", Some(r"D:\Portable"), r"D:\Portable\game.exe"),
            exe_game(
                "emu-named",
                Some(r"D:\Portable"),
                r"D:\Portable\dolphin.exe",
            ),
            exe_game("in-emu", Some(r"D:\Portable"), r"D:\Portable\Dolphin\x.exe"),
        ],
        &g,
        &[n(r"D:\Portable\Dolphin")],
    );
    assert_eq!(targets.owner(&n(r"D:\Portable\game.exe")), Some("beside"));
    assert_eq!(targets.owner(&n(r"D:\Portable\other.exe")), None);
    assert_eq!(targets.owner(&n(r"D:\Portable\dolphin.exe")), None);
    assert_eq!(targets.owner(&n(r"D:\Portable\Dolphin\x.exe")), None);
    assert!(targets.is_program(&n(r"D:\Portable\game.exe")));
}

#[test]
fn a_shortcut_launch_owns_the_game_program_it_starts() {
    let g = guard();
    let shortcuts: HashMap<String, String> = [
        (r"c:\users\me\desktop\hero.lnk", r"d:\games\hero\hero.exe"),
        (
            r"c:\users\me\desktop\web.lnk",
            r"c:\program files\browser\chrome.exe",
        ),
        (r"c:\users\me\desktop\jar.lnk", r"c:\java\bin\javaw.exe"),
        (
            r"c:\users\me\desktop\sys.lnk",
            r"c:\windows\system32\cmd.exe",
        ),
        (r"c:\users\me\desktop\store.lnk", r"c:\apps\steam.exe"),
    ]
    .into_iter()
    .map(|(a, b)| (a.to_string(), b.to_string()))
    .collect();
    let lnk = |id: &str, name: &str| exe_game(id, None, &format!(r"C:\Users\me\Desktop\{name}"));
    let games = [
        lnk("hero", "Hero.lnk"),
        lnk("web", "Web.lnk"),
        lnk("jar", "Jar.lnk"),
        lnk("sys", "Sys.lnk"),
        lnk("store", "Store.lnk"),
        lnk("unread", "Unread.lnk"),
    ];
    let targets = Targets::build_with(&games, &g, &[], &shortcuts);
    assert_eq!(targets.owner(&n(r"D:\Games\Hero\Hero.exe")), Some("hero"));
    assert!(targets.is_program(&n(r"D:\Games\Hero\Hero.exe")));
    for exe in [
        r"C:\Program Files\Browser\chrome.exe",
        r"C:\Java\bin\javaw.exe",
        r"C:\Windows\System32\cmd.exe",
        r"C:\Apps\steam.exe",
    ] {
        assert_eq!(targets.owner(&n(exe)), None, "{exe}");
    }
    assert!(Targets::build(&games, &g, &[]).is_empty());
}

#[test]
fn ambiguous_emulator_names_are_emulators_only_in_emulator_places() {
    let g = guard();
    let targets = Targets::build(&[], &g, &[n(r"E:\Emulators")])
        .with_emulator_exes([n(r"F:\Switch\eden.exe")]);
    assert!(!targets.is_emulator(&n(r"D:\Games\Eden\eden.exe")));
    assert!(!targets.is_emulator(&n(r"D:\Games\Fusion\Fusion.exe")));
    assert!(targets.is_emulator(&n(r"E:\Emulators\Eden\eden.exe")));
    assert!(targets.is_emulator(&n(r"F:\Switch\eden.exe")));
    assert!(targets.is_emulator(&n(r"D:\x\Dolphin.exe")));
    let targets = Targets::build(
        &[exe_game("eden", Some(r"D:\Games"), r"D:\Games\eden.exe")],
        &g,
        &[],
    );
    assert_eq!(targets.owner(&n(r"D:\Games\eden.exe")), Some("eden"));
}
