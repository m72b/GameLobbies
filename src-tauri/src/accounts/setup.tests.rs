use super::*;

fn patch(json: &str) -> Result<SetupPatch, serde_json::Error> {
    serde_json::from_str(json)
}

#[test]
fn patches_accept_only_known_fields_and_values() {
    assert!(patch(r#"{"choices":{"steam":"signin","gog":"installed","ea":"skip"}}"#).is_ok());
    assert!(patch(r#"{"completed":true}"#).is_ok());
    assert!(patch("{}").is_ok());
    for bad in [
        r#"{"choices":{"amazon":"installed"}}"#,
        r#"{"choices":{"steam":"maybe"}}"#,
        r#"{"choices":{"Steam":"signin"}}"#,
        r#"{"choices":["steam"]}"#,
        r#"{"completedAt":1}"#,
        r#"{"version":2}"#,
        r#"{"completed":"yes"}"#,
        r#"{"choices":{"steam":"signin"},"extra":1}"#,
    ] {
        assert!(patch(bad).is_err(), "{bad}");
    }
}

#[test]
fn sign_in_is_only_accepted_where_this_version_can_sign_in() {
    let p = patch(r#"{"choices":{"steam":"signin","gog":"installed"}}"#).unwrap();
    let state = apply_patch(None, p, 5).unwrap();
    assert_eq!(state.version, VERSION);
    assert_eq!(state.choices[&SetupStore::Steam], SetupChoice::Signin);
    assert_eq!(state.completed_at, None);
    for store in ["epic", "xbox", "ea", "ubisoft", "itch"] {
        let p = patch(&format!(r#"{{"choices":{{"{store}":"signin"}}}}"#)).unwrap();
        assert!(apply_patch(Some(state.clone()), p, 6).is_err(), "{store}");
    }
    let p = patch(r#"{"choices":{"ea":"skip"},"completed":true}"#).unwrap();
    let done = apply_patch(Some(state), p, 9).unwrap();
    assert_eq!(done.completed_at, Some(9));
    assert_eq!(done.choices.len(), 3);
    assert!(apply_patch(None, patch(r#"{"completed":false}"#).unwrap(), 1).is_err());
    let both = patch(r#"{"completed":true,"skipped":true}"#).unwrap();
    assert!(apply_patch(None, both, 1).is_err());
}

#[test]
fn stored_setup_is_read_strictly() {
    let database = crate::db::Db::memory().unwrap();
    let conn = database.lock();
    assert_eq!(load(&conn).unwrap(), None);
    let state = apply_patch(None, patch(r#"{"skipped":true}"#).unwrap(), 3).unwrap();
    save(&conn, &state).unwrap();
    assert_eq!(load(&conn).unwrap(), Some(state));
    conn.execute(
        "UPDATE settings SET value=? WHERE key='setup'",
        [r#"{"version":1,"skippedAt":3,"choices":{"humble":"signin","steam":"installed"}}"#],
    )
    .unwrap();
    let kept = load(&conn).unwrap().unwrap();
    assert_eq!(kept.skipped_at, Some(3));
    assert_eq!(kept.choices.len(), 1);
    assert!(patch(r#"{"choices":{"humble":"skip"}}"#).is_err());
    for bad in [
        r#"{"version":2,"choices":{}}"#,
        r#"{"version":1,"choices":{"amazon":"skip"}}"#,
        r#"{"version":1,"choices":{},"token":"x"}"#,
        "not json",
    ] {
        conn.execute("UPDATE settings SET value=? WHERE key='setup'", [bad])
            .unwrap();
        assert_eq!(load(&conn).unwrap(), None, "{bad}");
    }
}

#[test]
fn the_setup_shows_on_a_fresh_install_and_the_banner_otherwise() {
    let database = crate::db::Db::memory().unwrap();
    let conn = database.lock();
    assert!(is_fresh(&conn).unwrap());
    let fresh = info(None, true);
    assert!(fresh.show && !fresh.banner);
    let existing = info(None, false);
    assert!(!existing.show && existing.banner);
    let p = patch(r#"{"choices":{"steam":"installed"}}"#).unwrap();
    let partial = apply_patch(None, p, 1).unwrap();
    assert!(info(Some(partial.clone()), true).show);
    let done = apply_patch(Some(partial), patch(r#"{"completed":true}"#).unwrap(), 2).unwrap();
    assert!(!info(Some(done.clone()), true).show);
    assert!(!info(Some(done), false).banner);
    let empty = SetupState {
        version: 1,
        ..Default::default()
    };
    save(&conn, &empty).unwrap();
    assert!(!is_fresh(&conn).unwrap());
    conn.execute("DELETE FROM settings WHERE key='setup'", [])
        .unwrap();
    conn.execute(
        "INSERT INTO library_roots(id,kind,path,enabled,addedAt) VALUES('r','pc','D:/Games',1,0)",
        [],
    )
    .unwrap();
    assert!(!is_fresh(&conn).unwrap());
    let stores = info(None, true).stores;
    assert_eq!(stores.len(), SetupStore::ALL.len());
    let signs_in = [
        SetupStore::Steam,
        SetupStore::Gog,
        SetupStore::Battlenet,
        SetupStore::Playstation,
    ];
    assert!(stores
        .iter()
        .all(|s| s.sign_in == signs_in.contains(&s.id) && !s.note.is_empty()));
}
