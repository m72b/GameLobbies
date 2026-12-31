use super::*;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const STEAM_ID: &str = "76561197960287930";
const NOW: i64 = 1_795_000_000_000;

fn stamp(ms: i64) -> String {
    let secs = ms / 1000;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

fn expected() -> Expected {
    Expected::new("http://localhost", "a".repeat(64))
}

fn response(edit: impl FnOnce(&mut Vec<(String, String)>)) -> Url {
    let e = expected();
    let claimed = format!("https://steamcommunity.com/openid/id/{STEAM_ID}");
    let mut fields: Vec<(String, String)> = [
        ("openid.ns", NS),
        ("openid.mode", "id_res"),
        ("openid.op_endpoint", OP_ENDPOINT),
        ("openid.claimed_id", &claimed),
        ("openid.identity", &claimed),
        ("openid.return_to", &e.return_to),
        ("openid.response_nonce", &format!("{}abc123", stamp(NOW))),
        ("openid.assoc_handle", "1234567890"),
        (
            "openid.signed",
            "signed,op_endpoint,claimed_id,identity,return_to,response_nonce,assoc_handle",
        ),
        ("openid.sig", "c2lnbmF0dXJlLWJ5dGVz="),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    edit(&mut fields);
    let mut url = Url::parse(&e.return_to).unwrap();
    {
        let mut q = url.query_pairs_mut();
        for (k, v) in &fields {
            q.append_pair(k, v);
        }
    }
    url
}

fn set(fields: &mut [(String, String)], key: &str, value: &str) {
    fields.iter_mut().find(|(k, _)| k == key).unwrap().1 = value.into();
}

#[test]
fn the_start_url_asks_steam_for_identifier_select_with_our_return_address() {
    let e = expected();
    assert_eq!(
        e.return_to,
        format!("http://localhost{RETURN_PATH}?n={}", "a".repeat(64))
    );
    assert_eq!(e.realm, "http://localhost/");
    let url = e.start_url();
    assert_eq!(url.host_str(), Some("steamcommunity.com"));
    assert_eq!(url.path(), "/openid/login");
    let q: HashMap<_, _> = url.query_pairs().into_owned().collect();
    assert_eq!(q["openid.mode"], "checkid_setup");
    assert_eq!(q["openid.return_to"], e.return_to);
    assert_eq!(q["openid.realm"], "http://localhost/");
    assert_eq!(q["openid.identity"], IDENTIFIER_SELECT);
    assert_eq!(q["openid.claimed_id"], IDENTIFIER_SELECT);
    let loop_back = Expected::new("http://127.0.0.1:50123", "b".repeat(64));
    assert_eq!(loop_back.realm, "http://127.0.0.1:50123/");
    assert!(loop_back.is_return(&Url::parse(&loop_back.return_to).unwrap()));
    assert!(!loop_back
        .is_return(&Url::parse(&format!("http://127.0.0.1:50124{RETURN_PATH}?n=x")).unwrap()));
}

#[test]
fn only_a_return_with_this_sign_ins_single_nonce_counts() {
    let e = expected();
    assert!(e.carries_nonce(&response(|_| {})));
    let base = format!("http://localhost{RETURN_PATH}");
    for bad in [
        base.clone(),
        format!("{base}?openid.mode=id_res"),
        format!("{base}?n={}", "b".repeat(64)),
        format!("{base}?n={0}&n={0}", "a".repeat(64)),
        format!("{base}?n=&openid.mode=id_res"),
    ] {
        assert!(!e.carries_nonce(&Url::parse(&bad).unwrap()), "{bad}");
    }
}

#[test]
fn nonces_are_long_random_and_distinct() {
    let (a, b) = (new_nonce(), new_nonce());
    assert_eq!(a.len(), 64);
    assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
    assert_ne!(a, b);
}

#[test]
fn a_valid_answer_passes_the_local_checks() {
    let got = check_response(&response(|_| {}), &expected(), NOW).unwrap();
    assert_eq!(got.steam_id, STEAM_ID);
    assert!(got.params.iter().all(|(k, _)| k.starts_with("openid.")));
    assert!(!got.params.iter().any(|(k, _)| k == "n"));
}

#[test]
fn tampered_or_foreign_answers_are_refused() {
    let e = expected();
    let bad = |url: Url| check_response(&url, &e, NOW).unwrap_err();
    assert!(matches!(
        bad(response(|f| set(
            f,
            "openid.op_endpoint",
            "https://evil.example/openid/login"
        ))),
        SignInError::Invalid(_)
    ));
    assert!(matches!(
        bad(response(|f| set(
            f,
            "openid.identity",
            "https://steamcommunity.com/openid/id/76561197960287931"
        ))),
        SignInError::Invalid(_)
    ));
    let other = "https://steamcommunity.com.evil.example/openid/id/76561197960287930";
    assert!(matches!(
        bad(response(|f| {
            set(f, "openid.identity", other);
            set(f, "openid.claimed_id", other)
        })),
        SignInError::Invalid(_)
    ));
    assert!(matches!(
        bad(response(|f| set(
            f,
            "openid.signed",
            "signed,op_endpoint,identity,return_to,response_nonce"
        ))),
        SignInError::Invalid(_)
    ));
    assert!(matches!(
        bad(response(|f| set(
            f,
            "openid.signed",
            "signed,op_endpoint,claimed_id,identity,return_to,response_nonce,invite"
        ))),
        SignInError::Invalid(_)
    ));
    assert!(matches!(
        bad(response(|f| set(f, "openid.sig", ""))),
        SignInError::Invalid(_)
    ));
    assert!(matches!(
        bad(response(|f| set(
            f,
            "openid.return_to",
            "http://localhost/gamelobby/steam-return?n=other"
        ))),
        SignInError::Invalid(_)
    ));
    let mut url = response(|_| {});
    let query = url
        .query()
        .unwrap()
        .replacen(&"a".repeat(64), &"c".repeat(64), 1);
    url.set_query(Some(&query));
    assert!(matches!(bad(url), SignInError::Invalid(_)));
    let mut url = response(|_| {});
    url.set_path("/elsewhere");
    assert!(matches!(bad(url), SignInError::Invalid(_)));
    let mut url = response(|_| {});
    url.query_pairs_mut().append_pair(
        "openid.claimed_id",
        "https://steamcommunity.com/openid/id/76561197960287931",
    );
    assert!(matches!(bad(url), SignInError::Invalid(_)));
    assert!(matches!(
        bad(response(|f| set(f, "openid.mode", "setup_needed"))),
        SignInError::Invalid(_)
    ));
    assert_eq!(
        bad(response(|f| set(f, "openid.mode", "cancel"))),
        SignInError::Cancelled
    );
    let message = bad(response(|f| {
        set(f, "openid.op_endpoint", "https://x.example/")
    }))
    .message();
    assert!(
        !message.contains(STEAM_ID) && !message.contains("x.example"),
        "{message}"
    );
}

#[test]
fn stale_or_future_nonces_are_refused() {
    let e = expected();
    for offset in [-(NONCE_WINDOW_MS + 1000), NONCE_WINDOW_MS + 1000] {
        let url = response(|f| {
            set(
                f,
                "openid.response_nonce",
                &format!("{}x", stamp(NOW + offset)),
            )
        });
        assert!(matches!(
            check_response(&url, &e, NOW),
            Err(SignInError::Invalid(_))
        ));
    }
    for offset in [-(NONCE_WINDOW_MS - 1000), NONCE_WINDOW_MS - 1000] {
        let url = response(|f| {
            set(
                f,
                "openid.response_nonce",
                &format!("{}x", stamp(NOW + offset)),
            )
        });
        assert!(check_response(&url, &e, NOW).is_ok());
    }
    let url = response(|f| set(f, "openid.response_nonce", "yesterday"));
    assert!(matches!(
        check_response(&url, &e, NOW),
        Err(SignInError::Invalid(_))
    ));
}

#[test]
fn nonce_times_parse_as_utc() {
    assert_eq!(nonce_time_ms("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(
        nonce_time_ms("2000-03-01T00:00:01Zabc"),
        Some(951_868_801_000)
    );
    assert_eq!(nonce_time_ms(&stamp(NOW)), Some(NOW));
    for bad in [
        "2026-13-01T00:00:00Z",
        "2026-01-01 00:00:00Z",
        "2026-01-01T00:00:00",
        "２０２６-01-01T00:00:00Z",
    ] {
        assert_eq!(nonce_time_ms(bad), None, "{bad}");
    }
}

#[test]
fn the_replay_set_refuses_a_second_use_and_forgets_old_entries() {
    let mut cache = NonceCache::default();
    assert!(cache.insert("n1", NOW));
    assert!(!cache.insert("n1", NOW + 1000));
    assert!(cache.insert("n2", NOW));
    assert!(cache.insert("n1", NOW + 3 * NONCE_WINDOW_MS));
    for i in 0..2000 {
        cache.insert(&format!("x{i}"), NOW + 3 * NONCE_WINDOW_MS);
    }
    assert!(cache.seen.len() <= NonceCache::MAX);
}

type Seen = Arc<Mutex<Vec<String>>>;

async fn serve(status: u16, body: &'static str) -> (String, Seen) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen: Seen = Arc::default();
    let log = seen.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let log = log.clone();
            tokio::spawn(async move {
                let mut raw = Vec::new();
                let mut buf = [0u8; 8192];
                loop {
                    let text = String::from_utf8_lossy(&raw).to_string();
                    if let Some(end) = text.find("\r\n\r\n") {
                        let len = text
                            .lines()
                            .find_map(|l| {
                                l.to_lowercase()
                                    .strip_prefix("content-length:")
                                    .map(|v| v.trim().parse::<usize>().unwrap())
                            })
                            .unwrap_or(0);
                        if raw.len() >= end + 4 + len {
                            log.lock().unwrap().push(text);
                            break;
                        }
                    }
                    match socket.read(&mut buf).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => raw.extend_from_slice(&buf[..n]),
                    }
                }
                let out = format!(
                    "HTTP/1.1 {status} X\r\nConnection: close\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(out.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    (format!("http://127.0.0.1:{port}"), seen)
}

const VALID: &str = "ns:http://specs.openid.net/auth/2.0\nis_valid:true\n";

#[tokio::test]
async fn a_valid_answer_is_confirmed_with_steam_and_yields_the_steam_id() {
    let (base, seen) = serve(200, VALID).await;
    let cache = Mutex::new(NonceCache::default());
    let id = verify(
        &Endpoint::local(&base),
        &response(|_| {}),
        &expected(),
        NOW,
        &cache,
    )
    .await
    .unwrap();
    assert_eq!(id, STEAM_ID);
    let request = seen.lock().unwrap()[0].clone();
    assert!(
        request.starts_with("POST /openid/login HTTP/1.1"),
        "{request}"
    );
    assert!(
        request.contains("openid.mode=check_authentication"),
        "{request}"
    );
    assert!(
        request.contains("openid.sig=c2lnbmF0dXJlLWJ5dGVz%3D"),
        "{request}"
    );
    assert!(!request.contains("id_res"), "{request}");
    assert!(
        !request.contains("&n=") && !request.contains("\r\nn="),
        "{request}"
    );
}

#[tokio::test]
async fn steam_saying_no_or_failing_is_not_a_sign_in() {
    for (status, body, want) in [
        (
            200,
            "ns:http://specs.openid.net/auth/2.0\nis_valid:false\n",
            SignInError::NotConfirmed,
        ),
        (
            200,
            "is_valid:true\nis_valid:false\n",
            SignInError::NotConfirmed,
        ),
        (200, "<html>is_valid:true</html>", SignInError::NotConfirmed),
        (200, "", SignInError::NotConfirmed),
        (500, VALID, SignInError::Fetch(FetchError::Status(500))),
    ] {
        let (base, _) = serve(status, body).await;
        let cache = Mutex::new(NonceCache::default());
        let got = verify(
            &Endpoint::local(&base),
            &response(|_| {}),
            &expected(),
            NOW,
            &cache,
        )
        .await;
        assert_eq!(got, Err(want));
    }
}

#[tokio::test]
async fn a_tampered_answer_never_reaches_steam_and_a_reused_one_is_refused() {
    let (base, seen) = serve(200, VALID).await;
    let endpoint = Endpoint::local(&base);
    let cache = Mutex::new(NonceCache::default());
    let tampered = response(|f| set(f, "openid.op_endpoint", "https://evil.example/openid/login"));
    assert!(verify(&endpoint, &tampered, &expected(), NOW, &cache)
        .await
        .is_err());
    assert!(seen.lock().unwrap().is_empty());
    let url = response(|_| {});
    assert!(verify(&endpoint, &url, &expected(), NOW, &cache)
        .await
        .is_ok());
    assert_eq!(
        verify(&endpoint, &url, &expected(), NOW + 1000, &cache).await,
        Err(SignInError::Replayed)
    );
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn production_confirmation_only_goes_to_steam_over_https() {
    let endpoint = Endpoint::production();
    assert_eq!(endpoint.url.as_str(), OP_ENDPOINT);
    let bad = Endpoint {
        url: Url::parse("http://steamcommunity.com/openid/login").unwrap(),
        https_only: true,
    };
    let assertion = check_response(&response(|_| {}), &expected(), NOW).unwrap();
    assert!(matches!(
        check_authentication(&bad, &assertion).await,
        Err(SignInError::Invalid(_))
    ));
}

async fn ask(port: u16, request: String) -> String {
    let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    s.write_all(request.as_bytes()).await.unwrap();
    let mut out = String::new();
    let _ = s.read_to_string(&mut out).await;
    out
}

fn get_at(port: u16, target: &str) -> String {
    format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nCookie: a=b\r\n\r\n")
}

fn browser_flow(
    base: String,
    expected: Expected,
    cache: Arc<Mutex<NonceCache>>,
    results: Arc<Mutex<Vec<Result<String, SignInError>>>>,
) -> impl Fn(Url) -> std::pin::Pin<Box<dyn std::future::Future<Output = ReturnReply> + Send>>
       + Send
       + Sync
       + 'static {
    let taken = Arc::new(Mutex::new(false));
    move |url: Url| {
        let (base, expected, cache, results, taken) = (
            base.clone(),
            expected.clone(),
            cache.clone(),
            results.clone(),
            taken.clone(),
        );
        Box::pin(async move {
            {
                let mut taken = taken.lock().unwrap();
                if *taken || !expected.carries_nonce(&url) {
                    return ReturnReply::Ignored;
                }
                *taken = true;
            }
            let got = verify(&Endpoint::local(&base), &url, &expected, NOW, &cache).await;
            let ok = got.is_ok();
            results.lock().unwrap().push(got);
            if ok {
                ReturnReply::SignedIn
            } else {
                ReturnReply::Failed
            }
        })
    }
}

fn browser_response(port: u16, nonce: &str) -> (Expected, String) {
    let e = Expected::new(&format!("http://127.0.0.1:{port}"), nonce.to_string());
    let claimed = format!("https://steamcommunity.com/openid/id/{STEAM_ID}");
    let mut url = Url::parse(&e.return_to).unwrap();
    url.query_pairs_mut()
        .append_pair("openid.ns", NS)
        .append_pair("openid.mode", "id_res")
        .append_pair("openid.op_endpoint", OP_ENDPOINT)
        .append_pair("openid.claimed_id", &claimed)
        .append_pair("openid.identity", &claimed)
        .append_pair("openid.return_to", &e.return_to)
        .append_pair("openid.response_nonce", &format!("{}xyz", stamp(NOW)))
        .append_pair("openid.assoc_handle", "1234567890")
        .append_pair(
            "openid.signed",
            "signed,op_endpoint,claimed_id,identity,return_to,response_nonce,assoc_handle",
        )
        .append_pair("openid.sig", "c2lnbmF0dXJl");
    let target = format!("{}?{}", url.path(), url.query().unwrap());
    (e, target)
}

#[tokio::test]
async fn the_browser_return_is_verified_answered_with_a_fixed_page_and_ends_the_listener() {
    let (base, seen) = serve(200, VALID).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let nonce = "d".repeat(64);
    let (expected, target) = browser_response(port, &nonce);
    let results: Arc<Mutex<Vec<Result<String, SignInError>>>> = Arc::default();
    let task = tokio::spawn(serve_return(
        listener,
        browser_flow(base, expected, Arc::default(), results.clone()),
    ));
    let not_found = ask(port, get_at(port, "/favicon.ico")).await;
    assert!(not_found.starts_with("HTTP/1.1 404"), "{not_found}");
    let post =
        format!("POST {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: 0\r\n\r\n");
    assert!(ask(port, post).await.starts_with("HTTP/1.1 404"));
    let wrong = target.replacen(&nonce, &"e".repeat(64), 1);
    let missing = target.replacen(&format!("n={nonce}&"), "", 1);
    let twice = target.replacen(&format!("n={nonce}"), &format!("n={nonce}&n={nonce}"), 1);
    assert_ne!(missing, target);
    for bad in [wrong, missing, twice] {
        let out = ask(port, get_at(port, &bad)).await;
        assert!(out.starts_with("HTTP/1.1 400"), "{out}");
        assert!(out.ends_with(PAGE_IGNORED));
    }
    assert!(results.lock().unwrap().is_empty());
    assert!(seen.lock().unwrap().is_empty(), "nothing reached Steam yet");
    let out = ask(port, get_at(port, &target)).await;
    assert!(out.starts_with("HTTP/1.1 200"), "{out}");
    assert!(out.ends_with(PAGE_OK));
    assert!(out.contains("Content-Security-Policy: default-src 'none'"));
    assert!(out.contains("Cache-Control: no-store"));
    assert_eq!(results.lock().unwrap().clone(), [Ok(STEAM_ID.to_string())]);
    assert_eq!(seen.lock().unwrap().len(), 1);
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("the listener stops after the sign-in ended")
        .unwrap();
    assert!(tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .is_err());
}

#[tokio::test]
async fn a_return_steam_does_not_confirm_gets_the_failure_page() {
    let (base, _) = serve(200, "is_valid:false\n").await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (expected, target) = browser_response(port, &"f".repeat(64));
    let results: Arc<Mutex<Vec<Result<String, SignInError>>>> = Arc::default();
    let task = tokio::spawn(serve_return(
        listener,
        browser_flow(base, expected, Arc::default(), results.clone()),
    ));
    let out = ask(port, get_at(port, &target)).await;
    assert!(out.ends_with(PAGE_FAILED), "{out}");
    assert_eq!(
        results.lock().unwrap().clone(),
        [Err(SignInError::NotConfirmed)]
    );
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn an_idle_connection_does_not_hold_up_the_real_return() {
    let (base, _) = serve(200, VALID).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (expected, target) = browser_response(port, &"c".repeat(64));
    let results: Arc<Mutex<Vec<Result<String, SignInError>>>> = Arc::default();
    let task = tokio::spawn(serve_return(
        listener,
        browser_flow(base, expected, Arc::default(), results.clone()),
    ));
    let mut idle = Vec::new();
    for _ in 0..3 {
        idle.push(
            tokio::net::TcpStream::connect(("127.0.0.1", port))
                .await
                .unwrap(),
        );
    }
    let mut half = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    half.write_all(b"GET /gamelobby/steam-return?n=")
        .await
        .unwrap();
    let started = std::time::Instant::now();
    let out = ask(port, get_at(port, &target)).await;
    assert!(out.ends_with(PAGE_OK), "{out}");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "the return waited"
    );
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("the listener stops after the sign-in ended")
        .unwrap();
    drop(idle);
}

#[tokio::test]
async fn oversized_heads_get_431_and_foreign_hosts_400() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let calls = Arc::new(Mutex::new(0));
    let counter = calls.clone();
    let task = tokio::spawn(serve_return(listener, move |_| {
        *counter.lock().unwrap() += 1;
        async { ReturnReply::Ignored }
    }));
    let target = format!("{RETURN_PATH}?n=1");
    let cookies = format!("Cookie: {}\r\n", "c=".to_string() + &"x".repeat(40_000));
    let big = format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{cookies}\r\n");
    assert!(ask(port, big).await.ends_with(PAGE_IGNORED));
    let huge = format!(
        "GET {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nCookie: c={}\r\n\r\n",
        "x".repeat(70_000)
    );
    let out = ask(port, huge).await;
    assert!(
        out.starts_with("HTTP/1.1 431"),
        "{}",
        &out[..40.min(out.len())]
    );
    assert!(out.ends_with(PAGE_TOO_LARGE));
    for host in [
        format!("Host: localhost:{port}\r\n"),
        "Host: 127.0.0.1\r\n".to_string(),
        format!("Host: evil.example:{port}\r\n"),
        String::new(),
        format!("Host: 127.0.0.1:{port}\r\nHost: 127.0.0.1:{port}\r\n"),
    ] {
        let out = ask(port, format!("GET {target} HTTP/1.1\r\n{host}\r\n")).await;
        assert!(out.starts_with("HTTP/1.1 400"), "{host:?}: {out}");
        assert!(out.ends_with(PAGE_BAD_REQUEST));
    }
    assert_eq!(
        *calls.lock().unwrap(),
        1,
        "only the good request reached the flight"
    );
    assert!(host_ok(
        format!("GET / HTTP/1.1\r\nhOsT:  127.0.0.1:{port} \r\n\r\n").as_bytes(),
        port
    ));
    task.abort();
}

#[tokio::test]
async fn each_ending_gets_its_own_fixed_page() {
    for (outcome, page) in [
        (ReturnReply::SignedIn, PAGE_OK),
        (ReturnReply::Failed, PAGE_FAILED),
        (ReturnReply::Unsaved, PAGE_UNSAVED),
    ] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let task = tokio::spawn(serve_return(listener, move |_| async move { outcome }));
        let out = ask(port, get_at(port, &format!("{RETURN_PATH}?n=1"))).await;
        assert!(out.ends_with(page), "{out}");
        tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
    }
    assert!(!PAGE_UNSAVED.contains("Signed in"));
}

#[tokio::test]
async fn pages_never_echo_the_request() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let task = tokio::spawn(serve_return(listener, |_| async { ReturnReply::Ignored }));
    let evil = "%3Cscript%3Ealert(1)%3C%2Fscript%3E";
    for target in [
        format!("{RETURN_PATH}?n={evil}&openid.mode=<b>"),
        format!("/{evil}"),
    ] {
        let out = ask(port, get_at(port, &target)).await;
        let body = out.split("\r\n\r\n").nth(1).unwrap();
        assert!([PAGE_IGNORED, PAGE_NOT_FOUND].contains(&body), "{out}");
        assert!(!out.contains("script") && !out.contains("<b>"), "{out}");
    }
    for page in [
        PAGE_OK,
        PAGE_FAILED,
        PAGE_UNSAVED,
        PAGE_IGNORED,
        PAGE_BAD_REQUEST,
        PAGE_TOO_LARGE,
        PAGE_NOT_FOUND,
    ] {
        assert!(!page.contains("<script") && !page.contains("src=") && !page.contains("href="));
    }
    task.abort();
    let _ = task.await;
    assert!(tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .is_err());
    assert!(return_url(b"POST /gamelobby/steam-return?n=1 HTTP/1.1\r\n\r\n", 1).is_none());
    assert!(return_url(b"GET /gamelobby/steam-return HTTP/1.1\r\n\r\n", 1).is_none());
    assert!(return_url(b"GET /gamelobby/steam-returnx?n=1 HTTP/1.1\r\n\r\n", 1).is_none());
}
