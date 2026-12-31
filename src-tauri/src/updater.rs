// Signed self-updates (tauri-plugin-updater), driven only from these commands; the webviews have no
// updater or process permissions.
// The manifest is not signed itself, so everything from it is untrusted: the installer must carry a
// minisign signature from the key in `tauri.conf.json` naming the announced version
// (`requireSignedVersion`), the version must be newer, and release notes are reduced to short plain
// text. `updates_install` ends sessions and backs up the library before starting the installer.

use crate::db;
use crate::state::AppState;
use crate::tracker;
use crate::types::now_ms;
use rusqlite::{params, Connection, OptionalExtension};
use semver::Version;
use serde::Serialize;
use std::cmp::Ordering;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_updater::{Error as UpdaterError, Update, UpdaterExt};

type CmdResult<T> = Result<T, String>;

const CHECK_TIMEOUT: Duration = Duration::from_secs(30);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const READ_TIMEOUT: Duration = Duration::from_secs(60);
pub const NOTES_MAX_BYTES: usize = 4096;
const AUTO_CHECK_INTERVAL_MS: i64 = 24 * 60 * 60 * 1000;
const LAST_CHECK_KEY: &str = "updaterLastCheckAt";
const PROGRESS_INTERVAL: Duration = Duration::from_millis(150);
const READY_DELAY: Duration = Duration::from_millis(500);
const BUSY: &str =
    "GameLobbies is already checking for or installing an update. Wait for it to finish.";
pub const MAX_DOWNLOAD_BYTES: u64 = 300 * 1024 * 1024;
const BACKUP_PREFIX: &str = "library.sqlite.before-update-";
const BACKUPS_KEPT: usize = 3;
const MANUAL_CHECK_INTERVAL: Duration = Duration::from_secs(10);
const TOO_SOON: &str = "GameLobbies checked for updates a moment ago. Try again in a few seconds.";

type LastCheck = (Instant, Option<UpdateInfo>);

#[derive(Default)]
pub struct Updates {
    busy: tokio::sync::Mutex<()>,
    pending: Mutex<Option<Update>>,
    last_manual: Mutex<Option<LastCheck>>,
}

impl Updates {
    fn pending(&self) -> MutexGuard<'_, Option<Update>> {
        self.pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn last_manual(&self) -> MutexGuard<'_, Option<LastCheck>> {
        self.last_manual
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub available: bool,
    pub current_version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
struct Progress {
    downloaded: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    total: Option<u64>,
}

#[tauri::command]
pub async fn updates_check(app: AppHandle, updates: State<'_, Updates>) -> CmdResult<UpdateInfo> {
    let _busy = updates.busy.try_lock().map_err(|_| BUSY.to_string())?;
    let now = Instant::now();
    if let Some(recent) = recent_check(updates.last_manual().as_ref(), now) {
        return recent;
    }
    let result = check(&app, &updates).await.map_err(|f| f.message());
    *updates.last_manual() = Some((now, result.as_ref().ok().cloned()));
    result
}

#[tauri::command]
pub async fn updates_auto_check(
    app: AppHandle,
    state: State<'_, AppState>,
    updates: State<'_, Updates>,
) -> CmdResult<Option<UpdateInfo>> {
    let (enabled, last) = {
        let conn = state.db.lock();
        let enabled = db::get_settings(&conn)
            .map(|s| s.auto_check_updates)
            .unwrap_or(true);
        (enabled, last_check(&conn))
    };
    if !should_auto_check(enabled, last, now_ms()) {
        return Ok(None);
    }
    let Ok(_busy) = updates.busy.try_lock() else {
        return Ok(None);
    };
    match check(&app, &updates).await {
        Ok(info) => Ok(info.available.then_some(info)),
        Err(failure) => {
            log::warn!("Automatic update check failed: {}", failure.message());
            Ok(None)
        }
    }
}

#[tauri::command]
pub async fn updates_last(
    app: AppHandle,
    updates: State<'_, Updates>,
) -> CmdResult<Option<UpdateInfo>> {
    Ok(updates
        .pending()
        .as_ref()
        .map(|update| info(&app, Some(update))))
}

#[tauri::command]
pub async fn updates_install(app: AppHandle, updates: State<'_, Updates>) -> CmdResult<()> {
    let _busy = updates.busy.try_lock().map_err(|_| BUSY.to_string())?;
    let update = updates
        .pending()
        .clone()
        .ok_or("No update is waiting to be installed. Check for updates first.")?;
    let current = app.package_info().version.clone();
    let next = Version::parse(&update.version).map_err(|_| Failure::BadManifest.message())?;
    if !is_newer(&current, &next) {
        return Err(format!(
            "GameLobbies {next} is not newer than the installed version {current}, so it was not installed."
        ));
    }

    let bytes = download(&app, &update).await.map_err(|f| f.message())?;

    tracker::end_all_sessions(&app);
    let backup_app = app.clone();
    let version = update.version.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let state = backup_app.state::<AppState>();
        let backup = backup_database(&state.db.lock(), &state.data_dir, &version)?;
        if let Err(e) = prune_backups(&state.data_dir, BACKUPS_KEPT) {
            log::warn!("Could not remove old update backups: {e}");
        }
        anyhow::Ok(backup)
    })
    .await
    .map_err(|e| format!("The library backup failed: {e}"))?
    .map_err(|e| {
        format!("The library could not be backed up, so the update was not installed: {e:#}")
    })?;

    let _ = app.emit("updates:ready", ());
    tokio::time::sleep(READY_DELAY).await;
    crate::tray::allow_exit();
    if let Err(e) = update.install(&bytes) {
        crate::tray::cancel_exit();
        return Err(describe(&e).message());
    }
    app.restart()
}

