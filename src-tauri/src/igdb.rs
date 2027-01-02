// IGDB game metadata for the game page, cached per game in `game_metadata`.
// Twitch client credentials are stored DPAPI-encrypted by `secrets`; the token is requested with a
// form-encoded POST body (never a query string) and kept in memory only. Neither the secret nor
// the token is ever returned to the renderer, logged, put in a URL or included in an error. Requests
// go only to `id.twitch.tv` and `api.igdb.com` (https, no redirects, size cap, spaced). A
// non-matching name is never picked automatically; a user-chosen id always wins.

use crate::db::{self, CachedMetadata};
use crate::secrets;
use crate::state::AppState;
use crate::steamgriddb::steam_app_id;
use crate::types::{now_ms, Game};
use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex as StdMutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

const TOKEN_URL: &str = "https://id.twitch.tv/oauth2/token";
const API_BASE: &str = "https://api.igdb.com/v4";
pub const HOSTS: [&str; 2] = ["id.twitch.tv", "api.igdb.com"];
const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(15);
pub const REQUEST_SPACING: Duration = Duration::from_millis(260);
const RETRY_DELAYS: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(3)];
const TOKEN_MARGIN: Duration = Duration::from_secs(60);
pub const METADATA_TTL_MS: i64 = 30 * 24 * 3_600_000;
pub const MISS_TTL_MS: i64 = 7 * 24 * 3_600_000;
const FUTURE_SKEW_MS: i64 = 24 * 3_600_000;
const FAILURE_COOLDOWN: Duration = Duration::from_secs(10 * 60);
const REJECTED_COOLDOWN: Duration = Duration::from_secs(10 * 60);
pub const MAX_CONSECUTIVE_FAILURES: usize = 5;
pub const MAX_TEXT_BYTES: usize = 4096;
pub const MAX_NAME_CHARS: usize = 200;
const MAX_LIST: usize = 12;
const MAX_SEARCH_RESULTS: usize = 20;
const MAX_QUERY_CHARS: usize = 200;
const STEAM_SOURCE: u32 = 1;
const NO_CREDENTIALS: &str =
    "Add your IGDB (Twitch) Client ID and Client Secret in Settings first.";
const WORKS: &str = "IGDB connection works.";

pub const GAME_FIELDS: &str = "name,summary,storyline,genres.name,involved_companies.company.name,involved_companies.company.country,involved_companies.developer,involved_companies.publisher,aggregated_rating,aggregated_rating_count,rating,rating_count,first_release_date,url,screenshots.image_id,artworks.image_id,collections.name,franchise.name,franchises.name";
const GAME_FIELDS_MINIMAL: &str = "name,summary,storyline,genres.name,involved_companies.company.name,involved_companies.developer,involved_companies.publisher,aggregated_rating,aggregated_rating_count,rating,rating_count,first_release_date,url,screenshots.image_id,artworks.image_id";
const TIME_TO_BEAT_FIELDS: &str = "hastily,normally,completely,count";
pub const CACHE_SHAPE: u32 = 3;
const MAX_COUNTRY: u64 = 999;
pub const MAX_IMAGES: usize = 8;
const MAX_SCREENSHOTS_FIRST: usize = 5;
const MAX_IMAGE_ID_LEN: usize = 64;
pub const IMAGE_HOST: &str = "images.igdb.com";
const IMAGE_RETRY_AFTER: Duration = Duration::from_secs(10 * 60);
const MAX_TIME_TO_BEAT_SECONDS: u64 = 10_000 * 3600;
const SEARCH_FIELDS: &str =
    "name,first_release_date,platforms.abbreviation,game_type,category,version_parent";
