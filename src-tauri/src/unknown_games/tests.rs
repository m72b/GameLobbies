use super::*;
use crate::platform::WindowInfo;
use crate::tracker::{Launcher, Policy, Sessions};
use crate::types::{Game, GamePatch, GameRoute};

const T0: i64 = 1_700_000_000_000;

fn n(path: &str) -> String {
    normalize_path(path).unwrap()
}

fn guard() -> PathGuard {
    let steam = n(r"C:\Program Files (x86)\Steam");
    PathGuard {
        system: vec![n(r"C:\Windows"), n(r"C:\Program Files"), n(r"C:\Users\me")],
        forbidden: vec![n(r"C:\Windows")],
        launchers: vec![Launcher {
            libraries: vec![format!(r"{steam}\steamapps\common")],
            folder: steam,
        }],
        self_exe: Some(n(r"C:\Users\me\AppData\Local\GameLobbies\GameLobbies.exe")),
    }
}

fn game(id: &str, folder: Option<&str>, target: &str) -> Game {
    Game {
        id: id.into(),
        title: id.into(),
        store: "Custom".into(),
        routes: vec![GameRoute {
            source_id: "local".into(),
            store: "Custom".into(),
            launch_target: target.into(),
            install_path: folder.map(String::from),
            installed: Some(true),
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn library() -> Targets {
    Targets::build(
        &[
            game(
                "owned",
                Some(r"D:\Games\Owned"),
                r"D:\Games\Owned\owned.exe",
            ),
            game("loose", Some(r"D:\Games"), r"D:\Games\loose.exe"),
        ],
        &guard(),
        &[n(r"E:\Emulators")],
    )
    .with_emulator_exes([n(r"F:\Tools\MyEmu.exe")])
}

fn classify_path(path: &str) -> Option<(Kind, bool)> {
    let ignored = HashSet::from([n(r"D:\Games\NotAGame\tool.exe")]);
    let targets = library();
    let guard = guard();
    classify(
        &n(path),
        &Env {
            guard: &guard,
            targets: &targets,
            ignored: &ignored,
        },
    )
}

#[test]
fn programs_that_look_like_games_pass_the_classifier() {
    assert_eq!(
        classify_path(r"D:\Games\Foo\foo.exe"),
        Some((Kind::Program, false))
    );
    assert_eq!(
        classify_path(r"C:\Users\me\Downloads\bar.exe"),
        Some((Kind::Program, false))
    );
    // A store library folder is a strong place and a store program.
    assert_eq!(
        classify_path(r"C:\Program Files (x86)\Steam\steamapps\common\Hades\Hades.exe"),
        Some((Kind::Store, true))
    );
    assert_eq!(
        classify_path(r"D:\XboxGames\Halo\Content\halo.exe"),
        Some((Kind::Store, true))
    );
    // WindowsApps is a store too, but the place alone says little.
    assert_eq!(
        classify_path(r"C:\Program Files\WindowsApps\Studio.Game_1.0_x64__abc\game.exe"),
        Some((Kind::Store, false))
    );
    assert_eq!(
        classify_path(
            r"C:\Program Files\WindowsApps\Microsoft.254428597CFE2_1.0_x64__abc\forza.exe"
        ),
        Some((Kind::Store, false))
    );
}

#[test]
fn every_exclusion_group_is_refused() {
    for (path, why) in [
        (
            r"C:\Users\me\AppData\Local\GameLobbies\GameLobbies.exe",
            "GameLobbies itself",
        ),
        (r"D:\Games\Foo\UnityCrashHandler64.exe", "helper"),
        (r"D:\Games\Foo\setup.exe", "installer"),
        (r"C:\Windows\System32\something.exe", "Windows folder"),
        (
            r"C:\Program Files (x86)\Steam\bin\cef.exe",
            "store client folder",
        ),
        (r"D:\Games\Foo\dolphin.exe", "known emulator"),
        (r"F:\Tools\MyEmu.exe", "emulator profile"),
        (r"E:\Emulators\Whatever\run.exe", "emulators root"),
        (r"D:\Games\Owned\owned.exe", "owned by a library game"),
        (r"D:\Games\loose.exe", "exactly owned by a library game"),
        (r"D:\Games\NotAGame\tool.exe", "on the not-a-game list"),
        (r"D:\Apps\Chrome.exe", "browser"),
        (r"D:\Apps\msedge.exe", "browser"),
        (r"D:\Apps\Discord.exe", "chat"),
        (r"D:\Apps\Zoom.exe", "conferencing"),
        (r"D:\Apps\vlc.exe", "media player"),
        (r"D:\Apps\Spotify.exe", "media player"),
        (r"D:\Apps\obs64.exe", "recorder"),
        (r"D:\Apps\Overwolf.exe", "overlay"),
        (r"D:\Apps\Acrobat.exe", "PDF"),
        (r"D:\Apps\POWERPNT.EXE", "office"),
        (r"D:\Apps\Photoshop.exe", "image editor"),
        (r"D:\Apps\Code.exe", "editor"),
        (r"D:\Apps\rider64.exe", "IDE"),
        (r"D:\Apps\WindowsTerminal.exe", "terminal"),
        (r"D:\Apps\Unity.exe", "engine editor"),
        (r"D:\Apps\UnrealEditor-Win64-DebugGame.exe", "engine editor"),
        (r"D:\Apps\UE4Editor.exe", "engine editor"),
        (r"D:\Apps\godot_v4.2-stable_win64.exe", "engine editor"),
        (r"D:\Apps\blender.exe", "3D tool"),
        (r"D:\Apps\mstsc.exe", "remote desktop"),
        (r"D:\Apps\TeamViewer.exe", "remote desktop"),
        (r"D:\Apps\vmware.exe", "virtual machine"),
        (r"D:\Apps\scrcpy.exe", "screen mirroring"),
        (r"D:\Apps\steamwebhelper.exe", "store client"),
        (r"D:\Apps\EpicGamesLauncher.exe", "store client"),
        (r"D:\Apps\java.exe", "runtime"),
        (r"D:\Apps\javaw.exe", "runtime"),
        (r"D:\Apps\python.exe", "runtime"),
        (r"D:\Apps\pythonw.exe", "runtime"),
        (r"D:\Apps\python3.11.exe", "runtime"),
        (r"D:\Apps\node.exe", "runtime"),
        (r"D:\Apps\electron.exe", "runtime"),
        (r"D:\Apps\wscript.exe", "runtime"),
        (
            r"C:\Program Files\WindowsApps\Microsoft.WindowsCalculator_1.0_x64__abc\CalculatorApp.exe",
            "system package",
        ),
        (r"D:\Games\Foo\foo.dll", "not a program"),
    ] {
        assert_eq!(classify_path(path), None, "{why}: {path}");
    }
    // Every non-game group is named.
    for (stem, group) in [
        ("chrome", "browser"),
        ("discord", "chat"),
        ("vlc", "media"),
        ("obs64", "recording"),
        ("winword", "office"),
        ("devenv", "editor"),
        ("unityhub", "creative"),
        ("anydesk", "remote"),
        ("steam", "store client"),
    ] {
        assert_eq!(non_game_group(stem), Some(group), "{stem}");
    }
    // Names that only start like an excluded program are fine.
    for stem in ["codename-zero", "unityfall", "operation-x", "elementia"] {
        assert_eq!(non_game_group(stem), None, "{stem}");
    }
}

fn window(pid: u32, class: &str, info: WindowInfo) -> WindowEntry {
    WindowEntry {
        info: WindowInfo {
            pid,
            visible: true,
            width: 1920,
            height: 1080,
            ..info
        },
        class: class.into(),
        title: String::new(),
    }
}

#[test]
fn engine_classes_and_borderless_full_screen_are_the_window_signals() {
    let fullscreen = WindowInfo {
        covers_monitor: true,
        foreground: true,
        ..Default::default()
    };
    let windows = [
        window(1, "UnityWndClass", WindowInfo::default()),
        window(2, "GLFW30", WindowInfo::default()),
        window(3, "SDL_app", WindowInfo::default()),
        window(4, "SomeGameWindow", fullscreen),
        // Maximized: it fills the monitor, but has a title bar.
        window(
            5,
            "Notepad",
            WindowInfo {
                captioned: true,
                ..fullscreen
            },
        ),
        window(
            6,
            "Overlay",
            WindowInfo {
                overlay: true,
                ..fullscreen
            },
        ),
        window(7, "Chrome_WidgetWin_1", fullscreen),
        // Full screen but not the foreground window.
        window(
            8,
            "Other",
            WindowInfo {
                foreground: false,
                ..fullscreen
            },
        ),
        // A tool window is no play window at all.
        window(
            9,
            "UnityWndClass",
            WindowInfo {
                tool_window: true,
                ..fullscreen
            },
        ),
        window(
            10,
            "Small",
            WindowInfo {
                foreground: true,
                ..Default::default()
            },
        ),
    ];
    let signals = window_signals(&windows);
    let strong = |pid: u32| signals.get(&pid).map(|s| s.engine_class);
    let weak = |pid: u32| signals.get(&pid).map(|s| s.fullscreen_foreground);
    for pid in [1, 2, 3] {
        assert_eq!(strong(pid), Some(true), "{pid}");
        assert_eq!(weak(pid), Some(false), "{pid}");
    }
    assert_eq!(weak(4), Some(true));
    for pid in [5, 6, 7, 8, 10] {
        assert_eq!(weak(pid), Some(false), "{pid}");
    }
    assert_eq!(
        weak(5),
        Some(false),
        "a maximized window with a caption is not a game"
    );
    assert!(!signals.contains_key(&9));
    assert!(is_engine_class("unityWNDclass") && is_engine_class("GLFW31"));
    assert!(!is_engine_class("Notepad"));
}

#[test]
fn candidates_need_a_play_window_and_merge_processes_of_one_program() {
    let guard = guard();
    let targets = library();
    let ignored = HashSet::new();
    let env = Env {
        guard: &guard,
        targets: &targets,
        ignored: &ignored,
    };
    let process = |pid: u32, path: &str| ProcessInfo {
        path: path.into(),
        pid,
    };
    let processes = [
        process(1, r"D:\Games\Foo\foo.exe"),
        process(2, r"D:\Games\Foo\foo.exe"),
        process(3, r"D:\Games\Service\svc.exe"),
        process(4, r"D:\Apps\chrome.exe"),
        process(5, r"D:\Games\Owned\owned.exe"),
    ];
    let windows = [
        window(1, "Plain", WindowInfo::default()),
        window(2, "UnityWndClass", WindowInfo::default()),
        window(4, "Chrome_WidgetWin_1", WindowInfo::default()),
        window(5, "UnityWndClass", WindowInfo::default()),
    ];
    let found = candidates(&processes, &windows, &env);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].key, r"d:\games\foo\foo.exe");
    assert!(found[0].strong_class && !found[0].weak);
    assert_eq!(found[0].kind, Kind::Program);
}

#[test]
fn engine_files_beside_the_program_are_found_without_a_disk() {
    let has = |files: &'static [&'static str]| {
        move |p: &Path| {
            let name = p.file_name().unwrap().to_string_lossy().to_lowercase();
            files.iter().any(|f| f.to_lowercase() == name)
        }
    };
    let exe = Path::new(r"D:\Games\Foo\Foo.exe");
    assert!(engine_evidence(exe, has(&["UnityPlayer.dll"])));
    assert!(engine_evidence(exe, has(&["Foo_Data"])));
    assert!(engine_evidence(exe, has(&["data.win"])));
    assert!(engine_evidence(exe, has(&["Foo.pck"])));
    assert!(engine_evidence(exe, has(&["steam_api.dll"])));
    assert!(engine_evidence(exe, has(&["steam_api64.dll"])));
    assert!(engine_evidence(exe, has(&["renpy"])));
    assert!(!engine_evidence(exe, has(&["readme.txt", "Bar_Data"])));
    // Unreal is recognized by the path alone.
    assert!(engine_evidence(
        Path::new(r"D:\Games\Foo\Foo\Binaries\Win64\Foo-Win64-Shipping.exe"),
        has(&[])
    ));
    assert!(engine_evidence(
        Path::new(r"D:\XboxGames\Foo\Content\Foo\Binaries\WinGDK\Foo-WinGDK-Shipping.exe"),
        has(&[])
    ));
    assert!(!engine_evidence(
        Path::new(r"D:\Games\Binaries\tool.exe"),
        has(&[])
    ));
}

#[test]
fn titles_drop_build_suffixes() {
    assert_eq!(tidy_title("Foo-Win64-Shipping"), "Foo");
    assert_eq!(tidy_title("Foo Bar-WinGDK-Shipping"), "Foo Bar");
    assert_eq!(tidy_title("Foo_Win64"), "Foo");
    assert_eq!(tidy_title("Hades"), "Hades");
    assert_eq!(tidy_title("  Celeste  "), "Celeste");
    assert_eq!(
        tidy_title("-Shipping"),
        "-Shipping",
        "nothing readable would be left"
    );
}

// ---------------------------------------------------------------------------
// State machine

fn seen(key: &str, strong: bool, weak: bool) -> Sighting {
    Sighting {
        key: n(&format!(r"D:\Games\{key}\{key}.exe")),
        exe: format!(r"D:\Games\{key}\{key}.exe"),
        title: key.to_string(),
        kind: Kind::Program,
        strong,
        weak,
    }
}

/// Polls every 5 seconds from `from` to `to` (inclusive) with the same sightings.
fn run(unknown: &mut Unknown, from: i64, to: i64, sightings: &[Sighting]) {
    let mut at = from;
    while at <= to {
        unknown.tick(at, sightings);
        at += 5_000;
    }
}

#[test]
fn a_strong_signal_makes_a_program_ready_after_a_minute() {
    let mut u = Unknown::default();
    let a = [seen("a", true, false)];
    run(&mut u, T0, T0 + 55_000, &a);
    assert!(u.list().is_empty(), "not yet");
    u.tick(T0 + STRONG_READY_MS, &a);
    let list = u.list();
    assert_eq!(list.len(), 1);
    assert_eq!(
        (
            list[0].title.as_str(),
            list[0].running,
            list[0].started_at,
            list[0].seconds
        ),
        ("a", true, T0, 60)
    );
    assert_eq!(list[0].kind, Kind::Program);
    // The id is random, not made from the path.
    assert!(!list[0].id.contains('a') || list[0].id.len() == 36);
    assert_eq!(list[0].id.len(), 36);
}

#[test]
fn a_weak_signal_needs_three_minutes_that_add_up() {
    let mut u = Unknown::default();
    let weak = [seen("a", false, true)];
    run(&mut u, T0, T0 + WEAK_READY_MS - 5_000, &weak);
    assert!(u.list().is_empty());
    u.tick(T0 + WEAK_READY_MS, &weak);
    assert_eq!(u.list().len(), 1);

    // Weak signal that comes and goes accumulates (not seen as a weak window while it is not
    // in the foreground); nothing strong, so a minute is not enough.
    let mut u = Unknown::default();
    let on = [seen("b", false, true)];
    let off = [seen("b", false, false)];
    run(&mut u, T0, T0 + 60_000, &on);
    run(&mut u, T0 + 65_000, T0 + 120_000, &off);
    assert!(u.list().is_empty());
    run(&mut u, T0 + 125_000, T0 + 245_000, &on);
    // 60 s + 120 s of weak signal by now (the first sighting after a gap adds the gap too).
    assert_eq!(u.list().len(), 1);
    // A program with no signal at all is never asked about.
    let mut u = Unknown::default();
    run(&mut u, T0, T0 + 600_000, &[seen("c", false, false)]);
    assert!(u.list().is_empty());
}

#[test]
fn a_program_that_never_got_ready_is_forgotten_when_it_is_gone() {
    let mut u = Unknown::default();
    let a = [seen("a", true, false)];
    run(&mut u, T0, T0 + 30_000, &a);
    // Gone, but within the grace period: still there.
    u.tick(T0 + 30_000 + EXIT_GRACE_MS, &[]);
    assert_eq!(u.entries.len(), 1);
    u.tick(T0 + 30_000 + EXIT_GRACE_MS + 1, &[]);
    assert!(u.entries.is_empty());
    assert!(u.list().is_empty());
}

#[test]
fn a_ready_program_stays_listed_after_it_quits() {
    let mut u = Unknown::default();
    let a = [seen("a", true, false)];
    run(&mut u, T0, T0 + 120_000, &a);
    assert!(u.list()[0].running);
    // Quits: still running within the grace period, then listed as not running.
    u.tick(T0 + 120_000 + 20_000, &[]);
    assert!(u.list()[0].running);
    u.tick(T0 + 120_000 + EXIT_GRACE_MS + 5_000, &[]);
    let list = u.list();
    assert_eq!(list.len(), 1);
    assert_eq!((list[0].running, list[0].seconds), (false, 120));
    assert_eq!(u.entries[0].past.len(), 1);
    // And it can be answered afterwards.
    assert!(u.dismiss(&list[0].id, false, T0));
    assert!(u.list().is_empty() && u.entries.is_empty());
}

#[test]
fn a_gap_longer_than_the_grace_period_splits_the_run() {
    let mut u = Unknown::default();
    let a = [seen("a", true, false)];
    run(&mut u, T0, T0 + 90_000, &a);
    // The PC slept for an hour: the first run is a past span, a new one starts.
    let later = T0 + 90_000 + 3_600_000;
    run(&mut u, later, later + 40_000, &a);
    let list = u.list();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].seconds, 90 + 40);
    assert_eq!(
        u.entries[0].past,
        [Span {
            start: T0,
            last_seen: T0 + 90_000
        }]
    );
    assert_eq!(
        u.entries[0].current,
        Some(Span {
            start: later,
            last_seen: later + 40_000
        })
    );
    // A gap inside the grace period does not.
    let mut u = Unknown::default();
    run(&mut u, T0, T0 + 90_000, &a);
    u.tick(T0 + 90_000 + 25_000, &a);
    assert!(u.entries[0].past.is_empty());
    // Runs shorter than a session are not remembered.
    let mut u = Unknown::default();
    let b = [seen("b", true, false)];
    run(&mut u, T0, T0 + 5_000, &b);
    u.tick(T0 + 5_000 + EXIT_GRACE_MS + 1, &[]);
    assert!(u.entries.is_empty());
}

