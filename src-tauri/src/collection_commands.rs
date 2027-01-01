// Tauri commands for collections (see `collections` for the rules). The renderer sends names and
// ids and always gets the whole list of collections back, so it has one source of truth.

use crate::collections::{self, Collection};
use crate::state::AppState;
use tauri::State;

type CmdResult<T> = Result<T, String>;

fn err(e: impl Into<anyhow::Error>) -> String {
    format!("{:#}", e.into())
}

pub(crate) fn id_arg(value: &str, what: &str) -> CmdResult<String> {
    if value.is_empty() || value.chars().count() > 512 || value.chars().any(char::is_control) {
        return Err(format!("The {what} id is invalid."));
    }
    Ok(value.to_string())
}

#[cfg(test)]
#[path = "collection_commands.tests.rs"]
mod tests;

#[tauri::command]
pub async fn collections_list(state: State<'_, AppState>) -> CmdResult<Vec<Collection>> {
    collections::list(&state.db.lock()).map_err(err)
}

#[tauri::command]
pub async fn collections_create(
    state: State<'_, AppState>,
    name: String,
) -> CmdResult<Vec<Collection>> {
    let conn = state.db.lock();
    collections::create(&conn, &name).map_err(err)?;
    collections::list(&conn).map_err(err)
}

#[tauri::command]
pub async fn collections_rename(
    state: State<'_, AppState>,
    id: String,
    name: String,
) -> CmdResult<Vec<Collection>> {
    let id = id_arg(&id, "collection")?;
    let conn = state.db.lock();
    collections::rename(&conn, &id, &name).map_err(err)?;
    collections::list(&conn).map_err(err)
}

#[tauri::command]
pub async fn collections_delete(
    state: State<'_, AppState>,
    id: String,
) -> CmdResult<Vec<Collection>> {
    let id = id_arg(&id, "collection")?;
    let conn = state.db.lock();
    collections::delete(&conn, &id).map_err(err)?;
    collections::list(&conn).map_err(err)
}

#[tauri::command]
pub async fn collections_set_for_game(
    state: State<'_, AppState>,
    game_id: String,
    collection_ids: Vec<String>,
) -> CmdResult<Vec<Collection>> {
    let game_id = id_arg(&game_id, "game")?;
    let ids = collection_ids
        .iter()
        .map(|id| id_arg(id, "collection"))
        .collect::<CmdResult<Vec<_>>>()?;
    let conn = state.db.lock();
    collections::set_for_game(&conn, &game_id, &ids).map_err(err)?;
    collections::list(&conn).map_err(err)
}
