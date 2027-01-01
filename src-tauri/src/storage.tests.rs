use super::*;
use std::fs;
use std::path::PathBuf;

fn route(source: &str, app_id: Option<&str>) -> GameRoute {
    GameRoute {
        source_id: source.into(),
        app_id: app_id.map(str::to_owned),
        installed: Some(true),
        ..Default::default()
    }
}

#[test]
fn the_confirmation_names_the_game_and_the_launcher() {
    let steam = handoff_prompt("Hades", &handoff(&route("steam", Some("1"))).unwrap());
    assert!(
        steam.contains("Hades") && steam.contains("Steam"),
        "{steam}"
    );
    let epic = handoff_prompt("Hades", &handoff(&route("epic", Some("x"))).unwrap());
    assert!(epic.contains("Hades") && epic.contains("Epic Games Launcher"));
    let other = handoff_prompt("Hades", &handoff(&route("local", None)).unwrap());
    assert!(other.contains("Windows Installed apps"));
    assert!(other.contains("does not delete anything"));
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "gl-storage-{name}-{}-{}",
        std::process::id(),
        now_ms()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(path: &Path, len: usize) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, vec![0u8; len]).unwrap();
}

#[test]
fn walking_sums_nested_files_and_reports_missing_paths() {
    let dir = temp("walk");
    write(&dir.join("a.bin"), 100);
    write(&dir.join("x/b.bin"), 250);
    write(&dir.join("x/y/z/c.bin"), 1000);
    fs::create_dir_all(dir.join("empty")).unwrap();
    let walked = walk_size(&dir, WALK_TIME, WALK_ENTRIES).unwrap();
    assert_eq!((walked.bytes, walked.complete), (1350, true));
    assert!(walk_size(&dir.join("missing"), WALK_TIME, WALK_ENTRIES).is_err());
    assert!(walk_size(&dir.join("a.bin"), WALK_TIME, WALK_ENTRIES).is_err());
    let capped = walk_size(&dir, WALK_TIME, 2).unwrap();
    assert!(!capped.complete);
    fs::remove_dir_all(&dir).unwrap();
}

#[cfg(windows)]
#[test]
fn junctions_inside_an_install_folder_are_not_followed() {
    let dir = temp("junction");
    let outside = temp("junction-target");
    write(&outside.join("big.bin"), 5000);
    write(&dir.join("game.bin"), 10);
    let link = dir.join("link");
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&link)
        .arg(&outside)
        .output()
        .unwrap();
    assert!(made.status.success(), "mklink failed");
    let _ = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(outside.join("loop"))
        .arg(&dir)
        .output();
    let walked = walk_size(&dir, WALK_TIME, WALK_ENTRIES).unwrap();
    assert_eq!(walked.bytes, 10);
    let through = walk_size(&link, WALK_TIME, WALK_ENTRIES).unwrap();
    assert_eq!(through.bytes, 5000);
    let _ = fs::remove_dir(&link);
    let _ = fs::remove_dir(outside.join("loop"));
    fs::remove_dir_all(&dir).unwrap();
    fs::remove_dir_all(&outside).unwrap();
}

#[test]
fn steam_size_comes_from_the_manifest() {
    let lib = temp("steam");
    let game = lib.join("steamapps/common/Game One");
    write(&game.join("g.bin"), 5);
    fs::write(
        lib.join("steamapps/appmanifest_570.acf"),
        "\"AppState\"\n{\n\t\"appid\"\t\t\"570\"\n\t\"SizeOnDisk\"\t\t\"123456789\"\n}",
    )
    .unwrap();
    let path = game.to_string_lossy().into_owned();
    assert_eq!(steam_manifest_size(&path, "570"), Some(123_456_789));
    assert_eq!(steam_manifest_size(&path, "571"), None);
    assert_eq!(steam_manifest_size(&path, "570/../x"), None);
    let other = lib.join("elsewhere/Game");
    write(&other.join("g.bin"), 5);
    assert_eq!(steam_manifest_size(&other.to_string_lossy(), "570"), None);
    let measured = measure_route(&route("steam", Some("570")), &path).unwrap();
    assert_eq!((measured.bytes, measured.source), (123_456_789, "manifest"));
    let walked = measure_route(&route("steam", Some("1")), &path).unwrap();
    assert_eq!((walked.bytes, walked.source), (5, "scan"));
    fs::remove_dir_all(&lib).unwrap();
}

