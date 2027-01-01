use super::*;
use crate::db::Db;
use crate::launchers::{AssignCandidate, CustomLauncher};
use crate::localscan::tests::TempDir;
use crate::types::{GamePatch, GameRoute};
use std::cell::Cell;
use std::path::Path;

fn launcher(id: &str, exe: &str, kinds: &[&str]) -> CustomLauncher {
    launchers::validate(CustomLauncher {
        id: id.into(),
        name: id.to_uppercase(),
        icon_kind: "builtin".into(),
        icon_value: "rocket".into(),
        color: "#4F8CFF".into(),
        executable: exe.into(),
        args_template: if exe.is_empty() {
            String::new()
        } else {
            "--start {target}".into()
        },
        target_kind: kinds[0].into(),
        target_kinds: kinds.iter().map(|k| k.to_string()).collect(),
        working_dir: None,
        start_mode: Default::default(),
        sort_order: 0,
        created_at: 1,
        available: false,
    })
    .unwrap()
}

fn local_route(exe: &Path) -> GameRoute {
    GameRoute {
        source_id: "local".into(),
        store: "Custom".into(),
        app_id: Some(crate::localscan::key_of(exe)),
        launch_target: exe.to_string_lossy().into_owned(),
        install_path: exe.parent().map(|p| p.to_string_lossy().into_owned()),
        installed: Some(true),
        ..Default::default()
    }
}

fn steam_route(install: Option<&Path>) -> GameRoute {
    GameRoute {
        source_id: "steam".into(),
        store: "Steam".into(),
        app_id: Some("400".into()),
        launch_target: "steam://rungameid/400".into(),
        install_path: install.map(|p| p.to_string_lossy().into_owned()),
        installed: Some(true),
        ..Default::default()
    }
}

fn game(id: &str, routes: Vec<GameRoute>) -> Game {
    Game {
        id: id.into(),
        title: "Hollow Knight".into(),
        store: routes[0].store.clone(),
        routes,
        ..Default::default()
    }
}

fn library(all: &[&CustomLauncher], games: &[&Game]) -> Db {
    let db = Db::memory().unwrap();
    {
        let conn = db.lock();
        for l in all {
            launchers::save(&conn, l).unwrap();
        }
        for g in games {
            db::save_game(&conn, &GamePatch::from(*g)).unwrap();
        }
    }
    db
}

async fn link(
    db: &Db,
    game_id: &str,
    launcher_id: &str,
    answer: bool,
) -> (CmdResult<Assigned>, usize) {
    let shown = Cell::new(0);
    let result = assign_game(
        db,
        game_id,
        launcher_id,
        None,
        None,
        String::new(),
        |prompt| {
            assert!(prompt.starts_with("GameLobbies will run:"), "{prompt}");
            shown.set(shown.get() + 1);
            async move { answer }
        },
    )
    .await;
    (result, shown.get())
}

fn stored(db: &Db, id: &str) -> Game {
    db::get_game(&db.lock(), id).unwrap().unwrap()
}

fn confirmations(db: &Db) -> i64 {
    db.lock()
        .query_row("SELECT COUNT(*) FROM launcher_confirmed", [], |r| r.get(0))
        .unwrap()
}

