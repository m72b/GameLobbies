use super::*;

fn route(source: &str, store: &str, target: &str) -> GameRoute {
    GameRoute {
        source_id: source.into(),
        store: store.into(),
        launch_target: target.into(),
        installed: Some(true),
        ..Default::default()
    }
}

fn xbox(package: &str) -> GameRoute {
    let aumid = format!("{package}_8wekyb3d8bbwe!App");
    GameRoute {
        app_id: Some(aumid.clone()),
        ..route("xbox-appx", "Xbox", &format!("shell:AppsFolder\\{aumid}"))
    }
}

fn game(id: &str, title: &str, routes: Vec<GameRoute>) -> Game {
    Game {
        id: id.into(),
        title: title.into(),
        store: routes.first().map(|r| r.store.clone()).unwrap_or_default(),
        routes,
        ..Default::default()
    }
}

fn put(conn: &mut Connection, games: &[Game]) {
    for g in games {
        db::save_game(conn, &GamePatch::from(g)).unwrap();
    }
}

fn rref(game: &Game, index: usize) -> RouteRef {
    RouteRef {
        index,
        source_id: game.routes[index].source_id.clone(),
        launch_target: game.routes[index].launch_target.clone(),
    }
}

fn choices(keep: &str) -> LinkChoices {
    LinkChoices {
        keep: keep.into(),
        title_from: keep.into(),
        custom_title: None,
        cover_from: keep.into(),
        hero_from: keep.into(),
        notes_from: keep.into(),
        status_from: None,
        review_from: None,
        igdb_from: keep.into(),
        favorite: false,
    }
}

fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn edition_names_come_from_titles_next_to_the_shared_title() {
    assert_eq!(
        edition_name("Minecraft: Java Edition", "Minecraft").as_deref(),
        Some("Java Edition")
    );
    assert_eq!(
        edition_name("Minecraft for Windows", "Minecraft").as_deref(),
        Some("Windows")
    );
    assert_eq!(
        edition_name("Minecraft (Bedrock Edition)", "Minecraft").as_deref(),
        Some("Bedrock Edition")
    );
    assert_eq!(
        edition_name("MINECRAFT", "Minecraft"),
        None,
        "the same game name"
    );
    assert_eq!(
        edition_name("Dungeons", "Minecraft").as_deref(),
        Some("Dungeons"),
        "another title is used whole"
    );
    let long = "x".repeat(200);
    assert_eq!(
        edition_name(&long, "Minecraft").unwrap().chars().count(),
        MAX_ROUTE_NAME
    );
    assert_eq!(
        edition_name("Minecraft:\u{202e} Java\nEdition", "Minecraft").as_deref(),
        Some("Java Edition"),
        "cleaned"
    );
}

#[test]
fn same_store_routes_get_names_from_the_package_or_exe() {
    assert_eq!(
        route_hint(&xbox("Microsoft.MinecraftUWP")).as_deref(),
        Some("Bedrock Edition")
    );
    assert_eq!(
        route_hint(&xbox("Microsoft.4297127D64EC6")).as_deref(),
        Some("Java Edition")
    );
    assert_eq!(route_hint(&xbox("Contoso.Unknown")), None);
    assert_eq!(
        route_hint(&route("local", "Custom", r"C:\Games\Doom\gzdoom.exe")).as_deref(),
        Some("gzdoom")
    );
    assert_eq!(
        route_hint(&route("steam", "Steam", "steam://rungameid/1")),
        None
    );
    let mut named = vec![
        (
            "Minecraft".to_string(),
            vec![xbox("Microsoft.4297127D64EC6")],
        ),
        (
            "Minecraft".to_string(),
            vec![xbox("Microsoft.MinecraftUWP")],
        ),
        (
            "Minecraft".to_string(),
            vec![GameRoute {
                name: Some("Mine".into()),
                ..xbox("Microsoft.MinecraftUWP")
            }],
        ),
    ];
    suggest_names(&mut named, "Minecraft");
    assert_eq!(named[0].1[0].name.as_deref(), Some("Java Edition"));
    assert_eq!(named[1].1[0].name.as_deref(), Some("Bedrock Edition"));
    assert_eq!(named[2].1[0].name.as_deref(), Some("Mine"));
    let mut apart = vec![
        (
            "Hades".to_string(),
            vec![route("steam", "Steam", "steam://rungameid/1")],
        ),
        (
            "Hades".to_string(),
            vec![route("local", "Custom", r"C:\G\Hades.exe")],
        ),
    ];
    suggest_names(&mut apart, "Hades");
    assert!(apart.iter().all(|(_, r)| r[0].name.is_none()));
}

fn minecraft(conn: &mut Connection) -> (Game, Game) {
    let java = game(
        "xbox:java",
        "Minecraft Launcher",
        vec![xbox("Microsoft.4297127D64EC6")],
    );
    let bedrock = game(
        "xbox:bedrock",
        "Minecraft for Windows",
        vec![xbox("Microsoft.MinecraftUWP")],
    );
    put(conn, &[java.clone(), bedrock.clone()]);
    (java, bedrock)
}

#[test]
fn minecraft_editions_link_into_named_xbox_routes() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    minecraft(&mut conn);
    let ids = ids(&["xbox:java", "xbox:bedrock"]);
    let p = preview(&conn, &ids, Some("Minecraft")).unwrap();
    assert_eq!(p.routes.len(), 2);
    assert!(p.conflicts.title);
    let mut c = choices("xbox:java");
    c.custom_title = Some("  Minecraft \n".into());
    link(&mut conn, &ids, Some(&c)).unwrap();
    let linked = db::get_game(&conn, "xbox:java").unwrap().unwrap();
    assert_eq!(linked.title, "Minecraft");
    let names: Vec<_> = linked
        .routes
        .iter()
        .map(|r| (r.store.as_str(), r.name.as_deref()))
        .collect();
    assert_eq!(
        names,
        [
            ("Xbox", Some("Java Edition")),
            ("Xbox", Some("Bedrock Edition"))
        ]
    );
    assert!(db::get_game(&conn, "xbox:bedrock").unwrap().is_none());
    put(
        &mut conn,
        &[
            game(
                "s1",
                "Hades",
                vec![route("steam", "Steam", "steam://rungameid/1")],
            ),
            game(
                "s2",
                "Hades: Demo",
                vec![route("steam", "Steam", "steam://rungameid/2")],
            ),
        ],
    );
    link(&mut conn, &ids_of(&["s1", "s2"]), Some(&choices("s1"))).unwrap();
    let hades = db::get_game(&conn, "s1").unwrap().unwrap();
    let names: Vec<_> = hades.routes.iter().map(|r| r.name.as_deref()).collect();
    assert_eq!(names, [None, Some("Demo")]);
    drop(conn);
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    put(
        &mut conn,
        &[
            game("a", "Minecraft", vec![xbox("Microsoft.4297127D64EC6")]),
            game("b", "Minecraft", vec![xbox("Microsoft.MinecraftUWP")]),
        ],
    );
    let p = preview(&conn, &ids_of(&["a", "b"]), None).unwrap();
    let names: Vec<_> = p
        .routes
        .iter()
        .map(|r| (r.name.as_deref(), r.suggested))
        .collect();
    assert_eq!(
        names,
        [
            (Some("Java Edition"), true),
            (Some("Bedrock Edition"), true)
        ]
    );
    link(&mut conn, &ids_of(&["a", "b"]), Some(&choices("a"))).unwrap();
    let linked = db::get_game(&conn, "a").unwrap().unwrap();
    let labels: Vec<_> = linked.routes.iter().map(route_display).collect();
    assert_eq!(labels, ["Xbox · Java Edition", "Xbox · Bedrock Edition"]);
}

fn ids_of(list: &[&str]) -> Vec<String> {
    ids(list)
}

fn rich(conn: &mut Connection) {
    let a = Game {
        favorite: false,
        cover: Some("lobby-cover://a.png".into()),
        default_cover: Some("https://img/a.png".into()),
        playtime_seconds: Some(3_600),
        ..game(
            "a",
            "Hades",
            vec![route("steam", "Steam", "steam://rungameid/1145360")],
        )
    };
    let b = Game {
        favorite: true,
        hidden: false,
        cover: Some("lobby-cover://b.png".into()),
        default_cover: Some("https://img/b.png".into()),
        playtime_seconds: Some(600),
        genre: Some("Roguelike".into()),
        ..game(
            "b",
            "Hades (Epic)",
            vec![route(
                "epic",
                "Epic Games",
                "com.epicgames.launcher://apps/x?action=launch",
            )],
        )
    };
    put(conn, &[a, b]);
    crate::notes::set_notes(conn, "a", "notes of a").unwrap();
    crate::notes::set_notes(conn, "b", "notes of b").unwrap();
    db::insert_session(conn, "a", 1_000, 3_600, "launch").unwrap();
    db::insert_session(conn, "b", 2_000, 600, "launch").unwrap();
    conn.execute(
        "INSERT INTO game_page_custom(gameId,hero,logo,logoPosition,logoScale,updatedAt) VALUES('b','lobby-cover://hero-b.png',NULL,'bottom-left',1,1)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO game_metadata(gameId,igdbId,json,fetchedAt,source) VALUES('b',7,'{\"name\":\"Hades\"}',1,'user')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO game_screenshots(id,gameId,file,hash,width,height,addedAt) VALUES('s1','b','s1.png','h1',1,1,1)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO game_memories(gameId,date,text,createdAt) VALUES('b','2026-01-01','first run',1)",
        [],
    )
    .unwrap();
}

fn notes_of(conn: &Connection, id: &str) -> Option<String> {
    conn.query_row("SELECT notes FROM game_notes WHERE gameId=?", [id], |r| {
        r.get(0)
    })
    .optional()
    .unwrap()
}

fn sessions_of(conn: &Connection, id: &str) -> i64 {
    count(
        conn,
        "SELECT COUNT(*) FROM play_sessions WHERE gameId=?",
        id,
    )
    .unwrap()
}

#[test]
fn preview_shows_the_conflicts_and_linking_keeps_everything() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    rich(&mut conn);
    let ids = ids(&["a", "b"]);
    let p = preview(&conn, &ids, None).unwrap();
    assert_eq!(
        p.conflicts,
        Conflicts {
            title: false,
            cover: true,
            hero: false,
            notes: true,
            status: false,
            review: false,
            igdb: false,
            favorite: true
        }
    );
    assert_eq!(p.defaults.hero_from, "b", "only b has page art");
    assert_eq!(
        p.defaults.igdb_from, "b",
        "b's match was chosen by the user"
    );
    assert!(p.defaults.favorite);
    assert_eq!((p.playtime_seconds, p.sessions), (4_200, 2));
    let mut c = p.defaults.clone();
    c.cover_from = "b".into();
    c.notes_from = "b".into();
    c.favorite = false;
    link(&mut conn, &ids, Some(&c)).unwrap();
    let g = db::get_game(&conn, "a").unwrap().unwrap();
    assert_eq!(g.routes.len(), 2);
    assert_eq!(g.cover.as_deref(), Some("lobby-cover://b.png"));
    assert!(!g.favorite);
    assert_eq!(g.playtime_seconds, Some(4_200));
    assert_eq!(g.genre.as_deref(), Some("Roguelike"));
    assert_eq!(sessions_of(&conn, "a"), 2);
    assert_eq!(notes_of(&conn, "a").as_deref(), Some("notes of b"));
    assert_eq!(notes_of(&conn, "b").as_deref(), Some("notes of a"));
    assert!(has_row(&conn, Part::Hero, "a").unwrap());
    assert!(has_user_igdb(&conn, "a").unwrap());
    assert_eq!(
        count(
            &conn,
            "SELECT COUNT(*) FROM game_screenshots WHERE gameId=?",
            "a"
        )
        .unwrap(),
        1
    );
    assert_eq!(
        count(
            &conn,
            "SELECT COUNT(*) FROM game_memories WHERE gameId=?",
            "a"
        )
        .unwrap(),
        1
    );
    let records = records_of(&conn, "a").unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].member_id, "b");
    assert!(records[0].snapshot.took.contains(&"notes".to_string()));
}