#[test]
fn uninstall_links_use_fixed_templates() {
    let h = |s: &str, id: Option<&str>| handoff(&route(s, id));
    assert_eq!(
        h("steam", Some("570")).unwrap().uri,
        "steam://uninstall/570"
    );
    assert_eq!(
        h("gog-galaxy", Some("1207658924")).unwrap().uri,
        "goggalaxy://openGameView/1207658924"
    );
    assert_eq!(h("epic", Some("Fortnite")).unwrap().uri, URI_EPIC_LIBRARY);
    assert_eq!(h("epic", None).unwrap().uri, URI_EPIC_LIBRARY);
    assert_eq!(h("xbox", None).unwrap().uri, URI_APPS);
    assert_eq!(h("local", Some("C:\\Games\\x")).unwrap().uri, URI_APPS);
    assert!(h("rom", Some("c:\\roms\\a.iso")).is_err());
}

#[test]
fn uninstall_ids_cannot_inject_anything() {
    for bad in [
        "570//-console",
        "570/../../x",
        "570?x=1",
        "570#a",
        "570 ",
        " 570",
        "570\n",
        "-1",
        "5.7",
        "",
        "０５７０",
        "12345678901",
        "570%2f..",
        "570@evil",
        "570:80",
    ] {
        assert!(handoff(&route("steam", Some(bad))).is_err(), "{bad:?}");
    }
    for bad in ["1/../2", "abc", "1?x", "", "123456789012345678901"] {
        assert!(handoff(&route("gog-galaxy", Some(bad))).is_err(), "{bad:?}");
    }
    assert!(handoff(&route("steam", None)).is_err());
    for uri in [
        handoff(&route("steam", Some("1"))).unwrap().uri,
        URI_EPIC_LIBRARY.to_owned(),
        handoff(&route("gog-galaxy", Some("5"))).unwrap().uri,
    ] {
        assert!(crate::launch::validate_launch_uri(&uri).is_ok(), "{uri}");
    }
}

fn insert(conn: &Connection, id: &str) {
    conn.execute(
        "INSERT INTO games(id,title,store) VALUES(?,?, 'Steam')",
        params![id, id],
    )
    .unwrap();
}

#[test]
fn existing_games_are_backfilled_as_seen_and_new_ones_are_recent() {
    let dir = temp("recent");
    let file = dir.join("library.sqlite");
    {
        let conn = Connection::open(&file).unwrap();
        conn.execute_batch(
            "CREATE TABLE games(id TEXT PRIMARY KEY,title TEXT NOT NULL COLLATE NOCASE,cover TEXT,defaultCover TEXT,store TEXT NOT NULL,genre TEXT,playtimeMinutes INTEGER NOT NULL DEFAULT 0,playtimeSeconds INTEGER NOT NULL DEFAULT 0,lastPlayed INTEGER,hidden INTEGER NOT NULL DEFAULT 0,favorite INTEGER NOT NULL DEFAULT 0,routes TEXT NOT NULL DEFAULT '[]');",
        )
        .unwrap();
        insert(&conn, "old1");
        insert(&conn, "old2");
    }
    let now = {
        let db = db::Db::open(&file).unwrap();
        let conn = db.lock();
        assert!(recent(&conn, now_ms()).unwrap().is_empty());
        insert(&conn, "new1");
        let now = now_ms();
        let list = recent(&conn, now).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].game_id, "new1");
        now
    };
    let db = db::Db::open(&file).unwrap();
    let conn = db.lock();
    assert_eq!(recent(&conn, now).unwrap().len(), 1);
    mark_seen(&conn, Some("new1")).unwrap();
    assert!(recent(&conn, now).unwrap().is_empty());
    drop(conn);
    drop(db);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn recent_is_newest_first_limited_to_the_window_and_follows_deletes() {
    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    for id in ["a", "b", "c", "d"] {
        insert(&conn, id);
    }
    let now = now_ms();
    for (id, age_days) in [("a", 1), ("b", 3), ("c", 20)] {
        conn.execute(
            "UPDATE game_added SET addedAt=? WHERE gameId=?",
            params![now - age_days * DAY_MS, id],
        )
        .unwrap();
    }
    let ids = |conn: &Connection| -> Vec<String> {
        recent(conn, now)
            .unwrap()
            .into_iter()
            .map(|r| r.game_id)
            .collect()
    };
    assert_eq!(ids(&conn), ["d", "a", "b"]);
    mark_seen(&conn, None).unwrap();
    assert!(ids(&conn).is_empty());
    insert(&conn, "e");
    conn.execute("DELETE FROM games WHERE id='e'", []).unwrap();
    assert!(ids(&conn).is_empty());
    let rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM game_added WHERE gameId='e'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rows, 0);
}

