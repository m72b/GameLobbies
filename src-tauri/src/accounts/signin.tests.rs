use super::*;

fn ok(url: &str, store: AccountStore) -> bool {
    navigation_allowed(&Url::parse(url).unwrap(), login_hosts(store))
}

#[test]
fn the_steam_window_stays_on_steamcommunity_over_https() {
    let steam = AccountStore::Steam;
    assert!(ok(
        "https://steamcommunity.com/openid/login?openid.mode=checkid_setup",
        steam
    ));
    assert!(ok("https://steamcommunity.com:443/login/home/", steam));
    assert!(ok("https://www.steamcommunity.com/", steam));
    for bad in [
        "http://steamcommunity.com/openid/login",
        "https://steamcommunity.com:8443/",
        "https://user@steamcommunity.com/",
        "https://user:pw@steamcommunity.com/",
        "https://steamcommunity.com.evil.example/",
        "https://evilsteamcommunity.com/",
        "https://steamcommunity.co/",
        "https://store.steampowered.com/login/",
        "https://accounts.google.com/",
        "https://xn--80ak6aa92e.com/",
        "https://xn--80ak6aa92e.steamcommunity.com/",
        "https://stеamcommunity.com/",
        "https://203.0.113.5/",
        "https://[::1]/",
        "data:text/html,<script>alert(1)</script>",
        "javascript:alert(1)",
        "file:///C:/Windows/win.ini",
        "steam://run/570",
        "ms-settings:privacy",
        "about:srcdoc",
    ] {
        assert!(!ok(bad, steam), "{bad}");
    }
}

#[test]
fn host_matching_is_exact_or_a_real_subdomain() {
    let gog = AccountStore::Gog;
    assert!(ok("https://gog.com/", gog));
    assert!(ok("https://login.gog.com/auth", gog));
    assert!(ok("https://www.gog.com/account", gog));
    for bad in [
        "https://gog.com.evil.com/",
        "https://evilgog.com/",
        "https://gog.co/",
        "https://login.gog.com.evil.com/",
        "https://gоg.com/",
        "https://xn--80ak6aa92e.gog.com/",
    ] {
        assert!(!ok(bad, gog), "{bad}");
    }
    assert!(!host_allowed("gog.com.", &["gog.com"]));
    assert!(!host_allowed("a..gog.com", &["gog.com"]));
    assert!(!host_allowed("", &["gog.com"]));
    assert!(!host_allowed("gög.com", &["gög.com"]));
    for store in AccountStore::ALL {
        for host in login_hosts(store) {
            assert!(host_allowed(host, login_hosts(store)), "{host}");
            assert_eq!(host.to_ascii_lowercase(), *host);
            assert!(!host.contains('*') && !host.starts_with('.'));
        }
    }
}

#[test]
fn the_steam_return_address_is_never_a_page_the_window_shows() {
    let e = Expected::new("http://localhost", "f".repeat(64));
    let back = Url::parse(&format!("{}&openid.mode=id_res", e.return_to)).unwrap();
    assert!(e.is_return(&back));
    assert!(!navigation_allowed(&back, login_hosts(AccountStore::Steam)));
    assert!(!e.is_return(&Url::parse("http://localhost:8080/gamelobby/steam-return?n=1").unwrap()));
    assert!(!e.is_return(&Url::parse("https://localhost/gamelobby/steam-return?n=1").unwrap()));
    assert!(!e.is_return(&Url::parse("http://user@localhost/gamelobby/steam-return?n=1").unwrap()));
}

#[test]
fn labels_titles_and_logs_show_no_secrets() {
    assert_eq!(label(AccountStore::Steam), "signin-steam");
    assert!(!crate::windows::is_main_label(&label(AccountStore::Steam)));
    assert_eq!(
        title(AccountStore::Steam, "steamcommunity.com"),
        "Sign in to Steam – steamcommunity.com"
    );
    let url = Url::parse("https://evil.example/path?openid.sig=abc&code=x").unwrap();
    assert_eq!(describe(&url), "https://evil.example");
}

