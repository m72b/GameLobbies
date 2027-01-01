// Local cover cache: remote covers are downloaded once into the covers folder and served as
// `lobby-cover://cache-<url hash>-<content hash>.<ext>`; table `cover_cache` maps URL to file.
// One URL always maps to one file, so `cover == defaultCover` is preserved (both columns change in
// one statement). Safety: https only from `ALLOWED_HOSTS`, size cap while streaming, magic-byte
// checks, names derived from SHA-256 only, temporary file then rename. `sweep` deletes only files
// listed in the index (or matching the exact cache-name pattern); user uploads are never touched.

use crate::art::{sniff_image, MAX_IMAGE_BYTES};
use crate::db::Db;
use crate::state::AppState;
use crate::validation::LOBBY_COVER_PREFIX;
use anyhow::Result;
use futures_util::StreamExt;
use regex::Regex;
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};
use tauri::{AppHandle, Emitter, Manager};
use url::Url;

pub const ALLOWED_HOSTS: [&str; 7] = [
    "cdn2.steamgriddb.com",
    "steamgriddb.com",
    "cdn.akamai.steamstatic.com",
    "cdn.cloudflare.steamstatic.com",
    "shared.akamai.steamstatic.com",
    "steamcdn-a.akamaihd.net",
    crate::igdb::IMAGE_HOST,
];
pub const CONCURRENCY: usize = 4;
pub const MAX_ATTEMPTS: u32 = 4;
const TIMEOUT: Duration = Duration::from_secs(45);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_REDIRECTS: usize = 3;
const MAX_URL_LEN: usize = 2048;
pub const STARTUP_DELAY: Duration = Duration::from_secs(4);
const RETRY_DELAYS: [Duration; 3] = [
    Duration::from_secs(60),
    Duration::from_secs(10 * 60),
    Duration::from_secs(60 * 60),
];
const GONE_RETRY_MS: i64 = 30 * 24 * 60 * 60 * 1000;
const BATCH_SIZE: usize = 8;
const BATCH_INTERVAL: Duration = Duration::from_millis(1500);
pub const SHRINK_ABOVE_BYTES: usize = 1_500_000;
pub const MAX_WIDTH: u32 = 600;
pub const MAX_HEIGHT: u32 = 900;
const JPEG_QUALITY: u8 = 85;
const FILE_SWEEP_MIN_AGE: Duration = Duration::from_secs(10 * 60);

const FILE_PREFIX: &str = "cache-";
static CACHE_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^cache-[0-9a-f]{16}-[0-9a-f]{12}\.(png|jpg|webp|gif|avif)$").unwrap()
});
static CACHE_TEMP_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^cache-[0-9a-f]{16}-[0-9a-f]{12}\.(png|jpg|webp|gif|avif)\.[0-9a-f-]{36}\.tmp$")
        .unwrap()
});

pub type Allow = fn(&Url) -> bool;

pub fn is_allowed(url: &Url) -> bool {
    let plain = url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none();
    let host = url.host_str().map(str::to_ascii_lowercase);
    let listed = host.as_deref().is_some_and(|h| ALLOWED_HOSTS.contains(&h));
    let commons = host.as_deref() == Some(crate::wikimedia::licence::IMAGE_HOST)
        && crate::wikimedia::licence::valid_image_url(url.as_str());
    plain && (listed || commons)
}

pub fn cacheable(raw: &str, allow: Allow) -> Option<Url> {
    if raw.len() > MAX_URL_LEN || raw.starts_with(LOBBY_COVER_PREFIX) {
        return None;
    }
    Url::parse(raw).ok().filter(allow)
}

pub fn local_value(file: &str) -> String {
    format!("{LOBBY_COVER_PREFIX}{file}")
}

pub fn is_cache_file_name(name: &str) -> bool {
    CACHE_NAME.is_match(name)
}

