use super::*;

fn route(source: &str, target: &str) -> GameRoute {
    GameRoute {
        source_id: source.into(),
        store: "Store".into(),
        launch_target: target.into(),
        ..Default::default()
    }
}

#[test]
fn automatic_backups_are_opt_in_and_emulated_games_need_their_own_choice() {
    let off = Prefs::default();
    let on = Prefs {
        automatic: true,
        ..Default::default()
    };
    assert!(!automatic(&off, None, false));
    assert!(automatic(&on, None, false));
    assert!(!automatic(&on, None, true));
    assert!(automatic(&off, Some(true), true));
    assert!(!automatic(&on, Some(false), false));
}

#[test]
fn a_route_without_a_program_or_folder_cannot_be_observed() {
    assert!(!observable(&route("xbox-appx", "shell:AppsFolder\\x")));
    assert!(observable(&route("local", r"D:\Games\Game.EXE")));
    let installed = GameRoute {
        install_path: Some(r"D:\Steam\steamapps\common\Game".into()),
        ..route("steam", "steam://run/1")
    };
    assert!(observable(&installed));
    assert!(is_emulated(&route("rom", r"D:\roms\a.iso")));
}

#[test]
fn only_a_folder_picked_for_the_same_game_is_accepted() {
    let state = SaveBackupsState::default();
    state.remember("g1", r"D:\Saves\One");
    state.remember("g1", r"D:\Saves\Two");
    assert!(state.was_picked("g1", r"d:\saves\one\"));
    assert!(state.was_picked("g1", r"D:\Saves\Two"));
    assert!(!state.was_picked("g2", r"D:\Saves\One"));
    assert!(!state.was_picked("g1", r"D:\Saves"));
}

#[test]
fn export_names_are_safe_file_names() {
    let name = export_name("A: Game / \"Two\" <3>?", 1_767_139_200_000);
    assert!(name.ends_with(".zip"));
    assert!(!name.contains([':', '/', '"', '<', '>', '?']), "{name}");
    assert!(export_name("???", 0).starts_with("Game saves "));
}

#[test]
fn new_folders_never_reuse_an_id() {
    let taken = ["folder-1", "folder-3"].map(|id| StoredRoot {
        id: id.into(),
        path: String::new(),
    });
    assert_eq!(next_root_id(&taken), "folder-2");
    assert_eq!(next_root_id(&[]), "folder-1");
}

#[test]
fn an_import_is_matched_by_store_and_id_before_its_title() {
    let game = Game {
        title: "Some Game".into(),
        routes: vec![GameRoute {
            app_id: Some("42".into()),
            ..route("steam", "steam://run/42")
        }],
        ..Default::default()
    };
    let origin = |title: &str, app: Option<&str>| files::ManifestGame {
        title: title.into(),
        source_id: app.map(|_| "steam".into()),
        app_id: app.map(Into::into),
    };
    assert!(same_game(&game, &origin("Other title", Some("42"))));
    assert!(!same_game(&game, &origin("Some Game", Some("43"))));
    assert!(same_game(&game, &origin("some game", None)));
    assert!(!same_game(&game, &origin("Another", None)));
}

#[test]
fn restoring_blocks_only_the_same_game() {
    let state = SaveBackupsState::default();
    assert!(!state.restoring("g1"));
    *lock(&state.active) = Some(Active {
        job: Job {
            id: "j".into(),
            game_id: "g1".into(),
            operation: "restore",
            phase: Phase::Applying,
            done: 0,
            total: 0,
            cancellable: false,
            message: None,
        },
        cancel: Arc::new(AtomicBool::new(false)),
    });
    assert!(state.restoring("g1"));
    assert!(!state.restoring("g2"));
}

#[cfg(windows)]
struct Kill(std::process::Child);

#[cfg(windows)]
impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(windows)]
#[test]
fn a_real_process_of_the_game_is_seen_as_running_until_it_ends() {
    use crate::save_backups::tests::{game, Fixture};
    let f = Fixture::new();
    let folder = f.root.join("Game");
    std::fs::create_dir_all(&folder).unwrap();
    let program = folder.join("FakeGame.exe");
    let ping = Path::new(&std::env::var("SystemRoot").unwrap()).join(r"System32\PING.EXE");
    std::fs::copy(ping, &program).unwrap();
    let mut played = game("fake", "Fake Game");
    played.routes = vec![GameRoute {
        install_path: Some(folder.to_string_lossy().into_owned()),
        installed: Some(true),
        ..route("local", &program.to_string_lossy())
    }];
    let patch = crate::types::GamePatch::from(&played);
    crate::db::save_game(&f.db.lock(), &patch).unwrap();
    let tracker = tracker::Tracker::default();
    let state = || observe(&f.db, &tracker, "fake");
    assert_eq!(state(), (GameState::Closed, None));

    let mut running = Kill(
        std::process::Command::new(&program)
            .args(["-n", "60", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap(),
    );
    let (seen, detail) = state();
    assert_eq!(seen, GameState::Running);
    assert!(detail.unwrap().to_lowercase().contains("fakegame.exe"));

    running.0.kill().unwrap();
    running.0.wait().unwrap();
    assert_eq!(state(), (GameState::Closed, None));
    assert_eq!(observe(&f.db, &tracker, "gone").0, GameState::Unknown);
}

#[test]
fn the_library_search_lists_only_visible_games_with_folders_that_exist() {
    let root = std::env::temp_dir().join(format!("gl-search-test-{}", uuid::Uuid::new_v4()));
    let saves = root.join("Roaming").join("StardewValley").join("Saves");
    std::fs::create_dir_all(&saves).unwrap();
    let folders = Folders {
        roaming: Some(root.join("Roaming")),
        ..Default::default()
    };
    let guard = Guard::new(&folders, &root.join("data"), &[]);
    let game = |id: &str, title: &str, hidden: bool| Game {
        id: id.into(),
        title: title.into(),
        hidden,
        routes: vec![route("local", id)],
        ..Default::default()
    };
    let games = [
        game("1", "Stardew Valley", false),
        game("2", "Stardew Valley", true),
        game("3", "Nobody Knows This Game", false),
        game("4", "Terraria", false),
    ];
    let none = HashSet::new();
    let run = |mapped: &HashSet<String>, used: &HashSet<String>| {
        let found = search(&games, mapped, used, &folders, &guard);
        let ids: Vec<String> = found.games.iter().map(|g| g.game_id.clone()).collect();
        (found.checked, found.set_up, ids)
    };
    assert_eq!(run(&none, &none), (3, 0, vec![]), "an empty folder");
    std::fs::write(saves.join("farm"), "12345").unwrap();
    assert_eq!(run(&none, &none), (3, 0, vec!["1".to_string()]));
    let found = search(&games, &none, &none, &folders, &guard);
    let json = serde_json::to_value(&found).unwrap();
    let folder = &json["games"][0]["candidates"][0];
    assert_eq!((&folder["files"], &folder["bytes"]), (&1.into(), &5.into()));
    assert_eq!(folder["confidence"], "choose");
    assert_eq!(folder["tooLarge"], false);
    let mapped = HashSet::from(["1".to_string()]);
    assert_eq!(run(&mapped, &none), (3, 1, vec![]));
    let used = HashSet::from([detection::key(&saves.to_string_lossy())]);
    assert_eq!(run(&none, &used), (3, 0, vec![]));
    std::fs::remove_dir_all(&root).unwrap();
}
