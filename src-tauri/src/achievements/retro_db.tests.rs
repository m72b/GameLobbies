use super::*;
use crate::achievements::{load_cache as steam_cache, Definition, Origin, Unlock};
use crate::db::Db;
use crate::romhash::RomHash;

const NOW: i64 = 1_800_000_000_000;
const NEW_TABLES: [&str; 8] = [
    "retro_state",
    "retro_game_list",
    "retro_game",
    "retro_game_hash",
    "retro_rom_hash",
    "retro_match",
    "retro_overview",
    "achievement_announced",
];

fn temp_file() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("gl-radb-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("library.sqlite")
}

fn old_steam_definitions() -> &'static str {
    r#"[{"id":"A1","name":"First","description":"Do it.","hidden":false,"icon":"https://cdn.akamai.steamstatic.com/a.jpg","iconLocked":null}]"#
}

fn listed(id: u32, title: &str, hashes: &[&str]) -> ListedGame {
    ListedGame {
        id,
        title: title.into(),
        console_id: 1,
        console_name: Some("Mega Drive".into()),
        icon: Some("/Images/1.png".into()),
        achievements: 3,
        points: 30,
        hashes: hashes.iter().map(|h| h.to_string()).collect(),
    }
}

#[test]
fn an_existing_library_with_steam_achievements_migrates_and_reopens_unchanged() {
    let file = temp_file();
    {
        let db = Db::open(&file).unwrap();
        let conn = db.lock();
        for t in NEW_TABLES {
            conn.execute_batch(&format!("DROP TABLE {t};")).unwrap();
        }
        conn.execute_batch(
            "ALTER TABLE achievement_cache DROP COLUMN meta; ALTER TABLE achievement_cache DROP COLUMN progressAccount;",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO games(id,title,store,routes) VALUES('steam:570','Dota','Steam','[{\"sourceId\":\"steam\",\"store\":\"Steam\",\"appId\":\"570\",\"launchTarget\":\"steam://run/570\"}]')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO achievement_cache(provider,externalId,definitions,definitionsAt,percents,percentsAt,progress,progressAt,progressFrom) VALUES('steam','570',?1,5,'{\"A1\":12.5}',6,'[{\"id\":\"A1\",\"at\":1700000000000}]',7,'thisPc')",
            [old_steam_definitions()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO game_achievement_source(gameId,provider,externalId,updatedAt) VALUES('steam:570','steam','730',1)",
            [],
        )
        .unwrap();
    }
    let version_before: i64;
    {
        let db = Db::open(&file).unwrap();
        let conn = db.lock();
        version_before = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        for t in NEW_TABLES {
            let n: i64 = conn
                .query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get(0))
                .unwrap();
            assert_eq!(n, 0, "{t}");
        }
        let cache = steam_cache(&conn, Provider::Steam, "570").unwrap();
        assert_eq!(cache.definitions.as_ref().unwrap()[0].name, "First");
        assert_eq!(cache.percents.as_ref().unwrap().get("A1"), Some(&12.5));
        assert_eq!(
            cache.progress.as_ref().unwrap()[0].at,
            Some(1_700_000_000_000)
        );
        assert_eq!(cache.origin, Some(Origin::ThisPc));
        assert_eq!(
            (cache.definitions_at, cache.percents_at, cache.progress_at),
            (5, 6, 7)
        );
        let raw: String = conn
            .query_row(
                "SELECT definitions FROM achievement_cache WHERE provider='steam'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(raw, old_steam_definitions(), "Steam rows are not rewritten");
        assert_eq!(
            crate::achievements::manual_source(&conn, "steam:570").unwrap(),
            Some((Provider::Steam, "730".into()))
        );
        migrate(&conn).unwrap();
        crate::achievements::migrate(&conn).unwrap();
        let progress =
            retro::parse_game(crate::achievements::retro::tests::GAME.as_bytes(), NOW).unwrap();
        let unlocks = progress.unlocks.clone().unwrap();
        store_game(&conn, &progress, Some(("acct", &unlocks)), NOW).unwrap();
        store_list(
            &conn,
            1,
            &[listed(1, "Sonic", &["aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"])],
            NOW,
        )
        .unwrap();
        set_user_match(&conn, "steam:570", Some(1)).unwrap();
        mark_announced(
            &conn,
            Provider::RetroAchievements,
            "acct",
            "1",
            "9",
            true,
            NOW,
        )
        .unwrap();
        set_state(&conn, "enabled", Some("0")).unwrap();
    }
    {
        let db = Db::open(&file).unwrap();
        let conn = db.lock();
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, version_before, "no schema version change");
        let cache = load_cache(&conn, 1).unwrap();
        assert_eq!(cache.definitions.as_ref().map(Vec::len), Some(3));
        assert_eq!(cache.progress_for(Some("acct")).map(Vec::len), Some(2));
        assert_eq!(cache.meta.as_ref().unwrap().title, "Sonic the Hedgehog");
        assert_eq!(
            games_for_hash(&conn, 1, "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA").unwrap(),
            [1]
        );
        assert_eq!(
            load_match(&conn, "steam:570").unwrap().unwrap().retro_id,
            Some(1)
        );
        assert!(announced(&conn, Provider::RetroAchievements, "acct", "1", "9", true).unwrap());
        assert!(!enabled(&conn).unwrap());
        assert_eq!(
            steam_cache(&conn, Provider::Steam, "570")
                .unwrap()
                .progress_at,
            7
        );
        let main_build: Vec<String> = conn
            .prepare("SELECT definitions FROM achievement_cache WHERE provider='steam'")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(
            main_build,
            [old_steam_definitions()],
            "the older build still reads its rows"
        );
    }
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

#[test]
fn steam_rows_keep_their_json_byte_for_byte() {
    let db = Db::memory().unwrap();
    let conn = db.lock();
    let defs: Vec<Definition> = serde_json::from_str(old_steam_definitions()).unwrap();
    crate::achievements::store_definitions(&conn, Provider::Steam, "570", &defs, NOW).unwrap();
    let raw: String = conn
        .query_row(
            "SELECT definitions FROM achievement_cache WHERE provider='steam'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(raw, old_steam_definitions());
    let unlocks = [Unlock {
        id: "A1".into(),
        at: None,
    }];
    assert_eq!(
        serde_json::to_string(&unlocks).unwrap(),
        r#"[{"id":"A1","at":null}]"#
    );
}

#[test]
fn titles_are_normalized_for_search() {
    assert_eq!(
        title_key("Sonic the Hedgehog (USA, Europe) [!]"),
        "sonic the hedgehog"
    );
    assert_eq!(title_key("The Legend of Zelda (Rev 1)"), "legend of zelda");
    assert_eq!(title_key("Pokémon: Red Version"), "pokémon red version");
    assert_eq!(title_key("Kirby's Adventure"), "kirbys adventure");
    assert_eq!(title_key("(Hack)"), "");
}

#[test]
fn search_prefers_exact_then_prefix_and_respects_consoles_and_limits() {
    let db = Db::memory().unwrap();
    let conn = db.lock();
    store_list(
        &conn,
        1,
        &[
            listed(1, "Sonic the Hedgehog", &[]),
            listed(2, "Sonic the Hedgehog 2", &[]),
            listed(3, "Knuckles Sonic", &[]),
        ],
        NOW,
    )
    .unwrap();
    let mut nes = listed(4, "Sonic Clone", &[]);
    nes.console_id = 7;
    store_list(&conn, 7, &[nes], NOW).unwrap();
    let ids = |found: Vec<RetroGame>| found.iter().map(|g| g.id).collect::<Vec<_>>();
    assert_eq!(
        ids(search(&conn, Some(&[1]), "sonic the hedgehog", 50).unwrap()),
        [1, 2, 3]
    );
    assert_eq!(ids(search(&conn, Some(&[1]), "sonic", 2).unwrap()), [1, 2]);
    assert_eq!(ids(search(&conn, Some(&[7]), "sonic", 50).unwrap()), [4]);
    assert_eq!(search(&conn, None, "sonic", 50).unwrap().len(), 4);
    assert!(search(&conn, Some(&[1]), "zelda", 50).unwrap().is_empty());
    store_list(&conn, 1, &[listed(9, "Replaced", &[])], NOW + 1).unwrap();
    assert_eq!(
        ids(search(&conn, Some(&[1]), "sonic", 50).unwrap()),
        Vec::<u32>::new(),
        "a new list replaces the old"
    );
    assert_eq!(list_fetched_at(&conn, 1).unwrap(), Some(NOW + 1));
}

#[test]
fn a_hash_is_reused_only_for_the_same_file_size_time_and_system() {
    let db = Db::memory().unwrap();
    let conn = db.lock();
    let stamp = FileStamp {
        size: 10,
        modified: 20,
    };
    let ok: HashOutcome = Ok(vec![RomHash {
        console_id: 4,
        md5: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
    }]);
    store_hash(&conn, "c:\\roms\\a.gb", stamp, "gb", &ok, NOW).unwrap();
    assert_eq!(
        cached_hash(&conn, "c:\\roms\\a.gb", stamp, "gb").unwrap(),
        Some(ok)
    );
    assert_eq!(
        cached_hash(
            &conn,
            "c:\\roms\\a.gb",
            FileStamp {
                size: 11,
                modified: 20
            },
            "gb"
        )
        .unwrap(),
        None
    );
    assert_eq!(
        cached_hash(
            &conn,
            "c:\\roms\\a.gb",
            FileStamp {
                size: 10,
                modified: 21
            },
            "gb"
        )
        .unwrap(),
        None
    );
    assert_eq!(
        cached_hash(&conn, "c:\\roms\\a.gb", stamp, "gbc").unwrap(),
        None
    );
    store_hash(
        &conn,
        "c:\\roms\\b.iso",
        stamp,
        "ps2",
        &Err(Unhashable::TooLarge),
        NOW,
    )
    .unwrap();
    assert_eq!(
        cached_hash(&conn, "c:\\roms\\b.iso", stamp, "ps2").unwrap(),
        Some(Err(Unhashable::TooLarge))
    );
    store_hash(
        &conn,
        "c:\\roms\\c.iso",
        stamp,
        "ps2",
        &Err(Unhashable::Cancelled),
        NOW,
    )
    .unwrap();
    assert_eq!(
        cached_hash(&conn, "c:\\roms\\c.iso", stamp, "ps2").unwrap(),
        None,
        "a stop is not a result"
    );
}

#[test]
fn accounts_are_stored_as_short_tags_not_names() {
    let a = account_tag(Provider::RetroAchievements, "Player1");
    assert_eq!(a, account_tag(Provider::RetroAchievements, " player1 "));
    assert_ne!(a, account_tag(Provider::Steam, "Player1"));
    assert_eq!(a.len(), 16);
    assert!(!a.to_ascii_lowercase().contains("player"));
}

#[test]
fn user_choices_go_into_backups_strictly_and_old_backups_still_work() {
    let db = Db::memory().unwrap();
    let conn = db.lock();
    for id in ["a", "b", "c"] {
        conn.execute(
            "INSERT INTO games(id,title,store) VALUES(?,?,'Emulator')",
            [id, id],
        )
        .unwrap();
    }
    set_user_match(&conn, "a", Some(14402)).unwrap();
    set_user_match(&conn, "b", None).unwrap();
    save_auto_match(
        &conn,
        "c",
        &crate::achievements::retro_sync::tests::matched(1),
    )
    .unwrap();
    let exported = export_backup(&conn).unwrap();
    assert_eq!(
        serde_json::to_value(&exported).unwrap(),
        serde_json::json!([{"gameId":"a","status":"matched","retroId":14402},{"gameId":"b","status":"removed"}])
    );
    let parsed = validate_backup(&serde_json::to_value(&exported).unwrap()).unwrap();
    assert_eq!(parsed, exported);
    for bad in [
        serde_json::json!({"gameId":"a"}),
        serde_json::json!([{"gameId":"a","status":"matched"}]),
        serde_json::json!([{"gameId":"a","status":"removed","retroId":1}]),
        serde_json::json!([{"gameId":"a","status":"ambiguous"}]),
        serde_json::json!([{"gameId":"","status":"removed"}]),
        serde_json::json!([{"gameId":"a","status":"removed"},{"gameId":"a","status":"removed"}]),
        serde_json::json!([{"gameId":"a","status":"matched","retroId":0}]),
        serde_json::json!([{"gameId":"a","status":"removed","key":"x"}]),
    ] {
        assert!(validate_backup(&bad).is_err(), "{bad}");
    }
    forget_match(&conn, "a").unwrap();
    forget_match(&conn, "b").unwrap();
    restore_backup(&conn, &parsed, &HashSet::new()).unwrap();
    assert_eq!(
        load_match(&conn, "a").unwrap().unwrap().matched_id(),
        Some(14402)
    );
    assert_eq!(
        load_match(&conn, "b").unwrap().unwrap().status,
        MatchStatus::Removed
    );
    let gone = vec![MatchBackup {
        game_id: "zz".into(),
        status: "removed".into(),
        retro_id: None,
    }];
    restore_backup(&conn, &gone, &HashSet::new()).unwrap();
    assert!(load_match(&conn, "zz").unwrap().is_none());
    let parked: HashSet<String> = ["zz".to_string()].into();
    restore_backup(&conn, &gone, &parked).unwrap();
    assert!(
        load_match(&conn, "zz").unwrap().is_some(),
        "a parked member keeps its choice"
    );
    let old = crate::validation::backup(&serde_json::json!({"games": []})).unwrap();
    assert!(old.retro_matches.is_none());
    let new = crate::validation::backup(
        &serde_json::json!({"games": [], "retroMatches": [{"gameId":"a","status":"removed"}]}),
    )
    .unwrap();
    assert_eq!(new.retro_matches.unwrap().len(), 1);
    assert!(crate::validation::backup(
        &serde_json::json!({"games": [], "retroMatches": [{"gameId":"a","status":"x"}]})
    )
    .is_err());
}

#[test]
fn a_damaged_match_row_reads_as_none() {
    let db = Db::memory().unwrap();
    let conn = db.lock();
    conn.execute(
        "INSERT INTO games(id,title,store) VALUES('a','a','Emulator')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO retro_match(gameId,status,updatedAt) VALUES('a','matched',1)",
        [],
    )
    .unwrap();
    assert!(
        load_match(&conn, "a").unwrap().is_none(),
        "matched without an id"
    );
    conn.execute("UPDATE retro_match SET status='weird'", [])
        .unwrap();
    assert!(load_match(&conn, "a").unwrap().is_none());
    conn.execute(
        "UPDATE retro_match SET status='ambiguous',candidates='not json'",
        [],
    )
    .unwrap();
    assert_eq!(
        load_match(&conn, "a").unwrap().unwrap().candidates,
        Vec::<u32>::new()
    );
}
