// Tauri commands for custom launchers (see `launchers` for the trust model). The renderer
// sends ids, names, colours, icon names and checked text; every path comes from a native
// picker opened here.

use crate::launchers::{self, CustomLauncher, LauncherInput, RemoveMode, SaveContext, TargetKind};
use crate::local_commands::confirm_natively;
use crate::picks::PickKind;
use crate::state::AppState;
use crate::types::Game;
use crate::{db, emulators, local, roots};
use serde::Serialize;
use serde_json::Value;
use std::path::PathBuf;
use tauri::{AppHandle, Emitter, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

type CmdResult<T> = Result<T, String>;

fn err(e: impl Into<anyhow::Error>) -> String {
    format!("{:#}", e.into())
}

fn id_arg(value: &str) -> CmdResult<String> {
    launchers::check_id(value).map_err(err)
}

fn list(state: &AppState) -> CmdResult<Vec<CustomLauncher>> {
    let stored = launchers::list(&state.db.lock()).map_err(err)?;
    Ok(launchers::with_status(stored))
}

fn notify_launchers(app: &AppHandle) {
    let _ = app.emit("launchers:changed", ());
}

fn notify_library(app: &AppHandle, state: &AppState) {
    state.tracker.library_changed();
    let _ = app.emit("library:changed", ());
}

fn launcher_usage(conn: &rusqlite::Connection, id: &str) -> anyhow::Result<(bool, Vec<String>)> {
    let games = !launchers::games_of(conn, id)?.is_empty()
        || roots::list(conn)?
            .iter()
            .any(|r| r.launcher_id.as_deref() == Some(id));
    let mut targets = launchers::route_targets(conn, id)?;
    targets.sort();
    Ok((games, targets))
}

#[tauri::command]
pub async fn launchers_list(state: State<'_, AppState>) -> CmdResult<Vec<CustomLauncher>> {
    list(&state)
}

#[tauri::command]
pub async fn launchers_save(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    launcher: Value,
) -> CmdResult<Vec<CustomLauncher>> {
    if serde_json::to_string(&launcher).map_or(usize::MAX, |s| s.len()) > 16_384 {
        return Err("The launcher is too large.".into());
    }
    let input: LauncherInput =
        serde_json::from_value(launcher).map_err(|e| format!("The launcher is invalid: {e}"))?;
    let id = input.id.as_deref().map(id_arg).transpose()?;
    let requested_icon = input.icon_value.clone();
    let icon_found = launchers::icon_exists(&state.covers_dir(), &requested_icon);
    let icon_exists = |name: &str| icon_found && name == requested_icon;
    let usage = match &id {
        Some(id) => launcher_usage(&state.db.lock(), id).map_err(err)?,
        None => (false, Vec::new()),
    };
    let (has_games, targets) = usage.clone();
    let used_kinds = launchers::used_kinds(&targets);
    let (stored, accepted) = {
        let conn = state.db.lock();
        let stored = match &id {
            Some(id) => launchers::get(&conn, id).map_err(err)?,
            None => None,
        };
        let accepted = launchers::accept_renderer_launcher(
            input,
            SaveContext {
                stored: stored.as_ref(),
                executable_pick: state.picks.latest(PickKind::LauncherExecutable),
                folder_pick: state.picks.latest(PickKind::LauncherFolder),
                has_games,
                used_kinds,
                icon_exists: &icon_exists,
            },
        )
        .map_err(err)?;
        (stored, accepted)
    };
    let window = &window;
    let launcher =
        save_launcher(
            &state.db,
            id.as_deref(),
            stored,
            &usage,
            accepted.launcher,
            move |prompt| async move {
                confirm_natively(window, "Confirm launcher", &prompt, "Save").await
            },
        )
        .await?;
    if accepted.used_executable_pick {
        state
            .picks
            .forget(PickKind::LauncherExecutable, &launcher.executable);
    }
    if accepted.used_folder_pick {
        if let Some(dir) = &launcher.working_dir {
            state.picks.forget(PickKind::LauncherFolder, dir);
        }
    }
    notify_launchers(&app);
    let _ = app.emit("library:changed", ());
    crate::rom_watch::sync(&app);
    list(&state)
}

async fn save_launcher<F, Fut>(
    db: &db::Db,
    id: Option<&str>,
    stored: Option<CustomLauncher>,
    usage: &(bool, Vec<String>),
    mut launcher: CustomLauncher,
    confirm: F,
) -> CmdResult<CustomLauncher>
where
    F: FnOnce(String) -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let script_hash = launchers::is_command_script(&launcher.executable)
        .then(|| launchers::command_script_fingerprint(&launcher.executable))
        .flatten();
    let changed_script = if let Some(existing) = stored
        .as_ref()
        .filter(|s| launchers::is_command_script(&s.executable))
    {
        !launchers::is_confirmed(&db.lock(), existing).map_err(err)?
    } else {
        false
    };
    let asked = launchers::needs_confirmation(stored.as_ref(), &launcher) || changed_script;
    if asked {
        let prompt = launchers::confirmation_prompt(&launcher).map_err(err)?;
        if !confirm(prompt).await {
            return Err("The launcher was not saved.".into());
        }
        if launchers::is_command_script(&launcher.executable)
            && script_hash != launchers::command_script_fingerprint(&launcher.executable)
        {
            return Err(
                "The .cmd file changed during confirmation. Open it again and save.".into(),
            );
        }
    }
    let conn = db.lock();
    let now = match id {
        Some(id) => launchers::get(&conn, id).map_err(err)?,
        None => None,
    };
    if now != stored {
        return Err("The launcher changed in the meantime. Open it again and save.".into());
    }
    if let Some(id) = id {
        if launcher_usage(&conn, id).map_err(err)? != *usage {
            return Err(
                "The launcher's games changed in the meantime. Open it again and save.".into(),
            );
        }
    }
    if asked
        && launchers::is_command_script(&launcher.executable)
        && script_hash != launchers::command_script_fingerprint(&launcher.executable)
    {
        return Err("The .cmd file changed during confirmation. Open it again and save.".into());
    }
    if stored.is_none() {
        if launchers::list(&conn).map_err(err)?.len() >= launchers::MAX_LAUNCHERS {
            return Err(format!(
                "You can have at most {} custom launchers.",
                launchers::MAX_LAUNCHERS
            ));
        }
        launcher.sort_order = launchers::next_sort_order(&conn).map_err(err)?;
    }
    launchers::save(&conn, &launcher).map_err(err)?;
    if asked {
        launchers::record_confirmed(&conn, &launcher).map_err(err)?;
    }
    Ok(launcher)
}