async fn check(app: &AppHandle, updates: &Updates) -> Result<UpdateInfo, Failure> {
    let updater = app
        .updater_builder()
        .version_comparator(|current, release| is_newer(&current, &release.version))
        .timeout(CHECK_TIMEOUT)
        .configure_client(|client| {
            client
                .connect_timeout(CONNECT_TIMEOUT)
                .read_timeout(READ_TIMEOUT)
        })
        .build()
        .map_err(|e| describe(&e))?;
    let result = updater.check().await;
    let reached_server = match &result {
        Ok(_) => true,
        Err(e) => describe(e).reached_server(),
    };
    if reached_server {
        let state = app.state::<AppState>();
        let recorded = record_check(&state.db.lock(), now_ms());
        if let Err(e) = recorded {
            log::warn!("Could not store the update check time: {e:#}");
        }
    }
    let mut found = result.map_err(|e| describe(&e))?;
    if let Some(update) = found.as_mut() {
        let allowed = configured_download_prefixes(app)
            .iter()
            .any(|prefix| download_url_allowed(update.download_url.as_str(), prefix));
        if !allowed {
            *updates.pending() = None;
            return Err(Failure::UntrustedLocation);
        }
        update.timeout = None;
    }
    let info = info(app, found.as_ref());
    *updates.pending() = found;
    Ok(info)
}

async fn download(app: &AppHandle, update: &Update) -> Result<Vec<u8>, Failure> {
    let mut downloaded: u64 = 0;
    let mut total: Option<u64> = None;
    let mut last_emit: Option<Instant> = None;
    let too_large = tokio::sync::Notify::new();
    let transfer = update.download(
        |chunk, content_length| {
            downloaded = downloaded.saturating_add(chunk as u64);
            total = content_length;
            if exceeds_limit(downloaded, total) {
                too_large.notify_one();
                return;
            }
            let now = Instant::now();
            if progress_due(last_emit, now) {
                last_emit = Some(now);
                let _ = app.emit("updates:progress", Progress { downloaded, total });
            }
        },
        || {},
    );
    let bytes = with_size_limit(transfer, &too_large)
        .await?
        .map_err(|e| describe(&e))?;
    if bytes.len() as u64 > MAX_DOWNLOAD_BYTES {
        return Err(Failure::TooLarge);
    }
    let _ = app.emit(
        "updates:progress",
        Progress {
            downloaded: bytes.len() as u64,
            total: total.or(Some(bytes.len() as u64)),
        },
    );
    Ok(bytes)
}

fn info(app: &AppHandle, update: Option<&Update>) -> UpdateInfo {
    UpdateInfo {
        available: update.is_some(),
        current_version: app.package_info().version.to_string(),
        version: update.map(|u| u.version.clone()),
        date: update
            .and_then(|u| u.date)
            .map(|d| d.unix_timestamp().saturating_mul(1000)),
        notes: update
            .and_then(|u| u.body.as_deref())
            .and_then(sanitize_notes),
    }
}

