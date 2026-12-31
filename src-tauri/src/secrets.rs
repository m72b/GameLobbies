// API keys stored DPAPI-encrypted (current Windows user) in the `secrets` table.
// Plaintext keys never leave the backend: the renderer only sees `...Set: bool` flags, and no key is
// written to logs, error messages or URLs; validation errors never echo the input. Names of removed
// features are deleted by the migration on every start (exact names only), so a feature that comes
// back needs a new name. Every write tells `achievements` under the same database lock.

use crate::db;
use crate::state::AppState;
use anyhow::{anyhow, bail, Result};

pub const RETIRED_SECRETS: &[&str] = &["steam-api-key-dpapi"];
pub(crate) const STEAM_OWNED_API_KEY: &str = "steam-owned-games-api-key-dpapi";
pub(crate) const STEAM_OWNED_STEAM_ID: &str = "steam-owned-games-steamid-dpapi";
pub(crate) const RETRO_USERNAME: &str = "retroachievements-username-dpapi";
pub(crate) const RETRO_API_KEY: &str = "retroachievements-api-key-dpapi";
const STEAMGRIDDB_API_KEY: &str = "steamgriddb-api-key-dpapi";
const IGDB_CLIENT_ID: &str = "igdb-client-id-dpapi";
const IGDB_CLIENT_SECRET: &str = "igdb-client-secret-dpapi";

fn has(state: &AppState, name: &str) -> Result<bool> {
    Ok(db::read_secret(&state.db.lock(), name)?.is_some())
}

fn read(state: &AppState, name: &str, service: &str) -> Result<Option<String>> {
    let Some(sealed) = db::read_secret(&state.db.lock(), name)? else {
        return Ok(None);
    };
    let plain = crate::platform::unprotect(&sealed).map_err(|_| {
        anyhow!("Windows secure storage is unavailable; {service} credentials cannot be decrypted.")
    })?;
    String::from_utf8(plain)
        .map(Some)
        .map_err(|_| anyhow!("The stored {service} API key is unreadable; enter it again."))
}

fn write(state: &AppState, name: &str, service: &str, key: &str) -> Result<()> {
    let sealed = crate::platform::protect(key.as_bytes()).map_err(|_| {
        anyhow!("Windows secure storage is unavailable; the {service} API key was not saved.")
    })?;
    db::write_secret(&state.db.lock(), name, &sealed)
}

pub struct StoredFlags {
    pub steamgriddb_key: bool,
    pub igdb_client_id: bool,
    pub igdb_client_secret: bool,
    pub steam_owned_key: bool,
    pub steam_owned_steam_id: bool,
    pub retro_username: bool,
    pub retro_key: bool,
}

pub fn stored_flags(conn: &rusqlite::Connection) -> Result<StoredFlags> {
    let has = |name: &str| -> Result<bool> { Ok(db::read_secret(conn, name)?.is_some()) };
    Ok(StoredFlags {
        steamgriddb_key: has(STEAMGRIDDB_API_KEY)?,
        igdb_client_id: has(IGDB_CLIENT_ID)?,
        igdb_client_secret: has(IGDB_CLIENT_SECRET)?,
        steam_owned_key: has(STEAM_OWNED_API_KEY)?,
        steam_owned_steam_id: has(STEAM_OWNED_STEAM_ID)?,
        retro_username: has(RETRO_USERNAME)?,
        retro_key: has(RETRO_API_KEY)?,
    })
}

pub fn validate_steamgriddb_key(raw: &str) -> Result<Option<String>> {
    if raw.len() > 1024 {
        bail!("The SteamGridDB API key is too long.");
    }
    let key = raw.trim();
    if key.is_empty() {
        return Ok(None);
    }
    if key.len() > 128 || !key.chars().all(|c| c.is_ascii_alphanumeric()) {
        bail!("The SteamGridDB API key must be up to 128 letters and digits.");
    }
    Ok(Some(key.to_string()))
}

pub fn has_steamgriddb_api_key(state: &AppState) -> Result<bool> {
    has(state, STEAMGRIDDB_API_KEY)
}

pub fn get_steamgriddb_api_key(state: &AppState) -> Result<Option<String>> {
    read(state, STEAMGRIDDB_API_KEY, "SteamGridDB")
}

pub fn set_steamgriddb_api_key(state: &AppState, value: &str) -> Result<()> {
    match validate_steamgriddb_key(value)? {
        Some(key) => write(state, STEAMGRIDDB_API_KEY, "SteamGridDB", &key),
        None => db::delete_secret(&state.db.lock(), STEAMGRIDDB_API_KEY),
    }
}

pub fn validate_igdb_credential(raw: &str, what: &str) -> Result<Option<String>> {
    if raw.len() > 1024 {
        bail!("The IGDB {what} is too long.");
    }
    let value = raw.trim();
    if value.is_empty() {
        return Ok(None);
    }
    if value.len() > 128 || !value.chars().all(|c| c.is_ascii_alphanumeric()) {
        bail!("The IGDB {what} must be up to 128 letters and digits.");
    }
    Ok(Some(value.to_string()))
}