#[test]
fn not_now_hides_a_running_program_until_it_is_started_again() {
    let mut u = Unknown::default();
    let a = [seen("a", true, false)];
    run(&mut u, T0, T0 + 120_000, &a);
    let id = u.list()[0].id.clone();
    assert!(u.dismiss(&id, false, T0 + 120_000));
    assert!(u.list().is_empty());
    // Still running: nothing collects, nothing is asked.
    run(&mut u, T0 + 125_000, T0 + 600_000, &a);
    assert!(u.list().is_empty());
    // It quits (forgotten) and is started again: asked after another minute of signal.
    u.tick(T0 + 600_000 + EXIT_GRACE_MS + 5_000, &[]);
    assert!(u.entries.is_empty());
    let again = T0 + 1_000_000;
    run(&mut u, again, again + 55_000, &a);
    assert!(u.list().is_empty());
    u.tick(again + 60_000, &a);
    assert_eq!(u.list().len(), 1);
    // A restart inside the grace period of a dismissed entry... is the same run: still quiet.
    // Unknown ids are refused.
    assert!(!u.dismiss("nope", false, T0));
}

#[test]
fn not_a_game_forgets_the_program_at_once() {
    let mut u = Unknown::default();
    let a = [seen("a", true, false)];
    run(&mut u, T0, T0 + 120_000, &a);
    let id = u.list()[0].id.clone();
    assert!(u.dismiss(&id, true, T0));
    assert!(u.entries.is_empty());
    assert!(!u.dismiss(&id, true, T0));
    // The caller keeps it out through the ignore list.
    assert!(u.set_ignored(u.ignored_generation(), HashSet::new()));
    u.add_ignored([n(r"D:\Games\a\a.exe")]);
    assert!(u.ignored().unwrap().contains(&n(r"D:\Games\a\a.exe")));
    u.forget_ignored();
    assert!(u.ignored().is_none());
}

