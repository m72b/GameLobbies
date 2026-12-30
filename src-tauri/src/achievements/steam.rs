//! Everything Steam specific about achievements: the three documented `ISteamUserStats` Web API
//! calls, how their answers are told apart (a bad key, a private profile, a game without
//! achievements) and how they are parsed. The provider neutral part (cache, freshness, views,
//! commands) lives in the parent module and only sees [`Definition`], [`Unlock`] and
//! [`Percents`].
//!
//! - `GetSchemaForGame/v2` (key): names, descriptions, icons, hidden flags.
//! - `GetPlayerAchievements/v1` (key and SteamID64): unlocked flags and unlock times.
//! - `GetGlobalAchievementPercentagesForApp/v2` (no key, and none is ever sent): how many
//!   players unlocked each one.
//!
//! Requests go to `api.steampowered.com` over https only, without redirects, with timeouts and
//! a response size cap, like the owned-games import. Steam only takes the key in the query
//! string, so no URL, response body, `reqwest` error text, log line or message ever contains it
//! (or the SteamID): every error is a fixed sentence ([`FetchError`]).
//!
//! Steam answers many "no" cases with an HTTP error, so a failure is classified by its body as
//! well as its status ([`classify`]).

use super::{Definition, Origin, Percents, Unlock};
use crate::accounts::http::{network_error, read_capped, read_capped_to, FetchError};
use serde_json::Value;
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

/// The only host these calls go to in production.
pub const HOST: &str = "api.steampowered.com";
const BASE_URL: &str = "https://api.steampowered.com/";
const TIMEOUT: Duration = Duration::from_secs(20);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// An error answer is only read to tell what kind it is.
const MAX_ERROR_BYTES: usize = 64 * 1024;
/// More definitions (or player entries) than this is not a real game.
pub const MAX_ENTRIES: usize = 10_000;
const MAX_ID_CHARS: usize = 256;
const MAX_DESCRIPTION_CHARS: usize = 500;
const MAX_URL_CHARS: usize = 512;
/// 2000-01-01 in unix seconds: an earlier `unlocktime` is not an unlock time.
const MIN_UNLOCK_SECONDS: i64 = 946_684_800;
/// An unlock time further ahead than this (a day) is not believable.
const MAX_FUTURE_MS: i64 = 86_400_000;

/// Which call an answer belongs to (a few classifications depend on it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    Schema,
    Player,
    Percents,
}

/// Where the requests go. Production is fixed to [`HOST`] over https; tests use a local server.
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

/// The HTTP client of one refresh.
#[derive(Debug)]
pub struct Api {
    client: reqwest::Client,
    endpoint: Endpoint,
    /// The Steam client's `appcache\stats` folders on this PC (none in tests by default).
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

    /// See [`super::steam_local`]. Reads files, so off the async threads.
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

    /// `Ok(None)`: Steam answered that there is no data (see [`classify`]).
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
        // The answer only matters for its kind; one that can't be read is just a status.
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

    /// Needs no key: none is sent.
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

// ---------------------------------------------------------------------------
// Failures

/// Tells what a non-200 answer means. `Ok(())` is "Steam has no data for this" (a game without
/// achievements, a game without stats); everything else is an error. By status alone a bad key
/// and a private profile both look like 403, so the body decides:
///
/// - 401, or 403/400 whose body mentions `key=` (Steam's "verify your key= parameter" page):
///   [`FetchError::Rejected`];
/// - a `playerstats` error saying the profile is not public or private: [`FetchError::Private`];
/// - a `playerstats` error saying the app has no stats: no data;
/// - an empty JSON object `{}` from the schema or percentages call: no data;
/// - 429: [`FetchError::RateLimited`]; anything else: [`FetchError::Status`].
///
/// The body is only inspected, never kept or shown.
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

// ---------------------------------------------------------------------------
// Parsing

fn invalid_json() -> FetchError {
    FetchError::Invalid("it is not the expected JSON.")
}

/// An achievement's own identifier that can be kept: some text, not too long, no control characters.
pub fn valid_api_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name.chars().count() <= MAX_ID_CHARS
        && !name.chars().any(char::is_control)
}

