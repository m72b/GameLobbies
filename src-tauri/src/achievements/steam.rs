// Steam specific achievements: the three documented `ISteamUserStats` calls, how their answers are
// told apart (bad key, private profile, no achievements) and parsed.
// Steam only takes the key in the query string, so no URL, body, `reqwest` error text, log line or
// message ever contains it (or the SteamID): every error is a fixed sentence (`FetchError`). https
// only, no redirects, timeouts and a size cap. The global percentages call never gets a key.

use super::{Definition, Origin, Percents, Unlock};
use crate::accounts::http::{network_error, read_capped, read_capped_to, FetchError};
use serde_json::Value;
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

pub const HOST: &str = "api.steampowered.com";
const BASE_URL: &str = "https://api.steampowered.com/";
const TIMEOUT: Duration = Duration::from_secs(20);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_ERROR_BYTES: usize = 64 * 1024;
pub const MAX_ENTRIES: usize = 10_000;
const MAX_ID_CHARS: usize = 256;
const MAX_DESCRIPTION_CHARS: usize = 500;
const MAX_URL_CHARS: usize = 512;
const MIN_UNLOCK_SECONDS: i64 = 946_684_800;
const MAX_FUTURE_MS: i64 = 86_400_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    Schema,
    Player,
    Percents,
}

#[derive(Clone, Debug)]
pub struct Endpoint {
    base: url::Url,
    https_only: bool,
}

impl Endpoint {
    pub fn production() -> Self {
        Self {
            base: url::Url::parse(BASE_URL).expect("valid Steam API URL"),
            https_only: true,
        }
    }

    #[cfg(test)]
    pub fn local(base: &str) -> Self {
        Self {
            base: url::Url::parse(&format!("{base}/")).unwrap(),
            https_only: false,
        }
    }
}

#[derive(Debug)]
pub struct Api {
    client: reqwest::Client,
    endpoint: Endpoint,
    stats_dirs: Vec<PathBuf>,
}