#[test]
fn a_dismissal_while_the_list_is_not_loaded_keeps_the_stored_list() {
    let stored = n(r"D:\Games\Old\old.exe");
    let new = n(r"D:\Games\New\new.exe");
    // Before the first poll (or after an unignore) the list is not loaded: a dismissal must not
    // make a partial list of just its own program, or `old` would be asked about again.
    let mut u = Unknown::default();
    u.add_ignored([new.clone()]);
    assert!(u.ignored().is_none(), "the next poll reads the whole list");
    // A poll read the database just before a dismissal and stores what it read afterwards: that
    // older list is refused, so the next poll reads the list again (with `new` in it).
    let generation = u.ignored_generation();
    let read_before = HashSet::from([stored.clone()]);
    u.add_ignored([new.clone()]);
    assert!(!u.set_ignored(generation, read_before));
    assert!(u.ignored().is_none());
    let generation = u.ignored_generation();
    assert!(u.set_ignored(generation, HashSet::from([stored.clone(), new.clone()])));
    // Loaded: a dismissal adds to it and keeps everything already there.
    let third = n(r"D:\Games\Third\third.exe");
    u.add_ignored([third.clone()]);
    let list = u.ignored().unwrap();
    assert!(list.contains(&stored) && list.contains(&new) && list.contains(&third));
    // The same race with an unignore: the list read before it is refused too.
    let generation = u.ignored_generation();
    u.forget_ignored();
    assert!(!u.set_ignored(generation, HashSet::from([stored.clone()])));
    assert!(u.ignored().is_none());
}