fn api_name(value: Option<&Value>) -> Option<String> {
    let name = value?.as_str()?;
    valid_api_name(name).then(|| name.to_string())
}

/// Steam writes flags as 0 or 1 (and, in places, as booleans).
fn flag(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|n| n != 0.0),
        _ => false,
    }
}

/// An icon address, or `None`: https only (http is upgraded), a Steam image host, no user info
/// and no port.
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

/// Parses a `GetSchemaForGame` answer. A game without achievements (`{"game":{}}`, or no or an
/// empty list) is an empty list. Entries without a usable api name are skipped, the first of
/// duplicates wins, and a malformed or oversized answer is [`FetchError::Invalid`].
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

/// Parses a `GetPlayerAchievements` answer into the unlocked achievements, in the order Steam
/// lists them, with the unlock time in ms. A duplicate entry counts as unlocked if any copy is
/// and keeps the earliest believable time. An unlock time counts only for an unlocked entry,
/// from 2000 on and at most a day after `now_ms`. `None`: Steam has no data for this player and
/// game (no list, an empty one, or no stats), unlike a list in which everything is locked.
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

/// Parses a `GetGlobalAchievementPercentagesForApp` answer. A percentage is a string today and a
/// number in older answers; only a finite one from 0 to 100 counts, and the first entry of a
/// name wins.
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
mod tests {
    use super::*;
    use crate::accounts::http::tests::{ok, store_server, store_server_any};
    use crate::accounts::http::MAX_RESPONSE_BYTES;

    const KEY: &str = "0123456789abcdef0123456789abcdef";
    const STEAM_ID: &str = "76561197960287930";
    const NOW: i64 = 1_800_000_000_000;

    fn assert_no_credentials(text: &str) {
        assert!(!text.contains(KEY), "key leaked: {text}");
        assert!(!text.contains(STEAM_ID), "SteamID leaked: {text}");
        assert!(!text.contains("key="), "query leaked: {text}");
    }

