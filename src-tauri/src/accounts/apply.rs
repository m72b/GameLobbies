// Applies a store's list of owned games to the library, behind the mass-removal guard (shared with
// the Steam owned-games import).
// Only adds games the library has nothing for (same id, same store route id, or same store and
// title); titles, covers, notes and routes of existing games are never changed. Only games this
// import created can be removed again, after a complete list.

use super::http::FetchError;
use super::{AccountStore, SyncStatus};
use crate::db;
use crate::types::{Game, GameRoute};
use anyhow::Result;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};

pub const MASS_REMOVAL_MIN: usize = 20;
pub const PENDING_MIN_AGE_MS: i64 = 6 * 60 * 60 * 1000;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct RemovalPlan {
    pub to_drop: HashSet<String>,
    pub held: HashSet<String>,
    pub pending_since: i64,
}

pub fn plan_removal(
    previous: &HashSet<String>,
    gone: &HashSet<String>,
    was_pending: &HashSet<String>,
    pending_since: i64,
    now: i64,
) -> RemovalPlan {
    let suspicious = previous.len() >= MASS_REMOVAL_MIN && gone.len() * 2 > previous.len();
    let (to_drop, held): (HashSet<String>, HashSet<String>) = if suspicious {
        let agreed: HashSet<String> = gone.intersection(was_pending).cloned().collect();
        let old_enough = !was_pending.is_empty()
            && pending_since > 0
            && now >= pending_since
            && now - pending_since >= PENDING_MIN_AGE_MS;
        if old_enough && agreed.len() * 10 >= was_pending.len() * 9 {
            let held = gone.difference(&agreed).cloned().collect();
            (agreed, held)
        } else {
            (HashSet::new(), gone.clone())
        }
    } else {
        (gone.clone(), HashSet::new())
    };
    let pending_since = if held.is_empty() {
        0
    } else if !was_pending.is_empty() && pending_since > 0 && held == *was_pending {
        pending_since
    } else {
        now
    };
    RemovalPlan {
        to_drop,
        held,
        pending_since,
    }
}

pub const REFRESH_AFTER_MS: i64 = 6 * 60 * 60 * 1000;
pub const RETRY_AFTER_MS: i64 = 30 * 60 * 1000;
pub const MAX_BACKOFF_MS: i64 = 60 * 60 * 1000;

