// Cookie jar of a cookie-based store account (Battle.net): only the store's own domains, a strict
// subset of RFC 6265, sealed with DPAPI after every sync.
// Cookie values never reach the renderer, a log or an error message (`Debug` hides them).

use serde::{Deserialize, Serialize};
use url::Url;

pub const MAX_COOKIES: usize = 200;
const MAX_NAME: usize = 256;
const MAX_VALUE: usize = 4096;

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StoredCookie {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub host_only: bool,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
    pub expires: Option<i64>,
}

impl std::fmt::Debug for StoredCookie {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Cookie({} for {}, value hidden)", self.name, self.domain)
    }
}

fn name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+.^_`|~-".contains(&b))
}

fn value_ok(value: &str) -> bool {
    value.len() <= MAX_VALUE
        && value
            .bytes()
            .all(|b| (0x21..0x7f).contains(&b) && !b";,\\\"".contains(&b))
}

pub fn domain_allowed(domain: &str, allowed: &[&str]) -> bool {
    super::signin::host_allowed(domain, allowed)
}

fn domain_matches(host: &str, domain: &str, host_only: bool) -> bool {
    host == domain || (!host_only && host.ends_with(&format!(".{domain}")))
}

fn path_matches(request: &str, cookie: &str) -> bool {
    request == cookie
        || (request.starts_with(cookie)
            && (cookie.ends_with('/') || request[cookie.len()..].starts_with('/')))
}

impl StoredCookie {
    #[allow(clippy::too_many_arguments)]
    pub fn from_webview(
        name: &str,
        value: &str,
        domain: &str,
        path: &str,
        secure: bool,
        http_only: bool,
        expires: Option<i64>,
        allowed: &[&str],
    ) -> Option<Self> {
        let host_only = !domain.starts_with('.');
        let domain = domain.trim_start_matches('.').to_ascii_lowercase();
        let cookie = Self {
            name: name.to_string(),
            value: value.to_string(),
            domain,
            host_only,
            path: if path.starts_with('/') {
                path.to_string()
            } else {
                "/".into()
            },
            secure,
            http_only,
            expires,
        };
        cookie.valid(allowed).then_some(cookie)
    }

    fn valid(&self, allowed: &[&str]) -> bool {
        name_ok(&self.name)
            && !self.name.eq_ignore_ascii_case("npsso")
            && value_ok(&self.value)
            && self.path.len() <= 1024
            && self.path.bytes().all(|b| (0x21..0x7f).contains(&b))
            && domain_allowed(&self.domain, allowed)
    }

    fn expired(&self, now_s: i64) -> bool {
        self.expires.is_some_and(|at| at <= now_s)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CookieJar {
    allowed: &'static [&'static str],
    cookies: Vec<StoredCookie>,
}

impl CookieJar {
    pub fn new(allowed: &'static [&'static str], cookies: Vec<StoredCookie>) -> Self {
        let mut jar = Self {
            allowed,
            cookies: Vec::new(),
        };
        for cookie in cookies {
            if cookie.valid(allowed) {
                jar.put(cookie, i64::MIN);
            }
        }
        jar
    }

    pub fn cookies(&self) -> &[StoredCookie] {
        &self.cookies
    }

    fn put(&mut self, cookie: StoredCookie, now_s: i64) {
        self.cookies.retain(|c| {
            !(c.name == cookie.name && c.domain == cookie.domain && c.path == cookie.path)
        });
        if self.cookies.len() >= MAX_COOKIES {
            self.cookies.retain(|c| !c.expired(now_s));
        }
        if self.cookies.len() >= MAX_COOKIES {
            if let Some(oldest) = self.cookies.iter().position(|c| c.expires.is_none()) {
                self.cookies.remove(oldest);
            }
        }
        if self.cookies.len() < MAX_COOKIES {
            self.cookies.push(cookie);
        }
    }

    pub fn header_for(&self, url: &Url, now_s: i64) -> Option<String> {
        let host = url.host_str()?.to_ascii_lowercase();
        let https = url.scheme() == "https";
        let pairs: Vec<String> = self
            .cookies
            .iter()
            .filter(|c| {
                !c.expired(now_s)
                    && (https || !c.secure)
                    && domain_matches(&host, &c.domain, c.host_only)
                    && path_matches(url.path(), &c.path)
            })
            .map(|c| format!("{}={}", c.name, c.value))
            .collect();
        (!pairs.is_empty()).then(|| pairs.join("; "))
    }

    pub fn absorb(&mut self, url: &Url, header: &str, now_s: i64) {
        let Some(host) = url.host_str().map(str::to_ascii_lowercase) else {
            return;
        };
        let mut parts = header.split(';');
        let Some((name, value)) = parts.next().and_then(|p| p.split_once('=')) else {
            return;
        };
        let (name, value) = (name.trim(), value.trim().trim_matches('"'));
        let mut domain = None;
        let mut path = None;
        let mut expires = None;
        let mut max_age = None;
        let (mut secure, mut http_only) = (false, false);
        for attribute in parts {
            let (key, val) = match attribute.split_once('=') {
                Some((k, v)) => (k.trim(), v.trim()),
                None => (attribute.trim(), ""),
            };
            match key.to_ascii_lowercase().as_str() {
                "domain" if !val.is_empty() => {
                    domain = Some(val.trim_start_matches('.').to_ascii_lowercase())
                }
                "path" if val.starts_with('/') => path = Some(val.to_string()),
                "max-age" => max_age = val.parse::<i64>().ok(),
                "expires" => expires = http_date(val),
                "secure" => secure = true,
                "httponly" => http_only = true,
                _ => {}
            }
        }
        let host_only = domain.is_none();
        let domain = domain.unwrap_or_else(|| host.clone());
        if !domain_matches(&host, &domain, false) {
            return;
        }
        let expires = match max_age {
            Some(seconds) => Some(now_s.saturating_add(seconds)),
            None => expires,
        };
        let default_path = match url.path().rfind('/') {
            Some(0) | None => "/".to_string(),
            Some(at) => url.path()[..at].to_string(),
        };
        let cookie = StoredCookie {
            name: name.to_string(),
            value: value.to_string(),
            domain,
            host_only,
            path: path.unwrap_or(default_path),
            secure,
            http_only,
            expires,
        };
        if !cookie.valid(self.allowed) {
            return;
        }
        if cookie.expired(now_s) {
            self.cookies.retain(|c| {
                !(c.name == cookie.name && c.domain == cookie.domain && c.path == cookie.path)
            });
            return;
        }
        self.put(cookie, now_s);
    }
}

pub fn merge(lists: Vec<Vec<StoredCookie>>) -> Vec<StoredCookie> {
    let mut out: Vec<StoredCookie> = Vec::new();
    for cookie in lists.into_iter().flatten() {
        if !out
            .iter()
            .any(|c| c.name == cookie.name && c.domain == cookie.domain && c.path == cookie.path)
        {
            out.push(cookie);
        }
    }
    out
}

fn http_date(text: &str) -> Option<i64> {
    let text = text.split_once(',').map_or(text, |(_, rest)| rest).trim();
    let parts: Vec<&str> = text.split([' ', '-']).filter(|p| !p.is_empty()).collect();
    let [day, month, year, time, zone] = parts.as_slice() else {
        return None;
    };
    if !zone.eq_ignore_ascii_case("GMT") && !zone.eq_ignore_ascii_case("UTC") {
        return None;
    }
    let month = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ]
    .iter()
    .position(|m| month.eq_ignore_ascii_case(m))? as i64
        + 1;
    let mut year: i64 = year.parse().ok()?;
    if year < 100 {
        year += if year < 70 { 2000 } else { 1900 };
    }
    let day: i64 = day.parse().ok()?;
    let clock: Vec<i64> = time
        .split(':')
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
    let [h, m, s] = clock.as_slice() else {
        return None;
    };
    let stamp = format!("{year:04}-{month:02}-{day:02}T{h:02}:{m:02}:{s:02}Z");
    super::steam_openid::nonce_time_ms(&stamp).map(|ms| ms / 1000)
}

#[cfg(test)]
#[path = "cookies.tests.rs"]
mod tests;
