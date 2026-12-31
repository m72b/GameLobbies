// RetroAchievements Web API: paced requests, error classification and lenient parsing.

use super::Percents;
use crate::accounts::http::{clean_name, network_error, read_capped_to};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

pub const HOST: &str = "retroachievements.org";
const BASE_URL: &str = "https://retroachievements.org/API/";
pub const SITE: &str = "https://retroachievements.org";
pub const MEDIA: &str = "https://media.retroachievements.org";
const TIMEOUT: Duration = Duration::from_secs(30);
const LIST_TIMEOUT: Duration = Duration::from_secs(120);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_BODY: usize = 8 * 1024 * 1024;
pub const MAX_LIST_BODY: usize = 32 * 1024 * 1024;
const MAX_ERROR_BODY: usize = 64 * 1024;
pub const MIN_GAP: Duration = Duration::from_secs(1);
pub const MAX_RETRY_AFTER_S: u64 = 3_600;
pub const PAGE_SIZE: usize = 500;
pub const MAX_PAGES: usize = 20;
pub const RECENT_MINUTES: u32 = 7 * 24 * 60;
pub const MAX_ACHIEVEMENTS: usize = 10_000;
pub const MAX_LIST_GAMES: usize = 100_000;
const MAX_HASHES: usize = 200;
const MAX_DESCRIPTION_CHARS: usize = 500;
const MIN_DATE_MS: i64 = 946_684_800_000;
const MAX_FUTURE_MS: i64 = 86_400_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    Profile,
    Game,
    Completion,
    Recent,
    GameList,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RetroError {
    Rejected,
    UnknownUser,
    NotFound,
    BadRequest,
    RateLimited(Option<u64>),
    Network(&'static str),
    Unavailable(u16),
    Unreadable(&'static str),
}

impl RetroError {
    pub fn message(&self) -> String {
        match self {
            Self::Rejected => "RetroAchievements did not accept the Web API key.".into(),
            Self::UnknownUser => "RetroAchievements does not know this username.".into(),
            Self::NotFound => "RetroAchievements has no game with this ID.".into(),
            Self::BadRequest => "RetroAchievements did not accept the request.".into(),
            Self::RateLimited(_) => {
                "RetroAchievements is limiting requests. Try again in a few minutes.".into()
            }
            Self::Network(what) => format!("Could not reach RetroAchievements: {what}"),
            Self::Unavailable(code) => {
                format!(
                    "RetroAchievements is unavailable right now (HTTP {code}). Try again later."
                )
            }
            Self::Unreadable(what) => {
                format!("RetroAchievements returned an unreadable response: {what}")
            }
        }
    }

    pub fn is_transient(&self) -> bool {
        matches!(self, Self::Network(_) | Self::Unavailable(_))
    }
}

pub struct Gate {
    gap: Duration,
    last: tokio::sync::Mutex<Option<Instant>>,
    list: tokio::sync::Mutex<()>,
}

impl Gate {
    pub fn new(gap: Duration) -> Self {
        Self {
            gap,
            last: tokio::sync::Mutex::new(None),
            list: tokio::sync::Mutex::new(()),
        }
    }
}

static GATE: LazyLock<Arc<Gate>> = LazyLock::new(|| Arc::new(Gate::new(MIN_GAP)));

pub struct Api {
    client: reqwest::Client,
    base: url::Url,
    gate: Arc<Gate>,
}

impl std::fmt::Debug for Api {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "retro::Api(secrets hidden)")
    }
}

