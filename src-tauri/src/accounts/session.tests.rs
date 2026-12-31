use super::*;

const GOG: &[&str] = &["gog.com"];

fn session() -> Session {
    let cookie = StoredCookie::from_webview(
        "gog-al",
        "SECRETVALUE123",
        ".gog.com",
        "/",
        true,
        true,
        None,
        GOG,
    )
    .unwrap();
    Session::cookies(
        &CookieJar::new(GOG, vec![cookie]),
        "Mozilla/5.0 Edg/130",
        Some("gamer".into()),
        5,
    )
}

#[test]
fn sessions_are_sealed_per_store_and_never_shown() {
    let database = db::Db::memory().unwrap();
    let conn = database.lock();
    assert!(!exists(&conn, AccountStore::Gog).unwrap());
    save(&conn, AccountStore::Gog, &session()).unwrap();
    assert!(exists(&conn, AccountStore::Gog).unwrap());
    assert!(!exists(&conn, AccountStore::Battlenet).unwrap());
    let tokens = crate::accounts::gog::Tokens {
        access: "ACCESSVALUE0123456789".into(),
        refresh: "REFRESHVALUE0123456789".into(),
        expires_at: 9,
        user_id: "42".into(),
    };
    let t = Session::tokens(&tokens, Some("gamer".into()), 1);
    save(&conn, AccountStore::Battlenet, &t).unwrap();
    let raw = db::read_secret(&conn, "account-battlenet-session-dpapi")
        .unwrap()
        .unwrap();
    assert!(!String::from_utf8_lossy(&raw).contains("ACCESSVALUE"));
    assert_eq!(load(&conn, AccountStore::Battlenet).unwrap().unwrap(), t);
    assert!(!format!("{t:?}").contains("ACCESSVALUE") && !format!("{t:?}").contains("REFRESH"));
    delete(&conn, AccountStore::Battlenet).unwrap();
    let raw = db::read_secret(&conn, "account-gog-session-dpapi")
        .unwrap()
        .unwrap();
    assert!(!String::from_utf8_lossy(&raw).contains("SECRETVALUE123"));
    let back = load(&conn, AccountStore::Gog).unwrap().unwrap();
    assert_eq!(back, session());
    assert_eq!(back.account(), Some("gamer"));
    let (jar, ua) = back.jar(GOG);
    assert_eq!(jar.cookies().len(), 1);
    assert_eq!(ua, "Mozilla/5.0 Edg/130");
    let shown = format!("{back:?}");
    assert!(!shown.contains("SECRETVALUE123") && shown.contains("values hidden"));
    assert!(!crate::redact::redact(&shown).contains("SECRETVALUE123"));
    delete(&conn, AccountStore::Gog).unwrap();
    assert!(load(&conn, AccountStore::Gog).unwrap().is_none());
    assert_eq!(
        secret_name(AccountStore::Battlenet),
        "account-battlenet-session-dpapi"
    );
    assert!(!crate::secrets::RETIRED_SECRETS.contains(&"account-gog-session-dpapi"));
}

#[test]
fn odd_user_agents_are_replaced() {
    assert_eq!(
        clean_user_agent("Mozilla/5.0 (Windows NT 10.0)"),
        "Mozilla/5.0 (Windows NT 10.0)"
    );
    for bad in ["", "x\ny", &"a".repeat(600), "naïve"] {
        assert!(clean_user_agent(bad).starts_with("GameLobbies/"), "{bad:?}");
    }
}
