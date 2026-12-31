// Steam OpenID 2.0 sign-in in the user's browser, to learn the SteamID64 without a password
// reaching GameLobbies. A listener on `127.0.0.1:<random port>` takes the signed assertion.
// Browser and port are required: Steam answers 403 to a realm without a port and Steam Guard's
// phone approval never completed in an embedded window. Every check is required: nonce of the
// running sign-in, `id_res`, Steam's endpoint, byte-equal `return_to`, matching claimed id, signed
// fields, a fresh never-seen `response_nonce`, and Steam's `is_valid:true`.

use super::http::{network_error, read_capped_to, FetchError};
use regex::Regex;
use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;
use std::time::Duration;
use url::Url;

pub const OP_ENDPOINT: &str = "https://steamcommunity.com/openid/login";
const NS: &str = "http://specs.openid.net/auth/2.0";
const IDENTIFIER_SELECT: &str = "http://specs.openid.net/auth/2.0/identifier_select";
pub const RETURN_PATH: &str = "/gamelobby/steam-return";
const MUST_SIGN: [&str; 5] = [
    "op_endpoint",
    "claimed_id",
    "identity",
    "return_to",
    "response_nonce",
];
pub const NONCE_WINDOW_MS: i64 = 5 * 60_000;
const TIMEOUT: Duration = Duration::from_secs(20);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_CHECK_BYTES: usize = 64 * 1024;
const MAX_PARAMS: usize = 64;
const MAX_VALUE_CHARS: usize = 2048;

static CLAIMED_ID: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^https://steamcommunity\.com/openid/id/(7656119\d{10})$").expect("valid regex")
});