#[test]
fn entries_and_spans_are_bounded() {
    let mut u = Unknown::default();
    // Many programs at once, all running: the extra ones are ignored.
    let many: Vec<Sighting> = (0..MAX_ENTRIES + 20)
        .map(|i| seen(&format!("g{i}"), true, false))
        .collect();
    u.tick(T0, &many);
    assert_eq!(u.entries.len(), MAX_ENTRIES);
    // A program that is not running makes room.
    let mut u = Unknown::default();
    let first: Vec<Sighting> = (0..MAX_ENTRIES)
        .map(|i| seen(&format!("g{i}"), true, false))
        .collect();
    run(&mut u, T0, T0 + 60_000, &first);
    assert_eq!(u.list().len(), MAX_ENTRIES);
    let rest: Vec<Sighting> = vec![seen("g0", true, false), seen("new", true, false)];
    // Everything but g0 quits (past the grace period), and a new program shows up.
    u.tick(T0 + 60_000 + EXIT_GRACE_MS + 5_000, &rest);
    assert!(u.entries.iter().any(|e| e.key.ends_with(r"\new\new.exe")));
    assert!(u.entries.len() <= MAX_ENTRIES);

    // Past runs.
    let mut u = Unknown::default();
    let a = [seen("a", true, false)];
    let mut at = T0;
    for _ in 0..MAX_SPANS + 10 {
        run(&mut u, at, at + 60_000, &a);
        at += 60_000 + EXIT_GRACE_MS * 2;
    }
    assert_eq!(u.entries[0].past.len(), MAX_SPANS);
}

