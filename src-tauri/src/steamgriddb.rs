// SteamGridDB cover art (https://www.steamgriddb.com/api/v2) and its renderer-facing commands.
// The key comes from `secrets` and is only ever sent in the `Authorization: Bearer` header;
// requests don't follow redirects (so the header can't be forwarded) and errors carry no URLs or
// bodies. The renderer only learns `{ keySet }`. Paging is 0-based with at most `MAX_PAGE`; grid
// requests follow the user's settings (`GridPrefs`).

use crate::db;
use crate::secrets::{get_steamgriddb_api_key, has_steamgriddb_api_key};
use crate::state::AppState;
use crate::types::{non_empty, Game, GamePatch, Settings, STEAM_GRID_DB_STYLES};
use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fmt;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

const API: &str = "https://www.steamgriddb.com/api/v2";
const DIMENSIONS: &str = "600x900,342x482,660x930";
pub const MAX_CANDIDATES: usize = 30;
pub const PAGE_SIZE: u32 = 50;
pub const MAX_PAGE: u32 = 50;
pub const MAX_ART_CANDIDATES: usize = 10;
const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
const MAX_REPORTED_ERRORS: usize = 50;
const BULK_DELAY: Duration = Duration::from_millis(350);
const NO_KEY: &str = "Add a SteamGridDB API key in Settings first.";
const NO_SAVED_KEY: &str = "No SteamGridDB key is saved.";
const KEY_WORKS: &str = "SteamGridDB key works.";

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Cover {
    pub id: u64,
    pub url: String,
    pub thumb: String,
    pub width: u32,
    pub height: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upvotes: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub downvotes: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FetchSummary {
    pub updated: usize,
    pub not_found: usize,
    pub errors: Vec<String>,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CoverPage {
    pub covers: Vec<Cover>,
    pub page: u32,
    pub has_more: bool,
}

pub fn validate_page(page: Option<u32>) -> Result<u32> {
    let page = page.unwrap_or(0);
    if page > MAX_PAGE {
        bail!("The page must be between 0 and {MAX_PAGE}.");
    }
    Ok(page)
}

pub fn paged(mut pairs: Vec<(&'static str, String)>, page: u32) -> Vec<(&'static str, String)> {
    pairs.push(("limit", PAGE_SIZE.to_string()));
    pairs.push(("page", page.to_string()));
    pairs
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct KeyStatus {
    pub key_set: bool,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct KeyTest {
    pub ok: bool,
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct GridPrefs {
    pub styles: Vec<&'static str>,
    pub animated: bool,
    pub nsfw: bool,
    pub humor: bool,
}

impl GridPrefs {
    pub fn from_settings(settings: &Settings) -> Self {
        Self {
            styles: STEAM_GRID_DB_STYLES
                .iter()
                .copied()
                .filter(|known| settings.steam_grid_db_styles.iter().any(|s| s == known))
                .collect(),
            animated: settings.steam_grid_db_animated,
            nsfw: settings.steam_grid_db_nsfw,
            humor: settings.steam_grid_db_humor,
        }
    }

    pub fn query(&self) -> Vec<(&'static str, String)> {
        let mut pairs = vec![("dimensions", DIMENSIONS.to_string())];
        if !self.styles.is_empty() {
            pairs.push(("styles", self.styles.join(",")));
        }
        let types = if self.animated {
            "static,animated"
        } else {
            "static"
        };
        pairs.push(("types", types.into()));
        pairs.push(("nsfw", if self.nsfw { "any" } else { "false" }.into()));
        pairs.push(("humor", if self.humor { "any" } else { "false" }.into()));
        pairs
    }

    pub fn art_query(&self) -> Vec<(&'static str, String)> {
        self.query()
            .into_iter()
            .filter(|(key, _)| !matches!(*key, "dimensions" | "styles"))
            .collect()
    }

    pub fn art_cache_key(&self) -> String {
        format!(
            "animated={};nsfw={};humor={}",
            self.animated, self.nsfw, self.humor
        )
    }

    fn allows(&self, grid: &RawGrid) -> bool {
        grid.epilepsy != Some(true)
            && (self.nsfw || grid.nsfw != Some(true))
            && (self.humor || grid.humor != Some(true))
            && (self.styles.is_empty()
                || grid
                    .style
                    .as_deref()
                    .is_none_or(|s| self.styles.contains(&s)))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ApiError {
    Unauthorized,
    Forbidden,
    NotFound,
    RateLimited,
    Http(u16),
    Network(String),
    Invalid(String),
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unauthorized => {
                f.write_str("SteamGridDB rejected the API key. Check it in Settings.")
            }
            Self::Forbidden => f.write_str("SteamGridDB denied access to this request."),
            Self::NotFound => f.write_str("SteamGridDB has no entry for this game."),
            Self::RateLimited => f.write_str(
                "SteamGridDB is limiting requests right now; try again in a few minutes.",
            ),
            Self::Http(code) => write!(f, "SteamGridDB returned HTTP {code}."),
            Self::Network(msg) => write!(f, "Could not reach SteamGridDB: {msg}"),
            Self::Invalid(msg) => write!(f, "SteamGridDB returned an unexpected response: {msg}"),
        }
    }
}

impl std::error::Error for ApiError {}

pub fn status_error(status: u16) -> Option<ApiError> {
    match status {
        200..=299 => None,
        401 => Some(ApiError::Unauthorized),
        403 => Some(ApiError::Forbidden),
        404 => Some(ApiError::NotFound),
        429 => Some(ApiError::RateLimited),
        code => Some(ApiError::Http(code)),
    }
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct SgdbGame {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub verified: Option<bool>,
}

#[derive(Deserialize)]
struct Envelope {
    #[serde(default)]
    total: Option<u64>,
    #[serde(default)]
    limit: Option<u64>,
    #[serde(default)]
    success: Option<bool>,
    #[serde(default)]
    data: Option<Value>,
    #[serde(default)]
    errors: Option<Vec<Value>>,
}

fn envelope_data(body: &str) -> Result<Value, ApiError> {
    envelope(body).map(|(data, _, _)| data)
}

fn envelope(body: &str) -> Result<(Value, Option<u64>, Option<u64>), ApiError> {
    let env: Envelope = serde_json::from_str(body)
        .map_err(|_| ApiError::Invalid("the response is not valid JSON.".into()))?;
    let (total, limit) = (env.total, env.limit);
    if env.success == Some(false) {
        let detail = env
            .errors
            .unwrap_or_default()
            .into_iter()
            .find_map(|e| e.as_str().map(|s| s.chars().take(200).collect::<String>()))
            .unwrap_or_else(|| "the request failed.".into());
        return Err(ApiError::Invalid(detail));
    }
    env.data
        .map(|data| (data, total, limit))
        .ok_or_else(|| ApiError::Invalid("the response has no data.".into()))
}

pub fn parse_game(body: &str) -> Result<SgdbGame, ApiError> {
    serde_json::from_value(envelope_data(body)?)
        .map_err(|_| ApiError::Invalid("the game entry is malformed.".into()))
}

pub fn parse_search(body: &str) -> Result<Vec<SgdbGame>, ApiError> {
    match envelope_data(body)? {
        Value::Array(items) => Ok(items
            .into_iter()
            .filter_map(|v| serde_json::from_value(v).ok())
            .collect()),
        _ => Err(ApiError::Invalid("search results are malformed.".into())),
    }
}

#[derive(Deserialize)]
struct RawGrid {
    id: u64,
    url: String,
    thumb: String,
    width: u32,
    height: u32,
    #[serde(default)]
    style: Option<String>,
    #[serde(default)]
    score: Option<i64>,
    #[serde(default)]
    upvotes: Option<i64>,
    #[serde(default)]
    downvotes: Option<i64>,
    #[serde(default)]
    nsfw: Option<bool>,
    #[serde(default)]
    humor: Option<bool>,
    #[serde(default)]
    epilepsy: Option<bool>,
    #[serde(default)]
    author: Option<RawAuthor>,
    #[serde(default)]
    mime: Option<String>,
}

fn is_image(grid: &RawGrid) -> bool {
    let mime_ok = grid.mime.as_deref().is_none_or(|m| m.starts_with("image/"));
    mime_ok && !grid.url.to_ascii_lowercase().ends_with(".webm")
}

#[derive(Deserialize)]
struct RawAuthor {
    #[serde(default)]
    name: Option<String>,
}

pub fn parse_grids(body: &str, prefs: &GridPrefs) -> Result<Vec<Cover>, ApiError> {
    let Value::Array(items) = envelope_data(body)? else {
        return Err(ApiError::Invalid("grid results are malformed.".into()));
    };
    Ok(to_covers(items, prefs).take(MAX_CANDIDATES).collect())
}

pub fn parse_page(body: &str, prefs: &GridPrefs, page: u32) -> Result<CoverPage, ApiError> {
    let (data, total, limit) = envelope(body)?;
    let Value::Array(items) = data else {
        return Err(ApiError::Invalid("grid results are malformed.".into()));
    };
    let raw = items.len() as u64;
    let limit = limit.filter(|l| *l > 0).unwrap_or(PAGE_SIZE as u64);
    let has_more = raw > 0
        && page < MAX_PAGE
        && match total {
            Some(total) => (page as u64 + 1) * limit < total,
            None => raw >= limit,
        };
    Ok(CoverPage {
        covers: to_covers(items, prefs).take(PAGE_SIZE as usize).collect(),
        page,
        has_more,
    })
}

fn to_covers(items: Vec<Value>, prefs: &GridPrefs) -> impl Iterator<Item = Cover> + '_ {
    items
        .into_iter()
        .filter_map(|v| serde_json::from_value::<RawGrid>(v).ok())
        .filter(|g| prefs.allows(g) && is_image(g))
        .filter_map(|g| {
            Some(Cover {
                id: g.id,
                url: validate_cover_url(&g.url).ok()?,
                thumb: validate_cover_url(&g.thumb).ok()?,
                width: g.width,
                height: g.height,
                style: g.style,
                score: g.score,
                upvotes: g.upvotes,
                downvotes: g.downvotes,
                author: g
                    .author
                    .and_then(|a| a.name)
                    .map(|n| n.chars().take(80).collect()),
            })
        })
}

pub fn parse_art_covers(body: &str, prefs: &GridPrefs) -> Result<Vec<Cover>, ApiError> {
    let prefs = GridPrefs {
        styles: Vec::new(),
        ..prefs.clone()
    };
    parse_grids(body, &prefs)
}

pub fn parse_art(body: &str, prefs: &GridPrefs) -> Result<Vec<String>, ApiError> {
    Ok(parse_art_covers(body, prefs)?
        .into_iter()
        .map(|c| c.url)
        .take(MAX_ART_CANDIDATES)
        .collect())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtKind {
    Hero,
    Logo,
}

impl ArtKind {
    fn segment(self) -> &'static str {
        match self {
            Self::Hero => "heroes",
            Self::Logo => "logos",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Lookup {
    Steam(String),
    Title(String),
}

pub fn steam_app_id(game: &Game) -> Option<&str> {
    game.routes.iter().find_map(|r| {
        (r.source_id == "steam")
            .then(|| non_empty(&r.app_id))
            .flatten()
            .filter(|id| id.len() <= 12 && id.chars().all(|c| c.is_ascii_digit()))
    })
}

pub fn lookup_for(game: &Game) -> Option<Lookup> {
    match steam_app_id(game) {
        Some(id) => Some(Lookup::Steam(id.to_string())),
        None => search_title(&game.title).map(Lookup::Title),
    }
}

pub fn search_title(title: &str) -> Option<String> {
    let cleaned: String = title
        .chars()
        .filter(|c| !matches!(c, '™' | '®' | '©'))
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let cleaned = cleaned
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(200)
        .collect::<String>();
    (!cleaned.is_empty()).then_some(cleaned)
}

fn normalize(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

pub fn best_match<'a>(title: &str, results: &'a [SgdbGame]) -> Option<&'a SgdbGame> {
    let wanted = normalize(title);
    let exact = |g: &&SgdbGame| !wanted.is_empty() && normalize(&g.name) == wanted;
    results
        .iter()
        .filter(exact)
        .find(|g| g.verified == Some(true))
        .or_else(|| results.iter().find(exact))
        .or_else(|| results.first())
}

pub fn validate_cover_url(raw: &str) -> Result<String> {
    let invalid = || anyhow!("Only SteamGridDB image links can be used as covers.");
    if raw.len() > 2048 {
        return Err(invalid());
    }
    let url = url::Url::parse(raw.trim()).map_err(|_| invalid())?;
    let host_ok = url.host_str().is_some_and(|h| {
        let h = h.to_ascii_lowercase();
        h == "steamgriddb.com" || h.ends_with(".steamgriddb.com")
    });
    if url.scheme() != "https"
        || !host_ok
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
    {
        return Err(invalid());
    }
    Ok(url.to_string())
}

struct Client {
    http: reqwest::Client,
    key: String,
}

impl Client {
    fn new(key: String) -> Result<Self> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("GameLobbies/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| {
                anyhow!(
                    "Could not start the SteamGridDB client: {}",
                    e.without_url()
                )
            })?;
        Ok(Self { http, key })
    }

    fn endpoint(segments: &[&str]) -> url::Url {
        let mut url = url::Url::parse(API).expect("valid API base");
        url.path_segments_mut()
            .expect("API base has a path")
            .extend(segments);
        url
    }

    async fn get(&self, url: url::Url) -> Result<String, ApiError> {
        let mut response = self
            .http
            .get(url)
            .bearer_auth(&self.key)
            .send()
            .await
            .map_err(|e| ApiError::Network(e.without_url().to_string()))?;
        if let Some(e) = status_error(response.status().as_u16()) {
            return Err(e);
        }
        if response
            .content_length()
            .is_some_and(|len| len as usize > MAX_RESPONSE_BYTES)
        {
            return Err(ApiError::Invalid("the response is too large.".into()));
        }
        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| ApiError::Network(e.without_url().to_string()))?
        {
            if body.len() + chunk.len() > MAX_RESPONSE_BYTES {
                return Err(ApiError::Invalid("the response is too large.".into()));
            }
            body.extend_from_slice(&chunk);
        }
        String::from_utf8(body).map_err(|_| ApiError::Invalid("the response is not text.".into()))
    }

    async fn game_id(&self, game: &Game) -> Result<Option<u64>, ApiError> {
        let Some(lookup) = lookup_for(game) else {
            return Ok(None);
        };
        if let Lookup::Steam(app_id) = &lookup {
            match self.get(Self::endpoint(&["games", "steam", app_id])).await {
                Ok(body) => return parse_game(&body).map(|g| Some(g.id)),
                Err(ApiError::NotFound) => {}
                Err(e) => return Err(e),
            }
        }
        let Some(title) = search_title(&game.title) else {
            return Ok(None);
        };
        let body = match self
            .get(Self::endpoint(&["search", "autocomplete", &title]))
            .await
        {
            Err(ApiError::NotFound) => return Ok(None),
            other => other?,
        };
        let results = parse_search(&body)?;
        Ok(best_match(&title, &results).map(|g| g.id))
    }

    fn grids_url(sgdb_id: u64, prefs: &GridPrefs) -> url::Url {
        let mut url = Self::endpoint(&["grids", "game", &sgdb_id.to_string()]);
        url.query_pairs_mut().extend_pairs(prefs.query());
        url
    }

    fn art_url(kind: ArtKind, sgdb_id: u64, prefs: &GridPrefs) -> url::Url {
        let mut url = Self::endpoint(&[kind.segment(), "game", &sgdb_id.to_string()]);
        url.query_pairs_mut().extend_pairs(prefs.art_query());
        url
    }

    async fn art(
        &self,
        kind: ArtKind,
        sgdb_id: u64,
        prefs: &GridPrefs,
    ) -> Result<Vec<String>, ApiError> {
        match self.get(Self::art_url(kind, sgdb_id, prefs)).await {
            Ok(body) => parse_art(&body, prefs),
            Err(ApiError::NotFound) => Ok(Vec::new()),
            Err(e) => Err(e),
        }
    }

    fn page_url(kind: Option<ArtKind>, sgdb_id: u64, prefs: &GridPrefs, page: u32) -> url::Url {
        let segment = kind.map_or("grids", ArtKind::segment);
        let mut url = Self::endpoint(&[segment, "game", &sgdb_id.to_string()]);
        let query = match kind {
            None => prefs.query(),
            Some(_) => prefs.art_query(),
        };
        url.query_pairs_mut().extend_pairs(paged(query, page));
        url
    }

    async fn page(
        &self,
        kind: Option<ArtKind>,
        sgdb_id: u64,
        prefs: &GridPrefs,
        page: u32,
    ) -> Result<CoverPage, ApiError> {
        let prefs = match kind {
            None => prefs.clone(),
            Some(_) => GridPrefs {
                styles: Vec::new(),
                ..prefs.clone()
            },
        };
        match self.get(Self::page_url(kind, sgdb_id, &prefs, page)).await {
            Ok(body) => parse_page(&body, &prefs, page),
            Err(ApiError::NotFound) => Ok(CoverPage {
                page,
                ..Default::default()
            }),
            Err(e) => Err(e),
        }
    }

    async fn cached_game_id(&self, game: &Game) -> Result<Option<u64>, ApiError> {
        let key = format!("{}\n{:?}", game.id, lookup_for(game));
        if let Some(id) = game_ids().get(&key) {
            return Ok(*id);
        }
        let id = self.game_id(game).await?;
        let mut ids = game_ids();
        if ids.len() > 2000 {
            ids.clear();
        }
        ids.insert(key, id);
        Ok(id)
    }

    async fn grids(&self, sgdb_id: u64, prefs: &GridPrefs) -> Result<Vec<Cover>, ApiError> {
        match self.get(Self::grids_url(sgdb_id, prefs)).await {
            Ok(body) => parse_grids(&body, prefs),
            Err(ApiError::NotFound) => Ok(Vec::new()),
            Err(e) => Err(e),
        }
    }
}

fn game_ids() -> std::sync::MutexGuard<'static, std::collections::HashMap<String, Option<u64>>> {
    static IDS: std::sync::LazyLock<
        std::sync::Mutex<std::collections::HashMap<String, Option<u64>>>,
    > = std::sync::LazyLock::new(Default::default);
    IDS.lock().unwrap_or_else(|p| p.into_inner())
}

fn client(state: &AppState) -> Result<Client> {
    Client::new(get_steamgriddb_api_key(state)?.ok_or_else(|| anyhow!(NO_KEY))?)
}

pub fn grid_prefs(state: &AppState) -> Result<GridPrefs> {
    Ok(GridPrefs::from_settings(&db::get_settings(
        &state.db.lock(),
    )?))
}

pub fn status(state: &AppState) -> Result<KeyStatus> {
    Ok(KeyStatus {
        key_set: has_steamgriddb_api_key(state)?,
    })
}

pub async fn search(state: &AppState, game_id: &str, page: Option<u32>) -> Result<CoverPage> {
    search_page(state, game_id, None, page).await
}

async fn search_page(
    state: &AppState,
    game_id: &str,
    kind: Option<ArtKind>,
    page: Option<u32>,
) -> Result<CoverPage> {
    let page = validate_page(page)?;
    let game =
        db::get_game(&state.db.lock(), game_id)?.ok_or_else(|| anyhow!("Game not found."))?;
    let client = client(state)?;
    let Some(sgdb_id) = client.cached_game_id(&game).await? else {
        return Ok(CoverPage {
            page,
            ..Default::default()
        });
    };
    let prefs = grid_prefs(state)?;
    Ok(client.page(kind, sgdb_id, &prefs, page).await?)
}

pub async fn search_art(
    state: &AppState,
    game_id: &str,
    kind: ArtKind,
    page: Option<u32>,
) -> Result<CoverPage> {
    search_page(state, game_id, Some(kind), page).await
}

pub async fn fetch_art(
    state: &AppState,
    game: &Game,
    prefs: &GridPrefs,
) -> Result<Option<(Vec<String>, Vec<String>)>> {
    let Some(key) = get_steamgriddb_api_key(state)? else {
        return Ok(None);
    };
    let client = Client::new(key)?;
    let Some(sgdb_id) = client.game_id(game).await? else {
        return Ok(Some((Vec::new(), Vec::new())));
    };
    let hero = client.art(ArtKind::Hero, sgdb_id, prefs).await?;
    let logo = client.art(ArtKind::Logo, sgdb_id, prefs).await?;
    Ok(Some((hero, logo)))
}

pub async fn test_key(state: &AppState) -> KeyTest {
    let fail = |message: String| KeyTest { ok: false, message };
    let key = match get_steamgriddb_api_key(state) {
        Ok(Some(key)) => key,
        Ok(None) => return fail(NO_SAVED_KEY.into()),
        Err(e) => return fail(e.to_string()),
    };
    let client = match Client::new(key) {
        Ok(client) => client,
        Err(e) => return fail(e.to_string()),
    };
    let result = client
        .get(Client::endpoint(&["search", "autocomplete", "portal"]))
        .await
        .and_then(|body| parse_search(&body).map(|_| ()));
    key_test_result(result, &client.key)
}

fn key_test_result(result: Result<(), ApiError>, key: &str) -> KeyTest {
    let error = match result {
        Ok(()) => {
            return KeyTest {
                ok: true,
                message: KEY_WORKS.into(),
            }
        }
        Err(ApiError::NotFound) => ApiError::Http(404),
        Err(e) => e,
    };
    let mut message = error.to_string();
    if !key.is_empty() {
        message = message.replace(key, "[key]");
    }
    KeyTest { ok: false, message }
}

pub async fn apply(state: &AppState, game_id: &str, url: &str) -> Result<Vec<Game>> {
    let url = validate_cover_url(url)?;
    if db::get_game(&state.db.lock(), game_id)?.is_none() {
        bail!("Game not found.");
    }
    let file = crate::covercache::download_now(state, &url).await;
    let conn = state.db.lock();
    if db::get_game(&conn, game_id)?.is_none() {
        bail!("Game not found.");
    }
    let value = crate::covercache::adopt(&conn, &state.covers_dir(), &url, file.as_deref())?;
    let games = db::save_game(
        &conn,
        &GamePatch {
            cover: Some(value),
            ..GamePatch::new(game_id)
        },
    )?;
    if let Err(e) = crate::covercache::sweep(&conn, &state.covers_dir()) {
        log::warn!("Could not clean up the cover cache: {e:#}");
    }
    Ok(games)
}

fn missing_cover(game: &Game) -> bool {
    non_empty(&game.cover).is_none() && non_empty(&game.default_cover).is_none()
}

pub async fn fetch_missing(app: &AppHandle) -> Result<FetchSummary> {
    let state = app.state::<AppState>();
    let Ok(_guard) = state.cover_fetch_lock.try_lock() else {
        bail!("A SteamGridDB cover fetch is already running.");
    };
    let client = client(&state)?;
    let prefs = grid_prefs(&state)?;
    let games: Vec<Game> = db::all_games(&state.db.lock())?
        .into_iter()
        .filter(missing_cover)
        .collect();
    let mut summary = FetchSummary::default();
    let mut changed = false;
    let result = async {
        for (index, game) in games.iter().enumerate() {
            if index > 0 {
                tokio::time::sleep(BULK_DELAY).await;
            }
            let found = match client.game_id(game).await {
                Ok(Some(id)) => client.grids(id, &prefs).await.map(|g| g.into_iter().next()),
                Ok(None) => Ok(None),
                Err(e) => Err(e),
            };
            match found {
                Ok(Some(cover)) => {
                    let conn = state.db.lock();
                    if db::get_game(&conn, &game.id)?.is_some_and(|g| missing_cover(&g)) {
                        db::save_game(
                            &conn,
                            &GamePatch {
                                cover: Some(cover.url.clone()),
                                default_cover: Some(cover.url),
                                ..GamePatch::new(game.id.clone())
                            },
                        )?;
                        summary.updated += 1;
                        changed = true;
                    }
                }
                Ok(None) => summary.not_found += 1,
                Err(ApiError::Unauthorized) => {
                    bail!("SteamGridDB rejected the API key. Check it in Settings.")
                }
                Err(ApiError::RateLimited) => {
                    summary.errors.push(ApiError::RateLimited.to_string());
                    break;
                }
                Err(e) => {
                    if summary.errors.len() < MAX_REPORTED_ERRORS {
                        summary.errors.push(format!("{}: {e}", game.title));
                    }
                }
            }
        }
        Ok::<(), anyhow::Error>(())
    }
    .await;
    if changed {
        let _ = app.emit("library:changed", ());
        crate::covercache::spawn_pass(app, Duration::ZERO);
    }
    result?;
    let _ = app.emit("steamgriddb:fetched", &summary);
    Ok(summary)
}

pub fn spawn_auto_fetch(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let enabled = db::get_settings(&state.db.lock())
            .map(|s| s.steam_grid_db_auto_fetch)
            .unwrap_or(false);
        if !enabled || !has_steamgriddb_api_key(&state).unwrap_or(false) {
            return;
        }
        let has_missing = db::all_games(&state.db.lock())
            .map(|games| games.iter().any(missing_cover))
            .unwrap_or(false);
        if !has_missing || state.cover_fetch_lock.try_lock().is_err() {
            return;
        }
        match fetch_missing(&app).await {
            Ok(s) if s.updated > 0 || !s.errors.is_empty() => log::info!(
                "SteamGridDB: {} covers added, {} not found, {} errors.",
                s.updated,
                s.not_found,
                s.errors.len()
            ),
            Ok(_) => {}
            Err(e) => log::warn!("SteamGridDB cover fetch failed: {e:#}"),
        }
    });
}

#[cfg(test)]
#[path = "steamgriddb.tests.rs"]
mod tests;