pub fn has_igdb_client_id(state: &AppState) -> Result<bool> {
    has(state, IGDB_CLIENT_ID)
}

pub fn has_igdb_client_secret(state: &AppState) -> Result<bool> {
    has(state, IGDB_CLIENT_SECRET)
}

pub fn get_igdb_credentials(state: &AppState) -> Result<Option<(String, String)>> {
    let Some(id) = read(state, IGDB_CLIENT_ID, "IGDB")? else {
        return Ok(None);
    };
    let Some(secret) = read(state, IGDB_CLIENT_SECRET, "IGDB")? else {
        return Ok(None);
    };
    Ok(Some((id, secret)))
}

pub fn set_igdb_credentials(state: &AppState, client_id: &str, client_secret: &str) -> Result<()> {
    let id = validate_igdb_credential(client_id, "Client ID")?;
    let secret = validate_igdb_credential(client_secret, "Client Secret")?;
    if let Some(id) = id {
        write(state, IGDB_CLIENT_ID, "IGDB", &id)?;
    }
    if let Some(secret) = secret {
        write(state, IGDB_CLIENT_SECRET, "IGDB", &secret)?;
    }
    Ok(())
}

pub fn clear_igdb_credentials(state: &AppState) -> Result<()> {
    let conn = state.db.lock();
    db::delete_secret(&conn, IGDB_CLIENT_ID)?;
    db::delete_secret(&conn, IGDB_CLIENT_SECRET)
}

pub fn validate_steam_api_key(raw: &str) -> Result<Option<String>> {
    if raw.len() > 1024 {
        bail!("The Steam Web API key is too long.");
    }
    let key = raw.trim();
    if key.is_empty() {
        return Ok(None);
    }
    if key.len() != 32 || !key.chars().all(|c| c.is_ascii_hexdigit()) {
        bail!("The Steam Web API key must be 32 letters A to F and digits.");
    }
    Ok(Some(key.to_string()))
}

pub fn validate_steam_id(raw: &str) -> Result<Option<String>> {
    if raw.len() > 1024 {
        bail!("The SteamID64 is too long.");
    }
    let id = raw.trim();
    if id.is_empty() {
        return Ok(None);
    }
    if id.len() != 17 || !id.bytes().all(|b| b.is_ascii_digit()) || !id.starts_with("7656119") {
        bail!("The SteamID64 must be 17 digits starting with 7656119.");
    }
    Ok(Some(id.to_string()))
}

pub fn has_steam_owned_key(state: &AppState) -> Result<bool> {
    has(state, STEAM_OWNED_API_KEY)
}

pub fn has_steam_owned_steam_id(state: &AppState) -> Result<bool> {
    has(state, STEAM_OWNED_STEAM_ID)
}

pub fn get_steam_owned_steam_id(state: &AppState) -> Result<Option<String>> {
    read(state, STEAM_OWNED_STEAM_ID, "Steam Web API")
}

pub fn get_steam_owned_key(state: &AppState) -> Result<Option<String>> {
    read(state, STEAM_OWNED_API_KEY, "Steam Web API")
}

pub fn get_steam_owned_credentials(state: &AppState) -> Result<Option<(String, String)>> {
    let Some(key) = read(state, STEAM_OWNED_API_KEY, "Steam Web API")? else {
        return Ok(None);
    };
    let Some(id) = read(state, STEAM_OWNED_STEAM_ID, "Steam Web API")? else {
        return Ok(None);
    };
    Ok(Some((key, id)))
}

pub fn set_steam_owned_credentials(state: &AppState, key: &str, steam_id: &str) -> Result<()> {
    let key = validate_steam_api_key(key)?;
    let id = validate_steam_id(steam_id)?;
    let seal_key = |key: &str| {
        crate::platform::protect(key.as_bytes()).map_err(|_| {
            anyhow!("Windows secure storage is unavailable; the Steam Web API key was not saved.")
        })
    };
    let sealed_key = key.as_deref().map(seal_key).transpose()?;
    let sealed_id = id
        .as_deref()
        .map(|id| {
            crate::platform::protect(id.as_bytes()).map_err(|_| {
                anyhow!("Windows secure storage is unavailable; the SteamID64 was not saved.")
            })
        })
        .transpose()?;
    let previous_id = if id.is_some() {
        get_steam_owned_steam_id(state).ok().flatten()
    } else {
        None
    };
    if sealed_key.is_none() && sealed_id.is_none() {
        return Ok(());
    }
    let account_changed = id.is_some() && previous_id != id;
    let conn = state.db.lock();
    crate::achievements::credentials_changed(&state.achievements, &conn, account_changed)?;
    if let Some(sealed) = sealed_key {
        db::write_secret(&conn, STEAM_OWNED_API_KEY, &sealed)?;
    }
    if let Some(sealed) = sealed_id {
        db::write_secret(&conn, STEAM_OWNED_STEAM_ID, &sealed)?;
    }
    Ok(())
}