#[derive(Debug, Clone, PartialEq)]
pub enum FetchError {
    NotAllowed,
    Http(u16),
    TooLarge,
    NotImage,
    Network(String),
    Io(String),
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAllowed => f.write_str("the image host is not allowed"),
            Self::Http(code) => write!(f, "HTTP {code}"),
            Self::TooLarge => f.write_str("the image is too large"),
            Self::NotImage => f.write_str("the download is not a supported image"),
            Self::Network(msg) => write!(f, "network error: {msg}"),
            Self::Io(msg) => write!(f, "could not save the image: {msg}"),
        }
    }
}

impl std::error::Error for FetchError {}

impl FetchError {
    fn is_permanent(&self) -> bool {
        matches!(self, Self::Http(404 | 410) | Self::TooLarge)
    }
}

fn network(e: reqwest::Error) -> FetchError {
    if e.is_redirect() {
        FetchError::NotAllowed
    } else {
        FetchError::Network(e.without_url().to_string())
    }
}

pub fn http_client(allow: Allow, timeout: Duration) -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(timeout)
        .connect_timeout(CONNECT_TIMEOUT.min(timeout))
        .redirect(reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() > MAX_REDIRECTS {
                attempt.error("too many redirects")
            } else if allow(attempt.url()) {
                attempt.follow()
            } else {
                attempt.error("redirect to a host that is not allowed")
            }
        }))
        .user_agent(crate::wikimedia::http::USER_AGENT)
        .build()
}