#[tauri::command]
pub async fn launchers_remove(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    mode: String,
) -> CmdResult<Vec<CustomLauncher>> {
    let id = id_arg(&id)?;
    let mode = RemoveMode::parse(&mode).ok_or("Choose what happens to the launcher's games.")?;
    {
        let _scan = state.local_scan_lock.lock().await;
        let mut sessions = state.tracker.sessions();
        let removed = launchers::remove(&state.db.lock(), &id, mode)
            .map_err(err)?
            .ok_or("That launcher no longer exists.")?;
        for game in removed {
            sessions.forget(&game);
        }
    }
    crate::covercache::clean_up(&state);
    notify_launchers(&app);
    notify_library(&app, &state);
    let _ = app.emit("review:changed", ());
    crate::rom_watch::sync(&app);
    list(&state)
}

#[tauri::command]
pub async fn launchers_browse_games_folder(
    window: WebviewWindow,
    state: State<'_, AppState>,
    launcher_id: String,
) -> CmdResult<Option<String>> {
    let launcher_id = id_arg(&launcher_id)?;
    let launcher = launchers::get(&state.db.lock(), &launcher_id)
        .map_err(err)?
        .ok_or("That launcher no longer exists.")?;
    let title = format!("Games folder for {}", launcher.name);
    let chosen = pick_folder_titled(&window, &title)
        .await
        .map(|p| p.to_string_lossy().into_owned());
    if let Some(path) = &chosen {
        state
            .picks
            .remember_for(PickKind::LauncherGamesFolder, path, &launcher_id);
    }
    Ok(chosen)
}

