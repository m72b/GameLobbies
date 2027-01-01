// Launch types: files the user picked and named for one stored launch route ("Launcher",
// "Direct", "Start.bat"). Any file type is accepted, but only through the native file picker and
// a native confirmation, and it is checked against what was confirmed before every start.

use crate::{
    db, emulators, launch, launchers, links::RouteRef, local, localscan, platform, state::AppState,
    types::GameRoute, validation,
};
use anyhow::{anyhow, bail, Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;
use tauri::{State, WebviewWindow};

const CONFIGURE: &str = "configure";
const SELECTED: &str = "selected";
const TYPE: &str = "type:";
const MAX_TYPES: usize = 20;
const MAX_ARGUMENTS: usize = 1_024;

#[derive(Debug, Serialize, Deserialize, PartialEq)]
struct Shortcut {
    path: String,
    exe: String,
    #[serde(default)]
    args: String,
    #[serde(default)]
    cwd: String,
    #[serde(default)]
    hash: Option<String>,
}

enum Started {
    Process(std::process::Child),
    Shell,
}

fn has_extension(path: &str, extension: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(extension))
}

fn showable(args: &str) -> bool {
    let mut blanks = 0;
    args.chars().count() <= MAX_ARGUMENTS
        && args.trim_end().chars().all(|c| {
            blanks = if c.is_whitespace() { blanks + 1 } else { 0 };
            blanks < 4
        })
}

fn fingerprint(path: &str) -> Result<String> {
    let mut hasher = Sha256::new();
    std::io::copy(&mut std::fs::File::open(path)?, &mut hasher)
        .with_context(|| format!("{path} can't be read."))?;
    Ok(format!("{:x}", hasher.finalize()))
}

impl Shortcut {
    fn read(path: String) -> Result<Self> {
        if !emulators::drive_path_ok(&path) || !Path::new(&path).is_file() {
            bail!("Choose an existing file on a local drive.");
        }
        let (exe, args, cwd) = if has_extension(&path, "lnk") {
            platform::shortcut_details(Path::new(&path))?
        } else if has_extension(&path, "url") {
            let link = platform::read_url_shortcut(Path::new(&path))?;
            let link = launch::validate_launch_uri(&link)
                .context("An internet shortcut must be a store link, such as steam:")?;
            (link, String::new(), String::new())
        } else {
            (path.clone(), String::new(), String::new())
        };
        if [&path, &exe, &args, &cwd]
            .iter()
            .any(|s| localscan::has_odd_chars(s))
        {
            bail!("The file's name or shortcut contains hidden characters.");
        }
        let mut link = Self {
            path,
            exe,
            args,
            cwd,
            hash: None,
        };
        if link.is_store_link() {
            return Ok(link);
        }
        if !emulators::drive_path_ok(&link.exe) || !Path::new(&link.exe).is_file() {
            bail!("The shortcut must point to an existing file on a local drive.");
        }
        if link.exe != link.path
            && ["lnk", "url", "pif", "website", "appref-ms"]
                .iter()
                .any(|e| has_extension(&link.exe, e))
        {
            bail!(
                "This shortcut points to another shortcut. Choose that one, or the file it opens."
            );
        }
        if !showable(&link.args) {
            bail!("The shortcut's arguments are too long or contain long gaps, so they can't be shown for confirmation.");
        }
        if !link.cwd.is_empty()
            && (!emulators::drive_path_ok(&link.cwd) || !Path::new(&link.cwd).is_dir())
        {
            bail!("The shortcut's working folder is missing or invalid.");
        }
        launch::check_no_debugging_options(&link.args, "shortcut")?;
        if !link.is_program() {
            link.hash = Some(fingerprint(&link.exe)?);
        }
        Ok(link)
    }

    fn is_store_link(&self) -> bool {
        has_extension(&self.path, "url")
    }

    fn is_program(&self) -> bool {
        has_extension(&self.exe, "exe")
    }

    fn folder(&self) -> &Path {
        if self.cwd.is_empty() {
            Path::new(&self.exe).parent().expect("absolute file")
        } else {
            Path::new(&self.cwd)
        }
    }

    fn prompt(&self, purpose: &str) -> String {
        if self.is_store_link() {
            return crate::messages::tr(
                "Use this file {1}?\n\n{2}\n\nOpens: {3}\n\nOnly approve files you trust.",
                &[&crate::messages::word(purpose), &self.path, &self.exe],
            );
        }
        let none = crate::messages::word("none");
        let mut text = crate::messages::tr(
            "Use this file {1}?\n\n{2}\n\nRuns: {3}\nArguments: {4}\nStart in: {5}",
            &[
                &crate::messages::word(purpose),
                &self.path,
                &self.exe,
                if self.args.is_empty() {
                    &none
                } else {
                    &self.args
                },
                &self.folder().display().to_string(),
            ],
        );
        if let Some(hash) = &self.hash {
            text.push_str(&crate::messages::tr(
                "\n\nThis isn't a program: Windows opens it with the app set for its file type. Scripts such as .bat and .cmd can run any command on your PC. If the file changes, you have to choose it again.\nSHA-256: {1}",
                &[hash],
            ));
        }
        text.push_str(&crate::messages::word("\n\nOnly approve files you trust."));
        text
    }