const SEARCH_FIELDS_MINIMAL: &str = "name,first_release_date,platforms.abbreviation";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Rating {
    pub score: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct GameMetadata {
    pub igdb_id: u64,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storyline: Option<String>,
    #[serde(default)]
    pub genres: Vec<String>,
    #[serde(default)]
    pub developers: Vec<String>,
    #[serde(default)]
    pub publishers: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub critic_rating: Option<Rating>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_rating: Option<Rating>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_date: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub screenshots: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artworks: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_to_beat: Option<TimeToBeat>,
    /// Collections first, then franchises.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub series: Vec<String>,
    /// ISO 3166-1 numeric codes of the developers' countries.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub developer_countries: Vec<u16>,
    #[serde(default)]
    pub shape: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct TimeToBeat {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hastily: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normally: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completely: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
}

impl TimeToBeat {
    fn cleaned(self) -> Option<Self> {
        let ok = |s: Option<u64>| s.filter(|s| (1..=MAX_TIME_TO_BEAT_SECONDS).contains(s));
        let t = Self {
            hastily: ok(self.hastily),
            normally: ok(self.normally),
            completely: ok(self.completely),
            count: self.count.filter(|c| *c > 0),
        };
        (t.hastily.is_some() || t.normally.is_some() || t.completely.is_some()).then_some(t)
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ImageView {
    pub kind: &'static str,
    pub thumb: String,
    pub full: String,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TimeToBeatView {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub main_story: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub main_extras: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completionist: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
}

impl GameMetadata {
    fn cleaned(self) -> Option<Self> {
        Some(Self {
            igdb_id: self.igdb_id,
            name: clean_name(&self.name)?,
            summary: self.summary.and_then(|s| clean_text(&s, MAX_TEXT_BYTES)),
            storyline: self.storyline.and_then(|s| clean_text(&s, MAX_TEXT_BYTES)),
            genres: clean_list(self.genres),
            developers: clean_list(self.developers),
            publishers: clean_list(self.publishers),
            critic_rating: self.critic_rating.filter(|r| r.score <= 100),
            user_rating: self.user_rating.filter(|r| r.score <= 100),
            release_date: self.release_date,
            url: self.url.and_then(|u| igdb_page_url(&u)),
            screenshots: clean_image_ids(self.screenshots, MAX_IMAGES),
            artworks: clean_image_ids(self.artworks, MAX_IMAGES),
            time_to_beat: self.time_to_beat.and_then(TimeToBeat::cleaned),
            series: clean_list(self.series),
            developer_countries: clean_countries(
                self.developer_countries.into_iter().map(u64::from),
            ),
            shape: self.shape,
        })
    }

    pub fn image_ids(&self) -> Vec<(&'static str, &str)> {
        let shots: Vec<&str> = self.screenshots.iter().map(String::as_str).collect();
        let arts: Vec<&str> = self.artworks.iter().map(String::as_str).collect();
        let first = shots.len().min(if arts.is_empty() {
            MAX_IMAGES
        } else {
            MAX_SCREENSHOTS_FIRST
        });
        let mut out: Vec<(&'static str, &str)> = shots[..first]
            .iter()
            .map(|id| ("screenshot", *id))
            .collect();
        out.extend(arts.iter().map(|id| ("artwork", *id)));
        out.extend(shots[first..].iter().map(|id| ("screenshot", *id)));
        out.truncate(MAX_IMAGES);
        out
    }
}

pub fn valid_image_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_IMAGE_ID_LEN
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

fn clean_image_ids(ids: Vec<String>, max: usize) -> Vec<String> {
    let mut seen = HashSet::new();
    ids.into_iter()
        .filter(|id| valid_image_id(id) && seen.insert(id.clone()))
        .take(max)
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageSize {
    Thumb,
    Full,
}

pub fn image_url(id: &str, size: ImageSize) -> Option<String> {
    if !valid_image_id(id) {
        return None;
    }
    let size = match size {
        ImageSize::Thumb => "t_screenshot_med",
        ImageSize::Full => "t_1080p",
    };
    Some(format!(
        "https://{IMAGE_HOST}/igdb/image/upload/{size}/{id}.jpg"
    ))
}

pub fn image_urls(metadata: &GameMetadata) -> Vec<String> {
    metadata
        .image_ids()
        .into_iter()
        .flat_map(|(_, id)| {
            [
                image_url(id, ImageSize::Thumb),
                image_url(id, ImageSize::Full),
            ]
        })
        .flatten()
        .collect()
}

pub fn referenced_image_urls(conn: &rusqlite::Connection) -> Result<HashSet<String>> {
    let mut stmt = conn.prepare("SELECT json FROM game_metadata WHERE json IS NOT NULL")?;
    let rows: Vec<String> = stmt
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows
        .iter()
        .filter_map(|j| serde_json::from_str::<GameMetadata>(j).ok())
        .filter_map(GameMetadata::cleaned)
        .flat_map(|m| image_urls(&m))
        .collect())
}

fn image_ids_field(value: Option<&Value>) -> Vec<String> {
    let ids = value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| str_field(item, "image_id"));
    clean_image_ids(ids.collect(), MAX_IMAGES)
}

pub fn query_time_to_beat(igdb_id: u64) -> String {
    format!("fields {TIME_TO_BEAT_FIELDS}; where game_id = {igdb_id}; limit 1;")
}

pub fn parse_time_to_beat(body: &str) -> Result<Option<TimeToBeat>, IgdbError> {
    Ok(json_array(body)?.iter().find_map(|item| {
        let secs = |key: &str| item.get(key).and_then(Value::as_u64);
        TimeToBeat {
            hastily: secs("hastily"),
            normally: secs("normally"),
            completely: secs("completely"),
            count: item
                .get("count")
                .and_then(Value::as_u64)
                .map(|c| c.min(u32::MAX as u64) as u32),
        }
        .cleaned()
    }))
}

pub fn hours_label(seconds: u64) -> String {
    let halves = ((seconds as f64) / 1800.0).round().max(1.0) as u64;
    let (whole, half) = (halves / 2, halves % 2 == 1);
    match (whole, half) {
        (0, _) => "½ h".into(),
        (w, true) => format!("{w}½ h"),
        (w, false) => format!("{w} h"),
    }
}

fn time_to_beat_view(t: &TimeToBeat) -> TimeToBeatView {
    TimeToBeatView {
        main_story: t.hastily.map(hours_label),
        main_extras: t.normally.map(hours_label),
        completionist: t.completely.map(hours_label),
        count: t.count,
    }
}

pub fn image_views(metadata: &GameMetadata, resolve: &dyn Fn(&str) -> String) -> Vec<ImageView> {
    metadata
        .image_ids()
        .into_iter()
        .filter_map(|(kind, id)| {
            Some(ImageView {
                kind,
                thumb: resolve(&image_url(id, ImageSize::Thumb)?),
                full: resolve(&image_url(id, ImageSize::Full)?),
            })
        })
        .collect()
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub igdb_id: u64,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_date: Option<i64>,
    pub platforms: Vec<String>,
    pub main_game: bool,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MetadataView {
    pub configured: bool,
    pub pending: bool,
    pub checked: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<GameMetadata>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fetched_at: Option<i64>,
    #[serde(default)]
    pub images: Vec<ImageView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_to_beat: Option<TimeToBeatView>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CredentialStatus {
    pub client_id_set: bool,
    pub client_secret_set: bool,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TestResult {
    pub ok: bool,
    pub message: String,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BulkProgress {
    pub running: bool,
    pub done: usize,
    pub total: usize,
    pub updated: usize,
    pub not_found: usize,
    pub failed: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct MetadataEvent<'a> {
    game_id: &'a str,
    changed: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum IgdbError {
    BadCredentials,
    Unauthorized,
    Forbidden,
    RateLimited,
    BadRequest,
    Http(u16),
    Network(String),
    Invalid(&'static str),
}

impl fmt::Display for IgdbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadCredentials => f.write_str(
                "Twitch rejected the IGDB Client ID or Client Secret. Check them in Settings.",
            ),
            Self::Unauthorized => {
                f.write_str("IGDB rejected the access token. Check the Client ID in Settings.")
            }
            Self::Forbidden => f.write_str("IGDB denied access to this request."),
            Self::RateLimited => {
                f.write_str("IGDB is limiting requests right now; try again in a minute.")
            }
            Self::BadRequest => f.write_str("IGDB did not accept the request."),
            Self::Http(code) => write!(f, "IGDB returned HTTP {code}."),
            Self::Network(msg) => write!(f, "Could not reach IGDB: {msg}"),
            Self::Invalid(msg) => write!(f, "IGDB returned an unexpected response: {msg}"),
        }
    }
}

impl std::error::Error for IgdbError {}

fn is_hidden(c: char) -> bool {
    c == '\u{200B}' || crate::validation::is_bidi_or_hidden(c)
}

fn truncate_bytes(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_string();
    }
    let mut end = max.saturating_sub('…'.len_utf8());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", text[..end].trim_end())
}

pub fn clean_text(raw: &str, max_bytes: usize) -> Option<String> {
    let normalized = raw
        .replace("\r\n", "\n")
        .replace(['\r', '\u{2028}', '\u{2029}', '\u{85}'], "\n");
    let mut lines: Vec<String> = Vec::new();
    let mut blank = false;
    for line in normalized.split('\n') {
        let line: String = line
            .chars()
            .map(|c| if c == '\t' { ' ' } else { c })
            .filter(|c| !c.is_control() && !is_hidden(*c))
            .collect();
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if line.is_empty() {
            blank = !lines.is_empty();
            continue;
        }
        if blank {
            lines.push(String::new());
            blank = false;
        }
        lines.push(line);
        if lines.iter().map(|l| l.len() + 1).sum::<usize>() > max_bytes + 4 {
            break;
        }
    }
    let text = lines.join("\n");
    (!text.is_empty()).then(|| truncate_bytes(&text, max_bytes))
}

pub fn clean_name(raw: &str) -> Option<String> {
    let line: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .filter(|c| !is_hidden(*c))
        .collect();
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    let line: String = line.chars().take(MAX_NAME_CHARS).collect();
    let line = line.trim().to_string();
    (!line.is_empty()).then_some(line)
}

fn clean_list(items: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    items
        .into_iter()
        .filter_map(|s| clean_name(&s))
        .filter(|s| seen.insert(s.to_lowercase()))
        .take(MAX_LIST)
        .collect()
}

pub fn igdb_page_url(raw: &str) -> Option<String> {
    if raw.len() > 512 {
        return None;
    }
    let url = url::Url::parse(raw.trim()).ok()?;
    let host_ok = matches!(url.host_str(), Some("igdb.com" | "www.igdb.com"));
    (url.scheme() == "https"
        && host_ok
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none())
    .then(|| url.to_string())
}

static BRACKETS: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"\([^()]*\)|\[[^\[\]]*\]|\{[^{}]*\}").unwrap());
static DEMO: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"(?i)(?:[\s:\-–—]+|^)(?:free\s+)?demo\b").unwrap());
static EDITION: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(
        r"(?i)[\s:\-–—,]+(?:the\s+)?(?:(?:game\s+of\s+the\s+year|goty|definitive|complete|deluxe|digital\s+deluxe|ultimate|gold|premium|standard|enhanced|special|anniversary|legendary|collector'?s|launch|day\s+one)\s+edition|goty|edition)\s*$",
    )
    .unwrap()
});

pub fn clean_title(title: &str) -> Option<String> {
    let base: String = title
        .chars()
        .filter(|c| !matches!(c, '™' | '®' | '©') && !is_hidden(*c))
        .map(|c| if c.is_control() || c == '_' { ' ' } else { c })
        .collect();
    let mut text = BRACKETS.replace_all(&base, " ").into_owned();
    text = DEMO.replace_all(&text, " ").into_owned();
    for _ in 0..3 {
        let next = EDITION.replace(&text, "").into_owned();
        if next == text {
            break;
        }
        text = next;
    }
    let collapse = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut cleaned = collapse(&text)
        .trim_matches(|c: char| c == '-' || c == ':' || c == ',' || c.is_whitespace())
        .to_string();
    if cleaned.is_empty() {
        cleaned = collapse(&base);
    }
    let cleaned: String = cleaned.chars().take(MAX_QUERY_CHARS).collect();
    (!cleaned.is_empty()).then_some(cleaned)
}

pub fn normalize(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

pub fn apicalypse_text(raw: &str) -> Option<String> {
    let text: String = raw
        .chars()
        .map(|c| {
            if c == '"' || c == '\\' || c.is_control() || is_hidden(c) {
                ' '
            } else {
                c
            }
        })
        .collect();
    let text: String = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_QUERY_CHARS)
        .collect();
    let text = text.trim().to_string();
    (!text.is_empty()).then_some(text)
}

pub fn query_by_id(id: u64, minimal: bool) -> String {
    let fields = if minimal {
        GAME_FIELDS_MINIMAL
    } else {
        GAME_FIELDS
    };
    format!("fields {fields}; where id = {id}; limit 1;")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceField {
    ExternalGameSource,
    Category,
}

impl SourceField {
    const ALL: [Self; 2] = [Self::ExternalGameSource, Self::Category];

    fn name(self) -> &'static str {
        match self {
            Self::ExternalGameSource => "external_game_source",
            Self::Category => "category",
        }
    }
}

pub fn query_steam_external(app_id: &str, field: SourceField) -> Option<String> {
    if app_id.is_empty() || app_id.len() > 12 || !app_id.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some(format!(
        "fields game; where uid = \"{app_id}\" & {} = {STEAM_SOURCE}; limit 5;",
        field.name()
    ))
}

pub fn query_search(text: &str, minimal: bool) -> Option<String> {
    let text = apicalypse_text(text)?;
    let fields = if minimal {
        SEARCH_FIELDS_MINIMAL
    } else {
        SEARCH_FIELDS
    };
    Some(format!(
        "search \"{text}\"; fields {fields}; limit {MAX_SEARCH_RESULTS};"
    ))
}

pub fn igdb_platform(system: &str) -> Option<u64> {
    Some(match system {
        "pc" => 6,
        "ps1" => 7,
        "ps2" => 8,
        "ps3" => 9,
        "ps4" => 48,
        "psp" => 38,
        "psvita" => 46,
        "gc" => 21,
        "wii" => 5,
        "wiiu" => 41,
        "switch" => 130,
        "n3ds" => 37,
        "nds" => 20,
        "gba" => 24,
        "gb" => 33,
        "n64" => 4,
        "snes" => 19,
        "nes" => 18,
        "genesis" => 29,
        "dreamcast" => 23,
        "saturn" => 32,
        "xbox" => 11,
        "xbox360" => 12,
        "arcade" => 52,
        _ => return None,
    })
}

pub fn platform_for(game: &Game) -> Option<u64> {
    if let Some(system) = game.routes.iter().find_map(|r| r.system.as_deref()) {
        return igdb_platform(system);
    }
    game.routes
        .iter()
        .any(|r| r.store != "Emulator" && r.source_id != "rom")
        .then_some(6)
}

fn as_id(value: &Value) -> Option<u64> {
    match value {
        Value::Number(n) => n.as_u64().filter(|id| *id > 0),
        Value::Object(map) => map.get("id").and_then(as_id),
        _ => None,
    }
}

fn str_field(obj: &Value, key: &str) -> Option<String> {
    obj.get(key).and_then(Value::as_str).map(str::to_owned)
}

pub fn rating(score: Option<&Value>, count: Option<&Value>) -> Option<Rating> {
    let score = score.and_then(Value::as_f64).filter(|s| s.is_finite())?;
    let count = count
        .and_then(Value::as_u64)
        .filter(|c| *c > 0)
        .map(|c| c.min(u32::MAX as u64) as u32);
    Some(Rating {
        score: score.round().clamp(0.0, 100.0) as u8,
        count,
    })
}

pub fn companies(value: Option<&Value>) -> (Vec<String>, Vec<String>) {
    let mut developers = Vec::new();
    let mut publishers = Vec::new();
    for item in value.and_then(Value::as_array).into_iter().flatten() {
        let Some(name) = item
            .get("company")
            .and_then(|c| c.get("name"))
            .and_then(Value::as_str)
        else {
            continue;
        };
        if item.get("developer").and_then(Value::as_bool) == Some(true) {
            developers.push(name.to_string());
        }
        if item.get("publisher").and_then(Value::as_bool) == Some(true) {
            publishers.push(name.to_string());
        }
    }
    (clean_list(developers), clean_list(publishers))
}

fn clean_countries(codes: impl IntoIterator<Item = u64>) -> Vec<u16> {
    let mut seen = HashSet::new();
    codes
        .into_iter()
        .filter(|c| (1..=MAX_COUNTRY).contains(c))
        .map(|c| c as u16)
        .filter(|c| seen.insert(*c))
        .take(MAX_LIST)
        .collect()
}

/// The countries of the developers (not the publishers).
pub fn developer_countries(value: Option<&Value>) -> Vec<u16> {
    clean_countries(
        value
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|item| item.get("developer").and_then(Value::as_bool) == Some(true))
            .filter_map(|item| item.get("company")?.get("country")?.as_u64()),
    )
}

