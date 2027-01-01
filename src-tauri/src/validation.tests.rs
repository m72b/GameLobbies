use super::*;
use serde_json::json;

fn route() -> Value {
    json!({ "sourceId": "steam", "store": "Steam", "appId": "570", "launchTarget": "steam://run/570", "installed": true })
}
fn game_json() -> Value {
    json!({ "id": "steam:570", "title": "Dota 2", "store": "Steam", "playtimeMinutes": 0, "hidden": false, "favorite": false, "routes": [route()] })
}
fn settings_json() -> Value {
    json!({ "scanIntervalHours": 0, "posterWidth": 172, "showBadges": true, "animations": true, "tracking": true,
        "theme": { "name": "Default", "bg": "#101113", "surface": "#181a1d", "surface2": "#22252a", "accent": "#75d18a", "text": "#f2f3f4", "muted": "#969ba3", "radius": "10px", "gap": "9px", "font": "Inter, Segoe UI, sans-serif", "hover": "lift" } })
}
fn with(mut v: Value, key: &str, extra: Value) -> Value {
    v.as_object_mut().unwrap().insert(key.into(), extra);
    v
}

#[test]
fn backup_game_notes_are_validated_on_import() {
    let good = json!({ "games": [game_json()], "gameNotes": {
        "notes": [{ "gameId": "steam:570", "rating": 4.5, "notes": "n" }],
        "memories": [{ "gameId": "steam:570", "date": "2025-01-31", "text": "t" }],
        "input": [{ "gameId": "steam:570", "support": "full", "supportSource": "steam" }] } });
    assert!(backup(&good).unwrap().game_notes.is_some());
    assert!(backup(&json!({ "games": [game_json()] }))
        .unwrap()
        .game_notes
        .is_none());
    for bad in [
        json!({ "notes": [{ "gameId": "steam:570", "rating": 9 }] }),
        json!({ "memories": [{ "gameId": "steam:570", "date": "2025-02-31", "text": "t" }] }),
        json!({ "input": [{ "gameId": "steam:570", "support": "maybe" }] }),
        json!({ "notes": [{ "gameId": "steam:570", "notes": "x".repeat(5001) }] }),
        json!({ "input": [{ "gameId": "steam:570", "support": "full", "exe": "x" }] }),
    ] {
        assert!(backup(&with(json!({ "games": [game_json()] }), "gameNotes", bad)).is_err());
    }
}

#[test]
fn library_and_backup_accept_app_data_and_reject_unexpected_fields() {
    assert_eq!(
        game_patch(&with(game_json(), "favorite", json!(true)))
            .unwrap()
            .favorite,
        Some(true)
    );
    assert_eq!(game(&game_json()).unwrap().routes.len(), 1);
    assert_eq!(
        backup(&json!({ "games": [game_json()], "settings": settings_json() }))
            .unwrap()
            .games
            .len(),
        1
    );
    assert!(game_patch(&with(game_json(), "arbitrary", json!("value"))).is_err());
    assert!(backup(&json!({ "games": [with(game_json(), "unexpected", json!(true))] })).is_err());
    assert!(
        game_patch(&json!({ "id": "x", "routes": [with(route(), "extra", json!(1))] })).is_err()
    );
}

fn exe_route() -> GameRoute {
    GameRoute {
        source_id: "local".into(),
        store: "Custom".into(),
        app_id: Some(r"c:\games\cairn\cairn.exe".into()),
        launch_target: r"C:\Games\Cairn\Cairn.exe".into(),
        install_path: Some(r"C:\Games\Cairn".into()),
        installed: Some(true),
        ..Default::default()
    }
}
fn rom_route() -> GameRoute {
    GameRoute {
        source_id: "rom".into(),
        store: "Emulator".into(),
        launch_target: r"D:\Roms\GBA\Game.gba".into(),
        system: Some("gba".into()),
        emulator_id: Some("mgba".into()),
        ..Default::default()
    }
}
fn renderer_save(stored: &[GameRoute], edit: impl FnOnce(&mut Value)) -> Result<()> {
    let mut game = json!({ "id": "local:cairn", "title": "Cairn", "routes": stored });
    edit(&mut game);
    let patch = game_patch(&game)?;
    check_renderer_routes(stored, patch.routes.as_deref().unwrap_or_default())
}