impl Api {
    pub fn new(endpoint: Endpoint) -> Result<Self, FetchError> {
        if endpoint.https_only
            && (endpoint.base.scheme() != "https" || endpoint.base.host_str() != Some(HOST))
        {
            return Err(FetchError::Invalid(
                "requests may only go to api.steampowered.com.",
            ));
        }
        let client = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .connect_timeout(CONNECT_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .https_only(endpoint.https_only)
            .user_agent(concat!("GameLobbies/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|_| FetchError::Network("the HTTP client could not start."))?;
        let stats_dirs = if endpoint.https_only {
            crate::importers::steam::steam_client_dirs()
                .into_iter()
                .map(|dir| dir.join("appcache").join("stats"))
                .collect()
        } else {
            Vec::new()
        };
        Ok(Self {
            client,
            endpoint,
            stats_dirs,
        })
    }

    #[cfg(test)]
    pub fn with_stats_dir(mut self, dir: &std::path::Path) -> Self {
        self.stats_dirs = vec![dir.to_path_buf()];
        self
    }

    pub async fn local_progress(
        &self,
        steam_id: &str,
        app_id: &str,
        now_ms: i64,
    ) -> Option<(Origin, Vec<Unlock>)> {
        let (dirs, steam_id, app_id) = (
            self.stats_dirs.clone(),
            steam_id.to_string(),
            app_id.to_string(),
        );
        tokio::task::spawn_blocking(move || {
            super::steam_local::progress(&dirs, &steam_id, &app_id, now_ms)
        })
        .await
        .ok()
        .flatten()
    }

    async fn get(
        &self,
        call: Call,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<Option<Vec<u8>>, FetchError> {
        let url = self
            .endpoint
            .base
            .join(path)
            .map_err(|_| FetchError::Invalid("the request address is invalid."))?;
        let response = self
            .client
            .get(url)
            .query(query)
            .header(reqwest::header::ACCEPT, "application/json")
            .send()
            .await
            .map_err(|e| network_error(&e))?;
        let status = response.status().as_u16();
        if status == 200 {
            return read_capped(response).await.map(Some);
        }
        let body = read_capped_to(response, MAX_ERROR_BYTES)
            .await
            .unwrap_or_default();
        classify(call, status, &body).map(|()| None)
    }

    pub async fn definitions(
        &self,
        key: &str,
        app_id: &str,
    ) -> Result<Vec<Definition>, FetchError> {
        let body = self
            .get(
                Call::Schema,
                "ISteamUserStats/GetSchemaForGame/v2/",
                &[
                    ("key", key),
                    ("appid", app_id),
                    ("l", "english"),
                    ("format", "json"),
                ],
            )
            .await?;
        match body {
            Some(body) => parse_schema(&body),
            None => Ok(Vec::new()),
        }
    }

    pub async fn progress(
        &self,
        key: &str,
        steam_id: &str,
        app_id: &str,
        now_ms: i64,
    ) -> Result<Option<Vec<Unlock>>, FetchError> {
        let body = self
            .get(
                Call::Player,
                "ISteamUserStats/GetPlayerAchievements/v1/",
                &[
                    ("key", key),
                    ("steamid", steam_id),
                    ("appid", app_id),
                    ("l", "english"),
                    ("format", "json"),
                ],
            )
            .await?;
        match body {
            Some(body) => parse_player(&body, now_ms),
            None => Ok(None),
        }
    }

    pub async fn percents(&self, app_id: &str) -> Result<Percents, FetchError> {
        let body = self
            .get(
                Call::Percents,
                "ISteamUserStats/GetGlobalAchievementPercentagesForApp/v2/",
                &[("gameid", app_id), ("format", "json")],
            )
            .await?;
        match body {
            Some(body) => parse_percents(&body),
            None => Ok(Percents::new()),
        }
    }
}

pub fn classify(call: Call, status: u16, body: &[u8]) -> Result<(), FetchError> {
    match status {
        401 => return Err(FetchError::Rejected),
        429 => return Err(FetchError::RateLimited),
        400 | 403 => {}
        other => return Err(FetchError::Status(other)),
    }
    let text = String::from_utf8_lossy(body);
    if text.to_ascii_lowercase().contains("key=") {
        return Err(FetchError::Rejected);
    }
    let json: Option<Value> = serde_json::from_str(&text).ok();
    let error = json
        .as_ref()
        .and_then(|v| v.pointer("/playerstats/error"))
        .and_then(Value::as_str)
        .map(str::to_ascii_lowercase);
    if let Some(error) = error {
        if error.contains("not public") || error.contains("private") {
            return Err(FetchError::Private);
        }
        if error.contains("no stats") {
            return Ok(());
        }
    }
    let empty_object = json
        .as_ref()
        .and_then(Value::as_object)
        .is_some_and(|o| o.is_empty());
    if empty_object && matches!(call, Call::Schema | Call::Percents) {
        return Ok(());
    }
    Err(FetchError::Status(status))
}

fn invalid_json() -> FetchError {
    FetchError::Invalid("it is not the expected JSON.")
}

pub fn valid_api_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name.chars().count() <= MAX_ID_CHARS
        && !name.chars().any(char::is_control)
}

fn api_name(value: Option<&Value>) -> Option<String> {
    let name = value?.as_str()?;
    valid_api_name(name).then(|| name.to_string())
}

fn flag(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|n| n != 0.0),
        _ => false,
    }
}

pub fn clean_icon(raw: &str) -> Option<String> {
    if raw.chars().count() > MAX_URL_CHARS {
        return None;
    }
    let mut url = url::Url::parse(raw.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
    {
        return None;
    }
    let Some(url::Host::Domain(host)) = url.host() else {
        return None;
    };
    let allowed = matches!(
        host,
        "steamcdn-a.akamaihd.net" | "media.steampowered.com" | "cdn.akamai.steamstatic.com"
    ) || host
        .strip_suffix(".steamstatic.com")
        .is_some_and(|prefix| !prefix.is_empty());
    if !allowed {
        return None;
    }
    url.set_scheme("https").ok()?;
    url.set_fragment(None);
    Some(url.to_string())
}

pub fn parse_schema(body: &[u8]) -> Result<Vec<Definition>, FetchError> {
    let value: Value = serde_json::from_slice(body).map_err(|_| invalid_json())?;
    let game = value
        .get("game")
        .and_then(Value::as_object)
        .ok_or(FetchError::Invalid("the game data is missing."))?;
    let list = match game.get("availableGameStats") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Object(stats)) => match stats.get("achievements") {
            None | Some(Value::Null) => return Ok(Vec::new()),
            Some(Value::Array(list)) => list,
            Some(_) => return Err(FetchError::Invalid("the achievement list is malformed.")),
        },
        Some(_) => return Err(FetchError::Invalid("the game stats are malformed.")),
    };
    if list.len() > MAX_ENTRIES {
        return Err(FetchError::Invalid("it lists too many achievements."));
    }
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(list.len());
    for entry in list {
        let Some(id) = api_name(entry.get("name")) else {
            continue;
        };
        if !seen.insert(id.clone()) {
            continue;
        }
        let name = entry
            .get("displayName")
            .and_then(Value::as_str)
            .and_then(crate::accounts::http::clean_name)
            .unwrap_or_else(|| id.clone());
        let description = entry
            .get("description")
            .and_then(Value::as_str)
            .map(crate::validation::plain_text)
            .map(|d| d.chars().take(MAX_DESCRIPTION_CHARS).collect::<String>())
            .map(|d| d.trim().to_string())
            .filter(|d| !d.is_empty());
        let icon = |field: &str| {
            entry
                .get(field)
                .and_then(Value::as_str)
                .and_then(clean_icon)
        };
        out.push(Definition {
            id,
            name,
            description,
            hidden: flag(entry.get("hidden")),
            icon: icon("icon"),
            icon_locked: icon("icongray"),
        });
    }
    Ok(out)
}