pub async fn download(
    client: &reqwest::Client,
    raw: &str,
    allow: Allow,
    max_bytes: u64,
) -> Result<Vec<u8>, FetchError> {
    let url = Url::parse(raw).map_err(|_| FetchError::NotAllowed)?;
    if !allow(&url) {
        return Err(FetchError::NotAllowed);
    }
    let mut response = client.get(url).send().await.map_err(network)?;
    if !allow(response.url()) {
        return Err(FetchError::NotAllowed);
    }
    let status = response.status();
    if !status.is_success() {
        return Err(FetchError::Http(status.as_u16()));
    }
    if response.content_length().is_some_and(|len| len > max_bytes) {
        return Err(FetchError::TooLarge);
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(network)? {
        if (body.len() + chunk.len()) as u64 > max_bytes {
            return Err(FetchError::TooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

pub fn sniff(bytes: &[u8]) -> Option<&'static str> {
    sniff_image(bytes)
        .or_else(|| (bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")).then_some("gif"))
}

pub fn is_apng(bytes: &[u8]) -> bool {
    let Some(mut rest) = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n".as_slice()) else {
        return false;
    };
    while rest.len() >= 8 {
        let len = u32::from_be_bytes([rest[0], rest[1], rest[2], rest[3]]) as usize;
        match &rest[4..8] {
            b"acTL" => return true,
            b"IDAT" | b"IEND" => return false,
            _ => {}
        }
        let Some(next) = len.checked_add(12).filter(|n| *n <= rest.len()) else {
            return false;
        };
        rest = &rest[next..];
    }
    false
}

pub fn is_animated_webp(bytes: &[u8]) -> bool {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return false;
    }
    let mut rest = &bytes[12..];
    while rest.len() >= 8 {
        let fourcc = &rest[..4];
        let len = u32::from_le_bytes([rest[4], rest[5], rest[6], rest[7]]) as usize;
        match fourcc {
            b"ANIM" | b"ANMF" => return true,
            b"VP8X" => return rest.get(8).is_some_and(|flags| flags & 0x02 != 0),
            _ => {}
        }
        let Some(next) = len.checked_add(8 + (len & 1)).filter(|n| *n <= rest.len()) else {
            return false;
        };
        rest = &rest[next..];
    }
    false
}

pub fn keep_original(bytes: &[u8], ext: &str) -> bool {
    match ext {
        "png" => is_apng(bytes),
        "webp" => is_animated_webp(bytes),
        "jpg" => false,
        _ => true,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    pub width: u32,
    pub height: u32,
    pub shrink_above_bytes: usize,
}

pub const COVER_BOUNDS: Bounds = Bounds {
    width: MAX_WIDTH,
    height: MAX_HEIGHT,
    shrink_above_bytes: SHRINK_ABOVE_BYTES,
};
pub const SCREENSHOT_BOUNDS: Bounds = Bounds {
    width: 1920,
    height: 1080,
    shrink_above_bytes: 4_000_000,
};

pub fn bounds_for(url: &str) -> Bounds {
    let igdb = url::Url::parse(url)
        .ok()
        .and_then(|u| {
            u.host_str()
                .map(|h| h.eq_ignore_ascii_case("images.igdb.com"))
        })
        .unwrap_or(false);
    if igdb {
        SCREENSHOT_BOUNDS
    } else {
        COVER_BOUNDS
    }
}

pub fn shrink_to(bytes: &[u8], ext: &str, bounds: Bounds) -> Option<(Vec<u8>, &'static str)> {
    use image::{ImageFormat, ImageReader, Limits};
    use std::io::Cursor;
    let format = match ext {
        "png" => ImageFormat::Png,
        "jpg" => ImageFormat::Jpeg,
        "webp" => ImageFormat::WebP,
        _ => return None,
    };
    let reader = || {
        let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
        let mut limits = Limits::default();
        limits.max_image_width = Some(12_000);
        limits.max_image_height = Some(12_000);
        limits.max_alloc = Some(512 * 1024 * 1024);
        reader.limits(limits);
        reader
    };
    let (width, height) = reader().into_dimensions().ok()?;
    let oversized = width > bounds.width || height > bounds.height;
    if !oversized && bytes.len() <= bounds.shrink_above_bytes {
        return None;
    }
    let mut img = reader().decode().ok()?;
    if oversized {
        img = img.resize(
            bounds.width,
            bounds.height,
            image::imageops::FilterType::CatmullRom,
        );
    }
    let transparent = img.color().has_alpha() && img.to_rgba8().pixels().any(|p| p.0[3] < 255);
    let mut out = Vec::new();
    let ext = if transparent {
        img.write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
            .ok()?;
        "png"
    } else {
        let rgb = img.to_rgb8();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY)
            .encode_image(&rgb)
            .ok()?;
        "jpg"
    };
    if !oversized && out.len() >= bytes.len() {
        return None;
    }
    Some((out, ext))
}

#[cfg(test)]
pub fn prepare(bytes: Vec<u8>) -> Result<(Vec<u8>, &'static str), FetchError> {
    prepare_with(bytes, COVER_BOUNDS)
}

pub fn prepare_with(bytes: Vec<u8>, bounds: Bounds) -> Result<(Vec<u8>, &'static str), FetchError> {
    let ext = sniff(&bytes).ok_or(FetchError::NotImage)?;
    if keep_original(&bytes, ext) {
        return Ok((bytes, ext));
    }
    Ok(shrink_to(&bytes, ext, bounds).unwrap_or((bytes, ext)))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn file_name(url: &str, content: &[u8], ext: &str) -> String {
    let url_hash = hex(&Sha256::digest(url.as_bytes()));
    let content_hash = hex(&Sha256::digest(content));
    format!(
        "{FILE_PREFIX}{}-{}.{ext}",
        &url_hash[..16],
        &content_hash[..12]
    )
}

pub fn write_file(covers_dir: &Path, name: &str, bytes: &[u8]) -> Result<(), FetchError> {
    let io = |e: std::io::Error| FetchError::Io(e.to_string());
    if !is_cache_file_name(name) {
        return Err(FetchError::Io("invalid file name".into()));
    }
    std::fs::create_dir_all(covers_dir).map_err(io)?;
    let target = covers_dir.join(name);
    match std::fs::symlink_metadata(&target) {
        Ok(meta) if meta.is_file() => return Ok(()),
        Ok(_) => return Err(FetchError::Io("the cache path is not a file".into())),
        Err(_) => {}
    }
    let temp = covers_dir.join(format!("{name}.{}.tmp", uuid::Uuid::new_v4()));
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .and_then(|mut f| {
            f.write_all(bytes)?;
            f.sync_all()
        })
        .and_then(|()| std::fs::rename(&temp, &target));
    if let Err(e) = written {
        let _ = std::fs::remove_file(&temp);
        if std::fs::symlink_metadata(&target).is_ok_and(|m| m.is_file()) {
            return Ok(());
        }
        return Err(io(e));
    }
    Ok(())
}

pub async fn fetch_to_file(
    client: &reqwest::Client,
    covers_dir: &Path,
    url: &str,
    allow: Allow,
) -> Result<String, FetchError> {
    let bytes = download(client, url, allow, MAX_IMAGE_BYTES).await?;
    let covers_dir = covers_dir.to_path_buf();
    let url = url.to_string();
    tokio::task::spawn_blocking(move || {
        let (bytes, ext) = prepare_with(bytes, bounds_for(&url))?;
        let name = file_name(&url, &bytes, ext);
        write_file(&covers_dir, &name, &bytes)?;
        Ok(name)
    })
    .await
    .map_err(|e| FetchError::Io(e.to_string()))?
}

pub fn lookup(conn: &Connection, url: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row("SELECT file FROM cover_cache WHERE url=?", [url], |r| {
            r.get(0)
        })
        .optional()?)
}

pub fn existing_file(conn: &Connection, covers_dir: &Path, url: &str) -> Result<Option<String>> {
    Ok(lookup(conn, url)?.filter(|file| {
        is_cache_file_name(file)
            && std::fs::symlink_metadata(covers_dir.join(file)).is_ok_and(|m| m.is_file())
    }))
}

pub fn source_of(conn: &Connection, value: &str) -> Result<String> {
    let Some(file) = value.strip_prefix(LOBBY_COVER_PREFIX) else {
        return Ok(value.to_string());
    };
    let url = conn
        .query_row("SELECT url FROM cover_cache WHERE file=?", [file], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(url.unwrap_or_else(|| value.to_string()))
}

pub fn commit(conn: &Connection, url: &str, file: &str) -> Result<usize> {
    let local = local_value(file);
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO cover_cache(url,file,fetchedAt) VALUES(?1,?2,?3)
         ON CONFLICT(url) DO UPDATE SET file=excluded.file,fetchedAt=excluded.fetchedAt",
        params![url, file, crate::types::now_ms()],
    )?;
    let changed = tx.execute(
        "UPDATE games SET cover=CASE WHEN cover=?1 THEN ?2 ELSE cover END,
                          defaultCover=CASE WHEN defaultCover=?1 THEN ?2 ELSE defaultCover END
         WHERE cover=?1 OR defaultCover=?1",
        params![url, local],
    )?;
    tx.commit()?;
    Ok(changed)
}

pub fn restore_missing(conn: &Connection, covers_dir: &Path) -> Result<usize> {
    let rows: Vec<(String, String)> = conn
        .prepare("SELECT url,file FROM cover_cache")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut changed = 0;
    for (url, file) in rows {
        if std::fs::symlink_metadata(covers_dir.join(&file)).is_ok_and(|m| m.is_file()) {
            continue;
        }
        let local = local_value(&file);
        changed += conn.execute(
            "UPDATE games SET cover=CASE WHEN cover=?1 THEN ?2 ELSE cover END,
                              defaultCover=CASE WHEN defaultCover=?1 THEN ?2 ELSE defaultCover END
             WHERE cover=?1 OR defaultCover=?1",
            params![local, url],
        )?;
        conn.execute("DELETE FROM cover_cache WHERE url=?", [&url])?;
    }
    Ok(changed)
}

pub fn remote_urls(conn: &Connection, allow: Allow) -> Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT cover FROM games WHERE cover LIKE 'http%'
         UNION SELECT defaultCover FROM games WHERE defaultCover LIKE 'http%'",
    )?;
    let values: Vec<String> = stmt
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(values
        .into_iter()
        .filter(|v| cacheable(v, allow).is_some())
        .collect())
}

fn referenced_files(conn: &Connection) -> Result<HashSet<String>> {
    let mut stmt = conn.prepare(
        "SELECT cover FROM games UNION SELECT defaultCover FROM games
         UNION SELECT hero FROM game_page_custom UNION SELECT logo FROM game_page_custom
         UNION SELECT json_extract(snapshot,'$.cover') FROM game_links
         UNION SELECT json_extract(snapshot,'$.defaultCover') FROM game_links",
    )?;
    let values: Vec<Option<String>> = stmt
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(values
        .into_iter()
        .flatten()
        .filter_map(|v| v.strip_prefix(LOBBY_COVER_PREFIX).map(str::to_owned))
        .collect())
}

pub fn sweep(conn: &Connection, covers_dir: &Path) -> Result<usize> {
    let referenced = referenced_files(conn)?;
    let mut referenced_urls = crate::igdb::referenced_image_urls(conn)?;
    referenced_urls.extend(crate::wikimedia::referenced_image_urls(conn)?);
    let rows: Vec<(String, String)> = conn
        .prepare("SELECT url,file FROM cover_cache")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut removed = 0;
    for (url, file) in rows {
        if referenced.contains(&file) || referenced_urls.contains(&url) {
            continue;
        }
        conn.execute("DELETE FROM cover_cache WHERE url=?", [&url])?;
        if is_cache_file_name(&file) && std::fs::remove_file(covers_dir.join(&file)).is_ok() {
            removed += 1;
        }
    }
    Ok(removed)
}

pub fn sweep_files(conn: &Connection, covers_dir: &Path) -> Result<usize> {
    let Ok(entries) = std::fs::read_dir(covers_dir) else {
        return Ok(0);
    };
    let referenced = referenced_files(conn)?;
    let indexed: HashSet<String> = conn
        .prepare("SELECT file FROM cover_cache")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let icons = crate::launchers::referenced_icons(conn)?;
    let now = SystemTime::now();
    let mut removed = 0;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let orphan = CACHE_TEMP_NAME.is_match(&name)
            || (is_cache_file_name(&name)
                && !indexed.contains(&name)
                && !referenced.contains(&name))
            || (crate::launchers::icon_file_ok(&name) && !icons.contains(&name));
        if !orphan {
            continue;
        }
        let old_enough = entry
            .metadata()
            .ok()
            .filter(|m| m.is_file())
            .and_then(|m| m.modified().ok())
            .and_then(|t| now.duration_since(t).ok())
            .is_some_and(|age| age >= FILE_SWEEP_MIN_AGE);
        if old_enough && std::fs::remove_file(entry.path()).is_ok() {
            removed += 1;
        }
    }
    Ok(removed)
}

#[derive(Debug, Default, PartialEq)]
pub struct PassOutcome {
    pub cached: usize,
    pub games_changed: usize,
    pub failed: Vec<String>,
    pub gone: Vec<String>,
}

/// Covers whose address gave a lasting error are left alone for a while, also after a restart.
fn known_gone(conn: &Connection, now: i64) -> Result<HashSet<String>> {
    conn.execute(
        "DELETE FROM cover_failures WHERE failedAt<?1 OR failedAt>?2",
        params![now - GONE_RETRY_MS, now],
    )?;
    Ok(conn
        .prepare("SELECT url FROM cover_failures")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

fn remember_gone(conn: &Connection, url: &str, now: i64) -> Result<()> {
    conn.execute(
        "INSERT INTO cover_failures(url,failedAt) VALUES(?1,?2)
         ON CONFLICT(url) DO UPDATE SET failedAt=excluded.failedAt",
        params![url, now],
    )?;
    Ok(())
}

pub async fn run_pass(
    db: &Db,
    covers_dir: &Path,
    client: &reqwest::Client,
    allow: Allow,
    skip: &(dyn Fn(&str) -> bool + Sync),
    on_batch: &mut (dyn FnMut() + Send),
) -> Result<PassOutcome> {
    let mut outcome = PassOutcome::default();
    let mut pending = 0usize;
    let mut todo = Vec::new();
    {
        let conn = db.lock();
        pending += restore_missing(&conn, covers_dir)?;
        let gone = known_gone(&conn, crate::types::now_ms())?;
        for url in remote_urls(&conn, allow)? {
            if let Some(file) = existing_file(&conn, covers_dir, &url)? {
                let changed = commit(&conn, &url, &file)?;
                outcome.cached += 1;
                outcome.games_changed += changed;
                pending += changed;
            } else if !skip(&url) && !gone.contains(&url) {
                todo.push(url);
            }
        }
    }
    let mut last_emit = Instant::now();
    let mut downloads = futures_util::stream::iter(todo)
        .map(|url| async move {
            let result = fetch_to_file(client, covers_dir, &url, allow).await;
            (url, result)
        })
        .buffer_unordered(CONCURRENCY);
    while let Some((url, result)) = downloads.next().await {
        match result {
            Ok(file) => match commit_present(&db.lock(), covers_dir, &url, &file)? {
                Some(changed) => {
                    outcome.cached += 1;
                    outcome.games_changed += changed;
                    pending += changed;
                }
                None => outcome.failed.push(url),
            },
            Err(e) => {
                log::warn!("Could not cache a cover: {e}");
                if e.is_permanent() {
                    remember_gone(&db.lock(), &url, crate::types::now_ms())?;
                    outcome.gone.push(url);
                } else {
                    outcome.failed.push(url);
                }
            }
        }
        if pending >= BATCH_SIZE || (pending > 0 && last_emit.elapsed() >= BATCH_INTERVAL) {
            on_batch();
            pending = 0;
            last_emit = Instant::now();
        }
    }
    drop(downloads);
    if let Err(e) = sweep(&db.lock(), covers_dir) {
        log::warn!("Could not clean up the cover cache: {e:#}");
    }
    if pending > 0 {
        on_batch();
    }
    Ok(outcome)
}

#[derive(Default)]
pub struct CacheState {
    running: AtomicBool,
    rerun: AtomicBool,
    retry_scheduled: AtomicBool,
    attempts: Mutex<HashMap<String, u32>>,
    client: OnceLock<reqwest::Client>,
}

impl CacheState {
    fn client(&self) -> Result<&reqwest::Client, FetchError> {
        if let Some(client) = self.client.get() {
            return Ok(client);
        }
        let client = http_client(is_allowed, TIMEOUT).map_err(network)?;
        Ok(self.client.get_or_init(|| client))
    }

    fn attempts(&self) -> std::sync::MutexGuard<'_, HashMap<String, u32>> {
        self.attempts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

pub async fn download_now(state: &AppState, url: &str) -> Option<String> {
    cacheable(url, is_allowed)?;
    let covers_dir = state.covers_dir();
    if let Ok(Some(file)) = existing_file(&state.db.lock(), &covers_dir, url) {
        return Some(file);
    }
    let result = match state.covers.client() {
        Ok(client) => fetch_to_file(client, &covers_dir, url, is_allowed).await,
        Err(e) => Err(e),
    };
    result
        .map_err(|e| log::warn!("Could not cache the chosen cover: {e}"))
        .ok()
}

pub fn adopt(
    conn: &Connection,
    covers_dir: &Path,
    url: &str,
    file: Option<&str>,
) -> Result<String> {
    if let Some(file) = file {
        if commit_present(conn, covers_dir, url, file)?.is_some() {
            return Ok(local_value(file));
        }
    }
    Ok(url.to_string())
}

fn commit_present(
    conn: &Connection,
    covers_dir: &Path,
    url: &str,
    file: &str,
) -> Result<Option<usize>> {
    let present = is_cache_file_name(file)
        && std::fs::symlink_metadata(covers_dir.join(file)).is_ok_and(|m| m.is_file());
    Ok(if present {
        Some(commit(conn, url, file)?)
    } else {
        None
    })
}

pub fn cached_value(conn: &Connection, covers_dir: &Path, value: &str) -> String {
    if cacheable(value, is_allowed).is_none() {
        return value.to_string();
    }
    match existing_file(conn, covers_dir, value) {
        Ok(Some(file)) => local_value(&file),
        _ => value.to_string(),
    }
}

pub fn needs_caching(value: Option<&str>) -> bool {
    value.is_some_and(|v| cacheable(v, is_allowed).is_some())
}

pub fn clean_up(state: &AppState) {
    if let Err(e) = sweep(&state.db.lock(), &state.covers_dir()) {
        log::warn!("Could not clean up the cover cache: {e:#}");
    }
    crate::screenshots::clean_up(state);
}

pub fn spawn_pass(app: &AppHandle, delay: Duration) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
        run_until_idle(&app).await;
    });
}

pub fn spawn_startup(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(STARTUP_DELAY).await;
        {
            let state = app.state::<AppState>();
            let covers_dir = state.covers_dir();
            let conn = state.db.lock();
            if let Err(e) = sweep_files(&conn, &covers_dir).and_then(|_| sweep(&conn, &covers_dir))
            {
                log::warn!("Could not clean up the cover cache: {e:#}");
            }
            let shots = state.screenshots_dir();
            if let Err(e) = crate::screenshots::sweep_files(&conn, &shots) {
                log::warn!("Could not clean up screenshots: {e:#}");
            }
        }
        run_until_idle(&app).await;
    });
}

