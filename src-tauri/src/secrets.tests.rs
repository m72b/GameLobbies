use super::*;

#[test]
fn the_owned_games_secrets_are_not_retired_names() {
    for name in [STEAM_OWNED_API_KEY, STEAM_OWNED_STEAM_ID] {
        assert!(!RETIRED_SECRETS.contains(&name), "{name} would be deleted");
    }
}

#[test]
fn steam_keys_must_be_32_hex_characters() {
    let key = "0123456789abcdef0123456789ABCDEF";
    assert_eq!(
        validate_steam_api_key(&format!("  {key}\n")).unwrap(),
        Some(key.into())
    );
    assert_eq!(validate_steam_api_key("  ").unwrap(), None);
    for bad in [
        "0123456789abcdef0123456789abcde",
        "0123456789abcdef0123456789abcdef0",
        "0123456789abcdef0123456789abcdeg",
        "0123456789abcdef 123456789abcdef",
        "0123456789abcdef0123456789abcd&x",
    ] {
        let e = validate_steam_api_key(bad).unwrap_err().to_string();
        assert!(!e.contains(bad), "error must not echo the key");
    }
    assert!(validate_steam_api_key(&" ".repeat(2000)).is_err());
}

#[test]
fn steam_ids_are_17_digit_individual_accounts() {
    assert_eq!(
        validate_steam_id(" 76561197960287930 ").unwrap(),
        Some("76561197960287930".into())
    );
    assert_eq!(validate_steam_id("").unwrap(), None);
    for bad in [
        "7656119796028793",
        "765611979602879300",
        "12345678901234567",
        "7656119796028793x",
        "76561197960287930&key=1",
        "STEAM_0:0:11101",
    ] {
        let e = validate_steam_id(bad).unwrap_err().to_string();
        assert!(!e.contains(bad), "error must not echo the id");
    }
}

#[test]
fn steamgriddb_keys_are_trimmed_and_checked() {
    assert_eq!(
        validate_steamgriddb_key("  0123456789abcdef0123456789ABCDEF \n").unwrap(),
        Some("0123456789abcdef0123456789ABCDEF".into())
    );
    assert_eq!(validate_steamgriddb_key("").unwrap(), None);
    assert_eq!(validate_steamgriddb_key("   ").unwrap(), None);
    for bad in [
        "abc def",
        "abc-def",
        "key\"; drop",
        "ключ",
        &"a".repeat(129),
    ] {
        let e = validate_steamgriddb_key(bad).unwrap_err().to_string();
        assert!(!e.contains(bad), "error must not echo the key");
    }
    assert!(validate_steamgriddb_key(&"a".repeat(128)).is_ok());
    assert!(validate_steamgriddb_key(&" ".repeat(2000)).is_err());
}

#[test]
fn igdb_credentials_are_trimmed_and_checked_without_echoing() {
    assert_eq!(
        validate_igdb_credential(
            " abcdefghij0123456789abcdefghij
",
            "Client ID"
        )
        .unwrap(),
        Some("abcdefghij0123456789abcdefghij".into())
    );
    assert_eq!(
        validate_igdb_credential("  ", "Client Secret").unwrap(),
        None
    );
    for bad in [
        "sec ret",
        "secret&grant_type=x",
        "s\"x",
        "сек",
        &"a".repeat(129),
    ] {
        let e = validate_igdb_credential(bad, "Client Secret")
            .unwrap_err()
            .to_string();
        assert!(!e.contains(bad), "error must not echo the secret");
        assert!(e.contains("Client Secret"));
    }
}

#[test]
fn retroachievements_names_and_keys_are_checked_without_echoing_them() {
    assert_eq!(
        validate_retro_username(" Player_1-x ").unwrap(),
        Some("Player_1-x".into())
    );
    assert_eq!(
        validate_retro_username("00003EMFWR7XB8SDPEHB3K56ZQ").unwrap(),
        Some("00003EMFWR7XB8SDPEHB3K56ZQ".into())
    );
    assert_eq!(validate_retro_username("").unwrap(), None);
    let long_name = "n".repeat(65);
    for bad in ["a b", "name@x", long_name.as_str(), "na\u{e9}me", "x/y"] {
        let e = validate_retro_username(bad).unwrap_err().to_string();
        assert!(!e.contains(bad), "{e}");
    }
    assert_eq!(
        validate_retro_key(" k3y!#$%&'()*+,-./ ").unwrap(),
        Some("k3y!#$%&'()*+,-./".into())
    );
    assert_eq!(validate_retro_key("  ").unwrap(), None);
    let long_key = "k".repeat(129);
    for bad in ["has space", long_key.as_str(), "tab\tkey", "\u{e9}t\u{e9}"] {
        let e = validate_retro_key(bad).unwrap_err().to_string();
        assert!(!e.contains(bad), "{e}");
    }
    assert!(validate_retro_key(&"x".repeat(2000)).is_err());
    for name in [RETRO_USERNAME, RETRO_API_KEY] {
        assert!(!RETIRED_SECRETS.contains(&name));
    }
}

#[cfg(windows)]
#[test]
fn retroachievements_credentials_are_sealed_and_a_new_name_is_a_new_account() {
    use crate::achievements::retro_db;
    let db = crate::db::Db::memory().unwrap();
    let state = crate::achievements::retro_sync::RetroState::default();
    let conn = db.lock();
    let key = "S3cretKeyValue0123456789";
    assert!(save_retro_credentials(&conn, &state, "Player1", "").is_err());
    assert!(save_retro_credentials(&conn, &state, "", key).is_err());
    assert!(save_retro_credentials(&conn, &state, "Player1", key).unwrap());
    let sealed = db::read_secret(&conn, RETRO_API_KEY).unwrap().unwrap();
    assert!(
        !String::from_utf8_lossy(&sealed).contains(key),
        "sealed with DPAPI"
    );
    let creds = retro_credentials(&conn).unwrap();
    assert_eq!(
        (creds.username.as_deref(), creds.key.as_deref()),
        (Some("Player1"), Some(key))
    );
    assert!(!format!("{creds:?}").contains(key));
    let tag = retro_db::account(&conn).unwrap().unwrap();
    conn.execute(
        "INSERT INTO achievement_cache(provider,externalId,progress,progressAt,progressAccount) VALUES('retroachievements','1','[]',5,?1)",
        [&tag],
    )
    .unwrap();
    let generation = state.generation();
    assert!(!save_retro_credentials(&conn, &state, "player1", "").unwrap());
    assert_eq!(retro_credentials(&conn).unwrap().key.as_deref(), Some(key));
    assert_eq!(state.generation(), generation, "same account, key kept");
    assert!(retro_db::load_cache(&conn, 1).unwrap().progress.is_some());
    assert!(save_retro_credentials(&conn, &state, "Someone2", "").unwrap());
    assert_ne!(state.generation(), generation);
    assert!(retro_db::load_cache(&conn, 1).unwrap().progress.is_none());
    assert_ne!(retro_db::account(&conn).unwrap().unwrap(), tag);
    let flags = stored_flags(&conn).unwrap();
    assert!(flags.retro_key && flags.retro_username);
    clear_retro_credentials(&conn, &state).unwrap();
    let flags = stored_flags(&conn).unwrap();
    assert!(!flags.retro_key && !flags.retro_username);
    assert!(retro_db::account(&conn).unwrap().is_none());
    assert!(!has_retro_key(&conn).unwrap());
}
