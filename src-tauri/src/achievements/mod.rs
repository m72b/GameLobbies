// Official achievements of a game and the player's progress, provider neutral (Steam, GOG,
// RetroAchievements in its own modules): a cache of the last good answers per app, freshness rules,
// views and commands.
// Rules to keep: `achievements_get` never touches the network; a failed or degraded answer never
// replaces good data; progress belongs to one account (changing the SteamID forgets it and a fetch
// that started under the old one discards its answer); keys are sent only to the calls that need
// them and never logged, messages are fixed sentences; Steam's local files are only a fallback for
// borrowed games.

pub mod dashboard;
pub mod gog;
pub mod matching;
pub mod notices;
pub mod retro;
pub mod retro_commands;
pub mod retro_db;
pub mod retro_sync;
pub mod steam;
pub mod steam_local;

use crate::accounts::http::FetchError;
use crate::db::{self, Db};
use crate::state::AppState;
use crate::types::{now_ms, Game};
use anyhow::{anyhow, bail, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

type CmdResult<T> = Result<T, String>;

pub const DEFINITIONS_TTL_MS: i64 = 7 * 24 * 3_600_000;
pub const PERCENTS_TTL_MS: i64 = 24 * 3_600_000;
pub const PROGRESS_TTL_MS: i64 = 15 * 60_000;
pub const FAILURE_RETRY_MS: i64 = 10 * 60_000;
pub const RATE_LIMIT_AUTO_MS: i64 = 10 * 60_000;
pub const RATE_LIMIT_MANUAL_MS: i64 = 60_000;
pub const MANUAL_MIN_GAP_MS: i64 = 5_000;
pub const FORCED_DEFINITIONS_MIN_AGE_MS: i64 = 3_600_000;
const SESSION_DELAY: Duration = Duration::from_secs(15);
const MAX_BACKUP_ROWS: usize = 100_000;
const MAX_GAME_ID_CHARS: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Steam,
    Gog,
    RetroAchievements,
}

impl Provider {
    pub const fn id(self) -> &'static str {
        match self {
            Provider::Steam => "steam",
            Provider::Gog => "gog",
            Provider::RetroAchievements => "retroachievements",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "steam" => Some(Provider::Steam),
            "gog" => Some(Provider::Gog),
            "retroachievements" => Some(Provider::RetroAchievements),
            _ => None,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Definition {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub icon_locked: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Unlock {
    pub id: String,
    #[serde(default)]
    pub at: Option<i64>,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Origin {
    Account,
    ThisPc,
    OtherAccount,
}

impl Origin {
    const fn id(self) -> &'static str {
        match self {
            Origin::Account => "account",
            Origin::ThisPc => "thisPc",
            Origin::OtherAccount => "otherAccount",
        }
    }

    fn from_id(id: Option<&str>) -> Self {
        match id {
            Some("thisPc") => Origin::ThisPc,
            Some("otherAccount") => Origin::OtherAccount,
            _ => Origin::Account,
        }
    }
}

pub type Percents = BTreeMap<String, f64>;

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub provider: Provider,
    pub external_id: String,
    pub manual: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Cache {
    pub definitions: Option<Vec<Definition>>,
    pub definitions_at: i64,
    pub percents: Option<Percents>,
    pub percents_at: i64,
    pub progress: Option<Vec<Unlock>>,
    pub progress_at: i64,
    pub origin: Option<Origin>,
}

#[derive(Clone, Default)]
pub struct Credentials {
    pub key: Option<String>,
    pub steam_id: Option<String>,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Credentials(hidden)")
    }
}

pub fn migrate(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS achievement_cache(provider TEXT NOT NULL,externalId TEXT NOT NULL,definitions TEXT,definitionsAt INTEGER NOT NULL DEFAULT 0,percents TEXT,percentsAt INTEGER NOT NULL DEFAULT 0,progress TEXT,progressAt INTEGER NOT NULL DEFAULT 0,PRIMARY KEY(provider,externalId));
         CREATE TABLE IF NOT EXISTS game_achievement_source(gameId TEXT PRIMARY KEY,provider TEXT NOT NULL,externalId TEXT NOT NULL,updatedAt INTEGER NOT NULL);",
    )?;
    let has_origin = db
        .prepare("SELECT 1 FROM pragma_table_info('achievement_cache') WHERE name='progressFrom'")?
        .exists([])?;
    if !has_origin {
        db.execute_batch("ALTER TABLE achievement_cache ADD COLUMN progressFrom TEXT;")?;
    }
    retro_db::migrate(db)
}

fn column<T: serde::de::DeserializeOwned>(raw: Option<String>, at: i64) -> (Option<T>, i64) {
    match raw.and_then(|s| serde_json::from_str(&s).ok()) {
        Some(value) => (Some(value), at),
        None => (None, 0),
    }
}

pub fn load_cache(conn: &Connection, provider: Provider, external_id: &str) -> Result<Cache> {
    let row = conn
        .query_row(
            "SELECT definitions,definitionsAt,percents,percentsAt,progress,progressAt,progressFrom FROM achievement_cache WHERE provider=?1 AND externalId=?2",
            params![provider.id(), external_id],
            |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, Option<String>>(6)?,
                ))
            },
        )
        .optional()?;
    let Some((d, d_at, p, p_at, g, g_at, from)) = row else {
        return Ok(Cache::default());
    };
    let (definitions, definitions_at) = column(d, d_at);
    let (percents, percents_at) = column(p, p_at);
    let (progress, progress_at) = column::<Vec<Unlock>>(g, g_at);
    let origin = progress.is_some().then(|| Origin::from_id(from.as_deref()));
    Ok(Cache {
        definitions,
        definitions_at,
        percents,
        percents_at,
        progress,
        progress_at,
        origin,
    })
}

pub fn store_definitions(
    conn: &Connection,
    provider: Provider,
    external_id: &str,
    definitions: &[Definition],
    now: i64,
) -> Result<()> {
    conn.execute(
        "INSERT INTO achievement_cache(provider,externalId,definitions,definitionsAt) VALUES(?1,?2,?3,?4)
         ON CONFLICT(provider,externalId) DO UPDATE SET definitions=excluded.definitions,definitionsAt=excluded.definitionsAt",
        params![
            provider.id(),
            external_id,
            serde_json::to_string(definitions)?,
            now
        ],
    )?;
    Ok(())
}

pub fn store_percents(
    conn: &Connection,
    provider: Provider,
    external_id: &str,
    percents: &Percents,
    now: i64,
) -> Result<()> {
    conn.execute(
        "INSERT INTO achievement_cache(provider,externalId,percents,percentsAt) VALUES(?1,?2,?3,?4)
         ON CONFLICT(provider,externalId) DO UPDATE SET percents=excluded.percents,percentsAt=excluded.percentsAt",
        params![
            provider.id(),
            external_id,
            serde_json::to_string(percents)?,
            now
        ],
    )?;
    Ok(())
}