#[tokio::test]
async fn a_confirmed_launcher_links_in_one_click() {
    let dir = TempDir::new("link-confirmed");
    let exe = dir.file("Hub/Hub.exe");
    let game_exe = dir.file("Games/hk/hk.exe");
    let l = launcher("hub", &exe.to_string_lossy(), &["file"]);
    let g = game("g", vec![steam_route(None), local_route(&game_exe)]);
    let db = library(&[&l], &[&g]);
    launchers::record_confirmed(&db.lock(), &l).unwrap();

    let (result, shown) = link(&db, "g", "hub", false).await;
    let assigned = result.unwrap();
    assert_eq!(shown, 0, "no dialog");
    assert!(!assigned.asked);
    assert_eq!(
        assigned.candidate,
        Some(AssignCandidate {
            route_index: 1,
            kind: TargetKind::File,
            target: game_exe.to_string_lossy().into_owned(),
        })
    );
    let now = stored(&db, "g");
    assert_eq!(now.routes.len(), 3);
    assert_eq!(now.routes[0].source_id, "launcher:hub");
    assert_eq!(now.routes[0].launch_target, game_exe.to_string_lossy());
    assert_eq!(now.routes[0].assigned, Some(true));
    assert_eq!(now.routes[0].launch_args, None);
    assert_eq!(now.routes[1..], g.routes[..]);
    let launch = launchers::prepare_launch(&l, &now.routes[0]).unwrap();
    assert_eq!(
        launch.argv,
        ["--start".to_string(), now.routes[0].launch_target.clone()]
    );
    assert!(
        crate::links::checked_stored_args(&db.lock(), &now.routes[0])
            .unwrap()
            .is_empty()
    );

    let routes = launchers::unassign(&now, "hub").unwrap();
    assert_eq!(routes, g.routes);
    db::set_routes(&db.lock(), "g", routes).unwrap();
    assert_eq!(stored(&db, "g").routes, g.routes);
    let (result, shown) = link(&db, "g", "hub", false).await;
    assert!(result.is_ok());
    assert_eq!(shown, 0);
    let (result, shown) = link(&db, "g", "hub", true).await;
    assert!(result.err().unwrap().contains("already listed"));
    assert_eq!(shown, 0);
}

#[tokio::test]
async fn an_unconfirmed_launcher_asks_once_then_links_in_one_click() {
    let dir = TempDir::new("link-legacy");
    let exe = dir.file("Hub/Hub.exe");
    let a = game("a", vec![local_route(&dir.file("Games/a/a.exe"))]);
    let b = game("b", vec![local_route(&dir.file("Games/b/b.exe"))]);
    let l = launcher("hub", &exe.to_string_lossy(), &["file"]);
    let db = library(&[&l], &[&a, &b]);
    assert!(!launchers::is_confirmed(&db.lock(), &l).unwrap());

    let (result, shown) = link(&db, "a", "hub", false).await;
    assert!(result.err().unwrap().contains("was not added"));
    assert_eq!(shown, 1);
    assert_eq!(stored(&db, "a").routes, a.routes);
    assert_eq!(confirmations(&db), 0);

    let (result, shown) = link(&db, "a", "hub", true).await;
    assert!(result.unwrap().asked);
    assert_eq!(shown, 1);
    assert_eq!(stored(&db, "a").routes[0].source_id, "launcher:hub");
    assert!(launchers::is_confirmed(&db.lock(), &l).unwrap());

    let (result, shown) = link(&db, "b", "hub", false).await;
    assert!(!result.unwrap().asked);
    assert_eq!(shown, 0);
    assert_eq!(stored(&db, "b").routes[0].source_id, "launcher:hub");
}

