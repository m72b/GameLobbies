// First-time setup: what the user chose for each store, and whether the setup screen (fresh
// install) or the "Add store accounts" banner (existing library) should show.
//
// Stored as the `setup` row of the `settings` table (not part of `Settings`, so it is not in
// backups). Both the stored row and every patch from the renderer are parsed strictly: known
// fields and enum values only; anything else is refused (patch) or ignored (stored row).

use super::{err, AccountStore, CmdResult};
use crate::state::AppState;
use crate::types::now_ms;
use crate::windows::require_main;
use anyhow::{bail, Result};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use tauri::{State, WebviewWindow};

const SETUP_KEY: &str = "setup";
const VERSION: u32 = 1;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Hash)]
#[serde(rename_all = "lowercase")]
pub enum SetupStore {
    Steam,
    Epic,
    Gog,
    Xbox,
    Battlenet,
    Playstation,
    Ea,
    Ubisoft,
    Itch,
}

impl SetupStore {
    pub const ALL: [SetupStore; 9] = [
        Self::Steam,
        Self::Epic,
        Self::Gog,
        Self::Xbox,
        Self::Battlenet,
        Self::Playstation,
        Self::Ea,
        Self::Ubisoft,
        Self::Itch,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Steam => "Steam",
            Self::Epic => "Epic Games",
            Self::Gog => "GOG",
            Self::Xbox => "Xbox",
            Self::Battlenet => "Battle.net",
            Self::Playstation => "PlayStation",
            Self::Ea => "EA app",
            Self::Ubisoft => "Ubisoft Connect",
            Self::Itch => "itch.io",
        }
    }

    fn account(self) -> Option<AccountStore> {
        match self {
            Self::Steam => Some(AccountStore::Steam),
            Self::Epic => Some(AccountStore::Epic),
            Self::Gog => Some(AccountStore::Gog),
            Self::Xbox => Some(AccountStore::Xbox),
            Self::Battlenet => Some(AccountStore::Battlenet),
            Self::Playstation => Some(AccountStore::Playstation),
            Self::Ea | Self::Ubisoft | Self::Itch => None,
        }
    }

    fn sign_in(self) -> bool {
        self.account().is_some_and(AccountStore::available)
    }

    fn note(self) -> &'static str {
        match self {
            Self::Steam => "Sign in through Steam, then add a free Steam Web API key to list the games you own.",
            Self::Gog => "Sign in to GOG in your browser (any way GOG offers) to list the games you own, with GOG's playtime. Unofficial: uses GOG Galaxy's public app id. Installed games are found on this PC either way.",
            Self::Battlenet => "Sign in to Battle.net to list the games on your account. Installed games are found on this PC either way.",
            Self::Playstation => "Sign in to PlayStation to list the PS4 and PS5 games you bought or played. They are console games: GameLobbies lists them but can't start them. Unofficial: read the way PlayStation's website reads them.",
            Self::Epic | Self::Xbox => {
                "Games installed on this PC are found automatically. There is no sign-in for this store."
            }
            Self::Ea | Self::Ubisoft | Self::Itch => "Installed games are found on this PC.",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum SetupChoice {
    Signin,
    Installed,
    Skip,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetupState {
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skipped_at: Option<i64>,
    #[serde(default)]
    pub choices: BTreeMap<SetupStore, SetupChoice>,
}

impl SetupState {
    fn finished(&self) -> bool {
        self.completed_at.is_some() || self.skipped_at.is_some()
    }
}

#[derive(Deserialize, Debug, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetupPatch {
    #[serde(default)]
    pub choices: Option<BTreeMap<SetupStore, SetupChoice>>,
    #[serde(default)]
    pub completed: Option<bool>,
    #[serde(default)]
    pub skipped: Option<bool>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SetupStoreInfo {
    pub id: SetupStore,
    pub name: &'static str,
    pub sign_in: bool,
    pub note: &'static str,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SetupInfo {
    pub state: Option<SetupState>,
    pub show: bool,
    pub banner: bool,
    pub stores: Vec<SetupStoreInfo>,
}

pub fn load(conn: &Connection) -> Result<Option<SetupState>> {
    let stored: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key=?",
            [SETUP_KEY],
            |row| row.get(0),
        )
        .optional()?;
    Ok(stored.and_then(|text| match parse_stored(&text) {
        Ok(state) => Some(state),
        Err(e) => {
            log::warn!("Ignoring the stored first-time setup: {e}");
            None
        }
    }))
}

fn parse_stored(text: &str) -> Result<SetupState> {
    let mut value: serde_json::Value = serde_json::from_str(text)?;
    if let Some(choices) = value.get_mut("choices").and_then(|c| c.as_object_mut()) {
        choices.remove("humble");
    }
    let state: SetupState = serde_json::from_value(value)?;
    if state.version != VERSION {
        bail!("unknown version {}", state.version);
    }
    Ok(state)
}

fn save(conn: &Connection, state: &SetupState) -> Result<()> {
    conn.execute(
        "INSERT INTO settings(key,value) VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        [SETUP_KEY, &serde_json::to_string(state)?],
    )?;
    Ok(())
}

pub fn apply_patch(current: Option<SetupState>, patch: SetupPatch, now: i64) -> Result<SetupState> {
    let mut next = current.unwrap_or(SetupState {
        version: VERSION,
        ..Default::default()
    });
    if patch.completed == Some(false) || patch.skipped == Some(false) {
        bail!("Setup can only be marked finished or skipped.");
    }
    if patch.completed == Some(true) && patch.skipped == Some(true) {
        bail!("Setup cannot be finished and skipped at once.");
    }
    if let Some(choices) = patch.choices {
        for (store, choice) in &choices {
            if *choice == SetupChoice::Signin && !store.sign_in() {
                bail!(
                    "Signing in to {} is not available in this version.",
                    store.name()
                );
            }
        }
        next.choices.extend(choices);
    }
    if patch.completed == Some(true) {
        next.completed_at = Some(now);
    }
    if patch.skipped == Some(true) {
        next.skipped_at = Some(now);
    }
    Ok(next)
}

pub fn is_fresh(conn: &Connection) -> Result<bool> {
    let setup: Option<i64> = conn
        .query_row("SELECT 1 FROM settings WHERE key=?", [SETUP_KEY], |r| {
            r.get(0)
        })
        .optional()?;
    let roots: i64 = conn.query_row("SELECT COUNT(*) FROM library_roots", [], |r| r.get(0))?;
    Ok(setup.is_none() && roots == 0 && crate::db::game_count(conn)? == 0)
}

fn info(state: Option<SetupState>, fresh: bool) -> SetupInfo {
    let finished = state.as_ref().is_some_and(SetupState::finished);
    SetupInfo {
        show: fresh && !finished,
        banner: !fresh && !finished,
        state,
        stores: SetupStore::ALL
            .iter()
            .map(|&id| SetupStoreInfo {
                id,
                name: id.name(),
                sign_in: id.sign_in(),
                note: id.note(),
            })
            .collect(),
    }
}

#[tauri::command]
pub async fn setup_get(window: WebviewWindow, state: State<'_, AppState>) -> CmdResult<SetupInfo> {
    require_main(&window)?;
    let fresh = state.accounts.fresh_install.load(Ordering::Relaxed);
    Ok(info(load(&state.db.lock()).map_err(err)?, fresh))
}

#[tauri::command]
pub async fn setup_save(
    window: WebviewWindow,
    state: State<'_, AppState>,
    patch: SetupPatch,
) -> CmdResult<SetupInfo> {
    require_main(&window)?;
    let conn = state.db.lock();
    let next = apply_patch(load(&conn).map_err(err)?, patch, now_ms()).map_err(err)?;
    save(&conn, &next).map_err(err)?;
    let fresh = state.accounts.fresh_install.load(Ordering::Relaxed);
    Ok(info(Some(next), fresh))
}

#[cfg(test)]
#[path = "setup.tests.rs"]
mod tests;