#[derive(Debug, Clone, PartialEq)]
pub struct OwnedGame {
    pub store_id: String,
    pub title: String,
    pub launch: Option<String>,
    pub playtime_seconds: Option<i64>,
    pub last_played_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct FetchOutcome {
    pub games: Vec<OwnedGame>,
    pub owned_ids: HashSet<String>,
    pub complete: bool,
    pub playtime_checked: HashSet<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SyncState {
    #[serde(default)]
    pub ids: Vec<String>,
    #[serde(default)]
    pub pending_gone: Vec<String>,
    #[serde(default)]
    pub pending_since: i64,
    #[serde(default)]
    pub attempted_at: i64,
    #[serde(default)]
    pub next_at: i64,
    #[serde(default)]
    pub failures: u32,
    #[serde(default)]
    pub status: Option<SyncStatus>,
}

pub fn is_due(sync: &SyncState, now: i64) -> bool {
    if sync.attempted_at <= 0 || sync.attempted_at > now {
        return true;
    }
    if sync.status.as_ref().is_some_and(|s| s.needs_sign_in) {
        return false;
    }
    now >= sync.next_at
}

pub fn game_id(store: AccountStore, store_id: &str) -> String {
    format!("{}:{store_id}", store.id())
}

pub fn route_source(store: AccountStore) -> String {
    format!("{}-account", store.id())
}

fn account_game(store: AccountStore, game: &OwnedGame) -> Game {
    crate::importers::single_route_game(
        game_id(store, &game.store_id),
        game.title.clone(),
        store.name(),
        None,
        GameRoute {
            source_id: route_source(store),
            store: store.name().into(),
            app_id: Some(game.store_id.clone()),
            launch_target: game.launch.clone().unwrap_or_else(|| {
                format!(
                    "{}{}:{}",
                    crate::launch::OWNED_ONLY_PREFIX,
                    store.id(),
                    game.store_id
                )
            }),
            owned: Some(true),
            installed: Some(false),
            ..Default::default()
        },
    )
}

fn plural(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

pub fn apply_account(
    conn: &mut Connection,
    store: AccountStore,
    outcome: &Result<FetchOutcome, FetchError>,
    now: i64,
    retry_after_s: Option<u64>,
) -> Result<SyncStatus> {
    let mut account = super::load_account(conn, store)?;
    let mut sync = account.sync.take().unwrap_or_default();
    sync.attempted_at = now;
    let name = store.name();
    let empty = Err(FetchError::Invalid("the store returned no games."));
    let outcome = match outcome {
        Ok(list) if list.complete && list.owned_ids.is_empty() && !sync.ids.is_empty() => &empty,
        other => other,
    };
    let status = match outcome {
        Ok(list) => {
            let source = route_source(store);
            let previous: HashSet<String> = sync.ids.iter().cloned().collect();
            let games = db::all_games(conn)?;
            let ids_present: HashSet<&str> = games.iter().map(|g| g.id.as_str()).collect();
            let same_store_ids: HashSet<&str> = games
                .iter()
                .flat_map(|g| g.routes.iter())
                .filter(|r| r.store == name && r.source_id != source)
                .filter_map(|r| r.app_id.as_deref())
                .collect();
            let same_store_titles: HashSet<String> = games
                .iter()
                .filter(|g| g.store == name)
                .filter(|g| !g.routes.iter().all(|r| r.source_id == source))
                .map(|g| crate::catalog::title_key(&g.title))
                .collect();
            let blocked = crate::blocked::Blocks::load(conn)?;
            let mut created: BTreeSet<String> = BTreeSet::new();
            let mut new_games = Vec::new();
            for game in &list.games {
                let id = game_id(store, &game.store_id);
                let ours = previous.contains(&game.store_id);
                let new_game = account_game(store, game);
                if ids_present.contains(id.as_str())
                    || same_store_ids.contains(game.store_id.as_str())
                    || (!ours
                        && same_store_titles.contains(&crate::catalog::title_key(&game.title)))
                    || new_game
                        .routes
                        .iter()
                        .any(|r| blocked.covers(&game.title, r))
                    || !created.insert(game.store_id.clone())
                {
                    continue;
                }
                new_games.push(new_game);
            }
            db::upsert_imported_games(conn, &new_games)?;
            if let Some(playtime_source) = playtime_source(store) {
                let by_id: HashMap<&str, i64> = list
                    .games
                    .iter()
                    .map(|g| (g.store_id.as_str(), g.playtime_seconds.unwrap_or(0)))
                    .collect();
                let checked: HashMap<String, i64> = list
                    .playtime_checked
                    .iter()
                    .map(|id| (id.clone(), by_id.get(id.as_str()).copied().unwrap_or(0)))
                    .collect();
                crate::stats::merge_store_playtime(conn, playtime_source, &checked, now)?;
                if list.complete {
                    crate::stats::prune_store_playtime(conn, playtime_source, &list.owned_ids)?;
                }
            }
            // Sony's list of played games may be cut off without saying so, so a missing PlayStation
            // game proves nothing. Signing out or turning the store off removes them.
            let may_remove = list.complete && store != AccountStore::Playstation;
            let gone: HashSet<String> = if may_remove {
                previous
                    .iter()
                    .filter(|id| !list.owned_ids.contains(*id))
                    .cloned()
                    .collect()
            } else {
                HashSet::new()
            };
            let was_pending: HashSet<String> = sync.pending_gone.iter().cloned().collect();
            let plan = if may_remove {
                plan_removal(&previous, &gone, &was_pending, sync.pending_since, now)
            } else {
                RemovalPlan {
                    held: was_pending.clone(),
                    pending_since: sync.pending_since,
                    ..Default::default()
                }
            };
            db::drop_owned(conn, &source, &plan.to_drop)?;
            let mut ids: BTreeSet<String> = previous
                .iter()
                .filter(|id| !plan.to_drop.contains(*id))
                .cloned()
                .collect();
            ids.extend(created.iter().cloned());
            sync.ids = ids.into_iter().collect();
            sync.pending_since = plan.pending_since;
            let mut pending: Vec<String> = plan.held.iter().cloned().collect();
            pending.sort();
            sync.pending_gone = pending;
            sync.failures = 0;
            sync.next_at = now + REFRESH_AFTER_MS;
            let message = if !plan.held.is_empty() && plan.to_drop.is_empty() && may_remove {
                format!("{name} returned far fewer games than before; nothing was removed. It will be checked again later.")
            } else {
                format!(
                    "{} on {name} · {} added{}",
                    plural(
                        list.owned_ids.len(),
                        if store == AccountStore::Playstation {
                            "game"
                        } else {
                            "owned game"
                        }
                    ),
                    created.len(),
                    if list.complete {
                        ""
                    } else {
                        " · the list was incomplete, nothing was removed"
                    }
                )
            };
            SyncStatus {
                ok: true,
                message,
                checked_at: now,
                needs_sign_in: false,
            }
        }
        Err(e) => {
            sync.failures = sync.failures.saturating_add(1);
            let wait = match e {
                FetchError::RateLimited => retry_after_s
                    .map(|s| (s as i64).saturating_mul(1000))
                    .unwrap_or_else(|| RETRY_AFTER_MS.saturating_mul(1 << sync.failures.min(4)))
                    .min(MAX_BACKOFF_MS),
                _ => RETRY_AFTER_MS,
            };
            sync.next_at = now + wait;
            let needs_sign_in = *e == FetchError::Rejected;
            SyncStatus {
                ok: false,
                message: if needs_sign_in {
                    format!("{name} did not accept the saved sign-in (it may have expired). Sign in again.")
                } else {
                    e.message_for(name)
                },
                checked_at: now,
                needs_sign_in,
            }
        }
    };
    sync.status = Some(status.clone());
    account.sync = Some(sync);
    super::save_account(conn, store, &account)?;
    Ok(status)
}

fn playtime_source(store: AccountStore) -> Option<&'static str> {
    (store == AccountStore::Gog).then_some(crate::stats::GOG)
}

pub fn undo_account(conn: &mut Connection, store: AccountStore) -> Result<usize> {
    let mut account = super::load_account(conn, store)?;
    let ids: HashSet<String> = account
        .sync
        .take()
        .map(|s| s.ids.into_iter().collect())
        .unwrap_or_default();
    let deleted = db::drop_owned(conn, &route_source(store), &ids)?;
    if let Some(source) = playtime_source(store) {
        crate::stats::clear_store_playtime(conn, source)?;
    }
    super::save_account(conn, store, &account)?;
    Ok(deleted)
}

pub fn sign_out(conn: &mut Connection, store: AccountStore) -> Result<usize> {
    let deleted = undo_account(conn, store)?;
    super::session::delete(conn, store)?;
    super::forget_mode(conn, store)?;
    Ok(deleted)
}

#[cfg(test)]
#[path = "apply.tests.rs"]
mod tests;