#[tokio::test]
async fn a_changed_or_restored_launcher_asks_again() {
    let dir = TempDir::new("link-changed");
    let exe = dir.file("Hub/Hub.exe");
    let other_exe = dir.file("Other/Other.exe").to_string_lossy().into_owned();
    let games_dir = dir.path().join("Games").to_string_lossy().into_owned();
    let g = game("g", vec![local_route(&dir.file("Games/g/g.exe"))]);
    let l = launcher("hub", &exe.to_string_lossy(), &["file", "folder"]);
    let db = library(&[&l], &[&g]);
    launchers::record_confirmed(&db.lock(), &l).unwrap();

    let mut changes = Vec::new();
    for i in 0..4 {
        let mut changed = l.clone();
        match i {
            0 => changed.args_template = "--run {target}".into(),
            1 => changed.executable = other_exe.clone(),
            2 => changed.working_dir = Some(games_dir.clone()),
            _ => changed.target_kinds = vec!["file".into()],
        }
        changes.push(launchers::validate(changed).unwrap());
    }
    for changed in &changes {
        launchers::save(&db.lock(), changed).unwrap();
        assert!(
            !launchers::is_confirmed(&db.lock(), changed).unwrap(),
            "{changed:?}"
        );
        let (result, shown) = link(&db, "g", "hub", false).await;
        assert!(result.is_err());
        assert_eq!(shown, 1, "{changed:?}");
        assert_eq!(stored(&db, "g").routes, g.routes);
        launchers::save(&db.lock(), &l).unwrap();
    }
    let mut cosmetic = l.clone();
    cosmetic.name = "Renamed".into();
    cosmetic.color = "#123456".into();
    launchers::save(&db.lock(), &cosmetic).unwrap();
    assert!(launchers::is_confirmed(&db.lock(), &cosmetic).unwrap());

    let all = launchers::list(&db.lock()).unwrap();
    let backup = crate::types::Backup {
        games: db::all_games(&db.lock()).unwrap(),
        settings: None,
        emulators: None,
        game_page_custom: None,
        game_notes: None,
        game_added: None,
        play_sessions: None,
        game_links: None,
        collections: None,
        backlog: None,
        reviews: None,
        beat_times: None,
        game_achievement_sources: None,
        retro_matches: None,
        blocked_games: None,
        launchers: Some(all),
    };
    let json = serde_json::to_value(&backup).unwrap();
    let text = json.to_string();
    assert!(
        !text.contains("onfirmed") && !text.contains("exeKey") && !text.contains("cwdKey"),
        "{text}"
    );
    let parsed = crate::validation::backup(&json).unwrap();
    db::restore_backup(&mut db.lock(), &parsed).unwrap();
    assert!(!launchers::is_confirmed(&db.lock(), &cosmetic).unwrap());
    let (result, shown) = link(&db, "g", "hub", true).await;
    assert!(result.unwrap().asked);
    assert_eq!(shown, 1);
    let fresh = Db::memory().unwrap();
    db::restore_backup(&mut fresh.lock(), &parsed).unwrap();
    assert_eq!(confirmations(&fresh), 0);

    assert_eq!(confirmations(&db), 1);
    launchers::remove(&db.lock(), "hub", launchers::RemoveMode::KeepGames).unwrap();
    assert_eq!(confirmations(&db), 0);
    let label = launcher("hub", "", &["file"]);
    launchers::record_confirmed(&db.lock(), &l).unwrap();
    launchers::record_confirmed(&db.lock(), &label).unwrap();
    assert_eq!(confirmations(&db), 0);
    assert!(!launchers::is_confirmed(&db.lock(), &label).unwrap());
}

#[tokio::test]
async fn launch_options_are_always_confirmed() {
    let dir = TempDir::new("link-options");
    let exe = dir.file("Hub/Hub.exe");
    let g = game("g", vec![local_route(&dir.file("Games/g/g.exe"))]);
    let l = launcher("hub", &exe.to_string_lossy(), &["file"]);
    let db = library(&[&l], &[&g]);
    launchers::record_confirmed(&db.lock(), &l).unwrap();
    let shown = Cell::new(0);
    let result = assign_game(&db, "g", "hub", None, None, "-windowed".into(), |prompt| {
        assert!(prompt.contains("-windowed"), "{prompt}");
        shown.set(shown.get() + 1);
        async { false }
    })
    .await;
    assert!(result.is_err());
    assert_eq!(
        shown.get(),
        1,
        "options need the dialog even for a confirmed launcher"
    );
    assert_eq!(stored(&db, "g").routes, g.routes);
}