#[test]
fn changes_are_announced_for_the_list_running_flags_and_full_minutes_only() {
    let mut u = Unknown::default();
    let a = [seen("a", true, false)];
    run(&mut u, T0, T0 + 55_000, &a);
    assert!(!u.take_changed(), "nothing listed yet");
    u.tick(T0 + 60_000, &a);
    assert!(u.take_changed(), "it became ready");
    assert!(!u.take_changed());
    // Five-second polls inside the same minute are quiet...
    run(&mut u, T0 + 65_000, T0 + 115_000, &a);
    assert!(!u.take_changed());
    // ...a new full minute is announced...
    u.tick(T0 + 120_000, &a);
    assert!(u.take_changed());
    // ...and so is the program quitting.
    u.tick(T0 + 120_000 + EXIT_GRACE_MS + 5_000, &[]);
    assert!(u.take_changed());
    assert!(!u.take_changed());
    // Turning the suggestions off clears it, which is a change too.
    assert!(u.clear());
    assert!(u.take_changed());
    assert!(!u.clear());
}

// ---------------------------------------------------------------------------
// Claims and crediting

fn db_with_game(id: &str) -> crate::db::Db {
    let db = crate::db::Db::memory().unwrap();
    crate::db::save_game(
        &db.lock(),
        &GamePatch::from(&game(id, None, r"D:\Games\a\a.exe")),
    )
    .unwrap();
    db
}

fn ready_entry_with_runs() -> Unknown {
    let mut u = Unknown::default();
    let a = [seen("a", true, false)];
    // A finished run of 90 s, then a run that is going on (40 s so far).
    run(&mut u, T0, T0 + 90_000, &a);
    let later = T0 + 3_600_000;
    run(&mut u, later, later + 40_000, &a);
    u
}

fn owner_of_a(key: &str) -> Option<String> {
    key.ends_with(r"\a\a.exe").then(|| "game-a".to_string())
}

/// Writes the finished runs of one claimed program; whether anything was stored.
fn credit(conn: &rusqlite::Connection, claim: &Claim) -> Result<bool> {
    Ok(credit_runs(
        conn,
        &claim.game_id,
        &claim.past,
        &[],
        None,
        crate::types::now_ms(),
    )?
    .stored)
}

/// This poll's `seen` with game-a running.
fn running_a() -> HashMap<String, String> {
    [("game-a".to_string(), r"D:\Games\a\a.exe".to_string())].into()
}

fn detect() -> Policy {
    Policy {
        detect_external: true,
        ..Default::default()
    }
}

fn playtime(db: &crate::db::Db, id: &str) -> i64 {
    crate::db::get_game(&db.lock(), id)
        .unwrap()
        .unwrap()
        .playtime_seconds
        .unwrap_or(0)
}

/// (start, seconds, end) of every stored session of a game, oldest first.
fn stored(db: &crate::db::Db, id: &str) -> Vec<(i64, i64, Option<i64>)> {
    let mut rows: Vec<_> = crate::db::play_sessions(&db.lock(), id, 100)
        .unwrap()
        .into_iter()
        .map(|r| (r.started_at, r.seconds, r.ended_at))
        .collect();
    rows.sort();
    rows
}

#[test]
fn a_program_that_just_quit_is_credited_not_seeded() {
    // Regression: the current run of a program that quit a moment ago (still inside the grace
    // period) was seeded into Sessions; the next tick never saw it, dropped it unsaved and the
    // whole run was lost.
    let db = db_with_game("game-a");
    let u = ready_entry_with_runs();
    let claims = u.claims(owner_of_a, |_| false);
    let last_seen = claims[0].current.unwrap().last_seen;
    let now = last_seen + 10_000;
    let mut sessions = Sessions::default();
    let settled = crate::tracker::settle_claims(
        &db.lock(),
        &mut sessions,
        &detect(),
        &claims,
        &HashMap::new(),
        now,
    );
    assert_eq!(settled.claimed.len(), 1);
    assert!(settled.credited && sessions.is_empty(), "nothing seeded");
    let later = T0 + 3_600_000;
    assert_eq!(
        stored(&db, "game-a"),
        [
            (T0, 90, Some(T0 + 90_000)),
            (later, 40, Some(later + 40_000))
        ],
        "the last run ends when it was last seen, not now"
    );
    assert_eq!(playtime(&db, "game-a"), 130);
}

fn sight(path: &str) -> Sighting {
    Sighting {
        key: n(path),
        exe: path.into(),
        title: "A".into(),
        kind: Kind::Program,
        strong: true,
        weak: false,
    }
}

const LAUNCHER: &str = r"D:\Games\a\launcher.exe";
const GAME: &str = r"D:\Games\a\a.exe";

/// The launcher runs T0..T0+60 s, the game it starts T0+20 s..`game_until` (both seen in the
/// same folder before the folder was added).
fn launcher_and_game(game_until: i64, game_quits: bool) -> Unknown {
    let mut u = Unknown::default();
    run(&mut u, T0, T0 + 15_000, &[sight(LAUNCHER)]);
    run(
        &mut u,
        T0 + 20_000,
        T0 + 60_000,
        &[sight(LAUNCHER), sight(GAME)],
    );
    run(&mut u, T0 + 65_000, game_until, &[sight(GAME)]);
    if game_quits {
        u.tick(game_until + EXIT_GRACE_MS + 5_000, &[]);
    }
    u
}