pub fn parse_player(body: &[u8], now_ms: i64) -> Result<Option<Vec<Unlock>>, FetchError> {
    let value: Value = serde_json::from_slice(body).map_err(|_| invalid_json())?;
    let stats = value
        .get("playerstats")
        .and_then(Value::as_object)
        .ok_or(FetchError::Invalid("the player data is missing."))?;
    if stats.get("success").and_then(Value::as_bool) == Some(false) {
        let error = stats
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_ascii_lowercase();
        return if error.contains("not public") || error.contains("private") {
            Err(FetchError::Private)
        } else if error.contains("no stats") {
            Ok(None)
        } else {
            Err(FetchError::Invalid("it reports a failure."))
        };
    }
    let list = match stats.get("achievements") {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Array(list)) if list.is_empty() => return Ok(None),
        Some(Value::Array(list)) => list,
        Some(_) => return Err(FetchError::Invalid("the achievement list is malformed.")),
    };
    if list.len() > MAX_ENTRIES {
        return Err(FetchError::Invalid("it lists too many achievements."));
    }
    let mut out: Vec<Unlock> = Vec::new();
    let mut index: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for entry in list {
        let Some(id) = api_name(entry.get("apiname")) else {
            continue;
        };
        if !flag(entry.get("achieved")) {
            continue;
        }
        let at = entry
            .get("unlocktime")
            .and_then(Value::as_i64)
            .filter(|s| *s >= MIN_UNLOCK_SECONDS)
            .and_then(|s| s.checked_mul(1000))
            .filter(|ms| *ms <= now_ms.saturating_add(MAX_FUTURE_MS));
        match index.get(&id) {
            Some(&i) => {
                out[i].at = match (out[i].at, at) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (a, b) => a.or(b),
                };
            }
            None => {
                index.insert(id.clone(), out.len());
                out.push(Unlock { id, at });
            }
        }
    }
    Ok(Some(out))
}

pub fn parse_percents(body: &[u8]) -> Result<Percents, FetchError> {
    let value: Value = serde_json::from_slice(body).map_err(|_| invalid_json())?;
    let block = value
        .get("achievementpercentages")
        .and_then(Value::as_object)
        .ok_or(FetchError::Invalid("the percentages are missing."))?;
    let list = match block.get("achievements") {
        None | Some(Value::Null) => return Ok(Percents::new()),
        Some(Value::Array(list)) => list,
        Some(_) => return Err(FetchError::Invalid("the percentage list is malformed.")),
    };
    if list.len() > MAX_ENTRIES {
        return Err(FetchError::Invalid("it lists too many achievements."));
    }
    let mut out = Percents::new();
    for entry in list {
        let Some(id) = api_name(entry.get("name")) else {
            continue;
        };
        let percent = match entry.get("percent") {
            Some(Value::String(s)) => s.trim().parse::<f64>().ok(),
            Some(Value::Number(n)) => n.as_f64(),
            _ => None,
        };
        if let Some(p) = percent.filter(|p| p.is_finite() && (0.0..=100.0).contains(p)) {
            out.entry(id).or_insert(p);
        }
    }
    Ok(out)
}

#[cfg(test)]
#[path = "steam.tests.rs"]
mod tests;
