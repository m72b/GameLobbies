use super::*;

#[test]
fn stores_and_modes_are_lowercase_ids_and_amazon_is_not_one() {
    for store in AccountStore::ALL {
        assert_eq!(
            serde_json::to_value(store).unwrap(),
            serde_json::Value::String(store.id().into())
        );
        assert_eq!(
            serde_json::from_value::<AccountStore>(store.id().into()).unwrap(),
            store
        );
    }
    for bad in ["amazon", "humble", "Steam", "steam ", "", "origin"] {
        assert!(
            serde_json::from_value::<AccountStore>(bad.into()).is_err(),
            "{bad}"
        );
    }
    assert!(serde_json::from_value::<AccountMode>("account".into()).is_ok());
    assert!(serde_json::from_value::<AccountMode>("skip".into()).is_err());
    let available: Vec<_> = AccountStore::ALL.iter().filter(|s| s.available()).collect();
    assert_eq!(
        available,
        [
            &AccountStore::Steam,
            &AccountStore::Gog,
            &AccountStore::Battlenet,
            &AccountStore::Playstation
        ]
    );
}

#[test]
fn the_retired_humble_account_is_cleaned_up_once() {
    use crate::types::{Game, GameRoute};
    let database = crate::db::Db::memory().unwrap();
    let mut conn = database.lock();
    let humble = |id: &str| {
        crate::importers::single_route_game(
            format!("humble:{id}"),
            id.into(),
            "Humble",
            None,
            GameRoute {
                source_id: "humble-account".into(),
                store: "Humble".into(),
                app_id: Some(id.into()),
                launch_target: format!("owned-only:humble:{id}"),
                owned: Some(true),
                installed: Some(false),
                ..Default::default()
            },
        )
    };
    let games: Vec<Game> = vec![humble("plain"), humble("loved")];
    crate::db::upsert_imported_games(&mut conn, &games).unwrap();
    conn.execute("UPDATE games SET favorite=1 WHERE id='humble:loved'", [])
        .unwrap();
    conn.execute(
        "INSERT INTO library_connections(key,value) VALUES('account:humble','{\"sync\":{\"ids\":[\"plain\",\"loved\"]}}')",
        [],
    )
    .unwrap();
    crate::db::write_secret(&conn, "account-humble-session-dpapi", b"sealed").unwrap();
    assert_eq!(retire_humble(&mut conn).unwrap(), 1);
    assert!(crate::db::get_game(&conn, "humble:plain")
        .unwrap()
        .is_none());
    let kept = crate::db::get_game(&conn, "humble:loved").unwrap().unwrap();
    assert!(kept.favorite);
    assert!(crate::validation::game(&serde_json::to_value(&kept).unwrap()).is_ok());
    assert!(
        crate::db::read_secret(&conn, "account-humble-session-dpapi")
            .unwrap()
            .is_none()
    );
    assert_eq!(retire_humble(&mut conn).unwrap(), 0);
}

#[test]
fn the_steam_pause_is_stored_per_store_and_lifted_by_new_credentials() {
    let database = crate::db::Db::memory().unwrap();
    let conn = database.lock();
    assert!(!steam_import_paused(&conn).unwrap());
    save_mode(&conn, AccountStore::Steam, AccountMode::Installed).unwrap();
    assert!(steam_import_paused(&conn).unwrap());
    assert_eq!(stored_mode(&conn, AccountStore::Gog).unwrap(), None);
    resume_steam_import(&conn).unwrap();
    assert!(!steam_import_paused(&conn).unwrap());
    conn.execute(
        "INSERT INTO library_connections(key,value) VALUES('account:steam','{\"mode\":\"installed\",\"x\":1}')",
        [],
    )
    .unwrap();
    assert!(!steam_import_paused(&conn).unwrap());
    forget_mode(&conn, AccountStore::Steam).unwrap();
    assert_eq!(stored_mode(&conn, AccountStore::Steam).unwrap(), None);
}

#[test]
fn a_paused_import_is_skipped_by_the_steam_owned_fetch() {
    let source = include_str!("../steam_owned.rs");
    let fetch = &source[source.find("async fn fetch_if_due").unwrap()..];
    let fetch = &fetch[..fetch.find("get_steam_owned_credentials").unwrap()];
    assert!(fetch.contains("crate::accounts::steam_import_paused(&conn)?"));
}

#[test]
fn every_account_command_checks_for_the_main_window() {
    for (file, source) in [
        ("mod.rs", include_str!("mod.rs")),
        ("setup.rs", include_str!("setup.rs")),
    ] {
        let source = source.replace("\r\n", "\n");
        let mut rest = source.as_str();
        let mut count = 0;
        while let Some(at) = rest.find("#[tauri::command]\npub async fn") {
            rest = &rest[at + 1..];
            let body_end = rest.find("\n}\n").unwrap();
            assert!(
                rest[..body_end].contains("require_main(&window)?;"),
                "{file}: a command without require_main"
            );
            count += 1;
        }
        assert!(count >= 2, "{file}");
    }
}
