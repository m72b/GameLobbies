// Library scan orchestration and the optional scheduled rescan.

use crate::db;
use crate::importers::{clients, epic, gog, registry, steam, xbox};
use crate::platform::on_thread;
use crate::state::AppState;
use crate::types::{now_ms, Game, LibraryStats, StoreDetection, StoreStatus, STORE_SOURCES};
use crate::{local, roots};
use anyhow::Result;
use std::collections::HashMap;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

struct Collected {
    discovered: Vec<Game>,
    errors: Vec<String>,
    installed: Vec<(&'static str, Vec<Game>)>,
    detected: HashMap<String, StoreDetection>,
}

impl Collected {
    fn record(
        &mut self,
        store: &str,
        name: &str,
        result: Result<Vec<Game>>,
        installed: &'static str,
    ) {
        let now = now_ms();
        let entry = self
            .detected
            .entry(store.to_string())
            .or_insert(StoreDetection {
                found: 0,
                error: None,
                scanned_at: now,
            });
        match result {
            Ok(games) => {
                entry.found += games.len();
                self.discovered.extend(games.iter().cloned());
                self.installed.push((installed, games));
            }
            Err(e) => {
                log::warn!("Could not scan {name}: {e:#}");
                let message: String = format!("{e:#}").chars().take(300).collect();
                entry.error = Some(message);
                self.errors.push(format!("{name}: {e:#}"));
            }
        }
    }
}

pub fn store_statuses(state: &AppState) -> Result<Vec<StoreStatus>> {
    let conn = state.db.lock();
    let disabled = db::get_settings(&conn)?.disabled_stores;
    let detected = db::store_detection(&conn)?;
    Ok(STORE_SOURCES
        .iter()
        .map(|(id, name)| {
            let last = detected.get(*id);
            StoreStatus {
                id: id.to_string(),
                name: name.to_string(),
                enabled: !disabled.iter().any(|d| d == id),
                found: last.map(|d| d.found),
                error: last.and_then(|d| d.error.clone()),
                scanned_at: last.map(|d| d.scanned_at),
            }
        })
        .collect())
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tauri::async_runtime::spawn_blocking(f).await?
}

async fn perform(app: &AppHandle) -> Result<LibraryStats> {
    let (stores, local) = tokio::join!(
        perform_stores(app),
        scan_local(app, LocalScope::All, true, false)
    );
    let mut stats = stores?;
    match local {
        Ok(summary) => {
            if !summary.roots.is_empty() {
                stats.total = db::game_count(&app.state::<AppState>().db.lock())?;
                stats.local = Some(summary);
            }
        }
        Err(e) => stats
            .errors
            .get_or_insert_with(Vec::new)
            .push(format!("Library folders: {e}")),
    }
    Ok(stats)
}

#[derive(Debug, Clone)]
pub enum LocalScope {
    All,
    Kind(&'static str),
    Root(String),
}

const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

pub async fn scan_local(
    app: &AppHandle,
    scope: LocalScope,
    wait: bool,
    full: bool,
) -> Result<local::ScanSummary, String> {
    let state = app.state::<AppState>();
    let _guard = if wait {
        state.local_scan_lock.lock().await
    } else {
        match state.local_scan_lock.try_lock() {
            Ok(guard) => guard,
            Err(_) if crate::rom_watch::is_scanning(app) => state.local_scan_lock.lock().await,
            Err(_) => return Err("A library folder scan is already running.".to_string()),
        }
    };
    let roots = roots::list(&state.db.lock()).map_err(|e| format!("{e:#}"))?;
    let selected: Vec<roots::LibraryRoot> = match &scope {
        LocalScope::All => roots,
        LocalScope::Kind(kind) => roots.into_iter().filter(|r| r.kind == *kind).collect(),
        LocalScope::Root(id) => {
            let root = roots
                .into_iter()
                .find(|r| r.id == *id)
                .ok_or("That library folder no longer exists.")?;
            if !root.enabled {
                return Err("That library folder is turned off. Turn it on to scan it.".into());
            }
            vec![root]
        }
    };
    if !selected.iter().any(|r| r.enabled) {
        return Ok(local::ScanSummary::default());
    }
    let worker = app.clone();
    let summary = tauri::async_runtime::spawn_blocking(move || {
        let state = worker.state::<AppState>();
        let mut last: Option<(&'static str, std::time::Instant)> = None;
        let guard = roots::RootGuard::from_environment(&state.data_dir);
        local::scan_roots_with(&state.db, &selected, full, &guard, &mut |progress| {
            let now = std::time::Instant::now();
            let due = match last {
                Some((phase, at)) => phase != progress.phase || now - at >= PROGRESS_INTERVAL,
                None => true,
            };
            if due {
                last = Some((progress.phase, now));
                let _ = worker.emit("library-scan:progress", &progress);
            }
        })
    })
    .await
    .map_err(|e| format!("{e}"))?
    .map_err(|e| format!("{e:#}"))?;
    let _ = crate::health_commands::run_check(app, false).await;
    state.tracker.library_changed();
    let _ = app.emit("library:changed", ());
    let _ = app.emit("review:changed", ());
    let _ = app.emit("library-scan:finished", &summary);
    crate::achievements::retro_commands::after_library_change(app);
    crate::rom_watch::sync(app);
    Ok(summary)
}

/// The scan a watched folder gets after a change: one root, quick limits, no progress events and
/// no scan summary in Settings. It waits for other folder scans and never runs during a game.
pub async fn scan_local_watch(
    app: &AppHandle,
    root_id: &str,
    plan: crate::rom_watch::ScanPlan,
    removals: std::sync::Arc<std::sync::atomic::AtomicU64>,
) -> crate::rom_watch::ScanEnd {
    use crate::rom_watch::{self, ScanEnd};
    use std::sync::atomic::Ordering;
    let state = app.state::<AppState>();
    let _mark = rom_watch::ScanMark::new(app);
    let _guard = state.local_scan_lock.lock().await;
    let root = {
        let conn = state.db.lock();
        let on = db::get_settings(&conn).map(|s| s.watch_folders);
        (on, roots::get(&conn, root_id))
    };
    let root = match root {
        (Ok(true), Ok(Some(root))) if root.enabled && root.kind == "games" => root,
        (Ok(_), Ok(_)) => return ScanEnd::Discarded,
        _ => return ScanEnd::Failed,
    };
    if !state.tracker.sessions().is_empty() {
        return ScanEnd::Deferred;
    }
    let worker = app.clone();
    let path = root.path.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let state = worker.state::<AppState>();
        let known = local::installed_file_keys(&state.db.lock())?;
        let start = removals.load(Ordering::SeqCst);
        let current = || removals.load(Ordering::SeqCst) == start;
        let sample = rom_watch::sample_file;
        let holder =
            rom_watch::Holder::new(&known, &plan, &sample, rom_watch::Timing::DEFAULT.stable);
        let guard = roots::RootGuard::from_environment(&state.data_dir);
        let watch = local::WatchScan {
            hold: &holder,
            current: &current,
            settle: Duration::from_millis(150),
        };
        let summary = local::scan_root_watched(&state.db, &root, &guard, &watch)?;
        Ok::<_, anyhow::Error>((summary, holder.discovered()))
    })
    .await;
    let (summary, discovered) = match result {
        Ok(Ok(found)) => found,
        Ok(Err(e)) => {
            log::warn!("Folder watch could not scan {path}: {e:#}");
            return ScanEnd::Failed;
        }
        Err(e) => {
            log::warn!("Folder watch could not scan {path}: {e}");
            return ScanEnd::Failed;
        }
    };
    if summary.roots.iter().any(|r| r.discarded) {
        log::info!("Folder watch: {path} changed during the scan; it is scanned again later.");
        return ScanEnd::Discarded;
    }
    if let Some(failed) = summary.roots.iter().find(|r| !r.ok) {
        log::warn!(
            "Folder watch could not scan {path}: {}",
            failed.error.as_deref().unwrap_or("unknown error")
        );
        return ScanEnd::Failed;
    }
    let g = &summary.games;
    let added = g.added + g.routes_added;
    if added + g.updated + g.removed_or_uninstalled == 0 {
        return ScanEnd::Applied { discovered };
    }
    log::info!(
        "Folder watch scanned {path}: {added} added, {} updated, {} marked missing, {} left out for now.",
        g.updated,
        g.removed_or_uninstalled,
        discovered.len()
    );
    state.tracker.library_changed();
    let _ = app.emit("library:changed", ());
    let _ = app.emit("review:changed", ());
    crate::health_commands::after_library_change(app);
    crate::achievements::retro_commands::after_library_change(app);
    if added > 0 {
        crate::steamgriddb::spawn_auto_fetch(app);
        crate::wikimedia::spawn_auto(app, Duration::from_secs(5));
        crate::covercache::spawn_pass(app, Duration::ZERO);
    }
    ScanEnd::Applied { discovered }
}

async fn perform_stores(app: &AppHandle) -> Result<LibraryStats> {
    let state = app.state::<AppState>();
    let (connections, disabled) = {
        let conn = state.db.lock();
        (
            db::get_connection_values(&conn)?,
            db::get_settings(&conn)?.disabled_stores,
        )
    };
    let on = |store: &str| !disabled.iter().any(|d| d == store);
    let mut c = Collected {
        discovered: Vec::new(),
        errors: Vec::new(),
        installed: Vec::new(),
        detected: HashMap::new(),
    };

    if on("steam") {
        c.record(
            "steam",
            "Steam installed",
            blocking(steam::scan_installed).await,
            "steam-installed",
        );
    }
    if on("epic") {
        c.record(
            "epic",
            "Epic Games installed",
            blocking(epic::scan_installed).await,
            "epic-installed",
        );
    }
    let registry_stores = ["ea", "battlenet", "ubisoft", "amazon"];
    if registry_stores.iter().any(|s| on(s)) {
        let results = blocking(|| {
            let mut cache = registry::UninstallCache::default();
            Ok(registry::SOURCES
                .iter()
                .map(|s| registry::scan_source(s, &mut cache))
                .collect::<Vec<_>>())
        })
        .await?;
        for ((source, result), store) in registry::SOURCES.iter().zip(results).zip(registry_stores)
        {
            if on(store) {
                let label = format!("{} installed", source.name);
                c.record(store, &label, result, source.id);
            }
        }
    }
    if on("itch") {
        c.record(
            "itch",
            "itch.io installed",
            blocking(registry::scan_itch).await,
            "itch-installed",
        );
    }
    for client in clients::CLIENTS.iter().filter(|s| on(s.id)) {
        let label = format!("{} installed", client.name);
        c.record(
            client.id,
            &label,
            blocking(|| client.scan()).await,
            client.source,
        );
    }
    if on("xbox") {
        c.record(
            "xbox",
            "Xbox / Microsoft Store installed",
            on_thread(xbox::scan).await.and_then(|r| r),
            "xbox-appx",
        );
    }
    if on("gog") {
        let gog_path = connections.gog_database_path.clone();
        c.record(
            "gog",
            "GOG Galaxy",
            blocking(move || gog::scan(&gog_path)).await,
            "gog-galaxy",
        );
    }

    let mut errors = c.errors.clone();
    let app_for_db = app.clone();
    let imported = blocking(move || {
        let state = app_for_db.state::<AppState>();
        let mut conn = state.db.lock();
        let discovered =
            crate::blocked::without_blocked(&c.discovered, &crate::blocked::Blocks::load(&conn)?);
        db::upsert_imported_games(&mut conn, &discovered)?;
        for (id, games) in &c.installed {
            db::reconcile_installed_source(&mut conn, id, games)?;
        }
        db::put_store_detection(&conn, &c.detected)?;
        Ok(discovered.len())
    })
    .await?;
    match crate::steam_owned::run_for_scan(app).await {
        Ok(Some(problem)) => errors.push(problem),
        Ok(None) => {}
        Err(e) => {
            log::warn!("Steam owned games could not be applied: {e:#}");
            errors.push(format!("Steam owned games: {e:#}"));
        }
    }
    errors.extend(crate::accounts::stores::run_for_scan(app).await);
    let total = db::game_count(&state.db.lock())?;
    state.tracker.library_changed();
    let _ = app.emit("library:changed", ());
    crate::health_commands::after_library_change(app);
    Ok(LibraryStats {
        total,
        imported: Some(imported),
        errors: Some(errors),
        scanned_at: Some(now_ms()),
        local: None,
    })
}

pub async fn scan_libraries(app: &AppHandle) -> Result<LibraryStats, String> {
    let state = app.state::<AppState>();
    let outcome = match state.scan_lock.try_lock() {
        Ok(_guard) => {
            let result = perform(app).await.map_err(|e| format!("{e:#}"));
            *state.last_scan.lock().unwrap() = Some(result.clone());
            if result.is_ok() {
                crate::steamgriddb::spawn_auto_fetch(app);
                crate::wikimedia::spawn_auto(app, std::time::Duration::from_secs(5));
                crate::covercache::spawn_pass(app, std::time::Duration::ZERO);
            }
            result
        }
        Err(_) => {
            let _guard = state.scan_lock.lock().await;
            let last = state.last_scan.lock().unwrap().clone();
            last.unwrap_or_else(|| Err("Library scan failed.".into()))
        }
    };
    outcome
}

pub fn configure_schedule(app: &AppHandle, hours: i64) {
    let state = app.state::<AppState>();
    let mut timer = state.scan_timer.lock().unwrap();
    if let Some(handle) = timer.take() {
        handle.abort();
    }
    if hours > 0 {
        let app = app.clone();
        *timer = Some(tauri::async_runtime::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(hours as u64 * 3600)).await;
                if let Err(e) = scan_libraries(&app).await {
                    log::error!("Scheduled library scan failed: {e}");
                }
            }
        }));
    }
}