async fn with_size_limit<F: Future>(
    transfer: F,
    too_large: &tokio::sync::Notify,
) -> Result<F::Output, Failure> {
    tokio::select! {
        biased;
        _ = too_large.notified() => Err(Failure::TooLarge),
        output = transfer => Ok(output),
    }
}

fn configured_download_prefixes(app: &AppHandle) -> Vec<String> {
    let config = app.config();
    let endpoints = config
        .plugins
        .0
        .get("updater")
        .and_then(|u| u.get("endpoints"))
        .and_then(serde_json::Value::as_array);
    download_prefixes(
        endpoints
            .into_iter()
            .flatten()
            .filter_map(serde_json::Value::as_str),
    )
}

pub fn download_prefix(endpoint: &str) -> Option<String> {
    let url = url::Url::parse(endpoint).ok()?;
    if url.scheme() != "https"
        || url.host_str() != Some("github.com")
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let mut segments = url.path_segments()?;
    let owner = segments.next().filter(|s| !s.is_empty())?;
    let repo = segments.next().filter(|s| !s.is_empty())?;
    Some(format!("/{owner}/{repo}/releases/download/"))
}

pub fn download_prefixes<'a>(endpoints: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut prefixes: Vec<String> = Vec::new();
    for prefix in endpoints.into_iter().filter_map(download_prefix) {
        if !prefixes.contains(&prefix) {
            prefixes.push(prefix);
        }
    }
    prefixes
}

pub fn download_url_allowed(download_url: &str, prefix: &str) -> bool {
    let Ok(url) = url::Url::parse(download_url) else {
        return false;
    };
    let path = url.path();
    url.scheme() == "https"
        && url.host_str() == Some("github.com")
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && path.len() > prefix.len()
        && path.starts_with(prefix)
        && !path.to_ascii_lowercase().contains("%2e")
        && !path.contains("/../")
}

pub fn exceeds_limit(downloaded: u64, total: Option<u64>) -> bool {
    downloaded > MAX_DOWNLOAD_BYTES || total.is_some_and(|t| t > MAX_DOWNLOAD_BYTES)
}

fn recent_check(last: Option<&LastCheck>, now: Instant) -> Option<CmdResult<UpdateInfo>> {
    let (at, info) = last?;
    if now.saturating_duration_since(*at) >= MANUAL_CHECK_INTERVAL {
        return None;
    }
    Some(info.clone().ok_or_else(|| TOO_SOON.to_string()))
}

pub fn is_newer(current: &Version, remote: &Version) -> bool {
    remote.cmp_precedence(current) == Ordering::Greater
}

pub fn should_auto_check(enabled: bool, last_check_at: Option<i64>, now: i64) -> bool {
    enabled
        && match last_check_at {
            None => true,
            Some(at) => at > now || now - at >= AUTO_CHECK_INTERVAL_MS,
        }
}

fn progress_due(last: Option<Instant>, now: Instant) -> bool {
    match last {
        None => true,
        Some(at) => now.saturating_duration_since(at) >= PROGRESS_INTERVAL,
    }
}

pub fn sanitize_notes(raw: &str) -> Option<String> {
    let text: String = raw
        .replace("\r\n", "\n")
        .chars()
        .map(|c| if c == '\r' { '\n' } else { c })
        .filter(|&c| c == '\n' || c == '\t' || !(c.is_control() || is_bidi_control(c)))
        .collect();
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    if text.len() <= NOTES_MAX_BYTES {
        return Some(text.to_string());
    }
    const ELLIPSIS: char = '…';
    let mut end = NOTES_MAX_BYTES - ELLIPSIS.len_utf8();
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut cut = text[..end].trim_end().to_string();
    cut.push(ELLIPSIS);
    Some(cut)
}

fn is_bidi_control(c: char) -> bool {
    crate::validation::is_bidi_or_hidden(c)
}

pub fn backup_file_name(version: &str) -> String {
    let safe: String = version
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
        .take(64)
        .collect();
    let safe = safe.trim_matches('.');
    let safe = if safe.is_empty() { "unknown" } else { safe };
    format!("library.sqlite.before-update-{safe}.bak")
}