#[derive(Debug, Clone, PartialEq)]
pub enum SignInError {
    Cancelled,
    TimedOut,
    Invalid(&'static str),
    Replayed,
    NotConfirmed,
    Fetch(FetchError),
    Window(&'static str),
}

impl SignInError {
    pub fn message(&self) -> String {
        match self {
            Self::Cancelled => "Sign-in cancelled.".into(),
            Self::TimedOut => "Sign-in timed out after 10 minutes. Try again, or choose Installed files only for this store if its sign-in page doesn't finish.".into(),
            Self::Invalid(why) => format!("Steam's sign-in answer was refused: {why}"),
            Self::Replayed => "Steam's sign-in answer was already used. Try again.".into(),
            Self::NotConfirmed => "Steam did not confirm the sign-in. Try again.".into(),
            Self::Fetch(e) => e.message_for("Steam"),
            Self::Window(why) => format!("The sign-in window could not open: {why}"),
        }
    }
}

pub fn new_nonce() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

#[derive(Clone, Debug, PartialEq)]
pub struct Expected {
    pub nonce: String,
    pub return_to: String,
    pub realm: String,
}

impl Expected {
    pub fn new(base: &str, nonce: String) -> Self {
        Self {
            return_to: format!("{base}{RETURN_PATH}?n={nonce}"),
            realm: format!("{base}/"),
            nonce,
        }
    }

    pub fn start_url(&self) -> Url {
        let mut url = Url::parse(OP_ENDPOINT).expect("valid OpenID endpoint");
        url.query_pairs_mut()
            .append_pair("openid.ns", NS)
            .append_pair("openid.mode", "checkid_setup")
            .append_pair("openid.return_to", &self.return_to)
            .append_pair("openid.realm", &self.realm)
            .append_pair("openid.identity", IDENTIFIER_SELECT)
            .append_pair("openid.claimed_id", IDENTIFIER_SELECT);
        url
    }

    pub fn carries_nonce(&self, url: &Url) -> bool {
        let mut values = url.query_pairs().filter(|(k, _)| k == "n").map(|(_, v)| v);
        matches!((values.next(), values.next()), (Some(n), None) if n == self.nonce.as_str())
    }

    pub fn is_return(&self, url: &Url) -> bool {
        let Ok(expected) = Url::parse(&self.return_to) else {
            return false;
        };
        url.scheme() == expected.scheme()
            && url.host_str() == expected.host_str()
            && url.port() == expected.port()
            && url.path() == expected.path()
            && url.username().is_empty()
            && url.password().is_none()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Assertion {
    pub steam_id: String,
    pub response_nonce: String,
    pub params: Vec<(String, String)>,
}

pub fn nonce_time_ms(nonce: &str) -> Option<i64> {
    let b = nonce.as_bytes();
    if b.len() < 20 || b.len() > 20 + 255 || !nonce.is_ascii() {
        return None;
    }
    for (i, c) in b[..20].iter().enumerate() {
        let ok = match i {
            4 | 7 => *c == b'-',
            10 => *c == b'T',
            13 | 16 => *c == b':',
            19 => *c == b'Z',
            _ => c.is_ascii_digit(),
        };
        if !ok {
            return None;
        }
    }
    let num = |from: usize, to: usize| nonce[from..to].parse::<i64>().ok();
    let (y, m, d) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (h, mi, s) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || h > 23 || mi > 59 || s > 60 {
        return None;
    }
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(((days * 24 + h) * 60 + mi) * 60_000 + s * 1000)
}

#[derive(Default, Debug)]
pub struct NonceCache {
    seen: HashMap<String, i64>,
}

impl NonceCache {
    const MAX: usize = 1024;

    pub fn insert(&mut self, nonce: &str, now: i64) -> bool {
        self.seen
            .retain(|_, at| now.saturating_sub(*at) <= 2 * NONCE_WINDOW_MS && *at <= now);
        if self.seen.contains_key(nonce) {
            return false;
        }
        if self.seen.len() >= Self::MAX {
            if let Some(oldest) = self
                .seen
                .iter()
                .min_by_key(|(_, at)| **at)
                .map(|(k, _)| k.clone())
            {
                self.seen.remove(&oldest);
            }
        }
        self.seen.insert(nonce.to_string(), now);
        true
    }
}

fn query_map(url: &Url) -> Result<BTreeMap<String, String>, SignInError> {
    let mut map = BTreeMap::new();
    for (key, value) in url.query_pairs() {
        if map.len() >= MAX_PARAMS || value.chars().count() > MAX_VALUE_CHARS {
            return Err(SignInError::Invalid("the answer is too large."));
        }
        if map.insert(key.into_owned(), value.into_owned()).is_some() {
            return Err(SignInError::Invalid("a field appears twice."));
        }
    }
    Ok(map)
}

pub fn check_response(
    url: &Url,
    expected: &Expected,
    now_ms: i64,
) -> Result<Assertion, SignInError> {
    if !expected.is_return(url) {
        return Err(SignInError::Invalid("it came back to the wrong address."));
    }
    let q = query_map(url)?;
    let get = |key: &str| q.get(key).map(String::as_str);
    if get("n") != Some(expected.nonce.as_str()) {
        return Err(SignInError::Invalid("it belongs to another sign-in."));
    }
    if get("openid.mode") == Some("cancel") {
        return Err(SignInError::Cancelled);
    }
    if get("openid.ns") != Some(NS) {
        return Err(SignInError::Invalid("it is not an OpenID 2.0 answer."));
    }
    if get("openid.mode") != Some("id_res") {
        return Err(SignInError::Invalid("it is not a sign-in confirmation."));
    }
    if get("openid.op_endpoint") != Some(OP_ENDPOINT) {
        return Err(SignInError::Invalid("it did not come from Steam."));
    }
    if get("openid.return_to") != Some(expected.return_to.as_str()) {
        return Err(SignInError::Invalid("its return address does not match."));
    }
    let claimed = get("openid.claimed_id").unwrap_or_default();
    if get("openid.identity") != Some(claimed) {
        return Err(SignInError::Invalid("its account fields do not match."));
    }
    let steam_id = CLAIMED_ID
        .captures(claimed)
        .map(|c| c[1].to_string())
        .ok_or(SignInError::Invalid("it does not name a Steam account."))?;
    let signed: Vec<&str> = get("openid.signed")
        .unwrap_or_default()
        .split(',')
        .collect();
    if MUST_SIGN.iter().any(|f| !signed.contains(f))
        || signed
            .iter()
            .any(|f| f.is_empty() || !q.contains_key(&format!("openid.{f}")))
    {
        return Err(SignInError::Invalid(
            "its signature does not cover the account.",
        ));
    }
    if get("openid.sig").is_none_or(str::is_empty)
        || get("openid.assoc_handle").is_none_or(str::is_empty)
    {
        return Err(SignInError::Invalid("it is not signed."));
    }
    let response_nonce = get("openid.response_nonce").unwrap_or_default();
    let at =
        nonce_time_ms(response_nonce).ok_or(SignInError::Invalid("its time is unreadable."))?;
    if (now_ms - at).abs() > NONCE_WINDOW_MS {
        return Err(SignInError::Invalid(
            "it is too old, or this PC's clock is wrong.",
        ));
    }
    Ok(Assertion {
        steam_id,
        response_nonce: response_nonce.to_string(),
        params: q
            .iter()
            .filter(|(k, _)| k.starts_with("openid."))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
    })
}

#[derive(Clone, Debug)]
pub struct Endpoint {
    url: Url,
    https_only: bool,
}

impl Endpoint {
    pub fn production() -> Self {
        Self {
            url: Url::parse(OP_ENDPOINT).expect("valid OpenID endpoint"),
            https_only: true,
        }
    }

    #[cfg(test)]
    pub fn local(base: &str) -> Self {
        Self {
            url: Url::parse(&format!("{base}/openid/login")).unwrap(),
            https_only: false,
        }
    }
}

pub async fn check_authentication(
    endpoint: &Endpoint,
    assertion: &Assertion,
) -> Result<(), SignInError> {
    if endpoint.https_only
        && (endpoint.url.scheme() != "https"
            || endpoint.url.host_str() != Some("steamcommunity.com"))
    {
        return Err(SignInError::Invalid("it can only be confirmed by Steam."));
    }
    let form: Vec<(&str, &str)> = assertion
        .params
        .iter()
        .map(|(k, v)| {
            if k == "openid.mode" {
                (k.as_str(), "check_authentication")
            } else {
                (k.as_str(), v.as_str())
            }
        })
        .collect();
    let http = reqwest::Client::builder()
        .timeout(TIMEOUT)
        .connect_timeout(CONNECT_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .https_only(endpoint.https_only)
        .user_agent(concat!("GameLobbies/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|_| SignInError::Fetch(FetchError::Network("the HTTP client could not start.")))?;
    let response = http
        .post(endpoint.url.clone())
        .form(&form)
        .send()
        .await
        .map_err(|e| SignInError::Fetch(network_error(&e)))?;
    let status = response.status().as_u16();
    if status != 200 {
        return Err(SignInError::Fetch(FetchError::Status(status)));
    }
    let body = read_capped_to(response, MAX_CHECK_BYTES)
        .await
        .map_err(SignInError::Fetch)?;
    let text = String::from_utf8(body).map_err(|_| SignInError::NotConfirmed)?;
    let mut valid = None;
    for line in text.lines() {
        if let Some((key, value)) = line.split_once(':') {
            if key == "is_valid" {
                if valid.is_some() {
                    return Err(SignInError::NotConfirmed);
                }
                valid = Some(value.trim_end_matches('\r') == "true");
            }
        }
    }
    if valid == Some(true) {
        Ok(())
    } else {
        Err(SignInError::NotConfirmed)
    }
}

pub async fn verify(
    endpoint: &Endpoint,
    url: &Url,
    expected: &Expected,
    now_ms: i64,
    seen: &std::sync::Mutex<NonceCache>,
) -> Result<String, SignInError> {
    let assertion = check_response(url, expected, now_ms)?;
    if !seen
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(&assertion.response_nonce, now_ms)
    {
        return Err(SignInError::Replayed);
    }
    check_authentication(endpoint, &assertion).await?;
    Ok(assertion.steam_id)
}

const MAX_REQUEST_HEAD: usize = 64 * 1024;
const HEAD_TIMEOUT: Duration = Duration::from_secs(3);
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_CONNECTIONS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReturnReply {
    Ignored,
    SignedIn,
    Failed,
    Unsaved,
}

pub const PAGE_OK: &str = "<!doctype html><html lang=en><meta charset=utf-8><title>GameLobbies</title><p>Signed in to Steam. You can close this tab and return to GameLobbies.</p></html>";
pub const PAGE_FAILED: &str = "<!doctype html><html lang=en><meta charset=utf-8><title>GameLobbies</title><p>Steam sign-in did not complete. Return to GameLobbies for details and try again.</p></html>";
pub const PAGE_UNSAVED: &str = "<!doctype html><html lang=en><meta charset=utf-8><title>GameLobbies</title><p>Return to GameLobbies. This sign-in was not saved there.</p></html>";
pub const PAGE_IGNORED: &str = "<!doctype html><html lang=en><meta charset=utf-8><title>GameLobbies</title><p>This link is not for the sign-in GameLobbies is waiting for.</p></html>";
pub const PAGE_BAD_REQUEST: &str = "<!doctype html><html lang=en><meta charset=utf-8><title>GameLobbies</title><p>Bad request.</p></html>";
pub const PAGE_TOO_LARGE: &str = "<!doctype html><html lang=en><meta charset=utf-8><title>GameLobbies</title><p>The request was too large. Return to GameLobbies and try again.</p></html>";
pub const PAGE_NOT_FOUND: &str = "<!doctype html><html lang=en><meta charset=utf-8><title>GameLobbies</title><p>Not found.</p></html>";

fn reply(status: &str, page: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Security-Policy: default-src 'none'\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nCache-Control: no-store\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{page}",
        page.len()
    )
}

enum Head {
    Complete(Vec<u8>),
    TooLarge,
    Closed,
}

async fn read_head(socket: &mut tokio::net::TcpStream) -> Head {
    use tokio::io::AsyncReadExt;
    let mut head = Vec::new();
    let mut buf = [0u8; 4096];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        match socket.read(&mut buf).await {
            Ok(0) | Err(_) => return Head::Closed,
            Ok(n) if head.len() + n > MAX_REQUEST_HEAD => return Head::TooLarge,
            Ok(n) => head.extend_from_slice(&buf[..n]),
        }
    }
    Head::Complete(head)
}

fn host_ok(head: &[u8], port: u16) -> bool {
    let Ok(text) = std::str::from_utf8(head) else {
        return false;
    };
    let expected = format!("127.0.0.1:{port}");
    let mut hosts = text.split("\r\n").skip(1).filter_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("host").then(|| value.trim())
    });
    matches!((hosts.next(), hosts.next()), (Some(host), None) if host == expected)
}

async fn respond<F, Fut>(head: Head, port: u16, on_return: &F) -> (String, bool)
where
    F: Fn(Url) -> Fut,
    Fut: std::future::Future<Output = ReturnReply>,
{
    let head = match head {
        Head::Complete(head) => head,
        Head::TooLarge => {
            return (
                reply("431 Request Header Fields Too Large", PAGE_TOO_LARGE),
                false,
            )
        }
        Head::Closed => return (String::new(), false),
    };
    if !host_ok(&head, port) {
        return (reply("400 Bad Request", PAGE_BAD_REQUEST), false);
    }
    let Some(url) = return_url(&head, port) else {
        return (reply("404 Not Found", PAGE_NOT_FOUND), false);
    };
    match on_return(url).await {
        ReturnReply::Ignored => (reply("400 Bad Request", PAGE_IGNORED), false),
        ReturnReply::SignedIn => (reply("200 OK", PAGE_OK), true),
        ReturnReply::Failed => (reply("200 OK", PAGE_FAILED), true),
        ReturnReply::Unsaved => (reply("200 OK", PAGE_UNSAVED), true),
    }
}

pub async fn serve_return<F, Fut>(listener: tokio::net::TcpListener, on_return: F)
where
    F: Fn(Url) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = ReturnReply> + Send,
{
    use tokio::io::AsyncWriteExt;
    let Ok(local) = listener.local_addr() else {
        return;
    };
    let port = local.port();
    let on_return = std::sync::Arc::new(on_return);
    let slots = std::sync::Arc::new(tokio::sync::Semaphore::new(MAX_CONNECTIONS));
    let stop = std::sync::Arc::new(tokio::sync::Notify::new());
    loop {
        let accepted = tokio::select! {
            _ = stop.notified() => return,
            accepted = listener.accept() => accepted,
        };
        let Ok((mut socket, peer)) = accepted else {
            return;
        };
        if !peer.ip().is_loopback() {
            continue;
        }
        let Ok(slot) = slots.clone().try_acquire_owned() else {
            continue;
        };
        let (on_return, stop) = (on_return.clone(), stop.clone());
        tokio::spawn(async move {
            let _slot = slot;
            let head = tokio::time::timeout(HEAD_TIMEOUT, read_head(&mut socket))
                .await
                .unwrap_or(Head::Closed);
            let (response, done) = respond(head, port, on_return.as_ref()).await;
            if !response.is_empty() {
                let _ = tokio::time::timeout(WRITE_TIMEOUT, async {
                    let _ = socket.write_all(response.as_bytes()).await;
                    let _ = socket.shutdown().await;
                })
                .await;
            }
            if done {
                stop.notify_one();
            }
        });
    }
}

fn return_url(head: &[u8], port: u16) -> Option<Url> {
    let text = std::str::from_utf8(head).ok()?;
    let line = text.lines().next()?;
    let mut parts = line.split(' ');
    let (method, target, version) = (parts.next()?, parts.next()?, parts.next()?);
    if method != "GET" || !version.starts_with("HTTP/1.") || parts.next().is_some() {
        return None;
    }
    if !target.starts_with(RETURN_PATH) || !target[RETURN_PATH.len()..].starts_with('?') {
        return None;
    }
    let url = Url::parse(&format!("http://127.0.0.1:{port}{target}")).ok()?;
    (url.path() == RETURN_PATH).then_some(url)
}

#[cfg(test)]
#[path = "steam_openid.tests.rs"]
mod tests;