#[tauri::command]
pub async fn launchers_add_folder(
    app: AppHandle,
    state: State<'_, AppState>,
    launcher_id: String,
    path: String,
) -> CmdResult<Vec<roots::LibraryRoot>> {
    let launcher_id = id_arg(&launcher_id)?;
    let picked = state
        .picks
        .find_for(PickKind::LauncherGamesFolder, &path, &launcher_id)
        .ok_or("Choose the folder with this launcher's Add folder… (it can't be typed in).")?;
    {
        let launcher = launchers::get(&state.db.lock(), &launcher_id)
            .map_err(err)?
            .ok_or("That launcher no longer exists.")?;
        if !launchers::is_label_only(&launcher)
            && !launcher.allows(TargetKind::File)
            && !launcher.allows(TargetKind::Folder)
        {
            return Err(format!(
                "{}'s games use identifiers, so a folder can't be scanned for them. Let it use files or folders too.",
                launcher.name
            ));
        }
    }
    let guard = roots::RootGuard::from_environment(&state.data_dir);
    let (display, key) = roots::prepare_launcher_folder(&picked, &guard).map_err(err)?;
    roots::insert_for(
        &state.db.lock(),
        "games",
        &display,
        &key,
        Some(&launcher_id),
    )
    .map_err(err)?;
    state.picks.forget(PickKind::LauncherGamesFolder, &picked);
    state.tracker.library_changed();
    crate::rom_watch::sync(&app);
    let listed = roots::list(&state.db.lock()).map_err(err)?;
    Ok(roots::with_online(listed))
}

#[tauri::command]
pub async fn launchers_browse_executable(
    window: WebviewWindow,
    state: State<'_, AppState>,
    start_mode: Option<String>,
) -> CmdResult<Option<String>> {
    let allow_script = start_mode.as_deref() == Some("openFirst");
    let extensions: &[&str] = if allow_script {
        &["exe", "cmd"]
    } else {
        &["exe"]
    };
    let chosen = crate::commands::pick_file(&window, "Launcher program", extensions)
        .await
        .map(|p| p.to_string_lossy().into_owned());
    if let Some(path) = &chosen {
        let mode = if allow_script {
            launchers::StartMode::OpenFirst
        } else {
            launchers::StartMode::Through
        };
        if !launchers::program_path_ok(path, mode) {
            return Err(
                r"Choose an .exe file, or a .cmd script in open-first mode, on a local drive."
                    .into(),
            );
        }
        state.picks.remember(PickKind::LauncherExecutable, path);
    }
    Ok(chosen)
}

async fn pick_folder(window: &WebviewWindow) -> Option<PathBuf> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    window
        .dialog()
        .file()
        .set_parent(window)
        .pick_folder(move |path| {
            let _ = tx.send(path);
        });
    rx.await.ok().flatten().and_then(|p| p.into_path().ok())
}

async fn pick_folder_titled(window: &WebviewWindow, title: &str) -> Option<PathBuf> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    window
        .dialog()
        .file()
        .set_parent(window)
        .set_title(title)
        .pick_folder(move |path| {
            let _ = tx.send(path);
        });
    rx.await.ok().flatten().and_then(|p| p.into_path().ok())
}

async fn pick_any_file(window: &WebviewWindow) -> Option<PathBuf> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    window
        .dialog()
        .file()
        .set_parent(window)
        .pick_file(move |path| {
            let _ = tx.send(path);
        });
    rx.await.ok().flatten().and_then(|p| p.into_path().ok())
}

