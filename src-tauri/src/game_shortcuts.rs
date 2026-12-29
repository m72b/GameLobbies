//! Launch types: files the user picked and named for one stored launch route ("Launcher",
//! "Direct", "Start.bat"). Any file type is accepted, but only through the native file picker and
//! a native confirmation, and it is checked against what was confirmed before every start.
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
/// The row naming the launch type Play uses; without it Play starts the route normally.
const SELECTED: &str = "selected";
/// Role prefix of a launch type's row; the rest is the name the user gave it.
const TYPE: &str = "type:";
const MAX_TYPES: usize = 20;
/// Longer arguments could push the rest of the confirmation off the screen.
const MAX_ARGUMENTS: usize = 1_024;

#[derive(Debug, Serialize, Deserialize, PartialEq)]
struct Shortcut {
    /// The picked file.
    path: String,
    /// What it runs: the file itself, a `.lnk`'s target or a `.url`'s store link.
    exe: String,
    #[serde(default)]
    args: String,
    #[serde(default)]
    cwd: String,
    /// SHA-256 of `exe` when it isn't a program (scripts and other files), so an edited one must
    /// be confirmed again. Programs change with every game update and have none.
    #[serde(default)]
    hash: Option<String>,
}

enum Started {
    Process(std::process::Child),
    /// Opened by Windows; there is no process to follow.
    Shell,
}

fn has_extension(path: &str, extension: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(extension))
}

