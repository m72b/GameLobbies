// Tauri commands for the programs `unknown_games` noticed. The renderer only names an entry by
// its random id: the program path is never accepted from it, adding needs a native
// confirmation, and the time played so far is credited by the tracker's poll, not here.

use crate::local::{self, LocalFile};
use crate::local_commands::{
    confirm_natively, id_arg, ignored, notify_library, store_local_game, unignore, AddedLocalGame,
    CmdResult, IgnoredPath,
};
use crate::state::AppState;
use crate::tracker::normalize_path;
use crate::unknown_games::{Kind, UnknownGame};
use crate::{db, localscan};
use tauri::{AppHandle, Emitter, State, WebviewWindow};

const GONE: &str = "That program is not listed any more.";

fn emit_changed(app: &AppHandle, state: &AppState) -> Vec<UnknownGame> {
    let list = {
        let mut unknown = state.tracker.unknown();
        unknown.take_changed();
        unknown.list()
    };
    let _ = app.emit("unknown-games:changed", &list);
    list
}

fn plain(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_control() || crate::validation::is_bidi_or_hidden(c) {
                ' '
            } else {
                c
            }
        })
        .collect()
}

const DIALOG_TITLE_CHARS: usize = 100;

fn dialog_title(text: &str) -> String {
    let collapsed = plain(text).split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= DIALOG_TITLE_CHARS {
        return collapsed;
    }
    let cut: String = collapsed.chars().take(DIALOG_TITLE_CHARS - 1).collect();
    format!("{}…", cut.trim_end())
}

fn addable(entry: Option<UnknownGame>) -> CmdResult<UnknownGame> {
    let entry = entry.ok_or(GONE)?;
    if entry.kind == Kind::Store {
        return Err(
            "This game is installed by a store. Scan your library instead, so it is added once, with the store's own entry.".into(),
        );
    }
    Ok(entry)
}

#[tauri::command]
pub async fn unknown_games_list(state: State<'_, AppState>) -> CmdResult<Vec<UnknownGame>> {
    Ok(state.tracker.unknown().list())
}

#[tauri::command]
pub async fn unknown_games_add(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    id: String,
) -> CmdResult<Option<AddedLocalGame>> {
    let id = id_arg(&id, "Program")?;
    let entry = addable(state.tracker.unknown().get(&id))?;
    if localscan::has_odd_chars(&entry.exe) {
        return Err("This program's path has hidden characters and can't be added.".into());
    }
    let prompt = crate::messages::tr(
        "Add \"{1}\" to your library?\n\nIt will start this program:\n{2}",
        &[&dialog_title(&entry.title), &entry.exe],
    );
    if !confirm_natively(&window, "Add game", &prompt, "Add game").await {
        return Ok(None);
    }
    let again = addable(state.tracker.unknown().get(&id))?;
    if again.exe != entry.exe {
        return Err(GONE.into());
    }
    let confirmed =
        db::shortcut_confirmations(&state.db.lock()).map_err(crate::local_commands::err)?;
    let path = std::path::PathBuf::from(&entry.exe);
    let file = crate::platform::on_thread(move || local::game_for_file(&path, &confirmed))
        .await
        .map_err(crate::local_commands::err)?
        .map_err(crate::local_commands::err)?;
    let LocalFile::Game(mut game) = file else {
        return Err("That program can't be added.".into());
    };
    game.title = entry.title.chars().take(300).collect();
    let added = store_local_game(&state, game)?;
    notify_library(&app, &state);
    Ok(Some(added))
}

#[tauri::command]
pub async fn unknown_games_dismiss(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    forever: bool,
) -> CmdResult<Vec<UnknownGame>> {
    let id = id_arg(&id, "Program")?;
    let entry = state.tracker.unknown().get(&id).ok_or(GONE)?;
    if forever {
        let key = localscan::path_key(&entry.exe).ok_or("That path is invalid.")?;
        db::add_ignore(&state.db.lock(), db::IGNORE_NOT_GAME, &key, &entry.exe)
            .map_err(crate::local_commands::err)?;
        let mut keys = vec![key];
        keys.extend(normalize_path(&entry.exe));
        state.tracker.unknown().add_ignored(keys);
    }
    if !state
        .tracker
        .unknown()
        .dismiss(&id, forever, crate::types::now_ms())
    {
        return Err(GONE.into());
    }
    Ok(emit_changed(&app, &state))
}

#[tauri::command]
pub async fn unknown_games_ignored(state: State<'_, AppState>) -> CmdResult<Vec<IgnoredPath>> {
    ignored(&state, db::IGNORE_NOT_GAME)
}

#[tauri::command]
pub async fn unknown_games_unignore(
    state: State<'_, AppState>,
    path: String,
) -> CmdResult<Vec<IgnoredPath>> {
    unignore(&state, db::IGNORE_NOT_GAME, &path)?;
    state.tracker.unknown().forget_ignored();
    ignored(&state, db::IGNORE_NOT_GAME)
}

#[cfg(test)]
#[path = "unknown_game_commands.tests.rs"]
mod tests;
