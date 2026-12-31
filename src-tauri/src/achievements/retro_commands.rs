// Tauri commands for the RetroAchievements account, ROM matching and the achievements dashboard.

use super::matching::{self, Cancelled, Identify, MatchCtx, PassEvent};
use super::retro::Api;
use super::retro_db::{self, RetroGame};
use super::retro_sync::{self, RetroCredentials, RetroCtx, RetroState, RetroStatus};
use super::{dashboard, err, view_for, AchievementsView, Changed, Mode, Provider};
use crate::db::Db;
use crate::state::AppState;
use crate::types::now_ms;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

type CmdResult<T> = Result<T, String>;

fn api() -> CmdResult<Api> {
    Api::production().map_err(|_| "Could not start the RetroAchievements client.".to_string())
}

fn status_of(state: &AppState) -> CmdResult<RetroStatus> {
    let conn = state.db.lock();
    let key_set = crate::secrets::has_retro_key(&conn).map_err(err)?;
    let username = crate::secrets::retro_username(&conn).unwrap_or(None);
    retro_sync::status(&conn, &state.achievements.retro, key_set, username).map_err(err)
}

fn notify(app: &AppHandle, state: &AppState) -> CmdResult<RetroStatus> {
    let status = status_of(state)?;
    let _ = app.emit("retro:changed", &status);
    Ok(status)
}

fn with_ctx<'a>(
    state: &'a AppState,
    api: &'a Api,
    creds: &'a (dyn Fn() -> RetroCredentials + Send + Sync),
) -> RetroCtx<'a> {
    RetroCtx {
        db: &state.db,
        state: &state.achievements.retro,
        api,
        clock: &now_ms,
        creds,
    }
}

pub fn read_creds(db: &Db) -> RetroCredentials {
    let conn = db.lock();
    crate::secrets::retro_credentials(&conn).unwrap_or_else(|_| {
        log::warn!("The saved RetroAchievements credentials could not be read.");
        RetroCredentials::default()
    })
}

pub fn ready(conn: &rusqlite::Connection) -> bool {
    let flags = crate::secrets::stored_flags(conn).ok();
    flags.is_some_and(|f| f.retro_key && f.retro_username)
        && retro_db::enabled(conn).unwrap_or(false)
}

async fn test_now(state: &AppState, after_save: bool) -> CmdResult<()> {
    let api = api()?;
    let creds = || read_creds(&state.db);
    let ctx = with_ctx(state, &api, &creds);
    let enabled = retro_db::enabled(&state.db.lock()).map_err(err)?;
    if enabled {
        retro_sync::test_connection(&ctx, after_save)
            .await
            .map_err(err)?;
    }
    Ok(())
}

#[tauri::command]
pub async fn retro_status(state: State<'_, AppState>) -> CmdResult<RetroStatus> {
    status_of(&state)
}

#[tauri::command]
pub async fn retro_save(
    app: AppHandle,
    state: State<'_, AppState>,
    username: String,
    key: String,
) -> CmdResult<RetroStatus> {
    crate::secrets::save_retro_credentials(
        &state.db.lock(),
        &state.achievements.retro,
        &username,
        &key,
    )
    .map_err(err)?;
    test_now(&state, true).await?;
    state.achievements.retro.stop.store(false, Ordering::SeqCst);
    kick_matching(&app, None);
    notify(&app, &state)
}

#[tauri::command]
pub async fn retro_test(app: AppHandle, state: State<'_, AppState>) -> CmdResult<RetroStatus> {
    test_now(&state, false).await?;
    notify(&app, &state)
}

#[tauri::command]
pub async fn retro_remove(app: AppHandle, state: State<'_, AppState>) -> CmdResult<RetroStatus> {
    state.achievements.retro.stop.store(true, Ordering::SeqCst);
    crate::secrets::clear_retro_credentials(&state.db.lock(), &state.achievements.retro)
        .map_err(err)?;
    notify(&app, &state)
}

#[tauri::command]
pub async fn retro_set_enabled(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> CmdResult<RetroStatus> {
    retro_db::set_state(
        &state.db.lock(),
        "enabled",
        Some(if enabled { "1" } else { "0" }),
    )
    .map_err(err)?;
    state
        .achievements
        .retro
        .stop
        .store(!enabled, Ordering::SeqCst);
    if enabled {
        state.achievements.retro.forget_failures();
        kick_matching(&app, None);
    }
    notify(&app, &state)
}

#[tauri::command]
pub async fn retro_refresh_progress(
    app: AppHandle,
    state: State<'_, AppState>,
) -> CmdResult<RetroStatus> {
    let api = api()?;
    let creds = || read_creds(&state.db);
    let ctx = with_ctx(&state, &api, &creds);
    retro_sync::refresh_overview(&ctx, Mode::Manual)
        .await
        .map_err(err)?;
    let _ = app.emit("achievements:dashboard", ());
    notify(&app, &state)
}

fn game_id_arg(value: &str) -> CmdResult<String> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > 512 {
        return Err("Game is invalid.".into());
    }
    Ok(value.to_string())
}