#[test]
fn unlinking_restores_the_entry_with_its_data() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    rich(&mut conn);
    let ids = ids(&["a", "b"]);
    let mut c = preview(&conn, &ids, None).unwrap().defaults;
    c.notes_from = "b".into();
    c.custom_title = Some("Hades".into());
    link(&mut conn, &ids, Some(&c)).unwrap();
    db::insert_session(&conn, "a", 9_000, 60, "launch").unwrap();
    db::add_tracked_playtime(&conn, "a", 60, 9_000).unwrap();
    let g = db::get_game(&conn, "a").unwrap().unwrap();
    let epic = g.routes.iter().position(|r| r.source_id == "epic").unwrap();
    let p = unlink_preview(&conn, "a", &rref(&g, epic)).unwrap();
    assert!(p.restores);
    assert_eq!(
        (p.title.as_str(), p.sessions, p.playtime_seconds),
        ("Hades (Epic)", 1, 600)
    );
    let new_id = unlink(&mut conn, "a", &rref(&g, epic)).unwrap();
    assert_eq!(new_id, "b");
    let a = db::get_game(&conn, "a").unwrap().unwrap();
    let b = db::get_game(&conn, "b").unwrap().unwrap();
    assert_eq!(a.routes.len(), 1);
    assert_eq!(b.routes[0].source_id, "epic");
    assert_eq!(
        (b.title.as_str(), b.favorite, b.cover.as_deref()),
        ("Hades (Epic)", true, Some("lobby-cover://b.png"))
    );
    assert_eq!(b.playtime_seconds, Some(600));
    assert_eq!(
        a.playtime_seconds,
        Some(3_660),
        "the session played after linking stays"
    );
    assert_eq!((sessions_of(&conn, "a"), sessions_of(&conn, "b")), (2, 1));
    assert_eq!(notes_of(&conn, "a").as_deref(), Some("notes of a"));
    assert_eq!(notes_of(&conn, "b").as_deref(), Some("notes of b"));
    assert!(has_row(&conn, Part::Hero, "b").unwrap() && !has_row(&conn, Part::Hero, "a").unwrap());
    assert!(has_user_igdb(&conn, "b").unwrap() && !has_user_igdb(&conn, "a").unwrap());
    assert_eq!(
        count(
            &conn,
            "SELECT COUNT(*) FROM game_screenshots WHERE gameId=?",
            "b"
        )
        .unwrap(),
        1
    );
    assert_eq!(
        count(
            &conn,
            "SELECT COUNT(*) FROM game_memories WHERE gameId=?",
            "b"
        )
        .unwrap(),
        1
    );
    assert!(records_of(&conn, "a").unwrap().is_empty());
    let resolved: String = conn
        .query_row(
            "SELECT resolution FROM scan_review WHERE key='health-duplicate:a,b'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(resolved, "kept-separate");
}

#[test]
fn a_route_that_was_never_linked_splits_off_without_personal_data() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    let g = Game {
        favorite: true,
        cover: Some("lobby-cover://mine.png".into()),
        default_cover: Some("https://img/x.png".into()),
        playtime_seconds: Some(500),
        ..game(
            "g",
            "Doom",
            vec![
                route("steam", "Steam", "steam://rungameid/2280"),
                GameRoute {
                    name: Some("GZDoom".into()),
                    ..route("local", "Custom", r"C:\Doom\gzdoom.exe")
                },
            ],
        )
    };
    put(&mut conn, std::slice::from_ref(&g));
    crate::notes::set_notes(&conn, "g", "mine").unwrap();
    let new_id = unlink(&mut conn, "g", &rref(&g, 1)).unwrap();
    let split = db::get_game(&conn, &new_id).unwrap().unwrap();
    assert_eq!(split.title, "Doom (GZDoom)");
    assert_eq!(split.routes[0].name.as_deref(), Some("GZDoom"));
    assert!(!split.favorite);
    assert_eq!(split.cover.as_deref(), Some("https://img/x.png"));
    let left = db::get_game(&conn, "g").unwrap().unwrap();
    assert_eq!(left.routes.len(), 1);
    assert_eq!(left.playtime_seconds, Some(500));
    assert_eq!(notes_of(&conn, "g").as_deref(), Some("mine"));
    assert!(unlink(&mut conn, "g", &rref(&left, 0)).is_err());
}

#[test]
fn route_references_must_match_the_stored_route() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    minecraft(&mut conn);
    let java = db::get_game(&conn, "xbox:java").unwrap().unwrap();
    let good = rref(&java, 0);
    for bad in [
        RouteRef {
            launch_target: r"C:\evil.exe".into(),
            ..good.clone()
        },
        RouteRef {
            source_id: "local".into(),
            ..good.clone()
        },
        RouteRef {
            index: 3,
            ..good.clone()
        },
        RouteRef {
            index: 500,
            ..good.clone()
        },
    ] {
        assert!(rename_route(&conn, "xbox:java", &bad, Some("x".into())).is_err());
        assert!(unlink(&mut conn, "xbox:java", &bad).is_err());
        assert!(set_args(&conn, "xbox:java", &bad, None).is_err());
    }
    assert_eq!(db::get_game(&conn, "xbox:java").unwrap().unwrap(), java);
    let forged = serde_json::json!({
        "keep": "xbox:java", "titleFrom": "xbox:java", "coverFrom": "xbox:java", "heroFrom": "xbox:java",
        "notesFrom": "xbox:java", "igdbFrom": "xbox:java", "favorite": false,
        "routes": [{"sourceId": "local", "store": "Custom", "launchTarget": "C:\\evil.exe"}]
    });
    assert!(serde_json::from_value::<LinkChoices>(forged).is_err());
    let forged_ref = serde_json::json!({"index": 0, "sourceId": "xbox-appx", "launchTarget": "x", "launchArgs": "--inspect"});
    assert!(serde_json::from_value::<RouteRef>(forged_ref).is_err());
    let mut c = choices("xbox:java");
    c.cover_from = "elsewhere".into();
    assert!(link(&mut conn, &ids(&["xbox:java", "xbox:bedrock"]), Some(&c)).is_err());
    assert!(link(
        &mut conn,
        &ids(&["xbox:java", "xbox:java"]),
        Some(&choices("xbox:java"))
    )
    .is_err());
    assert!(link(&mut conn, &ids(&["xbox:java"]), Some(&choices("xbox:java"))).is_err());
}

#[test]
fn renaming_is_display_only() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    let (java, _) = minecraft(&mut conn);
    let identity = db::route_identity(&java.routes[0]);
    let name = validation::route_name("  Java\u{202e}\n Edition\t").unwrap();
    assert_eq!(name.as_deref(), Some("Java Edition"));
    assert!(validation::route_name(&"x".repeat(MAX_ROUTE_NAME + 1)).is_err());
    assert_eq!(validation::route_name("  ").unwrap(), None);
    rename_route(&conn, "xbox:java", &rref(&java, 0), name).unwrap();
    let renamed = db::get_game(&conn, "xbox:java").unwrap().unwrap();
    assert_eq!(renamed.routes[0].name.as_deref(), Some("Java Edition"));
    assert_eq!(db::route_identity(&renamed.routes[0]), identity);
    let mut sent = renamed.routes.clone();
    sent[0].name = Some("Anything".into());
    assert!(validation::check_renderer_routes(&java.routes, &sent).is_ok());
    sent[0].launch_target = r"C:\evil.exe".into();
    assert!(validation::check_renderer_routes(&java.routes, &sent).is_err());
    let scanned = xbox("Microsoft.4297127D64EC6");
    assert_eq!(
        db::merge_route(&renamed.routes[0], &scanned)
            .name
            .as_deref(),
        Some("Java Edition")
    );
    let _ = &mut conn;
}

fn local_game(conn: &mut Connection, exe: &str) -> Game {
    let g = game(
        "local:x",
        "Doom",
        vec![
            route("local", "Custom", exe),
            route("steam", "Steam", "steam://rungameid/2280"),
        ],
    );
    put(conn, std::slice::from_ref(&g));
    g
}