    fn check_unchanged(&self) -> Result<()> {
        if Self::read(self.path.clone())? != *self {
            bail!(
                "{} changed since you confirmed it. Remove it and choose it again.",
                self.path
            );
        }
        Ok(())
    }

    async fn start(self) -> Result<Started> {
        let (link, child) = platform::on_thread(move || {
            self.check_unchanged()?;
            let child = if self.is_program() && !self.is_store_link() {
                self.spawn()?
            } else {
                None
            };
            anyhow::Ok((self, child))
        })
        .await??;
        if let Some(child) = child {
            return Ok(Started::Process(child));
        }
        if link.is_store_link() {
            platform::shell_open(link.exe).await?;
        } else {
            let folder = link.folder().to_string_lossy().into_owned();
            platform::shell_open_in(link.path, folder).await?;
        }
        Ok(Started::Shell)
    }

    #[cfg(windows)]
    fn spawn(&self) -> Result<Option<std::process::Child>> {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        let mut command = Command::new(&self.exe);
        if !self.args.is_empty() {
            command.raw_arg(&self.args);
        }
        let started = command
            .current_dir(self.folder())
            .creation_flags(0x208)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        match started {
            Ok(child) => Ok(Some(child)),
            Err(e) if e.raw_os_error() == Some(740) => Ok(None),
            Err(e) => Err(anyhow!("Could not start {}: {e}", self.exe)),
        }
    }

    #[cfg(not(windows))]
    fn spawn(&self) -> Result<Option<std::process::Child>> {
        bail!("Launch types require Windows.")
    }
}

fn row(conn: &Connection, id: &str, route: &GameRoute, role: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT details FROM game_shortcuts WHERE gameId=? AND source=? AND target=? AND role=?",
            params![id, route.source_id, route.launch_target, role],
            |row| row.get(0),
        )
        .optional()?)
}

fn saved(conn: &Connection, id: &str, route: &GameRoute, role: &str) -> Result<Option<Shortcut>> {
    Ok(row(conn, id, route, role)?
        .map(|s| serde_json::from_str(&s))
        .transpose()?)
}

fn store(conn: &Connection, id: &str, route: &GameRoute, role: &str, details: &str) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO game_shortcuts(gameId,source,target,role,details) VALUES(?,?,?,?,?)",
        params![id, route.source_id, route.launch_target, role, details],
    )?;
    Ok(())
}

fn clear(conn: &Connection, id: &str, route: &GameRoute, role: &str) -> Result<()> {
    conn.execute(
        "DELETE FROM game_shortcuts WHERE gameId=? AND source=? AND target=? AND role=?",
        params![id, route.source_id, route.launch_target, role],
    )?;
    Ok(())
}

#[derive(Debug, Serialize, PartialEq)]
pub(crate) struct LaunchType {
    name: String,
    path: String,
}

fn types(conn: &Connection, id: &str, route: &GameRoute) -> Result<Vec<LaunchType>> {
    let mut query = conn.prepare(
        "SELECT role,details FROM game_shortcuts WHERE gameId=? AND source=? AND target=? ORDER BY rowid",
    )?;
    let rows = query
        .query_map(params![id, route.source_id, route.launch_target], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.into_iter()
        .filter_map(|(role, details)| {
            let name = role.strip_prefix(TYPE)?.to_string();
            Some(
                serde_json::from_str::<Shortcut>(&details)
                    .map(|link| LaunchType {
                        name,
                        path: link.path,
                    })
                    .map_err(Into::into),
            )
        })
        .collect()
}

fn selected(conn: &Connection, id: &str, route: &GameRoute) -> Result<Option<String>> {
    let Some(name) = row(conn, id, route, SELECTED)? else {
        return Ok(None);
    };
    Ok(row(conn, id, route, &format!("{TYPE}{name}"))?.map(|_| name))
}

pub(crate) fn hand_over(
    conn: &Connection,
    from: &str,
    to: &str,
    route: &GameRoute,
    copy: bool,
) -> Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO game_shortcuts(gameId,source,target,role,details) SELECT ?2,source,target,role,details FROM game_shortcuts WHERE gameId=?1 AND source=?3 AND target=?4 ORDER BY rowid",
        params![from, to, route.source_id, route.launch_target],
    )?;
    if !copy {
        conn.execute(
            "DELETE FROM game_shortcuts WHERE gameId=? AND source=? AND target=?",
            params![from, route.source_id, route.launch_target],
        )?;
    }
    Ok(())
}

