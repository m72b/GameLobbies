// The Wikimedia API client: exact host allow list, https only, redirects only between allowed
// hosts (each hop checked, at most two), timeouts, a response size cap (also after gzip
// decoding), content-type checks, serial requests spaced [`SPACING`] apart, `maxlag=5` on
// every Action API call, and `Retry-After` / backoff on 429, 503 and maxlag answers. Images
// are never fetched here; they go through the cover cache (`crate::covercache`).

use std::fmt;
use std::io::Read;
use std::time::{Duration, Instant};

pub const API_HOSTS: [&str; 4] = [
    "www.wikidata.org",
    "query.wikidata.org",
    "en.wikipedia.org",
    "commons.wikimedia.org",
];
pub const USER_AGENT: &str = concat!(
    "GameLobbies/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/",
    github_repo!(),
    ")"
);
pub const SPACING: Duration = Duration::from_millis(300);
const TIMEOUT: Duration = Duration::from_secs(20);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
pub const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;
const MAX_REDIRECTS: usize = 2;
const RETRY_DELAYS: [Duration; 2] = [Duration::from_secs(5), Duration::from_secs(20)];
const MAX_WAIT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq)]
pub enum WikiError {
    NotAllowed,
    RateLimited,
    Http(u16),
    Network(String),
    Invalid(&'static str),
    Api(String),
}

impl fmt::Display for WikiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAllowed => f.write_str("Wikimedia request to a host that is not allowed."),
            Self::RateLimited => {
                f.write_str("Wikimedia is busy or limiting requests right now; try again later.")
            }
            Self::Http(code) => write!(f, "Wikimedia returned HTTP {code}."),
            Self::Network(msg) => write!(f, "Could not reach Wikimedia: {msg}"),
            Self::Invalid(msg) => write!(f, "Wikimedia returned an unexpected response: {msg}"),
            Self::Api(code) => write!(f, "Wikimedia refused the request ({code})."),
        }
    }
}

impl std::error::Error for WikiError {}

impl WikiError {
    pub fn is_outage(&self) -> bool {
        matches!(self, Self::Network(_) | Self::Http(500..=599))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    Wikidata,
    Sparql,
    Wikipedia,
    Commons,
}

#[derive(Clone, Debug)]
pub struct Endpoints {
    wikidata: url::Url,
    sparql: url::Url,
    wikipedia: url::Url,
    commons: url::Url,
    https_only: bool,
    hosts: Vec<String>,
    spacing: Duration,
    retry_delays: Vec<Duration>,
    max_wait: Duration,
}

impl Endpoints {
    pub fn production() -> Self {
        let url = |s: &str| url::Url::parse(s).expect("valid endpoint");
        Self {
            wikidata: url("https://www.wikidata.org/w/api.php"),
            sparql: url("https://query.wikidata.org/sparql"),
            wikipedia: url("https://en.wikipedia.org/w/api.php"),
            commons: url("https://commons.wikimedia.org/w/api.php"),
            https_only: true,
            hosts: API_HOSTS.iter().map(|h| h.to_string()).collect(),
            spacing: SPACING,
            retry_delays: RETRY_DELAYS.to_vec(),
            max_wait: MAX_WAIT,
        }
    }

    #[cfg(test)]
    pub fn local(base: &str) -> Self {
        let url = |p: &str| url::Url::parse(&format!("{base}/{p}")).unwrap();
        Self {
            wikidata: url("wikidata"),
            sparql: url("sparql"),
            wikipedia: url("wikipedia"),
            commons: url("commons"),
            https_only: false,
            hosts: vec!["127.0.0.1".into()],
            spacing: Duration::from_millis(1),
            retry_delays: vec![Duration::from_millis(5), Duration::from_millis(5)],
            max_wait: Duration::from_millis(20),
        }
    }

    fn base(&self, service: Service) -> &url::Url {
        match service {
            Service::Wikidata => &self.wikidata,
            Service::Sparql => &self.sparql,
            Service::Wikipedia => &self.wikipedia,
            Service::Commons => &self.commons,
        }
    }

    pub fn allows(&self, url: &url::Url) -> bool {
        allowed(url, &self.hosts, self.https_only)
    }
}

fn allowed(url: &url::Url, hosts: &[String], https_only: bool) -> bool {
    let scheme_ok = url.scheme() == "https" || (!https_only && url.scheme() == "http");
    scheme_ok
        && url.username().is_empty()
        && url.password().is_none()
        && (!https_only || url.port().is_none())
        && url
            .host_str()
            .is_some_and(|h| hosts.iter().any(|a| a.eq_ignore_ascii_case(h)))
}

#[derive(Default)]
pub struct Limiter {
    next: tokio::sync::Mutex<Option<Instant>>,
    turn: tokio::sync::Mutex<()>,
}

impl Limiter {
    pub async fn turn(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.turn.lock().await
    }

    pub async fn wait(&self, spacing: Duration) {
        let mut next = self.next.lock().await;
        if let Some(at) = *next {
            let now = Instant::now();
            if at > now {
                tokio::time::sleep(at - now).await;
            }
        }
        *next = Some(Instant::now() + spacing);
    }

    async fn push_back(&self, by: Duration) {
        let mut next = self.next.lock().await;
        let at = Instant::now() + by;
        if next.is_none_or(|n| n < at) {
            *next = Some(at);
        }
    }
}

pub struct Api<'a> {
    http: reqwest::Client,
    endpoints: Endpoints,
    limiter: &'a Limiter,
}

