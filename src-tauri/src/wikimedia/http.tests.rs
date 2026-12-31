use super::*;
use std::io::Write;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[derive(Debug, Clone)]
pub struct Req {
    pub target: String,
    pub headers: Vec<(String, String)>,
}

impl Req {
    pub fn param(&self, name: &str) -> Option<String> {
        let url = url::Url::parse(&format!("http://x{}", self.target)).ok()?;
        url.query_pairs()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.into_owned())
    }
    pub fn path(&self) -> &str {
        self.target.split('?').next().unwrap_or_default()
    }
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

pub type Reply = (u16, Vec<(String, String)>, Vec<u8>);
pub type Handler = Arc<dyn Fn(&Req) -> Reply + Send + Sync>;
pub type Log = Arc<Mutex<Vec<Req>>>;

pub fn json_reply(body: &str) -> Reply {
    (
        200,
        vec![(
            "Content-Type".into(),
            "application/json; charset=utf-8".into(),
        )],
        body.as_bytes().to_vec(),
    )
}

pub async fn serve(handler: Handler) -> (String, Log) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let log: Log = Arc::default();
    let seen = log.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let handler = handler.clone();
            let seen = seen.clone();
            tokio::spawn(async move {
                let mut raw = Vec::new();
                let mut buf = [0u8; 4096];
                loop {
                    if raw.windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                    match socket.read(&mut buf).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => raw.extend_from_slice(&buf[..n]),
                    }
                }
                let head = String::from_utf8_lossy(&raw).to_string();
                let mut lines = head.split("\r\n");
                let first = lines.next().unwrap_or_default().to_string();
                let target = first
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or_default()
                    .to_string();
                let headers = lines
                    .filter_map(|l| l.split_once(':'))
                    .map(|(n, v)| (n.trim().to_string(), v.trim().to_string()))
                    .collect();
                let req = Req { target, headers };
                seen.lock().unwrap().push(req.clone());
                let (status, headers, body) = handler(&req);
                let mut out = format!("HTTP/1.1 {status} X\r\nConnection: close\r\n");
                for (n, v) in headers {
                    out.push_str(&format!("{n}: {v}\r\n"));
                }
                out.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
                let mut bytes = out.into_bytes();
                bytes.extend_from_slice(&body);
                let _ = socket.write_all(&bytes).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    (format!("http://127.0.0.1:{port}"), log)
}

#[test]
fn production_goes_only_to_the_four_https_hosts() {
    let e = Endpoints::production();
    let limiter = Limiter::default();
    assert!(Api::new(e.clone(), &limiter).is_ok());
    for service in [
        Service::Wikidata,
        Service::Sparql,
        Service::Wikipedia,
        Service::Commons,
    ] {
        let base = e.base(service);
        assert_eq!(base.scheme(), "https");
        assert!(API_HOSTS.contains(&base.host_str().unwrap()));
    }
    let ok = |u: &str| e.allows(&url::Url::parse(u).unwrap());
    assert!(ok("https://www.wikidata.org/w/api.php"));
    assert!(ok("https://commons.wikimedia.org/w/api.php?x=1"));
    for bad in [
        "http://www.wikidata.org/w/api.php",
        "https://wikidata.org/w/api.php",
        "https://www.wikidata.org:8443/w/api.php",
        "https://user@www.wikidata.org/w/api.php",
        "https://www.wikidata.org.evil.example/w/api.php",
        "https://de.wikipedia.org/w/api.php",
        "https://upload.wikimedia.org/wikipedia/commons/a/a1/X.png",
        "https://evil.example/?h=www.wikidata.org",
    ] {
        assert!(!ok(bad), "{bad}");
    }
    assert!(USER_AGENT.starts_with("GameLobbies/"));
    assert!(USER_AGENT.ends_with("(https://github.com/m72b/GameLobbies)"));
}

#[test]
fn action_api_urls_carry_maxlag_and_format() {
    let limiter = Limiter::default();
    let api = Api::new(Endpoints::production(), &limiter).unwrap();
    let url = api.url(
        Service::Wikidata,
        &[("action", "wbsearchentities"), ("search", "Doom & Co")],
    );
    assert_eq!(
        url.as_str(),
        "https://www.wikidata.org/w/api.php?action=wbsearchentities&search=Doom+%26+Co&format=json&formatversion=2&maxlag=5"
    );
    let sparql = api.url(Service::Sparql, &[("query", "SELECT ?i")]);
    assert_eq!(
        sparql.as_str(),
        "https://query.wikidata.org/sparql?query=SELECT+%3Fi&format=json"
    );
}