pub fn store_progress(
    conn: &Connection,
    state: &AchievementsState,
    generation: u64,
    provider: Provider,
    external_id: &str,
    (origin, unlocks): (Origin, &[Unlock]),
    now: i64,
) -> Result<bool> {
    if state.generation() != generation {
        return Ok(false);
    }
    conn.execute(
        "INSERT INTO achievement_cache(provider,externalId,progress,progressAt,progressFrom) VALUES(?1,?2,?3,?4,?5)
         ON CONFLICT(provider,externalId) DO UPDATE SET progress=excluded.progress,progressAt=excluded.progressAt,progressFrom=excluded.progressFrom",
        params![
            provider.id(),
            external_id,
            serde_json::to_string(unlocks)?,
            now,
            origin.id()
        ],
    )?;
    Ok(true)
}

pub fn credentials_changed(
    state: &AchievementsState,
    conn: &Connection,
    account_changed: bool,
) -> Result<()> {
    if account_changed {
        return self::account_changed(state, conn, Provider::Steam);
    }
    state.forget_failures();
    Ok(())
}

pub fn account_changed(
    state: &AchievementsState,
    conn: &Connection,
    provider: Provider,
) -> Result<()> {
    state.generation.fetch_add(1, Ordering::SeqCst);
    conn.execute(
        "UPDATE achievement_cache SET progress=NULL,progressAt=0 WHERE provider=?",
        [provider.id()],
    )?;
    state.forget_failures();
    Ok(())
}

pub fn valid_app_id(id: &str) -> bool {
    !id.starts_with('0')
        && id.len() <= 10
        && id.bytes().all(|b| b.is_ascii_digit())
        && id.parse::<u32>().is_ok_and(|n| n >= 1)
}

const APP_ID_HELP: &str =
    "Enter a Steam App ID, or a Steam store or community link that contains /app/ and the ID.";

pub fn parse_app_input(input: &str) -> Result<String> {
    let text = input.trim();
    if text.is_empty() || text.len() > 2_000 {
        bail!("{APP_ID_HELP}");
    }
    let id = if text.bytes().all(|b| b.is_ascii_digit()) {
        let n: u64 = text.parse().map_err(|_| anyhow!("{APP_ID_HELP}"))?;
        n.to_string()
    } else {
        let url = url::Url::parse(text).map_err(|_| anyhow!("{APP_ID_HELP}"))?;
        let host = url.host_str().unwrap_or_default();
        let host = host.strip_prefix("www.").unwrap_or(host);
        if !matches!(url.scheme(), "http" | "https")
            || !matches!(host, "store.steampowered.com" | "steamcommunity.com")
            || !url.username().is_empty()
            || url.password().is_some()
            || url.port().is_some()
        {
            bail!("{APP_ID_HELP}");
        }
        let segments: Vec<&str> = url.path_segments().map(|s| s.collect()).unwrap_or_default();
        segments
            .windows(2)
            .find(|w| w[0] == "app" && !w[1].is_empty() && w[1].bytes().all(|b| b.is_ascii_digit()))
            .map(|w| w[1].trim_start_matches('0').to_string())
            .ok_or_else(|| anyhow!("{APP_ID_HELP}"))?
    };
    if !valid_app_id(&id) {
        bail!("That is not a valid Steam App ID.");
    }
    Ok(id)
}