#[test]
fn restore_keeps_backed_up_flags_and_does_not_flood_the_shelf() {
    let db = db::Db::memory().unwrap();
    let conn = db.lock();
    insert(&conn, "a");
    insert(&conn, "b");
    let entries = [GameAddedEntry {
        game_id: "b".into(),
        added_at: now_ms() - DAY_MS,
        seen: false,
    }];
    restore_added(&conn, &["a", "b"], Some(&entries)).unwrap();
    let ids: Vec<_> = recent(&conn, now_ms())
        .unwrap()
        .into_iter()
        .map(|r| r.game_id)
        .collect();
    assert_eq!(ids, ["b"]);
    restore_added(&conn, &["a", "b"], None).unwrap();
    assert!(recent(&conn, now_ms()).unwrap().is_empty());
    assert_eq!(all_added(&conn).unwrap().len(), 2);
}

#[test]
fn backups_carry_the_seen_flags_and_old_backups_still_import() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    insert(&conn, "a");
    insert(&conn, "b");
    mark_seen(&conn, Some("a")).unwrap();
    let backup = crate::types::Backup {
        games: db::all_games(&conn).unwrap(),
        settings: None,
        emulators: None,
        game_page_custom: None,
        game_notes: None,
        game_added: Some(all_added(&conn).unwrap()),
        play_sessions: None,
        game_links: None,
        collections: None,
        backlog: None,
        reviews: None,
        beat_times: None,
        game_achievement_sources: None,
        retro_matches: None,
        blocked_games: None,
        launchers: None,
    };
    let text = serde_json::to_value(&backup).unwrap();
    assert!(text["gameAdded"].is_array());
    let fresh = db::Db::memory().unwrap();
    let mut target = fresh.lock();
    let parsed = crate::validation::backup(&text).unwrap();
    db::restore_backup(&mut target, &parsed).unwrap();
    let ids: Vec<_> = recent(&target, now_ms())
        .unwrap()
        .into_iter()
        .map(|r| r.game_id)
        .collect();
    assert_eq!(ids, ["b"]);
    let mut bad = text.clone();
    bad["gameAdded"] = serde_json::json!([{ "gameId": "a" }]);
    assert!(crate::validation::backup(&bad).is_err());
    let mut old = text;
    old.as_object_mut().unwrap().remove("gameAdded");
    let parsed = crate::validation::backup(&old).unwrap();
    db::restore_backup(&mut conn, &parsed).unwrap();
    assert!(recent(&conn, now_ms()).unwrap().is_empty());
}

#[test]
fn report_lists_installed_games_with_cached_sizes_and_unknowns() {
    let db = db::Db::memory().unwrap();
    let mut conn = db.lock();
    let game = |id: &str, installed: bool, path: Option<&str>| Game {
        id: id.into(),
        title: id.into(),
        store: "Steam".into(),
        routes: vec![GameRoute {
            source_id: "steam".into(),
            app_id: Some(id.len().to_string() + &"0".repeat(id.len())),
            install_path: path.map(str::to_owned),
            installed: Some(installed),
            ..Default::default()
        }],
        ..Default::default()
    };
    db::upsert_imported_games(
        &mut conn,
        &[
            game("sized", true, Some("C:\\g\\sized")),
            game("nopath", true, None),
            game("gone", false, Some("C:\\g\\gone")),
            game("unmeasured", true, Some("C:\\g\\unmeasured")),
        ],
    )
    .unwrap();
    put_size(
        &conn,
        "sized",
        "C:\\g\\sized",
        &Measured {
            bytes: 4096,
            partial: false,
            source: "scan",
        },
        7,
    )
    .unwrap();
    let rep = report(&conn).unwrap();
    assert_eq!(rep.entries.len(), 3);
    assert_eq!(rep.total_bytes, 4096);
    let by = |id: &str| rep.entries.iter().find(|e| e.game_id == id).unwrap();
    assert_eq!(by("sized").bytes, Some(4096));
    assert_eq!(by("sized").uninstall.as_ref().unwrap().kind, "uninstall");
    assert_eq!(by("nopath").bytes, None);
    assert_eq!(by("nopath").install_path, None);
    assert_eq!(by("unmeasured").bytes, None);
    db::remove_game(&conn, "sized").unwrap();
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM install_sizes", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0);
}
