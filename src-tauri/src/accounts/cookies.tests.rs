use super::*;

const GOG: &[&str] = &["gog.com"];
const NOW: i64 = 1_800_000_000;

fn url(u: &str) -> Url {
    Url::parse(u).unwrap()
}

#[test]
fn only_the_stores_domains_are_kept() {
    let ok = |domain: &str| {
        StoredCookie::from_webview("gog-al", "abc", domain, "/", true, true, None, GOG).is_some()
    };
    assert!(ok(".gog.com"));
    assert!(ok("www.gog.com"));
    assert!(ok("login.gog.com"));
    for bad in [
        ".google.com",
        "gog.com.evil.example",
        "evilgog.com",
        ".com",
        "xn--gog-xyz.com",
        "",
    ] {
        assert!(!ok(bad), "{bad}");
    }
    for (name, value) in [
        ("a b", "x"),
        ("a", "x;y"),
        ("a", "x\ny"),
        ("", "x"),
        ("a", "é"),
    ] {
        assert!(
            StoredCookie::from_webview(name, value, ".gog.com", "/", true, true, None, GOG)
                .is_none(),
            "{name:?}={value:?}"
        );
    }
    let jar = CookieJar::new(
        GOG,
        vec![
            StoredCookie::from_webview("a", "1", ".gog.com", "/", true, false, None, GOG).unwrap(),
            StoredCookie {
                domain: "google.com".into(),
                ..StoredCookie::from_webview("b", "2", ".gog.com", "/", true, false, None, GOG)
                    .unwrap()
            },
        ],
    );
    assert_eq!(jar.cookies().len(), 1);
}

#[test]
fn cookies_go_only_where_they_belong() {
    let c = |name: &str, domain: &str, path: &str, secure: bool| {
        StoredCookie::from_webview(name, "v", domain, path, secure, true, None, GOG).unwrap()
    };
    let mut expired = c("old", ".gog.com", "/", true);
    expired.expires = Some(NOW - 1);
    let jar = CookieJar::new(
        GOG,
        vec![
            c("dom", ".gog.com", "/", true),
            c("host", "www.gog.com", "/", true),
            c("path", ".gog.com", "/account", true),
            c("plain", ".gog.com", "/", false),
            expired,
        ],
    );
    assert_eq!(
        jar.header_for(&url("https://www.gog.com/account/x"), NOW)
            .unwrap(),
        "dom=v; host=v; path=v; plain=v"
    );
    assert_eq!(
        jar.header_for(&url("https://menu.gog.com/v1/account/basic"), NOW)
            .unwrap(),
        "dom=v; plain=v"
    );
    assert_eq!(
        jar.header_for(&url("https://www.gog.com/accountx"), NOW)
            .unwrap(),
        "dom=v; host=v; plain=v"
    );
    assert_eq!(
        jar.header_for(&url("http://www.gog.com/"), NOW).unwrap(),
        "plain=v"
    );
    assert_eq!(jar.header_for(&url("https://evil.example/"), NOW), None);
    assert!(!format!("{:?}", jar).contains("=v"));
    assert!(format!("{:?}", jar.cookies()[0]).contains("value hidden"));
}

#[test]
fn set_cookie_updates_only_the_stores_domains() {
    let mut jar = CookieJar::new(GOG, Vec::new());
    let from = url("https://www.gog.com/u/x/games/stats");
    jar.absorb(
        &from,
        "sid=abc; Domain=.gog.com; Path=/; Secure; HttpOnly",
        NOW,
    );
    jar.absorb(&from, "local=1", NOW);
    jar.absorb(&from, "evil=1; Domain=evil.example", NOW);
    jar.absorb(&from, "other=1; Domain=menu.gog.com", NOW);
    jar.absorb(&from, "com=1; Domain=com", NOW);
    jar.absorb(&from, "bad name=1", NOW);
    jar.absorb(&from, "noequals", NOW);
    let names: Vec<&str> = jar.cookies().iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["sid", "local"]);
    let local = &jar.cookies()[1];
    assert!(local.host_only);
    assert_eq!(
        (local.domain.as_str(), local.path.as_str()),
        ("www.gog.com", "/u/x/games")
    );
    jar.absorb(&from, "sid=new; Domain=gog.com; Path=/; Max-Age=60", NOW);
    assert_eq!(
        jar.cookies()
            .iter()
            .find(|c| c.name == "sid")
            .unwrap()
            .value,
        "new"
    );
    assert_eq!(
        jar.cookies()
            .iter()
            .find(|c| c.name == "sid")
            .unwrap()
            .expires,
        Some(NOW + 60)
    );
    jar.absorb(&from, "sid=; Domain=gog.com; Path=/; Max-Age=0", NOW);
    assert!(jar.cookies().iter().all(|c| c.name != "sid"));
    jar.absorb(&from, "e=1; Expires=Wed, 21 Oct 2015 07:28:00 GMT", NOW);
    assert!(jar.cookies().iter().all(|c| c.name != "e"));
    for i in 0..500 {
        jar.absorb(&from, &format!("c{i}=1"), NOW);
    }
    assert_eq!(jar.cookies().len(), MAX_COOKIES);
    assert!(jar.cookies().iter().any(|c| c.name == "c499"));
    assert!(jar.cookies().iter().all(|c| c.name != "c0"));
}

#[test]
fn a_full_jar_evicts_expired_then_session_cookies() {
    let from = url("https://www.gog.com/");
    let mut jar = CookieJar::new(GOG, Vec::new());
    for i in 0..MAX_COOKIES {
        jar.absorb(
            &from,
            &format!("p{i}=1; Max-Age={}", if i == 7 { 10 } else { 100_000 }),
            NOW,
        );
    }
    jar.absorb(&from, "fresh=1; Max-Age=100", NOW + 20);
    assert!(jar.cookies().iter().any(|c| c.name == "fresh"));
    assert!(jar.cookies().iter().all(|c| c.name != "p7"));
    jar.absorb(&from, "s1=1", NOW + 20);
    assert!(
        jar.cookies().iter().all(|c| c.name != "s1"),
        "full, no expired or session cookie"
    );
    assert_eq!(jar.cookies().len(), MAX_COOKIES);
}

#[test]
fn cookies_read_from_several_urls_are_merged_once() {
    let c = |name: &str, value: &str, path: &str| {
        StoredCookie::from_webview(name, value, ".gog.com", path, true, true, None, GOG).unwrap()
    };
    let merged = merge(vec![
        vec![c("a", "1", "/"), c("b", "1", "/")],
        vec![c("a", "2", "/"), c("a", "3", "/account"), c("c", "1", "/")],
    ]);
    let shown: Vec<(String, String, String)> = merged
        .iter()
        .map(|c| (c.name.clone(), c.value.clone(), c.path.clone()))
        .collect();
    assert_eq!(
        shown,
        [
            ("a".into(), "1".into(), "/".into()),
            ("b".into(), "1".into(), "/".into()),
            ("a".into(), "3".into(), "/account".into()),
            ("c".into(), "1".into(), "/".into()),
        ]
    );
}

#[test]
fn http_dates_parse() {
    assert_eq!(http_date("Thu, 01 Jan 1970 00:00:00 GMT"), Some(0));
    assert_eq!(
        http_date("Wed, 21-Oct-2015 07:28:00 GMT"),
        Some(1_445_412_480)
    );
    assert_eq!(http_date("Wed, 21 Oct 2015 07:28:00 PST"), None);
    assert_eq!(http_date("soon"), None);
}
