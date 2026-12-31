// Support diagnostics: a plain-text report the user can copy into a bug report, and the
// "open the logs folder" action.
//
// The report never contains a credential: key and token presence is a yes/no, the database is
// only counted, and the whole text (log lines included) goes through [`crate::redact`] before
// it leaves Rust. The renderer supplies no paths; the logs folder is fixed.

use crate::state::AppState;
use crate::{applog, redact, secrets};
use anyhow::Result;
use rusqlite::Connection;
use std::path::Path;
use tauri::{AppHandle, State};

pub const LOG_LINES: usize = 200;

type CmdResult<T> = Result<T, String>;

fn err(e: impl Into<anyhow::Error>) -> String {
    format!("{:#}", e.into())
}

pub struct Environment {
    pub app_version: String,
    pub windows: String,
    pub arch: String,
    pub webview: Option<String>,
    pub data_dir: String,
    pub update_endpoints: Vec<String>,
}

#[cfg(windows)]
pub fn windows_version() -> Option<String> {
    use winreg::enums::HKEY_LOCAL_MACHINE;
    use winreg::RegKey;
    let key = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
        .ok()?;
    let text = |name: &str| key.get_value::<String, _>(name).ok();
    let build: u32 = text("CurrentBuildNumber")?.trim().parse().ok()?;
    let revision = key.get_value::<u32, _>("UBR").ok();
    let mut name = text("ProductName").unwrap_or_else(|| "Windows".into());
    if build >= 22_000 {
        name = name.replacen("Windows 10", "Windows 11", 1);
    }
    let display = text("DisplayVersion")
        .map(|v| format!(" {v}"))
        .unwrap_or_default();
    let build = match revision {
        Some(r) => format!("{build}.{r}"),
        None => build.to_string(),
    };
    Some(format!("{name}{display} (build {build})"))
}

#[cfg(not(windows))]
pub fn windows_version() -> Option<String> {
    None
}

