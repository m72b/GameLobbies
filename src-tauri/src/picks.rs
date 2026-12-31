// Paths the user chose in a native file or folder picker, remembered for a short time.
// The renderer can't be trusted to name executables or scan folders, so a save accepts a path only
// when it matches the latest pick of the same kind (`PickedPaths::find`). Only the latest pick per
// kind is kept, it is forgotten once used or after `PICK_LIFETIME`, and folder picks are bound to
// the kind they were picked for.

use crate::tracker::normalize_path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const PICK_LIFETIME: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickKind {
    EmulatorExecutable,
    GamesFolder,
    EmulatorsFolder,
    LauncherExecutable,
    LauncherFolder,
    LauncherGamesFolder,
}

impl PickKind {
    pub fn for_root(kind: &str) -> Option<Self> {
        match kind {
            "games" => Some(Self::GamesFolder),
            "emulators" => Some(Self::EmulatorsFolder),
            _ => None,
        }
    }
}

#[derive(Debug)]
struct Pick {
    kind: PickKind,
    key: String,
    path: String,
    at: Instant,
    owner: Option<String>,
}

#[derive(Debug, Default)]
pub struct PickedPaths {
    picks: Mutex<Vec<Pick>>,
}

impl PickedPaths {
    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Pick>> {
        self.picks.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn remember(&self, kind: PickKind, path: &str) {
        self.remember_at(kind, path, Instant::now());
    }

    fn remember_at(&self, kind: PickKind, path: &str, at: Instant) {
        self.remember_owned_at(kind, path, None, at);
    }

    pub fn remember_for(&self, kind: PickKind, path: &str, owner: &str) {
        self.remember_owned_at(kind, path, Some(owner.to_string()), Instant::now());
    }

    fn remember_owned_at(&self, kind: PickKind, path: &str, owner: Option<String>, at: Instant) {
        let mut picks = self.lock();
        picks.retain(|p| p.kind != kind);
        if let Some(key) = normalize_path(path) {
            picks.push(Pick {
                kind,
                key,
                path: path.to_string(),
                at,
                owner,
            });
        }
    }

    pub fn find_for(&self, kind: PickKind, raw: &str, owner: &str) -> Option<String> {
        let key = normalize_path(raw)?;
        let now = Instant::now();
        let mut picks = self.lock();
        picks.retain(|p| now.saturating_duration_since(p.at) < PICK_LIFETIME);
        picks
            .iter()
            .find(|p| p.kind == kind && p.key == key && p.owner.as_deref() == Some(owner))
            .map(|p| p.path.clone())
    }

    pub fn find(&self, kind: PickKind, raw: &str) -> Option<String> {
        self.find_at(kind, raw, Instant::now())
    }

    fn find_at(&self, kind: PickKind, raw: &str, now: Instant) -> Option<String> {
        let key = normalize_path(raw)?;
        let mut picks = self.lock();
        picks.retain(|p| now.saturating_duration_since(p.at) < PICK_LIFETIME);
        picks
            .iter()
            .find(|p| p.kind == kind && p.key == key && p.owner.is_none())
            .map(|p| p.path.clone())
    }

    pub fn latest(&self, kind: PickKind) -> Option<String> {
        self.latest_at(kind, Instant::now())
    }

    fn latest_at(&self, kind: PickKind, now: Instant) -> Option<String> {
        let mut picks = self.lock();
        picks.retain(|p| now.saturating_duration_since(p.at) < PICK_LIFETIME);
        picks
            .iter()
            .find(|p| p.kind == kind && p.owner.is_none())
            .map(|p| p.path.clone())
    }

    pub fn forget(&self, kind: PickKind, path: &str) {
        if let Some(key) = normalize_path(path) {
            self.lock().retain(|p| !(p.kind == kind && p.key == key));
        }
    }
}

#[cfg(test)]
#[path = "picks.tests.rs"]
mod tests;