/// Arguments the confirmation can show in full: not too long, and without a run of blanks that
/// could hide what follows it.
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
    /// Reads the file from disk. Uses COM and may hash a large file: call it off the async
    /// runtime threads.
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
        // Only the first shortcut would be shown and checked, not what the second one runs.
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

    /// The text of the native confirmation.
    fn prompt(&self, purpose: &str) -> String {
        if self.is_store_link() {
            return format!(
                "Use this file {purpose}?\n\n{}\n\nOpens: {}\n\nOnly approve files you trust.",
                self.path, self.exe
            );
        }
        let mut text = format!(
            "Use this file {purpose}?\n\n{}\n\nRuns: {}\nArguments: {}\nStart in: {}",
            self.path,
            self.exe,
            if self.args.is_empty() {
                "none"
            } else {
                &self.args
            },
            self.folder().display()
        );
        if let Some(hash) = &self.hash {
            text.push_str(&format!(
                "\n\nThis isn't a program: Windows opens it with the app set for its file type. Scripts such as .bat and .cmd can run any command on your PC. If the file changes, you have to choose it again.\nSHA-256: {hash}"
            ));
        }
        text.push_str("\n\nOnly approve files you trust.");
        text
    }

    /// Fails unless the file still is exactly what was confirmed.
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

    /// Starts the program directly. `None` when it needs administrator rights, which only the
    /// shell can ask for.
    #[cfg(windows)]
    fn spawn(&self) -> Result<Option<std::process::Child>> {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        let mut command = Command::new(&self.exe);
        if !self.args.is_empty() {
            // Windows shortcuts store a raw argument string.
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

/// The selected launch type, when it still exists.
fn selected(conn: &Connection, id: &str, route: &GameRoute) -> Result<Option<String>> {
    let Some(name) = row(conn, id, route, SELECTED)? else {
        return Ok(None);
    };
    Ok(row(conn, id, route, &format!("{TYPE}{name}"))?.map(|_| name))
}

/// Takes a route's launch types along when linking or unlinking gives the route to another game;
/// `copy` when the first game keeps the route too. Rows the other game already has stay.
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

/// Starts the route's selected launch type. False when Play should start the route normally.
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

/// Reads the file the user chose and asks natively whether to use it.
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
    // The game may be removed or changed while a native dialog is open.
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

// A standard picker follows .lnk files and loses their arguments and working directory.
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
mod tests {
    use super::*;
    use crate::localscan::tests::TempDir;

    fn text(path: &Path) -> String {
        path.to_string_lossy().into_owned()
    }

    fn route() -> GameRoute {
        GameRoute {
            source_id: local::LOCAL_SOURCE.into(),
            store: "Custom".into(),
            launch_target: r"D:\Games\X\x.exe".into(),
            ..Default::default()
        }
    }

    #[cfg(windows)]
    #[test]
    fn any_file_type_is_accepted_and_scripts_are_fingerprinted() {
        let dir = TempDir::new("launch-types");
        let exe = Shortcut::read(text(&dir.file("G/game.exe"))).unwrap();
        assert!(exe.is_program() && exe.hash.is_none());
        for name in ["G/start.bat", "G/start.CMD", "G/game.jar", "G/run.ahk"] {
            let link = Shortcut::read(text(&dir.file(name))).unwrap();
            assert!(!link.is_program() && link.hash.is_some(), "{name}");
            assert!(link.prompt("x").contains("SHA-256"), "{name}");
            assert_eq!(link.folder(), dir.path().join("G"));
        }
        for bad in [r"\\server\share\x.bat", "start.bat", r"C:\missing\x.bat"] {
            assert!(Shortcut::read(bad.into()).is_err(), "{bad}");
        }
        assert!(Shortcut::read(text(&dir.path().join("G"))).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn an_edited_script_or_shortcut_must_be_chosen_again() {
        let dir = TempDir::new("launch-types-edit");
        let script = dir.file("G/start.bat");
        let exe = dir.file("G/game.exe");
        let (to_script, to_exe) = (dir.path().join("s.lnk"), dir.path().join("e.lnk"));
        platform::create_shortcut(&to_script, &text(&script), "-a").unwrap();
        platform::create_shortcut(&to_exe, &text(&exe), "-a").unwrap();
        let direct = Shortcut::read(text(&script)).unwrap();
        let linked = Shortcut::read(text(&to_script)).unwrap();
        let program = Shortcut::read(text(&to_exe)).unwrap();
        assert_eq!((linked.args.as_str(), linked.hash.is_some()), ("-a", true));
        for link in [&direct, &linked, &program] {
            link.check_unchanged().unwrap();
        }
        std::fs::write(&script, "calc").unwrap();
        std::fs::write(&exe, "a game update").unwrap();
        assert!(direct.check_unchanged().is_err());
        assert!(linked.check_unchanged().is_err());
        program.check_unchanged().unwrap();
        platform::create_shortcut(&to_exe, &text(&exe), "-b").unwrap();
        assert!(program.check_unchanged().is_err());
    }

    #[cfg(windows)]
    #[test]
    fn shortcuts_the_confirmation_could_not_show_truthfully_are_refused() {
        let dir = TempDir::new("launch-types-spoof");
        let outer = dir.path().join("outer.lnk");
        for target in ["G/inner.lnk", "G/inner.url"] {
            platform::create_shortcut(&outer, &text(&dir.file(target)), "").unwrap();
            assert!(Shortcut::read(text(&outer)).is_err(), "{target}");
        }
        assert!(showable("-a  -b \"C:\\My Game\" "));
        assert!(!showable(&format!("-a{}& calc", " ".repeat(200))));
        assert!(!showable(&"x".repeat(MAX_ARGUMENTS + 1)));
    }

    #[test]
    fn launch_types_follow_their_route_to_another_game() {
        let db = db::Db::memory().unwrap();
        let conn = db.lock();
        let route = route();
        let file = r#"{"path":"D:\\a.exe","exe":"D:\\a.exe"}"#;
        store(&conn, "a", &route, "type:Direct", file).unwrap();
        store(&conn, "a", &route, SELECTED, "Direct").unwrap();
        hand_over(&conn, "a", "b", &route, false).unwrap();
        assert!(types(&conn, "a", &route).unwrap().is_empty());
        assert_eq!(
            selected(&conn, "b", &route).unwrap().as_deref(),
            Some("Direct")
        );
        hand_over(&conn, "b", "c", &route, true).unwrap();
        for id in ["b", "c"] {
            assert_eq!(types(&conn, id, &route).unwrap().len(), 1, "{id}");
        }
    }

    #[test]
    fn internet_shortcuts_must_be_store_links() {
        let dir = TempDir::new("launch-types-url");
        let path = dir.file("play.url");
        std::fs::write(&path, "[InternetShortcut]\nURL=steam://run/570\n").unwrap();
        #[cfg(windows)]
        assert_eq!(Shortcut::read(text(&path)).unwrap().exe, "steam://run/570");
        for bad in [
            "https://example.com",
            r"file:///C:/Windows/System32/calc.exe",
        ] {
            std::fs::write(&path, format!("[InternetShortcut]\nURL={bad}\n")).unwrap();
            assert!(Shortcut::read(text(&path)).is_err(), "{bad}");
        }
    }

    #[test]
    fn play_uses_the_selected_launch_type_only_while_it_exists() {
        let db = db::Db::memory().unwrap();
        let conn = db.lock();
        let route = route();
        let file = r#"{"path":"D:\\a.bat","exe":"D:\\a.bat","args":"","cwd":"","hash":"x"}"#;
        for name in ["Launcher", "Direct"] {
            store(&conn, "g", &route, &format!("{TYPE}{name}"), file).unwrap();
        }
        store(&conn, "g", &route, CONFIGURE, file).unwrap();
        let found = types(&conn, "g", &route).unwrap();
        let names: Vec<_> = found.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["Launcher", "Direct"]);
        assert_eq!(selected(&conn, "g", &route).unwrap(), None);
        store(&conn, "g", &route, SELECTED, "Direct").unwrap();
        assert_eq!(
            selected(&conn, "g", &route).unwrap().as_deref(),
            Some("Direct")
        );
        clear(&conn, "g", &route, "type:Direct").unwrap();
        assert_eq!(selected(&conn, "g", &route).unwrap(), None);
        assert!(check_new_name(&found, "launcher").is_err());
        assert!(check_new_name(&found, "Mods").is_ok());
    }
}