fn update_endpoints(app: &AppHandle) -> Vec<String> {
    app.config()
        .plugins
        .0
        .get("updater")
        .and_then(|u| u.get("endpoints"))
        .and_then(|e| e.as_array())
        .map(|list| {
            list.iter()
                .filter_map(|e| e.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn environment(app: &AppHandle, state: &AppState) -> Environment {
    Environment {
        app_version: app.package_info().version.to_string(),
        windows: windows_version().unwrap_or_else(|| std::env::consts::OS.to_string()),
        arch: std::env::consts::ARCH.to_string(),
        webview: tauri::webview_version().ok(),
        data_dir: state.data_dir.display().to_string(),
        update_endpoints: update_endpoints(app),
    }
}

fn store_counts(conn: &Connection) -> Result<Vec<(String, i64)>> {
    let mut stmt =
        conn.prepare("SELECT store, COUNT(*) FROM games GROUP BY store ORDER BY store")?;
    let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn file_size(path: &Path) -> Option<u64> {
    std::fs::metadata(path).ok().map(|m| m.len())
}

fn format_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}

fn yes_no(value: bool) -> &'static str {
    if value {
        "yes"
    } else {
        "no"
    }
}

pub fn render(
    env: &Environment,
    conn: &Connection,
    log_lines: &[String],
    profile: Option<&str>,
) -> Result<String> {
    let games: i64 = conn.query_row("SELECT COUNT(*) FROM games", [], |row| row.get(0))?;
    let stores = store_counts(conn)?;
    let flags = secrets::stored_flags(conn)?;
    let library = Path::new(&env.data_dir).join("library.sqlite");
    let wal = Path::new(&env.data_dir).join("library.sqlite-wal");
    let size = match file_size(&library) {
        Some(bytes) => {
            let wal = file_size(&wal).filter(|b| *b > 0);
            match wal {
                Some(w) => format!(
                    "{} (+ {} write-ahead log)",
                    format_bytes(bytes),
                    format_bytes(w)
                ),
                None => format_bytes(bytes),
            }
        }
        None => "unknown".into(),
    };
    let endpoint = if env.update_endpoints.is_empty() {
        "none configured".to_string()
    } else {
        env.update_endpoints.join(", ")
    };
    let channel = if env
        .update_endpoints
        .iter()
        .any(|e| e.contains("/releases/latest/"))
    {
        "stable (latest GitHub release)"
    } else {
        "custom"
    };
    let mut out = String::new();
    let mut line = |text: String| {
        out.push_str(&text);
        out.push('\n');
    };
    line("GameLobbies diagnostics".into());
    line(String::new());
    line(format!("App version: {}", env.app_version));
    line(format!("Windows: {}", env.windows));
    line(format!("Architecture: {}", env.arch));
    line(format!(
        "WebView2: {}",
        env.webview.as_deref().unwrap_or("unknown")
    ));
    line(format!("Data folder: {}", env.data_dir));
    line(format!("Library size: {size}"));
    line(format!("Games: {games}"));
    line(format!(
        "Stores: {}",
        if stores.is_empty() {
            "none".to_string()
        } else {
            stores
                .iter()
                .map(|(store, n)| format!("{store} {n}"))
                .collect::<Vec<_>>()
                .join(", ")
        }
    ));
    line(format!("Update channel: {channel}"));
    line(format!("Update endpoint: {endpoint}"));
    line(format!(
        "SteamGridDB API key set: {}",
        yes_no(flags.steamgriddb_key)
    ));
    line(format!(
        "IGDB credentials set: {} (Client ID set: {}; Client Secret set: {})",
        yes_no(flags.igdb_client_id && flags.igdb_client_secret),
        yes_no(flags.igdb_client_id),
        yes_no(flags.igdb_client_secret)
    ));
    line(format!(
        "Steam owned games import: {} (API key set: {}; SteamID set: {})",
        yes_no(flags.steam_owned_key && flags.steam_owned_steam_id),
        yes_no(flags.steam_owned_key),
        yes_no(flags.steam_owned_steam_id)
    ));
    line(format!(
        "RetroAchievements: {} (username set: {}; Web API key set: {}; turned on: {})",
        yes_no(flags.retro_username && flags.retro_key),
        yes_no(flags.retro_username),
        yes_no(flags.retro_key),
        yes_no(crate::achievements::retro_db::enabled(conn).unwrap_or(true))
    ));
    for store in crate::accounts::stores::SYNCED_STORES {
        line(format!(
            "{} signed in: {}",
            store.name(),
            yes_no(crate::accounts::session::exists(conn, store).unwrap_or(false))
        ));
    }
    line(String::new());
    line(format!("--- Last {} log lines ---", log_lines.len()));
    for l in log_lines {
        line(l.clone());
    }
    Ok(redact::redact_with(&out, profile))
}

fn build(app: &AppHandle, state: &AppState) -> Result<String> {
    let env = environment(app, state);
    let lines = applog::tail_lines(&state.data_dir, LOG_LINES);
    let conn = state.db.lock();
    render(
        &env,
        &conn,
        &lines,
        std::env::var("USERPROFILE").ok().as_deref(),
    )
}

#[tauri::command]
pub async fn diagnostics_report(app: AppHandle, state: State<'_, AppState>) -> CmdResult<String> {
    build(&app, &state).map_err(err)
}

#[tauri::command]
pub async fn diagnostics_open_logs(state: State<'_, AppState>) -> CmdResult<()> {
    let dir = applog::log_dir(&state.data_dir);
    std::fs::create_dir_all(&dir).map_err(err)?;
    crate::platform::shell_open(dir.to_string_lossy().into_owned())
        .await
        .map_err(err)
}

pub fn log_startup(app: &tauri::App, data_dir: &Path) {
    log::info!(
        "GameLobbies {} starting (Windows: {}, {}, WebView2: {})",
        app.package_info().version,
        windows_version().unwrap_or_else(|| std::env::consts::OS.into()),
        std::env::consts::ARCH,
        tauri::webview_version().unwrap_or_else(|_| "unknown".into())
    );
    log::info!("Data folder: {}", data_dir.display());
}

#[cfg(test)]
#[path = "diagnostics.tests.rs"]
mod tests;