#[test]
fn the_window_is_built_locked_down() {
    let source = include_str!("signin.rs");
    let build = &source[source
        .find("WebviewWindowBuilder::new(app, label(store)")
        .unwrap()..];
    let build = &build[..build.find(".build()").unwrap()];
    for needed in [
        "WebviewUrl::External(blank)",
        ".parent(&main)",
        ".incognito(true)",
        ".devtools(false)",
        ".disable_drag_drop_handler()",
        ".on_new_window(|_, _| NewWindowResponse::Deny)",
        ".on_download(|_, _| false)",
        ".on_navigation(",
    ] {
        assert!(build.contains(needed), "{needed}");
    }
    assert!(!build.contains("initialization_script"));
    assert!(!build.contains("data_directory"));
    let start = &source[source.find("async fn start_window").unwrap()..];
    assert!(
        start.find("open_window(app, store, id)").unwrap()
            < start.find("window.navigate(start)").unwrap()
    );
    let open = &source[source.find("async fn open_window").unwrap()..];
    assert!(
        open.find("harden(&window, app, id, store)").unwrap() < open.find("Ok(window)").unwrap()
    );
    assert!(
        start.find("flight.loaded = true").unwrap() < start.find("window.navigate(start)").unwrap()
    );
    let harden = &source[source.find("fn harden_webview2").unwrap()..];
    let harden = &harden[..harden.find("#[cfg(not(windows))]").unwrap()];
    for needed in [
        "GetDevToolsProtocolEventReceiver(",
        "super::devtools::DOMAINS",
        "core.add_NavigationStarting(",
        "native_nav_ok(&uri, store, blank_ok(&app, id))",
        "core.add_PermissionRequested(",
        "COREWEBVIEW2_PERMISSION_STATE_DENY",
        "SetAreDefaultContextMenusEnabled(false)",
        "SetAreBrowserAcceleratorKeysEnabled(false)",
        "add_LaunchingExternalUriScheme(",
        "IsInPrivateModeEnabled(",
    ] {
        assert!(harden.contains(needed), "{needed}");
    }
    assert!(!harden.contains("SetCancel(false)"));
    let save = &source[source.find("async fn save_sign_in").unwrap()..];
    assert!(
        save.find("state.scan_lock.lock().await").unwrap() < save.find("signed_in(&state").unwrap()
    );
    let owned = include_str!("../steam_owned.rs");
    let remove = &owned[owned.find("pub async fn remove_all").unwrap()..];
    assert!(
        remove.find("scan_lock.lock().await").unwrap() < remove.find("steam_generation").unwrap()
    );
    assert!(
        remove.find("steam_generation").unwrap()
            < remove.find("clear_steam_owned_credentials").unwrap()
    );
}