fn check_new_name(types: &[LaunchType], name: &str) -> Result<()> {
    if types.len() >= MAX_TYPES {
        bail!("A launch option can have at most {MAX_TYPES} launch types.");
    }
    if types
        .iter()
        .any(|t| t.name.to_lowercase() == name.to_lowercase())
    {
        bail!("There is already a launch type named “{name}”. Choose another name, or remove that one first.");
    }
    Ok(())
}

fn supported(route: &GameRoute) -> bool {
    route.source_id == local::LOCAL_SOURCE || launchers::is_launcher_route(route)
}

pub(crate) async fn play(state: &AppState, id: &str, route: &GameRoute) -> Result<bool> {
    if !supported(route) {
        return Ok(false);
    }
    let (name, link) = {
        let conn = state.db.lock();
        let Some(name) = selected(&conn, id, route)? else {
            return Ok(false);
        };
        let Some(link) = saved(&conn, id, route, &format!("{TYPE}{name}"))? else {
            return Ok(false);
        };
        (name, link)
    };
    let exe = link.exe.clone();
    let started = link
        .start()
        .await
        .map_err(|e| anyhow!("Launch type “{name}”: {e:#}"))?;
    match started {
        Started::Process(child) => {
            launch::track_started_process(state, id, child.id(), Path::new(&exe))?
        }
        Started::Shell => launch::watch_game(state, id, route)?,
    }
    Ok(true)
}

#[derive(Serialize)]
pub(crate) struct Choices {
    types: Vec<LaunchType>,
    selected: Option<String>,
    configure: Option<String>,
    suggestions: Vec<String>,
}