fn names_of(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::Array(items)) => items.iter().filter_map(|i| str_field(i, "name")).collect(),
        Some(item @ Value::Object(_)) => str_field(item, "name").into_iter().collect(),
        _ => Vec::new(),
    }
}

/// Collections, then the main franchise, then the other franchises; a repeated name counts once.
pub fn series(value: &Value) -> Vec<String> {
    let mut all = names_of(value.get("collections"));
    all.extend(names_of(value.get("franchise")));
    all.extend(names_of(value.get("franchises")));
    clean_list(all)
}

fn release_ms(value: Option<&Value>) -> Option<i64> {
    value
        .and_then(Value::as_i64)
        .filter(|s| (-2_300_000_000..100_000_000_000).contains(s))
        .map(|s| s * 1000)
}

pub fn parse_game(value: &Value) -> Option<GameMetadata> {
    let igdb_id = value.get("id").and_then(as_id)?;
    let name = clean_name(value.get("name")?.as_str()?)?;
    let genres = value
        .get("genres")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|g| str_field(g, "name"));
    let (developers, publishers) = companies(value.get("involved_companies"));
    Some(GameMetadata {
        igdb_id,
        name,
        summary: str_field(value, "summary").and_then(|s| clean_text(&s, MAX_TEXT_BYTES)),
        storyline: str_field(value, "storyline").and_then(|s| clean_text(&s, MAX_TEXT_BYTES)),
        genres: clean_list(genres),
        developers,
        publishers,
        critic_rating: rating(
            value.get("aggregated_rating"),
            value.get("aggregated_rating_count"),
        ),
        user_rating: rating(value.get("rating"), value.get("rating_count")),
        release_date: release_ms(value.get("first_release_date")),
        url: str_field(value, "url").and_then(|u| igdb_page_url(&u)),
        screenshots: image_ids_field(value.get("screenshots")),
        artworks: image_ids_field(value.get("artworks")),
        time_to_beat: None,
        series: series(value),
        developer_countries: developer_countries(value.get("involved_companies")),
        shape: CACHE_SHAPE,
    })
}