fn owner_of_folder(key: &str) -> Option<String> {
    key.starts_with(r"d:\games\a\")
        .then(|| "game-a".to_string())
}

#[test]
fn overlapping_runs_of_one_game_are_credited_once() {
    // Regression: a launcher and its game in one folder were both claimed for the same game and
    // their overlapping time was credited twice (60 s + 580 s instead of 600 s).
    let db = db_with_game("game-a");
    let u = launcher_and_game(T0 + 600_000, true);
    let claims = u.claims(owner_of_folder, |_| false);
    assert_eq!(claims.len(), 2);
    let mut sessions = Sessions::default();
    let now = T0 + 700_000;
    let settled = crate::tracker::settle_claims(
        &db.lock(),
        &mut sessions,
        &detect(),
        &claims,
        &HashMap::new(),
        now,
    );
    assert_eq!(settled.claimed.len(), 2, "both entries are settled");
    assert_eq!(stored(&db, "game-a"), [(T0, 600, Some(T0 + 600_000))]);
    assert_eq!(playtime(&db, "game-a"), 600);
    // Settling the same claims again (a retry) adds nothing.
    let again = crate::tracker::settle_claims(
        &db.lock(),
        &mut sessions,
        &detect(),
        &claims,
        &HashMap::new(),
        now,
    );
    assert!(!again.credited);
    assert_eq!(playtime(&db, "game-a"), 600);
}

#[test]
fn a_running_game_is_seeded_from_the_start_of_its_merged_run() {
    let db = db_with_game("game-a");
    let u = launcher_and_game(T0 + 300_000, false);
    let claims = u.claims(owner_of_folder, |_| false);
    let mut sessions = Sessions::default();
    let now = T0 + 305_000;
    crate::tracker::settle_claims(
        &db.lock(),
        &mut sessions,
        &detect(),
        &claims,
        &running_a(),
        now,
    );
    // The launcher's earlier start is the start of the one run of play.
    let snap = sessions.snapshot(now);
    assert_eq!((snap.len(), snap[0].started_at), (1, T0));
    assert!(
        stored(&db, "game-a").is_empty(),
        "nothing finished to write"
    );
    let tick = sessions.tick(now + 5_000, &running_a(), &detect());
    crate::tracker::apply(&db.lock(), &mut sessions, tick.effects);
    assert_eq!(stored(&db, "game-a"), [(T0, 310, None)]);
    assert_eq!(playtime(&db, "game-a"), 310);
}

#[test]
fn time_already_stored_or_tracked_is_cut_away() {
    // A session stored for the game inside the claimed time (T0+100 s..T0+200 s).
    let db = db_with_game("game-a");
    {
        let conn = db.lock();
        let id = crate::sessions::start_session(&conn, "game-a", T0 + 100_000, 100, "launch")
            .unwrap()
            .unwrap();
        crate::db::close_session(&conn, id, T0 + 200_000, 100).unwrap();
    }
    let u = launcher_and_game(T0 + 600_000, true);
    let claims = u.claims(owner_of_folder, |_| false);
    let mut sessions = Sessions::default();
    crate::tracker::settle_claims(
        &db.lock(),
        &mut sessions,
        &detect(),
        &claims,
        &HashMap::new(),
        T0 + 700_000,
    );
    assert_eq!(
        stored(&db, "game-a"),
        [
            (T0, 100, Some(T0 + 100_000)),
            (T0 + 100_000, 100, Some(T0 + 200_000)),
            (T0 + 200_000, 400, Some(T0 + 600_000))
        ]
    );
    assert_eq!(
        playtime(&db, "game-a"),
        500,
        "only the 500 s not stored before"
    );

    // The game is tracked already (its run began at T0+250 s, not stored yet): the time before
    // that run is credited as finished, the tracked run is left alone and nothing overlaps it.
    let db = db_with_game("game-a");
    let u = launcher_and_game(T0 + 300_000, false);
    let claims = u.claims(owner_of_folder, |_| false);
    let mut sessions = Sessions::default();
    sessions.tick(T0 + 250_000, &running_a(), &detect());
    let now = T0 + 305_000;
    let settled = crate::tracker::settle_claims(
        &db.lock(),
        &mut sessions,
        &detect(),
        &claims,
        &running_a(),
        now,
    );
    assert_eq!(settled.claimed.len(), 2);
    assert_eq!(sessions.snapshot(now)[0].started_at, T0 + 250_000);
    assert_eq!(stored(&db, "game-a"), [(T0, 250, Some(T0 + 250_000))]);
    assert_eq!(playtime(&db, "game-a"), 250);
}

#[test]
fn spans_merge_and_subtract() {
    let s = |start: i64, last_seen: i64| Span { start, last_seen };
    assert_eq!(
        merge_spans(&[s(50, 60), s(0, 10), s(10, 20), s(5, 8), s(30, 40)]),
        [s(0, 20), s(30, 40), s(50, 60)]
    );
    assert_eq!(
        subtract_spans(&[s(0, 100)], &[s(10, 20), s(15, 30), s(90, 200)]),
        [s(0, 10), s(30, 90)]
    );
    assert_eq!(subtract_spans(&[s(0, 100)], &[s(-5, 100)]), []);
    assert_eq!(subtract_spans(&[s(0, 100)], &[]), [s(0, 100)]);
    assert_eq!(
        subtract_spans(&[s(0, 10), s(20, 30)], &[s(5, 25)]),
        [s(0, 5), s(25, 30)]
    );
}

#[test]
fn only_programs_a_library_game_owns_are_claimed() {
    let u = ready_entry_with_runs();
    assert!(u.claims(|_| None, |_| false).is_empty());
    let claims = u.claims(owner_of_a, |_| false);
    assert_eq!(claims.len(), 1);
    assert_eq!(claims[0].game_id, "game-a");
    assert_eq!(
        claims[0].past,
        [Span {
            start: T0,
            last_seen: T0 + 90_000
        }]
    );
    assert_eq!(claims[0].current.map(|s| s.start), Some(T0 + 3_600_000));
    let mut u = u;
    u.remove_claimed(&[claims[0].id.clone()]);
    assert!(u.entries.is_empty() && u.list().is_empty());
}

#[test]
fn a_finished_run_is_credited_once() {
    let db = db_with_game("game-a");
    let mut u = Unknown::default();
    let a = [seen("a", true, false)];
    run(&mut u, T0, T0 + 90_000, &a);
    u.tick(T0 + 90_000 + EXIT_GRACE_MS + 5_000, &[]);
    let claim = u.claims(owner_of_a, |_| false).remove(0);
    assert!(claim.current.is_none());
    assert!(credit(&db.lock(), &claim).unwrap());
    let conn = db.lock();
    let rows = crate::db::play_sessions(&conn, "game-a", 10).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (
            rows[0].started_at,
            rows[0].seconds,
            rows[0].ended_at,
            rows[0].source.as_str()
        ),
        (T0, 90, Some(T0 + 90_000), "detected")
    );
    let g = crate::db::get_game(&conn, "game-a").unwrap().unwrap();
    assert_eq!((g.playtime_seconds, g.last_played), (Some(90), Some(T0)));
    // The same claim again (a retry after a crash, say) adds nothing.
    assert!(!credit(&conn, &claim).unwrap());
    let g = crate::db::get_game(&conn, "game-a").unwrap().unwrap();
    assert_eq!(g.playtime_seconds, Some(90));
    assert_eq!(
        crate::db::play_sessions(&conn, "game-a", 10).unwrap().len(),
        1
    );
}

