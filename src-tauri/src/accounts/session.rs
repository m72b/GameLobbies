// A store account's session, sealed with DPAPI (current Windows user) in the `secrets` table as
// `account-<store>-session-dpapi`. Only Rust reads it; the renderer learns whether one exists,
// the diagnostics report says yes/no, backups never contain it, and `Debug` shows no value.

use super::cookies::{CookieJar, StoredCookie};
use super::AccountStore;
use crate::db;
use anyhow::{anyhow, bail, Result};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

const MAX_USER_AGENT: usize = 512;

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Session {
    #[serde(rename_all = "camelCase")]
    Cookies {
        cookies: Vec<StoredCookie>,
        user_agent: String,
        #[serde(default)]
        account: Option<String>,
        saved_at: i64,
    },
    #[serde(rename_all = "camelCase")]
    Tokens {
        access: String,
        refresh: String,
        expires_at: i64,
        user_id: String,
        #[serde(default)]
        account: Option<String>,
        saved_at: i64,
    },
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cookies { cookies, .. } => {
                write!(
                    f,
                    "Session::Cookies({} cookies, values hidden)",
                    cookies.len()
                )
            }
            Self::Tokens { user_id, .. } => {
                write!(f, "Session::Tokens(user {user_id}, values hidden)")
            }
        }
    }
}

impl Session {
    pub fn cookies(
        jar: &CookieJar,
        user_agent: &str,
        account: Option<String>,
        saved_at: i64,
    ) -> Self {
        Self::Cookies {
            cookies: jar.cookies().to_vec(),
            user_agent: clean_user_agent(user_agent),
            account,
            saved_at,
        }
    }

    pub fn tokens(tokens: &super::gog::Tokens, account: Option<String>, saved_at: i64) -> Self {
        Self::Tokens {
            access: tokens.access.clone(),
            refresh: tokens.refresh.clone(),
            expires_at: tokens.expires_at,
            user_id: tokens.user_id.clone(),
            account,
            saved_at,
        }
    }

    pub fn jar(&self, allowed: &'static [&'static str]) -> (CookieJar, String) {
        match self {
            Self::Cookies {
                cookies,
                user_agent,
                ..
            } => (
                CookieJar::new(allowed, cookies.clone()),
                clean_user_agent(user_agent),
            ),
            Self::Tokens { .. } => (CookieJar::default(), clean_user_agent("")),
        }
    }

    #[cfg(test)]
    pub fn account(&self) -> Option<&str> {
        match self {
            Self::Cookies { account, .. } | Self::Tokens { account, .. } => account.as_deref(),
        }
    }
}

pub fn clean_user_agent(raw: &str) -> String {
    let ok = !raw.trim().is_empty()
        && raw.len() <= MAX_USER_AGENT
        && raw.bytes().all(|b| (0x20..0x7f).contains(&b));
    if ok {
        raw.trim().to_string()
    } else {
        concat!("GameLobbies/", env!("CARGO_PKG_VERSION")).to_string()
    }
}

pub fn secret_name(store: AccountStore) -> String {
    format!("account-{}-session-dpapi", store.id())
}

pub fn exists(conn: &Connection, store: AccountStore) -> Result<bool> {
    Ok(db::read_secret(conn, &secret_name(store))?.is_some())
}

pub fn save(conn: &Connection, store: AccountStore, session: &Session) -> Result<()> {
    let plain = serde_json::to_vec(session)?;
    let sealed = crate::platform::protect(&plain).map_err(|_| {
        anyhow!(
            "Windows secure storage is unavailable; the {} sign-in was not saved.",
            store.name()
        )
    })?;
    db::write_secret(conn, &secret_name(store), &sealed)
}

pub fn load(conn: &Connection, store: AccountStore) -> Result<Option<Session>> {
    let Some(sealed) = db::read_secret(conn, &secret_name(store))? else {
        return Ok(None);
    };
    let plain = crate::platform::unprotect(&sealed).map_err(|_| {
        anyhow!(
            "Windows secure storage is unavailable; the {} sign-in can't be read.",
            store.name()
        )
    })?;
    match serde_json::from_slice(&plain) {
        Ok(session) => Ok(Some(session)),
        Err(_) => bail!(
            "The saved {} sign-in is unreadable; sign in again.",
            store.name()
        ),
    }
}

pub fn delete(conn: &Connection, store: AccountStore) -> Result<()> {
    db::delete_secret(conn, &secret_name(store))
}

#[cfg(test)]
#[path = "session.tests.rs"]
mod tests;