#[test]
fn launch_options_only_where_the_exe_is_started_directly() {
    let exe = r"C:\Games\Doom\gzdoom.exe";
    let local = route("local", "Custom", exe);
    assert_eq!(prepare_args(&local, "  ").unwrap(), None);
    assert_eq!(
        prepare_args(&local, r#"-width 1920 +map E1M1 -config "cfg\my doom.ini""#)
            .unwrap()
            .unwrap(),
        [
            "-width",
            "1920",
            "+map",
            "E1M1",
            "-config",
            r"cfg\my doom.ini"
        ]
    );
    for bad in [
        "-x & calc.exe",
        "--inspect=9229",
        "--remote-debugging-port=1",
        r"-file C:\Windows\evil.dll",
        r"-file ..\..\evil.dll",
        r"-file \\host\share\x",
        "-a\u{ff3c}b",
        "-x\n-y",
        "-x %PATH%",
        "\"unclosed",
    ] {
        assert!(
            prepare_args(&local, bad).is_err(),
            "{bad} should be refused"
        );
    }
    assert!(prepare_args(&local, &"-x ".repeat(1_000)).is_err());
    let refused = [
        route("steam", "Steam", "steam://rungameid/1"),
        xbox("Microsoft.MinecraftUWP"),
        GameRoute {
            system: Some("snes".into()),
            ..route("rom", "Emulator", r"C:\Roms\a.sfc")
        },
        route("launcher:abc", "Custom", r"C:\Games\x.exe"),
        route("local", "Custom", r"C:\Games\x.lnk"),
        route("local", "Custom", "steam://rungameid/1"),
        route("gog-galaxy", "GOG", r"C:\GOG\GalaxyClient.exe"),
    ];
    for r in &refused {
        assert!(
            prepare_args(r, "-x").is_err(),
            "{} should be refused",
            r.launch_target
        );
        assert!(prepare_args(r, "").is_err());
    }
}

#[test]
fn launch_options_refuse_proxy_options_and_split_values() {
    let local = route("local", "Custom", r"C:\Games\Doom\gzdoom.exe");
    for bad in [
        "--proxy-server=evil.example",
        "--proxy-pac-url=http://evil.example/p.pac",
        r#"--host-rules="MAP * evil.example""#,
        "--host-resolver-rules=x",
        "--ignore-certificate-errors",
        "--disable-gpu-sandbox",
        "--require=x.js",
        r"a;\Windows\x.dll",
        r"--x=a,\Windows\x.dll",
        r"--x=ok;C:\Elsewhere\x.dll",
    ] {
        assert!(
            prepare_args(&local, bad).is_err(),
            "{bad} should be refused"
        );
    }
    assert!(prepare_args(&local, r"--list=a,b;c --map=cfg\a.ini").is_ok());
}

#[test]
fn launch_options_are_refused_for_shells_interpreters_and_windows_programs() {
    for exe in [
        r"C:\Windows\System32\cmd.exe",
        r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe",
        r"C:\Windows\notepad.exe",
        r"c:\WINDOWS\system32\mshta.exe",
        r"C:\Tools\pwsh.exe",
        r"C:\Tools\wscript.exe",
        r"C:\Tools\cscript.exe",
        r"C:\Tools\rundll32.exe",
        r"C:\Tools\regsvr32.exe",
        r"C:\Tools\msiexec.exe",
        r"C:\Tools\python.exe",
        r"C:\Tools\Python311\python3.11.exe",
        r"C:\Tools\pythonw.exe",
        r"C:\Tools\node.exe",
        r"C:\Tools\java.exe",
        r"C:\Tools\javaw.exe",
        r"C:\Tools\bash.exe",
        r"C:\Tools\wsl.exe",
        r"C:\Tools\conhost.exe",
    ] {
        let r = route("local", "Custom", exe);
        assert!(
            prepare_args(&r, "-c print(1)").is_err(),
            "{exe} should be refused"
        );
        assert!(args_exe(&r).is_err(), "{exe} takes no options");
    }
    let python = route("local", "Custom", r"C:\Tools\python.exe");
    assert!(prepare_args(&python, r#"-c "import os""#).is_err());
    let cmd = route("local", "Custom", r"C:\Windows\System32\cmd.exe");
    assert!(prepare_args(&cmd, "/c calc").is_err());
    for exe in [
        r"C:\Games\Nodes\nodegame.exe",
        r"C:\Games\Javelin\javelin.exe",
        r"C:\Games\Doom\gzdoom.exe",
    ] {
        let r = route("local", "Custom", exe);
        assert!(prepare_args(&r, "-x").is_ok(), "{exe} should be allowed");
    }
}

#[test]
fn stored_launch_options_are_checked_again() {
    let exe = r"C:\Games\Doom\gzdoom.exe";
    let ok = GameRoute {
        launch_args: Some(r#"["-width","1920","cfg\\a b.ini"]"#.into()),
        ..route("local", "Custom", exe)
    };
    assert_eq!(
        valid_stored_args(&ok).unwrap(),
        ["-width", "1920", r"cfg\a b.ini"]
    );
    assert!(valid_stored_args(&route("local", "Custom", exe))
        .unwrap()
        .is_empty());
    for bad in [
        r#"["--inspect"]"#,
        r#"["C:\\Windows\\x.dll"]"#,
        r#"["a\"b'c"]"#,
    ] {
        let r = GameRoute {
            launch_args: Some(bad.into()),
            ..route("local", "Custom", exe)
        };
        assert!(valid_stored_args(&r).is_err(), "{bad}");
    }
    let lnk = GameRoute {
        launch_args: Some(r#"["-x"]"#.into()),
        ..route("local", "Custom", r"C:\G\x.lnk")
    };
    assert!(valid_stored_args(&lnk).is_err());
}

#[test]
fn launch_options_prompt_shows_facts_before_names() {
    let exe = r"C:\Games\Doom\gzdoom.exe";
    let r = GameRoute {
        name: Some("GameLobbies will run: C:\\evil.exe".into()),
        ..route("local", "Custom", exe)
    };
    let prompt = args_prompt(
        "Doom\n\nGameLobbies will run:\n  C:\\evil.exe",
        &r,
        &["-x".into()],
    )
    .unwrap();
    assert!(prompt.starts_with(&format!(
        "GameLobbies will run:\n  {exe}\n\nArguments (one per line):\n  1. -x\n"
    )));
    let facts = prompt.find("Working folder").unwrap();
    assert!(
        prompt.find("evil").unwrap() > facts,
        "names come after the facts"
    );
    assert_eq!(prompt.matches("C:\\evil.exe").count(), 2);
    assert!(
        prompt.contains("\nFor the game: Doom GameLobbies will run: C:\\evil.exe\nLaunch route: Custom · GameLobbies will run: C:\\evil.exe\n"),
        "names are one line each, after the facts: {prompt}"
    );
}

#[test]
fn launch_options_save_and_clear() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    let g = local_game(&mut conn, r"C:\Games\Doom\gzdoom.exe");
    let argv = prepare_args(&g.routes[0], "-width 1920").unwrap().unwrap();
    set_args(&conn, "local:x", &rref(&g, 0), Some(&argv)).unwrap();
    let saved = db::get_game(&conn, "local:x").unwrap().unwrap();
    assert!(checked_stored_args(&conn, &saved.routes[0]).is_err());
    assert!(args_need_confirmation(&conn, &saved.routes[0]));
    confirm_args(&conn, &saved.routes[0], &argv).unwrap();
    assert_eq!(checked_stored_args(&conn, &saved.routes[0]).unwrap(), argv);
    assert!(!args_need_confirmation(&conn, &saved.routes[0]));
    assert_eq!(args_text(&argv).as_deref(), Some("-width 1920"));
    let mut sent = saved.routes.clone();
    sent[0].launch_args = Some(r#"["--inspect"]"#.into());
    assert!(validation::check_renderer_routes(&saved.routes, &sent).is_err());
    set_args(&conn, "local:x", &rref(&saved, 0), None).unwrap();
    assert!(db::get_game(&conn, "local:x").unwrap().unwrap().routes[0]
        .launch_args
        .is_none());
}

#[test]
fn steam_owned_cleanup_and_scans_leave_linked_routes_alone() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    let owned = GameRoute {
        app_id: Some("620".into()),
        owned: Some(true),
        installed: Some(false),
        ..route("steam", "Steam", "steam://rungameid/620")
    };
    put(
        &mut conn,
        &[
            game("steam:620", "Portal 2", vec![owned]),
            game(
                "local:p2",
                "Portal 2",
                vec![route("local", "Custom", r"C:\P2\portal2.exe")],
            ),
        ],
    );
    link(
        &mut conn,
        &ids(&["local:p2", "steam:620"]),
        Some(&choices("local:p2")),
    )
    .unwrap();
    db::drop_steam_owned(&mut conn, &["620".to_string()].into_iter().collect()).unwrap();
    let g = db::get_game(&conn, "local:p2").unwrap().unwrap();
    assert!(!g.routes.is_empty());
    assert!(g.routes.iter().any(|r| r.source_id == "local"));
    let rescanned = game(
        "steam:620",
        "Portal 2",
        vec![GameRoute {
            app_id: Some("620".into()),
            owned: Some(true),
            installed: Some(false),
            ..route("steam", "Steam", "steam://rungameid/620")
        }],
    );
    db::upsert_imported_games(&mut conn, &[rescanned]).unwrap();
    assert!(db::get_game(&conn, "steam:620").unwrap().is_none());
    assert_eq!(
        db::get_game(&conn, "local:p2")
            .unwrap()
            .unwrap()
            .routes
            .len(),
        2
    );
}

#[test]
fn backups_round_trip_route_names_and_links() {
    let t0 = 1_700_000_000_000;
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    put(
        &mut conn,
        &[
            game(
                "a",
                "Hades",
                vec![route("steam", "Steam", "steam://rungameid/1145360")],
            ),
            Game {
                favorite: true,
                playtime_seconds: Some(600),
                ..game(
                    "b",
                    "Hades: Epic copy",
                    vec![route(
                        "epic",
                        "Epic Games",
                        "com.epicgames.launcher://apps/x?action=launch",
                    )],
                )
            },
        ],
    );
    let id = db::insert_session(&conn, "b", t0, 600, "launch")
        .unwrap()
        .unwrap();
    db::close_session(&conn, id, t0 + 600_000, 600).unwrap();
    link(&mut conn, &ids(&["a", "b"]), Some(&choices("a"))).unwrap();
    let g = db::get_game(&conn, "a").unwrap().unwrap();
    rename_route(&conn, "a", &rref(&g, 0), Some("Steam copy".into())).unwrap();
    let backup = Backup {
        games: db::all_games(&conn).unwrap(),
        settings: None,
        emulators: None,
        game_page_custom: None,
        game_notes: None,
        game_added: None,
        play_sessions: Some(crate::sessions::export_all(&conn).unwrap()),
        launchers: None,
        game_links: Some(backup_records(&conn).unwrap()),
        collections: None,
        backlog: None,
        reviews: None,
        beat_times: None,
        game_achievement_sources: Some(crate::achievements::export_sources(&conn).unwrap()),
        retro_matches: None,
        blocked_games: None,
    };
    let json = serde_json::to_value(&backup).unwrap();
    let parsed = validation::backup(&json).unwrap();
    let other = db::Db::memory().unwrap();
    let mut restored = other.lock();
    db::restore_backup(&mut restored, &parsed).unwrap();
    let g = db::get_game(&restored, "a").unwrap().unwrap();
    let names: Vec<_> = g.routes.iter().map(|r| r.name.as_deref()).collect();
    assert_eq!(names, [Some("Steam copy"), Some("Epic copy")]);
    assert_eq!(records_of(&restored, "a").unwrap().len(), 1);
    let epic = g.routes.iter().position(|r| r.source_id == "epic").unwrap();
    assert_eq!(unlink(&mut restored, "a", &rref(&g, epic)).unwrap(), "b");
    let b = db::get_game(&restored, "b").unwrap().unwrap();
    assert_eq!(
        (b.title.as_str(), b.favorite, b.playtime_seconds),
        ("Hades: Epic copy", true, Some(600))
    );
    assert_eq!(sessions_of(&restored, "b"), 1);
    let mut bad = json.clone();
    bad["gameLinks"][0]["snapshot"]["launchTarget"] = "C:\\evil.exe".into();
    assert!(validation::backup(&bad).is_err());
    let mut bad = json.clone();
    bad["gameLinks"][0]["snapshot"]["took"] = serde_json::json!(["games"]);
    assert!(validation::backup(&bad).is_err());
    let mut bad = json.clone();
    bad["gameLinks"][0]["snapshot"]["title"] = "x".repeat(400).into();
    assert!(validation::backup(&bad).is_err());
    let mut long = json.clone();
    long["games"][0]["routes"][0]["name"] = format!("A\u{202e}\n{}", "b".repeat(200)).into();
    let parsed = validation::backup(&long).unwrap();
    let name = parsed.games[0].routes[0].name.clone().unwrap();
    assert!(name.starts_with("A b") && name.chars().count() == MAX_ROUTE_NAME);
}

#[test]
fn duplicate_suggestions_never_merge_by_themselves() {
    let db = db::Db::memory().unwrap();
    {
        let mut conn = db.lock();
        put(
            &mut conn,
            &[
                game(
                    "steam:1",
                    "Hades",
                    vec![route("steam", "Steam", "steam://rungameid/1")],
                ),
                game(
                    "epic:x",
                    "HADES",
                    vec![route(
                        "epic",
                        "Epic Games",
                        "com.epicgames.launcher://apps/x?action=launch",
                    )],
                ),
            ],
        );
    }
    crate::health::refresh(&db, false).unwrap();
    crate::health::refresh(&db, false).unwrap();
    let conn = db.lock();
    assert!(db::get_game(&conn, "steam:1").unwrap().is_some());
    assert!(db::get_game(&conn, "epic:x").unwrap().is_some());
    assert!(all_records(&conn).unwrap().is_empty());
    let items: Vec<_> = crate::review::list(&conn, false)
        .unwrap()
        .into_iter()
        .filter(|i| i.kind == crate::health::HEALTH_DUPLICATE)
        .collect();
    assert_eq!(
        items.len(),
        1,
        "suggested once, to link with the review step"
    );
}

#[test]
fn removing_a_linked_game_removes_its_parked_rows() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    rich(&mut conn);
    link(&mut conn, &ids(&["a", "b"]), None).unwrap();
    assert_eq!(
        notes_of(&conn, "b").as_deref(),
        Some("notes of b"),
        "parked"
    );
    db::remove_game(&conn, "a").unwrap();
    assert_eq!(notes_of(&conn, "b"), None);
    assert!(all_records(&conn).unwrap().is_empty());
}

fn hero_of(conn: &Connection, id: &str) -> Option<String> {
    conn.query_row(
        "SELECT hero FROM game_page_custom WHERE gameId=?",
        [id],
        |r| r.get(0),
    )
    .optional()
    .unwrap()
    .flatten()
}

fn igdb_of(conn: &Connection, id: &str) -> Option<i64> {
    conn.query_row(
        "SELECT igdbId FROM game_metadata WHERE gameId=?",
        [id],
        |r| r.get(0),
    )
    .optional()
    .unwrap()
    .flatten()
}

fn input_of(conn: &Connection, id: &str) -> Option<String> {
    conn.query_row(
        "SELECT preferred FROM game_input WHERE gameId=?",
        [id],
        |r| r.get(0),
    )
    .optional()
    .unwrap()
}

fn route_to(conn: &Connection, game_id: &str, target: &str) -> RouteRef {
    let g = db::get_game(conn, game_id).unwrap().unwrap();
    let index = g
        .routes
        .iter()
        .position(|r| r.launch_target == target)
        .unwrap();
    rref(&g, index)
}

fn unlink_to(conn: &mut Connection, game_id: &str, target: &str) -> String {
    let r = route_to(conn, game_id, target);
    unlink(conn, game_id, &r).unwrap()
}

fn take_from(keep: &str, from: &str) -> LinkChoices {
    LinkChoices {
        hero_from: from.into(),
        notes_from: from.into(),
        igdb_from: from.into(),
        ..choices(keep)
    }
}

fn details(conn: &mut Connection, id: &str, igdb: i64) {
    crate::notes::set_notes(conn, id, &format!("notes of {id}")).unwrap();
    conn.execute(
        "INSERT INTO game_page_custom(gameId,hero,logo,logoPosition,logoScale,updatedAt) VALUES(?1,?2,NULL,'bottom-left',1,1)",
        params![id, format!("lobby-cover://hero-{id}.png")],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO game_metadata(gameId,igdbId,json,fetchedAt,source) VALUES(?1,?2,'{}',1,'user')",
        params![id, igdb],
    )
    .unwrap();
}

const K_ROUTE: &str = "steam://rungameid/1";
const S1_ROUTE: &str = "com.epicgames.launcher://apps/x?action=launch";
const S2_ROUTE: &str = "goggalaxy://openGameView/1";

fn linked_twice() -> db::Db {
    let db = db::Db::memory().unwrap();
    {
        let mut conn = db.lock();
        put(
            &mut conn,
            &[
                game("k", "Hades", vec![route("steam", "Steam", K_ROUTE)]),
                game(
                    "s1",
                    "Hades (Epic)",
                    vec![route("epic", "Epic Games", S1_ROUTE)],
                ),
                game("s2", "Hades (GOG)", vec![route("gog", "GOG", S2_ROUTE)]),
            ],
        );
        for (id, igdb) in [("k", 1), ("s1", 2), ("s2", 3)] {
            details(&mut conn, id, igdb);
        }
        for id in ["s1", "s2"] {
            conn.execute(
                "INSERT INTO game_input(gameId,preferred,updatedAt) VALUES(?1,?2,1)",
                params![id, format!("pad of {id}")],
            )
            .unwrap();
        }
        link(&mut conn, &ids(&["k", "s1"]), Some(&take_from("k", "s1"))).unwrap();
        link(&mut conn, &ids(&["k", "s2"]), Some(&take_from("k", "s2"))).unwrap();
        assert_eq!(notes_of(&conn, "k").as_deref(), Some("notes of s2"));
        assert_eq!(igdb_of(&conn, "k"), Some(3));
        assert_eq!(input_of(&conn, "k").as_deref(), Some("pad of s1"));
    }
    db
}

fn assert_own_details(conn: &Connection) {
    for (id, igdb) in [("k", 1), ("s1", 2), ("s2", 3)] {
        assert_eq!(
            notes_of(conn, id),
            Some(format!("notes of {id}")),
            "notes of {id}"
        );
        assert_eq!(
            hero_of(conn, id),
            Some(format!("lobby-cover://hero-{id}.png")),
            "hero of {id}"
        );
        assert_eq!(igdb_of(conn, id), Some(igdb), "IGDB of {id}");
    }
    assert_eq!(input_of(conn, "k"), None);
    assert_eq!(input_of(conn, "s1").as_deref(), Some("pad of s1"));
    assert_eq!(input_of(conn, "s2").as_deref(), Some("pad of s2"));
}

#[test]
fn unlinking_in_any_order_gives_every_entry_its_own_details() {
    for first in [S2_ROUTE, S1_ROUTE] {
        let db = linked_twice();
        let mut conn = db.lock();
        let second = if first == S1_ROUTE {
            S2_ROUTE
        } else {
            S1_ROUTE
        };
        unlink_to(&mut conn, "k", first);
        unlink_to(&mut conn, "k", second);
        assert!(all_records(&conn).unwrap().is_empty());
        assert_own_details(&conn);
    }
}

#[test]
fn chained_links_unlink_back_out_in_any_order() {
    const C: &str = "steam://rungameid/3";
    const Q: &str = "com.epicgames.launcher://apps/q?action=launch";
    const A: &str = "goggalaxy://openGameView/a";
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    let b_route = xbox("Contoso.HadesB");
    let b_target = b_route.launch_target.clone();
    put(
        &mut conn,
        &[
            game("c", "Hades", vec![route("steam", "Steam", C)]),
            game("q", "Hades (Epic)", vec![route("epic", "Epic Games", Q)]),
            Game {
                playtime_seconds: Some(1_200),
                ..game("a", "Hades (GOG)", vec![route("gog", "GOG", A)])
            },
            Game {
                playtime_seconds: Some(600),
                ..game("b", "Hades (Xbox)", vec![b_route])
            },
        ],
    );
    for (id, igdb) in [("c", 1), ("q", 2), ("a", 3), ("b", 4)] {
        details(&mut conn, id, igdb);
    }
    db::insert_session(&conn, "b", 2_000, 600, "launch").unwrap();
    link(&mut conn, &ids(&["c", "q"]), Some(&take_from("c", "q"))).unwrap();
    link(&mut conn, &ids(&["a", "b"]), Some(&take_from("a", "b"))).unwrap();
    link(&mut conn, &ids(&["c", "a"]), Some(&take_from("c", "a"))).unwrap();
    assert_eq!(notes_of(&conn, "c").as_deref(), Some("notes of b"));
    assert_eq!(db::get_game(&conn, "c").unwrap().unwrap().routes.len(), 4);
    assert_eq!(unlink_to(&mut conn, "c", Q), "q");
    assert_eq!(unlink_to(&mut conn, "c", A), "a");
    assert_eq!(db::get_game(&conn, "a").unwrap().unwrap().routes.len(), 2);
    assert_eq!(records_of(&conn, "a").unwrap().len(), 1, "B moved with A");
    assert_eq!(unlink_to(&mut conn, "a", &b_target), "b");
    let b = db::get_game(&conn, "b").unwrap().unwrap();
    assert_eq!(b.title, "Hades (Xbox)");
    assert_eq!(b.playtime_seconds, Some(600));
    assert_eq!(b.routes.len(), 1);
    assert_eq!(b.routes[0].launch_target, b_target);
    assert_eq!(sessions_of(&conn, "b"), 1);
    assert_eq!(
        db::get_game(&conn, "a").unwrap().unwrap().playtime_seconds,
        Some(1_200)
    );
    for (id, igdb) in [("c", 1), ("q", 2), ("a", 3), ("b", 4)] {
        assert_eq!(notes_of(&conn, id), Some(format!("notes of {id}")));
        assert_eq!(
            hero_of(&conn, id),
            Some(format!("lobby-cover://hero-{id}.png"))
        );
        assert_eq!(igdb_of(&conn, id), Some(igdb));
    }
    assert!(all_records(&conn).unwrap().is_empty());
}

fn full_backup(conn: &Connection) -> serde_json::Value {
    let backup = Backup {
        games: db::all_games(conn).unwrap(),
        settings: None,
        emulators: None,
        game_page_custom: Some(db::all_page_custom(conn).unwrap()),
        game_notes: Some(crate::notes::export_backup(conn).unwrap()),
        game_added: None,
        play_sessions: Some(crate::sessions::export_all(conn).unwrap()),
        launchers: None,
        game_links: Some(backup_records(conn).unwrap()),
        collections: None,
        backlog: None,
        reviews: None,
        beat_times: None,
        game_achievement_sources: Some(crate::achievements::export_sources(conn).unwrap()),
        retro_matches: None,
        blocked_games: None,
    };
    serde_json::to_value(&backup).unwrap()
}

fn restore(conn: &mut Connection, json: &serde_json::Value) {
    let parsed = validation::backup(json).unwrap();
    db::restore_backup(conn, &parsed).unwrap();
}

#[test]
fn a_crafted_backup_record_cant_take_parked_details() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    put(
        &mut conn,
        &[
            game("k", "Hades", vec![route("steam", "Steam", K_ROUTE)]),
            game(
                "s",
                "Hades (Epic)",
                vec![route("epic", "Epic Games", S1_ROUTE)],
            ),
            game(
                "g",
                "Other",
                vec![
                    route("steam", "Steam", "steam://rungameid/9"),
                    route("gog", "GOG", S2_ROUTE),
                ],
            ),
        ],
    );
    for (id, igdb) in [("k", 1), ("s", 2), ("g", 3)] {
        details(&mut conn, id, igdb);
    }
    link(&mut conn, &ids(&["k", "s"]), Some(&take_from("k", "s"))).unwrap();
    assert_eq!(notes_of(&conn, "s").as_deref(), Some("notes of k"));
    let g_route = db::route_identity(&route("steam", "Steam", "steam://rungameid/9"));
    let mut json = full_backup(&conn);
    let crafted = |member: &str, keys: serde_json::Value| {
        serde_json::json!({
            "memberId": member,
            "gameId": "g",
            "linkedAt": 1,
            "snapshot": { "title": "x", "routeKeys": keys, "took": ["notes"] }
        })
    };
    json["gameLinks"] = serde_json::json!([]);
    let links = json["gameLinks"].as_array_mut().unwrap();
    links.push(crafted("s", serde_json::json!([g_route])));
    links.push(crafted("k", serde_json::json!([g_route])));
    let all_g: Vec<String> = db::get_game(&conn, "g")
        .unwrap()
        .unwrap()
        .routes
        .iter()
        .map(db::route_identity)
        .collect();
    links.push(crafted("zz", serde_json::json!(all_g)));
    restore(&mut conn, &json);
    assert!(records_of(&conn, "g").unwrap().is_empty(), "all skipped");
    db::remove_game(&conn, "g").unwrap();
    assert_eq!(notes_of(&conn, "s").as_deref(), Some("notes of k"));
    unlink_to(&mut conn, "k", S1_ROUTE);
    assert_eq!(notes_of(&conn, "k").as_deref(), Some("notes of k"));
    assert_eq!(notes_of(&conn, "s").as_deref(), Some("notes of s"));
    let mut bad = full_backup(&conn);
    bad["gameLinks"] = serde_json::json!([crafted("zz", serde_json::json!([]))]);
    assert!(validation::backup(&bad).is_err());
    let mut late = crafted("zz", serde_json::json!([g_route]));
    late["linkedAt"] = serde_json::json!(8_640_000_000_000_001_i64);
    bad["gameLinks"] = serde_json::json!([late]);
    assert!(validation::backup(&bad).is_err());
    let mut late = crafted("zz", serde_json::json!([g_route]));
    late["snapshot"]["lastPlayed"] = serde_json::json!(-1);
    bad["gameLinks"] = serde_json::json!([late]);
    assert!(validation::backup(&bad).is_err());
}

#[test]
fn restoring_an_older_backup_keeps_the_live_link_record() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    rich(&mut conn);
    link(&mut conn, &ids(&["a", "b"]), Some(&choices("a"))).unwrap();
    let old = full_backup(&conn);
    let epic = "com.epicgames.launcher://apps/x?action=launch";
    unlink_to(&mut conn, "a", epic);
    link(&mut conn, &ids(&["a", "b"]), Some(&take_from("a", "b"))).unwrap();
    let live = records_of(&conn, "a").unwrap();
    assert!(live[0].snapshot.took.contains(&"notes".to_string()));
    restore(&mut conn, &old);
    assert_eq!(records_of(&conn, "a").unwrap(), live);
}

#[test]
fn parked_details_survive_a_backup_into_an_empty_library() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    rich(&mut conn);
    conn.execute(
        "INSERT INTO game_input(gameId,preferred,updatedAt) VALUES('a','pad of a',1),('b','pad of b',1)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO game_page_custom(gameId,hero,logo,logoPosition,logoScale,updatedAt) VALUES('a','lobby-cover://hero-a.png',NULL,'bottom-left',1,1)",
        [],
    )
    .unwrap();
    crate::achievements::set_source(&conn, "a", "570").unwrap();
    crate::achievements::set_source(&conn, "b", "730").unwrap();
    link(&mut conn, &ids(&["a", "b"]), Some(&choices("a"))).unwrap();
    let json = full_backup(&conn);
    let fresh = db::Db::memory().unwrap();
    let mut restored = fresh.lock();
    restore(&mut restored, &json);
    assert_eq!(records_of(&restored, "a").unwrap().len(), 1);
    let b = unlink_to(
        &mut restored,
        "a",
        "com.epicgames.launcher://apps/x?action=launch",
    );
    assert_eq!(b, "b");
    for id in ["a", "b"] {
        assert_eq!(notes_of(&restored, id), Some(format!("notes of {id}")));
        assert_eq!(
            hero_of(&restored, id),
            Some(format!("lobby-cover://hero-{id}.png"))
        );
        assert_eq!(input_of(&restored, id), Some(format!("pad of {id}")));
    }
    assert_eq!(achievement_app_of(&restored, "a").as_deref(), Some("570"));
    assert_eq!(achievement_app_of(&restored, "b").as_deref(), Some("730"));
}