#[test]
fn steam_signs_in_in_the_browser_with_a_rust_built_url() {
    assert_eq!(method(AccountStore::Steam), Method::Browser);
    assert_eq!(method(AccountStore::Gog), Method::Paste);
    for store in AccountStore::ALL
        .iter()
        .filter(|s| !matches!(**s, AccountStore::Steam | AccountStore::Gog))
    {
        assert_eq!(method(*store), Method::Window);
        assert_eq!(
            window_start_url(*store).is_some(),
            matches!(*store, AccountStore::Battlenet | AccountStore::Playstation)
        );
    }
    assert!(window_start_url(AccountStore::Gog).is_none());
    assert!(browser_url_ok(&super::super::gog::auth_url()));
    assert!(!browser_url_ok(
        &Url::parse("https://auth.gog.com/auth?client_id=1").unwrap()
    ));
    let e = Expected::new("http://127.0.0.1:50123", "a".repeat(64));
    let url = e.start_url();
    assert!(browser_url_ok(&url));
    let q: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
    assert_eq!(q["openid.realm"], "http://127.0.0.1:50123/");
    assert_eq!(
        q["openid.return_to"],
        format!(
            "http://127.0.0.1:50123/gamelobby/steam-return?n={}",
            "a".repeat(64)
        )
    );
    for bad in [
        "http://steamcommunity.com/openid/login",
        "https://steamcommunity.com.evil.example/openid/login",
        "https://steamcommunity.com:444/openid/login",
        "https://steamcommunity.com/login/home",
        "file:///C:/Windows/notepad.exe",
    ] {
        assert!(!browser_url_ok(&Url::parse(bad).unwrap()), "{bad}");
    }
    let source = include_str!("signin.rs").replace("\r\n", "\n");
    let browser = &source[source.find("async fn start_browser").unwrap()..];
    let browser = &browser[..browser.find("\n}\n").unwrap_or(browser.len())];
    let at = |needle: &str| browser.find(needle).unwrap_or_else(|| panic!("{needle}"));
    assert!(at("TcpListener::bind(\"127.0.0.1:0\")") < at("Expected::new("));
    assert!(at("let start = expected.start_url();") < at("open_in_browser(&start)"));
    assert!(at("flight.browser_url = Some(start.clone())") < at("open_in_browser(&start)"));
    let code = &source[..source.find("#[cfg(test)]").unwrap()];
    assert_eq!(code.matches("platform::shell_open(").count(), 1);
    assert!(code.contains(
        "browser_url_ok(url) && crate::platform::shell_open(url.to_string()).await.is_ok()"
    ));
    assert!(!browser.contains("{start}"));
    let again = &source[source.find("pub async fn start(").unwrap()..];
    let again = &again[..again.find("match method(store)").unwrap()];
    assert!(again.contains("f.browser_url.clone()"));
    assert!(again.contains("open_in_browser(&url)"));
    let end = &source[source.find("fn end_flight(").unwrap()..];
    assert!(end.find("listener.abort()").is_some());
    let finish = &source[source.find("fn finish(").unwrap()..];
    assert!(finish.find("end_flight(app, id)").is_some());
    let timeout = &source[source.find("fn spawn_timeout").unwrap()..];
    assert!(timeout
        .find("finish(&handle, id, Err(SignInError::TimedOut))")
        .is_some());
}

#[test]
fn a_pasted_gog_sign_in_needs_a_running_gog_sign_in_and_is_checked_before_use() {
    let source = include_str!("signin.rs").replace("\r\n", "\n");
    let submit = &source[source.find("pub async fn submit_code").unwrap()..];
    let submit = &submit[..submit.find("\n}\n").unwrap()];
    let at = |needle: &str| submit.find(needle).unwrap_or_else(|| panic!("{needle}"));
    assert!(at("parse_pasted(input)") < at("f.verifying = true"));
    assert!(at("f.verifying = true") < at("gog::exchange("));
    assert!(at("gog::exchange(") < at("gog::probe(&http"));
    assert!(at("gog::probe(&http") < at("save_store_sign_in("));
    assert!(at("f.verifying = false") < at("return Err(code_error(&e))"));
    assert!(!submit.contains("{code}") && !submit.contains("{input}"));
    assert!(submit.contains("StoreHttp::new(super::gog::TOKEN_HOSTS, Default::default(), \"\")?;"));
    assert_eq!(method(AccountStore::Gog), Method::Paste);
}

#[test]
fn only_this_sign_ins_answer_is_taken_and_only_once() {
    assert_eq!(page_for(Saved::Yes), ReturnReply::SignedIn);
    assert_eq!(page_for(Saved::SignedOut), ReturnReply::Unsaved);
    assert_eq!(page_for(Saved::Failed), ReturnReply::Failed);
    let source = include_str!("signin.rs");
    let back = &source[source.find("async fn browser_return").unwrap()..];
    let back = &back[..back.find("fn page_for").unwrap()];
    assert!(back.contains("None => ReturnReply::Unsaved"));
    assert!(back.contains("page_for(save_sign_in("));
    let id = 5;
    let url = |n: &str| {
        Url::parse(&format!(
            "http://127.0.0.1:50000/gamelobby/steam-return?n={n}&openid.mode=id_res"
        ))
        .unwrap()
    };
    let nonce = "a".repeat(64);
    let mut slot = Some(flight(id, false));
    for bad in [
        url(&"b".repeat(64)),
        Url::parse("http://127.0.0.1:50000/gamelobby/steam-return?openid.mode=id_res").unwrap(),
        Url::parse(&format!(
            "http://127.0.0.1:50000/gamelobby/steam-return?n={nonce}&n={nonce}"
        ))
        .unwrap(),
    ] {
        assert!(take_return(&mut slot, id, &bad).is_none());
        assert!(!slot.as_ref().unwrap().verifying);
    }
    assert!(take_return(&mut slot, id + 1, &url(&nonce)).is_none());
    assert!(take_return(&mut slot, id, &url(&nonce)).is_some());
    assert!(slot.as_ref().unwrap().verifying);
    assert!(take_return(&mut slot, id, &url(&nonce)).is_none());
    assert!(take_return(&mut None, id, &url(&nonce)).is_none());
    let mut window = Some(Flight {
        expected: None,
        ..flight(id, false)
    });
    assert!(take_return(&mut window, id, &url(&nonce)).is_none());
}