#[test]
fn a_game_missing_from_the_library_gets_nothing() {
    let db = crate::db::Db::memory().unwrap();
    let mut u = Unknown::default();
    let a = [seen("a", true, false)];
    run(&mut u, T0, T0 + 90_000, &a);
    u.tick(T0 + 90_000 + EXIT_GRACE_MS + 5_000, &[]);
    let claim = u.claims(owner_of_a, |_| false).remove(0);
    assert!(!credit(&db.lock(), &claim).unwrap());
    assert!(crate::db::play_sessions(&db.lock(), "game-a", 10)
        .unwrap()
        .is_empty());
}

#[test]
fn settling_credits_finished_runs_and_seeds_the_running_one() {
    let db = db_with_game("game-a");
    let u = ready_entry_with_runs();
    let claims = u.claims(owner_of_a, |_| false);
    let policy = Policy {
        detect_external: true,
        ..Default::default()
    };
    let mut sessions = Sessions::default();
    let now = T0 + 3_600_000 + 45_000;
    let settled = crate::tracker::settle_claims(
        &db.lock(),
        &mut sessions,
        &policy,
        &claims,
        &running_a(),
        now,
    );
    assert_eq!(settled.claimed, [claims[0].id.clone()]);
    assert!(settled.credited);
    // The finished run is stored; the running one is a detected run backdated to its start.
    let snap = sessions.snapshot(now);
    assert_eq!(snap.len(), 1);
    assert_eq!(
        (snap[0].started_at, snap[0].session_seconds, snap[0].source),
        (T0 + 3_600_000, 45, crate::tracker::Source::Detected)
    );
    // The next poll's tick stores its full length in one go.
    let seen_now: HashMap<String, String> =
        [("game-a".to_string(), r"D:\Games\a\a.exe".to_string())].into();
    let tick = sessions.tick(now + 5_000, &seen_now, &policy);
    crate::tracker::apply(&db.lock(), &mut sessions, tick.effects);
    let conn = db.lock();
    let rows = crate::db::play_sessions(&conn, "game-a", 10).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!((rows[0].started_at, rows[0].seconds), (T0 + 3_600_000, 50));
    assert_eq!((rows[1].started_at, rows[1].seconds), (T0, 90));
    let g = crate::db::get_game(&conn, "game-a").unwrap().unwrap();
    assert_eq!(
        g.playtime_seconds,
        Some(140),
        "90 s + 50 s, nothing counted twice"
    );
    drop(conn);
    // Settling again with the same claim (not removed): no second credit, no second seed.
    let again = crate::tracker::settle_claims(
        &db.lock(),
        &mut sessions,
        &policy,
        &claims,
        &running_a(),
        now + 10_000,
    );
    assert!(!again.credited);
    let g = crate::db::get_game(&db.lock(), "game-a").unwrap().unwrap();
    assert_eq!(g.playtime_seconds, Some(140));
}

#[test]
fn a_run_that_goes_on_is_not_seeded_over_a_tracked_game_or_a_refusing_policy() {
    let db = db_with_game("game-a");
    let u = ready_entry_with_runs();
    let claims = u.claims(owner_of_a, |_| false);
    let now = T0 + 3_600_000 + 45_000;
    // Already tracked: the finished run is credited, the tracked run is left alone.
    let policy = Policy {
        detect_external: true,
        ..Default::default()
    };
    let mut sessions = Sessions::default();
    sessions.tick(
        now - 5_000,
        &[("game-a".to_string(), "x.exe".to_string())].into(),
        &policy,
    );
    let started = sessions.snapshot(now)[0].started_at;
    crate::tracker::settle_claims(
        &db.lock(),
        &mut sessions,
        &policy,
        &claims,
        &running_a(),
        now,
    );
    assert_eq!(sessions.snapshot(now)[0].started_at, started);
    // Detection off: nothing is seeded.
    let mut sessions = Sessions::default();
    assert!(!sessions.seed("game-a", T0, now, "x.exe", &Policy::default()));
    assert!(sessions.is_empty());
}

