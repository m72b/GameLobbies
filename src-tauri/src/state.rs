// Shared application state: the database, the tracker, the scan locks and the last scan result.

use crate::db::Db;
use crate::tracker::Tracker;
use crate::types::LibraryStats;
use std::path::PathBuf;
use std::sync::Mutex;

pub struct AppState {
    pub db: Db,
    pub data_dir: PathBuf,
    pub tracker: Tracker,
    pub scan_lock: tokio::sync::Mutex<()>,
    pub last_scan: Mutex<Option<Result<LibraryStats, String>>>,
    pub cover_fetch_lock: tokio::sync::Mutex<()>,
    pub scan_timer: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
    pub local_scan_lock: tokio::sync::Mutex<()>,
    pub covers: crate::covercache::CacheState,
    pub igdb: crate::igdb::IgdbState,
    pub wikimedia: crate::wikimedia::WikimediaState,
    pub picks: crate::picks::PickedPaths,
    pub pending_launches: crate::pending_launch::PendingLaunches,
    pub accounts: crate::accounts::AccountsState,
    pub achievements: crate::achievements::AchievementsState,
    pub gog_achievements: crate::achievements::AchievementsState,
    pub save_backups: crate::save_backup_commands::SaveBackupsState,
}

impl AppState {
    pub fn covers_dir(&self) -> PathBuf {
        self.data_dir.join("covers")
    }

    pub fn screenshots_dir(&self) -> PathBuf {
        self.data_dir.join("screenshots")
    }
}