async fn run_until_idle(app: &AppHandle) {
    let state = app.state::<AppState>();
    let cache = &state.covers;
    loop {
        cache.rerun.store(true, Ordering::SeqCst);
        loop {
            if cache.running.swap(true, Ordering::SeqCst) {
                return;
            }
            while cache.rerun.swap(false, Ordering::SeqCst) {
                pass_once(app, &state).await;
            }
            cache.running.store(false, Ordering::SeqCst);
            if !cache.rerun.load(Ordering::SeqCst) {
                break;
            }
        }
        let pending = failed_pending(&state);
        if pending.is_empty() || cache.retry_scheduled.swap(true, Ordering::SeqCst) {
            return;
        }
        let round = pending.iter().map(|(_, n)| *n).min().unwrap_or(1).max(1) - 1;
        tokio::time::sleep(RETRY_DELAYS[(round as usize).min(RETRY_DELAYS.len() - 1)]).await;
        cache.retry_scheduled.store(false, Ordering::SeqCst);
    }
}

fn failed_pending(state: &AppState) -> Vec<(String, u32)> {
    state
        .covers
        .attempts()
        .iter()
        .filter(|(_, n)| **n > 0 && **n < MAX_ATTEMPTS)
        .map(|(url, n)| (url.clone(), *n))
        .collect()
}