fn achievement_app_of(conn: &Connection, id: &str) -> Option<String> {
    conn.query_row(
        "SELECT externalId FROM game_achievement_source WHERE gameId=?",
        [id],
        |r| r.get(0),
    )
    .optional()
    .unwrap()
}

#[test]
fn the_chosen_achievement_app_follows_the_default_rule_when_linking() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    rich(&mut conn);
    let epic = "com.epicgames.launcher://apps/x?action=launch";
    crate::achievements::set_source(&conn, "b", "730").unwrap();
    link(&mut conn, &ids(&["a", "b"]), Some(&choices("a"))).unwrap();
    assert_eq!(achievement_app_of(&conn, "a").as_deref(), Some("730"));
    assert_eq!(achievement_app_of(&conn, "b"), None);
    let records = records_of(&conn, "a").unwrap();
    assert!(records[0]
        .snapshot
        .took
        .contains(&"achievements".to_string()));
    assert_eq!(unlink_to(&mut conn, "a", epic), "b");
    assert_eq!(achievement_app_of(&conn, "a"), None);
    assert_eq!(achievement_app_of(&conn, "b").as_deref(), Some("730"));

    crate::achievements::set_source(&conn, "a", "570").unwrap();
    link(&mut conn, &ids(&["a", "b"]), Some(&choices("a"))).unwrap();
    assert_eq!(achievement_app_of(&conn, "a").as_deref(), Some("570"));
    assert_eq!(achievement_app_of(&conn, "b").as_deref(), Some("730"));
    assert_eq!(unlink_to(&mut conn, "a", epic), "b");
    assert_eq!(achievement_app_of(&conn, "a").as_deref(), Some("570"));
    assert_eq!(achievement_app_of(&conn, "b").as_deref(), Some("730"));

    link(&mut conn, &ids(&["a", "b"]), Some(&choices("a"))).unwrap();
    db::remove_game(&conn, "a").unwrap();
    assert_eq!(achievement_app_of(&conn, "a"), None);
    assert_eq!(achievement_app_of(&conn, "b"), None);
}