#[tokio::test]
async fn the_target_is_picked_by_route_then_kind() {
    let dir = TempDir::new("link-pick");
    let exe = dir.file("Hub/Hub.exe");
    let exe = exe.to_string_lossy();
    let install = dir.path().join("Steam/hk");
    std::fs::create_dir_all(&install).unwrap();
    let install_text = install.to_string_lossy().into_owned();
    let game_exe = dir.file("Games/hk/hk.exe");
    let game_text = game_exe.to_string_lossy().into_owned();
    let all = launcher("all", &exe, &["file", "folder", "identifier"]);
    let ids = launcher("ids", &exe, &["identifier"]);
    let files = launcher("files", &exe, &["file"]);
    let steam_first = game(
        "s",
        vec![steam_route(Some(&install)), local_route(&game_exe)],
    );
    let local_first = game(
        "l",
        vec![local_route(&game_exe), steam_route(Some(&install))],
    );
    let db = library(&[&all, &ids, &files], &[&steam_first, &local_first]);
    for l in [&all, &ids, &files] {
        launchers::record_confirmed(&db.lock(), l).unwrap();
    }
    let pick = |a: CmdResult<Assigned>| {
        let c = a.unwrap().candidate.unwrap();
        (c.route_index, c.kind, c.target)
    };
    assert_eq!(
        pick(link(&db, "s", "all", false).await.0),
        (0, TargetKind::Folder, install_text.clone())
    );
    assert_eq!(
        pick(link(&db, "l", "all", false).await.0),
        (0, TargetKind::File, game_text.clone())
    );
    assert_eq!(
        pick(link(&db, "l", "ids", false).await.0),
        (2, TargetKind::Identifier, "400".to_string())
    );
    assert_eq!(
        pick(link(&db, "s", "files", false).await.0),
        (2, TargetKind::File, game_text.clone())
    );
    let gone = game("x", vec![local_route(&dir.path().join("gone/x.exe"))]);
    db::save_game(&db.lock(), &GamePatch::from(&gone)).unwrap();
    let (result, shown) = link(&db, "x", "files", true).await;
    assert_eq!(
        result.err().unwrap(),
        launchers::no_candidate_reason(&files, &gone)
    );
    assert_eq!(shown, 0);
}

#[tokio::test]
async fn a_launcher_without_a_program_only_labels_without_a_dialog() {
    let dir = TempDir::new("link-label");
    let g = game("g", vec![local_route(&dir.file("Games/g/g.exe"))]);
    let app = launcher("app", "", &["file"]);
    let db = library(&[&app], &[&g]);
    let (result, shown) = link(&db, "g", "app", false).await;
    let assigned = result.unwrap();
    assert_eq!(shown, 0);
    assert_eq!(assigned.candidate, None);
    let now = stored(&db, "g");
    assert_eq!(now.routes.len(), 1);
    assert_eq!(now.routes[0].launcher_id.as_deref(), Some("app"));
    assert_eq!(now.routes[0].assigned, Some(true));
    assert_eq!(confirmations(&db), 0);
    assert_eq!(launchers::unassign(&now, "app").unwrap(), g.routes);
}

#[tokio::test]
async fn an_over_long_dialog_links_but_leaves_the_launcher_unconfirmed() {
    let dir = TempDir::new("link-long");
    let exe = dir.file("Hub/Hub.exe");
    let a = game("a", vec![local_route(&dir.file("Games/a/a.exe"))]);
    let b = game("b", vec![local_route(&dir.file("Games/b/b.exe"))]);
    let mut l = launcher("hub", &exe.to_string_lossy(), &["file"]);
    l.args_template = format!("{}{{target}}", "-abcdefghijklm ".repeat(127));
    let l = launchers::validate(l).unwrap();
    let db = library(&[&l], &[&a, &b]);
    let shown = std::cell::RefCell::new(String::new());
    let result = assign_game(&db, "a", "hub", None, None, String::new(), |prompt| {
        *shown.borrow_mut() = prompt;
        async move { true }
    })
    .await;
    assert!(
        shown.borrow().chars().count() > crate::links::MAX_CONFIRM_CHARS + 1_000,
        "the test needs an over-long dialog"
    );
    assert!(result.unwrap().asked);
    assert_eq!(stored(&db, "a").routes[0].source_id, "launcher:hub");
    assert_eq!(confirmations(&db), 0);
    assert!(!launchers::is_confirmed(&db.lock(), &l).unwrap());
    let (result, asked) = link(&db, "b", "hub", true).await;
    assert!(result.unwrap().asked);
    assert_eq!(asked, 1);
    assert_eq!(confirmations(&db), 0);
}

