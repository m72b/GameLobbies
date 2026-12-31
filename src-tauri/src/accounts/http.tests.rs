use super::*;

use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

type Seen = Arc<Mutex<Vec<String>>>;

pub(crate) async fn store_server(routes: Vec<(&'static str, String)>) -> (String, Seen) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen: Seen = Arc::default();
    let log = seen.clone();
    let routes = Arc::new(routes);
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let (log, routes) = (log.clone(), routes.clone());
            tokio::spawn(async move {
                let mut raw = Vec::new();
                let mut buf = [0u8; 4096];
                while !raw.windows(4).any(|w| w == b"\r\n\r\n") {
                    match socket.read(&mut buf).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => raw.extend_from_slice(&buf[..n]),
                    }
                }
                let head = String::from_utf8_lossy(&raw).to_string();
                let target = head.split(' ').nth(1).unwrap_or_default().to_string();
                log.lock().unwrap().push(head.to_ascii_lowercase());
                let out = routes
                    .iter()
                    .find(|(path, _)| *path == target)
                    .map(|(_, response)| response.clone())
                    .unwrap_or_else(|| {
                        "HTTP/1.1 404 X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into()
                    });
                let _ = socket.write_all(out.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    (format!("http://127.0.0.1:{port}"), seen)
}

pub(crate) async fn store_server_any(response: String) -> (String, Seen) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen: Seen = Arc::default();
    let log = seen.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let (log, out) = (log.clone(), response.clone());
            tokio::spawn(async move {
                let mut raw = Vec::new();
                let mut buf = [0u8; 4096];
                while !raw.windows(4).any(|w| w == b"\r\n\r\n") {
                    match socket.read(&mut buf).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => raw.extend_from_slice(&buf[..n]),
                    }
                }
                log.lock()
                    .unwrap()
                    .push(String::from_utf8_lossy(&raw).to_ascii_lowercase());
                let _ = socket.write_all(out.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    (format!("http://127.0.0.1:{port}"), seen)
}

pub(crate) fn ok(body: &str, extra: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn redirect(to: &str) -> String {
    format!(
        "HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
}

const LOCAL: &[&str] = &["127.0.0.1"];

#[tokio::test]
async fn redirects_stay_on_the_list_and_cookies_follow_the_rules() {
    let (base, seen) = store_server(vec![
        ("/a", redirect("/b")),
        (
            "/b",
            ok(
                "{\"x\":1}",
                "Set-Cookie: s=2; Path=/\r\nSet-Cookie: evil=1; Domain=evil.example\r\n",
            ),
        ),
        ("/c", ok("{}", "")),
        ("/off", redirect("http://evil.example/steal")),
        ("/login", redirect("/account/login?next=/x")),
        ("/loop", redirect("/loop")),
        (
            "/limited",
            "HTTP/1.1 429 X\r\nRetry-After: 120\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                .into(),
        ),
        (
            "/gone",
            "HTTP/1.1 401 X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into(),
        ),
        (
            "/big",
            format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                MAX_RESPONSE_BYTES + 1
            ),
        ),
    ])
    .await;
    let start = vec![crate::accounts::cookies::StoredCookie::from_webview(
        "s",
        "1",
        "127.0.0.1",
        "/",
        false,
        true,
        None,
        LOCAL,
    )
    .unwrap()];
    let http = StoreHttp::local(crate::accounts::cookies::CookieJar::new(LOCAL, start));
    let url = |p: &str| url::Url::parse(&format!("{base}{p}")).unwrap();
    assert_eq!(http.get(url("/a")).await.unwrap(), b"{\"x\":1}");
    http.get(url("/c")).await.unwrap();
    {
        let seen = seen.lock().unwrap();
        assert!(seen[0].contains("cookie: s=1") && seen[0].contains("user-agent: test-agent"));
        assert!(seen[1].starts_with("get /b "));
        assert!(seen[2].contains("cookie: s=2"), "{}", seen[2]);
        assert!(!seen.iter().any(|h| h.contains("evil")));
    }
    assert_eq!(http.cookies().cookies().len(), 1);
    let before = seen.lock().unwrap().len();
    assert_eq!(http.get(url("/off")).await, Err(FetchError::Rejected));
    assert_eq!(http.get(url("/login")).await, Err(FetchError::Rejected));
    assert_eq!(seen.lock().unwrap().len(), before + 2);
    assert!(matches!(
        http.get(url("/loop")).await,
        Err(FetchError::Invalid(_))
    ));
    assert_eq!(seen.lock().unwrap().len(), before + 2 + 1 + MAX_REDIRECTS);
    assert_eq!(
        http.get(url("/limited")).await,
        Err(FetchError::RateLimited)
    );
    assert_eq!(http.retry_after(), Some(120));
    assert_eq!(http.get(url("/gone")).await, Err(FetchError::Rejected));
    assert!(matches!(
        http.get(url("/big")).await,
        Err(FetchError::Invalid(_))
    ));
    assert_eq!(
        http.get(url("/nothing")).await,
        Err(FetchError::Status(404))
    );
    let other = url::Url::parse("http://localhost:1/x").unwrap();
    assert!(matches!(http.get(other).await, Err(FetchError::Invalid(_))));
}

#[tokio::test]
async fn errors_and_debug_output_never_contain_the_request() {
    let (base, _) = store_server(vec![]).await;
    let http = StoreHttp::local(Default::default()).with_bearer("BEARERVALUE0123456789");
    let secret = "client_secret=SECRETVALUE&code=CODEVALUE&refresh_token=REFRESHVALUE";
    let closed = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    for url in [
        format!("{base}/auth/token?{secret}"),
        format!("http://127.0.0.1:{closed}/auth/token?{secret}"),
    ] {
        let e = http.get(url::Url::parse(&url).unwrap()).await.unwrap_err();
        for shown in [format!("{e:?}"), e.message_for("GOG"), format!("{http:?}")] {
            for value in [
                "SECRETVALUE",
                "CODEVALUE",
                "REFRESHVALUE",
                "BEARERVALUE",
                "/auth/token",
            ] {
                assert!(!shown.contains(value), "{shown}");
            }
        }
    }
    let gog = include_str!("gog.rs");
    for mac in ["info!", "warn!", "error!", "debug!", "trace!"] {
        assert!(!gog.contains(&["log::", mac].concat()), "gog.rs logs");
    }
}

#[test]
fn production_requests_need_https_and_a_listed_host() {
    let http = StoreHttp::new(&["www.gog.com"], Default::default(), "ua").unwrap();
    let ok = |u: &str| http.url_ok(&url::Url::parse(u).unwrap());
    assert!(ok("https://www.gog.com/u/x/games/stats?page=1"));
    for bad in [
        "http://www.gog.com/",
        "https://www.gog.com:444/",
        "https://user@www.gog.com/",
        "https://gog.com/",
        "https://menu.gog.com/",
        "https://www.gog.com.evil.example/",
        "https://127.0.0.1/",
    ] {
        assert!(!ok(bad), "{bad}");
    }
}

#[test]
fn messages_are_fixed_text_naming_the_service() {
    assert_eq!(
        FetchError::RateLimited.message_for("Steam"),
        "Steam is limiting requests. GameLobbies tries again later."
    );
    assert_eq!(
        FetchError::Status(502).message_for("GOG"),
        "GOG returned an error (HTTP 502). GameLobbies tries again later."
    );
    assert_eq!(
        FetchError::Network("x").message_for("Steam"),
        "Could not reach Steam: x"
    );
    assert!(FetchError::Rejected.needs_new_credentials());
    assert!(!FetchError::Private.needs_new_credentials());
}

#[test]
fn display_names_are_short_plain_text() {
    assert_eq!(display_name(" Gamer#1234 "), Some("Gamer#1234".into()));
    assert_eq!(
        display_name("me@example.com"),
        Some("me@example.com".into())
    );
    for bad in ["", "   ", "<b>x</b>", "a\"b", &"x".repeat(65)] {
        assert_eq!(display_name(bad), None, "{bad}");
    }
}

#[test]
fn names_are_cleaned_and_capped() {
    assert_eq!(clean_name("  A \n B\u{202e}\u{7} "), Some("A B".into()));
    assert_eq!(clean_name(" \t"), None);
    assert_eq!(clean_name(&"x".repeat(500)).unwrap().len(), MAX_NAME_CHARS);
}