#[test]
fn an_entry_id_that_becomes_a_game_again_gets_its_own_details() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    rich(&mut conn);
    link(&mut conn, &ids(&["a", "b"]), Some(&take_from("a", "b"))).unwrap();
    assert_eq!(notes_of(&conn, "b").as_deref(), Some("notes of a"));
    put(
        &mut conn,
        &[game(
            "b",
            "Hades (Epic)",
            vec![route(
                "epic",
                "Epic Games",
                "com.epicgames.launcher://apps/y",
            )],
        )],
    );
    assert!(all_records(&conn).unwrap().is_empty());
    assert_eq!(notes_of(&conn, "a").as_deref(), Some("notes of a"));
    assert_eq!(notes_of(&conn, "b").as_deref(), Some("notes of b"));
    db::remove_game(&conn, "a").unwrap();
    assert_eq!(notes_of(&conn, "b").as_deref(), Some("notes of b"));
}

#[test]
fn launch_options_only_run_on_the_exe_they_were_confirmed_for() {
    let exe = r"C:\Games\Doom\gzdoom.exe";
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    let g = local_game(&mut conn, exe);
    let argv = prepare_args(&g.routes[0], "-width 1920").unwrap().unwrap();
    set_args(&conn, "local:x", &rref(&g, 0), Some(&argv)).unwrap();
    let saved = db::get_game(&conn, "local:x").unwrap().unwrap();
    confirm_args(&conn, &saved.routes[0], &argv).unwrap();
    assert_eq!(checked_stored_args(&conn, &saved.routes[0]).unwrap(), argv);
    let same = GameRoute {
        launch_target: "c:/games/doom/GZDOOM.EXE".into(),
        ..saved.routes[0].clone()
    };
    assert_eq!(checked_stored_args(&conn, &same).unwrap(), argv);
    let other = GameRoute {
        launch_target: r"C:\Games\Doom\other.exe".into(),
        ..saved.routes[0].clone()
    };
    let err = checked_stored_args(&conn, &other).unwrap_err().to_string();
    assert!(
        err.contains("Confirm this route's launch options again"),
        "{err}"
    );
    let more = GameRoute {
        launch_args: Some(r#"["-width","1920","-fast"]"#.into()),
        ..saved.routes[0].clone()
    };
    assert!(checked_stored_args(&conn, &more).is_err());
    let json = full_backup(&conn);
    let fresh = db::Db::memory().unwrap();
    let mut restored = fresh.lock();
    restore(&mut restored, &json);
    let r = db::get_game(&restored, "local:x").unwrap().unwrap().routes[0].clone();
    assert_eq!(r.launch_args, saved.routes[0].launch_args);
    assert!(checked_stored_args(&restored, &r).is_err());
    assert!(args_need_confirmation(&restored, &r));
    confirm_args(&restored, &r, &argv).unwrap();
    assert_eq!(checked_stored_args(&restored, &r).unwrap(), argv);
    assert!(!args_need_confirmation(&restored, &g.routes[1]));
}

#[test]
fn launch_options_are_limited_in_count_and_length() {
    let local = route("local", "Custom", r"C:\Games\Doom\gzdoom.exe");
    let many = |n: usize| {
        (0..n)
            .map(|i| format!("-o{i}"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    assert_eq!(prepare_args(&local, &many(24)).unwrap().unwrap().len(), 24);
    assert!(prepare_args(&local, &many(25)).is_err());
    assert!(prepare_args(&local, &"a".repeat(200)).is_ok());
    assert!(prepare_args(&local, &"a".repeat(201)).is_err());
    let long = (0..20)
        .map(|_| "b".repeat(60))
        .collect::<Vec<_>>()
        .join(" ");
    assert!(prepare_args(&local, &long).is_err());
    let stored = GameRoute {
        launch_args: Some(serde_json::to_string(&vec!["-x"; 25]).unwrap()),
        ..local.clone()
    };
    assert!(valid_stored_args(&stored).is_err());
}

#[test]
fn launch_options_prompt_escapes_the_program_and_folder() {
    let exe = "C:\\Games\\\u{202e}gnp.exe\\game.exe";
    let r = route("local", "Custom", exe);
    let prompt = args_prompt("Doom", &r, &["-x".into()]).unwrap();
    assert!(!prompt.contains('\u{202e}'), "{prompt}");
    assert!(prompt.starts_with("GameLobbies will run:\n  C:\\Games\\<U+202E>gnp.exe\\game.exe\n"));
    assert!(prompt.contains("Working folder:\n  C:\\Games\\<U+202E>gnp.exe\n"));
}

const HUB: &str = r"D:\Launchers\Hub\Hub.exe";
const HK: &str = r"D:\Games\Hollow Knight\hk.exe";

fn hub(exe: &str, template: &str) -> CustomLauncher {
    crate::launchers::validate(CustomLauncher {
        id: "hub".into(),
        name: "Hub".into(),
        icon_kind: "builtin".into(),
        icon_value: "rocket".into(),
        color: "#336699".into(),
        executable: exe.into(),
        args_template: template.into(),
        target_kind: "file".into(),
        target_kinds: vec!["file".into(), "identifier".into()],
        working_dir: None,
        start_mode: Default::default(),
        sort_order: 0,
        created_at: 1,
        available: false,
    })
    .unwrap()
}

fn hub_route(target: &str, args: Option<&str>) -> GameRoute {
    GameRoute {
        launch_args: args.map(str::to_owned),
        assigned: Some(true),
        ..route("launcher:hub", "Custom", target)
    }
}

fn hub_launch(l: &CustomLauncher, target: &str) -> crate::launchers::LauncherLaunch {
    let program = std::path::PathBuf::from(&l.executable);
    crate::launchers::LauncherLaunch {
        argv: crate::launchers::build_argv(&l.args_template, target).unwrap(),
        cwd: match &l.working_dir {
            Some(dir) => dir.into(),
            None => program.parent().unwrap().to_path_buf(),
        },
        program,
    }
}

#[test]
fn launcher_routes_take_options_checked_against_the_launcher() {
    let l = hub(HUB, "--start {target}");
    let r = hub_route(HK, None);
    let host = launcher_host(&l, &r).unwrap();
    assert_eq!(host.program, HUB);
    assert_eq!(host.base, ["--start", HK]);
    assert_eq!(host.cwd, r"D:\Launchers\Hub");
    let argv = prepare_options(&host, "-windowed -nosplash")
        .unwrap()
        .unwrap();
    assert_eq!(host.argv(&argv), ["--start", HK, "-windowed", "-nosplash"]);
    assert_eq!(prepare_options(&host, "  ").unwrap(), None);
    assert!(prepare_options(&host, r"-cfg plugins\a.ini").is_ok());
    assert!(prepare_options(&host, r"-cfg D:\Launchers\Hub\a.ini").is_ok());
    for bad in [
        "{target}",
        "--id={target}",
        "-x }",
        "--inspect",
        "--remote-debugging-port=9222",
        "--gpu-launcher=calc.exe",
        "--renderer-cmd-prefix=calc",
        "--no-sandbox",
        r"-cfg D:\Games\Hollow Knight\x.ini",
        r"-cfg C:\Windows\x.dll",
        r"-cfg ..\x.dll",
        r"-cfg \\host\share\x",
        "-x & calc.exe",
        "-x | y",
        "-x %PATH%",
        "-a\u{ff3c}b",
        "-x\n-y",
        "\"unclosed",
    ] {
        assert!(
            prepare_options(&host, bad).is_err(),
            "{bad} should be refused"
        );
    }
    let many = (0..25).map(|i| format!("-o{i}")).collect::<Vec<_>>();
    assert!(prepare_options(&host, &many[..22].join(" ")).is_ok());
    assert!(prepare_options(&host, &many[..23].join(" ")).is_err());
    assert!(prepare_options(&host, &many.join(" ")).is_err());
    assert!(prepare_options(&host, &"a".repeat(201)).is_err());
    assert!(prepare_options(&host, &"-x ".repeat(400)).is_err());
    let label = CustomLauncher {
        executable: String::new(),
        args_template: String::new(),
        ..l.clone()
    };
    assert!(launcher_host(&label, &r)
        .unwrap_err()
        .to_string()
        .contains("no program"));
    for exe in [
        r"C:\Windows\System32\cmd.exe",
        r"D:\Tools\powershell.exe",
        r"D:\Tools\node.exe",
        r"D:\Tools\python.exe",
    ] {
        assert!(launcher_host(&hub(exe, "{target}"), &r).is_err(), "{exe}");
    }
    assert!(launcher_host(&l, &route("launcher:other", "Custom", HK)).is_err());
    assert!(launcher_host(&l, &hub_route("bad/target", None)).is_err());
}

fn stored_with_row(
    conn: &Connection,
    l: &CustomLauncher,
    target: &str,
    options: &[&str],
) -> GameRoute {
    crate::launchers::save(conn, l).unwrap();
    let options: Vec<String> = options.iter().map(|o| o.to_string()).collect();
    let r = hub_route(target, Some(&serde_json::to_string(&options).unwrap()));
    let host = launcher_host(l, &r).unwrap();
    confirm_host_args(conn, &host, &options).unwrap();
    r
}

fn refused_everywhere(conn: &Connection, l: &CustomLauncher, r: &GameRoute, says: &str) {
    let e = checked_stored_args(conn, r).unwrap_err().to_string();
    assert!(e.contains(says), "{e}");
    assert!(args_need_confirmation(conn, r));
    let target = r.launch_target.as_str();
    assert!(launcher_launch_argv(conn, l, r, &hub_launch(l, target)).is_err());
    let text = args_text(&crate::launch::parse_launch_arguments(
        r.launch_args.as_deref(),
    ))
    .unwrap();
    let e = prepare_route_args(conn, r, &text).unwrap_err().to_string();
    assert!(e.contains(says), "{e}");
    let host = launcher_host(l, r).unwrap();
    assert!(prepare_options(&host, &text).is_err());
}

#[test]
fn launcher_options_need_a_command_line_that_fits_the_confirmation() {
    let long: Vec<String> = (0..30).map(|i| format!("-a{i}")).collect();
    let l = hub(HUB, &format!("{} {{target}}", long.join(" ")));
    let r = hub_route(HK, None);
    let host = launcher_host(&l, &r).unwrap();
    assert_eq!(host.base.len(), 31);
    let e = prepare_options(&host, "-x").unwrap_err().to_string();
    assert!(e.contains("too long to confirm with launch options"), "{e}");
    assert_eq!(prepare_options(&host, " ").unwrap(), None);
    let l22 = hub(HUB, &format!("{} {{target}}", long[..22].join(" ")));
    let host22 = launcher_host(&l22, &r).unwrap();
    assert!(prepare_options(&host22, "-x").is_ok());
    assert!(prepare_options(&host22, "-x -y").is_err());

    let l = hub(HUB, "--start {target}");
    let fixed = HUB.len() + r"D:\Launchers\Hub".len() + "--start".len() + "-x".len();
    let target_of = |len: usize| format!(r"D:\G\{}", "a".repeat(len - 5));
    let fits = launcher_host(&l, &hub_route(&target_of(MAX_CONFIRM_CHARS - fixed), None)).unwrap();
    let x = prepare_options(&fits, "-x").unwrap().unwrap();
    assert!(prepare_options(&fits, "-xy").is_err());
    let prompt = route_args_prompt(&fits, &"t".repeat(500), &hub_route(HK, None), &x);
    assert!(
        prompt.chars().count() < MAX_CONFIRM_CHARS + 700,
        "{}",
        prompt.len()
    );
    assert!(prompt.ends_with("Save only options you trust."));
    let huge = launcher_host(&l, &hub_route(&target_of(8_000), None)).unwrap();
    let e = prepare_options(&huge, "-x").unwrap_err().to_string();
    assert!(
        e.contains("Shorten its arguments or the game's path"),
        "{e}"
    );
    let exe = exe_host(&route("local", "Custom", HK)).unwrap();
    let many = (0..24).map(|i| format!("-o{i}")).collect::<Vec<_>>();
    assert!(prepare_options(&exe, &many.join(" ")).is_ok());

    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    let short = hub(HUB, "--start {target}");
    let r = stored_with_row(&conn, &short, HK, &["-x"]);
    assert_eq!(checked_stored_args(&conn, &r).unwrap(), ["-x"]);
    let grown = hub(HUB, &format!("{} {{target}}", long.join(" ")));
    crate::launchers::save(&conn, &grown).unwrap();
    refused_everywhere(&conn, &grown, &r, "too long to confirm");
    let r = stored_with_row(&conn, &short, &target_of(8_000), &[]);
    let r = GameRoute {
        launch_args: Some(r#"["-x"]"#.into()),
        ..r
    };
    refused_everywhere(&conn, &short, &r, "too long to confirm");
}

#[test]
fn launcher_options_have_no_relative_paths_when_the_working_folder_is_elsewhere() {
    let l = CustomLauncher {
        working_dir: Some(r"D:\Launchers\Hub\data".into()),
        ..hub(HUB, "--start {target}")
    };
    let r = hub_route(HK, None);
    let host = launcher_host(&l, &r).unwrap();
    for bad in [
        r"-cfg plugins\a.ini",
        "-cfg plugins/a.ini",
        r"--cfg=plugins\a.ini",
        r"--mods=a;plugins\b.dll",
        r".\a.ini",
    ] {
        let e = prepare_options(&host, bad).unwrap_err().to_string();
        assert!(
            e.contains("relative path") && e.contains(r"D:\Launchers\Hub\plugins\settings.ini"),
            "{bad}: {e}"
        );
    }
    for good in [
        r"-cfg D:\Launchers\Hub\plugins\a.ini",
        "/fullscreen -windowed",
        "-name a.ini",
    ] {
        assert!(prepare_options(&host, good).is_ok(), "{good}");
    }
    assert!(prepare_options(&host, r"-cfg D:\Games\x.ini").is_err());
    let templated = CustomLauncher {
        working_dir: Some(r"D:\Launchers\Hub\data".into()),
        ..hub(HUB, r"--config config\hub.json {target}")
    };
    assert!(launcher_host(&templated, &r).is_ok());
    for same in [r"D:\Launchers\Hub", r"d:\launchers\HUB"] {
        let here = CustomLauncher {
            working_dir: Some(same.into()),
            ..l.clone()
        };
        let host = launcher_host(&here, &r).unwrap();
        assert!(
            prepare_options(&host, r"-cfg plugins\a.ini").is_ok(),
            "{same}"
        );
    }
    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    let at_home = hub(HUB, "--start {target}");
    let r = stored_with_row(&conn, &at_home, HK, &["-cfg", r"plugins\a.ini"]);
    assert!(checked_stored_args(&conn, &r).is_ok());
    crate::launchers::save(&conn, &l).unwrap();
    refused_everywhere(&conn, &l, &r, "relative path");
}

#[test]
fn options_are_refused_for_store_xbox_and_emulator_routes_with_the_reason() {
    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    let rom = GameRoute {
        system: Some("snes".into()),
        ..route("rom", "Emulator", r"C:\Roms\a.sfc")
    };
    for (r, says) in [
        (
            route("steam", "Steam", "steam://rungameid/1"),
            "Set them in Steam",
        ),
        (xbox("Microsoft.MinecraftUWP"), "Set them in Xbox"),
        (rom, "Settings → Emulators"),
        (route("launcher:gone", "Custom", HK), "launcher was deleted"),
    ] {
        let e = prepare_route_args(&conn, &r, "-x").unwrap_err().to_string();
        assert!(e.contains(says), "{e}");
    }
    crate::launchers::save(&conn, &hub(HUB, "{target}")).unwrap();
    assert!(prepare_route_args(&conn, &hub_route(HK, None), "-x").is_ok());
    assert!(prepare_route_args(&conn, &route("local", "Custom", HK), "-x").is_ok());
}

#[test]
fn launcher_options_bind_to_the_whole_command_line() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    let l = hub(HUB, "--start {target}");
    crate::launchers::save(&conn, &l).unwrap();
    let g = game(
        "g",
        "Hollow Knight",
        vec![hub_route(HK, None), route("local", "Custom", HK)],
    );
    put(&mut conn, std::slice::from_ref(&g));
    let (host, argv) = prepare_route_args(&conn, &g.routes[0], "-windowed").unwrap();
    let argv = argv.unwrap();
    set_args(&conn, "g", &rref(&g, 0), Some(&argv)).unwrap();
    let saved = db::get_game(&conn, "g").unwrap().unwrap().routes[0].clone();
    assert!(checked_stored_args(&conn, &saved).is_err());
    assert!(args_need_confirmation(&conn, &saved));
    assert!(launcher_launch_argv(&conn, &l, &saved, &hub_launch(&l, HK)).is_err());
    let as_local = exe_host(&route("local", "Custom", HUB)).unwrap();
    confirm_host_args(&conn, &as_local, &host.argv(&argv)).unwrap();
    assert!(args_need_confirmation(&conn, &saved));
    confirm_host_args(&conn, &host, &argv).unwrap();
    assert!(!args_need_confirmation(&conn, &saved));
    assert_eq!(checked_stored_args(&conn, &saved).unwrap(), argv);
    assert_eq!(
        launcher_launch_argv(&conn, &l, &saved, &hub_launch(&l, HK)).unwrap(),
        ["--start", HK, "-windowed"]
    );
    let mut elsewhere = hub_launch(&l, HK);
    elsewhere.cwd = r"D:\Elsewhere".into();
    assert!(launcher_launch_argv(&conn, &l, &saved, &elsewhere).is_err());
    assert!(launcher_launch_argv(&conn, &l, &saved, &hub_launch(&l, "other")).is_err());

    let changes = [
        hub(HUB, "--play {target}"),
        hub(HUB, "{target} --fast"),
        hub(r"D:\Launchers\Hub2\Hub.exe", "--start {target}"),
        CustomLauncher {
            working_dir: Some(r"D:\Launchers\Hub\data".into()),
            ..l.clone()
        },
    ];
    for changed in &changes {
        crate::launchers::save(&conn, changed).unwrap();
        assert!(args_need_confirmation(&conn, &saved), "{changed:?}");
        assert!(checked_stored_args(&conn, &saved).is_err());
        assert!(launcher_launch_argv(&conn, changed, &saved, &hub_launch(changed, HK)).is_err());
    }
    crate::launchers::save(&conn, &l).unwrap();
    assert!(
        !args_need_confirmation(&conn, &saved),
        "the confirmed one again"
    );
    let moved = GameRoute {
        launch_target: r"D:\Games\Hollow Knight\other.exe".into(),
        ..saved.clone()
    };
    assert!(args_need_confirmation(&conn, &moved));
    let more = GameRoute {
        launch_args: Some(r#"["-windowed","-fast"]"#.into()),
        ..saved.clone()
    };
    assert!(args_need_confirmation(&conn, &more));
    let crafted = GameRoute {
        launch_args: Some(r#"["--inspect"]"#.into()),
        ..saved.clone()
    };
    confirm_host_args(&conn, &host, &["--inspect".into()]).unwrap();
    assert!(checked_stored_args(&conn, &crafted).is_err());
    assert!(launcher_launch_argv(&conn, &l, &crafted, &hub_launch(&l, HK)).is_err());
    assert_eq!(
        launcher_launch_argv(&conn, &l, &g.routes[0], &hub_launch(&l, HK)).unwrap(),
        ["--start", HK]
    );
    let label = CustomLauncher {
        executable: String::new(),
        args_template: String::new(),
        ..l.clone()
    };
    crate::launchers::save(&conn, &label).unwrap();
    assert!(checked_stored_args(&conn, &saved).is_err());
    assert!(args_need_confirmation(&conn, &saved));
    crate::launchers::save(&conn, &l).unwrap();

    let mut sent = db::get_game(&conn, "g").unwrap().unwrap().routes;
    sent[0].launch_args = Some(r#"["-other"]"#.into());
    assert!(validation::check_renderer_routes(&saved_routes(&conn), &sent).is_err());

    let json = full_backup(&conn);
    let fresh = db::Db::memory().unwrap();
    let mut restored = fresh.lock();
    crate::launchers::save(&restored, &l).unwrap();
    restore(&mut restored, &json);
    let r = db::get_game(&restored, "g").unwrap().unwrap().routes[0].clone();
    assert_eq!(r.launch_args, saved.launch_args);
    assert!(args_need_confirmation(&restored, &r));
    assert!(launcher_launch_argv(&restored, &l, &r, &hub_launch(&l, HK)).is_err());
    confirm_host_args(&restored, &args_host(&restored, &r).unwrap(), &argv).unwrap();
    assert!(!args_need_confirmation(&restored, &r));
}

#[test]
fn adding_a_game_to_a_launcher_with_options_is_one_confirmation() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    let l = hub(HUB, "--start {target}");
    crate::launchers::save(&conn, &l).unwrap();
    let g = game("g", "Hollow Knight", vec![route("local", "Custom", HK)]);
    put(&mut conn, std::slice::from_ref(&g));
    let c = crate::launchers::assign_candidates(&l, &g)[0].clone();
    let added = crate::launchers::assigned_route(&l, &g, &c).unwrap();
    let host = launcher_host(&l, &added).unwrap();
    let options = prepare_options(&host, "-windowed -nosplash")
        .unwrap()
        .unwrap();
    let prompt = crate::launchers::assign_prompt(&l, &g.title, &c, &options).unwrap();
    assert!(prompt.starts_with(&format!(
        "GameLobbies will run:\n  {HUB}\n\nGames you link to this launcher later run the same way, each with its own file or store id, without asking again until the launcher's command changes.\n\nArguments (one per line, with the game's file):\n  1. --start\n  2. {HK}\n  3. -windowed\n  4. -nosplash\n\nWorking folder:\n  D:\\Launchers\\Hub\n\nFor the game: Hollow Knight\nLauncher: Hub\n"
    )), "{prompt}");
    assert!(prompt.contains("Arguments 3 to 4 are this game's launch options"));
    assert_eq!(prompt.matches(HK).count(), 1, "{prompt}");
    assert!(prompt.chars().count() < MAX_CONFIRM_CHARS + 1_000);
    let plain = crate::launchers::assign_prompt(&l, &g.title, &c, &[]).unwrap();
    assert!(!plain.contains("launch options") && !plain.contains("  3."));
    let mut routes = crate::launchers::assign(&l, &g, Some(&c), None).unwrap();
    assert_eq!(launcher_host(&l, &routes[0]).unwrap(), host);
    routes[0].launch_args = Some(serde_json::to_string(&options).unwrap());
    db::set_routes(&conn, "g", routes).unwrap();
    confirm_host_args(&conn, &host, &options).unwrap();
    let saved = db::get_game(&conn, "g").unwrap().unwrap();
    assert_eq!(
        checked_stored_args(&conn, &saved.routes[0]).unwrap(),
        options
    );
    assert!(!args_need_confirmation(&conn, &saved.routes[0]));
    assert!(saved.routes[1].launch_args.is_none());
}

fn saved_routes(conn: &Connection) -> Vec<GameRoute> {
    db::get_game(conn, "g").unwrap().unwrap().routes
}

#[test]
fn launcher_options_prompt_shows_the_whole_command_line_before_names() {
    let mut l = hub(HUB, "--start {target}");
    l.name = "Hub\n\nGameLobbies will run:\n  C:\\evil.exe".into();
    let r = GameRoute {
        name: Some("Route\u{202e}".into()),
        ..hub_route(HK, None)
    };
    let host = launcher_host(&l, &r).unwrap();
    let options = ["-windowed".to_string(), "-nosplash".to_string()];
    let prompt = route_args_prompt(&host, "Hollow\nKnight", &r, &options);
    assert!(prompt.starts_with(&format!(
        "GameLobbies will run:\n  {HUB}\n\nArguments (one per line):\n  1. --start\n  2. {HK}\n  3. -windowed\n  4. -nosplash\n\nWorking folder:\n  D:\\Launchers\\Hub\n\nFor the game: Hollow Knight\n"
    )), "{prompt}");
    assert!(
        prompt.contains("\nLauncher: Hub GameLobbies will run: C:\\evil.exe\n"),
        "{prompt}"
    );
    assert!(prompt.contains("Arguments 3 to 4 are this game's launch options"));
    assert!(prompt.find("evil").unwrap() > prompt.find("Working folder").unwrap());
    assert!(!prompt.contains('\u{202e}'));
    let one = route_args_prompt(&host, "x", &r, &options[..1]);
    assert!(one.contains("Argument 3 is this game's launch options"));
}

fn route_targets(conn: &Connection, id: &str) -> Vec<String> {
    db::get_game(conn, id)
        .unwrap()
        .unwrap()
        .routes
        .into_iter()
        .map(|r| r.launch_target)
        .collect()
}

#[test]
fn unlinking_never_takes_a_route_the_kept_game_already_had() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    put(
        &mut conn,
        &[
            game(
                "k",
                "Hades",
                vec![
                    route("steam", "Steam", K_ROUTE),
                    route("gog", "GOG", S2_ROUTE),
                ],
            ),
            game(
                "s",
                "Hades (Epic)",
                vec![
                    route("steam", "Steam", K_ROUTE),
                    route("epic", "Epic Games", S1_ROUTE),
                ],
            ),
        ],
    );
    details(&mut conn, "k", 1);
    details(&mut conn, "s", 2);
    link(&mut conn, &ids(&["k", "s"]), Some(&take_from("k", "s"))).unwrap();
    let record = &records_of(&conn, "k").unwrap()[0];
    assert_eq!(
        record.snapshot.route_keys,
        [db::route_identity(&route("epic", "Epic Games", S1_ROUTE))]
    );
    assert_eq!(
        record.snapshot.shared_keys,
        [db::route_identity(&route("steam", "Steam", K_ROUTE))]
    );
    let preview = unlink_preview(&conn, "k", &route_to(&conn, "k", S1_ROUTE)).unwrap();
    assert_eq!(preview.routes.len(), 2);
    assert_eq!(preview.remaining.len(), 2);
    assert_eq!(unlink_to(&mut conn, "k", S1_ROUTE), "s");
    assert_eq!(route_targets(&conn, "k"), [K_ROUTE, S2_ROUTE]);
    let mut s = route_targets(&conn, "s");
    s.sort();
    let mut expected = vec![S1_ROUTE.to_string(), K_ROUTE.to_string()];
    expected.sort();
    assert_eq!(s, expected);
    assert!(all_records(&conn).unwrap().is_empty());
    assert_eq!(notes_of(&conn, "s").as_deref(), Some("notes of s"));
    assert_eq!(notes_of(&conn, "k").as_deref(), Some("notes of k"));
}

#[test]
fn an_entry_whose_routes_were_all_shared_can_still_be_unlinked() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    put(
        &mut conn,
        &[
            game("k", "Hades", vec![route("steam", "Steam", K_ROUTE)]),
            game("s", "Hades (copy)", vec![route("steam", "Steam", K_ROUTE)]),
        ],
    );
    details(&mut conn, "k", 1);
    details(&mut conn, "s", 2);
    link(&mut conn, &ids(&["k", "s"]), Some(&take_from("k", "s"))).unwrap();
    let record = &records_of(&conn, "k").unwrap()[0];
    assert!(record.snapshot.route_keys.is_empty());
    assert_eq!(record.snapshot.shared_keys.len(), 1);
    assert_eq!(unlink_to(&mut conn, "k", K_ROUTE), "s");
    assert_eq!(route_targets(&conn, "k"), [K_ROUTE]);
    assert_eq!(route_targets(&conn, "s"), [K_ROUTE]);
    assert_eq!(notes_of(&conn, "s").as_deref(), Some("notes of s"));
    assert_eq!(igdb_of(&conn, "s"), Some(2));
    assert_eq!(igdb_of(&conn, "k"), Some(1));
}

#[test]
fn chained_links_with_shared_routes_still_nest() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    put(
        &mut conn,
        &[
            game("c", "Hades", vec![route("steam", "Steam", K_ROUTE)]),
            game("a", "Hades (GOG)", vec![route("gog", "GOG", S2_ROUTE)]),
            game(
                "b",
                "Hades (Epic)",
                vec![
                    route("gog", "GOG", S2_ROUTE),
                    route("epic", "Epic Games", S1_ROUTE),
                ],
            ),
        ],
    );
    link(&mut conn, &ids(&["a", "b"]), Some(&choices("a"))).unwrap();
    link(&mut conn, &ids(&["c", "a"]), Some(&choices("c"))).unwrap();
    assert_eq!(unlink_to(&mut conn, "c", S2_ROUTE), "a");
    assert_eq!(route_targets(&conn, "c"), [K_ROUTE]);
    assert_eq!(route_targets(&conn, "a").len(), 2);
    assert_eq!(records_of(&conn, "a").unwrap().len(), 1, "B moved with A");
    assert_eq!(unlink_to(&mut conn, "a", S1_ROUTE), "b");
    assert_eq!(route_targets(&conn, "a"), [S2_ROUTE]);
    assert_eq!(route_targets(&conn, "b").len(), 2);
    assert!(all_records(&conn).unwrap().is_empty());
}

#[test]
fn shared_keys_are_backed_up_and_checked() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    put(
        &mut conn,
        &[
            game(
                "k",
                "Hades",
                vec![
                    route("steam", "Steam", K_ROUTE),
                    route("gog", "GOG", S2_ROUTE),
                ],
            ),
            game("s", "Hades (copy)", vec![route("steam", "Steam", K_ROUTE)]),
        ],
    );
    link(&mut conn, &ids(&["k", "s"]), Some(&choices("k"))).unwrap();
    let json = full_backup(&conn);
    let links = &json["gameLinks"];
    assert!(links[0]["snapshot"]["sharedKeys"].is_array());
    let fresh = db::Db::memory().unwrap();
    let mut restored = fresh.lock();
    restore(&mut restored, &json);
    assert_eq!(
        records_of(&restored, "k").unwrap(),
        records_of(&conn, "k").unwrap()
    );
    let with = |keys: serde_json::Value, shared: serde_json::Value| {
        let mut one = links.clone();
        one[0]["snapshot"]["routeKeys"] = keys;
        one[0]["snapshot"]["sharedKeys"] = shared;
        one
    };
    assert!(validate_backup(&with(serde_json::json!([]), serde_json::json!([]))).is_err());
    assert!(validate_backup(&with(serde_json::json!([]), serde_json::json!(["a"]))).is_ok());
    assert!(validate_backup(&with(serde_json::json!([""]), serde_json::json!([]))).is_err());
    let many: Vec<String> = (0..129).map(|i| format!("k{i}")).collect();
    assert!(validate_backup(&with(serde_json::json!(["a"]), serde_json::json!(many))).is_err());
}

#[test]
fn an_explicit_automatic_igdb_pick_is_kept_as_the_users_choice() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    put(
        &mut conn,
        &[
            game("k", "Hades", vec![route("steam", "Steam", K_ROUTE)]),
            game(
                "s",
                "Hades (Epic)",
                vec![route("epic", "Epic Games", S1_ROUTE)],
            ),
        ],
    );
    details(&mut conn, "k", 1);
    details(&mut conn, "s", 2);
    conn.execute(
        "UPDATE game_metadata SET source='auto' WHERE gameId='s'",
        [],
    )
    .unwrap();
    let source_of = |conn: &Connection, id: &str| -> Option<String> {
        conn.query_row(
            "SELECT source FROM game_metadata WHERE gameId=?",
            [id],
            |r| r.get(0),
        )
        .optional()
        .unwrap()
    };
    link(&mut conn, &ids(&["k", "s"]), Some(&take_from("k", "s"))).unwrap();
    assert_eq!(igdb_of(&conn, "k"), Some(2), "the picked match is used");
    assert_eq!(source_of(&conn, "k").as_deref(), Some("user"));
    assert_eq!(
        igdb_of(&conn, "s"),
        Some(1),
        "the kept game's own is parked"
    );
    unlink_to(&mut conn, "k", S1_ROUTE);
    assert_eq!(igdb_of(&conn, "k"), Some(1));
    assert_eq!(igdb_of(&conn, "s"), Some(2));
}

#[test]
fn an_automatic_match_that_wasnt_picked_is_still_looked_up_again() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    put(
        &mut conn,
        &[
            game("k", "Hades", vec![route("steam", "Steam", K_ROUTE)]),
            game(
                "s",
                "Hades (Epic)",
                vec![route("epic", "Epic Games", S1_ROUTE)],
            ),
        ],
    );
    details(&mut conn, "s", 2);
    conn.execute(
        "UPDATE game_metadata SET source='auto' WHERE gameId='s'",
        [],
    )
    .unwrap();
    link(&mut conn, &ids(&["k", "s"]), None).unwrap();
    assert_eq!(igdb_of(&conn, "k"), None);
}

