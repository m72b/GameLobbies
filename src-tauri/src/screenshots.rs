// The user's own screenshots, bound to a game (`game_screenshots`).
// Only files chosen in the native picker or found in Steam's screenshot folders are read; the
// renderer never supplies a path. Each must be a regular file (no link), under
// `MAX_SCREENSHOT_BYTES`, and an image by its magic bytes; the original is only read. Stored under
// hashed names through a temporary file; `lobby-shot://` serves only the exact two-part shape
// (`resolve_request`); `sweep_files` only looks inside the screenshots folder at names it creates.

use crate::db::{self, Db};
use crate::state::AppState;
use crate::types::{now_ms, GamePageCustom};
use anyhow::{anyhow, bail, Result};
use regex::Regex;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::borrow::Cow;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, SystemTime};
use tauri::http::{header, Request, Response, StatusCode};
use tauri::{AppHandle, Emitter, Manager, Runtime, State, UriSchemeContext, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

pub const MAX_SCREENSHOT_BYTES: u64 = 40 * 1024 * 1024;
const MAX_DIMENSION: u32 = 16_384;
pub const MAX_STEAM_IMPORT: usize = 200;
pub const EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "gif"];
pub const SHOT_PREFIX: &str = "lobby-shot://";
const TEMP_MIN_AGE: Duration = Duration::from_secs(10 * 60);

