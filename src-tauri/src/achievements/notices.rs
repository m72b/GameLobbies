// Unlock notices: newly confirmed unlocks, announced once each and at most a few per refresh.

use super::retro_db;
use super::{Definition, Origin, Provider, Unlock};
use anyhow::Result;
use rusqlite::Connection;
use serde::Serialize;
use std::collections::HashSet;

pub const MAX_PER_REFRESH: usize = 10;
pub const RECENT_MS: i64 = 24 * 3_600_000;

#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub id: String,
    pub name: String,
    pub icon: Option<String>,
    pub points: Option<u32>,
    pub hardcore: bool,
    pub at: Option<i64>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UnlockNotice {
    pub provider: Provider,
    pub game_id: Option<String>,
    pub game_title: String,
    pub id: String,
    pub name: String,
    pub icon: Option<String>,
    pub points: Option<u32>,
    pub hardcore: bool,
    pub unlocked_at: Option<i64>,
}

pub fn enabled(conn: &Connection) -> bool {
    crate::db::get_settings(conn).is_ok_and(|s| s.achievement_notifications)
}

#[allow(clippy::too_many_arguments)]
pub fn announce(
    conn: &Connection,
    provider: Provider,
    account: &str,
    external_id: &str,
    game_id: Option<&str>,
    game_title: &str,
    candidates: Vec<Candidate>,
    now: i64,
) -> Result<Vec<UnlockNotice>> {
    if candidates.is_empty() {
        return Ok(Vec::new());
    }
    let show = enabled(conn);
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for c in candidates {
        if !seen.insert((c.id.clone(), c.hardcore))
            || retro_db::announced(conn, provider, account, external_id, &c.id, c.hardcore)?
        {
            continue;
        }
        retro_db::mark_announced(conn, provider, account, external_id, &c.id, c.hardcore, now)?;
        let recent = c.at.is_none_or(|at| now.saturating_sub(at) <= RECENT_MS);
        if show && recent && out.len() < MAX_PER_REFRESH {
            out.push(UnlockNotice {
                provider,
                game_id: game_id.map(str::to_string),
                game_title: game_title.to_string(),
                id: c.id,
                name: c.name,
                icon: c.icon,
                points: c.points,
                hardcore: c.hardcore,
                unlocked_at: c.at,
            });
        }
    }
    Ok(out)
}

pub fn steam_candidates(
    prev: Option<&Vec<Unlock>>,
    prev_origin: Option<Origin>,
    origin: Origin,
    next: &[Unlock],
    definitions: &[Definition],
) -> Vec<Candidate> {
    if origin == Origin::OtherAccount || prev_origin == Some(Origin::OtherAccount) {
        return Vec::new();
    }
    let Some(prev) = prev else {
        return Vec::new();
    };
    let before: HashSet<&str> = prev.iter().map(|u| u.id.as_str()).collect();
    next.iter()
        .filter(|u| !before.contains(u.id.as_str()))
        .filter_map(|u| {
            let def = definitions.iter().find(|d| d.id == u.id)?;
            Some(Candidate {
                id: u.id.clone(),
                name: def.name.clone(),
                icon: def.icon.clone(),
                points: None,
                hardcore: false,
                at: u.at,
            })
        })
        .collect()
}

#[cfg(test)]
#[path = "notices.tests.rs"]
mod tests;