#[test]
fn a_failed_check_is_retried_soon_and_a_refusal_waits_for_new_cookies() {
    let t0 = std::time::Instant::now();
    let mut gate = ProbeGate::default();
    assert!(gate.may_probe(1, t0));
    gate.record(1, false, t0);
    assert!(!gate.may_probe(1, t0 + Duration::from_secs(1)));
    assert!(gate.may_probe(1, t0 + RETRY_PROBE));
    gate.record(1, true, t0 + RETRY_PROBE);
    assert!(!gate.may_probe(1, t0 + RETRY_PROBE * 10));
    assert!(gate.may_probe(2, t0 + RETRY_PROBE));
    let source = include_str!("signin.rs");
    let watch = &source[source.find("async fn watch_window").unwrap()..];
    let watch = &watch[..watch.find("fn jar_fingerprint").unwrap()];
    assert!(watch.contains("gate.record(fingerprint, true, std::time::Instant::now())"));
    assert!(watch.contains("gate.record(fingerprint, false, std::time::Instant::now())"));
    assert!(watch.contains("gate.may_probe(fingerprint, std::time::Instant::now())"));
}

#[test]
fn the_native_navigation_check_refuses_what_url_cannot_parse() {
    let store = AccountStore::Steam;
    for bad in [
        "https://exa mple.com",
        "https://a|b.com/",
        "https://xn--a.steamcommunity.com/",
        "http://localhost/gamelobby/steam-return?n=1",
        "steam://run/570",
        "",
        "about:blank#x",
    ] {
        assert!(!native_nav_ok(bad, store, true), "{bad}");
    }
    assert!(native_nav_ok(
        "https://steamcommunity.com/openid/login?x=1",
        store,
        false
    ));
    assert!(native_nav_ok("about:blank", store, true));
    assert!(!native_nav_ok("about:blank", store, false));
}

#[test]
fn battlenet_may_show_its_identity_providers_and_nobody_else_may() {
    let bnet = AccountStore::Battlenet;
    let from_log = [
        "https://accounts.google.com/o/oauth2/auth?client_id=x&redirect_uri=y",
        "https://www.facebook.com/v17.0/dialog/oauth?client_id=x",
        "https://discord.com/oauth2/authorize?client_id=x",
        "https://steamcommunity.com/openid/login?openid.mode=checkid_setup",
        "https://accounts.nintendo.com/connect/1.0.0/authorize?client_id=x",
        "https://auth.api.sonyentertainmentnetwork.com/2.0/oauth/authorize?client_id=x",
    ];
    let others = [
        "https://m.facebook.com/dialog/oauth",
        "https://my.account.sony.com/central/signin/",
        "https://ca.account.sony.com/api/v1/oauth/authorize",
        "https://appleid.apple.com/auth/authorize",
        "https://login.live.com/oauth20_authorize.srf",
        "https://login.microsoftonline.com/consumers/oauth2/v2.0/authorize",
        "https://account.live.com/proofs/Verify",
    ];
    for url in from_log.iter().chain(others.iter()) {
        let parsed = Url::parse(url).unwrap();
        assert!(page_allowed(&parsed, bnet), "{url}");
        assert!(native_nav_ok(url, bnet, false), "{url}");
        for store in AccountStore::ALL.iter().filter(|s| **s != bnet) {
            assert!(!idp_page(&parsed, *store), "{url} for {store:?}");
            if navigation_allowed(&parsed, login_hosts(*store)) {
                continue;
            }
            assert!(!native_nav_ok(url, *store, false), "{url} for {store:?}");
        }
    }
    for bad in [
        "https://accounts.google.com.evil.com/o/oauth2/auth",
        "https://evil.accounts.google.com/",
        "https://google.com/",
        "https://mail.google.com/",
        "https://discord.com.evil/oauth2/authorize",
        "https://www.discord.com/",
        "https://facebook.com/",
        "https://xn--80ak6aa92e.google.com/",
        "https://xn--80ak6aa92e.com/",
        "http://accounts.google.com/o/oauth2/auth",
        "https://accounts.google.com:8443/",
        "https://user@accounts.google.com/",
        "https://evil.my.account.sony.com/",
        "https://apple.com/",
    ] {
        let parsed = Url::parse(bad).unwrap();
        assert!(!page_allowed(&parsed, bnet), "{bad}");
        assert!(!native_nav_ok(bad, bnet, false), "{bad}");
    }
    assert!(native_nav_ok(
        "https://eu.account.battle.net/login/en/",
        bnet,
        false
    ));
    let source = include_str!("signin.rs");
    let guard = &source[source.find("fn guard(").unwrap()..];
    let guard = &guard[..guard.find("\n}").unwrap()];
    assert!(guard.contains("page_allowed(url, store)"));
    for url in from_log.iter().chain(others.iter()) {
        assert!(!super::super::stores::signed_in_page(
            bnet,
            &Url::parse(url).unwrap()
        ));
    }
    for host in idp_hosts(bnet) {
        assert_eq!(host.to_ascii_lowercase(), *host);
        assert!(!host.contains('*') && !host.starts_with('.') && host.contains('.'));
    }
}