pub fn validate_retro_username(raw: &str) -> Result<Option<String>> {
    if raw.len() > 1024 {
        bail!("The RetroAchievements username is too long.");
    }
    let name = raw.trim();
    if name.is_empty() {
        return Ok(None);
    }
    if name.len() > 64
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        bail!("The RetroAchievements username may only use letters, digits, _ and -, up to 64.");
    }
    Ok(Some(name.to_string()))
}

pub fn validate_retro_key(raw: &str) -> Result<Option<String>> {
    if raw.len() > 1024 {
        bail!("The RetroAchievements Web API key is too long.");
    }
    let key = raw.trim();
    if key.is_empty() {
        return Ok(None);
    }
    if key.len() > 128 || !key.bytes().all(|b| (0x21..=0x7e).contains(&b)) {
        bail!("The RetroAchievements Web API key must be up to 128 letters, digits or symbols without spaces.");
    }
    Ok(Some(key.to_string()))
}

fn unseal(conn: &rusqlite::Connection, name: &str) -> Result<Option<String>> {
    let Some(sealed) = db::read_secret(conn, name)? else {
        return Ok(None);
    };
    let plain = crate::platform::unprotect(&sealed).map_err(|_| {
        anyhow!("Windows secure storage is unavailable; RetroAchievements credentials cannot be decrypted.")
    })?;
    String::from_utf8(plain).map(Some).map_err(|_| {
        anyhow!("The stored RetroAchievements credentials are unreadable; enter them again.")
    })
}

fn seal(value: &str) -> Result<Vec<u8>> {
    crate::platform::protect(value.as_bytes()).map_err(|_| {
        anyhow!("Windows secure storage is unavailable; the RetroAchievements credentials were not saved.")
    })
}

pub fn has_retro_key(conn: &rusqlite::Connection) -> Result<bool> {
    Ok(db::read_secret(conn, RETRO_API_KEY)?.is_some())
}

pub fn retro_username(conn: &rusqlite::Connection) -> Result<Option<String>> {
    unseal(conn, RETRO_USERNAME)
}

pub fn retro_credentials(
    conn: &rusqlite::Connection,
) -> Result<crate::achievements::retro_sync::RetroCredentials> {
    Ok(crate::achievements::retro_sync::RetroCredentials {
        username: unseal(conn, RETRO_USERNAME)?,
        key: unseal(conn, RETRO_API_KEY)?,
    })
}

pub fn save_retro_credentials(
    conn: &rusqlite::Connection,
    state: &crate::achievements::retro_sync::RetroState,
    username: &str,
    key: &str,
) -> Result<bool> {
    let name = validate_retro_username(username)?
        .ok_or_else(|| anyhow!("Enter your RetroAchievements username."))?;
    let key = validate_retro_key(key)?;
    if key.is_none() && !has_retro_key(conn)? {
        bail!("Enter your RetroAchievements Web API key.");
    }
    let sealed_name = seal(&name)?;
    let sealed_key = key.as_deref().map(seal).transpose()?;
    let previous = retro_username(conn).ok().flatten();
    let changed = previous.map(|p| p.to_ascii_lowercase()) != Some(name.to_ascii_lowercase());
    let tx = conn.unchecked_transaction()?;
    if changed {
        crate::achievements::retro_db::clear_account_data(&tx)?;
    }
    db::write_secret(&tx, RETRO_USERNAME, &sealed_name)?;
    if let Some(sealed) = sealed_key {
        db::write_secret(&tx, RETRO_API_KEY, &sealed)?;
    }
    let tag = crate::achievements::retro_db::account_tag(
        crate::achievements::Provider::RetroAchievements,
        &name,
    );
    crate::achievements::retro_db::set_state(&tx, "account", Some(&tag))?;
    tx.commit()?;
    if changed {
        state.account_changed();
    } else {
        state.forget_failures();
    }
    Ok(changed)
}

pub fn clear_retro_credentials(
    conn: &rusqlite::Connection,
    state: &crate::achievements::retro_sync::RetroState,
) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    crate::achievements::retro_db::clear_account_data(&tx)?;
    db::delete_secret(&tx, RETRO_USERNAME)?;
    db::delete_secret(&tx, RETRO_API_KEY)?;
    crate::achievements::retro_db::set_state(&tx, "account", None)?;
    crate::achievements::retro_db::set_last_check(&tx, None)?;
    tx.commit()?;
    state.account_changed();
    Ok(())
}

pub fn clear_steam_owned_credentials(state: &AppState) -> Result<()> {
    let conn = state.db.lock();
    crate::achievements::credentials_changed(&state.achievements, &conn, true)?;
    db::delete_secret(&conn, STEAM_OWNED_API_KEY)?;
    db::delete_secret(&conn, STEAM_OWNED_STEAM_ID)
}

#[cfg(test)]
#[path = "secrets.tests.rs"]
mod tests;