#[tauri::command]
pub async fn retro_search(
    state: State<'_, AppState>,
    game_id: String,
    query: String,
) -> CmdResult<Vec<RetroGame>> {
    let game_id = game_id_arg(&game_id)?;
    if query.len() > 2_000 {
        return Err("The search text is too long.".into());
    }
    let api = api()?;
    let creds = || read_creds(&state.db);
    let ctx = with_ctx(&state, &api, &creds);
    matching::search(&ctx, &game_id, &query).await.map_err(err)
}

pub fn forget_for_rematch(db: &Db, game_id: &str) -> anyhow::Result<()> {
    let conn = db.lock();
    let game =
        crate::db::get_game(&conn, game_id)?.ok_or_else(|| anyhow::anyhow!("Game not found."))?;
    retro_db::forget_match(&conn, game_id)?;
    if let Some(key) =
        matching::rom_route(&game).and_then(|r| crate::localscan::path_key(&r.launch_target))
    {
        retro_db::forget_hash(&conn, &key)?;
    }
    Ok(())
}

#[tauri::command]
pub async fn retro_rematch(
    app: AppHandle,
    state: State<'_, AppState>,
    game_id: String,
) -> CmdResult<AchievementsView> {
    let game_id = game_id_arg(&game_id)?;
    forget_for_rematch(&state.db, &game_id).map_err(err)?;
    kick_matching(&app, Some(&game_id));
    view_for(&state, &game_id, Some(Provider::RetroAchievements)).map_err(err)
}

struct OverviewDone(AppHandle);

impl Drop for OverviewDone {
    fn drop(&mut self) {
        self.0
            .state::<AppState>()
            .achievements
            .retro
            .overview_running
            .store(false, Ordering::SeqCst);
        let _ = self.0.emit("achievements:dashboard", ());
    }
}

struct WorkerPanicked(AppHandle);

impl Drop for WorkerPanicked {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0
                .state::<AppState>()
                .achievements
                .retro
                .worker_running
                .store(false, Ordering::SeqCst);
        }
    }
}

fn spawn_overview(app: &AppHandle, manual: bool) {
    let state = app.state::<AppState>();
    if state
        .achievements
        .retro
        .overview_running
        .swap(true, Ordering::SeqCst)
    {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let _done = OverviewDone(app.clone());
        let state = app.state::<AppState>();
        if let Ok(api) = Api::production() {
            let creds = || read_creds(&state.db);
            let ctx = with_ctx(&state, &api, &creds);
            let mode = if manual { Mode::Manual } else { Mode::Auto };
            if let Err(e) = retro_sync::refresh_overview(&ctx, mode).await {
                log::warn!("Could not refresh the RetroAchievements overview: {e:#}");
            }
        }
    });
}

#[tauri::command]
pub async fn achievements_dashboard(
    app: AppHandle,
    state: State<'_, AppState>,
    refresh: bool,
) -> CmdResult<dashboard::AchievementsDashboard> {
    let now = now_ms();
    let (start, flags) = {
        let conn = state.db.lock();
        let stale = retro_sync::overview_stale(&conn, now).map_err(err)?;
        (
            ready(&conn) && (refresh || (stale && state.achievements.retro.overview_due(now))),
            super::retro_flags(&conn).map_err(err)?,
        )
    };
    if start {
        spawn_overview(&app, refresh);
    }
    let steam_key = crate::secrets::has_steam_owned_key(&state).map_err(err)?;
    let steam_id = crate::secrets::has_steam_owned_steam_id(&state).map_err(err)?;
    let conn = state.db.lock();
    let mut board = dashboard::build(
        &conn,
        &state.achievements,
        (steam_key, steam_id),
        flags,
        now,
    )
    .map_err(err)?;
    board.refreshing = state
        .achievements
        .retro
        .overview_running
        .load(Ordering::SeqCst);
    Ok(board)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerEvent<'a> {
    Status,
    Changed(&'a str),
}

pub struct WorkerEnv<'a> {
    pub db: &'a Db,
    pub retro: &'a RetroState,
    pub api: &'a Api,
    pub clock: &'a (dyn Fn() -> i64 + Send + Sync),
    pub creds: &'a (dyn Fn() -> RetroCredentials + Send + Sync),
    pub identify: Arc<Identify>,
    pub busy: &'a (dyn Fn() -> bool + Send + Sync),
    pub cancelled: Arc<Cancelled>,
    pub pause: Duration,
    pub emit: &'a (dyn Fn(WorkerEvent<'_>) + Send + Sync),
}