fn backup_database(conn: &Connection, data_dir: &Path, version: &str) -> anyhow::Result<PathBuf> {
    let target = data_dir.join(backup_file_name(version));
    let partial = data_dir.join(format!("{}.partial", backup_file_name(version)));
    let _ = std::fs::remove_file(&partial);
    let result = conn
        .backup(rusqlite::DatabaseName::Main, &partial, None)
        .map_err(anyhow::Error::from)
        .and_then(|()| std::fs::rename(&partial, &target).map_err(anyhow::Error::from));
    if result.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    result.map(|()| target)
}

fn prune_backups(dir: &Path, keep: usize) -> std::io::Result<Vec<PathBuf>> {
    let mut backups: Vec<(SystemTime, String, PathBuf)> = std::fs::read_dir(dir)?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            if !(name.starts_with(BACKUP_PREFIX) && name.ends_with(".bak")) {
                return None;
            }
            let modified = entry.metadata().ok()?.modified().ok()?;
            Some((modified, name, entry.path()))
        })
        .collect();
    backups.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    let mut removed = Vec::new();
    for (_, _, path) in backups.into_iter().skip(keep) {
        std::fs::remove_file(&path)?;
        removed.push(path);
    }
    Ok(removed)
}

fn last_check(conn: &Connection) -> Option<i64> {
    conn.query_row(
        "SELECT value FROM settings WHERE key=?",
        [LAST_CHECK_KEY],
        |row| row.get::<_, String>(0),
    )
    .optional()
    .ok()
    .flatten()
    .and_then(|value| value.parse().ok())
}

fn record_check(conn: &Connection, at: i64) -> anyhow::Result<()> {
    conn.execute(
        "INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![LAST_CHECK_KEY, at.to_string()],
    )?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq)]
enum Failure {
    Offline,
    TimedOut,
    NoRelease,
    BadSignature,
    BadManifest,
    NoWindowsBuild,
    Download,
    UntrustedLocation,
    TooLarge,
    Other(String),
}

impl Failure {
    fn message(&self) -> String {
        match self {
            Self::Offline => {
                "Could not reach the update server. Check your internet connection and try again."
                    .into()
            }
            Self::TimedOut => "The update server took too long to respond. Try again later.".into(),
            Self::NoRelease => "No GameLobbies release has been published yet.".into(),
            Self::BadSignature => {
                "The update was rejected because its signature didn't match. Nothing was installed."
                    .into()
            }
            Self::BadManifest => "The update information from the server could not be read.".into(),
            Self::NoWindowsBuild => "The latest release has no Windows installer.".into(),
            Self::Download => "The update could not be downloaded. Try again later.".into(),
            Self::UntrustedLocation => "The update was rejected because it would be downloaded from an unexpected location. Nothing was installed.".into(),
            Self::TooLarge => format!(
                "The update was rejected because the download was larger than {} MB. Nothing was installed.",
                MAX_DOWNLOAD_BYTES / (1024 * 1024)
            ),
            Self::Other(message) => format!("The update failed: {message}"),
        }
    }

    fn reached_server(&self) -> bool {
        !matches!(self, Self::Offline | Self::TimedOut)
    }
}

fn describe(error: &UpdaterError) -> Failure {
    match error {
        UpdaterError::Reqwest(e) if e.is_timeout() => Failure::TimedOut,
        UpdaterError::Reqwest(e) if e.is_decode() => Failure::BadManifest,
        UpdaterError::Reqwest(_) => Failure::Offline,
        UpdaterError::ReleaseNotFound => Failure::NoRelease,
        UpdaterError::Minisign(_)
        | UpdaterError::Base64(_)
        | UpdaterError::SignatureUtf8(_)
        | UpdaterError::SignedVersionMismatch { .. }
        | UpdaterError::MissingSignedVersion => Failure::BadSignature,
        UpdaterError::Serialization(_) | UpdaterError::Semver(_) | UpdaterError::UrlParse(_) => {
            Failure::BadManifest
        }
        UpdaterError::TargetNotFound(_) | UpdaterError::TargetsNotFound(_) => {
            Failure::NoWindowsBuild
        }
        UpdaterError::Network(_) => Failure::Download,
        UpdaterError::Io(e) => Failure::Other(format!("the installer could not be started ({e})")),
        other => Failure::Other(other.to_string()),
    }
}

#[cfg(test)]
#[path = "updater.tests.rs"]
mod tests;