fn flight(id: u64, verifying: bool) -> Flight {
    Flight {
        id,
        store: AccountStore::Steam,
        expected: Some(Expected::new("http://127.0.0.1:50000", "a".repeat(64))),
        verifying,
        loaded: true,
        generation: 0,
        listener: None,
        browser_url: None,
    }
}

#[test]
fn the_timeout_leaves_a_sign_in_being_checked_alone() {
    assert!(times_out(Some(&flight(3, false)), 3));
    assert!(!times_out(Some(&flight(3, true)), 3));
    assert!(!times_out(Some(&flight(4, false)), 3));
    assert!(!times_out(None, 3));
    assert!(still_wanted(7, 7));
    assert!(!still_wanted(7, 8));
}

#[test]
fn signing_in_to_another_steam_account_removes_the_old_accounts_games() {
    use crate::steam_owned::{apply, load_import_state, OwnedApp, OwnedList};
    let list = |ids: &[&str]| OwnedList {
        ids: ids.iter().map(|i| i.to_string()).collect(),
        apps: ids
            .iter()
            .map(|i| OwnedApp {
                app_id: i.to_string(),
                name: format!("Game {i}"),
            })
            .collect(),
        playtime: Default::default(),
        last_played: Default::default(),
    };
    let database = crate::db::Db::memory().unwrap();
    let mut conn = database.lock();
    let old = "76561197960287930";
    let new = "76561197960287931";
    apply(&mut conn, &Ok(list(&["10", "20"])), 1000).unwrap();
    conn.execute("UPDATE games SET favorite=1 WHERE id='steam:20'", [])
        .unwrap();
    assert!(!prepare_for_account(&mut conn, Some(old), old).unwrap());
    assert_eq!(crate::db::game_count(&conn).unwrap(), 2);
    let state = load_import_state(&conn).unwrap();
    assert_eq!((state.attempted_at, state.status), (0, None));
    assert!(!prepare_for_account(&mut conn, None, new).unwrap());
    assert_eq!(crate::db::game_count(&conn).unwrap(), 2);
    super::super::save_mode(
        &conn,
        AccountStore::Steam,
        super::super::AccountMode::Installed,
    )
    .unwrap();
    assert!(prepare_for_account(&mut conn, Some(old), new).unwrap());
    assert!(crate::db::get_game(&conn, "steam:10").unwrap().is_none());
    assert!(crate::db::get_game(&conn, "steam:20").unwrap().is_some());
    assert!(load_import_state(&conn).unwrap().app_ids.is_empty());
    assert!(!super::super::steam_import_paused(&conn).unwrap());
}
