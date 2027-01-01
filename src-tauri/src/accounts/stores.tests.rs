use super::*;

#[test]
fn cookies_are_read_for_the_roots_and_the_request_urls_of_listed_hosts_only() {
    let urls = cookie_urls(AccountStore::Battlenet);
    assert!(urls.len() > api_hosts(AccountStore::Battlenet).len());
    for url in urls {
        let url = Url::parse(&url).unwrap();
        assert_eq!(url.scheme(), "https");
        assert!(api_hosts(AccountStore::Battlenet).contains(&url.host_str().unwrap()));
    }
    assert!(cookie_urls(AccountStore::Gog).is_empty());
    assert!(cookie_domains(AccountStore::Gog).is_empty());
    assert!(cookie_urls(AccountStore::Steam).is_empty());
}

#[test]
fn a_sync_is_bounded_in_time_and_renews_tokens_first() {
    let source = include_str!("stores.rs");
    let sync = &source[source.find("pub async fn sync_store").unwrap()..];
    let renew = sync
        .find("tokio::time::timeout(REFRESH_TIMEOUT, client_for(store, &saved))")
        .unwrap();
    let seal = sync.find("session::save(&conn, store, &renewed)?").unwrap();
    let fetch = sync
        .find("tokio::time::timeout(SYNC_TIMEOUT, fetch(store, &client, &saved, &ages))")
        .unwrap();
    assert!(renew < seal && seal < fetch);
    assert!(FETCH_MARGIN < SYNC_TIMEOUT);
    assert!(SYNC_TIMEOUT <= std::time::Duration::from_secs(300));
    let client = &source[source.find("async fn client_for").unwrap()..];
    let client = &client[..client.find("\nasync fn fetch").unwrap()];
    assert!(client.contains("StoreHttp::new(gog::TOKEN_HOSTS, Default::default(), \"\")?"));
    assert_eq!(client.matches(".with_bearer(").count(), 2);
    assert!(client.matches("StoreHttp::new(api_hosts(store)").count() >= 2);
}

#[test]
fn gog_is_only_asked_while_its_account_is_in_use() {
    let db = crate::db::Db::memory().unwrap();
    let conn = db.lock();
    assert!(!gog_ready(&conn).unwrap());
    let tokens = gog::Tokens {
        access: "ACCESSaccess0123456789".into(),
        refresh: "REFRESHrefresh0123456789".into(),
        expires_at: 9,
        user_id: "42".into(),
    };
    session::save(&conn, AccountStore::Gog, &Session::tokens(&tokens, None, 1)).unwrap();
    assert!(gog_ready(&conn).unwrap());
    super::super::save_mode(&conn, AccountStore::Gog, AccountMode::Installed).unwrap();
    assert!(!gog_ready(&conn).unwrap());
    super::super::clear_mode(&conn, AccountStore::Gog).unwrap();
    let mut patch = serde_json::Map::new();
    patch.insert("disabledStores".into(), serde_json::json!(["gog"]));
    crate::db::put_settings(&conn, patch).unwrap();
    assert!(!gog_ready(&conn).unwrap());
}

#[test]
fn both_users_of_the_gog_tokens_renew_them_in_turn() {
    let source = include_str!("stores.rs");
    for name in ["pub async fn sync_store", "pub async fn gog_client"] {
        let body = &source[source.find(name).unwrap()..];
        let lock = body.find("gog_renewal.lock().await").unwrap();
        let load = body.find("session::load(&conn, store)").unwrap();
        let renew = body.find("client_for(store, &saved)").unwrap();
        let save = body.find("session::save(&conn, store, &renewed)").unwrap();
        assert!(lock < load && load < renew && renew < save, "{name}");
    }
}

#[test]
fn the_battlenet_window_starts_on_an_allowed_page() {
    let store = AccountStore::Battlenet;
    let start = start_url(store).unwrap();
    assert!(super::super::signin::navigation_allowed(
        &start,
        super::super::signin::login_hosts(store)
    ));
    for host in api_hosts(store) {
        assert!(crate::accounts::cookies::domain_allowed(
            host,
            cookie_domains(store)
        ));
    }
    assert!(signed_in_page(store, &start));
    assert!(start_url(AccountStore::Gog).is_none());
    assert!(start_url(AccountStore::Epic).is_none());
    assert!(is_synced_store(AccountStore::Gog) && !is_synced_store(AccountStore::Steam));
}

#[test]
fn a_library_scan_never_syncs_playstation() {
    assert!(!syncs_in_scan(AccountStore::Playstation));
    assert!(syncs_in_scan(AccountStore::Gog) && syncs_in_scan(AccountStore::Battlenet));
    let source = include_str!("stores.rs");
    let scan = &source[source.find("pub async fn run_for_scan").unwrap()..];
    let scan = &scan[..scan.find("\n}").unwrap()];
    let filter = scan.find(".filter(|s| syncs_in_scan(*s))").unwrap();
    assert!(filter < scan.find("store_disabled(app, store)").unwrap());
    assert!(filter < scan.find("sync_store(app, store, false)").unwrap());
    for by_hand in ["pub async fn set_account", "pub async fn sync_now"] {
        let body = &source[source.find(by_hand).unwrap()..];
        let body = &body[..body.find("\n}").unwrap()];
        assert!(body.contains("sync_store(app, store, true)"), "{by_hand}");
        assert!(!body.contains("syncs_in_scan"), "{by_hand}");
    }
}

#[test]
fn the_playstation_window_starts_on_sony_and_reads_only_web_np_cookies() {
    let store = AccountStore::Playstation;
    let start = start_url(store).unwrap();
    assert!(super::super::signin::page_allowed(&start, store));
    assert!(!signed_in_page(store, &start));
    assert!(is_synced_store(store));
    assert!(super::super::signin::idp_hosts(store).is_empty());
    for url in cookie_urls(store) {
        let url = Url::parse(&url).unwrap();
        assert_eq!(url.host_str(), Some("web.np.playstation.com"));
    }
    for host in api_hosts(store) {
        assert!(crate::accounts::cookies::domain_allowed(
            host,
            cookie_domains(store)
        ));
    }
}