async fn save(
    db: &Db,
    id: Option<&str>,
    next: &CustomLauncher,
    answer: bool,
) -> (CmdResult<CustomLauncher>, usize) {
    let (stored, usage) = {
        let conn = db.lock();
        match id {
            Some(id) => (
                launchers::get(&conn, id).unwrap(),
                launcher_usage(&conn, id).unwrap(),
            ),
            None => (None, (false, Vec::new())),
        }
    };
    let shown = Cell::new(0);
    let result = save_launcher(db, id, stored, &usage, next.clone(), |prompt| {
        assert!(prompt.starts_with("Save this launcher?"), "{prompt}");
        shown.set(shown.get() + 1);
        async move { answer }
    })
    .await;
    (result, shown.get())
}

fn confirmed_at(db: &Db, id: &str) -> Option<i64> {
    db.lock()
        .query_row(
            "SELECT confirmedAt FROM launcher_confirmed WHERE launcherId=?",
            [id],
            |r| r.get(0),
        )
        .ok()
}

#[tokio::test]
async fn saving_a_launcher_records_only_what_its_dialog_showed() {
    let dir = TempDir::new("save-confirmed");
    let exe = dir.file("Hub/Hub.exe");
    let l = launcher("hub", &exe.to_string_lossy(), &["file"]);
    let db = Db::memory().unwrap();

    let (result, shown) = save(&db, None, &l, false).await;
    assert!(result.err().unwrap().contains("not saved"));
    assert_eq!(shown, 1);
    assert!(launchers::list(&db.lock()).unwrap().is_empty());
    assert_eq!(confirmations(&db), 0);
    let (result, shown) = save(&db, None, &l, true).await;
    let saved = result.unwrap();
    assert_eq!(shown, 1);
    assert!(launchers::is_confirmed(&db.lock(), &saved).unwrap());
    let first = confirmed_at(&db, "hub").unwrap();

    let mut renamed = saved.clone();
    renamed.name = "Hub 2".into();
    renamed.color = "#FF0000".into();
    let (result, shown) = save(&db, Some("hub"), &renamed, false).await;
    let renamed = result.unwrap();
    assert_eq!(shown, 0);
    assert_eq!(
        launchers::get(&db.lock(), "hub").unwrap().unwrap().name,
        "Hub 2"
    );
    assert_eq!(confirmations(&db), 1);
    assert_eq!(confirmed_at(&db, "hub"), Some(first));
    assert!(launchers::is_confirmed(&db.lock(), &renamed).unwrap());

    let mut changed = renamed.clone();
    changed.args_template = "--run {target}".into();
    let (result, shown) = save(&db, Some("hub"), &changed, false).await;
    assert!(result.err().unwrap().contains("not saved"));
    assert_eq!(shown, 1);
    assert_eq!(
        launchers::get(&db.lock(), "hub").unwrap(),
        Some(renamed.clone())
    );
    assert_eq!(confirmed_at(&db, "hub"), Some(first));
    assert!(launchers::is_confirmed(&db.lock(), &renamed).unwrap());
    assert!(!launchers::is_confirmed(&db.lock(), &changed).unwrap());

    let (result, shown) = save(&db, Some("hub"), &changed, true).await;
    let changed = result.unwrap();
    assert_eq!(shown, 1);
    assert_eq!(confirmations(&db), 1);
    assert!(launchers::is_confirmed(&db.lock(), &changed).unwrap());
    assert!(!launchers::is_confirmed(&db.lock(), &renamed).unwrap());

    let mut other = changed.clone();
    other.executable = dir.file("Other/Other.exe").to_string_lossy().into_owned();
    let stale = Some(renamed.clone());
    let usage = launcher_usage(&db.lock(), "hub").unwrap();
    let result = save_launcher(&db, Some("hub"), stale, &usage, other.clone(), |_| async {
        true
    })
    .await;
    assert!(result.err().unwrap().contains("changed in the meantime"));
    assert_eq!(
        launchers::get(&db.lock(), "hub").unwrap(),
        Some(changed.clone())
    );
    assert!(launchers::is_confirmed(&db.lock(), &changed).unwrap());
    assert!(!launchers::is_confirmed(&db.lock(), &other).unwrap());
}