fn client(https_only: bool) -> Result<reqwest::Client, RetroError> {
    reqwest::Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .https_only(https_only)
        .user_agent(concat!("GameLobbies/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|_| RetroError::Network("the HTTP client could not start."))
}

impl Api {
    pub fn production() -> Result<Self, RetroError> {
        let base = url::Url::parse(BASE_URL).expect("valid RetroAchievements API URL");
        if base.scheme() != "https" || base.host_str() != Some(HOST) {
            return Err(RetroError::Unreadable(
                "requests may only go to retroachievements.org.",
            ));
        }
        Ok(Self {
            client: client(true)?,
            base,
            gate: GATE.clone(),
        })
    }

    #[cfg(test)]
    pub fn local(base: &str) -> Self {
        Self::local_with_gap(base, Duration::ZERO)
    }

    #[cfg(test)]
    pub fn local_with_gap(base: &str, gap: Duration) -> Self {
        Self {
            client: client(false).unwrap(),
            base: url::Url::parse(&format!("{base}/API/")).unwrap(),
            gate: Arc::new(Gate::new(gap)),
        }
    }

    async fn get(
        &self,
        call: Call,
        key: &str,
        query: &[(&str, &str)],
    ) -> Result<Vec<u8>, RetroError> {
        let name = match call {
            Call::Profile => "API_GetUserProfile.php",
            Call::Game => "API_GetGameInfoAndUserProgress.php",
            Call::Completion => "API_GetUserCompletionProgress.php",
            Call::Recent => "API_GetUserRecentAchievements.php",
            Call::GameList => "API_GetGameList.php",
        };
        let mut url = self
            .base
            .join(name)
            .map_err(|_| RetroError::Unreadable("the request address is invalid."))?;
        {
            let mut pairs = url.query_pairs_mut();
            for (k, v) in query {
                pairs.append_pair(k, v);
            }
            pairs.append_pair("y", key);
        }
        let (timeout, cap) = match call {
            Call::GameList => (LIST_TIMEOUT, MAX_LIST_BODY),
            _ => (TIMEOUT, MAX_BODY),
        };
        let _list = match call {
            Call::GameList => Some(self.gate.list.lock().await),
            _ => None,
        };
        {
            let mut last = self.gate.last.lock().await;
            if let Some(at) = *last {
                let since = at.elapsed();
                if since < self.gate.gap {
                    tokio::time::sleep(self.gate.gap - since).await;
                }
            }
            *last = Some(Instant::now());
        }
        self.send(call, url, timeout, cap).await
    }

    async fn send(
        &self,
        call: Call,
        url: url::Url,
        timeout: Duration,
        cap: usize,
    ) -> Result<Vec<u8>, RetroError> {
        let response = self
            .client
            .get(url)
            .timeout(timeout)
            .header(reqwest::header::ACCEPT, "application/json")
            .send()
            .await
            .map_err(|e| retro_network(&e))?;
        let status = response.status().as_u16();
        if status == 200 {
            return read_capped_to(response, cap).await.map_err(from_fetch);
        }
        let retry_after = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(retry_after_seconds);
        let _ = read_capped_to(response, MAX_ERROR_BODY).await;
        Err(classify(call, status, retry_after))
    }

    pub async fn profile(&self, user: &str, key: &str) -> Result<Profile, RetroError> {
        let body = self.get(Call::Profile, key, &[("u", user)]).await?;
        parse_profile(&body)
    }

    pub async fn game(
        &self,
        user: &str,
        key: &str,
        game_id: u32,
        now_ms: i64,
    ) -> Result<GameProgress, RetroError> {
        let id = game_id.to_string();
        let body = self
            .get(Call::Game, key, &[("g", &id), ("u", user)])
            .await?;
        parse_game(&body, now_ms)
    }

    pub async fn completion(
        &self,
        user: &str,
        key: &str,
        now_ms: i64,
    ) -> Result<Vec<CompletionEntry>, RetroError> {
        let mut out: Vec<CompletionEntry> = Vec::new();
        let mut seen = HashSet::new();
        let count = PAGE_SIZE.to_string();
        for page in 0..MAX_PAGES {
            let offset = (page * PAGE_SIZE).to_string();
            let body = self
                .get(
                    Call::Completion,
                    key,
                    &[("u", user), ("c", &count), ("o", &offset)],
                )
                .await?;
            let parsed = parse_completion(&body, now_ms)?;
            let got = parsed.results.len();
            for entry in parsed.results {
                if seen.insert(entry.game_id) {
                    out.push(entry);
                }
            }
            let total = parsed.total.unwrap_or(0);
            if got == 0 || got < PAGE_SIZE || (page + 1) * PAGE_SIZE >= total {
                break;
            }
        }
        Ok(out)
    }

    pub async fn recent(
        &self,
        user: &str,
        key: &str,
        now_ms: i64,
    ) -> Result<Vec<RecentUnlock>, RetroError> {
        let minutes = RECENT_MINUTES.to_string();
        let body = self
            .get(Call::Recent, key, &[("u", user), ("m", &minutes)])
            .await?;
        parse_recent(&body, now_ms)
    }

    pub async fn game_list(
        &self,
        key: &str,
        console_id: u32,
    ) -> Result<Vec<ListedGame>, RetroError> {
        let id = console_id.to_string();
        let body = self
            .get(Call::GameList, key, &[("i", &id), ("h", "1"), ("f", "1")])
            .await?;
        parse_game_list(&body, console_id)
    }
}

fn retro_network(e: &reqwest::Error) -> RetroError {
    match network_error(e) {
        crate::accounts::http::FetchError::Network(what) => RetroError::Network(what),
        _ => RetroError::Network("the connection failed."),
    }
}

fn from_fetch(e: crate::accounts::http::FetchError) -> RetroError {
    match e {
        crate::accounts::http::FetchError::Network(what) => RetroError::Network(what),
        _ => RetroError::Unreadable("the response is too large."),
    }
}

pub fn retry_after_seconds(raw: &str) -> Option<u64> {
    let seconds: u64 = raw.trim().parse().ok()?;
    Some(seconds.min(MAX_RETRY_AFTER_S))
}

pub fn classify(call: Call, status: u16, retry_after: Option<u64>) -> RetroError {
    match status {
        401 | 403 => RetroError::Rejected,
        429 => RetroError::RateLimited(retry_after),
        404 => match call {
            Call::Game | Call::GameList => RetroError::NotFound,
            _ => RetroError::UnknownUser,
        },
        422 if call == Call::Profile => RetroError::UnknownUser,
        400 | 422 => RetroError::BadRequest,
        other => RetroError::Unavailable(other),
    }
}

fn unreadable() -> RetroError {
    RetroError::Unreadable("it is not the expected JSON.")
}

fn blank(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Array(list) => list.is_empty(),
        Value::Object(map) => map.is_empty(),
        Value::String(s) => s.trim().is_empty(),
        _ => false,
    }
}

fn json(body: &[u8]) -> Result<Value, RetroError> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(Value::Null);
    }
    serde_json::from_slice(body).map_err(|_| unreadable())
}