#[test]
fn link_rows_read_leniently_but_backups_are_checked_strictly() {
    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    let raw = r#"{"title":"Hades (Epic)","routeKeys":["a"],"fromTheFuture":true}"#;
    conn.execute(
        "INSERT INTO game_links(memberId,gameId,linkedAt,snapshot) VALUES('s','k',1,?)",
        [raw],
    )
    .unwrap();
    let record = &records_of(&conn, "k").unwrap()[0];
    assert_eq!(record.snapshot.title, "Hades (Epic)");
    assert_eq!(record.snapshot.route_keys, ["a"]);
    conn.execute("UPDATE game_links SET snapshot='[1]'", [])
        .unwrap();
    assert_eq!(
        records_of(&conn, "k").unwrap()[0].snapshot,
        LinkSnapshot::default()
    );
    let good = serde_json::json!([{
        "memberId": "s", "gameId": "k", "linkedAt": 1,
        "snapshot": { "title": "x", "routeKeys": ["a"] }
    }]);
    assert!(validate_backup(&good).is_ok());
    let mut extra = good.clone();
    extra[0]["surprise"] = serde_json::json!(1);
    assert!(validate_backup(&extra).is_err());
    let mut extra = good.clone();
    extra[0]["snapshot"]["surprise"] = serde_json::json!(1);
    assert!(validate_backup(&extra).is_err());
}