#[test]
fn the_one_click_command_takes_only_the_game_and_the_launcher() {
    let source = include_str!("launcher_commands.rs");
    let start = source.find("pub async fn launchers_link(").unwrap();
    let end = start + source[start..].find(") -> CmdResult<LinkedGame>").unwrap();
    let params: Vec<&str> = source[start..end]
        .lines()
        .skip(1)
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    assert_eq!(
        params,
        [
            "app: AppHandle,",
            "window: WebviewWindow,",
            "state: State<'_, AppState>,",
            "game_id: String,",
            "launcher_id: String,"
        ]
    );
    let body =
        source[end..end + source[end..].find("notify_library").unwrap()].replace("\r\n", "\n");
    assert!(
        body.contains("None,\n        None,\n        String::new(),"),
        "{body}"
    );
}

fn open_first(id: &str, exe: &str) -> CustomLauncher {
    launchers::validate(CustomLauncher {
        start_mode: launchers::StartMode::OpenFirst,
        args_template: "--open {target}".into(),
        ..launcher(id, exe, &["file", "folder"])
    })
    .unwrap()
}

#[tokio::test]
async fn changing_the_start_mode_asks_with_the_new_modes_wording() {
    let dir = TempDir::new("save-mode");
    let exe = dir.file("Hub/Game Hub.exe");
    let through = CustomLauncher {
        args_template: "--open {target}".into(),
        ..launcher("retro", &exe.to_string_lossy(), &["file", "folder"])
    };
    let db = Db::memory().unwrap();
    let (result, _) = save(&db, None, &through, true).await;
    let through = result.unwrap();
    assert!(launchers::is_confirmed(&db.lock(), &through).unwrap());

    let next = CustomLauncher {
        start_mode: launchers::StartMode::OpenFirst,
        ..through.clone()
    };
    let prompt = launchers::confirmation_prompt(&next).unwrap();
    assert!(prompt.contains("on its own (no arguments)"), "{prompt}");
    let (result, shown) = save(&db, Some("retro"), &next, false).await;
    assert!(result.is_err());
    assert_eq!(shown, 1);
    assert_eq!(
        launchers::get(&db.lock(), "retro").unwrap(),
        Some(through.clone())
    );
    let (result, shown) = save(&db, Some("retro"), &next, true).await;
    let saved = result.unwrap();
    assert_eq!(shown, 1);
    assert_eq!(saved.start_mode, launchers::StartMode::OpenFirst);
    assert!(launchers::is_confirmed(&db.lock(), &saved).unwrap());
    assert!(!launchers::is_confirmed(&db.lock(), &through).unwrap());
    let (result, shown) = save(&db, Some("retro"), &through, true).await;
    assert!(result.is_ok());
    assert_eq!(shown, 1);
}