pub fn int(value: Option<&Value>) -> Option<i64> {
    match value? {
        Value::Number(n) => n.as_i64().or_else(|| {
            n.as_f64()
                .filter(|f| f.is_finite())
                .map(|f| f.floor() as i64)
        }),
        Value::String(s) => {
            let s = s.trim();
            s.parse::<i64>().ok().or_else(|| {
                s.parse::<f64>()
                    .ok()
                    .filter(|f| f.is_finite())
                    .map(|f| f.floor() as i64)
            })
        }
        Value::Bool(b) => Some(i64::from(*b)),
        _ => None,
    }
}

fn count(value: Option<&Value>) -> u32 {
    int(value)
        .filter(|n| *n > 0)
        .map_or(0, |n| n.min(i64::from(u32::MAX)) as u32)
}

fn id_of(value: Option<&Value>) -> Option<u32> {
    int(value)
        .filter(|n| *n >= 1 && *n <= i64::from(u32::MAX))
        .map(|n| n as u32)
}

fn text(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn name(value: Option<&Value>) -> Option<String> {
    text(value).as_deref().and_then(clean_name)
}

fn description(value: Option<&Value>) -> Option<String> {
    text(value)
        .map(|d| crate::validation::plain_text(&d))
        .map(|d| d.chars().take(MAX_DESCRIPTION_CHARS).collect::<String>())
        .map(|d| d.trim().to_string())
        .filter(|d| !d.is_empty())
}

pub fn valid_badge(badge: &str) -> bool {
    (1..=16).contains(&badge.len()) && badge.bytes().all(|b| b.is_ascii_digit())
}

pub fn badge_url(badge: &str, locked: bool) -> Option<String> {
    valid_badge(badge).then(|| {
        if locked {
            format!("{MEDIA}/Badge/{badge}_lock.png")
        } else {
            format!("{MEDIA}/Badge/{badge}.png")
        }
    })
}

pub fn valid_image_path(path: &str) -> bool {
    path.strip_prefix("/Images/")
        .and_then(|rest| rest.strip_suffix(".png"))
        .is_some_and(|digits| {
            (1..=16).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit())
        })
}