#[test]
fn an_excluded_game_is_claimed_without_crediting() {
    let db = db_with_game("game-a");
    let u = ready_entry_with_runs();
    let claims = u.claims(owner_of_a, |_| false);
    let policy = Policy {
        detect_external: true,
        excluded: HashSet::from(["game-a".to_string()]),
    };
    let mut sessions = Sessions::default();
    let settled = crate::tracker::settle_claims(
        &db.lock(),
        &mut sessions,
        &policy,
        &claims,
        &running_a(),
        T0 + 3_700_000,
    );
    assert_eq!(settled.claimed.len(), 1);
    assert!(!settled.credited);
    assert!(sessions.is_empty());
    assert!(crate::db::play_sessions(&db.lock(), "game-a", 10)
        .unwrap()
        .is_empty());
}

#[test]
fn a_failed_write_keeps_the_entry_for_the_next_poll() {
    let db = db_with_game("game-a");
    let u = ready_entry_with_runs();
    let claims = u.claims(owner_of_a, |_| false);
    let policy = Policy {
        detect_external: true,
        ..Default::default()
    };
    // Break the table the sessions go to.
    db.lock().execute("DROP TABLE play_sessions", []).unwrap();
    let mut sessions = Sessions::default();
    let settled = crate::tracker::settle_claims(
        &db.lock(),
        &mut sessions,
        &policy,
        &claims,
        &running_a(),
        T0 + 3_700_000,
    );
    assert!(settled.claimed.is_empty() && !settled.credited);
    assert!(sessions.is_empty(), "no session without the write");
}

#[test]
fn facts_and_sightings_combine_the_signals() {
    let mut u = Unknown::default();
    let candidate = |strong_location, strong_class, weak| Candidate {
        key: n(r"D:\Games\a\a.exe"),
        exe: r"D:\Games\a\a.exe".into(),
        kind: Kind::Program,
        strong_location,
        strong_class,
        weak,
    };
    let none = candidate(false, false, false);
    assert_eq!(u.missing_facts(std::slice::from_ref(&none)).len(), 1);
    assert!(
        u.sightings(std::slice::from_ref(&none)).is_empty(),
        "facts not read yet"
    );
    u.remember_facts(vec![(
        none.key.clone(),
        Facts {
            engine_files: false,
            title: "A".into(),
        },
    )]);
    assert!(u.missing_facts(std::slice::from_ref(&none)).is_empty());
    assert!(!u.sightings(std::slice::from_ref(&none))[0].strong);
    assert!(u.sightings(&[candidate(true, false, false)])[0].strong);
    assert!(u.sightings(&[candidate(false, true, false)])[0].strong);
    assert!(u.sightings(&[candidate(false, false, true)])[0].weak);
    u.remember_facts(vec![(
        none.key.clone(),
        Facts {
            engine_files: true,
            title: "A".into(),
        },
    )]);
    assert!(u.sightings(&[none])[0].strong);
}

#[test]
fn the_renderer_sees_camel_case_and_lower_case_kinds() {
    let game = UnknownGame {
        id: "id".into(),
        title: "Foo".into(),
        exe: r"D:\Foo\foo.exe".into(),
        kind: Kind::Store,
        running: true,
        started_at: T0,
        seconds: 61,
    };
    assert_eq!(
        serde_json::to_value(game).unwrap(),
        serde_json::json!({
            "id": "id", "title": "Foo", "exe": r"D:\Foo\foo.exe", "kind": "store",
            "running": true, "startedAt": T0, "seconds": 61
        })
    );
    assert_eq!(serde_json::to_value(Kind::Program).unwrap(), "program");
}

#[test]
fn not_now_forgets_the_time_noticed_so_far() {
    let mut u = ready_entry_with_runs();
    let id = u.list()[0].id.clone();
    let now = T0 + 3_600_000 + 45_000;
    assert!(u.dismiss(&id, false, now));
    // Added later by hand: only the time after the answer counts.
    let claims = u.claims(owner_of_a, |_| true);
    assert_eq!(claims.len(), 1);
    assert!(claims[0].past.is_empty());
    assert_eq!(
        claims[0].current,
        Some(Span {
            start: now,
            last_seen: now
        })
    );
}

#[test]
fn programs_without_a_game_signal_are_claimed_only_when_added_exactly() {
    // Another tool with a window in a folder that was added: no signal, not the added program.
    let mut u = Unknown::default();
    let tool = [seen("a", false, false)];
    run(&mut u, T0, T0 + 300_000, &tool);
    assert!(u.list().is_empty());
    assert!(u.claims(owner_of_a, |_| false).is_empty());
    // The very program that was added is credited even so.
    let key = n(r"D:\Games\a\a.exe");
    assert_eq!(u.claims(owner_of_a, |k| k == key).len(), 1);
    // A signal, even one too short to ask about, is enough.
    let mut u = Unknown::default();
    run(&mut u, T0, T0 + 20_000, &[seen("a", false, true)]);
    assert!(u.list().is_empty());
    assert_eq!(u.claims(owner_of_a, |_| false).len(), 1);
}

#[test]
fn programs_named_like_an_emulator_by_chance_can_be_suggested() {
    assert_eq!(
        classify_path(r"D:\Games\Eden\eden.exe"),
        Some((Kind::Program, false))
    );
    assert_eq!(classify_path(r"E:\Emulators\Eden\eden.exe"), None);
}