fn json_array(body: &str) -> Result<Vec<Value>, IgdbError> {
    match serde_json::from_str::<Value>(body) {
        Ok(Value::Array(items)) => Ok(items),
        Ok(_) => Err(IgdbError::Invalid("expected a list.")),
        Err(_) => Err(IgdbError::Invalid("the response is not valid JSON.")),
    }
}

pub fn parse_games(body: &str) -> Result<Option<GameMetadata>, IgdbError> {
    Ok(json_array(body)?.iter().find_map(parse_game))
}

pub fn parse_external(body: &str) -> Result<Option<u64>, IgdbError> {
    Ok(json_array(body)?
        .iter()
        .find_map(|item| item.get("game").and_then(as_id)))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub id: u64,
    pub name: String,
    pub platforms: Vec<u64>,
    pub platform_names: Vec<String>,
    pub kind: Option<u64>,
    pub version_parent: bool,
    pub release_date: Option<i64>,
}

impl Candidate {
    fn is_main(&self) -> bool {
        self.kind.is_none_or(|k| matches!(k, 0 | 8 | 9 | 10 | 11)) && !self.version_parent
    }
}

fn kind_of(value: &Value) -> Option<u64> {
    match value {
        Value::Number(n) => n.as_u64(),
        Value::Object(map) => map.get("id").and_then(Value::as_u64),
        _ => None,
    }
}

pub fn parse_candidates(body: &str) -> Result<Vec<Candidate>, IgdbError> {
    Ok(json_array(body)?
        .iter()
        .filter_map(|item| {
            let id = item.get("id").and_then(as_id)?;
            let name = clean_name(item.get("name")?.as_str()?)?;
            let platforms = item.get("platforms").and_then(Value::as_array);
            Some(Candidate {
                id,
                name,
                platforms: platforms.into_iter().flatten().filter_map(as_id).collect(),
                platform_names: clean_list(
                    platforms
                        .into_iter()
                        .flatten()
                        .filter_map(|p| str_field(p, "abbreviation")),
                ),
                kind: item
                    .get("game_type")
                    .and_then(kind_of)
                    .or_else(|| item.get("category").and_then(kind_of)),
                version_parent: item.get("version_parent").and_then(as_id).is_some(),
                release_date: release_ms(item.get("first_release_date")),
            })
        })
        .collect())
}

fn name_score(candidate: &str, wanted: &[String]) -> u32 {
    let name = normalize(candidate);
    if name.is_empty() {
        return 0;
    }
    if wanted.first() == Some(&name) {
        return 4;
    }
    if wanted.contains(&name) {
        return 3;
    }
    let contains = |a: &str, b: &str| b.chars().count() >= 4 && a.contains(b);
    if wanted
        .iter()
        .any(|w| !w.is_empty() && (contains(w, &name) || contains(&name, w)))
    {
        1
    } else {
        0
    }
}

pub fn best_match(
    original: &str,
    cleaned: &str,
    platform: Option<u64>,
    candidates: &[Candidate],
) -> Option<u64> {
    let symbols: String = original
        .chars()
        .filter(|c| !matches!(c, '™' | '®' | '©'))
        .collect();
    let wanted = vec![
        normalize(&BRACKETS.replace_all(&symbols, " ")),
        normalize(cleaned),
    ];
    if wanted.iter().all(|w| w.is_empty()) {
        return None;
    }
    candidates
        .iter()
        .enumerate()
        .filter_map(|(index, c)| {
            let name = name_score(&c.name, &wanted);
            if name == 0 {
                return None;
            }
            let mut score = name as i64 * 100;
            if platform.is_some_and(|p| c.platforms.contains(&p)) {
                score += 30;
            }
            score += if c.is_main() { 20 } else { -20 };
            Some((score, std::cmp::Reverse(index), c.id))
        })
        .max()
        .map(|(_, _, id)| id)
}

impl From<&Candidate> for SearchResult {
    fn from(c: &Candidate) -> Self {
        Self {
            igdb_id: c.id,
            name: c.name.clone(),
            release_date: c.release_date,
            platforms: c.platform_names.clone(),
            main_game: c.is_main(),
        }
    }
}

pub fn token_form(client_id: &str, client_secret: &str) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .append_pair("client_id", client_id)
        .append_pair("client_secret", client_secret)
        .append_pair("grant_type", "client_credentials")
        .finish()
}

pub fn parse_token(body: &str) -> Result<(String, Duration), IgdbError> {
    let value: Value = serde_json::from_str(body)
        .map_err(|_| IgdbError::Invalid("the token response is not valid JSON."))?;
    let token = value
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty() && t.len() <= 512 && t.chars().all(|c| c.is_ascii_graphic()))
        .ok_or(IgdbError::Invalid(
            "the token response has no usable token.",
        ))?;
    let seconds = value
        .get("expires_in")
        .and_then(Value::as_u64)
        .unwrap_or(3600)
        .clamp(60, 90 * 24 * 3600);
    Ok((token.to_string(), Duration::from_secs(seconds)))
}

struct CachedToken {
    client_id: String,
    token: String,
    expires_at: Instant,
}

#[derive(Default)]
pub struct TokenCache {
    inner: StdMutex<Option<CachedToken>>,
}

impl TokenCache {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<CachedToken>> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn get(&self, client_id: &str, now: Instant) -> Option<String> {
        self.lock()
            .as_ref()
            .filter(|t| t.client_id == client_id && now + TOKEN_MARGIN < t.expires_at)
            .map(|t| t.token.clone())
    }