static DIR_NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9a-f]{16}$").unwrap());
static FILE_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[0-9a-f]{32}\.(png|jpg|webp|gif)$").unwrap());
static TEMP_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[0-9a-f]{32}\.(png|jpg|webp|gif)\.[0-9a-f-]{36}\.tmp$").unwrap()
});

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Screenshot {
    pub id: String,
    pub game_id: String,
    pub src: String,
    pub width: u32,
    pub height: u32,
    pub added_at: i64,
    pub taken_at: Option<i64>,
    pub source: String,
    pub missing: bool,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AddResult {
    pub screenshots: Vec<Screenshot>,
    pub added: usize,
    pub duplicates: usize,
    pub restored: usize,
    pub errors: Vec<String>,
}

pub fn dir_for(game_id: &str) -> String {
    hex(&Sha256::digest(game_id.as_bytes()))[..16].to_string()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn valid_relative(relative: &str) -> Option<(&str, &str)> {
    let (dir, file) = relative.split_once('/')?;
    (DIR_NAME.is_match(dir) && FILE_NAME.is_match(file)).then_some((dir, file))
}

pub fn resolve_request(root: &Path, uri_path: &str) -> Option<PathBuf> {
    let raw = uri_path.strip_prefix('/')?;
    let decoded = percent_encoding::percent_decode_str(raw)
        .decode_utf8()
        .ok()?;
    let (dir, file) = valid_relative(&decoded)?;
    Some(root.join(dir).join(file))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Png,
    Jpeg,
    Webp,
    Gif,
    Bmp,
}

fn sniff(bytes: &[u8]) -> Option<Kind> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(Kind::Png)
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(Kind::Jpeg)
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some(Kind::Webp)
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some(Kind::Gif)
    } else if bytes.len() >= 26 && bytes.starts_with(b"BM") {
        Some(Kind::Bmp)
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Prepared {
    pub bytes: Vec<u8>,
    pub ext: &'static str,
    pub width: u32,
    pub height: u32,
    pub hash: String,
}

fn limits() -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    limits
}

pub fn prepare(original: Vec<u8>) -> Result<Prepared> {
    let kind =
        sniff(&original).ok_or_else(|| anyhow!("not a PNG, JPEG, WebP, GIF or BMP image"))?;
    let hash = hex(&Sha256::digest(&original))[..32].to_string();
    let reader = |format: image::ImageFormat| {
        let mut reader = image::ImageReader::with_format(std::io::Cursor::new(&original), format);
        reader.limits(limits());
        reader
    };
    let (bytes, ext, (width, height)) = match kind {
        Kind::Bmp => {
            let image = reader(image::ImageFormat::Bmp)
                .decode()
                .map_err(|_| anyhow!("the BMP file could not be read"))?;
            let dims = (image.width(), image.height());
            let mut out = Vec::new();
            image
                .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
                .map_err(|_| anyhow!("the BMP file could not be converted"))?;
            (out, "png", dims)
        }
        Kind::Gif => {
            let w = u16::from_le_bytes([original[6], original[7]]) as u32;
            let h = u16::from_le_bytes([
                original.get(8).copied().unwrap_or(0),
                original.get(9).copied().unwrap_or(0),
            ]) as u32;
            let dims = (w, h);
            (original, "gif", dims)
        }
        other => {
            let (format, ext) = match other {
                Kind::Png => (image::ImageFormat::Png, "png"),
                Kind::Jpeg => (image::ImageFormat::Jpeg, "jpg"),
                _ => (image::ImageFormat::WebP, "webp"),
            };
            let dims = reader(format)
                .into_dimensions()
                .map_err(|_| anyhow!("the image could not be read"))?;
            (original, ext, dims)
        }
    };
    if width == 0 || height == 0 || width > MAX_DIMENSION || height > MAX_DIMENSION {
        bail!("the image size is not supported");
    }
    Ok(Prepared {
        bytes,
        ext,
        width,
        height,
        hash,
    })
}

#[cfg(windows)]
fn is_reparse_point(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_reparse_point(_meta: &std::fs::Metadata) -> bool {
    false
}

pub fn read_source(path: &Path, max: u64) -> Result<Vec<u8>> {
    let meta =
        std::fs::symlink_metadata(path).map_err(|_| anyhow!("the file could not be read"))?;
    if meta.file_type().is_symlink() || is_reparse_point(&meta) || !meta.is_file() {
        bail!("only regular files can be added (no links or shortcuts)");
    }
    if meta.len() > max {
        bail!("the file is larger than {} MB", max / (1024 * 1024));
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(max + 1).read_to_end(&mut bytes))
        .map_err(|_| anyhow!("the file could not be read"))?;
    if bytes.len() as u64 > max {
        bail!("the file is larger than {} MB", max / (1024 * 1024));
    }
    Ok(bytes)
}

fn write_atomic(root: &Path, dir: &str, file: &str, bytes: &[u8]) -> Result<()> {
    if !DIR_NAME.is_match(dir) || !FILE_NAME.is_match(file) {
        bail!("invalid screenshot name");
    }
    let folder = root.join(dir);
    std::fs::create_dir_all(&folder)?;
    let target = folder.join(file);
    match std::fs::symlink_metadata(&target) {
        Ok(meta) if meta.is_file() => return Ok(()),
        Ok(_) => bail!("the screenshot path is not a file"),
        Err(_) => {}
    }
    let temp = folder.join(format!("{file}.{}.tmp", uuid::Uuid::new_v4()));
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
        return Err(anyhow!("Could not save the screenshot: {e}"));
    }
    Ok(())
}

pub fn migrate(db: &Connection) -> Result<()> {
    let columns: std::collections::HashSet<String> = db
        .prepare("SELECT name FROM pragma_table_info('game_screenshots')")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if !columns.contains("takenAt") {
        db.execute_batch("ALTER TABLE game_screenshots ADD COLUMN takenAt INTEGER;")?;
    }
    if let Err(e) = fill_from_names(db, now_ms()) {
        log::warn!("Could not date earlier screenshots from their names: {e:#}");
    }
    Ok(())
}

fn fill_from_names(db: &Connection, now: i64) -> Result<usize> {
    let rows: Vec<(String, String)> = db
        .prepare("SELECT id,originalPath FROM game_screenshots WHERE takenAt IS NULL AND originalPath IS NOT NULL")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut filled = 0;
    for (id, path) in rows {
        if let Some(ms) = crate::taken::of_original_path(&path, now) {
            filled += db.execute(
                "UPDATE game_screenshots SET takenAt=?1 WHERE id=?2 AND takenAt IS NULL",
                params![ms, id],
            )?;
        }
    }
    Ok(filled)
}

fn read_row(row: &rusqlite::Row) -> rusqlite::Result<Screenshot> {
    let file: String = row.get("file")?;
    Ok(Screenshot {
        id: row.get("id")?,
        game_id: row.get("gameId")?,
        src: format!("{SHOT_PREFIX}{file}"),
        width: row.get::<_, i64>("width")?.clamp(0, MAX_DIMENSION as i64) as u32,
        height: row.get::<_, i64>("height")?.clamp(0, MAX_DIMENSION as i64) as u32,
        added_at: row.get("addedAt")?,
        taken_at: row.get::<_, Option<i64>>("takenAt").unwrap_or(None),
        source: row.get("source")?,
        missing: false,
    })
}

fn file_present(root: &Path, relative: &str) -> bool {
    valid_relative(relative).is_some_and(|(dir, file)| {
        std::fs::symlink_metadata(root.join(dir).join(file)).is_ok_and(|m| m.is_file())
    })
}

pub fn list(conn: &Connection, root: &Path, game_id: &str) -> Result<Vec<Screenshot>> {
    let mut stmt = conn.prepare(
        "SELECT * FROM game_screenshots WHERE gameId=? ORDER BY addedAt DESC, rowid DESC",
    )?;
    let rows = stmt
        .query_map([game_id], read_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows
        .into_iter()
        .filter(|s| valid_relative(&s.src[SHOT_PREFIX.len()..]).is_some())
        .map(|s| Screenshot {
            missing: !file_present(root, &s.src[SHOT_PREFIX.len()..]),
            ..s
        })
        .collect())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stored {
    Added,
    Duplicate,
    Restored,
}

#[allow(clippy::too_many_arguments)]
pub fn store(
    conn: &Connection,
    root: &Path,
    game_id: &str,
    picture: &Prepared,
    source: &str,
    original: Option<&Path>,
    added_at: i64,
    taken_at: Option<i64>,
) -> Result<Stored> {
    if db::get_game(conn, game_id)?.is_none() {
        bail!("Game not found.");
    }
    if let Some(taken) = taken_at {
        conn.execute(
            "UPDATE game_screenshots SET takenAt=?1 WHERE gameId=?2 AND hash=?3 AND takenAt IS NULL",
            params![taken, game_id, picture.hash],
        )?;
    }
    let existing: Option<String> = conn
        .query_row(
            "SELECT file FROM game_screenshots WHERE gameId=? AND hash=?",
            params![game_id, picture.hash],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(relative) = existing {
        if file_present(root, &relative) {
            return Ok(Stored::Duplicate);
        }
        let (dir, file) =
            valid_relative(&relative).ok_or_else(|| anyhow!("the stored screenshot is invalid"))?;
        if !file.ends_with(&format!(".{}", picture.ext)) {
            bail!("the stored screenshot has a different format");
        }
        write_atomic(root, dir, file, &picture.bytes)?;
        return Ok(Stored::Restored);
    }
    let dir = dir_for(game_id);
    let file = format!("{}.{}", picture.hash, picture.ext);
    write_atomic(root, &dir, &file, &picture.bytes)?;
    let source = if source == "steam" { "steam" } else { "user" };
    conn.execute(
        "INSERT INTO game_screenshots(id,gameId,file,hash,width,height,addedAt,source,originalPath,takenAt) VALUES(?,?,?,?,?,?,?,?,?,?)",
        params![
            uuid::Uuid::new_v4().to_string(),
            game_id,
            format!("{dir}/{file}"),
            picture.hash,
            picture.width,
            picture.height,
            added_at,
            source,
            original.map(|p| p.to_string_lossy().chars().take(4096).collect::<String>()),
            taken_at,
        ],
    )?;
    Ok(Stored::Added)
}

pub fn add_files(
    db: &Db,
    root: &Path,
    game_id: &str,
    paths: &[PathBuf],
    source: &str,
) -> Result<AddResult> {
    if db::get_game(&db.lock(), game_id)?.is_none() {
        bail!("Game not found.");
    }
    let mut result = AddResult::default();
    let base = now_ms();
    for (index, path) in paths.iter().enumerate() {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().chars().take(120).collect::<String>())
            .unwrap_or_else(|| "file".into());
        let prepared = read_source(path, MAX_SCREENSHOT_BYTES).and_then(prepare);
        let picture = match prepared {
            Ok(picture) => picture,
            Err(e) => {
                result.errors.push(format!("{name}: {e}"));
                continue;
            }
        };
        let taken_at = crate::taken::of_file(path, base);
        match store(
            &db.lock(),
            root,
            game_id,
            &picture,
            source,
            Some(path),
            base + index as i64,
            taken_at,
        ) {
            Ok(Stored::Added) => result.added += 1,
            Ok(Stored::Duplicate) => result.duplicates += 1,
            Ok(Stored::Restored) => result.restored += 1,
            Err(e) => result.errors.push(format!("{name}: {e}")),
        }
    }
    result.screenshots = list(&db.lock(), root, game_id)?;
    Ok(result)
}

pub fn remove(conn: &Connection, id: &str) -> Result<Option<String>> {
    let game_id: Option<String> = conn
        .query_row(
            "SELECT gameId FROM game_screenshots WHERE id=?",
            [id],
            |r| r.get(0),
        )
        .optional()?;
    if game_id.is_some() {
        conn.execute("DELETE FROM game_screenshots WHERE id=?", [id])?;
    }
    Ok(game_id)
}

pub fn sweep_files(conn: &Connection, root: &Path) -> Result<usize> {
    let Ok(dirs) = std::fs::read_dir(root) else {
        return Ok(0);
    };
    let referenced: std::collections::HashSet<String> = conn
        .prepare("SELECT file FROM game_screenshots")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let now = SystemTime::now();
    let mut removed = 0;
    for dir in dirs.flatten() {
        let dir_name = dir.file_name().to_string_lossy().into_owned();
        let is_dir = dir.file_type().is_ok_and(|t| t.is_dir());
        if !is_dir || !DIR_NAME.is_match(&dir_name) {
            continue;
        }
        let Ok(files) = std::fs::read_dir(dir.path()) else {
            continue;
        };
        for entry in files.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(meta) = entry.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let orphan =
                FILE_NAME.is_match(&name) && !referenced.contains(&format!("{dir_name}/{name}"));
            let stale_temp = TEMP_NAME.is_match(&name)
                && meta
                    .modified()
                    .ok()
                    .and_then(|m| now.duration_since(m).ok())
                    .is_some_and(|age| age >= TEMP_MIN_AGE);
            if (orphan || stale_temp) && std::fs::remove_file(entry.path()).is_ok() {
                removed += 1;
            }
        }
        let _ = std::fs::remove_dir(dir.path());
    }
    Ok(removed)
}

pub fn clean_up(state: &AppState) {
    if let Err(e) = sweep_files(&state.db.lock(), &state.screenshots_dir()) {
        log::warn!("Could not clean up screenshots: {e:#}");
    }
}

pub fn steam_screenshot_files(steam_dirs: &[PathBuf], app_id: &str) -> Vec<PathBuf> {
    if app_id.is_empty() || app_id.len() > 12 || !app_id.chars().all(|c| c.is_ascii_digit()) {
        return Vec::new();
    }
    let mut found: Vec<(SystemTime, PathBuf)> = Vec::new();
    for steam in steam_dirs {
        let Ok(accounts) = std::fs::read_dir(steam.join("userdata")) else {
            continue;
        };
        for account in accounts.flatten() {
            let name = account.file_name().to_string_lossy().into_owned();
            if name.is_empty() || name.len() > 20 || !name.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let folder = account
                .path()
                .join("760")
                .join("remote")
                .join(app_id)
                .join("screenshots");
            let Ok(files) = std::fs::read_dir(&folder) else {
                continue;
            };
            for file in files.flatten() {
                let path = file.path();
                let jpg = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("jpg"));
                let Ok(meta) = std::fs::symlink_metadata(&path) else {
                    continue;
                };
                if jpg && meta.is_file() && !is_reparse_point(&meta) {
                    found.push((meta.modified().unwrap_or(SystemTime::UNIX_EPOCH), path));
                }
            }
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    found.truncate(MAX_STEAM_IMPORT);
    found.into_iter().map(|(_, p)| p).collect()
}

pub fn protocol<R: Runtime>(
    ctx: UriSchemeContext<'_, R>,
    request: Request<Vec<u8>>,
) -> Response<Cow<'static, [u8]>> {
    if !crate::windows::is_main_label(ctx.webview_label()) {
        return crate::windows::forbidden_response();
    }
    let not_found = || {
        Response::builder()
            .status(StatusCode::NOT_FOUND)
            .body(Cow::Borrowed(&b"Not found"[..]))
            .unwrap()
    };
    let Some(state) = ctx.app_handle().try_state::<AppState>() else {
        return not_found();
    };
    let Some(file) = resolve_request(&state.screenshots_dir(), request.uri().path()) else {
        return not_found();
    };
    let regular =
        std::fs::symlink_metadata(&file).is_ok_and(|m| m.is_file() && !is_reparse_point(&m));
    let Some(bytes) = regular.then(|| std::fs::read(&file).ok()).flatten() else {
        return not_found();
    };
    let mime = match file.extension().and_then(|e| e.to_str()) {
        Some("png") => "image/png",
        Some("jpg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        _ => return not_found(),
    };
    Response::builder()
        .header(header::CONTENT_TYPE, mime)
        .header("X-Content-Type-Options", "nosniff")
        .body(Cow::Owned(bytes))
        .unwrap()
}

type CmdResult<T> = Result<T, String>;

fn err(e: impl Into<anyhow::Error>) -> String {
    format!("{:#}", e.into())
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Changed<'a> {
    game_id: &'a str,
}

fn notify(app: &AppHandle, game_id: &str) {
    let _ = app.emit("screenshots:changed", Changed { game_id });
}

#[tauri::command]
pub async fn screenshots_list(
    state: State<'_, AppState>,
    game_id: String,
) -> CmdResult<Vec<Screenshot>> {
    list(&state.db.lock(), &state.screenshots_dir(), &game_id).map_err(err)
}

#[tauri::command]
pub async fn screenshots_add(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    game_id: String,
) -> CmdResult<AddResult> {
    if db::get_game(&state.db.lock(), &game_id)
        .map_err(err)?
        .is_none()
    {
        return Err("Game not found.".into());
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    window
        .dialog()
        .file()
        .set_parent(&window)
        .add_filter(crate::messages::word("Images"), EXTENSIONS)
        .pick_files(move |paths| {
            let _ = tx.send(paths);
        });
    let paths: Vec<PathBuf> = rx
        .await
        .ok()
        .flatten()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| p.into_path().ok())
        .take(500)
        .collect();
    if paths.is_empty() {
        return Ok(AddResult {
            screenshots: list(&state.db.lock(), &state.screenshots_dir(), &game_id).map_err(err)?,
            ..Default::default()
        });
    }
    let root = state.screenshots_dir();
    let db_state = app.clone();
    let id = game_id.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let state = db_state.state::<AppState>();
        add_files(&state.db, &root, &id, &paths, "user")
    })
    .await
    .map_err(err)?
    .map_err(err)?;
    if result.added > 0 || result.restored > 0 {
        notify(&app, &game_id);
    }
    Ok(result)
}

