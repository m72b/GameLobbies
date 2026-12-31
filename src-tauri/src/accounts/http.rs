// Shared pieces for talking to store web services: fixed-text errors, size-capped bodies and
// title cleaning. Moved here unchanged from `steam_owned`, which still uses them the same way.
//
// Errors never carry a response body, a URL or `reqwest`'s own error text (it can contain the
// request URL, and with it a key or a code).
// Largest response body read by default. A large Steam library is about 150 bytes per game;
// this allows far more than any real account.

pub const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_NAME_CHARS: usize = 200;

#[derive(Debug, Clone, PartialEq)]
pub enum FetchError {
    Rejected,
    Private,
    RateLimited,
    Network(&'static str),
    Status(u16),
    Invalid(&'static str),
}

impl FetchError {
    pub fn message_for(&self, service: &str) -> String {
        match self {
            Self::Rejected => format!("{service} did not accept the saved credentials."),
            Self::Private => format!("{service} did not share the list of games."),
            Self::RateLimited => {
                format!("{service} is limiting requests. GameLobbies tries again later.")
            }
            Self::Network(what) => format!("Could not reach {service}: {what}"),
            Self::Status(code) => {
                format!("{service} returned an error (HTTP {code}). GameLobbies tries again later.")
            }
            Self::Invalid(what) => format!("{service} returned an unreadable response: {what}"),
        }
    }

    pub fn needs_new_credentials(&self) -> bool {
        matches!(self, Self::Rejected)
    }
}

pub fn network_error(e: &reqwest::Error) -> FetchError {
    FetchError::Network(if e.is_timeout() {
        "the request timed out."
    } else if e.is_connect() {
        "no connection. Check that this PC is online."
    } else {
        "the connection failed."
    })
}

pub async fn read_capped(response: reqwest::Response) -> Result<Vec<u8>, FetchError> {
    read_capped_to(response, MAX_RESPONSE_BYTES).await
}

pub async fn read_capped_to(
    mut response: reqwest::Response,
    max: usize,
) -> Result<Vec<u8>, FetchError> {
    if response
        .content_length()
        .is_some_and(|len| len as usize > max)
    {
        return Err(FetchError::Invalid("the response is too large."));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| network_error(&e))? {
        if body.len() + chunk.len() > max {
            return Err(FetchError::Invalid("the response is too large."));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

pub fn display_name(raw: &str) -> Option<String> {
    let name = clean_name(raw)?;
    (name.chars().count() <= 64 && !name.contains(['<', '>', '"', '\\'])).then_some(name)
}

pub fn clean_name(raw: &str) -> Option<String> {
    let text = crate::validation::plain_text(raw);
    let text: String = text.chars().take(MAX_NAME_CHARS).collect();
    let text = text.trim().to_string();
    (!text.is_empty()).then_some(text)
}

pub const MAX_PAGES: usize = 200;
pub const MAX_GAMES: usize = 50_000;
pub const MAX_REDIRECTS: usize = 3;
pub const PACING: std::time::Duration = std::time::Duration::from_millis(300);
const STORE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);
const STORE_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

pub struct StoreHttp {
    client: reqwest::Client,
    hosts: &'static [&'static str],
    https_only: bool,
    jar: std::sync::Mutex<super::cookies::CookieJar>,
    user_agent: String,
    pacing: std::time::Duration,
    last: tokio::sync::Mutex<Option<std::time::Instant>>,
    retry_after: std::sync::Mutex<Option<u64>>,
    bearer: Option<String>,
}

impl std::fmt::Debug for StoreHttp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "StoreHttp({:?}, secrets hidden)", self.hosts)
    }
}

impl StoreHttp {
    pub fn with_bearer(mut self, token: &str) -> Self {
        self.bearer = Some(token.to_string());
        self
    }