#[tokio::test]
async fn linking_to_an_open_first_launcher_shows_what_runs_and_then_takes_one_click() {
    let dir = TempDir::new("link-open-first");
    let exe = dir.file("Hub/Game Hub.exe");
    let a_exe = dir.file("PC Game/00356/Cairn.exe");
    let b_exe = dir.file("PC Game/00357/Other.exe");
    let l = open_first("retro", &exe.to_string_lossy());
    let a = game("a", vec![local_route(&a_exe)]);
    let b = game("b", vec![local_route(&b_exe)]);
    let folder_game = game(
        "f",
        vec![GameRoute {
            source_id: "steam".into(),
            store: "Steam".into(),
            launch_target: "steam://rungameid/1".into(),
            install_path: Some(dir.dir("Steam/F").to_string_lossy().into_owned()),
            installed: Some(true),
            ..Default::default()
        }],
    );
    let db = library(&[&l], &[&a, &b, &folder_game]);
    let shown = Cell::new(0);
    let ask = |prompt: String| {
        assert!(
            prompt.starts_with("When you play this game, GameLobbies opens:"),
            "{prompt}"
        );
        assert!(prompt.contains("on its own (no arguments)"), "{prompt}");
        assert!(!prompt.contains("--open"), "{prompt}");
        shown.set(shown.get() + 1);
        async { true }
    };
    let result = assign_game(&db, "a", "retro", None, None, String::new(), ask).await;
    assert!(result.unwrap().asked);
    assert_eq!(shown.get(), 1);
    assert!(launchers::is_confirmed(&db.lock(), &l).unwrap());
    let route = stored(&db, "a").routes[0].clone();
    assert_eq!(route.source_id, "launcher:retro");
    assert_eq!(route.launch_target, a_exe.to_string_lossy());
    let result = assign_game(&db, "b", "retro", None, None, String::new(), |_| async {
        panic!("no dialog")
    })
    .await;
    assert!(!result.unwrap().asked);
    let e = assign_game(&db, "f", "retro", None, None, String::new(), |_| async {
        true
    })
    .await
    .err()
    .unwrap();
    assert!(e.contains("folder"), "{e}");
    assert_eq!(stored(&db, "f").routes, folder_game.routes);

    let host = crate::links::launcher_host(&l, &route).unwrap();
    assert_eq!(host.program, a_exe.to_string_lossy());
    assert!(host.base.is_empty());
    assert!(host.launcher.is_none());
    let own = crate::links::args_host(&db.lock(), &local_route(&a_exe)).unwrap();
    assert_eq!(host, own);
}

#[tokio::test]
async fn an_open_first_link_to_another_launchers_file_always_asks() {
    let dir = TempDir::new("link-other-launcher");
    let exe = dir.file("Hub/Game Hub.exe");
    let hub_exe = dir.file("Hub/Hub.exe");
    let a_exe = dir.file("Hub Games/Cairn/Cairn.exe");
    let b_exe = dir.file("PC Game/00357/Other.exe");
    let l = open_first("retro", &exe.to_string_lossy());
    let hub = launcher("hub", &hub_exe.to_string_lossy(), &["file"]);
    let hub_route = GameRoute {
        source_id: launchers::source_id("hub"),
        store: "Custom".into(),
        launch_target: a_exe.to_string_lossy().into_owned(),
        installed: Some(true),
        ..Default::default()
    };
    let a = game("a", vec![hub_route.clone()]);
    let b = game("b", vec![local_route(&b_exe)]);
    let db = library(&[&l, &hub], &[&a, &b]);
    launchers::record_confirmed(&db.lock(), &l).unwrap();
    assert!(launchers::takes_another_launchers_file(&l, &hub_route));

    let shown = Cell::new(0);
    let ask = |answer: bool| {
        let shown = &shown;
        move |prompt: String| {
            assert!(
                prompt.contains("belongs to another launcher's game"),
                "{prompt}"
            );
            assert!(prompt.contains("always asks first"), "{prompt}");
            assert!(!prompt.contains("without asking again"), "{prompt}");
            shown.set(shown.get() + 1);
            async move { answer }
        }
    };
    let e = assign_game(&db, "a", "retro", None, None, String::new(), ask(false))
        .await
        .err()
        .unwrap();
    assert!(e.contains("was not added"), "{e}");
    assert_eq!(shown.get(), 1);
    assert_eq!(stored(&db, "a").routes, a.routes);
    launchers::forget_confirmed(&db.lock(), "retro").unwrap();
    let assigned = assign_game(&db, "a", "retro", None, None, String::new(), ask(true))
        .await
        .unwrap();
    assert!(assigned.asked);
    assert_eq!(shown.get(), 2);
    assert!(!launchers::is_confirmed(&db.lock(), &l).unwrap());
    assert_eq!(confirmations(&db), 0);
    assert_eq!(stored(&db, "a").routes[0].source_id, "launcher:retro");
    let assigned = assign_game(&db, "b", "retro", None, None, String::new(), |prompt| {
        assert!(prompt.contains("without asking again"), "{prompt}");
        async { true }
    })
    .await
    .unwrap();
    assert!(assigned.asked);
    assert!(launchers::is_confirmed(&db.lock(), &l).unwrap());
}