    pub fn set(&self, client_id: &str, token: String, lifetime: Duration, now: Instant) {
        *self.lock() = Some(CachedToken {
            client_id: client_id.to_string(),
            token,
            expires_at: now + lifetime,
        });
    }

    pub fn clear(&self) {
        *self.lock() = None;
    }

    fn raw(&self) -> Option<String> {
        self.lock().as_ref().map(|t| t.token.clone())
    }
}

#[derive(Default)]
pub struct RateLimiter {
    next: tokio::sync::Mutex<Option<Instant>>,
}

impl RateLimiter {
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

    async fn delay(&self, by: Duration) {
        let mut next = self.next.lock().await;
        let at = Instant::now() + by;
        if next.is_none_or(|n| n < at) {
            *next = Some(at);
        }
    }
}

#[derive(Default)]
pub struct IgdbState {
    pub token: TokenCache,
    limiter: RateLimiter,
    token_fetch: tokio::sync::Mutex<()>,
    in_flight: StdMutex<HashSet<String>>,
    failed: StdMutex<HashMap<String, Instant>>,
    bulk_running: AtomicBool,
    bulk_cancel: AtomicBool,
    progress: StdMutex<BulkProgress>,
    rejected: StdMutex<Option<(Instant, IgdbError)>>,
    images_tried: StdMutex<HashMap<String, Instant>>,
}

impl IgdbState {
    fn begin(&self, game_id: &str) -> bool {
        self.in_flight
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(game_id.to_string())
    }

    fn end(&self, game_id: &str) {
        self.in_flight
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(game_id);
    }

    pub(crate) fn is_in_flight(&self, game_id: &str) -> bool {
        self.in_flight
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .contains(game_id)
    }

    fn recently_failed(&self, game_id: &str) -> bool {
        self.failed
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(game_id)
            .is_some_and(|at| at.elapsed() < FAILURE_COOLDOWN)
    }

    fn set_failed(&self, game_id: &str, failed: bool) {
        let mut map = self.failed.lock().unwrap_or_else(|p| p.into_inner());
        if failed {
            map.insert(game_id.to_string(), Instant::now());
        } else {
            map.remove(game_id);
        }
    }

    fn rejection(&self, now: Instant) -> Option<IgdbError> {
        self.rejected
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
            .filter(|(at, _)| now.duration_since(*at) < REJECTED_COOLDOWN)
            .map(|(_, e)| e.clone())
    }

    fn set_rejected(&self, error: IgdbError, now: Instant) {
        self.token.clear();
        *self.rejected.lock().unwrap_or_else(|p| p.into_inner()) = Some((now, error));
    }

    pub fn reset(&self) {
        self.token.clear();
        *self.rejected.lock().unwrap_or_else(|p| p.into_inner()) = None;
        self.failed
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
    }
}

#[derive(Clone, Debug)]
pub struct Endpoints {
    token: url::Url,
    api: url::Url,
    https_only: bool,
    retry_delays: Vec<Duration>,
    spacing: Duration,
}

impl Endpoints {
    pub fn production() -> Self {
        Self {
            token: url::Url::parse(TOKEN_URL).expect("valid token URL"),
            api: url::Url::parse(API_BASE).expect("valid API base"),
            https_only: true,
            retry_delays: RETRY_DELAYS.to_vec(),
            spacing: REQUEST_SPACING,
        }
    }

    #[cfg(test)]
    fn local(base: &str) -> Self {
        Self {
            token: url::Url::parse(&format!("{base}/oauth2/token")).unwrap(),
            api: url::Url::parse(&format!("{base}/v4")).unwrap(),
            https_only: false,
            retry_delays: vec![Duration::from_millis(10), Duration::from_millis(10)],
            spacing: Duration::from_millis(1),
        }
    }

    fn api_url(&self, endpoint: &str) -> url::Url {
        let mut url = self.api.clone();
        url.path_segments_mut()
            .expect("API base has a path")
            .push(endpoint);
        url
    }
}

pub struct Api<'a> {
    http: reqwest::Client,
    endpoints: Endpoints,
    client_id: String,
    secret: String,
    state: &'a IgdbState,
}

async fn read_capped(mut response: reqwest::Response) -> Result<String, IgdbError> {
    if response
        .content_length()
        .is_some_and(|len| len as usize > MAX_RESPONSE_BYTES)
    {
        return Err(IgdbError::Invalid("the response is too large."));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| IgdbError::Network(e.without_url().to_string()))?
    {
        if body.len() + chunk.len() > MAX_RESPONSE_BYTES {
            return Err(IgdbError::Invalid("the response is too large."));
        }
        body.extend_from_slice(&chunk);
    }
    String::from_utf8(body).map_err(|_| IgdbError::Invalid("the response is not text."))
}