pub fn manual_source(conn: &Connection, game_id: &str) -> Result<Option<(Provider, String)>> {
    let row: Option<(String, String)> = conn
        .query_row(
            "SELECT provider,externalId FROM game_achievement_source WHERE gameId=?",
            [game_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(row
        .filter(|(_, id)| valid_app_id(id))
        .and_then(|(provider, id)| Some((Provider::from_id(&provider)?, id)))
        .filter(|(provider, _)| *provider == Provider::Steam))
}

pub fn resolve_source(conn: &Connection, game: &Game) -> Result<Option<Source>> {
    if let Some((provider, external_id)) = manual_source(conn, &game.id)? {
        return Ok(Some(Source {
            provider,
            external_id,
            manual: true,
        }));
    }
    let own = |provider: Provider, id: &str| Source {
        provider,
        external_id: id.to_string(),
        manual: false,
    };
    Ok(crate::steamgriddb::steam_app_id(game)
        .filter(|id| valid_app_id(id))
        .map(|id| own(Provider::Steam, id))
        .or_else(|| gog::product_id(game).map(|id| own(Provider::Gog, id))))
}

pub fn source_for(conn: &Connection, game: &Game, provider: Provider) -> Result<Option<Source>> {
    Ok(match provider {
        Provider::Steam => resolve_source(conn, game)?.filter(|s| s.provider == Provider::Steam),
        Provider::Gog => gog::product_id(game).map(|id| Source {
            provider: Provider::Gog,
            external_id: id.to_string(),
            manual: false,
        }),
        Provider::RetroAchievements => None,
    })
}

fn require_game(conn: &Connection, game_id: &str) -> Result<Game> {
    db::get_game(conn, game_id)?.ok_or_else(|| anyhow!("Game not found."))
}

pub fn set_source(conn: &Connection, game_id: &str, input: &str) -> Result<()> {
    let app_id = parse_app_input(input)?;
    require_game(conn, game_id)?;
    conn.execute(
        "INSERT INTO game_achievement_source(gameId,provider,externalId,updatedAt) VALUES(?1,?2,?3,?4)
         ON CONFLICT(gameId) DO UPDATE SET provider=excluded.provider,externalId=excluded.externalId,updatedAt=excluded.updatedAt",
        params![game_id, Provider::Steam.id(), app_id, now_ms()],
    )?;
    Ok(())
}

pub fn clear_source(conn: &Connection, game_id: &str) -> Result<()> {
    require_game(conn, game_id)?;
    conn.execute(
        "DELETE FROM game_achievement_source WHERE gameId=?",
        [game_id],
    )?;
    Ok(())
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SourceBackup {
    pub game_id: String,
    pub provider: String,
    pub external_id: String,
}

pub fn export_sources(conn: &Connection) -> Result<Vec<SourceBackup>> {
    let rows = conn
        .prepare("SELECT gameId,provider,externalId FROM game_achievement_source ORDER BY gameId")?
        .query_map([], |r| {
            Ok(SourceBackup {
                game_id: r.get(0)?,
                provider: r.get(1)?,
                external_id: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows
        .into_iter()
        .filter(|s| check_backup(std::slice::from_ref(s)).is_ok())
        .collect())
}

fn check_backup(list: &[SourceBackup]) -> Result<()> {
    let invalid = || anyhow!("Backup achievement sources are invalid.");
    if list.len() > MAX_BACKUP_ROWS {
        return Err(invalid());
    }
    let mut seen = HashSet::new();
    for entry in list {
        if entry.game_id.is_empty()
            || entry.game_id.chars().count() > MAX_GAME_ID_CHARS
            || entry.game_id.chars().any(char::is_control)
            || Provider::from_id(&entry.provider) != Some(Provider::Steam)
            || !valid_app_id(&entry.external_id)
            || !seen.insert(entry.game_id.as_str())
        {
            return Err(invalid());
        }
    }
    Ok(())
}

pub fn validate_backup(value: &serde_json::Value) -> Result<Vec<SourceBackup>> {
    let list = value
        .as_array()
        .filter(|l| l.len() <= MAX_BACKUP_ROWS)
        .ok_or_else(|| anyhow!("Backup achievement sources are invalid."))?;
    let parsed: Vec<SourceBackup> = list
        .iter()
        .map(|entry| serde_json::from_value(entry.clone()))
        .collect::<std::result::Result<_, _>>()
        .map_err(|_| anyhow!("Backup achievement sources are invalid."))?;
    check_backup(&parsed)?;
    Ok(parsed)
}

pub fn restore_sources(
    conn: &Connection,
    list: &[SourceBackup],
    parked: &HashSet<String>,
) -> Result<()> {
    check_backup(list)?;
    let now = now_ms();
    for entry in list {
        if !parked.contains(&entry.game_id) && db::get_game(conn, &entry.game_id)?.is_none() {
            continue;
        }
        conn.execute(
            "INSERT OR REPLACE INTO game_achievement_source(gameId,provider,externalId,updatedAt) VALUES(?1,?2,?3,?4)",
            params![entry.game_id, entry.provider, entry.external_id, now],
        )?;
    }
    Ok(())
}

pub fn fresh(at: i64, ttl: i64, now: i64) -> bool {
    at > 0 && now >= at && now - at < ttl
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Auto,
    Manual,
    Session,
}

#[derive(Debug, Default, PartialEq, Eq, Clone, Copy)]
pub struct Plan {
    pub definitions: bool,
    pub percents: bool,
    pub progress: bool,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct AppKey {
    pub provider: Provider,
    pub id: String,
}

impl AppKey {
    pub fn of(source: &Source) -> Self {
        Self {
            provider: source.provider,
            id: source.external_id.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ProblemKind {
    MissingKey,
    MissingSteamId,
    MissingSignIn,
    Rejected,
    Private,
    RateLimited,
    Network,
    Unavailable,
    MissingUser,
    UnknownUser,
    Disabled,
}

fn kind_of(error: &FetchError) -> ProblemKind {
    match error {
        FetchError::Rejected => ProblemKind::Rejected,
        FetchError::Private => ProblemKind::Private,
        FetchError::RateLimited => ProblemKind::RateLimited,
        FetchError::Network(_) => ProblemKind::Network,
        FetchError::Status(_) | FetchError::Invalid(_) => ProblemKind::Unavailable,
    }
}

pub fn problem_message(kind: ProblemKind) -> &'static str {
    match kind {
        ProblemKind::MissingKey => {
            "No Steam Web API key is saved. Add one in Settings, API keys, to load achievements."
        }
        ProblemKind::MissingSteamId => {
            "No SteamID64 is saved, so your progress can't be loaded. Add it in Settings, API keys."
        }
        ProblemKind::MissingSignIn => {
            "The account of this store is not signed in. Sign in under Settings, Accounts."
        }
        ProblemKind::Rejected => {
            "Steam did not accept the saved API key. Check it and save it again in Settings, API keys."
        }
        ProblemKind::Private => {
            "Steam does not share your progress in this game. If you borrowed it (family sharing), play it once in Steam on this PC. Otherwise check in Steam that Privacy Settings > Game details is Public."
        }
        ProblemKind::RateLimited => {
            "Steam is limiting requests right now. Try again in a few minutes."
        }
        ProblemKind::Network => "Could not reach Steam. Check your connection and try again.",
        ProblemKind::Unavailable | ProblemKind::UnknownUser | ProblemKind::Disabled => {
            "Steam could not provide achievements for this game right now. Try again later."
        }
        ProblemKind::MissingUser => {
            "No SteamID64 is saved, so your progress can't be loaded. Add it in Settings, API keys."
        }
    }
}

pub fn retro_problem_message(kind: ProblemKind) -> &'static str {
    match kind {
        ProblemKind::MissingKey => {
            "No RetroAchievements Web API key is saved. Add it in Settings, API keys, to load achievements."
        }
        ProblemKind::MissingUser | ProblemKind::MissingSteamId | ProblemKind::MissingSignIn => {
            "No RetroAchievements username is saved. Add it in Settings, API keys, to load your progress."
        }
        ProblemKind::Rejected => {
            "RetroAchievements did not accept the saved Web API key. Check it and save it again in Settings, API keys."
        }
        ProblemKind::UnknownUser => {
            "RetroAchievements does not know the saved username. Check it in Settings, API keys."
        }
        ProblemKind::RateLimited => {
            "RetroAchievements is limiting requests right now. Try again in a few minutes."
        }
        ProblemKind::Network => {
            "Could not reach RetroAchievements. Check your connection and try again."
        }
        ProblemKind::Private | ProblemKind::Unavailable => {
            "RetroAchievements could not provide achievements for this game right now. Try again later."
        }
        ProblemKind::Disabled => {
            "RetroAchievements is turned off. Turn it on in Settings, API keys, to load progress."
        }
    }
}

pub fn message_for(provider: Provider, kind: ProblemKind) -> &'static str {
    match provider {
        Provider::Steam => problem_message(kind),
        Provider::Gog => gog_problem_message(kind),
        Provider::RetroAchievements => retro_problem_message(kind),
    }
}

fn gog_problem_message(kind: ProblemKind) -> &'static str {
    match kind {
        ProblemKind::MissingKey
        | ProblemKind::MissingSteamId
        | ProblemKind::MissingSignIn
        | ProblemKind::MissingUser => {
            "GOG achievements need your GOG account. Sign in or set it to Account under Settings, Accounts, and keep GOG turned on under Libraries."
        }
        ProblemKind::Rejected => {
            "GOG did not accept the saved sign-in. Sign in to GOG again under Settings, Accounts."
        }
        ProblemKind::RateLimited => {
            "GOG is limiting requests right now. Try again in a few minutes."
        }
        ProblemKind::Network => "Could not reach GOG. Check your connection and try again.",
        ProblemKind::Private
        | ProblemKind::Unavailable
        | ProblemKind::UnknownUser
        | ProblemKind::Disabled => {
            "GOG could not provide achievements for this game right now. Try again later."
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Failure {
    kind: ProblemKind,
    at: i64,
}

#[derive(Default)]
struct Throttle {
    failed: HashMap<AppKey, Failure>,
    percents_failed: HashMap<AppKey, i64>,
    last_manual: HashMap<AppKey, i64>,
    rejected: bool,
    rate_limited_at: Option<i64>,
    ok_since_limit: HashSet<AppKey>,
    epoch: u64,
}

impl Throttle {
    fn rate_limited(&mut self, now: i64) {
        self.rate_limited_at = Some(now);
        self.ok_since_limit.clear();
    }
}

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

#[derive(Debug, Clone, PartialEq)]
pub struct PendingNotices {
    pub external_id: String,
    pub account: String,
    pub candidates: Vec<notices::Candidate>,
}

#[derive(Default)]
pub struct AchievementsState {
    throttle: Mutex<Throttle>,
    slots: Mutex<HashMap<AppKey, Arc<tokio::sync::Mutex<()>>>>,
    generation: AtomicU64,
    pending: Mutex<Vec<PendingNotices>>,
    pub retro: retro_sync::RetroState,
}

fn within(at: i64, ms: i64, now: i64) -> bool {
    now >= at && now - at < ms
}

impl AchievementsState {
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    pub fn take_pending(&self, external_id: &str) -> Vec<PendingNotices> {
        let mut pending = lock(&self.pending);
        let (taken, kept): (Vec<_>, Vec<_>) = pending
            .drain(..)
            .partition(|p| p.external_id == external_id);
        *pending = kept;
        taken
    }

    #[cfg(test)]
    pub fn lock_pending_for_test(&self, list: Vec<PendingNotices>) {
        *lock(&self.pending) = list;
    }

    pub(crate) fn push_pending(&self, pending: PendingNotices) {
        lock(&self.pending).push(pending);
    }

    async fn lock_app(&self, key: &AppKey) -> tokio::sync::OwnedMutexGuard<()> {
        let slot = lock(&self.slots).entry(key.clone()).or_default().clone();
        slot.lock_owned().await
    }

    fn epoch(&self) -> u64 {
        lock(&self.throttle).epoch
    }

    fn forget_failures(&self) {
        let mut t = lock(&self.throttle);
        t.epoch += 1;
        t.failed.clear();
        t.percents_failed.clear();
        t.rejected = false;
    }

    fn record_failure(&self, epoch: u64, key: &AppKey, error: &FetchError, now: i64) {
        let mut t = lock(&self.throttle);
        if matches!(error, FetchError::RateLimited) {
            t.rate_limited(now);
            return;
        }
        if t.epoch != epoch {
            return;
        }
        match error {
            FetchError::Rejected => t.rejected = true,
            other => {
                t.failed.insert(
                    key.clone(),
                    Failure {
                        kind: kind_of(other),
                        at: now,
                    },
                );
            }
        }
    }

    fn record_success(&self, epoch: u64, key: &AppKey) {
        let mut t = lock(&self.throttle);
        if t.epoch != epoch {
            return;
        }
        t.failed.remove(key);
        t.rejected = false;
        if t.rate_limited_at.is_some() {
            t.ok_since_limit.insert(key.clone());
        }
    }

    fn record_percents_failure(&self, key: &AppKey, error: &FetchError, now: i64) {
        let mut t = lock(&self.throttle);
        if matches!(error, FetchError::RateLimited) {
            t.rate_limited(now);
        }
        t.percents_failed.insert(key.clone(), now);
    }

    pub fn problem_for(&self, key: &AppKey, now: i64) -> Option<ProblemKind> {
        let t = lock(&self.throttle);
        if t.rejected {
            return Some(ProblemKind::Rejected);
        }
        if t.rate_limited_at
            .is_some_and(|at| within(at, RATE_LIMIT_AUTO_MS, now))
            && !t.ok_since_limit.contains(key)
        {
            return Some(ProblemKind::RateLimited);
        }
        t.failed.get(key).map(|f| f.kind)
    }

    pub fn plan(
        &self,
        mode: Mode,
        key: &AppKey,
        cache: &Cache,
        has_steam_id: bool,
        now: i64,
    ) -> Plan {
        let manual = mode == Mode::Manual;
        {
            let mut t = lock(&self.throttle);
            if !manual && t.rejected {
                return Plan::default();
            }
            let pause = if manual {
                RATE_LIMIT_MANUAL_MS
            } else {
                RATE_LIMIT_AUTO_MS
            };
            if t.rate_limited_at.is_some_and(|at| within(at, pause, now)) {
                return Plan::default();
            }
            if !manual
                && t.failed
                    .get(key)
                    .is_some_and(|f| within(f.at, FAILURE_RETRY_MS, now))
            {
                return Plan::default();
            }
            if manual {
                if t.last_manual
                    .get(key)
                    .is_some_and(|at| within(*at, MANUAL_MIN_GAP_MS, now))
                {
                    return Plan::default();
                }
                t.last_manual.insert(key.clone(), now);
            }
        }
        let definitions = match &cache.definitions {
            None => true,
            Some(_) if manual => !fresh(cache.definitions_at, FORCED_DEFINITIONS_MIN_AGE_MS, now),
            Some(_) => !fresh(cache.definitions_at, DEFINITIONS_TTL_MS, now),
        };
        if !definitions && cache.definitions.as_ref().is_some_and(Vec::is_empty) {
            return Plan::default();
        }
        let percents_recently_failed = lock(&self.throttle)
            .percents_failed
            .get(key)
            .is_some_and(|at| within(*at, FAILURE_RETRY_MS, now));
        let percents = manual
            || (!percents_recently_failed
                && (cache.percents.is_none() || !fresh(cache.percents_at, PERCENTS_TTL_MS, now)));
        let progress = has_steam_id
            && (mode != Mode::Auto
                || cache.progress.is_none()
                || !fresh(cache.progress_at, PROGRESS_TTL_MS, now));
        Plan {
            definitions,
            percents,
            progress,
        }
    }
}

pub enum Remote {
    Steam(steam::Api),
}

impl Remote {
    pub fn production() -> Result<Self, FetchError> {
        Ok(Remote::Steam(steam::Api::new(
            steam::Endpoint::production(),
        )?))
    }

    async fn definitions(
        &self,
        creds: &Credentials,
        external_id: &str,
    ) -> Result<Vec<Definition>, FetchError> {
        match self {
            Remote::Steam(api) => {
                let key = creds
                    .key
                    .as_deref()
                    .ok_or(FetchError::Invalid("no key is saved."))?;
                api.definitions(key, external_id).await
            }
        }
    }

    async fn progress(
        &self,
        creds: &Credentials,
        external_id: &str,
        now: i64,
    ) -> Result<Option<Vec<Unlock>>, FetchError> {
        match self {
            Remote::Steam(api) => {
                let (Some(key), Some(steam_id)) = (creds.key.as_deref(), creds.steam_id.as_deref())
                else {
                    return Err(FetchError::Invalid("no account is saved."));
                };
                api.progress(key, steam_id, external_id, now).await
            }
        }
    }

    async fn local_progress(
        &self,
        creds: &Credentials,
        external_id: &str,
        now: i64,
    ) -> Option<(Origin, Vec<Unlock>)> {
        match self {
            Remote::Steam(api) => {
                api.local_progress(creds.steam_id.as_deref()?, external_id, now)
                    .await
            }
        }
    }

    async fn percents(&self, external_id: &str) -> Result<Percents, FetchError> {
        match self {
            Remote::Steam(api) => api.percents(external_id).await,
        }
    }
}

pub struct Ctx<'a> {
    pub db: &'a Db,
    pub state: &'a AchievementsState,
    pub remote: &'a Remote,
    pub clock: &'a (dyn Fn() -> i64 + Send + Sync),
}

pub async fn refresh(
    ctx: &Ctx<'_>,
    source: &Source,
    read: &(dyn Fn() -> Credentials + Send + Sync),
    mode: Mode,
) -> Result<bool> {
    let app = AppKey::of(source);
    let ext = source.external_id.as_str();
    let _slot = ctx.state.lock_app(&app).await;
    let epoch = ctx.state.epoch();
    let generation = ctx.state.generation();
    let creds = &read();
    if creds.key.is_none() {
        return Ok(false);
    }
    let now = (ctx.clock)();
    let cache = {
        let conn = ctx.db.lock();
        load_cache(&conn, source.provider, ext)?
    };
    let plan = ctx
        .state
        .plan(mode, &app, &cache, creds.steam_id.is_some(), now);
    if plan == Plan::default() {
        return Ok(false);
    }
    let mut keyed_ok = false;
    let mut failed = false;
    let mut empty = cache.definitions.as_ref().is_some_and(Vec::is_empty);
    if plan.definitions {
        match ctx.remote.definitions(creds, ext).await {
            Ok(list)
                if list.is_empty() && cache.definitions.as_ref().is_some_and(|d| !d.is_empty()) =>
            {
                let e = FetchError::Invalid("it lists no achievements.");
                ctx.state.record_failure(epoch, &app, &e, (ctx.clock)());
                return Ok(true);
            }
            Ok(list) => {
                let conn = ctx.db.lock();
                store_definitions(&conn, source.provider, ext, &list, (ctx.clock)())?;
                empty = list.is_empty();
                keyed_ok = true;
            }
            Err(e) => {
                ctx.state.record_failure(epoch, &app, &e, (ctx.clock)());
                return Ok(true);
            }
        }
    }
    if empty {
        ctx.state.record_success(epoch, &app);
        return Ok(true);
    }
    if plan.progress {
        let mut answer = ctx.remote.progress(creds, ext, (ctx.clock)()).await;
        let mut origin = Origin::Account;
        let had_progress = cache.origin != Some(Origin::OtherAccount)
            && cache.progress.as_ref().is_some_and(|p| !p.is_empty());
        let nothing_online = match &answer {
            Ok(list) => list.as_ref().is_none_or(Vec::is_empty),
            Err(e) => matches!(e, FetchError::Private),
        };
        if nothing_online {
            let local = ctx.remote.local_progress(creds, ext, (ctx.clock)()).await;
            if let Some((from, list)) = local.filter(|(from, l)| {
                if had_progress {
                    return *from == Origin::ThisPc && !l.is_empty();
                }
                !l.is_empty() || !matches!(answer, Ok(Some(_)))
            }) {
                origin = from;
                answer = Ok(Some(list));
            }
        }
        match answer {
            Ok(None) if had_progress => {
                let e = FetchError::Invalid("it has no player data.");
                ctx.state.record_failure(epoch, &app, &e, (ctx.clock)());
                failed = true;
            }
            Ok(unlocks) => {
                let unlocks = unlocks.unwrap_or_default();
                let conn = ctx.db.lock();
                let stored = store_progress(
                    &conn,
                    ctx.state,
                    generation,
                    source.provider,
                    ext,
                    (origin, &unlocks),
                    (ctx.clock)(),
                )?;
                if stored {
                    let definitions = load_cache(&conn, source.provider, ext)?
                        .definitions
                        .unwrap_or_default();
                    let candidates = notices::steam_candidates(
                        cache.progress.as_ref(),
                        cache.origin,
                        origin,
                        &unlocks,
                        &definitions,
                    );
                    if let (false, Some(steam_id)) = (candidates.is_empty(), &creds.steam_id) {
                        lock(&ctx.state.pending).push(PendingNotices {
                            external_id: ext.to_string(),
                            account: retro_db::account_tag(Provider::Steam, steam_id),
                            candidates,
                        });
                    }
                }
                keyed_ok = true;
            }
            Err(e) => {
                ctx.state.record_failure(epoch, &app, &e, (ctx.clock)());
                failed = true;
                if matches!(e, FetchError::RateLimited | FetchError::Rejected) {
                    return Ok(true);
                }
            }
        }
    }
    if plan.percents {
        match ctx.remote.percents(ext).await {
            Ok(p) if p.is_empty() && cache.percents.as_ref().is_some_and(|c| !c.is_empty()) => {
                let e = FetchError::Invalid("it has no percentages.");
                ctx.state.record_percents_failure(&app, &e, (ctx.clock)());
            }
            Ok(percents) => {
                let conn = ctx.db.lock();
                store_percents(&conn, source.provider, ext, &percents, (ctx.clock)())?;
            }
            Err(e) => ctx.state.record_percents_failure(&app, &e, (ctx.clock)()),
        }
    }
    if keyed_ok && !failed {
        ctx.state.record_success(epoch, &app);
    }
    Ok(true)
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Achievement {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub hidden: bool,
    pub icon: Option<String>,
    pub icon_locked: Option<String>,
    pub unlocked: bool,
    pub unlocked_at: Option<i64>,
    pub global_percent: Option<f64>,
    pub points: Option<u32>,
    pub hardcore: bool,
    pub hardcore_at: Option<i64>,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ProgressState {
    Unknown,
    None,
    Recorded,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Problem {
    pub kind: ProblemKind,
    pub message: String,
}

impl Problem {
    pub fn for_provider(provider: Provider, kind: ProblemKind) -> Self {
        Self {
            kind,
            message: message_for(provider, kind).to_string(),
        }
    }
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Points {
    pub earned: u32,
    pub earned_hardcore: u32,
    pub total: u32,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Hardcore {
    pub unlocked: usize,
    pub percent: u32,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RetroMatch {
    pub status: retro_db::MatchStatus,
    pub by: Option<retro_db::MatchBy>,
    pub reason: Option<String>,
    pub candidates: Vec<retro_db::RetroGame>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AchievementsView {
    pub game_id: String,
    pub source: Option<Source>,
    pub key_set: bool,
    pub steam_id_set: bool,
    pub checked: bool,
    pub achievements: Vec<Achievement>,
    pub total: usize,
    pub unlocked: usize,
    pub percent: u32,
    pub progress: ProgressState,
    pub progress_origin: Option<Origin>,
    pub updated_at: Option<i64>,
    pub problem: Option<Problem>,
    pub provider: Provider,
    pub providers: Vec<Provider>,
    pub game_url: Option<String>,
    pub title: Option<String>,
    pub console_name: Option<String>,
    pub points: Option<Points>,
    pub hardcore: Option<Hardcore>,
    #[serde(rename = "match")]
    pub retro_match: Option<RetroMatch>,
}

pub fn completion(unlocked: usize, total: usize) -> u32 {
    if total == 0 {
        return 0;
    }
    ((unlocked.min(total) as u64 * 100) / total as u64) as u32
}

pub fn offers_retro(conn: &Connection, game: &Game) -> Result<bool> {
    Ok(matching::rom_route(game).is_some()
        || retro_db::load_match(conn, &game.id)?.is_some_and(|m| m.by_user()))
}

pub fn providers_for(conn: &Connection, game: &Game) -> Result<Vec<Provider>> {
    let mut out = Vec::new();
    for provider in [Provider::Steam, Provider::Gog] {
        if source_for(conn, game, provider)?.is_some() {
            out.push(provider);
        }
    }
    if offers_retro(conn, game)? {
        out.push(Provider::RetroAchievements);
    }
    if out.is_empty() {
        out.push(Provider::Steam);
    }
    Ok(out)
}

pub fn primary_provider(conn: &Connection, game: &Game) -> Result<Provider> {
    Ok(providers_for(conn, game)?[0])
}

fn empty_view(game_id: &str, provider: Provider, providers: Vec<Provider>) -> AchievementsView {
    AchievementsView {
        game_id: game_id.to_string(),
        source: None,
        key_set: false,
        steam_id_set: false,
        checked: false,
        achievements: Vec::new(),
        total: 0,
        unlocked: 0,
        percent: 0,
        progress: ProgressState::Unknown,
        progress_origin: None,
        updated_at: None,
        problem: None,
        provider,
        providers,
        game_url: None,
        title: None,
        console_name: None,
        points: None,
        hardcore: None,
        retro_match: None,
    }
}

#[cfg(test)]
pub fn build_view(
    conn: &Connection,
    state: &AchievementsState,
    game_id: &str,
    key_set: bool,
    steam_id_set: bool,
    now: i64,
) -> Result<AchievementsView> {
    let game = require_game(conn, game_id)?;
    let provider = resolve_source(conn, &game)?.map_or(Provider::Steam, |s| s.provider);
    build_store_view(conn, state, &game, provider, key_set, steam_id_set, now)
}

pub fn build_store_view(
    conn: &Connection,
    state: &AchievementsState,
    game: &Game,
    provider: Provider,
    key_set: bool,
    steam_id_set: bool,
    now: i64,
) -> Result<AchievementsView> {
    let mut view = empty_view(&game.id, provider, providers_for(conn, game)?);
    view.key_set = key_set;
    view.steam_id_set = steam_id_set;
    let Some(source) = source_for(conn, game, provider)? else {
        return Ok(view);
    };
    let cache = load_cache(conn, source.provider, &source.external_id)?;
    let key = AppKey::of(&source);
    let kind = if !key_set {
        Some(match source.provider {
            Provider::Gog => ProblemKind::MissingSignIn,
            Provider::Steam | Provider::RetroAchievements => ProblemKind::MissingKey,
        })
    } else if let Some(kind) = state.problem_for(&key, now) {
        Some(kind)
    } else if !steam_id_set {
        Some(ProblemKind::MissingSteamId)
    } else {
        None
    };
    view.problem = kind.map(|kind| Problem::for_provider(source.provider, kind));
    view.source = Some(source);
    view.checked = cache.definitions.is_some();
    let unlocks: HashMap<&str, Option<i64>> = cache
        .progress
        .iter()
        .flatten()
        .map(|u| (u.id.as_str(), u.at))
        .collect();
    let percents = cache.percents.as_ref();
    for d in cache.definitions.iter().flatten() {
        let unlock = unlocks.get(d.id.as_str());
        view.achievements.push(Achievement {
            id: d.id.clone(),
            name: d.name.clone(),
            description: d.description.clone(),
            hidden: d.hidden,
            icon: d.icon.clone(),
            icon_locked: d.icon_locked.clone(),
            unlocked: unlock.is_some(),
            unlocked_at: unlock.copied().flatten(),
            global_percent: percents.and_then(|p| p.get(&d.id)).copied(),
            points: None,
            hardcore: false,
            hardcore_at: None,
        });
    }
    view.total = view.achievements.len();
    view.unlocked = view.achievements.iter().filter(|a| a.unlocked).count();
    view.percent = completion(view.unlocked, view.total);
    view.progress = match (&cache.progress, view.unlocked) {
        (None, _) => ProgressState::Unknown,
        (Some(_), 0) => ProgressState::None,
        (Some(_), _) => ProgressState::Recorded,
    };
    view.progress_origin = cache.origin;
    view.updated_at = if cache.progress.is_some() && cache.progress_at > 0 {
        Some(cache.progress_at)
    } else if cache.definitions.is_some() && cache.definitions_at > 0 {
        Some(cache.definitions_at)
    } else {
        None
    };
    Ok(view)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RetroFlags {
    pub key_set: bool,
    pub user_set: bool,
    pub enabled: bool,
}

pub fn retro_game_of(conn: &Connection, id: u32) -> Result<retro_db::RetroGame> {
    Ok(retro_db::listed_game(conn, id)?.unwrap_or_else(|| {
        let meta = retro_db::load_cache(conn, id).ok().and_then(|c| c.meta);
        retro_db::RetroGame {
            id,
            title: meta
                .as_ref()
                .map_or_else(|| format!("Game {id}"), |m| m.title.clone()),
            console_name: meta
                .as_ref()
                .and_then(|m| m.console_name.clone())
                .unwrap_or_default(),
            icon: meta
                .as_ref()
                .and_then(|m| m.icon.as_deref())
                .and_then(retro::image_url),
            achievements: 0,
            points: 0,
        }
    }))
}

pub fn build_retro_view(
    conn: &Connection,
    state: &AchievementsState,
    game_id: &str,
    flags: RetroFlags,
    now: i64,
) -> Result<AchievementsView> {
    let game = require_game(conn, game_id)?;
    let mut view = empty_view(
        game_id,
        Provider::RetroAchievements,
        providers_for(conn, &game)?,
    );
    view.key_set = flags.key_set;
    view.steam_id_set = flags.user_set;
    let row = retro_db::load_match(conn, game_id)?;
    let retro_id = row.as_ref().and_then(retro_db::MatchRow::matched_id);
    view.retro_match = Some(match &row {
        Some(r) => RetroMatch {
            status: r.status,
            by: r.by,
            reason: r.reason.clone(),
            candidates: if r.status == retro_db::MatchStatus::Ambiguous {
                r.candidates
                    .iter()
                    .map(|id| retro_game_of(conn, *id))
                    .collect::<Result<_>>()?
            } else {
                Vec::new()
            },
        },
        None if matching::rom_route(&game).is_some() => RetroMatch {
            status: retro_db::MatchStatus::Pending,
            by: None,
            reason: None,
            candidates: Vec::new(),
        },
        None => RetroMatch {
            status: retro_db::MatchStatus::Unmatched,
            by: None,
            reason: Some("This game has no ROM to identify. Choose the game manually.".into()),
            candidates: Vec::new(),
        },
    });
    let scope = retro_id.map(retro_sync::game_scope).unwrap_or_default();
    let kind = if !flags.enabled {
        Some(ProblemKind::Disabled)
    } else if !flags.key_set {
        Some(ProblemKind::MissingKey)
    } else if !flags.user_set {
        Some(ProblemKind::MissingUser)
    } else {
        state.retro.problem(&scope, now)
    };
    view.problem = kind.map(|k| Problem::for_provider(Provider::RetroAchievements, k));
    let Some(retro_id) = retro_id else {
        return Ok(view);
    };
    view.source = Some(Source {
        provider: Provider::RetroAchievements,
        external_id: retro_id.to_string(),
        manual: row.as_ref().is_some_and(retro_db::MatchRow::by_user),
    });
    view.game_url = Some(retro::game_url(retro_id));
    let cache = retro_db::load_cache(conn, retro_id)?;
    let listed = retro_db::listed_game(conn, retro_id)?;
    view.title = cache
        .meta
        .as_ref()
        .map(|m| m.title.clone())
        .or_else(|| listed.as_ref().map(|g| g.title.clone()));
    view.console_name = cache
        .meta
        .as_ref()
        .and_then(|m| m.console_name.clone())
        .or_else(|| {
            listed
                .as_ref()
                .map(|g| g.console_name.clone())
                .filter(|c| !c.is_empty())
        });
    let account = retro_db::account(conn)?;
    let progress = cache.progress_for(account.as_deref());
    view.checked = cache.definitions.is_some();
    let unlocks: HashMap<&str, &retro::RetroUnlock> = progress
        .into_iter()
        .flatten()
        .map(|u| (u.id.as_str(), u))
        .collect();
    let percents = cache.percents.as_ref();
    let mut points = Points {
        earned: 0,
        earned_hardcore: 0,
        total: 0,
    };
    for d in cache.definitions.iter().flatten() {
        let unlock = unlocks.get(d.id.as_str()).copied();
        points.total = points.total.saturating_add(d.points);
        if unlock.is_some() {
            points.earned = points.earned.saturating_add(d.points);
        }
        if unlock.is_some_and(|u| u.hardcore) {
            points.earned_hardcore = points.earned_hardcore.saturating_add(d.points);
        }
        let badge = d.badge.as_deref();
        view.achievements.push(Achievement {
            id: d.id.clone(),
            name: d.name.clone(),
            description: d.description.clone(),
            hidden: false,
            icon: badge.and_then(|b| retro::badge_url(b, false)),
            icon_locked: badge.and_then(|b| retro::badge_url(b, true)),
            unlocked: unlock.is_some(),
            unlocked_at: unlock.and_then(|u| u.at),
            global_percent: percents.and_then(|p| p.get(&d.id)).copied(),
            points: Some(d.points),
            hardcore: unlock.is_some_and(|u| u.hardcore),
            hardcore_at: unlock.and_then(|u| u.hardcore_at),
        });
    }
    view.total = view.achievements.len();
    view.unlocked = view.achievements.iter().filter(|a| a.unlocked).count();
    view.percent = completion(view.unlocked, view.total);
    if view.checked {
        let hard = view.achievements.iter().filter(|a| a.hardcore).count();
        view.hardcore = Some(Hardcore {
            unlocked: hard,
            percent: completion(hard, view.total),
        });
        view.points = Some(points);
    }
    view.progress = match (progress, view.unlocked) {
        (None, _) => ProgressState::Unknown,
        (Some(_), 0) => ProgressState::None,
        (Some(_), _) => ProgressState::Recorded,
    };
    view.progress_origin = progress.map(|_| Origin::Account);
    view.updated_at = if progress.is_some() && cache.progress_at > 0 {
        Some(cache.progress_at)
    } else if cache.definitions.is_some() && cache.definitions_at > 0 {
        Some(cache.definitions_at)
    } else {
        None
    };
    Ok(view)
}

fn err(e: impl Into<anyhow::Error>) -> String {
    format!("{:#}", e.into())
}

fn read_credentials(state: &AppState) -> Credentials {
    let key = crate::secrets::get_steam_owned_key(state).unwrap_or_else(|_| {
        log::warn!("The saved Steam Web API key could not be read.");
        None
    });
    let steam_id = crate::secrets::get_steam_owned_steam_id(state).unwrap_or_else(|_| {
        log::warn!("The saved SteamID64 could not be read.");
        None
    });
    Credentials { key, steam_id }
}

pub fn retro_flags(conn: &Connection) -> Result<RetroFlags> {
    let flags = crate::secrets::stored_flags(conn)?;
    Ok(RetroFlags {
        key_set: flags.retro_key,
        user_set: flags.retro_username,
        enabled: retro_db::enabled(conn)?,
    })
}

fn chosen_provider(
    conn: &Connection,
    game_id: &str,
    provider: Option<Provider>,
) -> Result<Provider> {
    match provider {
        Some(p) => Ok(p),
        None => primary_provider(conn, &require_game(conn, game_id)?),
    }
}

pub fn view_for(
    state: &AppState,
    game_id: &str,
    provider: Option<Provider>,
) -> Result<AchievementsView> {
    let provider = chosen_provider(&state.db.lock(), game_id, provider)?;
    match provider {
        Provider::Steam => {
            let key_set = crate::secrets::has_steam_owned_key(state)?;
            let steam_id_set = crate::secrets::has_steam_owned_steam_id(state)?;
            let conn = state.db.lock();
            let game = require_game(&conn, game_id)?;
            build_store_view(
                &conn,
                &state.achievements,
                &game,
                Provider::Steam,
                key_set,
                steam_id_set,
                now_ms(),
            )
        }
        Provider::Gog => {
            let conn = state.db.lock();
            let game = require_game(&conn, game_id)?;
            let ready = crate::accounts::stores::gog_ready(&conn)?;
            build_store_view(
                &conn,
                &state.gog_achievements,
                &game,
                Provider::Gog,
                ready,
                ready,
                now_ms(),
            )
        }
        Provider::RetroAchievements => {
            let conn = state.db.lock();
            build_retro_view(
                &conn,
                &state.achievements,
                game_id,
                retro_flags(&conn)?,
                now_ms(),
            )
        }
    }
}

pub fn flush_notices(
    conn: &Connection,
    state: &AchievementsState,
    provider: Provider,
    game: &Game,
    external_id: &str,
    now: i64,
) -> Result<Vec<notices::UnlockNotice>> {
    let mut out = Vec::new();
    for pending in state.take_pending(external_id) {
        out.extend(notices::announce(
            conn,
            provider,
            &pending.account,
            external_id,
            Some(&game.id),
            &game.title,
            pending.candidates,
            now,
        )?);
    }
    out.truncate(notices::MAX_PER_REFRESH);
    Ok(out)
}

pub fn flush_steam_notices(
    conn: &Connection,
    state: &AchievementsState,
    game: &Game,
    external_id: &str,
    now: i64,
) -> Result<Vec<notices::UnlockNotice>> {
    flush_notices(conn, state, Provider::Steam, game, external_id, now)
}

#[derive(Debug, Default)]
pub struct GameRefresh {
    pub changed: bool,
    pub notices: Vec<notices::UnlockNotice>,
    pub needs_match: bool,
}

pub async fn refresh_steam_game(
    state: &AppState,
    remote: &Remote,
    game_id: &str,
    mode: Mode,
) -> Result<GameRefresh> {
    let (game, source) = {
        let conn = state.db.lock();
        let game = require_game(&conn, game_id)?;
        let source = source_for(&conn, &game, Provider::Steam)?;
        (game, source)
    };
    let Some(source) = source else {
        return Ok(GameRefresh::default());
    };
    let ctx = Ctx {
        db: &state.db,
        state: &state.achievements,
        remote,
        clock: &now_ms,
    };
    let changed = refresh(&ctx, &source, &|| read_credentials(state), mode).await?;
    let notices = flush_steam_notices(
        &state.db.lock(),
        &state.achievements,
        &game,
        &source.external_id,
        now_ms(),
    )?;
    Ok(GameRefresh {
        changed,
        notices,
        needs_match: false,
    })
}

pub async fn refresh_gog_game(state: &AppState, game_id: &str, mode: Mode) -> Result<GameRefresh> {
    let (game, source) = {
        let conn = state.db.lock();
        let game = require_game(&conn, game_id)?;
        let source = source_for(&conn, &game, Provider::Gog)?;
        (game, source)
    };
    let Some(source) = source else {
        return Ok(GameRefresh::default());
    };
    let ctx = gog::Ctx {
        db: &state.db,
        state: &state.gog_achievements,
        endpoints: &crate::accounts::gog::Endpoints::production(),
        clock: &now_ms,
    };
    let connect = || crate::accounts::stores::gog_client(state);
    let changed = gog::refresh(&ctx, &source, connect, mode).await?;
    let notices = flush_notices(
        &state.db.lock(),
        &state.gog_achievements,
        Provider::Gog,
        &game,
        &source.external_id,
        now_ms(),
    )?;
    Ok(GameRefresh {
        changed,
        notices,
        needs_match: false,
    })
}

pub async fn refresh_retro_game(
    state: &AppState,
    api: &retro::Api,
    game_id: &str,
    mode: Mode,
) -> Result<GameRefresh> {
    let (game, row) = {
        let conn = state.db.lock();
        let game = require_game(&conn, game_id)?;
        let row = retro_db::load_match(&conn, game_id)?;
        (game, row)
    };
    let Some(retro_id) = row.as_ref().and_then(retro_db::MatchRow::matched_id) else {
        let needs_match = row.is_none_or(|r| !r.by_user()) && matching::rom_route(&game).is_some();
        return Ok(GameRefresh {
            needs_match,
            ..Default::default()
        });
    };
    let creds = || retro_commands::read_creds(&state.db);
    let ctx = retro_sync::RetroCtx {
        db: &state.db,
        state: &state.achievements.retro,
        api,
        clock: &now_ms,
        creds: &creds,
    };
    let outcome = retro_sync::refresh_game(&ctx, retro_id, mode).await?;
    let notices = match (&outcome.account, outcome.notices.is_empty()) {
        (Some(account), false) => retro_sync::announce_retro(
            &state.db.lock(),
            account,
            retro_id,
            Some(&game.id),
            &game.title,
            outcome.notices,
            now_ms(),
        )?,
        _ => Vec::new(),
    };
    Ok(GameRefresh {
        changed: outcome.changed,
        notices,
        needs_match: false,
    })
}

async fn refresh_provider(
    state: &AppState,
    game_id: &str,
    provider: Provider,
    mode: Mode,
) -> CmdResult<GameRefresh> {
    match provider {
        Provider::Steam => {
            let remote = Remote::production()
                .map_err(|_| "Could not start the Steam client.".to_string())?;
            refresh_steam_game(state, &remote, game_id, mode)
                .await
                .map_err(err)
        }
        Provider::Gog => refresh_gog_game(state, game_id, mode).await.map_err(err),
        Provider::RetroAchievements => {
            let api = retro::Api::production()
                .map_err(|_| "Could not start the RetroAchievements client.".to_string())?;
            refresh_retro_game(state, &api, game_id, mode)
                .await
                .map_err(err)
        }
    }
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Changed<'a> {
    pub(crate) game_id: &'a str,
}

pub(crate) fn emit_notices(app: &AppHandle, notices: &[notices::UnlockNotice]) {
    if !notices.is_empty() {
        let _ = app.emit("achievements:unlocked", notices);
    }
}

#[tauri::command]
pub async fn achievements_get(
    app: AppHandle,
    state: State<'_, AppState>,
    game_id: String,
    provider: Option<Provider>,
) -> CmdResult<AchievementsView> {
    let view = view_for(&state, &game_id, provider).map_err(err)?;
    if view.provider == Provider::RetroAchievements
        && view
            .retro_match
            .as_ref()
            .is_some_and(|m| m.by != Some(retro_db::MatchBy::User))
    {
        retro_commands::kick_for_page(&app, &game_id);
    }
    Ok(view)
}

#[tauri::command]
pub async fn achievements_refresh(
    app: AppHandle,
    state: State<'_, AppState>,
    game_id: String,
    force: bool,
    provider: Option<Provider>,
) -> CmdResult<AchievementsView> {
    let mode = if force { Mode::Manual } else { Mode::Auto };
    let provider = chosen_provider(&state.db.lock(), &game_id, provider).map_err(err)?;
    let outcome = refresh_provider(&state, &game_id, provider, mode).await?;
    if outcome.needs_match {
        retro_commands::kick_for_page(&app, &game_id);
    }
    emit_notices(&app, &outcome.notices);
    view_for(&state, &game_id, Some(provider)).map_err(err)
}

pub fn set_retro_source(conn: &Connection, game_id: &str, input: &str) -> Result<()> {
    let id = retro::parse_game_input(input)?;
    require_game(conn, game_id)?;
    retro_db::set_user_match(conn, game_id, Some(id))
}

pub fn clear_retro_source(conn: &Connection, game_id: &str) -> Result<()> {
    require_game(conn, game_id)?;
    retro_db::set_user_match(conn, game_id, None)
}

#[tauri::command]
pub async fn achievements_set_source(
    state: State<'_, AppState>,
    game_id: String,
    app_id: String,
    provider: Option<Provider>,
) -> CmdResult<AchievementsView> {
    let provider = chosen_provider(&state.db.lock(), &game_id, provider).map_err(err)?;
    let shown = match provider {
        Provider::Steam | Provider::Gog => {
            set_source(&state.db.lock(), &game_id, &app_id).map_err(err)?;
            Provider::Steam
        }
        Provider::RetroAchievements => {
            set_retro_source(&state.db.lock(), &game_id, &app_id).map_err(err)?;
            Provider::RetroAchievements
        }
    };
    view_for(&state, &game_id, Some(shown)).map_err(err)
}

#[tauri::command]
pub async fn achievements_clear_source(
    state: State<'_, AppState>,
    game_id: String,
    provider: Option<Provider>,
) -> CmdResult<AchievementsView> {
    let provider = chosen_provider(&state.db.lock(), &game_id, provider).map_err(err)?;
    let still = {
        let conn = state.db.lock();
        match provider {
            Provider::Steam | Provider::Gog => clear_source(&conn, &game_id).map_err(err)?,
            Provider::RetroAchievements => clear_retro_source(&conn, &game_id).map_err(err)?,
        }
        providers_for(&conn, &require_game(&conn, &game_id).map_err(err)?)
            .map_err(err)?
            .contains(&provider)
    };
    view_for(&state, &game_id, still.then_some(provider)).map_err(err)
}

pub fn after_sessions(app: &AppHandle, game_ids: Vec<String>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(SESSION_DELAY).await;
        let remote = Remote::production().ok();
        let api = retro::Api::production().ok();
        let mut seen = HashSet::new();
        for game_id in game_ids {
            if !seen.insert(game_id.clone()) {
                continue;
            }
            let state = app.state::<AppState>();
            let providers = {
                let conn = state.db.lock();
                match db::get_game(&conn, &game_id) {
                    Ok(Some(game)) => providers_for(&conn, &game).unwrap_or_default(),
                    _ => Vec::new(),
                }
            };
            let mut changed = false;
            for provider in providers {
                let result = match (provider, &remote, &api) {
                    (Provider::Steam, Some(remote), _) => {
                        refresh_steam_game(&state, remote, &game_id, Mode::Session).await
                    }
                    (Provider::Gog, _, _) => {
                        refresh_gog_game(&state, &game_id, Mode::Session).await
                    }
                    (Provider::RetroAchievements, _, Some(api)) => {
                        refresh_retro_game(&state, api, &game_id, Mode::Session).await
                    }
                    _ => continue,
                };
                match result {
                    Ok(outcome) => {
                        changed |= outcome.changed;
                        emit_notices(&app, &outcome.notices);
                    }
                    Err(e) => {
                        log::warn!("Could not refresh achievements after a session: {e:#}")
                    }
                }
            }
            if changed {
                let _ = app.emit("achievements:changed", Changed { game_id: &game_id });
            }
        }
    });
}

#[cfg(test)]
#[path = "mod.tests.rs"]
mod tests;
