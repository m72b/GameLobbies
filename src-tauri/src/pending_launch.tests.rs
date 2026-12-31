use super::*;

fn pending(game: &str) -> Pending {
    Pending {
        game_id: game.into(),
        launcher_id: "heroic".into(),
        launcher_name: "Heroic".into(),
        program: r"D:\Launchers\Heroic\Heroic.exe".into(),
        start_mode: StartMode::OpenFirst,
        route: GameRoute {
            source_id: "launcher:heroic".into(),
            store: "Custom".into(),
            launch_target: "hk".into(),
            ..Default::default()
        },
    }
}

#[test]
fn continue_finds_only_the_route_that_was_checked() {
    let checked = pending("a").route;
    let with = |args: Option<&str>, installed: Option<bool>| GameRoute {
        launch_args: args.map(str::to_owned),
        installed,
        ..checked.clone()
    };
    let game = |routes: Vec<GameRoute>| Game {
        id: "a".into(),
        routes,
        ..Default::default()
    };
    let other = GameRoute {
        source_id: "steam".into(),
        ..Default::default()
    };
    assert_eq!(
        route_index(&game(vec![other.clone(), with(None, Some(true))]), &checked),
        Some(1),
        "install state may change"
    );
    assert_eq!(
        route_index(&game(vec![with(Some(r#"["-x"]"#), None)]), &checked),
        None
    );
    let with_args = with(Some(r#"["-x"]"#), None);
    assert_eq!(
        route_index(&game(vec![with(Some(r#"["-y"]"#), None)]), &with_args),
        None
    );
    assert_eq!(route_index(&game(vec![with(None, None)]), &with_args), None);
    assert_eq!(route_index(&game(vec![other]), &checked), None);
}

#[test]
fn continue_needs_the_same_open_first_launcher() {
    let p = pending("a");
    let now = CustomLauncher {
        id: "heroic".into(),
        name: "Heroic".into(),
        icon_kind: "builtin".into(),
        icon_value: "rocket".into(),
        color: "#4f8cff".into(),
        executable: p.program.clone(),
        args_template: String::new(),
        target_kind: "file".into(),
        target_kinds: vec!["file".into()],
        working_dir: None,
        start_mode: StartMode::OpenFirst,
        sort_order: 0,
        created_at: 1,
        available: false,
    };
    assert!(check_launcher(&p, Some(&now)).is_ok());
    assert!(check_launcher(&p, None).is_err(), "deleted");
    let through = CustomLauncher {
        start_mode: StartMode::Through,
        ..now.clone()
    };
    assert!(check_launcher(&p, Some(&through)).is_err());
    let moved = CustomLauncher {
        executable: r"D:\Other\Heroic.exe".into(),
        ..now.clone()
    };
    assert!(check_launcher(&p, Some(&moved)).is_err());
    let old = Pending {
        start_mode: StartMode::Through,
        ..p.clone()
    };
    assert!(check_launcher(&old, Some(&through)).is_err());
}

#[test]
fn a_pending_launch_is_taken_once() {
    let launches = PendingLaunches::default();
    let token = launches.begin(pending("a"));
    assert_eq!(token.len(), 32);
    assert_eq!(launches.peek(&token).unwrap().game_id, "a");
    assert_eq!(launches.take("a", &token).unwrap(), pending("a"));
    assert!(launches.take("a", &token).is_err(), "one-shot");
    assert!(launches.peek(&token).is_none());
    assert!(launches.take("a", "").is_err());
    assert!(launches.take("a", "not-a-token").is_err());
}

#[test]
fn a_pending_launch_is_bound_to_its_game() {
    let launches = PendingLaunches::default();
    let a = launches.begin(pending("a"));
    let b = launches.begin(pending("b"));
    assert!(launches.take("b", &a).is_err(), "a's id can't launch b");
    assert!(launches.take("a", &b).is_err(), "b's id can't launch a");
    assert_eq!(launches.take("a", &a).unwrap().game_id, "a");
    assert_eq!(launches.take("b", &b).unwrap().game_id, "b");
}

#[test]
fn a_pending_launch_expires_and_is_replaced_per_game() {
    let launches = PendingLaunches::default();
    let start = Instant::now();
    let token = launches.begin_at(pending("a"), start);
    let almost = start + PENDING_LIFETIME - Duration::from_secs(1);
    assert!(launches.peek_at(&token, almost).is_some());
    assert!(launches
        .take_at("a", &token, start + PENDING_LIFETIME)
        .is_err());
    assert!(
        launches.peek_at(&token, start).is_none(),
        "expired ones are dropped"
    );

    let first = launches.begin_at(pending("a"), start);
    let second = launches.begin_at(pending("a"), start);
    assert_ne!(first, second);
    assert!(launches.take_at("a", &first, start).is_err());
    assert!(launches.take_at("a", &second, start).is_ok());

    let token = launches.begin(pending("a"));
    assert!(launches.cancel(&token));
    assert!(!launches.cancel(&token));
    assert!(launches.take("a", &token).is_err());
}