async fn pass_once(app: &AppHandle, state: &AppState) {
    let client = match state.covers.client() {
        Ok(client) => client,
        Err(e) => {
            log::warn!("Could not start the cover download client: {e}");
            return;
        }
    };
    let skip = |url: &str| {
        state
            .covers
            .attempts()
            .get(url)
            .is_some_and(|n| *n >= MAX_ATTEMPTS)
    };
    let emitter = app.clone();
    let mut on_batch = move || {
        let _ = emitter.emit("library:changed", ());
    };
    let outcome = run_pass(
        &state.db,
        &state.covers_dir(),
        client,
        is_allowed,
        &skip,
        &mut on_batch,
    )
    .await;
    match outcome {
        Ok(outcome) => {
            let mut attempts = state.covers.attempts();
            for url in &outcome.failed {
                *attempts.entry(url.clone()).or_default() += 1;
            }
            attempts.retain(|url, n| *n >= MAX_ATTEMPTS || outcome.failed.contains(url));
            if outcome.cached > 0 || !outcome.failed.is_empty() || !outcome.gone.is_empty() {
                log::info!(
                    "Cover cache: {} cached, {} failed, {} can't be loaded and wait a month.",
                    outcome.cached,
                    outcome.failed.len(),
                    outcome.gone.len()
                );
            }
        }
        Err(e) => log::warn!("Cover cache pass failed: {e:#}"),
    }
}

#[cfg(test)]
#[path = "covercache.tests.rs"]
mod tests;