#[tokio::test]
async fn requests_send_the_user_agent_and_decode_gzip() {
    let (base, log) = serve(Arc::new(|_: &Req| {
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        gz.write_all(br#"{"ok":1}"#).unwrap();
        (
            200,
            vec![
                ("Content-Type".into(), "application/json".into()),
                ("Content-Encoding".into(), "gzip".into()),
            ],
            gz.finish().unwrap(),
        )
    }))
    .await;
    let limiter = Limiter::default();
    let api = Api::new(Endpoints::local(&base), &limiter).unwrap();
    let body = api
        .get(Service::Wikidata, &[("action", "x")])
        .await
        .unwrap();
    assert_eq!(body, r#"{"ok":1}"#);
    let req = log.lock().unwrap()[0].clone();
    assert_eq!(req.header("User-Agent"), Some(USER_AGENT));
    assert_eq!(req.header("Accept-Encoding"), Some("gzip"));
    assert_eq!(req.param("maxlag").as_deref(), Some("5"));
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    gz.write_all(&vec![b'a'; 2000]).unwrap();
    assert!(gunzip_capped(&gz.finish().unwrap(), 1000).is_err());
}

#[tokio::test]
async fn maxlag_and_429_wait_then_give_up() {
    let calls = Arc::new(Mutex::new(0));
    let counter = calls.clone();
    let (base, log) = serve(Arc::new(move |req: &Req| {
        let mut n = counter.lock().unwrap();
        *n += 1;
        match req.path() {
            "/wikidata" if *n == 1 => {
                let mut r = json_reply(r#"{"error":{"code":"maxlag","info":"lagged"}}"#);
                r.1.push(("Retry-After".into(), "0".into()));
                r
            }
            "/wikidata" if *n == 2 => (429, vec![], vec![]),
            "/wikidata" => json_reply(r#"{"entities":{}}"#),
            _ => (503, vec![("Retry-After".into(), "0".into())], vec![]),
        }
    }))
    .await;
    let limiter = Limiter::default();
    let api = Api::new(Endpoints::local(&base), &limiter).unwrap();
    assert_eq!(
        api.get(Service::Wikidata, &[]).await.unwrap(),
        r#"{"entities":{}}"#
    );
    assert_eq!(log.lock().unwrap().len(), 3);
    assert_eq!(
        api.get(Service::Commons, &[]).await.unwrap_err(),
        WikiError::RateLimited
    );
    assert_eq!(log.lock().unwrap().len(), 6);
}

#[tokio::test]
async fn long_retry_after_ends_the_request() {
    let (base, log) = serve(Arc::new(|_: &Req| {
        (429, vec![("Retry-After".into(), "3600".into())], vec![])
    }))
    .await;
    let limiter = Limiter::default();
    let api = Api::new(Endpoints::local(&base), &limiter).unwrap();
    assert_eq!(
        api.get(Service::Sparql, &[]).await.unwrap_err(),
        WikiError::RateLimited
    );
    assert_eq!(log.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn content_type_size_and_status_are_checked() {
    let (base, _) = serve(Arc::new(|req: &Req| match req.path() {
        "/wikidata" => (
            200,
            vec![("Content-Type".into(), "text/html".into())],
            b"<html>".to_vec(),
        ),
        "/wikipedia" => (
            200,
            vec![("Content-Type".into(), "application/json".into())],
            vec![b' '; MAX_RESPONSE_BYTES + 10],
        ),
        "/sparql" => (
            200,
            vec![(
                "Content-Type".into(),
                "application/sparql-results+json;charset=utf-8".into(),
            )],
            b"{}".to_vec(),
        ),
        _ => (404, vec![], vec![]),
    }))
    .await;
    let limiter = Limiter::default();
    let api = Api::new(Endpoints::local(&base), &limiter).unwrap();
    assert!(matches!(
        api.get(Service::Wikidata, &[]).await,
        Err(WikiError::Invalid(_))
    ));
    assert!(matches!(
        api.get(Service::Wikipedia, &[]).await,
        Err(WikiError::Invalid(_))
    ));
    assert_eq!(api.get(Service::Sparql, &[]).await.unwrap(), "{}");
    assert_eq!(
        api.get(Service::Commons, &[]).await.unwrap_err(),
        WikiError::Http(404)
    );
}

#[tokio::test]
async fn redirects_to_other_hosts_are_refused() {
    let (base, log) = serve(Arc::new(|req: &Req| match req.path() {
        "/wikidata" => (
            302,
            vec![("Location".into(), "http://localhost:1/evil".into())],
            vec![],
        ),
        "/commons" => (302, vec![("Location".into(), "/sparql".into())], vec![]),
        _ => json_reply("{}"),
    }))
    .await;
    let limiter = Limiter::default();
    let api = Api::new(Endpoints::local(&base), &limiter).unwrap();
    assert_eq!(
        api.get(Service::Wikidata, &[]).await.unwrap_err(),
        WikiError::NotAllowed
    );
    assert_eq!(api.get(Service::Commons, &[]).await.unwrap(), "{}");
    assert!(log
        .lock()
        .unwrap()
        .iter()
        .all(|r| !r.target.contains("evil")));
}