pub fn request_pass(retro: &RetroState, first: Option<&str>) -> bool {
    if let Some(first) = first {
        *super::lock(&retro.priority) = Some(first.to_string());
    }
    retro.worker_dirty.store(true, Ordering::SeqCst);
    !retro.worker_running.swap(true, Ordering::SeqCst)
}

pub async fn run_worker(env: &WorkerEnv<'_>) -> bool {
    let retro = env.retro;
    let mut unfinished = false;
    loop {
        while retro.worker_dirty.swap(false, Ordering::SeqCst) {
            let first = super::lock(&retro.priority).take();
            let events = |event: PassEvent<'_>| match event {
                PassEvent::Decided(game_id) => (env.emit)(WorkerEvent::Changed(game_id)),
                _ => (env.emit)(WorkerEvent::Status),
            };
            let ctx = MatchCtx {
                retro: RetroCtx {
                    db: env.db,
                    state: retro,
                    api: env.api,
                    clock: env.clock,
                    creds: env.creds,
                },
                identify: env.identify.clone(),
                busy: env.busy,
                cancelled: env.cancelled.clone(),
                pause: env.pause,
                events: &events,
                first,
            };
            match matching::run_pass(&ctx).await {
                Ok(pass) => unfinished = pass.skipped > 0 || pass.stopped,
                Err(e) => log::warn!("RetroAchievements matching stopped: {e:#}"),
            }
        }
        retro.worker_running.store(false, Ordering::SeqCst);
        retro.total.store(0, Ordering::SeqCst);
        (env.emit)(WorkerEvent::Status);
        if !retro.worker_dirty.load(Ordering::SeqCst)
            || retro.worker_running.swap(true, Ordering::SeqCst)
        {
            return unfinished && !(env.cancelled)();
        }
    }
}

fn retry_later(app: &AppHandle) {
    let retro = &app.state::<AppState>().achievements.retro;
    if retro.retry_scheduled.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(super::FAILURE_RETRY_MS as u64)).await;
        app.state::<AppState>()
            .achievements
            .retro
            .retry_scheduled
            .store(false, Ordering::SeqCst);
        kick_matching(&app, None);
    });
}

pub fn kick_matching(app: &AppHandle, first: Option<&str>) {
    let state = app.state::<AppState>();
    if !ready(&state.db.lock()) {
        return;
    }
    if !request_pass(&state.achievements.retro, first) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let _guard = WorkerPanicked(app.clone());
        let state = app.state::<AppState>();
        let Ok(api) = Api::production() else {
            state
                .achievements
                .retro
                .worker_running
                .store(false, Ordering::SeqCst);
            return;
        };
        let creds = || read_creds(&state.db);
        let busy = || !state.tracker.sessions().is_empty();
        let watcher = app.clone();
        let cancelled: Arc<Cancelled> = Arc::new(move || {
            crate::tray::quitting()
                || watcher
                    .state::<AppState>()
                    .achievements
                    .retro
                    .stop
                    .load(Ordering::SeqCst)
        });
        let emit = |event: WorkerEvent<'_>| match event {
            WorkerEvent::Status => {
                let _ = notify(&app, &state);
            }
            WorkerEvent::Changed(game_id) => {
                let _ = app.emit("achievements:changed", Changed { game_id });
            }
        };
        let env = WorkerEnv {
            db: &state.db,
            retro: &state.achievements.retro,
            api: &api,
            clock: &now_ms,
            creds: &creds,
            identify: Arc::new(crate::romhash::identify),
            busy: &busy,
            cancelled,
            pause: matching::FILE_PAUSE,
            emit: &emit,
        };
        if run_worker(&env).await {
            retry_later(&app);
        }
    });
}

pub fn kick_for_page(app: &AppHandle, game_id: &str) {
    let state = app.state::<AppState>();
    if !ready(&state.db.lock()) || !state.achievements.retro.page_kick_due(game_id, now_ms()) {
        return;
    }
    let (app, game_id) = (app.clone(), game_id.to_string());
    tauri::async_runtime::spawn_blocking(move || {
        if matching::game_needs_work(&app.state::<AppState>().db, &game_id).unwrap_or(false) {
            kick_matching(&app, Some(&game_id));
        }
    });
}

pub fn after_library_change(app: &AppHandle) {
    kick_matching(app, None);
}

#[cfg(test)]
#[path = "retro_commands.tests.rs"]
mod tests;