#[tokio::test]
async fn an_open_first_launchers_own_games_and_through_launchers_are_unaffected() {
    let dir = TempDir::new("link-own-launcher");
    let exe = dir.file("Hub/Game Hub.exe");
    let hub_exe = dir.file("Hub/Hub.exe");
    let own_exe = dir.file("Retro Games/Cairn/Cairn.exe");
    let other_exe = dir.file("Retro Games/Sly/Sly.exe");
    let l = open_first("retro", &exe.to_string_lossy());
    let own_route = GameRoute {
        source_id: launchers::source_id("retro"),
        store: "Custom".into(),
        launch_target: own_exe.to_string_lossy().into_owned(),
        installed: Some(true),
        ..Default::default()
    };
    assert!(!launchers::takes_another_launchers_file(&l, &own_route));
    let unnamed = GameRoute {
        source_id: "launcher:".into(),
        ..own_route.clone()
    };
    assert!(launchers::takes_another_launchers_file(&l, &unnamed));
    assert!(!launchers::takes_another_launchers_file(
        &l,
        &local_route(&own_exe)
    ));
    let hub = launcher("hub", &hub_exe.to_string_lossy(), &["file"]);
    assert!(!launchers::takes_another_launchers_file(&hub, &own_route));
    let own = game("own", vec![own_route.clone()]);
    let db = library(&[&l, &hub], &[&own]);
    launchers::record_confirmed(&db.lock(), &hub).unwrap();
    let assigned = assign_game(&db, "own", "hub", None, None, String::new(), |_| async {
        panic!("no dialog")
    })
    .await
    .unwrap();
    assert!(!assigned.asked);
    let other = game(
        "other",
        vec![GameRoute {
            launch_target: other_exe.to_string_lossy().into_owned(),
            ..own_route
        }],
    );
    db::save_game(&db.lock(), &GamePatch::from(&other)).unwrap();
    let e = assign_game(
        &db,
        "other",
        "retro",
        None,
        None,
        String::new(),
        |_| async { panic!("no dialog") },
    )
    .await
    .err()
    .unwrap();
    assert!(e.contains("already listed"), "{e}");
}

#[tokio::test]
async fn an_open_first_link_says_a_rom_starts_with_its_emulator() {
    let dir = TempDir::new("link-open-first-rom");
    let exe = dir.file("Hub/Game Hub.exe");
    let rom = dir.file("Roms/GBA/Cairn Quest.gba");
    let l = open_first("retro", &exe.to_string_lossy());
    let rom_route = GameRoute {
        source_id: crate::local::ROM_SOURCE.into(),
        store: "Emulator".into(),
        launch_target: rom.to_string_lossy().into_owned(),
        system: Some("gba".into()),
        installed: Some(true),
        ..Default::default()
    };
    let g = game("g", vec![rom_route.clone()]);
    let h = game("h", vec![rom_route.clone()]);
    let db = library(&[&l], &[&g, &h]);
    let result = assign_game(&db, "g", "retro", None, None, String::new(), |prompt| {
        assert!(
            prompt.contains("Then it starts the game directly: its ROM, with the emulator set up for its system (none is set up yet"),
            "{prompt}"
        );
        assert!(!prompt.contains("from its own file:"), "{prompt}");
        async { false }
    })
    .await;
    assert!(result.is_err());
    let emulator = dir.file("mGBA/mGBA.exe");
    let profile =
        crate::emulators::new_profile(&emulator, crate::catalog::known_emulator("mgba").unwrap());
    db::save_emulator(&db.lock(), &profile).unwrap();
    let name = profile.name.clone();
    let result = assign_game(&db, "h", "retro", None, None, String::new(), |prompt| {
        assert!(
            prompt.contains(&format!(
                "Then it starts the game directly: its ROM, with the emulator {name}:"
            )),
            "{prompt}"
        );
        async { true }
    })
    .await;
    assert!(result.unwrap().asked);
}