impl<'a> Api<'a> {
    pub fn new(
        endpoints: Endpoints,
        client_id: String,
        secret: String,
        state: &'a IgdbState,
    ) -> Result<Self> {
        if endpoints.https_only {
            let allowed = |u: &url::Url| {
                u.scheme() == "https" && u.host_str().is_some_and(|h| HOSTS.contains(&h))
            };
            if !allowed(&endpoints.token) || !allowed(&endpoints.api) {
                bail!("IGDB requests may only go to id.twitch.tv and api.igdb.com.");
            }
        }
        let http = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .connect_timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .https_only(endpoints.https_only)
            .user_agent(concat!("GameLobbies/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| anyhow!("Could not start the IGDB client: {}", e.without_url()))?;
        Ok(Self {
            http,
            endpoints,
            client_id,
            secret,
            state,
        })
    }

    fn redact(&self, message: String) -> String {
        let mut message = message;
        let token = self.state.token.raw();
        for value in [Some(self.secret.as_str()), token.as_deref()]
            .into_iter()
            .flatten()
        {
            if value.len() >= 4 {
                message = message.replace(value, "[redacted]");
            }
        }
        if self.client_id.len() >= 4 {
            message = message.replace(&self.client_id, "[client id]");
        }
        message
    }

    fn network(&self, error: reqwest::Error) -> IgdbError {
        IgdbError::Network(self.redact(error.without_url().to_string()))
    }

    async fn fetch_token(&self) -> Result<(String, Duration), IgdbError> {
        self.state.limiter.wait(self.endpoints.spacing).await;
        let response = self
            .http
            .post(self.endpoints.token.clone())
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            )
            .header(reqwest::header::ACCEPT, "application/json")
            .body(token_form(&self.client_id, &self.secret))
            .send()
            .await
            .map_err(|e| self.network(e))?;
        match response.status().as_u16() {
            200..=299 => parse_token(&read_capped(response).await?),
            400 | 401 | 403 => Err(IgdbError::BadCredentials),
            429 => Err(IgdbError::RateLimited),
            code => Err(IgdbError::Http(code)),
        }
    }

    async fn token(&self) -> Result<String, IgdbError> {
        if let Some(rejected) = self.state.rejection(Instant::now()) {
            return Err(rejected);
        }
        if let Some(token) = self.state.token.get(&self.client_id, Instant::now()) {
            return Ok(token);
        }
        let _guard = self.state.token_fetch.lock().await;
        if let Some(rejected) = self.state.rejection(Instant::now()) {
            return Err(rejected);
        }
        if let Some(token) = self.state.token.get(&self.client_id, Instant::now()) {
            return Ok(token);
        }
        let (token, lifetime) = match self.fetch_token().await {
            Ok(fetched) => fetched,
            Err(IgdbError::BadCredentials) => {
                self.state
                    .set_rejected(IgdbError::BadCredentials, Instant::now());
                return Err(IgdbError::BadCredentials);
            }
            Err(e) => return Err(e),
        };
        self.state
            .token
            .set(&self.client_id, token.clone(), lifetime, Instant::now());
        Ok(token)
    }

    pub async fn post(&self, endpoint: &str, body: &str) -> Result<String, IgdbError> {
        let url = self.endpoints.api_url(endpoint);
        let mut renewed = false;
        let mut delays = self.endpoints.retry_delays.iter();
        loop {
            let token = self.token().await?;
            self.state.limiter.wait(self.endpoints.spacing).await;
            let response = self
                .http
                .post(url.clone())
                .header("Client-ID", &self.client_id)
                .bearer_auth(&token)
                .header(reqwest::header::ACCEPT, "application/json")
                .header(reqwest::header::CONTENT_TYPE, "text/plain")
                .body(body.to_string())
                .send()
                .await
                .map_err(|e| self.network(e))?;
            match response.status().as_u16() {
                200..=299 => return read_capped(response).await,
                401 if !renewed => {
                    renewed = true;
                    self.state.token.clear();
                }
                401 => {
                    self.state
                        .set_rejected(IgdbError::Unauthorized, Instant::now());
                    return Err(IgdbError::Unauthorized);
                }
                429 => match delays.next() {
                    Some(delay) => self.state.limiter.delay(*delay).await,
                    None => return Err(IgdbError::RateLimited),
                },
                400 => return Err(IgdbError::BadRequest),
                403 => return Err(IgdbError::Forbidden),
                code => return Err(IgdbError::Http(code)),
            }
        }
    }

    pub async fn game(&self, igdb_id: u64) -> Result<Option<GameMetadata>, IgdbError> {
        let body = match self.post("games", &query_by_id(igdb_id, false)).await {
            Err(IgdbError::BadRequest) => {
                log::warn!(
                    "IGDB rejected the full field list; asking without series and countries."
                );
                self.post("games", &query_by_id(igdb_id, true)).await?
            }
            other => other?,
        };
        let Some(mut metadata) = parse_games(&body)? else {
            return Ok(None);
        };
        metadata.time_to_beat = self.time_to_beat(metadata.igdb_id).await?;
        Ok(Some(metadata))
    }

    pub async fn time_to_beat(&self, igdb_id: u64) -> Result<Option<TimeToBeat>, IgdbError> {
        match self
            .post("game_time_to_beats", &query_time_to_beat(igdb_id))
            .await
        {
            Ok(body) => Ok(parse_time_to_beat(&body).unwrap_or(None)),
            Err(IgdbError::BadRequest | IgdbError::Http(404)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub async fn steam_game(&self, app_id: &str) -> Result<Option<u64>, IgdbError> {
        for field in SourceField::ALL {
            let Some(query) = query_steam_external(app_id, field) else {
                return Ok(None);
            };
            match self.post("external_games", &query).await {
                Ok(body) => {
                    if let Some(id) = parse_external(&body)? {
                        return Ok(Some(id));
                    }
                }
                Err(IgdbError::BadRequest) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(None)
    }

    pub async fn search(&self, text: &str) -> Result<Vec<Candidate>, IgdbError> {
        let Some(query) = query_search(text, false) else {
            return Ok(Vec::new());
        };
        match self.post("games", &query).await {
            Ok(body) => parse_candidates(&body),
            Err(IgdbError::BadRequest) => {
                let query = query_search(text, true).expect("same text");
                parse_candidates(&self.post("games", &query).await?)
            }
            Err(e) => Err(e),
        }
    }

    pub async fn match_game(&self, game: &Game) -> Result<Option<u64>, IgdbError> {
        if let Some(app_id) = steam_app_id(game) {
            if let Some(id) = self.steam_game(app_id).await? {
                return Ok(Some(id));
            }
        }
        let Some(title) = clean_title(&game.title) else {
            return Ok(None);
        };
        let candidates = self.search(&title).await?;
        Ok(best_match(
            &game.title,
            &title,
            platform_for(game),
            &candidates,
        ))
    }
}

pub fn is_fresh(cached: &CachedMetadata, now: i64) -> bool {
    let ttl = if cached.igdb_id.is_some() {
        METADATA_TTL_MS
    } else {
        MISS_TTL_MS
    };
    let current_shape = cached.igdb_id.is_none() || cached_shape(cached) >= CACHE_SHAPE;
    current_shape && cached.fetched_at <= now + FUTURE_SKEW_MS && now - cached.fetched_at < ttl
}

fn cached_shape(cached: &CachedMetadata) -> u32 {
    cached
        .json
        .as_deref()
        .and_then(|j| serde_json::from_str::<Value>(j).ok())
        .and_then(|v| v.get("shape").and_then(Value::as_u64))
        .map_or(0, |s| s.min(u32::MAX as u64) as u32)
}

#[derive(Debug, Clone, PartialEq)]
pub enum Plan {
    ById { igdb_id: u64, source: String },
    Match,
}

pub fn plan(cached: Option<&CachedMetadata>) -> Plan {
    match cached {
        Some(CachedMetadata {
            igdb_id: Some(id),
            source,
            ..
        }) if *id > 0 => Plan::ById {
            igdb_id: *id as u64,
            source: if source == "user" { "user" } else { "auto" }.into(),
        },
        _ => Plan::Match,
    }
}

fn entry(metadata: Option<&GameMetadata>, source: &str, now: i64) -> Result<CachedMetadata> {
    Ok(CachedMetadata {
        igdb_id: metadata.map(|m| m.igdb_id as i64),
        json: metadata.map(serde_json::to_string).transpose()?,
        fetched_at: now,
        source: source.to_string(),
    })
}

fn view(
    cached: Option<CachedMetadata>,
    configured: bool,
    pending: bool,
    resolve: &dyn Fn(&str) -> String,
) -> MetadataView {
    let Some(cached) = cached else {
        return MetadataView {
            configured,
            pending,
            ..Default::default()
        };
    };
    let metadata = cached
        .json
        .as_deref()
        .and_then(|j| serde_json::from_str::<GameMetadata>(j).ok())
        .and_then(GameMetadata::cleaned);
    MetadataView {
        configured,
        pending,
        checked: true,
        source: metadata.as_ref().map(|_| cached.source.clone()),
        images: metadata
            .as_ref()
            .map(|m| image_views(m, resolve))
            .unwrap_or_default(),
        time_to_beat: metadata
            .as_ref()
            .and_then(|m| m.time_to_beat.as_ref())
            .map(time_to_beat_view),
        metadata,
        fetched_at: Some(cached.fetched_at),
    }
}

/// The stored details marked as checked now, for a game IGDB no longer returns: nothing the user sees is
/// lost, and the game isn't asked for again on every visit.
fn keep_stored(cached: &CachedMetadata, now: i64) -> Option<CachedMetadata> {
    let mut json: Value = serde_json::from_str(cached.json.as_deref()?).ok()?;
    json.as_object_mut()?
        .insert("shape".into(), CACHE_SHAPE.into());
    Some(CachedMetadata {
        json: Some(json.to_string()),
        fetched_at: now,
        ..cached.clone()
    })
}

pub async fn refresh_game(api: &Api<'_>, conn: &db::Db, game: &Game) -> Result<RefreshOutcome> {
    let cached = db::cached_metadata(&conn.lock(), &game.id)?;
    let (metadata, source) = match plan(cached.as_ref()) {
        Plan::ById { igdb_id, source } => match api.game(igdb_id).await? {
            Some(metadata) => (Some(metadata), source),
            None => {
                if let Some(kept) = cached.as_ref().and_then(|c| keep_stored(c, now_ms())) {
                    db::put_metadata(&conn.lock(), &game.id, &kept)?;
                } else if source != "user" {
                    db::put_metadata(&conn.lock(), &game.id, &entry(None, &source, now_ms())?)?;
                }
                return Ok(RefreshOutcome {
                    found: false,
                    changed: false,
                });
            }
        },
        Plan::Match => match api.match_game(game).await? {
            Some(id) => (api.game(id).await?, "auto".to_string()),
            None => (None, "auto".to_string()),
        },
    };
    let found = metadata.is_some();
    let row = entry(metadata.as_ref(), &source, now_ms())?;
    let changed = db::put_metadata(&conn.lock(), &game.id, &row)?;
    Ok(RefreshOutcome { found, changed })
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RefreshOutcome {
    pub found: bool,
    pub changed: bool,
}

fn credentials(state: &AppState) -> Result<Option<(String, String)>> {
    secrets::get_igdb_credentials(state)
}

fn api<'a>(state: &'a AppState) -> Result<Api<'a>> {
    let (id, secret) = credentials(state)?.ok_or_else(|| anyhow!(NO_CREDENTIALS))?;
    Api::new(Endpoints::production(), id, secret, &state.igdb)
}

pub fn status(state: &AppState) -> Result<CredentialStatus> {
    Ok(CredentialStatus {
        client_id_set: secrets::has_igdb_client_id(state)?,
        client_secret_set: secrets::has_igdb_client_secret(state)?,
    })
}

fn configured(state: &AppState) -> bool {
    status(state).is_ok_and(|s| s.client_id_set && s.client_secret_set)
}

pub fn save_credentials(
    state: &AppState,
    client_id: &str,
    secret: &str,
) -> Result<CredentialStatus> {
    secrets::set_igdb_credentials(state, client_id, secret)?;
    state.igdb.reset();
    status(state)
}

pub fn clear_credentials(state: &AppState) -> Result<CredentialStatus> {
    secrets::clear_igdb_credentials(state)?;
    state.igdb.reset();
    status(state)
}

pub async fn test(state: &AppState) -> TestResult {
    let fail = |message: String| TestResult { ok: false, message };
    let api = match api(state) {
        Ok(api) => api,
        Err(e) => return fail(e.to_string()),
    };
    state.igdb.token.clear();
    match api.post("games", "fields name; limit 1;").await {
        Ok(body) => match json_array(&body) {
            Ok(_) => TestResult {
                ok: true,
                message: WORKS.into(),
            },
            Err(e) => fail(api.redact(e.to_string())),
        },
        Err(e) => fail(api.redact(e.to_string())),
    }
}

fn emit_metadata(app: &AppHandle, game_id: &str, changed: bool) {
    let _ = app.emit("igdb:metadata", MetadataEvent { game_id, changed });
}

fn spawn_refresh(app: &AppHandle, game: Game) -> bool {
    let state = app.state::<AppState>();
    if !state.igdb.begin(&game.id) {
        return false;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let result = async {
            let api = api(&state)?;
            refresh_game(&api, &state.db, &game).await
        }
        .await;
        state.igdb.end(&game.id);
        match result {
            Ok(outcome) => {
                state.igdb.set_failed(&game.id, false);
                emit_metadata(&app, &game.id, outcome.changed);
            }
            Err(e) => {
                state.igdb.set_failed(&game.id, true);
                log::warn!("IGDB metadata lookup failed: {e:#}");
                emit_metadata(&app, &game.id, false);
            }
        }
    });
    true
}

pub fn get(app: &AppHandle, game_id: &str) -> Result<MetadataView> {
    let state = app.state::<AppState>();
    let (game, cached) = {
        let conn = state.db.lock();
        (
            db::get_game(&conn, game_id)?,
            db::cached_metadata(&conn, game_id)?,
        )
    };
    let Some(game) = game else {
        return Ok(MetadataView::default());
    };
    let configured = configured(&state);
    let stale = cached.as_ref().is_none_or(|c| !is_fresh(c, now_ms()));
    let mut pending = state.igdb.is_in_flight(game_id);
    if configured && stale && !pending && !state.igdb.recently_failed(game_id) {
        pending = spawn_refresh(app, game);
    }
    let view = resolved_view(&state, cached, configured, pending);
    spawn_image_cache(app, game_id, &view);
    Ok(view)
}

fn resolved_view(
    state: &AppState,
    cached: Option<CachedMetadata>,
    configured: bool,
    pending: bool,
) -> MetadataView {
    let conn = state.db.lock();
    let covers_dir = state.covers_dir();
    view(cached, configured, pending, &|url| {
        crate::covercache::cached_value(&conn, &covers_dir, url)
    })
}

fn spawn_image_cache(app: &AppHandle, game_id: &str, view: &MetadataView) {
    let remote: Vec<String> = view
        .images
        .iter()
        .flat_map(|i| [&i.thumb, &i.full])
        .filter(|v| crate::covercache::needs_caching(Some(v)))
        .cloned()
        .collect();
    if remote.is_empty() {
        return;
    }
    let state = app.state::<AppState>();
    {
        let mut tried = state
            .igdb
            .images_tried
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        if tried
            .get(game_id)
            .is_some_and(|at| at.elapsed() < IMAGE_RETRY_AFTER)
        {
            return;
        }
        tried.insert(game_id.to_string(), Instant::now());
    }
    let app = app.clone();
    let game_id = game_id.to_string();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let mut cached_any = false;
        for url in remote {
            let Some(file) = crate::covercache::download_now(&state, &url).await else {
                continue;
            };
            let conn = state.db.lock();
            match crate::covercache::adopt(&conn, &state.covers_dir(), &url, Some(&file)) {
                Ok(value) if value != url => cached_any = true,
                Ok(_) => {}
                Err(e) => log::warn!("Could not record an IGDB image: {e:#}"),
            }
        }
        if cached_any {
            emit_metadata(&app, &game_id, true);
        }
    });
}

pub async fn search(
    state: &AppState,
    game_id: &str,
    text: Option<&str>,
) -> Result<Vec<SearchResult>> {
    let game =
        db::get_game(&state.db.lock(), game_id)?.ok_or_else(|| anyhow!("Game not found."))?;
    let wanted = match text.map(str::trim).filter(|t| !t.is_empty()) {
        Some(text) => apicalypse_text(text),
        None => clean_title(&game.title),
    };
    let Some(wanted) = wanted else {
        return Ok(Vec::new());
    };
    let api = api(state)?;
    let candidates = api
        .search(&wanted)
        .await
        .map_err(|e| anyhow!(api.redact(e.to_string())))?;
    Ok(candidates.iter().map(SearchResult::from).collect())
}

fn rename_to_match(conn: &rusqlite::Connection, game_id: &str, name: &str) -> Result<bool> {
    let Some(name) = clean_name(name) else {
        return Ok(false);
    };
    let Some(game) = db::get_game(conn, game_id)? else {
        return Ok(false);
    };
    if game.title == name {
        return Ok(false);
    }
    db::save_patch(
        conn,
        &crate::types::GamePatch {
            title: Some(name),
            ..crate::types::GamePatch::new(game_id.to_string())
        },
    )?;
    Ok(true)
}

pub async fn choose(app: &AppHandle, game_id: &str, igdb_id: u64) -> Result<MetadataView> {
    if igdb_id == 0 || igdb_id > i64::MAX as u64 {
        bail!("That IGDB game id is not valid.");
    }
    let state = app.state::<AppState>();
    if db::get_game(&state.db.lock(), game_id)?.is_none() {
        bail!("Game not found.");
    }
    let api = api(&state)?;
    let metadata = api
        .game(igdb_id)
        .await
        .map_err(|e| anyhow!(api.redact(e.to_string())))?
        .ok_or_else(|| anyhow!("IGDB has no game with that id."))?;
    let row = entry(Some(&metadata), "user", now_ms())?;
    let renamed;
    let cached = {
        let conn = state.db.lock();
        if !db::put_metadata(&conn, game_id, &row)? {
            bail!("Game not found.");
        }
        renamed = rename_to_match(&conn, game_id, &metadata.name)?;
        db::cached_metadata(&conn, game_id)?
    };
    state.igdb.set_failed(game_id, false);
    state
        .igdb
        .images_tried
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .remove(game_id);
    emit_metadata(app, game_id, true);
    if renamed {
        let _ = app.emit("library:changed", ());
    }
    let view = resolved_view(&state, cached, true, false);
    spawn_image_cache(app, game_id, &view);
    Ok(view)
}

pub fn reset_match(app: &AppHandle, game_id: &str) -> Result<MetadataView> {
    let state = app.state::<AppState>();
    db::delete_metadata(&state.db.lock(), game_id)?;
    state.igdb.set_failed(game_id, false);
    emit_metadata(app, game_id, true);
    get(app, game_id)
}

fn set_progress(app: &AppHandle, state: &AppState, progress: &BulkProgress) {
    *state
        .igdb
        .progress
        .lock()
        .unwrap_or_else(|p| p.into_inner()) = progress.clone();
    let _ = app.emit("igdb:progress", progress);
}

pub fn progress(state: &AppState) -> BulkProgress {
    state
        .igdb
        .progress
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .clone()
}

pub fn cancel_all(state: &AppState) {
    if state.igdb.bulk_running.load(Ordering::SeqCst) {
        state.igdb.bulk_cancel.store(true, Ordering::SeqCst);
    }
}

fn is_outage(error: &anyhow::Error) -> bool {
    matches!(
        error.downcast_ref::<IgdbError>(),
        Some(IgdbError::Network(_)) | Some(IgdbError::Http(500..=599))
    )
}

pub async fn bulk_fetch(
    api: &Api<'_>,
    db: &db::Db,
    games: &[Game],
    start: BulkProgress,
    mut report: impl FnMut(Option<&BulkProgress>, Option<&str>),
) -> BulkProgress {
    let state = api.state;
    let mut progress = start;
    let mut outages = 0;
    for game in games {
        if state.bulk_cancel.load(Ordering::SeqCst) {
            progress.message = Some("Cancelled.".into());
            break;
        }
        if state.begin(&game.id) {
            let result = refresh_game(api, db, game).await;
            state.end(&game.id);
            match result {
                Ok(outcome) => {
                    outages = 0;
                    if outcome.found {
                        progress.updated += 1;
                    } else {
                        progress.not_found += 1;
                    }
                    if outcome.changed {
                        report(None, Some(&game.id));
                    }
                }
                Err(e) => {
                    progress.failed += 1;
                    let fatal = matches!(
                        e.downcast_ref::<IgdbError>(),
                        Some(
                            IgdbError::BadCredentials
                                | IgdbError::Unauthorized
                                | IgdbError::RateLimited
                        )
                    );
                    outages = if is_outage(&e) { outages + 1 } else { 0 };
                    if fatal || outages >= MAX_CONSECUTIVE_FAILURES {
                        let reason = api.redact(e.to_string());
                        progress.message = Some(if fatal {
                            reason
                        } else {
                            format!(
                                "Stopped after {MAX_CONSECUTIVE_FAILURES} failed requests in a row. {reason}"
                            )
                        });
                        progress.done += 1;
                        break;
                    }
                }
            }
        }
        progress.done += 1;
        report(Some(&progress), None);
    }
    progress
}

pub fn fetch_all(app: &AppHandle) -> Result<BulkProgress> {
    let state = app.state::<AppState>();
    if !configured(&state) {
        bail!(NO_CREDENTIALS);
    }
    if state.igdb.bulk_running.swap(true, Ordering::SeqCst) {
        bail!("An IGDB metadata fetch is already running.");
    }
    state.igdb.bulk_cancel.store(false, Ordering::SeqCst);
    let now = now_ms();
    let games: Vec<Game> = {
        let conn = state.db.lock();
        let games = match db::all_games(&conn) {
            Ok(games) => games,
            Err(e) => {
                state.igdb.bulk_running.store(false, Ordering::SeqCst);
                return Err(e);
            }
        };
        games
            .into_iter()
            .filter(|g| {
                db::cached_metadata(&conn, &g.id)
                    .ok()
                    .flatten()
                    .is_none_or(|c| !is_fresh(&c, now))
            })
            .collect()
    };
    let start = BulkProgress {
        running: true,
        total: games.len(),
        ..Default::default()
    };
    set_progress(app, &state, &start);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let mut progress = match api(&state) {
            Ok(api) => {
                bulk_fetch(&api, &state.db, &games, start, |progress, changed| {
                    if let Some(game_id) = changed {
                        emit_metadata(&app, game_id, true);
                    }
                    if let Some(progress) = progress {
                        set_progress(&app, &state, progress);
                    }
                })
                .await
            }
            Err(e) => BulkProgress {
                message: Some(e.to_string()),
                ..start
            },
        };
        progress.running = false;
        state.igdb.bulk_running.store(false, Ordering::SeqCst);
        state.igdb.bulk_cancel.store(false, Ordering::SeqCst);
        set_progress(&app, &state, &progress);
    });
    Ok(progress(&state))
}

#[cfg(test)]
#[path = "igdb.tests.rs"]
mod tests;