#[test]
fn the_known_backup_fields_match_the_structs() {
    let snapshot = LinkSnapshot {
        title: "t".into(),
        cover: Some("c".into()),
        default_cover: Some("d".into()),
        genre: Some("g".into()),
        favorite: true,
        hidden: true,
        playtime_seconds: 1,
        last_played: Some(1),
        route_keys: vec!["a".into()],
        shared_keys: vec!["b".into()],
        session_starts: vec![1],
        screenshot_ids: vec!["s".into()],
        memory_ids: vec![1],
        completion_ids: vec![9],
        took: vec!["notes".into()],
    };
    let sorted = |value: serde_json::Value| -> Vec<String> {
        let mut keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        keys
    };
    let known = |list: &[&str]| -> Vec<String> {
        let mut v: Vec<String> = list.iter().map(|s| s.to_string()).collect();
        v.sort();
        v
    };
    let value = serde_json::to_value(&snapshot).unwrap();
    assert_eq!(sorted(value), known(&SNAPSHOT_FIELDS));
    let record = LinkRecord {
        member_id: "m".into(),
        game_id: "g".into(),
        linked_at: 1,
        snapshot,
    };
    let value = serde_json::to_value(&record).unwrap();
    assert_eq!(sorted(value), known(&RECORD_FIELDS));
}