pub fn image_url(path: &str) -> Option<String> {
    valid_image_path(path).then(|| format!("{MEDIA}{path}"))
}

fn image(value: Option<&Value>) -> Option<String> {
    text(value).filter(|p| valid_image_path(p))
}

pub fn game_url(id: u32) -> String {
    format!("{SITE}/game/{id}")
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub fn parse_date(raw: &str, now_ms: i64) -> Option<i64> {
    let s = raw.trim();
    if s.len() < 19 || !s.is_ascii() {
        return None;
    }
    let b = s.as_bytes();
    if b[4] != b'-'
        || b[7] != b'-'
        || !matches!(b[10], b' ' | b'T')
        || b[13] != b':'
        || b[16] != b':'
    {
        return None;
    }
    let num = |from: usize, to: usize| s[from..to].parse::<i64>().ok();
    let (y, mo, d, h, mi, sec) = (
        num(0, 4)?,
        num(5, 7)?,
        num(8, 10)?,
        num(11, 13)?,
        num(14, 16)?,
        num(17, 19)?,
    );
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    let mut rest = &s[19..];
    if let Some(frac) = rest.strip_prefix('.') {
        let digits = frac.bytes().take_while(u8::is_ascii_digit).count();
        rest = &frac[digits..];
    }
    let offset_s = match rest {
        "" | "Z" | "z" => 0,
        tz if tz.len() == 6 && matches!(&tz[..1], "+" | "-") && &tz[3..4] == ":" => {
            let sign = if tz.starts_with('-') { -1 } else { 1 };
            let oh: i64 = tz[1..3].parse().ok()?;
            let om: i64 = tz[4..6].parse().ok()?;
            sign * (oh * 3_600 + om * 60)
        }
        _ => return None,
    };
    let seconds = days_from_civil(y, mo, d) * 86_400 + h * 3_600 + mi * 60 + sec - offset_s;
    let ms = seconds.checked_mul(1000)?;
    (ms >= MIN_DATE_MS && ms <= now_ms.saturating_add(MAX_FUTURE_MS)).then_some(ms)
}

fn date(value: Option<&Value>, now_ms: i64) -> Option<i64> {
    text(value).and_then(|s| parse_date(&s, now_ms))
}

fn earned(value: Option<&Value>) -> bool {
    match value {
        Some(Value::String(s)) => !s.trim().is_empty(),
        Some(Value::Number(_)) => true,
        _ => false,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub user: String,
    pub ulid: Option<String>,
    pub points: i64,
    pub softcore_points: i64,
}

pub fn parse_profile(body: &[u8]) -> Result<Profile, RetroError> {
    let value = json(body)?;
    if blank(&value) {
        return Err(RetroError::UnknownUser);
    }
    let map = value.as_object().ok_or_else(unreadable)?;
    let user = name(map.get("User")).ok_or(RetroError::UnknownUser)?;
    Ok(Profile {
        user,
        ulid: text(map.get("ULID"))
            .filter(|u| u.len() == 26 && u.bytes().all(|b| b.is_ascii_alphanumeric())),
        points: int(map.get("TotalPoints")).unwrap_or(0).max(0),
        softcore_points: int(map.get("TotalSoftcorePoints")).unwrap_or(0).max(0),
    })
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RetroDefinition {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub points: u32,
    #[serde(default)]
    pub badge: Option<String>,
    #[serde(default)]
    pub order: i64,
    #[serde(default)]
    pub kind: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RetroUnlock {
    pub id: String,
    #[serde(default)]
    pub at: Option<i64>,
    #[serde(default)]
    pub hardcore: bool,
    #[serde(default)]
    pub hardcore_at: Option<i64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct RetroMeta {
    pub id: u32,
    pub title: String,
    #[serde(default)]
    pub console_id: u32,
    #[serde(default)]
    pub console_name: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub players: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GameProgress {
    pub meta: RetroMeta,
    pub definitions: Vec<RetroDefinition>,
    pub percents: Percents,
    pub unlocks: Option<Vec<RetroUnlock>>,
}

fn achievement_entries(value: Option<&Value>) -> Result<Vec<&Map<String, Value>>, RetroError> {
    match value {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(list)) => Ok(list.iter().filter_map(Value::as_object).collect()),
        Some(Value::Object(map)) => Ok(map.values().filter_map(Value::as_object).collect()),
        Some(_) => Err(RetroError::Unreadable("the achievement list is malformed.")),
    }
}

pub fn parse_game(body: &[u8], now_ms: i64) -> Result<GameProgress, RetroError> {
    let value = json(body)?;
    if blank(&value) {
        return Err(RetroError::NotFound);
    }
    let map = value.as_object().ok_or_else(unreadable)?;
    let id = id_of(map.get("ID")).ok_or(RetroError::NotFound)?;
    let entries = achievement_entries(map.get("Achievements"))?;
    if entries.len() > MAX_ACHIEVEMENTS {
        return Err(RetroError::Unreadable("it lists too many achievements."));
    }
    let players = int(map.get("NumDistinctPlayers"))
        .or_else(|| int(map.get("NumDistinctPlayersCasual")))
        .unwrap_or(0)
        .max(0) as u64;
    let mut user_data = map.contains_key("NumAwardedToUser")
        || map.contains_key("UserCompletion")
        || map.contains_key("NumAwardedToUserHardcore");
    let mut seen = HashSet::new();
    let mut definitions = Vec::with_capacity(entries.len());
    let mut unlocks = Vec::new();
    let mut percents = Percents::new();
    for entry in entries {
        let Some(aid) = id_of(entry.get("ID")) else {
            continue;
        };
        let aid = aid.to_string();
        if !seen.insert(aid.clone()) {
            continue;
        }
        let title = name(entry.get("Title")).unwrap_or_else(|| format!("Achievement {aid}"));
        definitions.push(RetroDefinition {
            id: aid.clone(),
            name: title,
            description: description(entry.get("Description")),
            points: count(entry.get("Points")),
            badge: text(entry.get("BadgeName")).filter(|b| valid_badge(b)),
            order: int(entry.get("DisplayOrder")).unwrap_or(0),
            kind: text(entry.get("type"))
                .map(|k| k.trim().to_ascii_lowercase())
                .filter(|k| matches!(k.as_str(), "progression" | "win_condition" | "missable")),
        });
        if players > 0 {
            if let Some(awarded) = int(entry.get("NumAwarded")).filter(|n| *n >= 0) {
                let p = (awarded as f64 / players as f64 * 100.0).min(100.0);
                if p.is_finite() {
                    percents.insert(aid.clone(), (p * 100.0).round() / 100.0);
                }
            }
        }
        if entry.contains_key("DateEarned") || entry.contains_key("DateEarnedHardcore") {
            user_data = true;
        }
        let soft = earned(entry.get("DateEarned"));
        let hard = earned(entry.get("DateEarnedHardcore"));
        if soft || hard {
            let hardcore_at = date(entry.get("DateEarnedHardcore"), now_ms);
            let at = date(entry.get("DateEarned"), now_ms).or(hardcore_at);
            unlocks.push(RetroUnlock {
                id: aid,
                at,
                hardcore: hard,
                hardcore_at: if hard { hardcore_at } else { None },
            });
        }
    }
    definitions.sort_by(|a, b| {
        a.order.cmp(&b.order).then_with(|| {
            a.id.parse::<u64>()
                .unwrap_or(0)
                .cmp(&b.id.parse::<u64>().unwrap_or(0))
        })
    });
    let meta = RetroMeta {
        id,
        title: name(map.get("Title")).unwrap_or_else(|| format!("Game {id}")),
        console_id: count(map.get("ConsoleID")),
        console_name: name(map.get("ConsoleName")),
        icon: image(map.get("ImageIcon")),
        players,
    };
    Ok(GameProgress {
        meta,
        definitions,
        percents,
        unlocks: user_data.then_some(unlocks),
    })
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CompletionEntry {
    pub game_id: u32,
    pub title: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub console_id: u32,
    #[serde(default)]
    pub console_name: Option<String>,
    pub max_possible: u32,
    pub awarded: u32,
    pub awarded_hardcore: u32,
    #[serde(default)]
    pub last_award_at: Option<i64>,
    #[serde(default)]
    pub award: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompletionPage {
    pub total: Option<usize>,
    pub results: Vec<CompletionEntry>,
}

pub fn parse_completion(body: &[u8], now_ms: i64) -> Result<CompletionPage, RetroError> {
    let value = json(body)?;
    if matches!(value, Value::Null) || value.as_array().is_some_and(Vec::is_empty) {
        return Err(RetroError::UnknownUser);
    }
    let map = value.as_object().ok_or_else(unreadable)?;
    let list = match map.get("Results") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(list)) => list.iter().filter_map(Value::as_object).collect(),
        Some(_) => return Err(RetroError::Unreadable("the game list is malformed.")),
    };
    if list.len() > PAGE_SIZE * 2 {
        return Err(RetroError::Unreadable("it lists too many games."));
    }
    let results = list
        .into_iter()
        .filter_map(|entry| {
            let game_id = id_of(entry.get("GameID"))?;
            let max_possible = count(entry.get("MaxPossible"));
            Some(CompletionEntry {
                game_id,
                title: name(entry.get("Title")).unwrap_or_else(|| format!("Game {game_id}")),
                icon: image(entry.get("ImageIcon")),
                console_id: count(entry.get("ConsoleID")),
                console_name: name(entry.get("ConsoleName")),
                max_possible,
                awarded: count(entry.get("NumAwarded")),
                awarded_hardcore: count(entry.get("NumAwardedHardcore")),
                last_award_at: date(entry.get("MostRecentAwardedDate"), now_ms),
                award: text(entry.get("HighestAwardKind"))
                    .map(|k| k.trim().to_ascii_lowercase())
                    .filter(|k| {
                        matches!(
                            k.as_str(),
                            "beaten-softcore" | "beaten-hardcore" | "completed" | "mastered"
                        )
                    }),
            })
        })
        .collect();
    Ok(CompletionPage {
        total: int(map.get("Total"))
            .filter(|n| *n >= 0)
            .map(|n| n as usize),
        results,
    })
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RecentUnlock {
    pub achievement_id: String,
    pub game_id: u32,
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub badge: Option<String>,
    #[serde(default)]
    pub points: u32,
    pub hardcore: bool,
    pub at: i64,
    pub game_title: String,
    #[serde(default)]
    pub game_icon: Option<String>,
    #[serde(default)]
    pub console_name: Option<String>,
}

pub fn parse_recent(body: &[u8], now_ms: i64) -> Result<Vec<RecentUnlock>, RetroError> {
    let value = json(body)?;
    if blank(&value) {
        return Ok(Vec::new());
    }
    let list = value.as_array().ok_or_else(unreadable)?;
    if list.len() > MAX_ACHIEVEMENTS {
        return Err(RetroError::Unreadable("it lists too many achievements."));
    }
    Ok(list
        .iter()
        .filter_map(Value::as_object)
        .filter_map(|entry| {
            let achievement_id = id_of(entry.get("AchievementID"))?.to_string();
            let game_id = id_of(entry.get("GameID"))?;
            let at = date(entry.get("Date"), now_ms)?;
            Some(RecentUnlock {
                title: name(entry.get("Title"))
                    .unwrap_or_else(|| format!("Achievement {achievement_id}")),
                achievement_id,
                game_id,
                description: description(entry.get("Description")),
                badge: text(entry.get("BadgeName")).filter(|b| valid_badge(b)),
                points: count(entry.get("Points")),
                hardcore: int(entry.get("HardcoreMode")).unwrap_or(0) != 0,
                at,
                game_title: name(entry.get("GameTitle"))
                    .unwrap_or_else(|| format!("Game {game_id}")),
                game_icon: image(entry.get("GameIcon")),
                console_name: name(entry.get("ConsoleName")),
            })
        })
        .collect())
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ListedGame {
    pub id: u32,
    pub title: String,
    pub console_id: u32,
    #[serde(default)]
    pub console_name: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub achievements: u32,
    #[serde(default)]
    pub points: u32,
    #[serde(default)]
    pub hashes: Vec<String>,
}

pub fn valid_md5(hash: &str) -> bool {
    hash.len() == 32 && hash.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn parse_game_list(body: &[u8], console_id: u32) -> Result<Vec<ListedGame>, RetroError> {
    let value = json(body)?;
    if blank(&value) {
        return Ok(Vec::new());
    }
    let list = value.as_array().ok_or_else(unreadable)?;
    if list.len() > MAX_LIST_GAMES {
        return Err(RetroError::Unreadable("it lists too many games."));
    }
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(list.len());
    for entry in list.iter().filter_map(Value::as_object) {
        let Some(id) = id_of(entry.get("ID")) else {
            continue;
        };
        if !seen.insert(id) {
            continue;
        }
        let Some(title) = name(entry.get("Title")) else {
            continue;
        };
        let mut hashes: Vec<String> = match entry.get("Hashes") {
            Some(Value::Array(h)) => h
                .iter()
                .filter_map(Value::as_str)
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| valid_md5(s))
                .take(MAX_HASHES)
                .collect(),
            _ => Vec::new(),
        };
        hashes.sort();
        hashes.dedup();
        out.push(ListedGame {
            id,
            title,
            console_id: id_of(entry.get("ConsoleID")).unwrap_or(console_id),
            console_name: name(entry.get("ConsoleName")),
            icon: image(entry.get("ImageIcon")),
            achievements: count(entry.get("NumAchievements")),
            points: count(entry.get("Points")),
            hashes,
        });
    }
    Ok(out)
}

const GAME_ID_HELP: &str =
    "Enter a RetroAchievements game ID, or a retroachievements.org/game/ link that contains it.";

pub fn parse_game_input(input: &str) -> anyhow::Result<u32> {
    let text = input.trim();
    if text.is_empty() || text.len() > 2_000 {
        anyhow::bail!("{GAME_ID_HELP}");
    }
    let digits = if text.bytes().all(|b| b.is_ascii_digit()) {
        text.to_string()
    } else {
        let url = url::Url::parse(text).map_err(|_| anyhow::anyhow!("{GAME_ID_HELP}"))?;
        let host = url.host_str().unwrap_or_default();
        let host = host.strip_prefix("www.").unwrap_or(host);
        if !matches!(url.scheme(), "http" | "https")
            || host != HOST
            || !url.username().is_empty()
            || url.password().is_some()
            || url.port().is_some()
        {
            anyhow::bail!("{GAME_ID_HELP}");
        }
        let segments: Vec<&str> = url.path_segments().map(|s| s.collect()).unwrap_or_default();
        segments
            .windows(2)
            .find(|w| {
                w[0] == "game" && !w[1].is_empty() && w[1].bytes().all(|b| b.is_ascii_digit())
            })
            .map(|w| w[1].to_string())
            .ok_or_else(|| anyhow::anyhow!("{GAME_ID_HELP}"))?
    };
    let trimmed = digits.trim_start_matches('0');
    if trimmed.is_empty() || trimmed.len() > 10 {
        anyhow::bail!("That is not a valid RetroAchievements game ID.");
    }
    trimmed
        .parse::<u32>()
        .ok()
        .filter(|n| *n >= 1)
        .ok_or_else(|| anyhow::anyhow!("That is not a valid RetroAchievements game ID."))
}

#[cfg(test)]
#[path = "retro.tests.rs"]
pub(crate) mod tests;