fn suggestions(route: &GameRoute) -> Vec<String> {
    let mut result = Vec::new();
    let mut visited = std::collections::HashSet::new();
    for value in [
        route.install_path.as_deref(),
        route.app_id.as_deref(),
        Some(route.launch_target.as_str()),
    ]
    .into_iter()
    .flatten()
    {
        if !emulators::drive_path_ok(value) {
            continue;
        }
        let path = Path::new(value);
        let Some(folder) = (if path.is_dir() {
            Some(path)
        } else {
            path.parent()
        }) else {
            continue;
        };
        if !visited.insert(localscan::listed_key(folder)) {
            continue;
        }
        if let Ok(list) = localscan::list_dir(folder) {
            for item in list.items {
                if !item.is_dir && localscan::configuration_link(&item.name) {
                    let name = item.path.to_string_lossy().into_owned();
                    if !result
                        .iter()
                        .any(|s: &String| s.eq_ignore_ascii_case(&name))
                    {
                        result.push(name);
                        if result.len() == 10 {
                            return result;
                        }
                    }
                }
            }
        }
    }
    result
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn library_shortcuts(
    window: WebviewWindow,
    state: State<'_, AppState>,
    game_id: String,
    route: RouteRef,
    action: String,
    name: Option<String>,
    suggestion: Option<usize>,
) -> Result<Choices, String> {
    manage(window, &state, game_id, route, action, name, suggestion)
        .await
        .map_err(|e| format!("{e:#}"))
}

async fn confirmed(window: &WebviewWindow, path: String, purpose: &str) -> Result<Option<String>> {
    let link = platform::on_thread(move || Shortcut::read(path)).await??;
    let ok = crate::local_commands::confirm_natively(
        window,
        "Use this file?",
        &link.prompt(purpose),
        "Use file",
    )
    .await;
    Ok(if ok {
        Some(serde_json::to_string(&link)?)
    } else {
        None
    })
}

async fn manage(
    window: WebviewWindow,
    state: &AppState,
    id: String,
    reference: RouteRef,
    action: String,
    name: Option<String>,
    suggestion: Option<usize>,
) -> Result<Choices> {
    let game = db::get_game(&state.db.lock(), &id)?.ok_or_else(|| anyhow!("Game not found."))?;
    let route = reference.find(&game)?.clone();
    if !supported(&route) {
        bail!("Choose a local game or custom launcher.");
    }
    let name = validation::route_name(name.as_deref().unwrap_or_default())?;
    let candidates = route.clone();
    let suggestions = platform::on_thread(move || suggestions(&candidates)).await?;
    let still_there = |conn: &Connection| -> Result<()> {
        reference
            .find(&db::get_game(conn, &id)?.ok_or_else(|| anyhow!("Game removed."))?)
            .map(drop)
    };
    match action.as_str() {
        "get" => {}
        "add" => {
            if let Some(name) = &name {
                check_new_name(&types(&state.db.lock(), &id, &route)?, name)?;
            }
            if let Some(path) = pick(&window).await? {
                let name = name
                    .or_else(|| {
                        let stem = Path::new(&path).file_stem()?.to_string_lossy();
                        validation::stored_route_name(&stem)
                    })
                    .ok_or_else(|| anyhow!("Enter a name for this launch type."))?;
                check_new_name(&types(&state.db.lock(), &id, &route)?, &name)?;
                if let Some(details) = confirmed(&window, path, "to start this game").await? {
                    let mut conn = state.db.lock();
                    still_there(&conn)?;
                    check_new_name(&types(&conn, &id, &route)?, &name)?;
                    let tx = conn.transaction()?;
                    store(&tx, &id, &route, &format!("{TYPE}{name}"), &details)?;
                    store(&tx, &id, &route, SELECTED, &name)?;
                    tx.commit()?;
                }
            }
        }
        "select" => {
            let conn = state.db.lock();
            match &name {
                Some(name) => {
                    if row(&conn, &id, &route, &format!("{TYPE}{name}"))?.is_none() {
                        bail!("That launch type no longer exists.");
                    }
                    store(&conn, &id, &route, SELECTED, name)?;
                }
                None => clear(&conn, &id, &route, SELECTED)?,
            }
        }
        "remove" => {
            let name = name.ok_or_else(|| anyhow!("Choose a launch type."))?;
            let mut conn = state.db.lock();
            let was_selected = selected(&conn, &id, &route)?.as_ref() == Some(&name);
            let tx = conn.transaction()?;
            clear(&tx, &id, &route, &format!("{TYPE}{name}"))?;
            if was_selected {
                clear(&tx, &id, &route, SELECTED)?;
            }
            tx.commit()?;
        }
        "configure" => {
            let link = saved(&state.db.lock(), &id, &route, CONFIGURE)?
                .ok_or_else(|| anyhow!("Choose a configuration file first."))?;
            if let Started::Process(child) = link.start().await? {
                state.tracker.ignore_configuration(child);
            }
        }
        "clearConfigure" => clear(&state.db.lock(), &id, &route, CONFIGURE)?,
        "pickConfigure" | "suggest" => {
            let path = if action == "suggest" {
                Some(
                    suggestions
                        .get(suggestion.ok_or_else(|| anyhow!("Choose a suggestion."))?)
                        .ok_or_else(|| anyhow!("Shortcut no longer available."))?
                        .clone(),
                )
            } else {
                pick(&window).await?
            };
            if let Some(path) = path {
                if let Some(details) = confirmed(&window, path, "to configure this game").await? {
                    let conn = state.db.lock();
                    still_there(&conn)?;
                    store(&conn, &id, &route, CONFIGURE, &details)?;
                }
            }
        }
        _ => bail!("Unknown shortcut action."),
    }
    let conn = state.db.lock();
    Ok(Choices {
        types: types(&conn, &id, &route)?,
        selected: selected(&conn, &id, &route)?,
        configure: saved(&conn, &id, &route, CONFIGURE)?.map(|s| s.path),
        suggestions,
    })
}

#[cfg(windows)]
async fn pick(window: &WebviewWindow) -> Result<Option<String>> {
    use windows::core::w;
    use windows::Win32::{Foundation::HWND, System::Com::*, UI::Shell::*};
    let owner = window.hwnd()?.0 as isize;
    platform::on_thread(move || unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let result = (|| -> Result<Option<String>> {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetOptions(
                dialog.GetOptions()?
                    | FOS_NODEREFERENCELINKS
                    | FOS_FILEMUSTEXIST
                    | FOS_FORCEFILESYSTEM,
            )?;
            dialog.SetFileTypes(&[
                Common::COMDLG_FILTERSPEC {
                    pszName: w!("Programs, shortcuts and scripts"),
                    pszSpec: w!("*.exe;*.lnk;*.url;*.bat;*.cmd"),
                },
                Common::COMDLG_FILTERSPEC {
                    pszName: w!("All files"),
                    pszSpec: w!("*.*"),
                },
            ])?;
            if let Err(e) = dialog.Show(Some(HWND(owner as _))) {
                if e.code().0 as u32 == 0x800704c7 {
                    return Ok(None);
                }
                return Err(e.into());
            }
            let raw = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let path = raw.to_string();
            CoTaskMemFree(Some(raw.0.cast()));
            Ok(Some(path?))
        })();
        CoUninitialize();
        result
    })
    .await?
}

#[cfg(not(windows))]
async fn pick(_: &WebviewWindow) -> Result<Option<String>> {
    bail!("Launch types require Windows.")
}

#[cfg(test)]
#[path = "game_shortcuts.tests.rs"]
mod tests;