    fn response(status: u16, body: &str) -> String {
        format!(
            "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    #[test]
    fn a_schema_is_parsed_cleaned_and_deduplicated() {
        let body = br#"{"game":{"gameName":"X","gameVersion":"1","availableGameStats":{"achievements":[
            {"name":"ACH_1","defaultvalue":0,"displayName":"  First \n win ","hidden":0,"description":"Win once.","icon":"https://cdn.akamai.steamstatic.com/steamcommunity/public/images/apps/1/a.jpg","icongray":"http://media.steampowered.com/steamcommunity/public/images/apps/1/b.jpg"},
            {"name":"ACH_2","displayName":"Secret","hidden":1,"icon":"https://evil.example/a.jpg","icongray":"x"},
            {"name":"ACH_1","displayName":"Duplicate","hidden":1},
            {"name":"","displayName":"No id"},
            {"displayName":"No name either"},
            {"name":"ACH_3","displayName":"   ","description":"  \n  "}
        ]}}}"#;
        let got = parse_schema(body).unwrap();
        assert_eq!(got.len(), 3);
        assert_eq!(got[0].id, "ACH_1");
        assert_eq!(got[0].name, "First win");
        assert_eq!(got[0].description.as_deref(), Some("Win once."));
        assert!(!got[0].hidden);
        assert_eq!(
            got[0].icon.as_deref(),
            Some("https://cdn.akamai.steamstatic.com/steamcommunity/public/images/apps/1/a.jpg")
        );
        // http is upgraded to https.
        assert_eq!(
            got[0].icon_locked.as_deref(),
            Some("https://media.steampowered.com/steamcommunity/public/images/apps/1/b.jpg")
        );
        assert_eq!(got[1].id, "ACH_2");
        assert!(got[1].hidden);
        assert_eq!(got[1].description, None);
        assert_eq!(
            (got[1].icon.as_deref(), got[1].icon_locked.as_deref()),
            (None, None)
        );
        // An empty display name falls back to the api name; whitespace is no description.
        assert_eq!(got[2].name, "ACH_3");
        assert_eq!(got[2].description, None);
    }

    #[test]
    fn long_names_and_descriptions_are_capped() {
        let long = "x".repeat(900);
        let id = "i".repeat(257);
        let body = format!(
            r#"{{"game":{{"availableGameStats":{{"achievements":[
            {{"name":"{id}","displayName":"skipped"}},
            {{"name":"OK","displayName":"{long}","description":"{long}"}}]}}}}}}"#
        );
        let got = parse_schema(body.as_bytes()).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].name.chars().count(), 200);
        assert_eq!(got[0].description.as_ref().unwrap().chars().count(), 500);
    }

    #[test]
    fn games_without_achievements_are_an_empty_list() {
        for body in [
            &br#"{"game":{}}"#[..],
            br#"{"game":{"gameName":"X","availableGameStats":{}}}"#,
            br#"{"game":{"availableGameStats":{"achievements":[]}}}"#,
            br#"{"game":{"availableGameStats":{"stats":[{"name":"s"}]}}}"#,
        ] {
            assert_eq!(parse_schema(body).unwrap(), Vec::new());
        }
    }

    #[test]
    fn invalid_schemas_are_errors() {
        for body in [
            &b""[..],
            b"<html>",
            b"[]",
            br#"{}"#,
            br#"{"game":[]}"#,
            br#"{"game":{"availableGameStats":{"achievements":{"a":1}}}}"#,
            br#"{"game":{"availableGameStats":5}}"#,
        ] {
            assert!(
                matches!(parse_schema(body), Err(FetchError::Invalid(_))),
                "{}",
                String::from_utf8_lossy(body)
            );
        }
        let many = format!(
            r#"{{"game":{{"availableGameStats":{{"achievements":[{}]}}}}}}"#,
            (0..=MAX_ENTRIES)
                .map(|i| format!(r#"{{"name":"A{i}","displayName":"a"}}"#))
                .collect::<Vec<_>>()
                .join(",")
        );
        assert!(matches!(
            parse_schema(many.as_bytes()),
            Err(FetchError::Invalid(_))
        ));
    }

    #[test]
    fn icons_must_be_https_images_from_steam_hosts() {
        let ok = |s: &str| clean_icon(s);
        assert_eq!(
            ok("https://steamcdn-a.akamaihd.net/a/b.jpg").as_deref(),
            Some("https://steamcdn-a.akamaihd.net/a/b.jpg")
        );
        assert_eq!(
            ok("http://cdn.cloudflare.steamstatic.com/a.jpg").as_deref(),
            Some("https://cdn.cloudflare.steamstatic.com/a.jpg")
        );
        assert_eq!(
            ok("https://CDN.AKAMAI.STEAMSTATIC.COM/a.jpg").as_deref(),
            Some("https://cdn.akamai.steamstatic.com/a.jpg")
        );
        for bad in [
            "",
            "a.jpg",
            "ftp://cdn.akamai.steamstatic.com/a.jpg",
            "https://evil.example/a.jpg",
            "https://steamstatic.com/a.jpg",
            "https://evilsteamstatic.com/a.jpg",
            "https://cdn.akamai.steamstatic.com.evil.example/a.jpg",
            "https://user@cdn.akamai.steamstatic.com/a.jpg",
            "https://user:pw@cdn.akamai.steamstatic.com/a.jpg",
            "https://cdn.akamai.steamstatic.com:8443/a.jpg",
            "http://cdn.akamai.steamstatic.com:8080/a.jpg",
            "https://127.0.0.1/a.jpg",
            "https://media.steampowered.com.evil.example/a.jpg",
            "https://store.steampowered.com/a.jpg",
            "javascript:alert(1)",
            "data:image/png;base64,AAAA",
        ] {
            assert_eq!(ok(bad), None, "{bad}");
        }
        assert_eq!(
            ok(&format!(
                "https://cdn.akamai.steamstatic.com/{}",
                "a".repeat(600)
            )),
            None
        );
    }

    #[test]
    fn player_progress_counts_unlocked_entries_with_believable_times() {
        let body = br#"{"playerstats":{"steamID":"1","gameName":"X","success":true,"achievements":[
            {"apiname":"A","achieved":1,"unlocktime":1700000000},
            {"apiname":"B","achieved":0,"unlocktime":0},
            {"apiname":"C","achieved":1,"unlocktime":0},
            {"apiname":"D","achieved":1,"unlocktime":100},
            {"apiname":"E","achieved":0,"unlocktime":1700000000},
            {"apiname":"F","achieved":1,"unlocktime":99999999999},
            {"apiname":"","achieved":1},
            {"achieved":1}
        ]}}"#;
        let got = parse_player(body, NOW).unwrap().unwrap();
        let ids: Vec<_> = got.iter().map(|u| u.id.as_str()).collect();
        assert_eq!(ids, ["A", "C", "D", "F"]);
        assert_eq!(got[0].at, Some(1_700_000_000_000));
        // No time, a time before 2000, a time far in the future: unlocked without a date.
        assert_eq!((got[1].at, got[2].at, got[3].at), (None, None, None));
    }

    #[test]
    fn duplicate_player_entries_unlock_with_the_earliest_time() {
        let body = br#"{"playerstats":{"success":true,"achievements":[
            {"apiname":"A","achieved":0,"unlocktime":1600000000},
            {"apiname":"A","achieved":1,"unlocktime":1700000500},
            {"apiname":"A","achieved":1,"unlocktime":1700000100},
            {"apiname":"A","achieved":1,"unlocktime":0},
            {"apiname":"B","achieved":1,"unlocktime":0},
            {"apiname":"B","achieved":1,"unlocktime":1700000200},
            {"apiname":"C","achieved":0},
            {"apiname":"C","achieved":0}
        ]}}"#;
        let got = parse_player(body, NOW).unwrap().unwrap();
        assert_eq!(
            got,
            vec![
                Unlock {
                    id: "A".into(),
                    at: Some(1_700_000_100_000)
                },
                Unlock {
                    id: "B".into(),
                    at: Some(1_700_000_200_000)
                },
            ]
        );
    }

    #[test]
    fn a_player_without_a_list_has_nothing_recorded() {
        for body in [
            &br#"{"playerstats":{"success":true}}"#[..],
            br#"{"playerstats":{"success":true,"achievements":[]}}"#,
            br#"{"playerstats":{"success":false,"error":"Requested app has no stats"}}"#,
        ] {
            assert_eq!(parse_player(body, NOW).unwrap(), None);
        }
        // A list in which everything is locked is an answer.
        assert_eq!(
            parse_player(
                br#"{"playerstats":{"success":true,"achievements":[{"apiname":"A","achieved":0}]}}"#,
                NOW
            )
            .unwrap(),
            Some(Vec::new())
        );
        assert_eq!(
            parse_player(
                br#"{"playerstats":{"success":false,"error":"Profile is not public"}}"#,
                NOW
            ),
            Err(FetchError::Private)
        );
        for body in [
            &b"<html>"[..],
            br#"{}"#,
            br#"{"playerstats":[]}"#,
            br#"{"playerstats":{"success":false,"error":"boom"}}"#,
            br#"{"playerstats":{"success":true,"achievements":"x"}}"#,
        ] {
            assert!(
                matches!(parse_player(body, NOW), Err(FetchError::Invalid(_))),
                "{}",
                String::from_utf8_lossy(body)
            );
        }
    }

    #[test]
    fn percentages_accept_strings_and_numbers_and_ignore_bad_values() {
        let body = br#"{"achievementpercentages":{"achievements":[
            {"name":"A","percent":"73.9"},
            {"name":"B","percent":12.5},
            {"name":"C","percent":"abc"},
            {"name":"D","percent":"101"},
            {"name":"E","percent":-1},
            {"name":"F","percent":"NaN"},
            {"name":"G","percent":"inf"},
            {"name":"A","percent":"5"},
            {"name":"H","percent":0},
            {"name":"I","percent":100},
            {"name":"J"},
            {"name":"","percent":"1"}
        ]}}"#;
        let got = parse_percents(body).unwrap();
        assert_eq!(got.len(), 4);
        assert_eq!(got["A"], 73.9);
        assert_eq!(got["B"], 12.5);
        assert_eq!(got["H"], 0.0);
        assert_eq!(got["I"], 100.0);
        assert_eq!(
            parse_percents(br#"{"achievementpercentages":{}}"#).unwrap(),
            Percents::new()
        );
        for body in [&b"{}"[..], b"nope", br#"{"achievementpercentages":[]}"#] {
            assert!(matches!(parse_percents(body), Err(FetchError::Invalid(_))));
        }
    }

    #[test]
    fn failures_are_classified_by_status_and_body() {
        let html = br#"<html><body><h1>Forbidden</h1>Access is denied. Retrying will not help. Please verify your <pre>key=</pre> parameter.</body></html>"#;
        let private = br#"{"playerstats":{"error":"Profile is not public","success":false}}"#;
        let no_stats = br#"{"playerstats":{"error":"Requested app has no stats","success":false}}"#;
        type Row<'a> = (Call, u16, &'a [u8], Result<(), FetchError>);
        let table: [Row; 17] = [
            (Call::Schema, 401, b"", Err(FetchError::Rejected)),
            (Call::Schema, 403, html, Err(FetchError::Rejected)),
            (Call::Player, 403, html, Err(FetchError::Rejected)),
            (Call::Player, 403, private, Err(FetchError::Private)),
            (Call::Player, 400, private, Err(FetchError::Private)),
            (Call::Player, 400, no_stats, Ok(())),
            (Call::Player, 403, no_stats, Ok(())),
            (Call::Schema, 403, b"{}", Ok(())),
            (Call::Percents, 403, b"{}", Ok(())),
            (Call::Player, 403, b"{}", Err(FetchError::Status(403))),
            (Call::Schema, 403, b"nope", Err(FetchError::Status(403))),
            (Call::Schema, 403, b"", Err(FetchError::Status(403))),
            (Call::Schema, 400, b"{}", Ok(())),
            (Call::Schema, 429, b"", Err(FetchError::RateLimited)),
            (Call::Player, 500, b"", Err(FetchError::Status(500))),
            (Call::Percents, 404, b"{}", Err(FetchError::Status(404))),
            (Call::Percents, 503, b"", Err(FetchError::Status(503))),
        ];
        for (call, status, body, expected) in table {
            assert_eq!(
                classify(call, status, body),
                expected,
                "{call:?} {status} {}",
                String::from_utf8_lossy(body)
            );
        }
    }

    #[tokio::test]
    async fn requests_use_the_documented_calls_and_the_key_stays_off_the_global_one() {
        let schema = ok(
            r#"{"game":{"availableGameStats":{"achievements":[{"name":"A","displayName":"A"}]}}}"#,
            "",
        );
        let player = ok(
            r#"{"playerstats":{"success":true,"achievements":[{"apiname":"A","achieved":1,"unlocktime":1700000000}]}}"#,
            "",
        );
        let percents = ok(
            r#"{"achievementpercentages":{"achievements":[{"name":"A","percent":"50.5"}]}}"#,
            "",
        );
        let (base, seen) = store_server(vec![
            (
                "/ISteamUserStats/GetSchemaForGame/v2/?key=0123456789abcdef0123456789abcdef&appid=570&l=english&format=json",
                schema,
            ),
            (
                "/ISteamUserStats/GetPlayerAchievements/v1/?key=0123456789abcdef0123456789abcdef&steamid=76561197960287930&appid=570&l=english&format=json",
                player,
            ),
            (
                "/ISteamUserStats/GetGlobalAchievementPercentagesForApp/v2/?gameid=570&format=json",
                percents,
            ),
        ])
        .await;
        let api = Api::new(Endpoint::local(&base)).unwrap();
        assert_eq!(api.definitions(KEY, "570").await.unwrap().len(), 1);
        let progress = api
            .progress(KEY, STEAM_ID, "570", NOW)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(progress[0].at, Some(1_700_000_000_000));
        assert_eq!(api.percents("570").await.unwrap()["A"], 50.5);
        let seen = seen.lock().unwrap().clone();
        assert_eq!(seen.len(), 3);
        // The global request carries neither the key nor the SteamID.
        let global = seen
            .iter()
            .find(|l| l.contains("globalachievementpercentages"))
            .unwrap();
        let first_line = global.lines().next().unwrap();
        assert!(
            !global.contains(KEY) && !global.contains(STEAM_ID),
            "{global}"
        );
        assert!(!first_line.contains("key"), "{first_line}");
    }

    #[tokio::test]
    async fn failing_answers_become_fixed_errors_without_credentials() {
        let html = "<html>Please verify your <pre>key=</pre> parameter</html>";
        type Case<'a> = (u16, &'a str, Result<Vec<Definition>, FetchError>);
        let cases: [Case; 6] = [
            (401, "", Err(FetchError::Rejected)),
            (403, html, Err(FetchError::Rejected)),
            (403, "{}", Ok(Vec::new())),
            (429, "", Err(FetchError::RateLimited)),
            (500, "boom", Err(FetchError::Status(500))),
            (
                200,
                "nope",
                Err(FetchError::Invalid("it is not the expected JSON.")),
            ),
        ];
        for (status, body, expected) in cases {
            let (base, _) = store_server_any(response(status, body)).await;
            let api = Api::new(Endpoint::local(&base)).unwrap();
            let got = api.definitions(KEY, "570").await;
            assert_eq!(got, expected, "{status}");
            if let Err(e) = got {
                assert_no_credentials(&format!("{e:?}"));
                assert_no_credentials(&e.message_for("Steam"));
            }
        }
        // Private profile and no stats on the player call.
        let (base, _) = store_server_any(response(
            403,
            r#"{"playerstats":{"error":"Profile is not public","success":false}}"#,
        ))
        .await;
        let api = Api::new(Endpoint::local(&base)).unwrap();
        let e = api.progress(KEY, STEAM_ID, "570", NOW).await.unwrap_err();
        assert_eq!(e, FetchError::Private);
        assert_no_credentials(&format!("{e:?}"));
        let (base, _) = store_server_any(response(
            400,
            r#"{"playerstats":{"error":"Requested app has no stats","success":false}}"#,
        ))
        .await;
        let api = Api::new(Endpoint::local(&base)).unwrap();
        assert_eq!(api.progress(KEY, STEAM_ID, "570", NOW).await.unwrap(), None);
        // Too large.
        let (base, _) = store_server_any(response(200, &"x".repeat(MAX_RESPONSE_BYTES + 1))).await;
        let api = Api::new(Endpoint::local(&base)).unwrap();
        assert!(matches!(
            api.definitions(KEY, "570").await,
            Err(FetchError::Invalid(_))
        ));
        // Nothing listening.
        let port = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let api = Api::new(Endpoint::local(&format!("http://127.0.0.1:{port}"))).unwrap();
        let e = api.definitions(KEY, "570").await.unwrap_err();
        assert!(matches!(e, FetchError::Network(_)), "{e:?}");
        assert_no_credentials(&format!("{e:?}"));
        assert_no_credentials(&e.message_for("Steam"));
        assert_no_credentials(&format!("{api:?}"));
    }

    #[test]
    fn production_requests_only_go_to_the_steam_api_over_https() {
        let endpoint = Endpoint::production();
        assert_eq!(endpoint.base.scheme(), "https");
        assert_eq!(endpoint.base.host_str(), Some(HOST));
        assert!(Api::new(endpoint).is_ok());
        let bad = Endpoint {
            base: url::Url::parse("http://api.steampowered.com/").unwrap(),
            https_only: true,
        };
        assert!(Api::new(bad).is_err());
        let other = Endpoint {
            base: url::Url::parse("https://example.com/").unwrap(),
            https_only: true,
        };
        assert!(Api::new(other).is_err());
    }
}