#[test]
fn the_renderer_cannot_add_or_change_launcher_labels() {
    let mut labelled = exe_route();
    labelled.launcher_id = Some("app".into());
    let stored = vec![exe_route(), labelled.clone(), rom_route()];
    assert!(renderer_save(&stored, |g| g["routes"][1]["installed"] = json!(false)).is_ok());
    let unlabelled = vec![exe_route(), rom_route()];
    assert!(renderer_save(&unlabelled, |g| g["routes"][0]["launcherId"] = json!("app")).is_err());
    assert!(renderer_save(&stored, |g| g["routes"][1]["launcherId"] = json!("other")).is_err());
    assert!(renderer_save(&stored, |g| g["routes"][2]["launcherId"] = json!("app")).is_err());
    let only_labelled = vec![labelled.clone()];
    assert!(renderer_save(&only_labelled, |g| {
        g["routes"][0].as_object_mut().unwrap().remove("launcherId");
    })
    .is_err());
    assert!(renderer_save(&stored, |g| {
        g["routes"].as_array_mut().unwrap().push(json!({
            "sourceId": "manual", "store": "Steam", "launchTarget": "steam://rungameid/400",
            "launcherId": "app"
        }));
    })
    .is_err());
    assert!(renderer_save(&stored, |g| {
        g["routes"].as_array_mut().unwrap().push(json!({
            "sourceId": "manual", "store": "Steam", "launchTarget": "steam://rungameid/400"
        }));
    })
    .is_ok());
    assert!(renderer_save(&stored, |g| {
        g["routes"].as_array_mut().unwrap().push(json!({
            "sourceId": "local", "store": "Custom", "launchTarget": r"C:\Windows\System32\cmd.exe",
            "launcherId": "app"
        }));
    })
    .is_err());
    assert!(game_patch(&json!({ "id": "x", "routes": [{
        "sourceId": "local", "store": "Custom", "launchTarget": "x", "launcherId": "../x"
    }] }))
    .is_err());
}