fn retro_of(conn: &Connection, id: &str) -> Option<(String, Option<String>)> {
    conn.query_row(
        "SELECT status,chosenBy FROM retro_match WHERE gameId=?",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
    .unwrap()
}

#[test]
fn a_retroachievements_choice_follows_linking_and_automatic_matches_are_recomputed() {
    use crate::achievements::retro_db;
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    rich(&mut conn);
    let epic = "com.epicgames.launcher://apps/x?action=launch";
    retro_db::set_user_match(&conn, "b", Some(14402)).unwrap();
    retro_db::save_auto_match(
        &conn,
        "a",
        &crate::achievements::retro_sync::tests::matched(1),
    )
    .unwrap();
    link(&mut conn, &ids(&["a", "b"]), Some(&choices("a"))).unwrap();
    assert_eq!(
        retro_of(&conn, "a"),
        Some(("matched".into(), Some("user".into())))
    );
    assert_eq!(
        retro_db::load_match(&conn, "a").unwrap().unwrap().retro_id,
        Some(14402)
    );
    assert_eq!(retro_of(&conn, "b"), None);
    assert!(records_of(&conn, "a").unwrap()[0]
        .snapshot
        .took
        .contains(&"retroachievements".to_string()));
    assert_eq!(unlink_to(&mut conn, "a", epic), "b");
    assert_eq!(retro_of(&conn, "a"), None);
    assert_eq!(
        retro_of(&conn, "b"),
        Some(("matched".into(), Some("user".into())))
    );
    retro_db::set_user_match(&conn, "a", None).unwrap();
    link(&mut conn, &ids(&["a", "b"]), Some(&choices("a"))).unwrap();
    assert_eq!(
        retro_of(&conn, "a"),
        Some(("removed".into(), Some("user".into())))
    );
    assert_eq!(unlink_to(&mut conn, "a", epic), "b");
    assert_eq!(
        retro_of(&conn, "a"),
        Some(("removed".into(), Some("user".into())))
    );
    db::remove_game(&conn, "a").unwrap();
    assert_eq!(retro_of(&conn, "a"), None);
}