    pub fn new(
        hosts: &'static [&'static str],
        jar: super::cookies::CookieJar,
        user_agent: &str,
    ) -> Result<Self, FetchError> {
        Self::build(hosts, jar, user_agent, true, PACING)
    }

    #[cfg(test)]
    pub fn local(jar: super::cookies::CookieJar) -> Self {
        Self::build(
            &["127.0.0.1"],
            jar,
            "test-agent",
            false,
            std::time::Duration::ZERO,
        )
        .unwrap()
    }

    fn build(
        hosts: &'static [&'static str],
        jar: super::cookies::CookieJar,
        user_agent: &str,
        https_only: bool,
        pacing: std::time::Duration,
    ) -> Result<Self, FetchError> {
        let client = reqwest::Client::builder()
            .timeout(STORE_TIMEOUT)
            .connect_timeout(STORE_CONNECT_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .https_only(https_only)
            .build()
            .map_err(|_| FetchError::Network("the HTTP client could not start."))?;
        Ok(Self {
            client,
            hosts,
            https_only,
            jar: std::sync::Mutex::new(jar),
            user_agent: super::session::clean_user_agent(user_agent),
            pacing,
            last: tokio::sync::Mutex::new(None),
            retry_after: std::sync::Mutex::new(None),
            bearer: None,
        })
    }

    pub fn url_ok(&self, url: &url::Url) -> bool {
        let host = url.host_str().unwrap_or_default();
        let listed = self.hosts.contains(&host);
        if self.https_only {
            url.scheme() == "https"
                && url.port().is_none()
                && url.username().is_empty()
                && url.password().is_none()
                && matches!(url.host(), Some(url::Host::Domain(_)))
                && listed
        } else {
            matches!(url.scheme(), "http" | "https") && url.username().is_empty() && listed
        }
    }

    pub fn cookies(&self) -> super::cookies::CookieJar {
        super::lock(&self.jar).clone()
    }

    pub fn user_agent(&self) -> &str {
        &self.user_agent
    }

    pub fn retry_after(&self) -> Option<u64> {
        *super::lock(&self.retry_after)
    }

    async fn pace(&self) {
        let mut last = self.last.lock().await;
        if let Some(at) = *last {
            let since = at.elapsed();
            if since < self.pacing {
                tokio::time::sleep(self.pacing - since).await;
            }
        }
        *last = Some(std::time::Instant::now());
    }

    pub async fn get(&self, url: url::Url) -> Result<Vec<u8>, FetchError> {
        self.get_with(url, &[]).await
    }

    pub async fn get_with(
        &self,
        url: url::Url,
        headers: &[(&'static str, &'static str)],
    ) -> Result<Vec<u8>, FetchError> {
        let mut url = url;
        for _ in 0..=MAX_REDIRECTS {
            if !self.url_ok(&url) {
                return Err(FetchError::Invalid(
                    "a request would have left the store's servers.",
                ));
            }
            self.pace().await;
            let now_s = crate::types::now_ms() / 1000;
            let mut request = self
                .client
                .get(url.clone())
                .header(reqwest::header::USER_AGENT, &self.user_agent)
                .header(
                    reqwest::header::ACCEPT,
                    "application/json, text/html;q=0.9, */*;q=0.5",
                );
            for (name, value) in headers {
                request = request.header(*name, *value);
            }
            if let Some(cookie) = super::lock(&self.jar).header_for(&url, now_s) {
                request = request.header(reqwest::header::COOKIE, cookie);
            }
            if let Some(token) = &self.bearer {
                request = request.bearer_auth(token);
            }
            let response = request.send().await.map_err(|e| network_error(&e))?;
            {
                let mut jar = super::lock(&self.jar);
                for header in response.headers().get_all(reqwest::header::SET_COOKIE) {
                    if let Ok(text) = header.to_str() {
                        jar.absorb(&url, text, now_s);
                    }
                }
            }
            let status = response.status().as_u16();
            match status {
                200 => return read_capped(response).await,
                301 | 302 | 303 | 307 | 308 => {
                    let next = response
                        .headers()
                        .get(reqwest::header::LOCATION)
                        .and_then(|v| v.to_str().ok())
                        .and_then(|loc| url.join(loc).ok())
                        .ok_or(FetchError::Invalid("a redirect had no usable address."))?;
                    let path = next.path().to_ascii_lowercase();
                    if !self.url_ok(&next) || path.contains("login") || path.contains("signin") {
                        return Err(FetchError::Rejected);
                    }
                    url = next;
                }
                401 | 403 => return Err(FetchError::Rejected),
                429 => {
                    let wait = response
                        .headers()
                        .get(reqwest::header::RETRY_AFTER)
                        .and_then(|v| v.to_str().ok())
                        .and_then(|v| v.trim().parse::<u64>().ok());
                    *super::lock(&self.retry_after) = wait;
                    return Err(FetchError::RateLimited);
                }
                _ => return Err(FetchError::Status(status)),
            }
        }
        Err(FetchError::Invalid("the store redirected too often."))
    }
}

#[cfg(test)]
#[path = "http.tests.rs"]
pub(crate) mod tests;
