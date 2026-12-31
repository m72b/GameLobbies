// Library roots: folders scanned for emulators or games, stored in `library_roots`.
// A root must be a local, absolute drive-letter folder that exists, is not a link or junction and
// is not on a network drive; the path is canonicalized and checked again, so a link can't smuggle
// in a protected folder (`RootGuard`: Windows, AppData, the app's data folder, Program Files,
// ProgramData, the user profile and, for emulator roots, Downloads, Desktop and Temp). Roots may not
// repeat or nest within their own kind; each scan skips other roots nested in it (`nested_roots`).
// `prepare` does every filesystem check without the database.

use crate::tracker::{is_within, normalize_path};
use crate::types::now_ms;
use anyhow::{anyhow, bail, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::Value;
use std::path::Path;

pub const MAX_ROOT_CHARS: usize = 1_024;
pub const MAX_ROOTS_PER_KIND: usize = 64;
pub const KINDS: [&str; 2] = ["emulators", "games"];

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LibraryRoot {
    pub id: String,
    pub kind: String,
    pub path: String,
    pub enabled: bool,
    pub added_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_scan_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_result: Option<Value>,
    pub online: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub launcher_id: Option<String>,
}

impl LibraryRoot {
    pub fn key(&self) -> String {
        self.path.to_lowercase()
    }
}

#[derive(Debug, Clone, Default)]
pub struct RootGuard {
    pub containers: Vec<String>,
    pub trees: Vec<String>,
    pub emulator_trees: Vec<String>,
}

impl RootGuard {
    pub fn from_environment(data_dir: &Path) -> Self {
        let env = |name: &str| {
            std::env::var(name)
                .ok()
                .and_then(|v| crate::localscan::path_key(&v))
        };
        let mut guard = RootGuard::default();
        if let Some(windows) = env("SystemRoot").or_else(|| env("windir")) {
            guard.trees.push(windows);
        } else {
            guard.trees.push(r"c:\windows".into());
        }
        if let Some(p) = env("APPDATA") {
            guard.trees.push(p);
        }
        if let Some(p) = crate::localscan::path_key(&data_dir.to_string_lossy()) {
            guard.trees.push(p);
        }
        if let Some(profile) = env("USERPROFILE") {
            guard.emulator_trees.push(format!(r"{profile}\downloads"));
            guard.emulator_trees.push(format!(r"{profile}\desktop"));
        }
        for name in ["TEMP", "TMP"] {
            if let Some(p) = env(name) {
                guard.emulator_trees.push(p);
            }
        }
        if let Some(windows) = env("SystemRoot") {
            guard.emulator_trees.push(format!(r"{windows}\temp"));
        }
        for name in [
            "ProgramFiles",
            "ProgramFiles(x86)",
            "ProgramW6432",
            "ProgramData",
            "USERPROFILE",
            "LOCALAPPDATA",
            "PUBLIC",
        ] {
            if let Some(p) = env(name) {
                guard.containers.push(p);
            }
        }
        guard
    }

    pub fn allows_emulators(&self, path: &str) -> bool {
        let key = crate::localscan::path_key(path).unwrap_or_default();
        !key.is_empty() && self.check_kind(&key, "emulators").is_ok()
    }

    fn check_kind(&self, key: &str, kind: &str) -> Result<()> {
        if kind == "emulators" {
            for tree in long_forms(&self.emulator_trees) {
                if is_within(&tree, key) || is_within(key, &tree) {
                    bail!("Emulators can't be scanned from Downloads, the Desktop or a Temp folder. Move them to a folder of their own first.");
                }
            }
        }
        Ok(())
    }

    fn check(&self, key: &str) -> Result<()> {
        for tree in long_forms(&self.trees) {
            if is_within(&tree, key) || is_within(key, &tree) {
                bail!("That folder is a system or app data folder (or contains one) and can't be a library folder.");
            }
        }
        for folder in long_forms(&self.containers) {
            if is_within(key, &folder) {
                bail!("That folder is a system folder like Program Files or your user folder (or contains one). Choose a folder inside it instead.");
            }
        }
        Ok(())
    }
}

fn long_forms(folders: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(folders.len() * 2);
    for folder in folders {
        out.push(folder.clone());
        if let Some(long) = crate::localscan::path_key(folder).filter(|l| l != folder) {
            out.push(long);
        }
    }
    out
}

pub fn normalize_root_path(raw: &str, guard: &RootGuard) -> Result<(String, String)> {
    let raw = raw.trim();
    if raw.is_empty() {
        bail!("Choose a folder.");
    }
    if raw.chars().count() > MAX_ROOT_CHARS {
        bail!("That folder path is too long (at most {MAX_ROOT_CHARS} characters).");
    }
    if raw.chars().any(char::is_control) {
        bail!("That folder path contains invalid characters.");
    }
    if raw.starts_with(r"\\")
        || raw.starts_with("//")
        || raw.starts_with(r"\/")
        || raw.starts_with(r"/\")
    {
        bail!("Network and device paths aren't supported. Choose a folder on a local drive.");
    }
    let bytes = raw.as_bytes();
    if bytes.len() < 3
        || !bytes[0].is_ascii_alphabetic()
        || bytes[1] != b':'
        || !(bytes[2] == b'\\' || bytes[2] == b'/')
    {
        bail!("Use a full folder path like D:\\Games.");
    }
    let drive = (bytes[0] as char).to_ascii_uppercase();
    let mut segments = Vec::new();
    for segment in raw[3..].split(['\\', '/']).filter(|s| !s.is_empty()) {
        if segment == "." || segment == ".." {
            bail!("Folder paths can't contain . or .. segments.");
        }
        if segment
            .chars()
            .any(|c| matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        {
            bail!("That folder path contains invalid characters.");
        }
        if segment.ends_with(['.', ' ']) {
            bail!("Folder names can't end with a dot or a space.");
        }
        let stem = segment
            .split('.')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_uppercase();
        let device = matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit());
        if device {
            bail!("\"{segment}\" is a reserved Windows device name.");
        }
        segments.push(segment);
    }
    let display = if segments.is_empty() {
        format!("{drive}:\\")
    } else {
        format!("{drive}:\\{}", segments.join("\\"))
    };
    let key = normalize_path(&display).ok_or_else(|| anyhow!("That folder path is invalid."))?;
    guard.check(&key)?;
    Ok((display, key))
}

pub fn check_overlap(key: &str, kind: &str, existing: &[LibraryRoot]) -> Result<()> {
    if existing.iter().filter(|r| r.kind == kind).count() >= MAX_ROOTS_PER_KIND {
        bail!("At most {MAX_ROOTS_PER_KIND} {kind} folders can be added.");
    }
    let key = crate::localscan::path_key(key).unwrap_or_else(|| key.to_string());
    for root in existing {
        let other = root_key(root);
        if other == key {
            if root.kind == kind {
                bail!("That folder is already in the list.");
            }
            bail!(
                "That folder is already in the list as {} folder. A folder can't be both a game folder and an emulator folder.",
                if root.kind == "emulators" { "an emulator" } else { "a game" }
            );
        }
        if root.kind != kind {
            continue;
        }
        if is_within(&other, &key) {
            bail!(
                "That folder is inside {}, which is already in the list.",
                root.path
            );
        }
        if is_within(&key, &other) {
            bail!("That folder contains {}, which is already in the list. Remove it first or add a different folder.", root.path);
        }
    }
    Ok(())
}

pub fn root_key(root: &LibraryRoot) -> String {
    crate::localscan::path_key(&root.path).unwrap_or_else(|| root.key())
}

pub fn nested_roots(root: &LibraryRoot, all: &[LibraryRoot]) -> std::collections::HashSet<String> {
    let key = root_key(root);
    all.iter()
        .filter(|other| other.id != root.id)
        .map(root_key)
        .filter(|other| *other != key && is_within(&key, other))
        .collect()
}

pub fn valid_kind(kind: &str) -> Result<()> {
    if !KINDS.contains(&kind) {
        bail!("Library folder kind must be \"emulators\" or \"games\".");
    }
    Ok(())
}

fn read(row: &rusqlite::Row) -> rusqlite::Result<LibraryRoot> {
    let path: String = row.get("path")?;
    Ok(LibraryRoot {
        id: row.get("id")?,
        kind: row.get("kind")?,
        online: false,
        path,
        enabled: row.get::<_, i64>("enabled")? != 0,
        added_at: row.get("addedAt")?,
        last_scan_at: row.get("lastScanAt")?,
        last_result: row
            .get::<_, Option<String>>("lastResult")?
            .and_then(|s| serde_json::from_str(&s).ok()),
        launcher_id: row
            .get::<_, Option<String>>("launcherId")?
            .filter(|id| !id.is_empty()),
    })
}

pub fn list(conn: &Connection) -> Result<Vec<LibraryRoot>> {
    let mut stmt = conn.prepare("SELECT * FROM library_roots ORDER BY kind,path COLLATE NOCASE")?;
    let rows = stmt.query_map([], read)?.collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub fn get(conn: &Connection, id: &str) -> Result<Option<LibraryRoot>> {
    Ok(conn
        .query_row("SELECT * FROM library_roots WHERE id=?", [id], read)
        .optional()?)
}

pub fn with_online(mut roots: Vec<LibraryRoot>) -> Vec<LibraryRoot> {
    for root in &mut roots {
        root.online = Path::new(&root.path).is_dir();
    }
    roots
}

pub fn prepare(kind: &str, raw: &str, guard: &RootGuard) -> Result<(String, String)> {
    valid_kind(kind)?;
    let (display, key) = normalize_root_path(raw, guard)?;
    guard.check_kind(&key, kind)?;
    if crate::platform::is_remote_drive(&display) {
        bail!("Network drives aren't supported. Choose a folder on a local drive.");
    }
    if crate::platform::is_reparse_point(Path::new(&display)) {
        bail!("That folder is a link or junction. Choose the folder it points to instead.");
    }
    match std::fs::metadata(&display) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => bail!("That path is a file, not a folder."),
        Err(_) => bail!("That folder doesn't exist or can't be opened."),
    }
    let canonical =
        std::fs::canonicalize(&display).map_err(|_| anyhow!("That folder can't be opened."))?;
    let canonical = canonical.to_string_lossy();
    if canonical.starts_with(r"\\?\UNC\") {
        bail!("Network folders aren't supported. Choose a folder on a local drive.");
    }
    let real = canonical.strip_prefix(r"\\?\").unwrap_or(&canonical);
    let (real_display, real_key) = normalize_root_path(real, guard)?;
    guard.check_kind(&real_key, kind)?;
    if crate::platform::is_remote_drive(&real_display) {
        bail!("Network drives aren't supported. Choose a folder on a local drive.");
    }
    if real_key != key {
        return Ok((real_display, real_key));
    }
    Ok((display, key))
}

pub fn prepare_launcher_folder(raw: &str, guard: &RootGuard) -> Result<(String, String)> {
    let (display, key) = prepare("games", raw, guard)?;
    let typed = normalize_root_path(raw, guard)?.1;
    for k in [typed.as_str(), key.as_str()] {
        if guard.check_kind(k, "emulators").is_err() {
            bail!("A launcher's games folder can't be in Downloads, on the Desktop or in a Temp folder (or contain one). Move the games to a folder of their own first.");
        }
    }
    Ok((display, key))
}

pub fn insert(conn: &Connection, kind: &str, display: &str, key: &str) -> Result<LibraryRoot> {
    insert_for(conn, kind, display, key, None)
}

pub fn insert_for(
    conn: &Connection,
    kind: &str,
    display: &str,
    key: &str,
    launcher_id: Option<&str>,
) -> Result<LibraryRoot> {
    valid_kind(kind)?;
    if let Some(id) = launcher_id {
        if kind != "games" {
            bail!("A launcher's folders are game folders.");
        }
        if crate::launchers::get(conn, id)?.is_none() {
            bail!("That launcher no longer exists.");
        }
    }
    check_overlap(key, kind, &list(conn)?)?;
    let id = format!("root:{}", uuid::Uuid::new_v4());
    conn.execute(
        "INSERT INTO library_roots(id,kind,path,enabled,addedAt,launcherId) VALUES(?,?,?,1,?,?)",
        params![id, kind, display, now_ms(), launcher_id],
    )?;
    get(conn, &id)?.ok_or_else(|| anyhow!("The folder could not be saved."))
}

#[cfg(test)]
pub fn add(conn: &Connection, kind: &str, raw: &str, guard: &RootGuard) -> Result<LibraryRoot> {
    let (display, key) = prepare(kind, raw, guard)?;
    insert(conn, kind, &display, &key)
}

#[cfg(test)]
pub fn add_for_launcher(
    conn: &Connection,
    launcher_id: &str,
    raw: &str,
    guard: &RootGuard,
) -> Result<LibraryRoot> {
    let (display, key) = prepare("games", raw, guard)?;
    insert_for(conn, "games", &display, &key, Some(launcher_id))
}

pub fn set_enabled(conn: &Connection, id: &str, enabled: bool) -> Result<()> {
    if conn.execute(
        "UPDATE library_roots SET enabled=? WHERE id=?",
        params![enabled as i64, id],
    )? == 0
    {
        bail!("That library folder no longer exists.");
    }
    Ok(())
}

pub fn delete(conn: &Connection, id: &str) -> Result<()> {
    conn.execute("DELETE FROM library_roots WHERE id=?", [id])?;
    Ok(())
}

pub fn record_result(conn: &Connection, id: &str, at: i64, result: &Value) -> Result<()> {
    conn.execute(
        "UPDATE library_roots SET lastScanAt=?,lastResult=? WHERE id=?",
        params![at, serde_json::to_string(result)?, id],
    )?;
    Ok(())
}

#[cfg(test)]
#[path = "roots.tests.rs"]
mod tests;
