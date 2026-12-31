// Launches waiting for an "open first" custom launcher to open. A pending launch is one-shot
// (taken by the first Continue), short-lived (`PENDING_LIFETIME`) and one per game. The renderer
// only confirms the pending id; Continue re-reads and re-checks the route and fails when the
// route, program or start mode changed.

use crate::launchers::{CustomLauncher, StartMode};
use crate::types::{Game, GameRoute};
use anyhow::{bail, Result};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const PENDING_LIFETIME: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, Clone, PartialEq)]
pub struct Pending {
    pub game_id: String,
    pub launcher_id: String,
    pub launcher_name: String,
    pub program: String,
    pub start_mode: StartMode,
    pub route: GameRoute,
}

#[derive(Debug)]
struct Entry {
    token: String,
    pending: Pending,
    at: Instant,
}

#[derive(Debug, Default)]
pub struct PendingLaunches {
    entries: Mutex<HashMap<String, Entry>>,
}

impl PendingLaunches {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Entry>> {
        self.entries.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn begin(&self, pending: Pending) -> String {
        self.begin_at(pending, Instant::now())
    }

    fn begin_at(&self, pending: Pending, now: Instant) -> String {
        let token = uuid::Uuid::new_v4().simple().to_string();
        let mut entries = self.lock();
        entries.retain(|_, e| alive(e, now));
        entries.insert(
            pending.game_id.clone(),
            Entry {
                token: token.clone(),
                pending,
                at: now,
            },
        );
        token
    }

    pub fn peek(&self, token: &str) -> Option<Pending> {
        self.peek_at(token, Instant::now())
    }

    fn peek_at(&self, token: &str, now: Instant) -> Option<Pending> {
        let mut entries = self.lock();
        entries.retain(|_, e| alive(e, now));
        entries
            .values()
            .find(|e| e.token == token)
            .map(|e| e.pending.clone())
    }

    pub fn take(&self, game_id: &str, token: &str) -> Result<Pending> {
        self.take_at(game_id, token, Instant::now())
    }

    fn take_at(&self, game_id: &str, token: &str, now: Instant) -> Result<Pending> {
        let mut entries = self.lock();
        entries.retain(|_, e| alive(e, now));
        match entries.get(game_id) {
            Some(e) if e.token == token => {}
            _ => bail!(
                "This launch is no longer waiting (it expired or was cancelled). Press Play again."
            ),
        }
        Ok(entries
            .remove(game_id)
            .map(|e| e.pending)
            .expect("checked above"))
    }

    pub fn cancel(&self, token: &str) -> bool {
        let mut entries = self.lock();
        let before = entries.len();
        entries.retain(|_, e| e.token != token);
        before != entries.len()
    }
}

fn alive(e: &Entry, now: Instant) -> bool {
    now.saturating_duration_since(e.at) < PENDING_LIFETIME
}

pub fn check_launcher(pending: &Pending, now: Option<&CustomLauncher>) -> Result<()> {
    let same = now.is_some_and(|l| {
        l.executable == pending.program
            && l.start_mode == pending.start_mode
            && l.start_mode == StartMode::OpenFirst
    });
    if !same {
        bail!(
            "{} changed since you pressed Play. Press Play again.",
            pending.launcher_name
        );
    }
    Ok(())
}

pub fn route_index(game: &Game, checked: &GameRoute) -> Option<usize> {
    game.routes.iter().position(|r| {
        r.source_id == checked.source_id
            && r.launch_target == checked.launch_target
            && r.launch_args == checked.launch_args
    })
}

#[cfg(test)]
#[path = "pending_launch.tests.rs"]
mod tests;