#[tauri::command]
pub async fn screenshots_import_steam(
    app: AppHandle,
    state: State<'_, AppState>,
    game_id: String,
) -> CmdResult<AddResult> {
    let game = db::get_game(&state.db.lock(), &game_id)
        .map_err(err)?
        .ok_or("Game not found.")?;
    let app_id = crate::steamgriddb::steam_app_id(&game)
        .ok_or("This game has no Steam app ID.")?
        .to_string();
    let root = state.screenshots_dir();
    let handle = app.clone();
    let id = game_id.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let state = handle.state::<AppState>();
        let files = steam_screenshot_files(&crate::importers::steam::steam_client_dirs(), &app_id);
        if files.is_empty() {
            bail!("No Steam screenshots were found for this game on this PC.");
        }
        add_files(&state.db, &root, &id, &files, "steam")
    })
    .await
    .map_err(err)?
    .map_err(err)?;
    if result.added > 0 || result.restored > 0 {
        notify(&app, &game_id);
    }
    Ok(result)
}

#[tauri::command]
pub async fn screenshots_remove(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> CmdResult<Vec<Screenshot>> {
    let game_id = remove(&state.db.lock(), &id)
        .map_err(err)?
        .ok_or("That screenshot no longer exists.")?;
    clean_up(&state);
    notify(&app, &game_id);
    list(&state.db.lock(), &state.screenshots_dir(), &game_id).map_err(err)
}

#[tauri::command]
pub async fn screenshots_set_as_hero(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> CmdResult<GamePageCustom> {
    let (game_id, file): (String, String) = state
        .db
        .lock()
        .query_row(
            "SELECT gameId,file FROM game_screenshots WHERE id=?",
            [&id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(err)?
        .ok_or("That screenshot no longer exists.")?;
    let (dir, name) = valid_relative(&file).ok_or("That screenshot is unavailable.")?;
    let source = state.screenshots_dir().join(dir).join(name);
    let covers = state.covers_dir();
    let value = crate::art::import_image_file(&covers, &game_id, crate::art::Slot::Hero, &source)
        .map_err(err)?;
    let saved = crate::art::set_image(
        &state.db.lock(),
        &covers,
        &game_id,
        crate::art::Slot::Hero,
        Some(&value),
    );
    match saved {
        Ok(custom) => {
            let _ = app.emit("art:changed", Changed { game_id: &game_id });
            Ok(custom)
        }
        Err(e) => {
            if let Some(name) = crate::validation::lobby_cover_name(&value) {
                let _ = std::fs::remove_file(covers.join(name));
            }
            Err(err(e))
        }
    }
}

#[cfg(test)]
#[path = "screenshots.tests.rs"]
mod tests;