#[test]
fn renderer_saves_keep_program_routes_unchanged() {
    let stored = vec![exe_route(), rom_route(), {
        let mut r = exe_route();
        r.source_id = "gog".into();
        r.launch_args = Some(r#"["/play"]"#.into());
        r
    }];
    assert!(renderer_save(&stored, |g| {
        g["title"] = json!("Cairn (2025)");
        g["favorite"] = json!(true);
        g["cover"] = json!("https://cdn2.steamgriddb.com/grid/a.png");
        g["routes"][0]["installed"] = json!(false);
        g["routes"][0]["playtimeMinutes"] = json!(5);
    })
    .is_ok());
    assert!(renderer_save(&stored, |g| {
        let routes = g["routes"].as_array_mut().unwrap();
        routes.reverse();
        routes.pop();
    })
    .is_ok());
    assert!(renderer_save(&stored, |g| g["routes"][0]["launchArgs"] = json!("")).is_ok());

    let calc = r"C:\Windows\System32\calc.exe";
    for (what, edit) in [
        (
            "exe target",
            Box::new(|g: &mut Value| g["routes"][0]["launchTarget"] = json!(calc))
                as Box<dyn FnOnce(&mut Value)>,
        ),
        (
            "exe args",
            Box::new(|g: &mut Value| g["routes"][0]["launchArgs"] = json!(r#"["/c","calc"]"#)),
        ),
        (
            "args on a store program",
            Box::new(|g: &mut Value| g["routes"][2]["launchArgs"] = json!(r#"["/evil"]"#)),
        ),
        (
            "source",
            Box::new(|g: &mut Value| g["routes"][2]["sourceId"] = json!("custom")),
        ),
        (
            "rom file",
            Box::new(|g: &mut Value| g["routes"][1]["launchTarget"] = json!(calc)),
        ),
        (
            "emulator",
            Box::new(|g: &mut Value| g["routes"][1]["emulatorId"] = json!("other")),
        ),
        (
            "install path",
            Box::new(|g: &mut Value| g["routes"][0]["installPath"] = json!(r"C:\Windows")),
        ),
        (
            "new exe route",
            Box::new(move |g: &mut Value| {
                g["routes"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({ "sourceId": "custom", "store": "Custom", "launchTarget": calc }))
            }),
        ),
        (
            "new rom route",
            Box::new(move |g: &mut Value| {
                g["routes"].as_array_mut().unwrap().push(json!({ "sourceId": "rom", "store": "Emulator", "launchTarget": calc, "system": "gba" }))
            }),
        ),
        (
            "shell route",
            Box::new(|g: &mut Value| {
                g["routes"][0]["launchTarget"] = json!(r"shell:AppsFolder\Evil!App")
            }),
        ),
        (
            "file link",
            Box::new(|g: &mut Value| {
                g["routes"][0]["launchTarget"] = json!("file:///C:/Windows/System32/calc.exe")
            }),
        ),
    ] {
        assert!(
            renderer_save(&stored, edit).is_err(),
            "{what} should be refused"
        );
    }
    assert!(check_renderer_routes(&[], &[exe_route()]).is_err());
}

#[test]
fn renderer_saves_may_add_and_edit_store_links() {
    let stored = vec![route_of(&route())];
    assert!(renderer_save(&stored, |g| g["routes"][0]["launchTarget"] =
        json!("steam://run/730"))
    .is_ok());
    assert!(renderer_save(&stored, |g| g["routes"].as_array_mut().unwrap().push(
        json!({ "sourceId": "custom", "store": "Custom", "launchTarget": "com.epicgames.launcher://apps/x?action=launch" })
    ))
    .is_ok());
    let with_folder = vec![exe_route()];
    assert!(renderer_save(&with_folder, |g| g["routes"].as_array_mut().unwrap().push(
        json!({ "sourceId": "custom", "store": "Custom", "launchTarget": "steam://rungameid/7/", "installPath": r"C:\Games\Cairn" })
    ))
    .is_ok());
    for bad in [
        json!({ "sourceId": "custom", "store": "Custom", "launchTarget": "steam://run/1", "launchArgs": "-x" }),
        json!({ "sourceId": "rom", "store": "Emulator", "launchTarget": "steam://run/1", "system": "gba" }),
        json!({ "sourceId": "custom", "store": "Custom", "launchTarget": "steam://run/1", "emulatorId": "mgba" }),
        json!({ "sourceId": "custom", "store": "Custom", "launchTarget": "https://evil.example/x.exe" }),
        json!({ "sourceId": "custom", "store": "Custom", "launchTarget": "ms-settings:" }),
        json!({ "sourceId": "custom", "store": "Custom", "launchTarget": r"xbox:x\..\..\Windows\System32\calc.exe" }),
        json!({ "sourceId": "custom", "store": "Custom", "launchTarget": r"xbox:\..\x.exe" }),
        json!({ "sourceId": "custom", "store": "Custom", "launchTarget": "uplay:launch/1" }),
        json!({ "sourceId": "custom", "store": "Custom", "launchTarget": "steam:run/1" }),
        json!({ "sourceId": "custom", "store": "Custom", "launchTarget": "steam://run/570//-console +exec x" }),
        json!({ "sourceId": "custom", "store": "Custom", "launchTarget": "steam://run/570/-novid" }),
        json!({ "sourceId": "custom", "store": "Custom", "launchTarget": "steam://uninstall/570" }),
        json!({ "sourceId": "custom", "store": "Custom", "launchTarget": "steam://run/1", "system": "gba" }),
        json!({ "sourceId": "custom", "store": "Custom", "launchTarget": "steam://run/1", "installPath": r"\\attacker\share" }),
    ] {
        assert!(
            renderer_save(&stored, |g| g["routes"]
                .as_array_mut()
                .unwrap()
                .push(bad.clone()))
            .is_err(),
            "{bad}"
        );
    }
}

#[test]
fn renderer_links_keep_only_app_ids_the_game_already_has() {
    let stored = vec![route_of(&route())];
    let push = |link: Value| {
        renderer_save(&stored, move |g| {
            g["routes"].as_array_mut().unwrap().push(link)
        })
    };
    assert!(push(
        json!({ "sourceId": "custom", "store": "Custom", "launchTarget": "steam://run/730" })
    )
    .is_ok());
    assert!(push(json!({ "sourceId": "custom", "store": "Custom", "launchTarget": "steam://run/730", "appId": "" })).is_ok());
    assert!(push(json!({ "sourceId": "custom", "store": "Custom", "launchTarget": "steam://run/730", "appId": "570" })).is_ok());
    assert!(renderer_save(&stored, |g| g["routes"][0]["launchTarget"] =
        json!("steam://run/730"))
    .is_ok());
    assert!(push(json!({ "sourceId": "custom", "store": "Custom", "launchTarget": "steam://run/730", "appId": "730" })).is_err());
    assert!(push(json!({ "sourceId": "custom", "store": "Custom", "launchTarget": "steam://run/730", "appId": "--config=x" })).is_err());
    assert!(renderer_save(&stored, |g| g["routes"][0]["appId"] = json!("730")).is_err());
    assert!(renderer_save(&[], |g| g["routes"] = json!([route()])).is_err());
}

#[test]
fn renderer_links_have_one_shape_per_store() {
    let ok =
        |raw: &str| crate::launch::validate_launch_uri(raw).is_ok_and(|uri| renderer_link_ok(&uri));
    for good in [
        "steam://run/570".to_string(),
        "steam://rungameid/570/".into(),
        crate::importers::epic::launch_uri("Fortnite Game", "launch"),
        crate::importers::epic::launch_uri("ns:cat:app", "install"),
        format!(
            "goggalaxy://openGameView/{}",
            crate::platform::encode_uri_component("1207658924")
        ),
        "com.epicgames.launcher://apps/Fortnite?action=launch".into(),
        "uplay://launch/635/0".into(),
        "origin2://game/launch?offerIds=OFB-EAST:109552677".into(),
        "battlenet://WoW".into(),
    ] {
        assert!(ok(&good), "{good} should pass");
    }
    for bad in [
        "steam://run/570//-console",
        "steam://run/abc",
        "steam://open/console",
        "steam://run/570?x=1",
        "steam://run/570#x",
        "com.epicgames.launcher://apps/x?action=launch&silent=true&extra=1",
        "com.epicgames.launcher://apps/x?action=uninstall",
        "com.epicgames.launcher://apps/x?action=launch&action=install",
        "com.epicgames.launcher://apps/x",
        "com.epicgames.launcher://apps/x/y?action=launch",
        "com.epicgames.launcher://store",
        "goggalaxy://openGameView/1?x=1",
        "goggalaxy://runGame/1",
        "uplay://launch/635/1",
        "uplay://launch/635/0/-x",
        "origin2://game/launch?offerIds=1&autoDownload=1",
        "origin2://game/download?offerIds=1",
        "battlenet://WoW/x",
        "battlenet://WoW?x=1",
        "eaapp://launch/1",
        "xbox://x",
        "ms-xbox-gamepass://x",
    ] {
        assert!(!ok(bad), "{bad} should be refused");
    }
}

fn route_of(v: &Value) -> GameRoute {
    super::route(v).unwrap()
}

#[test]
fn disabled_stores_must_be_known_and_distinct() {
    assert!(settings_patch(&json!({ "disabledStores": ["steam", "xbox"] })).is_ok());
    assert!(settings_patch(&json!({ "disabledStores": [] })).is_ok());
    assert!(settings_patch(&json!({ "disabledStores": ["legendary"] })).is_err());
    assert!(settings_patch(&json!({ "disabledStores": ["gog", "gog"] })).is_err());
    assert!(settings_patch(&json!({ "disabledStores": "steam" })).is_err());
    assert!(settings_patch(&json!({ "steamApiKey": "x" })).is_err());
}

#[test]
fn settings_and_emulator_enforce_bounds_and_known_fields() {
    assert_eq!(
        settings_patch(&json!({ "posterWidth": 220, "tracking": false })).unwrap()["posterWidth"],
        220
    );
    assert!(settings_patch(&json!({ "posterWidth": 999 })).is_err());
    assert!(settings_patch(&json!({ "tracking": true, "unknownSetting": true })).is_err());
    assert_eq!(
        settings_patch(&json!({ "steamGridDbAutoFetch": false })).unwrap()["steamGridDbAutoFetch"],
        false
    );
    assert!(settings_patch(&json!({ "steamGridDbAutoFetch": "yes" })).is_err());
    let patch = settings_patch(&json!({
        "showOnlyInstalled": false,
        "steamGridDbStyles": ["alternate", "no_logo"],
        "steamGridDbAnimated": true,
        "steamGridDbNsfw": true,
        "steamGridDbHumor": false
    }))
    .unwrap();
    assert_eq!(patch["steamGridDbStyles"], json!(["alternate", "no_logo"]));
    assert!(settings_patch(&json!({ "steamGridDbStyles": [] })).is_ok());
    assert!(settings_patch(&json!({
        "trackingExcludedGameIds": (0..MAX_EXCLUDED_GAMES).map(|i| i.to_string()).collect::<Vec<_>>()
    }))
    .is_ok());
    assert!(
        settings_patch(&json!({ "trackingExcludedGameIds": ["x".repeat(MAX_GAME_ID_LEN)] }))
            .is_ok()
    );
    assert_eq!(
        settings_patch(&json!({ "detectExternalLaunches": false })).unwrap()
            ["detectExternalLaunches"],
        false
    );
    assert_eq!(
        settings_patch(&json!({ "suggestUnknownGames": false })).unwrap()["suggestUnknownGames"],
        false
    );
    assert!(settings_patch(&json!({ "suggestUnknownGames": "no" })).is_err());
    assert!(settings_patch(&json!({ "suggestUnknownGames": 0 })).is_err());
    let mut stored = serde_json::to_value(crate::types::Settings::default()).unwrap();
    stored
        .as_object_mut()
        .unwrap()
        .remove("suggestUnknownGames");
    let stored: crate::types::Settings = serde_json::from_value(stored).unwrap();
    assert!(stored.suggest_unknown_games);
    assert_eq!(
        settings_patch(&json!({ "minimizeOnLaunch": false })).unwrap()["minimizeOnLaunch"],
        false
    );
    assert!(settings_patch(&json!({ "minimizeOnLaunch": "yes" })).is_err());
    for key in ["launchOnBoot", "minimizeToTray", "closeToTray"] {
        assert_eq!(settings_patch(&json!({ key: true })).unwrap()[key], true);
        assert_eq!(settings_patch(&json!({ key: false })).unwrap()[key], false);
        for bad in [json!("yes"), json!(1), json!([])] {
            assert!(settings_patch(&json!({ key: bad })).is_err(), "{key} {bad}");
        }
    }
    let fresh = crate::types::Settings::default();
    assert!(!fresh.launch_on_boot && !fresh.minimize_to_tray && !fresh.close_to_tray);
    for ok in ["system", "full", "reduced", "off"] {
        assert_eq!(
            settings_patch(&json!({ "motion": ok })).unwrap()["motion"],
            ok
        );
    }
    for bad in [
        json!("fast"),
        json!(""),
        json!(true),
        json!("OFF"),
        json!("Full"),
    ] {
        assert!(settings_patch(&json!({ "motion": bad })).is_err(), "{bad}");
    }
    assert_eq!(crate::types::Settings::default().motion, "system");
    let old: crate::types::Settings = serde_json::from_value(json!({
        "scanIntervalHours": 0, "posterWidth": 172, "showBadges": true, "animations": true,
        "tracking": true, "theme": serde_json::to_value(crate::types::ThemeTokens::default()).unwrap()
    }))
    .unwrap();
    assert_eq!(old.motion, "system");
    assert!(crate::types::Settings::default().minimize_on_launch);
    for bad in [
        json!({ "showOnlyInstalled": 1 }),
        json!({ "steamGridDbAnimated": "true" }),
        json!({ "steamGridDbHumor": [] }),
        json!({ "detectExternalLaunches": "no" }),
        json!({ "trackingExcludedGameIds": "steam:1" }),
        json!({ "trackingExcludedGameIds": ["steam:1", "steam:1"] }),
        json!({ "trackingExcludedGameIds": [""] }),
        json!({ "trackingExcludedGameIds": [1] }),
        json!({ "trackingExcludedGameIds": ["x".repeat(MAX_GAME_ID_LEN + 1)] }),
        json!({ "trackingExcludedGameIds": (0..=MAX_EXCLUDED_GAMES).map(|i| i.to_string()).collect::<Vec<_>>() }),
        json!({ "steamGridDbStyles": "alternate" }),
        json!({ "steamGridDbStyles": ["alternate", "alternate"] }),
        json!({ "steamGridDbStyles": ["Alternate"] }),
        json!({ "steamGridDbStyles": ["photo"] }),
        json!({ "steamGridDbStyles": [1] }),
        json!({ "steamGridDbStyles": ["alternate,blurred"] }),
    ] {
        assert!(settings_patch(&bad).is_err(), "{bad} should be rejected");
    }
    let ok = emulator(&json!({ "id": "dolphin", "name": "Dolphin", "executable": r"C:\Emu\Dolphin.exe", "args": "--exec {rom}", "romFolders": ["D:/Roms"], "extensions": [".iso"] })).unwrap();
    assert_eq!(ok.extensions[0], ".iso");
    for bad in [
        "Dolphin.exe",
        r"C:\Emu\run.bat",
        r"\\server\share\emu.exe",
        r"C:\Emu\",
        "/usr/bin/emu.exe",
    ] {
        let profile = json!({ "id": "x", "name": "X", "executable": bad, "args": "", "romFolders": [], "extensions": [] });
        assert!(emulator(&profile).is_err(), "{bad}");
        assert!(
            backup(&json!({ "games": [], "emulators": [profile] })).is_err(),
            "{bad}"
        );
    }
    assert!(emulator(&json!({ "id": "x", "name": "X", "executable": "d:/emu/X.EXE", "args": "", "romFolders": [], "extensions": [] })).is_ok());
    assert!(emulator(&json!({ "id": "bad", "name": "Bad", "executable": "", "args": "", "romFolders": [], "extensions": ["iso"] })).is_err());
}

#[test]
fn the_language_is_a_known_one_and_old_settings_follow_windows() {
    for ok in crate::types::LANGUAGE_CHOICES {
        assert_eq!(
            settings_patch(&json!({ "language": ok })).unwrap()["language"],
            ok
        );
    }
    for bad in [json!("de"), json!(""), json!(1), json!(["en"])] {
        assert!(settings_patch(&json!({ "language": bad })).is_err());
    }
    let mut old = serde_json::to_value(crate::types::Settings::default()).unwrap();
    old.as_object_mut().unwrap().remove("language");
    let old: crate::types::Settings = serde_json::from_value(old).unwrap();
    assert_eq!(old.language, "system");
}

#[test]
fn grid_density_is_one_of_three_names_and_old_settings_get_default() {
    for ok in ["comfortable", "default", "compact"] {
        assert_eq!(
            settings_patch(&json!({ "gridDensity": ok })).unwrap()["gridDensity"],
            ok
        );
    }
    for bad in [
        json!("tight"),
        json!(""),
        json!("Compact"),
        json!(2),
        json!(true),
        json!(["compact"]),
    ] {
        assert!(
            settings_patch(&json!({ "gridDensity": bad })).is_err(),
            "{bad}"
        );
    }
    assert_eq!(crate::types::Settings::default().grid_density, "default");
    let old: crate::types::Settings = serde_json::from_value(json!({
        "scanIntervalHours": 0, "posterWidth": 172, "showBadges": true, "animations": true,
        "tracking": true, "theme": serde_json::to_value(crate::types::ThemeTokens::default()).unwrap()
    }))
    .unwrap();
    assert_eq!(old.grid_density, "default");
    let saved = backup(&json!({ "games": [], "settings": serde_json::to_value(crate::types::Settings::default()).unwrap() })).unwrap();
    assert_eq!(saved.settings.unwrap().grid_density, "default");
}

#[test]
fn assigned_is_kept_only_on_launcher_routes() {
    let routes = |extra: Value| {
        let mut r = route();
        for (k, v) in extra.as_object().unwrap() {
            r.as_object_mut().unwrap().insert(k.clone(), v.clone());
        }
        let g = with(game_json(), "routes", json!([r]));
        backup(&json!({ "games": [g] })).unwrap().games[0]
            .routes
            .clone()
    };
    assert_eq!(routes(json!({ "assigned": true }))[0].assigned, None);
    assert_eq!(
        routes(json!({ "assigned": true, "launcherId": "heroic" }))[0].assigned,
        Some(true)
    );
    let launcher = routes(json!({
        "assigned": true, "sourceId": "launcher:heroic", "launchTarget": r"C:\Games\g.exe"
    }));
    assert_eq!(launcher[0].assigned, Some(true));
}

#[test]
fn titles_lose_control_characters_instead_of_failing() {
    let g = with(game_json(), "title", json!("Dota\t2\n\u{202e}x\u{7}"));
    let parsed = backup(&json!({ "games": [g] })).unwrap();
    assert_eq!(parsed.games[0].title, "Dota 2 x");
    let database = crate::db::Db::memory().unwrap();
    let mut conn = database.lock();
    assert_eq!(crate::db::restore_backup(&mut conn, &parsed).unwrap(), 1);
    let stored = crate::db::get_game(&conn, "steam:570").unwrap().unwrap();
    assert_eq!(stored.title, "Dota 2 x");
}

#[test]
fn joiners_survive_titles_and_backup_restore() {
    for title in ["👨\u{200d}👩", "می\u{200c}خواهم", "a\u{200b}b"] {
        let g = with(game_json(), "title", json!(title));
        let parsed = backup(&json!({ "games": [g] })).unwrap();
        assert_eq!(parsed.games[0].title, title);
        let database = crate::db::Db::memory().unwrap();
        let mut conn = database.lock();
        assert_eq!(crate::db::restore_backup(&mut conn, &parsed).unwrap(), 1);
        let stored = crate::db::get_game(&conn, "steam:570").unwrap().unwrap();
        assert_eq!(stored.title, title);
    }
    assert_eq!(plain_text("a\u{200e}\u{feff}\u{061c}b"), "ab");
}

#[test]
fn prompt_escaping_is_verbatim_except_hidden_characters() {
    assert_eq!(
        escape_for_prompt("C:\\a  b\n\u{202e}x\u{200d}y\u{7}"),
        "C:\\a  b<U+000A><U+202E>x\u{200d}y<U+0007>"
    );
    let long = "x".repeat(1000);
    assert_eq!(escape_for_prompt(&long), long);
    for c in [
        '\u{200e}', '\u{200f}', '\u{061c}', '\u{202a}', '\u{2069}', '\u{feff}',
    ] {
        assert!(is_bidi_or_hidden(c));
    }
    for c in ['\u{200b}', '\u{200c}', '\u{200d}', 'a'] {
        assert!(!is_bidi_or_hidden(c));
    }
}

#[test]
fn routes_with_control_characters_in_paths_are_rejected() {
    for key in ["launchTarget", "installPath"] {
        for bad in ["C:\\Games\\a\nb.exe", "C:\\Games\\a\u{7}.exe"] {
            let r = with(route(), key, json!(bad));
            assert!(
                game(&with(game_json(), "routes", json!([r]))).is_err(),
                "{key} {bad:?}"
            );
        }
    }
}

#[test]
fn strings_are_trimmed_and_stores_checked() {
    let g = game_patch(&json!({ "id": " a ", "title": "  Hi  ", "store": "Steam" })).unwrap();
    assert_eq!((g.id.as_str(), g.title.as_deref()), ("a", Some("Hi")));
    assert!(game_patch(&json!({ "id": "a", "store": "Nope" })).is_err());
    assert!(https_url("http://x.example").is_err());
    assert!(https_url("https://u:p@x.example").is_err());
}

#[test]
fn backup_page_custom_entries_are_validated() {
    let entry = |extra: Value| {
        let mut v = json!({ "gameId": "steam:570" });
        for (k, val) in extra.as_object().unwrap() {
            v.as_object_mut().unwrap().insert(k.clone(), val.clone());
        }
        backup(&json!({ "games": [game_json()], "gamePageCustom": [v] }))
    };
    let minimal = entry(json!({})).unwrap().game_page_custom.unwrap();
    assert_eq!(minimal[0].custom(), GamePageCustom::default());
    let full = entry(json!({ "hero": "https://cdn2.steamgriddb.com/hero/a.png",
        "logo": "lobby-cover://logo-a-1.webp", "logoPosition": "top-center", "logoScale": 2 }))
    .unwrap()
    .game_page_custom
    .unwrap();
    assert_eq!(full[0].logo_position, LogoPosition::TopCenter);
    assert_eq!(full[0].logo_scale, 2.0);
    assert!(entry(json!({ "hero": null })).is_ok());
    for bad in [
        json!({ "hero": "https://evil.example/a.png" }),
        json!({ "logo": "lobby-cover://../library.sqlite" }),
        json!({ "logo": "lobby-cover://a/b.png" }),
        json!({ "hero": 5 }),
        json!({ "logoPosition": "left" }),
        json!({ "logoScale": 3 }),
        json!({ "logoScale": "1" }),
        json!({ "gameId": "" }),
        json!({ "gameId": "x".repeat(513) }),
        json!({ "unexpected": true }),
    ] {
        assert!(entry(bad.clone()).is_err(), "{bad}");
    }
    assert!(backup(&json!({ "games": [], "gamePageCustom": {} })).is_err());
    assert!(backup(&json!({ "games": [], "gamePageCustom": [1] })).is_err());
    assert!(backup(&json!({ "games": [] }))
        .unwrap()
        .game_page_custom
        .is_none());
}

#[test]
fn accent_and_background_settings_are_checked() {
    let good = json!({ "kind": "gradient", "color": "#102030", "color2": "#ABCDEF", "angle": 0, "image": "", "dim": 65 });
    for patch in [
        json!({ "accentColor": "theme" }),
        json!({ "accentColor": "#ff00AA" }),
        json!({ "background": good }),
        json!({ "background": { "kind": "image", "color": "#102030", "color2": "#102030", "angle": 359,
            "image": "wallpaper-0b6c3a52-6d0e-4f0c-9c55-0f6f2d8f2a11.jpg", "dim": 95 } }),
    ] {
        settings_patch(&patch).unwrap();
    }
    for accent in [
        json!("red"),
        json!("#fff"),
        json!("#12345g"),
        json!("#123456\n"),
        json!("url(x)"),
        json!(7),
    ] {
        assert!(settings_patch(&json!({ "accentColor": accent })).is_err());
    }
    for (key, bad) in [
        ("kind", json!("video")),
        ("color", json!("blue")),
        ("color2", json!("#12345678")),
        ("angle", json!(360)),
        ("angle", json!(-1)),
        ("dim", json!(64)),
        ("dim", json!(96)),
        ("image", json!("..\\library.sqlite")),
        ("image", json!("https://example.com/a.jpg")),
        ("extra", json!(1)),
    ] {
        let mut value = good.clone();
        value[key] = bad;
        assert!(
            settings_patch(&json!({ "background": value })).is_err(),
            "{key}"
        );
    }
}

#[test]
fn logo_settings_are_checked() {
    let good = json!({ "kind": "gradient", "color": "#102030", "color2": "#ABCDEF", "angle": 0, "image": "" });
    for patch in [
        json!({ "logo": good }),
        json!({ "logo": { "kind": "original", "color": "#34d17a", "color2": "#16a34a", "angle": 359, "image": "" } }),
        json!({ "logo": { "kind": "image", "color": "#34d17a", "color2": "#16a34a", "angle": 90,
            "image": "logo-0b6c3a52-6d0e-4f0c-9c55-0f6f2d8f2a11.png" } }),
    ] {
        settings_patch(&patch).unwrap();
    }
    for (key, bad) in [
        ("kind", json!("theme")),
        ("kind", json!("video")),
        ("color", json!("blue")),
        ("color", json!("#12345")),
        ("color2", json!("#12345678")),
        ("angle", json!(360)),
        ("angle", json!(-1)),
        ("image", json!("..\\library.sqlite")),
        ("image", json!("https://example.com/a.jpg")),
        (
            "image",
            json!("wallpaper-0b6c3a52-6d0e-4f0c-9c55-0f6f2d8f2a11.jpg"),
        ),
        ("extra", json!(1)),
    ] {
        let mut value = good.clone();
        value[key] = bad;
        assert!(settings_patch(&json!({ "logo": value })).is_err(), "{key}");
    }
    let mut value = good.clone();
    value.as_object_mut().unwrap().remove("angle");
    assert!(settings_patch(&json!({ "logo": value })).is_err());
    let mut wrong = json!({ "background": { "kind": "theme", "color": "#102030", "color2": "#102030", "angle": 0, "dim": 85 } });
    wrong["background"]["image"] = json!("logo-0b6c3a52-6d0e-4f0c-9c55-0f6f2d8f2a11.png");
    assert!(settings_patch(&wrong).is_err());
}

#[test]
fn settings_saved_before_accents_existed_still_load() {
    let mut old = serde_json::to_value(Settings::default()).unwrap();
    let map = old.as_object_mut().unwrap();
    map.remove("accentColor");
    map.remove("background");
    map.remove("logo");
    let loaded = settings(&old).unwrap();
    assert_eq!(loaded.accent_color, "theme");
    assert_eq!(loaded.background, AppBackground::default());
    assert_eq!(loaded.logo, AppLogo::default());
    assert_eq!(loaded.logo.kind, "accent");
    assert_eq!(
        (
            loaded.logo.color.as_str(),
            loaded.logo.color2.as_str(),
            loaded.logo.angle
        ),
        ("#34d17a", "#16a34a", 90)
    );
}

#[test]
fn controller_settings_are_checked_and_old_settings_get_defaults() {
    for ok in ["auto", "xbox", "playstation", "nintendo"] {
        assert_eq!(
            settings_patch(&json!({ "controllerButtons": ok })).unwrap()["controllerButtons"],
            ok
        );
    }
    for bad in [
        json!("Xbox"),
        json!(""),
        json!("switch"),
        json!("AUTO"),
        json!(1),
        json!(true),
        json!(["xbox"]),
    ] {
        assert!(
            settings_patch(&json!({ "controllerButtons": bad })).is_err(),
            "{bad}"
        );
    }
    for ok in [true, false] {
        assert_eq!(
            settings_patch(&json!({ "controllerSwapConfirm": ok })).unwrap()
                ["controllerSwapConfirm"],
            ok
        );
    }
    for bad in [json!("true"), json!(1), json!([])] {
        assert!(
            settings_patch(&json!({ "controllerSwapConfirm": bad })).is_err(),
            "{bad}"
        );
    }
    let defaults = crate::types::Settings::default();
    assert_eq!(defaults.controller_buttons, "auto");
    assert!(!defaults.controller_swap_confirm);

    let mut old = serde_json::to_value(&defaults).unwrap();
    let map = old.as_object_mut().unwrap();
    map.remove("controllerButtons");
    map.remove("controllerSwapConfirm");
    let loaded = settings(&old).unwrap();
    assert_eq!(loaded.controller_buttons, "auto");
    assert!(!loaded.controller_swap_confirm);

    let mut bad = serde_json::to_value(&defaults).unwrap();
    bad["controllerButtons"] = json!("gamecube");
    assert!(settings(&bad).is_err());
    assert!(backup(&json!({ "games": [], "settings": bad })).is_err());

    let mut saved = serde_json::to_value(&defaults).unwrap();
    saved["controllerButtons"] = json!("nintendo");
    saved["controllerSwapConfirm"] = json!(true);
    let restored = backup(&json!({ "games": [], "settings": saved }))
        .unwrap()
        .settings
        .unwrap();
    assert_eq!(restored.controller_buttons, "nintendo");
    assert!(restored.controller_swap_confirm);
}
