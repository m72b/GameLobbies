// The achievements dashboard: every provider's games (Steam, RetroAchievements, GOG) and recent
// unlocks, from local caches.

use super::retro::{self, RetroUnlock};
use super::retro_db;
use super::retro_sync::OVERVIEW_SCOPE;
use super::{
    completion, load_cache, source_for, AchievementsState, Origin, Problem, ProblemKind, Provider,
    RetroFlags,
};
use crate::db;
use anyhow::Result;
use rusqlite::Connection;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};

pub const RECENT_WINDOW_MS: i64 = 30 * 24 * 3_600_000;
pub const MAX_RECENT: usize = 100;

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum GameState {
    NotStarted,
    InProgress,
    Completed,
    Unknown,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GamePoints {
    pub earned: u32,
    pub total: u32,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DashboardGame {
    pub provider: Provider,
    pub external_id: String,
    pub game_id: Option<String>,
    pub title: String,
    pub console_name: Option<String>,
    pub icon: Option<String>,
    pub cover: Option<String>,
    pub unlocked: usize,
    pub hardcore: Option<usize>,
    pub total: usize,
    pub percent: u32,
    pub points: Option<GamePoints>,
    pub last_unlock_at: Option<i64>,
    pub state: GameState,
    pub url: Option<String>,
    pub other_account: bool,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DashboardUnlock {
    pub provider: Provider,
    pub external_id: String,
    pub game_id: Option<String>,
    pub game_title: String,
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub icon: Option<String>,
    pub points: Option<u32>,
    pub hardcore: bool,
    pub unlocked_at: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProviderState {
    pub provider: Provider,
    pub ready: bool,
    pub problem: Option<Problem>,
    pub updated_at: Option<i64>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AchievementsDashboard {
    pub games: Vec<DashboardGame>,
    pub recent: Vec<DashboardUnlock>,
    pub providers: Vec<ProviderState>,
    pub refreshing: bool,
}

pub fn state_of(known: bool, unlocked: usize, total: usize) -> GameState {
    if !known {
        GameState::Unknown
    } else if unlocked == 0 {
        GameState::NotStarted
    } else if total > 0 && unlocked >= total {
        GameState::Completed
    } else {
        GameState::InProgress
    }
}

/// The games of a store provider (Steam or GOG) whose list is cached, and their recent unlocks.
fn store_part(
    conn: &Connection,
    provider: Provider,
    now: i64,
    games: &mut Vec<DashboardGame>,
    recent: &mut Vec<DashboardUnlock>,
) -> Result<Option<i64>> {
    let mut seen = HashSet::new();
    let mut updated: Option<i64> = None;
    for game in db::all_games(conn)? {
        let Some(source) = source_for(conn, &game, provider)? else {
            continue;
        };
        if !seen.insert(source.external_id.clone()) {
            continue;
        }
        let cache = load_cache(conn, provider, &source.external_id)?;
        let Some(definitions) = cache.definitions.as_ref().filter(|d| !d.is_empty()) else {
            continue;
        };
        if cache.progress.is_some() && cache.progress_at > 0 {
            updated = Some(updated.map_or(cache.progress_at, |u| u.max(cache.progress_at)));
        }
        let ids: HashSet<&str> = definitions.iter().map(|d| d.id.as_str()).collect();
        let unlocks: Vec<_> = cache
            .progress
            .iter()
            .flatten()
            .filter(|u| ids.contains(u.id.as_str()))
            .collect();
        let unlocked = unlocks.len();
        let total = definitions.len();
        let last = unlocks.iter().filter_map(|u| u.at).max();
        games.push(DashboardGame {
            provider,
            external_id: source.external_id.clone(),
            game_id: Some(game.id.clone()),
            title: game.title.clone(),
            console_name: None,
            icon: None,
            cover: game.cover.clone().or_else(|| game.default_cover.clone()),
            unlocked,
            hardcore: None,
            total,
            percent: completion(unlocked, total),
            points: None,
            last_unlock_at: last,
            state: state_of(cache.progress.is_some(), unlocked, total),
            url: None,
            other_account: cache.origin == Some(Origin::OtherAccount),
        });
        if cache.origin == Some(Origin::OtherAccount) {
            continue;
        }
        for u in unlocks {
            let Some(at) = u.at.filter(|at| now - at <= RECENT_WINDOW_MS) else {
                continue;
            };
            let Some(def) = definitions.iter().find(|d| d.id == u.id) else {
                continue;
            };
            recent.push(DashboardUnlock {
                provider,
                external_id: source.external_id.clone(),
                game_id: Some(game.id.clone()),
                game_title: game.title.clone(),
                id: def.id.clone(),
                name: def.name.clone(),
                description: def.description.clone(),
                icon: def.icon.clone(),
                points: None,
                hardcore: false,
                unlocked_at: at,
            });
        }
    }
    Ok(updated)
}

fn earned(defs: &[retro::RetroDefinition], unlocks: &[RetroUnlock]) -> u32 {
    let ids: HashSet<&str> = unlocks.iter().map(|u| u.id.as_str()).collect();
    defs.iter()
        .filter(|d| ids.contains(d.id.as_str()))
        .map(|d| d.points)
        .fold(0u32, u32::saturating_add)
}

fn retro_part(
    conn: &Connection,
    now: i64,
    games: &mut Vec<DashboardGame>,
    recent: &mut Vec<DashboardUnlock>,
) -> Result<Option<i64>> {
    let account = retro_db::account(conn)?;
    let overview = match &account {
        Some(a) => retro_db::load_overview(conn, a)?,
        None => None,
    };
    let library: Vec<(String, u32)> = retro_db::matched_games(conn)?;
    let mut owner: HashMap<u32, crate::types::Game> = HashMap::new();
    for (game_id, retro_id) in &library {
        if owner.contains_key(retro_id) {
            continue;
        }
        if let Some(game) = db::get_game(conn, game_id)? {
            owner.insert(*retro_id, game);
        }
    }
    let mut entries: BTreeMap<u32, (DashboardGame, i64)> = BTreeMap::new();
    for (retro_id, game) in &owner {
        let cache = retro_db::load_cache(conn, *retro_id)?;
        let listed = retro_db::listed_game(conn, *retro_id)?;
        let progress = cache.progress_for(account.as_deref());
        let defs = cache.definitions.clone().unwrap_or_default();
        if cache.definitions.is_some() && defs.is_empty() {
            continue;
        }
        let total = if cache.definitions.is_some() {
            defs.len()
        } else {
            listed.as_ref().map_or(0, |g| g.achievements as usize)
        };
        let unlocks: Vec<RetroUnlock> = progress.cloned().unwrap_or_default();
        let ids: HashSet<&str> = defs.iter().map(|d| d.id.as_str()).collect();
        let counted: Vec<&RetroUnlock> = unlocks
            .iter()
            .filter(|u| ids.contains(u.id.as_str()))
            .collect();
        let unlocked = counted.len();
        let hard = counted.iter().filter(|u| u.hardcore).count();
        let meta = cache.meta.clone();
        let entry = DashboardGame {
            provider: Provider::RetroAchievements,
            external_id: retro_id.to_string(),
            game_id: Some(game.id.clone()),
            title: meta
                .as_ref()
                .map(|m| m.title.clone())
                .or_else(|| listed.as_ref().map(|g| g.title.clone()))
                .unwrap_or_else(|| game.title.clone()),
            console_name: meta
                .as_ref()
                .and_then(|m| m.console_name.clone())
                .or_else(|| {
                    listed
                        .as_ref()
                        .map(|g| g.console_name.clone())
                        .filter(|c| !c.is_empty())
                }),
            icon: meta
                .as_ref()
                .and_then(|m| m.icon.as_deref())
                .and_then(retro::image_url)
                .or_else(|| listed.as_ref().and_then(|g| g.icon.clone())),
            cover: game.cover.clone().or_else(|| game.default_cover.clone()),
            unlocked,
            hardcore: progress.map(|_| hard),
            total,
            percent: completion(unlocked, total),
            points: cache.definitions.as_ref().map(|d| GamePoints {
                earned: earned(d, &unlocks),
                total: d.iter().map(|x| x.points).fold(0u32, u32::saturating_add),
            }),
            last_unlock_at: counted.iter().filter_map(|u| u.hardcore_at.or(u.at)).max(),
            state: state_of(
                progress.is_some() && cache.definitions.is_some(),
                unlocked,
                total,
            ),
            url: Some(retro::game_url(*retro_id)),
            other_account: false,
        };
        let checked = if progress.is_some() {
            cache.progress_at
        } else {
            0
        };
        entries.insert(*retro_id, (entry, checked));
        if let Some(progress) = progress {
            for u in progress {
                let at = u.hardcore_at.or(u.at);
                let Some(at) = at.filter(|at| now - at <= RECENT_WINDOW_MS) else {
                    continue;
                };
                let Some(def) = defs.iter().find(|d| d.id == u.id) else {
                    continue;
                };
                recent.push(DashboardUnlock {
                    provider: Provider::RetroAchievements,
                    external_id: retro_id.to_string(),
                    game_id: Some(game.id.clone()),
                    game_title: game.title.clone(),
                    id: def.id.clone(),
                    name: def.name.clone(),
                    description: def.description.clone(),
                    icon: def
                        .badge
                        .as_deref()
                        .and_then(|b| retro::badge_url(b, false)),
                    points: Some(def.points),
                    hardcore: u.hardcore,
                    unlocked_at: at,
                });
            }
        }
    }
    let fetched_at = overview.as_ref().map(|o| o.fetched_at);
    if let Some(overview) = &overview {
        for g in &overview.games {
            if g.max_possible == 0 {
                continue;
            }
            let owner_game = owner.get(&g.game_id);
            let slot = entries.entry(g.game_id).or_insert_with(|| {
                (
                    DashboardGame {
                        provider: Provider::RetroAchievements,
                        external_id: g.game_id.to_string(),
                        game_id: owner_game.map(|x| x.id.clone()),
                        title: g.title.clone(),
                        console_name: g.console_name.clone(),
                        icon: g.icon.as_deref().and_then(retro::image_url),
                        cover: owner_game
                            .and_then(|x| x.cover.clone().or_else(|| x.default_cover.clone())),
                        unlocked: 0,
                        hardcore: None,
                        total: 0,
                        percent: 0,
                        points: None,
                        last_unlock_at: None,
                        state: GameState::Unknown,
                        url: Some(retro::game_url(g.game_id)),
                        other_account: false,
                    },
                    0,
                )
            });
            if slot.1 >= overview.fetched_at && slot.0.state != GameState::Unknown {
                continue;
            }
            let entry = &mut slot.0;
            let total = g.max_possible as usize;
            let unlocked = (g.awarded as usize).min(total);
            entry.total = total;
            entry.unlocked = unlocked;
            entry.hardcore = Some((g.awarded_hardcore as usize).min(total));
            entry.percent = completion(unlocked, total);
            entry.last_unlock_at = g.last_award_at.or(entry.last_unlock_at);
            entry.state = state_of(true, unlocked, total);
        }
        for r in &overview.recent {
            if now - r.at > RECENT_WINDOW_MS {
                continue;
            }
            let owner_game = owner.get(&r.game_id);
            recent.push(DashboardUnlock {
                provider: Provider::RetroAchievements,
                external_id: r.game_id.to_string(),
                game_id: owner_game.map(|g| g.id.clone()),
                game_title: owner_game.map_or_else(|| r.game_title.clone(), |g| g.title.clone()),
                id: r.achievement_id.clone(),
                name: r.title.clone(),
                description: r.description.clone(),
                icon: r.badge.as_deref().and_then(|b| retro::badge_url(b, false)),
                points: Some(r.points),
                hardcore: r.hardcore,
                unlocked_at: r.at,
            });
        }
    }
    games.extend(entries.into_values().map(|(g, _)| g));
    Ok(fetched_at)
}

pub fn build(
    conn: &Connection,
    state: &AchievementsState,
    (steam_key, steam_id): (bool, bool),
    flags: RetroFlags,
    now: i64,
) -> Result<AchievementsDashboard> {
    let mut games = Vec::new();
    let mut recent = Vec::new();
    let steam_updated = store_part(conn, Provider::Steam, now, &mut games, &mut recent)?;
    let retro_updated = retro_part(conn, now, &mut games, &mut recent)?;
    let gog_updated = store_part(conn, Provider::Gog, now, &mut games, &mut recent)?;
    let gog_ready = crate::accounts::stores::gog_ready(conn)?;
    // GOG is listed once it is signed in or the library has a GOG game, so a library without GOG
    // gets no note about it.
    let gog_listed = gog_ready
        || db::all_games(conn)?
            .iter()
            .any(|g| super::gog::product_id(g).is_some());
    games.sort_by(|a, b| {
        b.last_unlock_at
            .cmp(&a.last_unlock_at)
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
            .then_with(|| a.external_id.cmp(&b.external_id))
    });
    let mut seen = HashSet::new();
    recent.sort_by(|a, b| {
        b.unlocked_at
            .cmp(&a.unlocked_at)
            .then_with(|| b.hardcore.cmp(&a.hardcore))
    });
    recent.retain(|u| seen.insert((u.provider, u.external_id.clone(), u.id.clone())));
    recent.truncate(MAX_RECENT);
    let steam_problem = if !steam_key {
        Some(ProblemKind::MissingKey)
    } else if !steam_id {
        Some(ProblemKind::MissingSteamId)
    } else {
        None
    };
    let retro_problem = if !flags.enabled {
        Some(ProblemKind::Disabled)
    } else if !flags.key_set {
        Some(ProblemKind::MissingKey)
    } else if !flags.user_set {
        Some(ProblemKind::MissingUser)
    } else {
        state.retro.problem(OVERVIEW_SCOPE, now)
    };
    let mut providers = vec![
        ProviderState {
            provider: Provider::Steam,
            ready: steam_key && steam_id,
            problem: steam_problem.map(|k| Problem::for_provider(Provider::Steam, k)),
            updated_at: steam_updated,
        },
        ProviderState {
            provider: Provider::RetroAchievements,
            ready: flags.enabled && flags.key_set && flags.user_set,
            problem: retro_problem.map(|k| Problem::for_provider(Provider::RetroAchievements, k)),
            updated_at: retro_updated,
        },
    ];
    if gog_listed {
        // Last, after the two the overview was first written for.
        providers.push(ProviderState {
            provider: Provider::Gog,
            ready: gog_ready,
            problem: (!gog_ready)
                .then(|| Problem::for_provider(Provider::Gog, ProblemKind::MissingSignIn)),
            updated_at: gog_updated,
        });
    }
    Ok(AchievementsDashboard {
        games,
        recent,
        providers,
        refreshing: false,
    })
}

#[cfg(test)]
#[path = "dashboard.tests.rs"]
mod tests;