fn retry_after(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    headers
        .get(reqwest::header::RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()
        .map(Duration::from_secs)
}

pub fn gunzip_capped(bytes: &[u8], max: usize) -> Result<Vec<u8>, WikiError> {
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(bytes)
        .take(max as u64 + 1)
        .read_to_end(&mut out)
        .map_err(|_| WikiError::Invalid("the compressed response is damaged."))?;
    if out.len() > max {
        return Err(WikiError::Invalid("the response is too large."));
    }
    Ok(out)
}

async fn read_capped(mut response: reqwest::Response) -> Result<String, WikiError> {
    if response
        .content_length()
        .is_some_and(|len| len as usize > MAX_RESPONSE_BYTES)
    {
        return Err(WikiError::Invalid("the response is too large."));
    }
    let gzip = response
        .headers()
        .get(reqwest::header::CONTENT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("gzip"));
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| WikiError::Network(e.without_url().to_string()))?
    {
        if body.len() + chunk.len() > MAX_RESPONSE_BYTES {
            return Err(WikiError::Invalid("the response is too large."));
        }
        body.extend_from_slice(&chunk);
    }
    if gzip {
        body = gunzip_capped(&body, MAX_RESPONSE_BYTES)?;
    }
    String::from_utf8(body).map_err(|_| WikiError::Invalid("the response is not text."))
}

fn content_type_ok(response: &reqwest::Response, service: Service) -> bool {
    let value = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let essence = value
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_string();
    match service {
        Service::Sparql => {
            essence == "application/sparql-results+json" || essence == "application/json"
        }
        _ => essence == "application/json",
    }
}

fn is_maxlag(body: &str) -> bool {
    body.len() < 4096
        && serde_json::from_str::<serde_json::Value>(body).is_ok_and(|v| {
            v.get("error")
                .and_then(|e| e.get("code"))
                .and_then(serde_json::Value::as_str)
                == Some("maxlag")
        })
}

pub fn build_client(endpoints: &Endpoints) -> Result<reqwest::Client, WikiError> {
    let hosts = endpoints.hosts.clone();
    let https_only = endpoints.https_only;
    reqwest::Client::builder()
        .timeout(TIMEOUT)
        .connect_timeout(CONNECT_TIMEOUT)
        .redirect(reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() > MAX_REDIRECTS {
                attempt.error("too many redirects")
            } else if allowed(attempt.url(), &hosts, https_only) {
                attempt.follow()
            } else {
                attempt.error("redirect to a host that is not allowed")
            }
        }))
        .https_only(endpoints.https_only)
        .user_agent(USER_AGENT)
        .build()
        .map_err(|e| WikiError::Network(e.without_url().to_string()))
}

impl<'a> Api<'a> {
    #[cfg(test)]
    pub fn new(endpoints: Endpoints, limiter: &'a Limiter) -> Result<Self, WikiError> {
        let http = build_client(&endpoints)?;
        Self::with_client(endpoints, limiter, http)
    }

    pub fn with_client(
        endpoints: Endpoints,
        limiter: &'a Limiter,
        http: reqwest::Client,
    ) -> Result<Self, WikiError> {
        for service in [
            Service::Wikidata,
            Service::Sparql,
            Service::Wikipedia,
            Service::Commons,
        ] {
            if !endpoints.allows(endpoints.base(service)) {
                return Err(WikiError::NotAllowed);
            }
        }
        Ok(Self {
            http,
            endpoints,
            limiter,
        })
    }

    pub fn url(&self, service: Service, params: &[(&str, &str)]) -> url::Url {
        let mut url = self.endpoints.base(service).clone();
        {
            let mut query = url.query_pairs_mut();
            for (k, v) in params {
                query.append_pair(k, v);
            }
            if service == Service::Sparql {
                query.append_pair("format", "json");
            } else {
                query.append_pair("format", "json");
                query.append_pair("formatversion", "2");
                query.append_pair("maxlag", "5");
            }
        }
        url
    }

    pub async fn get(
        &self,
        service: Service,
        params: &[(&str, &str)],
    ) -> Result<String, WikiError> {
        let url = self.url(service, params);
        if !self.endpoints.allows(&url) {
            return Err(WikiError::NotAllowed);
        }
        let accept = if service == Service::Sparql {
            "application/sparql-results+json"
        } else {
            "application/json"
        };
        let mut delays = self.endpoints.retry_delays.iter();
        let _turn = self.limiter.turn().await;
        loop {
            self.limiter.wait(self.endpoints.spacing).await;
            let response = self
                .http
                .get(url.clone())
                .header(reqwest::header::ACCEPT, accept)
                .header(reqwest::header::ACCEPT_ENCODING, "gzip")
                .send()
                .await
                .map_err(|e| {
                    if e.is_redirect() {
                        WikiError::NotAllowed
                    } else {
                        WikiError::Network(e.without_url().to_string())
                    }
                })?;
            if !self.endpoints.allows(response.url()) {
                return Err(WikiError::NotAllowed);
            }
            let status = response.status().as_u16();
            let wait = retry_after(response.headers());
            let limited = match status {
                200 => {
                    if !content_type_ok(&response, service) {
                        return Err(WikiError::Invalid("unexpected content type."));
                    }
                    let body = read_capped(response).await?;
                    if service == Service::Sparql || !is_maxlag(&body) {
                        return Ok(body);
                    }
                    true
                }
                429 | 503 => true,
                code => return Err(WikiError::Http(code)),
            };
            debug_assert!(limited);
            let Some(default) = delays.next() else {
                return Err(WikiError::RateLimited);
            };
            let wait = wait.unwrap_or(*default);
            if wait > self.endpoints.max_wait {
                return Err(WikiError::RateLimited);
            }
            self.limiter.push_back(wait).await;
        }
    }
}

#[cfg(test)]
#[path = "http.tests.rs"]
pub mod tests;