#[tauri::command]
pub async fn launchers_browse_folder(
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> CmdResult<Option<String>> {
    let chosen = pick_folder(&window)
        .await
        .map(|p| p.to_string_lossy().into_owned());
    if let Some(path) = &chosen {
        if !emulators::drive_path_ok(path) {
            return Err("Choose a folder on a local drive (not a network folder).".into());
        }
        state.picks.remember(PickKind::LauncherFolder, path);
    }
    Ok(chosen)
}

#[tauri::command]
pub async fn launchers_choose_icon(
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> CmdResult<Option<String>> {
    let Some(source) =
        crate::commands::pick_file(&window, "Images", &["png", "jpg", "jpeg", "webp", "gif"]).await
    else {
        return Ok(None);
    };
    let covers = state.covers_dir();
    let name = crate::platform::on_thread(move || launchers::import_icon(&covers, &source))
        .await
        .map_err(err)?
        .map_err(err)?;
    Ok(Some(name))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddedLauncherGame {
    game_id: String,
    games: Vec<Game>,
}

#[tauri::command]
pub async fn launchers_add_game(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    launcher_id: String,
    title: String,
    identifier: Option<String>,
    kind: Option<String>,
) -> CmdResult<Option<AddedLauncherGame>> {
    let launcher_id = id_arg(&launcher_id)?;
    if title.chars().count() > 300 {
        return Err("The title must be at most 300 characters.".into());
    }
    let launcher = launchers::get(&state.db.lock(), &launcher_id)
        .map_err(err)?
        .ok_or("That launcher no longer exists.")?;
    if launchers::is_label_only(&launcher) {
        if identifier.is_some() {
            return Err("This launcher's games are files you choose.".into());
        }
        return add_label_only_game(&app, &window, &state, &launcher, &title).await;
    }
    let allowed = launcher.kinds().map_err(err)?;
    let kind = match kind.as_deref() {
        Some(raw) => TargetKind::parse(raw)
            .filter(|k| allowed.contains(k))
            .ok_or_else(|| format!("{}'s games don't use that.", launcher.name))?,
        None if allowed.len() == 1 => allowed[0],
        None => {
            return Err("Choose what this game uses: a file, a folder or an identifier.".into())
        }
    };
    let target = match kind {
        TargetKind::Identifier => identifier.ok_or("Enter the game's identifier.")?,
        TargetKind::File | TargetKind::Folder => {
            if identifier.is_some() {
                return Err("This launcher's games use a file or folder you choose.".into());
            }
            let picked = match kind {
                TargetKind::File => pick_any_file(&window).await,
                _ => pick_folder(&window).await,
            };
            let Some(path) = picked else {
                return Ok(None);
            };
            let text = path.to_string_lossy().into_owned();
            let exists = if kind == TargetKind::File {
                path.is_file()
            } else {
                path.is_dir()
            };
            if !launchers::target_shape_ok(kind, &text) || !exists {
                return Err(
                    "Choose a file or folder on a local drive (not a network folder).".into(),
                );
            }
            if kind == TargetKind::File {
                let confirmed = db::shortcut_confirmations(&state.db.lock()).map_err(err)?;
                let picked = path.clone();
                let pending = crate::platform::on_thread(move || {
                    local::launcher_shortcut_pending(&picked, &confirmed)
                })
                .await
                .map_err(err)?
                .map_err(err)?;
                if let Some(mut pending) = pending {
                    if !title.trim().is_empty() {
                        pending.title = title.trim().to_string();
                    }
                    local::request_shortcut_confirmation_for(
                        &state.db.lock(),
                        &pending,
                        Some(&launcher.id),
                    )
                    .map_err(err)?;
                    let _ = app.emit("review:changed", ());
                    return Err(format!(
                        "This shortcut runs {} with the arguments \"{}\". Check it under Review and confirm it to add the game to {}.",
                        pending.target, pending.arguments, launcher.name
                    ));
                }
            }
            text
        }
    };
    let game = launchers::new_game_of_kind(&launcher, &title, &target, kind).map_err(err)?;
    let identity = db::route_identity(&game.routes[0]);
    let (game_id, games) = {
        let mut conn = state.db.lock();
        db::upsert_imported_games(&mut conn, std::slice::from_ref(&game)).map_err(err)?;
        let games = db::all_games(&conn).map_err(err)?;
        let id = games
            .iter()
            .find(|g| g.routes.iter().any(|r| db::route_identity(r) == identity))
            .map(|g| g.id.clone())
            .unwrap_or(game.id);
        (id, games)
    };
    notify_library(&app, &state);
    crate::steamgriddb::spawn_auto_fetch(&app);
    crate::wikimedia::spawn_auto(&app, std::time::Duration::from_secs(5));
    Ok(Some(AddedLauncherGame { game_id, games }))
}

async fn add_label_only_game(
    app: &AppHandle,
    window: &WebviewWindow,
    state: &AppState,
    launcher: &CustomLauncher,
    title: &str,
) -> CmdResult<Option<AddedLauncherGame>> {
    let extensions = local::pickable_extensions();
    let refs: Vec<&str> = extensions.iter().map(String::as_str).collect();
    let Some(path) = crate::commands::pick_file(window, "Games and ROMs", &refs).await else {
        return Ok(None);
    };
    let confirmed = db::shortcut_confirmations(&state.db.lock()).map_err(err)?;
    let picked = path.clone();
    let file = crate::platform::on_thread(move || local::game_for_file(&picked, &confirmed))
        .await
        .map_err(err)?
        .map_err(err)?;
    let mut game = match file {
        local::LocalFile::Game(game) => game,
        local::LocalFile::NeedsConfirmation(pending) => {
            local::request_shortcut_confirmation_for(
                &state.db.lock(),
                &pending,
                Some(&launcher.id),
            )
            .map_err(err)?;
            let _ = app.emit("review:changed", ());
            return Err(format!(
                "This shortcut runs {} with the arguments \"{}\". Check it under Review and confirm it to add the game.",
                pending.target, pending.arguments
            ));
        }
    };
    let title = title.trim();
    if title.chars().any(char::is_control) {
        return Err("The title can't contain control characters.".into());
    }
    if !title.is_empty() {
        game.title = title.to_string();
    }
    game.routes[0].launcher_id = Some(launcher.id.clone());
    let identity = db::route_identity(&game.routes[0]);
    let (game_id, games) = {
        let mut conn = state.db.lock();
        db::upsert_imported_games(&mut conn, std::slice::from_ref(&game)).map_err(err)?;
        let games = db::all_games(&conn).map_err(err)?;
        let id = games
            .iter()
            .find(|g| g.routes.iter().any(|r| db::route_identity(r) == identity))
            .map(|g| g.id.clone())
            .unwrap_or(game.id);
        (id, games)
    };
    notify_library(app, state);
    crate::steamgriddb::spawn_auto_fetch(app);
    crate::wikimedia::spawn_auto(app, std::time::Duration::from_secs(5));
    Ok(Some(AddedLauncherGame { game_id, games }))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssignTarget {
    route_index: usize,
    kind: &'static str,
    target: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssignmentOption {
    launcher_id: String,
    listed: bool,
    assigned: bool,
    targets: Vec<AssignTarget>,
    problem: Option<String>,
}

fn game_arg(value: &str) -> CmdResult<String> {
    if value.is_empty() || value.chars().count() > 512 || value.chars().any(char::is_control) {
        return Err("The game id is invalid.".into());
    }
    Ok(value.to_string())
}

fn route_arg(value: Option<i64>) -> CmdResult<Option<usize>> {
    match value {
        None => Ok(None),
        Some(i) if (0..128).contains(&i) => Ok(Some(i as usize)),
        Some(_) => Err("Launch route is invalid.".into()),
    }
}

#[tauri::command]
pub async fn launchers_assignments(
    state: State<'_, AppState>,
    game_id: String,
) -> CmdResult<Vec<AssignmentOption>> {
    let game_id = game_arg(&game_id)?;
    let (game, all) = {
        let conn = state.db.lock();
        let game = db::get_game(&conn, &game_id)
            .map_err(err)?
            .ok_or("Game not found.")?;
        (game, launchers::list(&conn).map_err(err)?)
    };
    let options = crate::platform::on_thread(move || {
        all.iter()
            .map(|l| assignment_option(l, &game))
            .collect::<Vec<_>>()
    })
    .await
    .map_err(err)?;
    Ok(options)
}

fn assignment_option(l: &CustomLauncher, game: &Game) -> AssignmentOption {
    let mine = |r: &crate::types::GameRoute| launchers::route_launcher(r) == Some(l.id.as_str());
    let listed = game.routes.iter().any(mine);
    let assigned = game
        .routes
        .iter()
        .any(|r| launchers::is_assigned(r) && mine(r));
    let mut targets = Vec::new();
    let mut problem = launchers::assign_blocker(l, game);
    if problem.is_none() && !launchers::is_label_only(l) {
        targets = launchers::assign_candidates(l, game)
            .into_iter()
            .filter(launchers::candidate_exists)
            .map(|c| AssignTarget {
                route_index: c.route_index,
                kind: c.kind.as_str(),
                target: c.target,
            })
            .collect();
        if targets.is_empty() {
            problem = Some(launchers::no_candidate_reason(l, game));
        }
    }
    AssignmentOption {
        launcher_id: l.id.clone(),
        listed,
        assigned,
        targets,
        problem,
    }
}

#[tauri::command]
// Tauri passes each renderer argument (and the app, window and state) as its own parameter.
#[allow(clippy::too_many_arguments)]
pub async fn launchers_assign(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    game_id: String,
    launcher_id: String,
    route_index: Option<i64>,
    kind: Option<String>,
    options: Option<String>,
) -> CmdResult<Vec<Game>> {
    let game_id = game_arg(&game_id)?;
    let launcher_id = id_arg(&launcher_id)?;
    let route_index = route_arg(route_index)?;
    let kind = match kind.as_deref() {
        None => None,
        Some(raw) => Some(TargetKind::parse(raw).ok_or("That target kind is invalid.")?),
    };
    let window = &window;
    let assigned = assign_game(
        &state.db,
        &game_id,
        &launcher_id,
        route_index,
        kind,
        options.unwrap_or_default(),
        move |prompt| async move {
            confirm_natively(window, "Confirm launcher", &prompt, "Use launcher").await
        },
    )
    .await?;
    notify_library(&app, &state);
    Ok(assigned.games)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkedGame {
    games: Vec<Game>,
    target: Option<AssignTarget>,
}

#[tauri::command]
pub async fn launchers_link(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    game_id: String,
    launcher_id: String,
) -> CmdResult<LinkedGame> {
    let game_id = game_arg(&game_id)?;
    let launcher_id = id_arg(&launcher_id)?;
    let window = &window;
    let assigned = assign_game(
        &state.db,
        &game_id,
        &launcher_id,
        None,
        None,
        String::new(),
        move |prompt| async move {
            confirm_natively(window, "Confirm launcher", &prompt, "Use launcher").await
        },
    )
    .await?;
    notify_library(&app, &state);
    Ok(LinkedGame {
        games: assigned.games,
        target: assigned.candidate.map(|c| AssignTarget {
            route_index: c.route_index,
            kind: c.kind.as_str(),
            target: c.target,
        }),
    })
}

struct Assigned {
    games: Vec<Game>,
    candidate: Option<launchers::AssignCandidate>,
    #[cfg_attr(not(test), allow(dead_code))]
    asked: bool,
}

async fn assign_game<F, Fut>(
    db: &db::Db,
    game_id: &str,
    launcher_id: &str,
    route_index: Option<usize>,
    kind: Option<TargetKind>,
    options: String,
    confirm: F,
) -> CmdResult<Assigned>
where
    F: FnOnce(String) -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    if options.chars().count() > crate::links::MAX_ARGS_CHARS {
        return Err(format!(
            "Launch options can be at most {} characters.",
            crate::links::MAX_ARGS_CHARS
        ));
    }
    let (game, launcher, confirmed) = {
        let conn = db.lock();
        let game = db::get_game(&conn, game_id)
            .map_err(err)?
            .ok_or("Game not found.")?;
        let launcher = launchers::get(&conn, launcher_id)
            .map_err(err)?
            .ok_or("That launcher no longer exists.")?;
        let confirmed = launchers::is_confirmed(&conn, &launcher).map_err(err)?;
        (game, launcher, confirmed)
    };
    let script_hash = if launchers::is_command_script(&launcher.executable) {
        Some(
            launchers::command_script_fingerprint(&launcher.executable)
                .ok_or("The .cmd file is missing or larger than 1 MB.")?,
        )
    } else {
        None
    };
    if let Some(reason) = launchers::assign_blocker(&launcher, &game) {
        return Err(reason);
    }
    let mut asked = false;
    let mut record = false;
    let candidate = if launchers::is_label_only(&launcher) {
        if !options.trim().is_empty() {
            return Err(format!(
                "{} has no program, so it doesn't take launch options: the game keeps starting as before. Set options on the game's own .exe route instead.",
                crate::validation::display_text(&launcher.name, 64)
            ));
        }
        None
    } else {
        if kind.is_some_and(|k| !launcher.allows(k)) {
            return Err(format!("{}'s games don't use that.", launcher.name));
        }
        let candidates = launchers::assign_candidates(&launcher, &game);
        let chosen = crate::platform::on_thread(move || {
            candidates.into_iter().find(|c| {
                route_index.is_none_or(|i| c.route_index == i)
                    && kind.is_none_or(|k| c.kind == k)
                    && launchers::candidate_exists(c)
            })
        })
        .await
        .map_err(err)?;
        let Some(chosen) = chosen else {
            return Err(launchers::no_candidate_reason(&launcher, &game));
        };
        let route = launchers::assigned_route(&launcher, &game, &chosen).map_err(err)?;
        let confirmations = db::shortcut_confirmations(&db.lock()).map_err(err)?;
        let target = chosen.target.clone();
        crate::platform::on_thread(move || {
            crate::launch::check_launcher_shortcut(&target, &confirmations)
        })
        .await
        .map_err(err)?
        .map_err(err)?;
        let other_launcher =
            launchers::takes_another_launchers_file(&launcher, &game.routes[chosen.route_index]);
        let mut facts = launchers::OpenFirstFacts {
            other_launcher,
            ..Default::default()
        };
        if launcher.start_mode == launchers::StartMode::OpenFirst {
            launchers::prepare_open_first(&launcher, &route).map_err(err)?;
            let (confirmations, profiles) = {
                let conn = db.lock();
                (
                    db::shortcut_confirmations(&conn).map_err(err)?,
                    db::emulator_profiles(&conn).map_err(err)?,
                )
            };
            let (owned_game, owned_route) = (game.clone(), route.clone());
            facts.start = crate::platform::on_thread(move || {
                crate::launch::direct_route(&owned_game, &owned_route, &confirmations).map(
                    |direct| {
                        let profiles = crate::emulators::refresh_available(profiles);
                        crate::launch::direct_start(&direct, &profiles)
                    },
                )
            })
            .await
            .map_err(err)?
            .map_err(err)?;
        } else {
            launchers::prepare_launch(&launcher, &route).map_err(err)?;
        }
        let checked = if options.trim().is_empty() {
            None
        } else {
            let host = crate::links::launcher_host(&launcher, &route).map_err(err)?;
            crate::links::prepare_options(&host, &options)
                .map_err(err)?
                .map(|argv| (host, argv))
        };
        if checked.is_some() || !confirmed || other_launcher {
            let shown = checked.as_ref().map(|(_, argv)| argv.as_slice());
            let prompt = launchers::assign_prompt_with(
                &launcher,
                &game.title,
                &chosen,
                shown.unwrap_or_default(),
                &facts,
            )
            .map_err(err)?;
            let fits = prompt.chars().count() <= crate::links::MAX_CONFIRM_CHARS + 1_000;
            if !confirm(prompt).await {
                return Err(format!(
                    "{} was not added to {}.",
                    game.title, launcher.name
                ));
            }
            asked = true;
            record = fits && !other_launcher;
        }
        Some((chosen, checked))
    };
    let (candidate, checked) = match candidate {
        Some((chosen, checked)) => (Some(chosen), checked),
        None => (None, None),
    };
    let games = {
        let conn = db.lock();
        let now_game = db::get_game(&conn, game_id).map_err(err)?;
        let now_launcher = launchers::get(&conn, launcher_id).map_err(err)?;
        if now_game.as_ref() != Some(&game) || now_launcher.as_ref() != Some(&launcher) {
            return Err("The game or the launcher changed in the meantime. Try again.".into());
        }
        if candidate.is_some()
            && !asked
            && !launchers::is_confirmed(&conn, &launcher).map_err(err)?
        {
            return Err("The game or the launcher changed in the meantime. Try again.".into());
        }
        let mut routes =
            launchers::assign(&launcher, &game, candidate.as_ref(), route_index).map_err(err)?;
        let tx = conn.unchecked_transaction().map_err(err)?;
        if asked
            && launchers::is_command_script(&launcher.executable)
            && script_hash.as_deref()
                != launchers::command_script_fingerprint(&launcher.executable).as_deref()
        {
            return Err("The .cmd file changed during confirmation. Try again.".into());
        }
        if let Some((host, argv)) = &checked {
            let added = &mut routes[0];
            if crate::links::launcher_host(&launcher, added).ok().as_ref() != Some(host) {
                return Err("The game or the launcher changed in the meantime. Try again.".into());
            }
            added.launch_args = Some(serde_json::to_string(argv).map_err(err)?);
            db::set_routes(&tx, game_id, routes).map_err(err)?;
            crate::links::confirm_host_args(&tx, host, argv).map_err(err)?;
        } else {
            db::set_routes(&tx, game_id, routes).map_err(err)?;
        }
        if record {
            launchers::record_confirmed(&tx, &launcher).map_err(err)?;
        }
        tx.commit().map_err(err)?;
        db::all_games(&conn).map_err(err)?
    };
    Ok(Assigned {
        games,
        candidate,
        asked,
    })
}

#[tauri::command]
pub async fn launchers_assign_check(
    state: State<'_, AppState>,
    game_id: String,
    launcher_id: String,
    route_index: Option<i64>,
    kind: Option<String>,
    options: String,
) -> CmdResult<crate::link_commands::ArgsPreview> {
    let game_id = game_arg(&game_id)?;
    let launcher_id = id_arg(&launcher_id)?;
    let route_index = route_arg(route_index)?;
    let kind = match kind.as_deref() {
        None => None,
        Some(raw) => Some(TargetKind::parse(raw).ok_or("That target kind is invalid.")?),
    };
    if options.chars().count() > crate::links::MAX_ARGS_CHARS {
        return Err(format!(
            "Launch options can be at most {} characters.",
            crate::links::MAX_ARGS_CHARS
        ));
    }
    if options.trim().is_empty() {
        return Ok(Default::default());
    }
    let (game, launcher) = {
        let conn = state.db.lock();
        let game = db::get_game(&conn, &game_id)
            .map_err(err)?
            .ok_or("Game not found.")?;
        let launcher = launchers::get(&conn, &launcher_id)
            .map_err(err)?
            .ok_or("That launcher no longer exists.")?;
        (game, launcher)
    };
    if launchers::is_label_only(&launcher) {
        return Err(format!(
            "{} has no program, so it doesn't take launch options: the game keeps starting as before. Set options on the game's own .exe route instead.",
            crate::validation::display_text(&launcher.name, 64)
        ));
    }
    let candidates = launchers::assign_candidates(&launcher, &game);
    let chosen = crate::platform::on_thread(move || {
        candidates.into_iter().find(|c| {
            route_index.is_none_or(|i| c.route_index == i)
                && kind.is_none_or(|k| c.kind == k)
                && launchers::candidate_exists(c)
        })
    })
    .await
    .map_err(err)?
    .ok_or_else(|| launchers::no_candidate_reason(&launcher, &game))?;
    let route = launchers::assigned_route(&launcher, &game, &chosen).map_err(err)?;
    let host = crate::links::launcher_host(&launcher, &route).map_err(err)?;
    let argv = crate::links::prepare_options(&host, &options).map_err(err)?;
    Ok(crate::link_commands::ArgsPreview::of(
        &host,
        argv.as_deref(),
    ))
}

#[tauri::command]
pub async fn launchers_unassign(
    app: AppHandle,
    state: State<'_, AppState>,
    game_id: String,
    launcher_id: String,
) -> CmdResult<Vec<Game>> {
    let game_id = game_arg(&game_id)?;
    let launcher_id = id_arg(&launcher_id)?;
    let games = {
        let conn = state.db.lock();
        let game = db::get_game(&conn, &game_id)
            .map_err(err)?
            .ok_or("Game not found.")?;
        let routes = launchers::unassign(&game, &launcher_id)
            .ok_or("This game wasn't added to that launcher on its page.")?;
        db::set_routes(&conn, &game_id, routes).map_err(err)?;
        db::all_games(&conn).map_err(err)?
    };
    notify_library(&app, &state);
    Ok(games)
}

#[cfg(test)]
#[path = "launcher_commands.tests.rs"]
mod tests;
