// Tauri commands, the one-at-a-time job runner and automatic backups for save backups.
// The renderer never names a path: it sends ids, a detected candidate's id, or a folder it got from
// the native picker for the same game (`Picked`). One job runs at a time in the whole app (`gate`);
// a second one started by the user is refused, an automatic one waits. A restore needs the game
// closed: a tracked session or a running process of the game blocks it, and when GameLobbies has no
// way to tell, the user must confirm it. The game can't be started from GameLobbies meanwhile.
// Automatic backups start only from a session the tracker saw end, wait while any of the game's
// processes is left, and give up with a notice. Events: `save-backups:changed`, `:progress`,
// `:notice`.

use crate::save_backups::{
    self as backups, Captured, Mapping, Prefs, Reason, Request, Snapshot, Store, StoredRoot,
};
use crate::save_detection::{self as detection, Candidate, Confidence, Folders, Guard};
use crate::save_files::{self as files, Ctl, Phase};
use crate::save_restore::{self as restore, Confirmed, Place, Plan};
use crate::state::AppState;
use crate::types::{non_empty, now_ms, Game, GameRoute, Settings};
use crate::{db, save_archive, tracker};
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

type CmdResult<T> = Result<T, String>;

const PICK_LIFETIME: Duration = Duration::from_secs(30 * 60);
const MAX_PICKS: usize = 64;
const PROGRESS_EVERY: Duration = Duration::from_millis(120);
const SETTLE: Duration = Duration::from_secs(10);
const RETRY: Duration = Duration::from_secs(60);
const MAX_RETRIES: usize = 30;
const BUSY: &str = "Another backup or restore is running. Try again when it has finished.";
const FOLDER_NAME: &str = "GameLobbies save backups";

fn err(e: impl Into<anyhow::Error>) -> String {
    format!("{:#}", e.into())
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    id: String,
    game_id: String,
    operation: &'static str,
    phase: Phase,
    done: u64,
    total: u64,
    cancellable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
}

struct Active {
    job: Job,
    cancel: Arc<AtomicBool>,
}

struct Picked {
    game_id: String,
    path: String,
    at: Instant,
}

#[derive(Default)]
pub struct SaveBackupsState {
    gate: tokio::sync::Mutex<()>,
    active: Mutex<Option<Active>>,
    picked: Mutex<Vec<Picked>>,
    pending: Mutex<HashSet<String>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

impl SaveBackupsState {
    pub fn restoring(&self, game_id: &str) -> bool {
        lock(&self.active)
            .as_ref()
            .is_some_and(|a| a.job.operation == "restore" && a.job.game_id == game_id)
    }

    fn job(&self) -> Option<Job> {
        lock(&self.active).as_ref().map(|a| a.job.clone())
    }

    fn remember(&self, game_id: &str, path: &str) {
        let mut picked = lock(&self.picked);
        picked.retain(|p| p.at.elapsed() < PICK_LIFETIME);
        if picked.len() >= MAX_PICKS {
            picked.remove(0);
        }
        picked.push(Picked {
            game_id: game_id.into(),
            path: path.into(),
            at: Instant::now(),
        });
    }

    fn was_picked(&self, game_id: &str, path: &str) -> bool {
        let key = detection::key(path);
        lock(&self.picked).iter().any(|p| {
            p.game_id == game_id && p.at.elapsed() < PICK_LIFETIME && detection::key(&p.path) == key
        })
    }
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Changed<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    game_id: Option<&'a str>,
}

fn changed(app: &AppHandle, game_id: Option<&str>) {
    let _ = app.emit("save-backups:changed", Changed { game_id });
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Notice<'a> {
    game_id: &'a str,
    title: &'a str,
    kind: &'a str,
    message: &'a str,
}

struct Finish {
    state: &'static str,
    message: Option<String>,
}

impl Finish {
    fn done(message: impl Into<String>) -> Self {
        Self {
            state: "done",
            message: Some(message.into()),
        }
    }
}

struct Clear<'a>(&'a SaveBackupsState);

impl Drop for Clear<'_> {
    fn drop(&mut self) {
        *lock(&self.0.active) = None;
    }
}

async fn run<T: Send + 'static>(
    app: &AppHandle,
    game_id: &str,
    operation: &'static str,
    wait: bool,
    work: impl FnOnce(&AppState, &Ctl) -> Result<(T, Finish)> + Send + 'static,
) -> Result<T> {
    let state = app.state::<AppState>();
    let _gate = if wait {
        state.save_backups.gate.lock().await
    } else {
        state
            .save_backups
            .gate
            .try_lock()
            .map_err(|_| anyhow!(BUSY))?
    };
    let id = uuid::Uuid::new_v4().to_string();
    let cancel = Arc::new(AtomicBool::new(false));
    let job = Job {
        id: id.clone(),
        game_id: game_id.into(),
        operation,
        phase: Phase::Checking,
        done: 0,
        total: 0,
        cancellable: true,
        message: None,
    };
    if !game_id.is_empty() {
        backups::start_job(&state.db.lock(), &id, game_id, operation)?;
    }
    let _ = app.emit("save-backups:progress", &job);
    *lock(&state.save_backups.active) = Some(Active {
        job,
        cancel: cancel.clone(),
    });
    let clear = Clear(&state.save_backups);
    changed(app, Some(game_id));
    let worker = app.clone();
    let joined = tauri::async_runtime::spawn_blocking(move || {
        let state = worker.state::<AppState>();
        let last = Mutex::new((Instant::now(), None::<Phase>));
        let progress = |phase: Phase, done: u64, total: u64| {
            let mut active = lock(&state.save_backups.active);
            let Some(active) = active.as_mut() else {
                return;
            };
            active.job.phase = phase;
            active.job.done = done;
            active.job.total = total;
            active.job.cancellable = phase != Phase::Applying;
            let mut last = lock(&last);
            if last.1 != Some(phase) || last.0.elapsed() >= PROGRESS_EVERY {
                *last = (Instant::now(), Some(phase));
                let _ = worker.emit("save-backups:progress", &active.job);
            }
        };
        work(
            &state,
            &Ctl {
                cancel: &cancel,
                progress: &progress,
            },
        )
    })
    .await;
    drop(clear);
    let result = joined.unwrap_or_else(|e| Err(anyhow!("The task stopped unexpectedly: {e}")));
    let (outcome, finish) = match result {
        Ok((value, finish)) => (Ok(value), finish),
        Err(e) => {
            let finish = if e.is::<files::Cancelled>() {
                Finish {
                    state: "cancelled",
                    message: Some(cancelled_text(operation).into()),
                }
            } else {
                log::warn!("Save backups: {operation} failed: {e:#}");
                Finish {
                    state: "failed",
                    message: Some(format!("{e:#}")),
                }
            };
            (Err(e), finish)
        }
    };
    if !game_id.is_empty() {
        if let Err(e) = backups::finish_job(
            &state.db.lock(),
            &id,
            finish.state,
            finish.message.as_deref(),
        ) {
            log::warn!("Could not store the result of a save backup: {e:#}");
        }
    }
    changed(app, Some(game_id).filter(|id| !id.is_empty()));
    outcome
}

fn cancelled_text(operation: &str) -> &'static str {
    match operation {
        "restore" => "Cancelled before any save file was changed.",
        "backup" => "Cancelled. Backups that were already finished are kept.",
        "move" => "Cancelled. The backup location wasn't changed.",
        _ => "Cancelled.",
    }
}

async fn blocking<T: Send + 'static>(
    app: &AppHandle,
    work: impl FnOnce(&AppState) -> Result<T> + Send + 'static,
) -> CmdResult<T> {
    let worker = app.clone();
    tauri::async_runtime::spawn_blocking(move || work(&worker.state::<AppState>()))
        .await
        .map_err(err)?
        .map_err(err)
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum GameState {
    Closed,
    Running,
    Unknown,
}

fn is_emulated(route: &GameRoute) -> bool {
    route.source_id == crate::local::ROM_SOURCE || non_empty(&route.emulator_id).is_some()
}

fn observable(route: &GameRoute) -> bool {
    let target = route.launch_target.to_lowercase();
    non_empty(&route.install_path).is_some() || target.ends_with(".exe") || target.ends_with(".lnk")
}

fn run_state(state: &AppState, game_id: &str) -> (GameState, Option<String>) {
    observe(&state.db, &state.tracker, game_id)
}

fn observe(db: &db::Db, tracker: &tracker::Tracker, game_id: &str) -> (GameState, Option<String>) {
    let unsure = |text: &str| (GameState::Unknown, Some(text.to_string()));
    if tracker.sessions().contains(game_id) {
        return (
            GameState::Running,
            Some("The game is running or was closed a moment ago.".into()),
        );
    }
    let Ok(Some(game)) = db::get_game(&db.lock(), game_id) else {
        return unsure(
            "This game isn't in the library, so GameLobbies can't see whether it's running.",
        );
    };
    let Ok(processes) = crate::platform::running_processes() else {
        return unsure("GameLobbies couldn't read the list of running programs.");
    };
    let targets = tracker.targets(db);
    if let Some((_, process)) = targets
        .candidates(&processes, tracker.guard())
        .into_iter()
        .find(|(id, _)| id == game_id)
    {
        let name = process.path.rsplit('\\').next().unwrap_or(&process.path);
        return (GameState::Running, Some(format!("{name} is running.")));
    }
    let emulated = game.routes.iter().any(is_emulated);
    if emulated {
        if let Some(process) = processes
            .iter()
            .find(|p| tracker::normalize_path(&p.path).is_some_and(|exe| targets.is_emulator(&exe)))
        {
            let name = process.path.rsplit('\\').next().unwrap_or(&process.path);
            return (
                GameState::Running,
                Some(format!("The emulator {name} is running.")),
            );
        }
    }
    let installed = |r: &&GameRoute| r.installed != Some(false);
    let blind = game
        .routes
        .iter()
        .filter(installed)
        .any(|r| !is_emulated(r) && !observable(r));
    if blind || !(emulated || targets.has_game(game_id)) {
        return unsure("GameLobbies can't see whether this game is running.");
    }
    (GameState::Closed, None)
}

fn not_running(state: &AppState, game_id: &str, confirmed: bool) -> Result<()> {
    match run_state(state, game_id) {
        (GameState::Closed, _) => Ok(()),
        (GameState::Running, detail) => bail!(
            "Close the game first. {}",
            detail.unwrap_or_else(|| "It is still running.".into())
        ),
        (GameState::Unknown, _) if confirmed => Ok(()),
        (GameState::Unknown, detail) => bail!(
            "Confirm that the game is closed. {}",
            detail.unwrap_or_default()
        ),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RootView {
    id: String,
    path: String,
    exists: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MappingView {
    id: String,
    game_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    route_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    route_label: Option<String>,
    label: String,
    source: String,
    roots: Vec<RootView>,
    enabled: bool,
    exclusions: Vec<String>,
    snapshot_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_backup_at: Option<i64>,
    missing: bool,
}

#[derive(Serialize)]
struct RouteView {
    key: String,
    label: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Interrupted {
    id: String,
    snapshot_id: String,
    started_at: i64,
    replaced: usize,
    added: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    game_id: String,
    title: String,
    mappings: Vec<MappingView>,
    snapshots: Vec<Snapshot>,
    total_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_backup_at: Option<i64>,
    routes: Vec<RouteView>,
    emulated: bool,
    #[serde(rename = "override")]
    choice: &'static str,
    automatic: bool,
    tracking_off: bool,
    store_available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    job: Option<Job>,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_result: Option<backups::JobResult>,
    #[serde(skip_serializing_if = "Option::is_none")]
    interrupted: Option<Interrupted>,
}

fn routes_of(game: &Game) -> Vec<RouteView> {
    let mut out: Vec<RouteView> = Vec::new();
    for route in &game.routes {
        let key = db::route_identity(route);
        if !out.iter().any(|r| r.key == key) {
            out.push(RouteView {
                key,
                label: crate::links::route_display(route),
            });
        }
    }
    out
}

fn automatic(prefs: &Prefs, choice: Option<bool>, emulated: bool) -> bool {
    choice.unwrap_or(prefs.automatic && !emulated)
}

fn is_own_backup(snapshot: &Snapshot) -> bool {
    snapshot.reason == Reason::Manual.as_str() || snapshot.reason == Reason::GameClosed.as_str()
}

fn tracked(settings: &Settings, game_id: &str) -> bool {
    settings.tracking
        && !settings
            .tracking_excluded_game_ids
            .iter()
            .any(|id| id == game_id)
}

fn view(state: &AppState, game_id: &str) -> Result<View> {
    let (game, mappings, snapshots, prefs, choice, settings, last_result) = {
        let conn = state.db.lock();
        (
            db::get_game(&conn, game_id)?,
            backups::mappings(&conn, game_id)?,
            backups::snapshots(&conn, Some(game_id))?,
            backups::prefs(&conn)?,
            backups::game_override(&conn, game_id)?,
            db::get_settings(&conn)?,
            backups::last_job(&conn, game_id)?,
        )
    };
    let store = Store::peek(&state.data_dir, &prefs);
    let snapshots = backups::with_presence(store.as_ref(), snapshots);
    let routes = game.as_ref().map(routes_of).unwrap_or_default();
    let emulated = game
        .as_ref()
        .is_some_and(|g| g.routes.iter().any(is_emulated));
    let interrupted = restore::journals(&state.data_dir)?
        .into_iter()
        .find(|j| j.game_id == game_id || mappings.iter().any(|m| m.id == j.mapping_id))
        .filter(|_| !state.save_backups.restoring(game_id))
        .map(|j| Interrupted {
            replaced: j.replaced(),
            added: j.added(),
            id: j.id,
            snapshot_id: j.snapshot_id,
            started_at: j.started_at,
        });
    let mappings = mappings
        .into_iter()
        .map(|m| {
            let own = || {
                snapshots
                    .iter()
                    .filter(|s| s.mapping_id.as_deref() == Some(m.id.as_str()))
            };
            let roots: Vec<RootView> = m
                .roots
                .iter()
                .map(|r| RootView {
                    id: r.id.clone(),
                    path: r.path.clone(),
                    exists: Path::new(&r.path).is_dir(),
                })
                .collect();
            MappingView {
                snapshot_count: own().count(),
                last_backup_at: own()
                    .filter(|s| is_own_backup(s))
                    .map(|s| s.created_at)
                    .max(),
                missing: roots.iter().any(|r| !r.exists),
                route_label: m.route_key.as_ref().map(|key| {
                    routes
                        .iter()
                        .find(|r| r.key == *key)
                        .map_or_else(|| "Removed version".into(), |r| r.label.clone())
                }),
                id: m.id,
                game_id: m.game_id,
                route_key: m.route_key,
                label: m.label,
                source: m.source,
                roots,
                enabled: m.enabled,
                exclusions: m.exclusions,
            }
        })
        .collect();
    Ok(View {
        game_id: game_id.into(),
        title: game
            .map(|g| g.title)
            .or_else(|| snapshots.first().map(|s| s.game_title.clone()))
            .unwrap_or_else(|| "Removed game".into()),
        mappings,
        total_bytes: snapshots
            .iter()
            .filter(|s| !s.missing)
            .map(|s| s.bytes)
            .sum(),
        last_backup_at: snapshots
            .iter()
            .filter(|s| is_own_backup(s))
            .map(|s| s.created_at)
            .max(),
        snapshots,
        routes,
        emulated,
        choice: match choice {
            None => "default",
            Some(true) => "on",
            Some(false) => "off",
        },
        automatic: automatic(&prefs, choice, emulated),
        tracking_off: !tracked(&settings, game_id),
        store_available: store.is_some(),
        job: state.save_backups.job().filter(|j| j.game_id == game_id),
        last_result,
        interrupted,
    })
}

fn guard(state: &AppState, folders: &Folders) -> Result<Guard> {
    let prefs = backups::prefs(&state.db.lock())?;
    let mut stores = vec![backups::default_dir(&state.data_dir)];
    stores.extend(prefs.location.iter().map(PathBuf::from));
    stores.extend(prefs.previous.iter().map(PathBuf::from));
    Ok(Guard::new(folders, &state.data_dir, &stores))
}

fn candidates(state: &AppState, game_id: &str) -> Result<Vec<Candidate>> {
    let (game, mapped) = {
        let conn = state.db.lock();
        (
            db::get_game(&conn, game_id)?.ok_or_else(|| anyhow!("Game not found."))?,
            backups::mappings(&conn, game_id)?,
        )
    };
    let folders = Folders::from_windows();
    let guard = guard(state, &folders)?;
    let used: HashSet<String> = mapped
        .iter()
        .flat_map(|m| m.roots.iter().map(|r| detection::key(&r.path)))
        .collect();
    let known = detection::list_for(std::iter::once(&game));
    let mut list = detection::detect(&game, &known, &folders, &guard);
    list.retain(|c| {
        !c.roots
            .iter()
            .any(|r| used.contains(&detection::key(&r.path)))
    });
    Ok(list)
}

fn use_found(state: &AppState, game_id: &str, found: &Candidate) -> Result<Mapping> {
    if found.confidence == Confidence::NotFound {
        bail!("That folder doesn't exist yet. Choose another folder.");
    }
    let mapping = Mapping {
        id: uuid::Uuid::new_v4().to_string(),
        game_id: game_id.into(),
        route_key: Some(found.route_key.clone()).filter(|k| !k.is_empty()),
        label: found.label.clone(),
        source: "catalog".into(),
        roots: found.roots.clone(),
        enabled: true,
        exclusions: files::clean_exclusions(&found.exclusions)?,
    };
    backups::put_mapping(&state.db.lock(), &mapping)?;
    Ok(mapping)
}

#[tauri::command]
pub async fn save_backups_get(app: AppHandle, game_id: String) -> CmdResult<View> {
    blocking(&app, move |state| view(state, &game_id)).await
}

#[tauri::command]
pub async fn save_backups_detect(app: AppHandle, game_id: String) -> CmdResult<Vec<Candidate>> {
    blocking(&app, move |state| candidates(state, &game_id)).await
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct FoundGame {
    game_id: String,
    title: String,
    emulated: bool,
    candidates: Vec<FoundFolder>,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct FoundFolder {
    #[serde(flatten)]
    candidate: Candidate,
    files: usize,
    bytes: u64,
    too_large: bool,
}

fn measure(candidate: Candidate) -> Option<FoundFolder> {
    let never = AtomicBool::new(false);
    let ctl = Ctl {
        cancel: &never,
        progress: &|_, _, _| {},
    };
    let mut found = FoundFolder {
        candidate,
        files: 0,
        bytes: 0,
        too_large: false,
    };
    for root in &found.candidate.roots {
        match files::list_files(Path::new(&root.path), &ctl) {
            Ok(listing) => {
                found.files += listing.files.len();
                found.bytes += listing.files.iter().map(|f| f.size).sum::<u64>();
            }
            Err(e) if e.is::<files::TooLarge>() => found.too_large = true,
            Err(e) => {
                log::warn!("A possible save folder could not be read: {e:#}");
                return None;
            }
        }
    }
    (found.files > 0 || found.too_large).then_some(found)
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Search {
    checked: usize,
    set_up: usize,
    games: Vec<FoundGame>,
}

fn search(
    games: &[Game],
    mapped: &HashSet<String>,
    used: &HashSet<String>,
    folders: &Folders,
    guard: &Guard,
) -> Search {
    let visible = games.iter().filter(|g| !g.hidden);
    let open = visible.clone().filter(|g| !mapped.contains(&g.id));
    let known = detection::list_for(open.clone());
    let mut found: Vec<FoundGame> = open
        .filter_map(|game| {
            let mut candidates = detection::detect(game, &known, folders, guard);
            candidates.retain(|c| {
                c.confidence != Confidence::NotFound
                    && !c
                        .roots
                        .iter()
                        .any(|r| used.contains(&detection::key(&r.path)))
            });
            let candidates: Vec<FoundFolder> = candidates.into_iter().filter_map(measure).collect();
            (!candidates.is_empty()).then(|| FoundGame {
                game_id: game.id.clone(),
                title: game.title.clone(),
                emulated: game.routes.iter().any(is_emulated),
                candidates,
            })
        })
        .collect();
    found.sort_by_key(|g| g.title.to_lowercase());
    Search {
        checked: visible.clone().count(),
        set_up: visible.filter(|g| mapped.contains(&g.id)).count(),
        games: found,
    }
}

#[tauri::command]
pub async fn save_backups_search(app: AppHandle) -> CmdResult<Search> {
    blocking(&app, move |state| {
        let (games, mappings) = {
            let conn = state.db.lock();
            (db::all_games(&conn)?, backups::all_mappings(&conn)?)
        };
        let folders = Folders::from_windows();
        let guard = guard(state, &folders)?;
        let mapped = mappings.iter().map(|m| m.game_id.clone()).collect();
        let used = mappings
            .iter()
            .flat_map(|m| m.roots.iter().map(|r| detection::key(&r.path)))
            .collect();
        Ok(search(&games, &mapped, &used, &folders, &guard))
    })
    .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PickedFolder {
    path: String,
    files: usize,
    bytes: u64,
    too_large: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    warning: Option<String>,
}

async fn pick_folder(window: &WebviewWindow) -> Option<PathBuf> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    window
        .dialog()
        .file()
        .set_parent(window)
        .pick_folder(move |path| {
            let _ = tx.send(path);
        });
    rx.await.ok().flatten().and_then(|p| p.into_path().ok())
}

fn describe(state: &AppState, game_id: &str, chosen: &Path) -> Result<PickedFolder> {
    let game =
        db::get_game(&state.db.lock(), game_id)?.ok_or_else(|| anyhow!("Game not found."))?;
    let path = guard(state, &Folders::from_windows())?.check(chosen)?;
    let never = AtomicBool::new(false);
    let ctl = Ctl {
        cancel: &never,
        progress: &|_, _, _| {},
    };
    let own = detection::key(&path);
    let install = game.routes.iter().any(|r| {
        non_empty(&r.install_path).is_some_and(|p| tracker::is_within(&own, &detection::key(p)))
    });
    let mut warning = install.then(|| {
        "This is the game's install folder. Choose only the folder inside it that holds the saves, if there is one.".to_string()
    });
    let (files, bytes, too_large) = match files::list_files(Path::new(&path), &ctl) {
        Ok(listing) => {
            if listing.files.is_empty() {
                warning =
                    Some("This folder has no files yet, so there is nothing to back up.".into());
            }
            (
                listing.files.len(),
                listing.files.iter().map(|f| f.size).sum(),
                false,
            )
        }
        Err(e) if e.is::<files::TooLarge>() => {
            warning = Some(format!("{e:#}"));
            (0, 0, true)
        }
        Err(e) => return Err(e),
    };
    if !too_large {
        state.save_backups.remember(game_id, &path);
    }
    Ok(PickedFolder {
        path,
        files,
        bytes,
        too_large,
        warning,
    })
}

#[tauri::command]
pub async fn save_backups_browse_folder(
    app: AppHandle,
    window: WebviewWindow,
    game_id: String,
) -> CmdResult<Option<PickedFolder>> {
    let Some(chosen) = pick_folder(&window).await else {
        return Ok(None);
    };
    blocking(&app, move |state| {
        describe(state, &game_id, &chosen).map(Some)
    })
    .await
}

#[tauri::command]
pub async fn save_backups_use_candidate(
    app: AppHandle,
    game_id: String,
    candidate_id: String,
) -> CmdResult<View> {
    let id = game_id.clone();
    let result = blocking(&app, move |state| {
        let found = candidates(state, &id)?
            .into_iter()
            .find(|c| c.id == candidate_id)
            .ok_or_else(|| anyhow!("That folder is no longer available. Look again."))?;
        use_found(state, &id, &found)?;
        view(state, &id)
    })
    .await?;
    changed(&app, Some(&game_id));
    Ok(result)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MappingInput {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    route_key: Option<String>,
    label: String,
    paths: Vec<String>,
    enabled: bool,
    exclusions: Vec<String>,
}

fn next_root_id(taken: &[StoredRoot]) -> String {
    (1..)
        .map(|n| format!("folder-{n}"))
        .find(|id| !taken.iter().any(|r| r.id == *id))
        .unwrap_or_default()
}

fn save_mapping(state: &AppState, game_id: &str, input: MappingInput) -> Result<()> {
    let (game, others) = {
        let conn = state.db.lock();
        (
            db::get_game(&conn, game_id)?.ok_or_else(|| anyhow!("Game not found."))?,
            backups::mappings(&conn, game_id)?,
        )
    };
    let old = match input.id.as_deref() {
        None => None,
        Some(id) => Some(
            others
                .iter()
                .find(|m| m.id == id)
                .cloned()
                .ok_or_else(|| anyhow!("That save folder is no longer set up."))?,
        ),
    };
    let route_key = input.route_key.filter(|k| !k.is_empty());
    let known_route = route_key.is_none()
        || route_key == old.as_ref().and_then(|m| m.route_key.clone())
        || routes_of(&game)
            .iter()
            .any(|r| Some(&r.key) == route_key.as_ref());
    if !known_route {
        bail!("That version is no longer part of this game.");
    }
    detection::check_roots(&input.paths)?;
    let guard = guard(state, &Folders::from_windows())?;
    let kept = |path: &str| {
        old.as_ref().and_then(|m| {
            m.roots
                .iter()
                .find(|r| detection::key(&r.path) == detection::key(path))
                .cloned()
        })
    };
    let mut roots: Vec<StoredRoot> = Vec::new();
    let previous = old.as_ref().map(|m| m.roots.clone()).unwrap_or_default();
    for path in &input.paths {
        if let Some(root) = kept(path) {
            roots.push(root);
            continue;
        }
        if !state.save_backups.was_picked(game_id, path) {
            bail!("Choose the folder with the folder button first.");
        }
        let path = guard.check(Path::new(path))?;
        let mut taken = previous.clone();
        taken.extend(roots.iter().cloned());
        roots.push(StoredRoot {
            id: next_root_id(&taken),
            path,
        });
    }
    let own: Vec<String> = roots.iter().map(|r| detection::key(&r.path)).collect();
    let id = old
        .as_ref()
        .map_or_else(|| uuid::Uuid::new_v4().to_string(), |m| m.id.clone());
    if others
        .iter()
        .filter(|m| m.id != id)
        .flat_map(|m| &m.roots)
        .any(|r| own.contains(&detection::key(&r.path)))
    {
        bail!("That folder is already set up for this game.");
    }
    let same_folders = own.len() == previous.len()
        && previous
            .iter()
            .all(|r| own.contains(&detection::key(&r.path)));
    let mapping = Mapping {
        id,
        game_id: game_id.into(),
        route_key,
        label: backups::clean_label(Some(&input.label))?.unwrap_or_else(|| "Save folder".into()),
        source: match &old {
            Some(m) if same_folders => m.source.clone(),
            _ => "user".into(),
        },
        roots,
        enabled: input.enabled,
        exclusions: files::clean_exclusions(&input.exclusions)?,
    };
    backups::put_mapping(&state.db.lock(), &mapping)
}

#[tauri::command]
pub async fn save_backups_set_mapping(
    app: AppHandle,
    game_id: String,
    mapping: MappingInput,
) -> CmdResult<View> {
    let id = game_id.clone();
    let result = blocking(&app, move |state| {
        save_mapping(state, &id, mapping)?;
        view(state, &id)
    })
    .await?;
    changed(&app, Some(&game_id));
    Ok(result)
}

#[tauri::command]
pub async fn save_backups_remove_mapping(
    app: AppHandle,
    game_id: String,
    mapping_id: String,
) -> CmdResult<View> {
    let id = game_id.clone();
    let result = blocking(&app, move |state| {
        backups::remove_mapping(&state.db.lock(), &id, &mapping_id)?;
        view(state, &id)
    })
    .await?;
    changed(&app, Some(&game_id));
    Ok(result)
}

#[tauri::command]
pub async fn save_backups_set_override(
    app: AppHandle,
    game_id: String,
    value: String,
) -> CmdResult<View> {
    let choice = match value.as_str() {
        "default" => None,
        "on" => Some(true),
        "off" => Some(false),
        _ => return Err("Unknown choice for automatic backups.".into()),
    };
    let id = game_id.clone();
    let result = blocking(&app, move |state| {
        backups::set_override(&state.db.lock(), &id, choice)?;
        view(state, &id)
    })
    .await?;
    changed(&app, Some(&game_id));
    Ok(result)
}

#[derive(Default)]
struct Made {
    created: usize,
    unchanged: usize,
    warning: Option<String>,
}

fn plural(count: usize, one: &str) -> String {
    format!("{count} {one}{}", if count == 1 { "" } else { "s" })
}

fn back_up(
    state: &AppState,
    game_id: &str,
    only: Option<&str>,
    reason: Reason,
    ctl: &Ctl,
) -> Result<(Made, Finish)> {
    let (game, mappings, prefs) = {
        let conn = state.db.lock();
        (
            db::get_game(&conn, game_id)?.ok_or_else(|| anyhow!("Game not found."))?,
            backups::mappings(&conn, game_id)?,
            backups::prefs(&conn)?,
        )
    };
    let chosen: Vec<Mapping> = mappings
        .into_iter()
        .filter(|m| m.enabled && only.is_none_or(|id| m.id == id))
        .collect();
    if chosen.is_empty() {
        bail!("No save folder is turned on for this game.");
    }
    if restore::journals(&state.data_dir)?
        .iter()
        .any(|j| chosen.iter().any(|m| m.id == j.mapping_id))
    {
        bail!("An earlier restore of this game didn't finish. Undo it or keep its files first.");
    }
    let store = Store::open(&state.data_dir, &prefs)?;
    let mut made = Made::default();
    let mut notes: Vec<String> = Vec::new();
    let mut failed: Vec<String> = Vec::new();
    for mapping in &chosen {
        let route = mapping
            .route_key
            .as_ref()
            .and_then(|key| game.routes.iter().find(|r| db::route_identity(r) == *key));
        let known = route.and_then(detection::store_id);
        let request = Request {
            title: game.title.clone(),
            source_id: known.map(|(store, _)| store.to_string()),
            app_id: known.map(|(_, id)| id.to_string()),
            route_label: route.map(crate::links::route_display),
            ..Default::default()
        };
        match backups::capture(&state.db, &store, mapping, reason, &request, ctl) {
            Ok(Captured::Stored { links, .. }) => {
                made.created += 1;
                if links > 0 {
                    notes.push(format!(
                        "Left out of {}: {}.",
                        mapping.label,
                        plural(links, "linked item")
                    ));
                }
            }
            Ok(Captured::Unchanged) => made.unchanged += 1,
            Ok(Captured::Empty) => {
                failed.push(format!("{}: there are no save files yet.", mapping.label))
            }
            Err(e) if e.is::<files::Cancelled>() => return Err(e),
            Err(e) => failed.push(format!("{}: {e:#}", mapping.label)),
        }
    }
    if made.created > 0 && restore::has_unreadable(&state.data_dir) {
        notes.push("Old backups weren't cleaned up, because the record of an unfinished restore can't be read.".into());
    } else if made.created > 0 {
        match backups::apply_retention(
            &state.db,
            &store,
            &prefs,
            &restore::needed(&state.data_dir)?,
        ) {
            Ok(true) => notes.push(
                "Save backups use more than your storage budget. Pinned backups and the newest one of each game are kept.".into(),
            ),
            Ok(false) => {}
            Err(e) => {
                log::warn!("Old save backups could not be cleaned up: {e:#}");
                notes.push("Old backups could not be cleaned up.".into());
            }
        }
    }
    if !failed.is_empty() {
        let done = if made.created > 0 {
            format!("{} made. ", plural(made.created, "backup"))
        } else {
            String::new()
        };
        bail!("{done}{}", failed.join(" "));
    }
    if reason == Reason::Manual && state.tracker.sessions().contains(game_id) {
        notes.push("The game was running, so its latest progress may not be saved yet.".into());
    }
    made.warning = (!notes.is_empty()).then(|| notes.join(" "));
    let finish = if made.created == 0 {
        Finish {
            state: "unchanged",
            message: Some("Nothing changed since the last backup.".into()),
        }
    } else {
        let mut text = "Backup finished.".to_string();
        if let Some(warning) = &made.warning {
            text = format!("{text} {warning}");
        }
        Finish::done(text)
    };
    Ok((made, finish))
}

#[derive(Serialize)]
pub struct Outcome {
    view: View,
    created: usize,
    unchanged: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    warning: Option<String>,
}

#[tauri::command]
pub async fn save_backups_create(
    app: AppHandle,
    game_id: String,
    mapping_id: Option<String>,
) -> CmdResult<Outcome> {
    let id = game_id.clone();
    let made = run(&app, &game_id, "backup", false, move |state, ctl| {
        back_up(state, &id, mapping_id.as_deref(), Reason::Manual, ctl)
    })
    .await
    .map_err(err)?;
    Ok(Outcome {
        view: blocking(&app, move |state| view(state, &game_id)).await?,
        created: made.created,
        unchanged: made.unchanged,
        warning: made.warning,
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileRow {
    root_id: String,
    path: String,
    bytes: u64,
    modified_at: i64,
}

#[derive(Serialize)]
pub struct FileList {
    files: Vec<FileRow>,
    total: usize,
}

const MAX_LISTED: usize = 5_000;

#[tauri::command]
pub async fn save_backups_files(app: AppHandle, snapshot_id: String) -> CmdResult<FileList> {
    blocking(&app, move |state| {
        let prefs = {
            let conn = state.db.lock();
            backups::snapshot(&conn, &snapshot_id)?;
            backups::prefs(&conn)?
        };
        let manifest = Store::open(&state.data_dir, &prefs)?.manifest(&snapshot_id)?;
        Ok(FileList {
            total: manifest.files.len(),
            files: manifest
                .files
                .into_iter()
                .take(MAX_LISTED)
                .map(|f| FileRow {
                    root_id: f.root,
                    path: f.path,
                    bytes: f.size,
                    modified_at: f.modified,
                })
                .collect(),
        })
    })
    .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    #[serde(flatten)]
    plan: Plan,
    running: GameState,
    #[serde(skip_serializing_if = "Option::is_none")]
    running_detail: Option<String>,
}

#[tauri::command]
pub async fn save_backups_preview_restore(
    app: AppHandle,
    snapshot_id: String,
    mapping_id: String,
    folders: Option<restore::Folders>,
) -> CmdResult<Preview> {
    blocking(&app, move |state| {
        let prefs = backups::prefs(&state.db.lock())?;
        let store = Store::open(&state.data_dir, &prefs)?;
        let never = AtomicBool::new(false);
        let ctl = Ctl {
            cancel: &never,
            progress: &|_, _, _| {},
        };
        let mut plan = restore::plan(
            &state.db,
            &store,
            &snapshot_id,
            &mapping_id,
            folders.as_ref(),
            &ctl,
        )?;
        plan.files
            .sort_by_key(|f| f.action == restore::Action::Same);
        plan.files.truncate(MAX_LISTED);
        let (running, running_detail) = run_state(state, &plan.snapshot.game_id);
        Ok(Preview {
            plan,
            running,
            running_detail,
        })
    })
    .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Confirmation {
    plan_id: String,
    confirmed_closed: bool,
    different_route: bool,
    #[serde(default)]
    folders: Option<restore::Folders>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreOutcome {
    view: View,
    restored: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pre_restore_id: Option<String>,
}

#[tauri::command]
pub async fn save_backups_restore(
    app: AppHandle,
    state: State<'_, AppState>,
    snapshot_id: String,
    mapping_id: String,
    confirmation: Confirmation,
) -> CmdResult<RestoreOutcome> {
    let game_id = backups::snapshot(&state.db.lock(), &snapshot_id)
        .map_err(err)?
        .game_id;
    let id = game_id.clone();
    let done = run(&app, &game_id, "restore", false, move |state, ctl| {
        not_running(state, &id, confirmation.confirmed_closed)?;
        let prefs = backups::prefs(&state.db.lock())?;
        let store = Store::open(&state.data_dir, &prefs)?;
        let done = restore::restore(
            &Place {
                db: &state.db,
                store: &store,
                data_dir: &state.data_dir,
            },
            &snapshot_id,
            &mapping_id,
            &Confirmed {
                plan_id: &confirmation.plan_id,
                different_route: confirmation.different_route,
                folders: confirmation.folders.as_ref(),
            },
            ctl,
            &|| not_running(state, &id, confirmation.confirmed_closed),
        )?;
        let text = format!("{} restored.", plural(done.restored, "file"));
        Ok((done, Finish::done(text)))
    })
    .await
    .map_err(err)?;
    Ok(RestoreOutcome {
        view: blocking(&app, move |state| view(state, &game_id)).await?,
        restored: done.restored,
        pre_restore_id: done.pre_restore_id,
    })
}

#[tauri::command]
pub async fn save_backups_recover(app: AppHandle, id: String, action: String) -> CmdResult<View> {
    let undo = match action.as_str() {
        "undo" => true,
        "keep" => false,
        _ => return Err("Unknown choice.".into()),
    };
    let journal = {
        let id = id.clone();
        blocking(&app, move |state| {
            restore::journals(&state.data_dir)?
                .into_iter()
                .find(|j| j.id == id)
                .ok_or_else(|| anyhow!("That restore no longer needs attention."))
        })
        .await?
    };
    let game_id = blocking(&app, move |state| {
        let conn = state.db.lock();
        Ok(backups::mapping(&conn, &journal.mapping_id)
            .map(|m| m.game_id)
            .unwrap_or(journal.game_id))
    })
    .await?;
    let owner = game_id.clone();
    run(&app, &game_id, "restore", false, move |state, ctl| {
        if !undo {
            restore::keep(&state.data_dir, &id)?;
            return Ok(((), Finish::done("The restored files were kept.")));
        }
        not_running(state, &owner, true)?;
        let prefs = backups::prefs(&state.db.lock())?;
        let store = Store::open(&state.data_dir, &prefs)?;
        let undone = restore::recover(&state.data_dir, &store, &id, ctl)?;
        let mut text = "The files from before the restore are back.".to_string();
        if !undone.left.is_empty() {
            text = format!(
                "{text} {} changed since and were left alone.",
                plural(undone.left.len(), "file")
            );
        }
        Ok(((), Finish::done(text)))
    })
    .await
    .map_err(err)?;
    blocking(&app, move |state| view(state, &game_id)).await
}

#[tauri::command]
pub async fn save_backups_update(
    app: AppHandle,
    snapshot_id: String,
    label: Option<String>,
    pinned: bool,
) -> CmdResult<View> {
    let result = blocking(&app, move |state| {
        let game_id = {
            let conn = state.db.lock();
            backups::update_snapshot(&conn, &snapshot_id, label.as_deref(), pinned)?;
            backups::snapshot(&conn, &snapshot_id)?.game_id
        };
        view(state, &game_id)
    })
    .await?;
    changed(&app, Some(&result.game_id));
    Ok(result)
}

fn delete_all(state: &AppState, ids: &[String]) -> Result<()> {
    let prefs = backups::prefs(&state.db.lock())?;
    let store = Store::open(&state.data_dir, &prefs)?;
    let needed = restore::needed(&state.data_dir)?;
    for id in ids {
        backups::delete_snapshot(&state.db, &store, id, &needed)?;
    }
    Ok(())
}

#[tauri::command]
pub async fn save_backups_delete(
    app: AppHandle,
    state: State<'_, AppState>,
    snapshot_ids: Vec<String>,
) -> CmdResult<View> {
    let _gate = state
        .save_backups
        .gate
        .try_lock()
        .map_err(|_| BUSY.to_string())?;
    let game_id = {
        let conn = state.db.lock();
        let mut owners = HashSet::new();
        for id in &snapshot_ids {
            owners.insert(backups::snapshot(&conn, id).map_err(err)?.game_id);
        }
        let mut owners = owners.into_iter();
        match (owners.next(), owners.next()) {
            (Some(id), None) => id,
            _ => return Err("Choose backups of one game.".into()),
        }
    };
    let id = game_id.clone();
    let result = blocking(&app, move |state| {
        delete_all(state, &snapshot_ids)?;
        view(state, &id)
    })
    .await;
    changed(&app, Some(&game_id));
    result
}

#[tauri::command]
pub async fn save_backups_delete_game(
    app: AppHandle,
    state: State<'_, AppState>,
    game_id: String,
) -> CmdResult<()> {
    let _gate = state
        .save_backups
        .gate
        .try_lock()
        .map_err(|_| BUSY.to_string())?;
    let id = game_id.clone();
    let result = blocking(&app, move |state| {
        let ids: Vec<String> = backups::snapshots(&state.db.lock(), Some(&id))?
            .into_iter()
            .map(|s| s.id)
            .collect();
        delete_all(state, &ids)?;
        let conn = state.db.lock();
        for mapping in backups::mappings(&conn, &id)? {
            backups::remove_mapping(&conn, &id, &mapping.id)?;
        }
        backups::set_override(&conn, &id, None)
    })
    .await;
    changed(&app, Some(&game_id));
    result
}

fn export_name(title: &str, created_at: i64) -> String {
    let clean: String = title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || " -_'&()".contains(c) {
                c
            } else {
                ' '
            }
        })
        .collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean: String = clean.chars().take(80).collect();
    let title = if clean.is_empty() { "Game" } else { &clean };
    let day = crate::sessions::format_day(created_at, 0);
    format!("{title} saves {day}.zip")
}

#[tauri::command]
pub async fn save_backups_export(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    snapshot_id: String,
) -> CmdResult<Option<String>> {
    let snapshot = backups::snapshot(&state.db.lock(), &snapshot_id).map_err(err)?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    window
        .dialog()
        .file()
        .set_parent(&window)
        .set_file_name(export_name(&snapshot.game_title, snapshot.created_at))
        .add_filter(crate::messages::word("Save backup"), &["zip"])
        .save_file(move |path| {
            let _ = tx.send(path);
        });
    let Some(mut path) = rx.await.ok().flatten().and_then(|p| p.into_path().ok()) else {
        return Ok(None);
    };
    if !path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
    {
        let mut name = path.file_name().unwrap_or_default().to_os_string();
        name.push(".zip");
        path.set_file_name(name);
        if path.exists() {
            return Err(format!(
                "{} already exists. Choose another name.",
                path.display()
            ));
        }
    }
    let shown = path.to_string_lossy().into_owned();
    run(
        &app,
        &snapshot.game_id,
        "export",
        false,
        move |state, ctl| {
            let prefs = backups::prefs(&state.db.lock())?;
            let store = Store::open(&state.data_dir, &prefs)?;
            save_archive::export(&store, &snapshot_id, &path, ctl)?;
            Ok(((), Finish::done(format!("Exported to {}", path.display()))))
        },
    )
    .await
    .map_err(err)?;
    Ok(Some(shown))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportOutcome {
    view: View,
    snapshot_id: String,
    origin_title: String,
    same_game: bool,
}

fn same_game(game: &Game, origin: &files::ManifestGame) -> bool {
    match (&origin.source_id, &origin.app_id) {
        (Some(store), Some(app_id)) => game
            .routes
            .iter()
            .filter_map(detection::store_id)
            .any(|(s, id)| s == store && id == app_id),
        _ => crate::catalog::title_key(&game.title) == crate::catalog::title_key(&origin.title),
    }
}

#[tauri::command]
pub async fn save_backups_import(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    game_id: String,
) -> CmdResult<Option<ImportOutcome>> {
    let game = db::get_game(&state.db.lock(), &game_id)
        .map_err(err)?
        .ok_or("Game not found.")?;
    let Some(archive) = crate::commands::pick_file(&window, "Save backup", &["zip"]).await else {
        return Ok(None);
    };
    let owner = game.clone();
    let imported = run(&app, &game_id, "import", false, move |state, ctl| {
        let prefs = backups::prefs(&state.db.lock())?;
        let store = Store::open(&state.data_dir, &prefs)?;
        let imported =
            save_archive::import(&state.db, &store, &archive, &owner.id, &owner.title, ctl)?;
        Ok((
            imported,
            Finish::done("Backup imported. Nothing was restored yet."),
        ))
    })
    .await
    .map_err(err)?;
    Ok(Some(ImportOutcome {
        view: blocking(&app, move |state| view(state, &game_id)).await?,
        snapshot_id: imported.snapshot.id,
        origin_title: crate::validation::display_text(&imported.origin.title, 200),
        same_game: same_game(&game, &imported.origin),
    }))
}

#[tauri::command]
pub async fn save_backups_cancel(state: State<'_, AppState>, job_id: String) -> CmdResult<()> {
    if let Some(active) = lock(&state.save_backups.active)
        .as_ref()
        .filter(|a| a.job.id == job_id && a.job.cancellable)
    {
        active.cancel.store(true, Ordering::SeqCst);
    }
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SettingsView {
    location: String,
    custom_location: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    previous_location: Option<String>,
    automatic: bool,
    keep: u32,
    budget_mb: u64,
    notify_success: bool,
    notify_failure: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GameTotal {
    game_id: String,
    title: String,
    in_library: bool,
    snapshots: usize,
    bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_backup_at: Option<i64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    settings: SettingsView,
    total_bytes: u64,
    snapshots: usize,
    games: Vec<GameTotal>,
    available: bool,
    over_budget: bool,
    tracking_off: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    job: Option<Job>,
}

fn overview(state: &AppState) -> Result<Overview> {
    let (prefs, snapshots, titles, settings) = {
        let conn = state.db.lock();
        let titles: BTreeMap<String, String> = db::all_games(&conn)?
            .into_iter()
            .map(|g| (g.id, g.title))
            .collect();
        (
            backups::prefs(&conn)?,
            backups::snapshots(&conn, None)?,
            titles,
            db::get_settings(&conn)?,
        )
    };
    let store = Store::peek(&state.data_dir, &prefs);
    let snapshots = backups::with_presence(store.as_ref(), snapshots);
    let mut games: BTreeMap<String, GameTotal> = BTreeMap::new();
    for s in &snapshots {
        let title = titles.get(&s.game_id);
        let entry = games.entry(s.game_id.clone()).or_insert_with(|| GameTotal {
            game_id: s.game_id.clone(),
            title: title.unwrap_or(&s.game_title).clone(),
            in_library: title.is_some(),
            snapshots: 0,
            bytes: 0,
            last_backup_at: None,
        });
        entry.snapshots += 1;
        if !s.missing {
            entry.bytes += s.bytes;
        }
        if is_own_backup(s) {
            entry.last_backup_at = entry.last_backup_at.max(Some(s.created_at));
        }
    }
    let mut games: Vec<GameTotal> = games.into_values().collect();
    games.sort_by_key(|g| g.title.to_lowercase());
    let total_bytes = games.iter().map(|g| g.bytes).sum();
    Ok(Overview {
        available: store.is_some(),
        over_budget: backups::budget_of(&prefs).is_some_and(|b| total_bytes > b),
        total_bytes,
        snapshots: snapshots.len(),
        games,
        tracking_off: !settings.tracking,
        message: None,
        job: state.save_backups.job(),
        settings: SettingsView {
            location: prefs.location.clone().unwrap_or_else(|| {
                backups::default_dir(&state.data_dir)
                    .to_string_lossy()
                    .into_owned()
            }),
            custom_location: prefs.location.is_some(),
            previous_location: prefs.previous,
            automatic: prefs.automatic,
            keep: prefs.keep,
            budget_mb: prefs.budget_mb,
            notify_success: prefs.notify_success,
            notify_failure: prefs.notify_failure,
        },
    })
}

#[tauri::command]
pub async fn save_backups_overview(app: AppHandle) -> CmdResult<Overview> {
    blocking(&app, overview).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SettingsPatch {
    #[serde(default)]
    automatic: Option<bool>,
    #[serde(default)]
    keep: Option<u32>,
    #[serde(default)]
    budget_mb: Option<u64>,
    #[serde(default)]
    notify_success: Option<bool>,
    #[serde(default)]
    notify_failure: Option<bool>,
}

#[tauri::command]
pub async fn save_backups_set_settings(
    app: AppHandle,
    settings: SettingsPatch,
) -> CmdResult<Overview> {
    let result = blocking(&app, move |state| {
        {
            let conn = state.db.lock();
            let old = backups::prefs(&conn)?;
            backups::put_prefs(
                &conn,
                &Prefs {
                    automatic: settings.automatic.unwrap_or(old.automatic),
                    keep: settings.keep.unwrap_or(old.keep),
                    budget_mb: settings.budget_mb.unwrap_or(old.budget_mb),
                    notify_success: settings.notify_success.unwrap_or(old.notify_success),
                    notify_failure: settings.notify_failure.unwrap_or(old.notify_failure),
                    ..old
                },
            )?;
        }
        overview(state)
    })
    .await?;
    changed(&app, None);
    Ok(result)
}

fn new_location(state: &AppState, picked: &Path) -> Result<PathBuf> {
    if !picked.is_absolute() || !picked.is_dir() {
        bail!("Choose an existing folder.");
    }
    let target = if Store::is_store(picked) {
        picked.to_path_buf()
    } else {
        picked.join(FOLDER_NAME)
    };
    let own = detection::key(&target.to_string_lossy());
    let real = detection::resolved(picked).map(|p| {
        if target.as_path() == picked {
            p
        } else {
            detection::key(&Path::new(&p).join(FOLDER_NAME).to_string_lossy())
        }
    });
    let within = |a: &str, b: &str| tracker::is_within(a, b) || tracker::is_within(b, a);
    let overlaps = |other: &Path| {
        within(&detection::key(&other.to_string_lossy()), &own)
            || detection::resolved(other)
                .zip(real.as_deref())
                .is_some_and(|(a, b)| within(&a, b))
    };
    let prefs = backups::prefs(&state.db.lock())?;
    let current = prefs
        .location
        .clone()
        .map_or_else(|| backups::default_dir(&state.data_dir), PathBuf::from);
    if overlaps(&current) {
        bail!("That is the current backup location, or it is inside it. Choose another folder.");
    }
    if let Ok(windows) = std::env::var("SystemRoot") {
        if tracker::is_within(&detection::key(&windows), &own) {
            bail!("Backups can't be stored in a Windows folder.");
        }
    }
    let conn = state.db.lock();
    for game in db::all_games(&conn)? {
        for mapping in backups::mappings(&conn, &game.id)? {
            if mapping.roots.iter().any(|r| overlaps(Path::new(&r.path))) {
                bail!(
                    "That folder is part of the save folder of {}. Backups can't be stored there.",
                    game.title
                );
            }
        }
    }
    drop(conn);
    let used = std::fs::read_dir(&target).is_ok_and(|mut e| e.next().is_some());
    if used && !Store::is_store(&target) {
        bail!(
            "{} already exists and has other files in it.",
            target.display()
        );
    }
    Ok(target)
}

fn move_store(state: &AppState, target: &Path, ctl: &Ctl) -> Result<()> {
    let prefs = backups::prefs(&state.db.lock())?;
    let store = Store::open(&state.data_dir, &prefs)?;
    backups::check_target(&state.db, target)?;
    let fresh = !target
        .try_exists()
        .with_context(|| format!("The folder {} could not be read", target.display()))?;
    let next = match backups::copy_store(&store, target, ctl) {
        Ok(next) => next,
        Err(e) => {
            if fresh && target.exists() {
                if let Err(e) = std::fs::remove_dir_all(target) {
                    log::warn!("Could not remove an unfinished copy of the save backups: {e}");
                }
            }
            return Err(e);
        }
    };
    backups::adopt_unknown(&state.db, &next)?;
    let default = backups::default_dir(&state.data_dir);
    let to_default =
        detection::key(&default.to_string_lossy()) == detection::key(&target.to_string_lossy());
    let conn = state.db.lock();
    let latest = backups::prefs(&conn)?;
    backups::put_prefs(
        &conn,
        &Prefs {
            location: (!to_default).then(|| target.to_string_lossy().into_owned()),
            previous: Some(store.dir.to_string_lossy().into_owned()),
            ..latest
        },
    )
}

#[tauri::command]
pub async fn save_backups_move_storage(
    app: AppHandle,
    window: WebviewWindow,
) -> CmdResult<Option<Overview>> {
    let Some(picked) = pick_folder(&window).await else {
        return Ok(None);
    };
    run(&app, "", "move", false, move |state, ctl| {
        let target = new_location(state, &picked)?;
        move_store(state, &target, ctl)?;
        Ok(((), Finish::done("Backups moved.")))
    })
    .await
    .map_err(err)?;
    blocking(&app, overview).await.map(Some)
}

#[tauri::command]
pub async fn save_backups_remove_old_storage(
    app: AppHandle,
    state: State<'_, AppState>,
) -> CmdResult<Overview> {
    let _gate = state
        .save_backups
        .gate
        .try_lock()
        .map_err(|_| BUSY.to_string())?;
    let result = blocking(&app, |state| {
        let prefs = backups::prefs(&state.db.lock())?;
        let old = prefs
            .previous
            .clone()
            .ok_or_else(|| anyhow!("There is no old backup location."))?;
        let store = Store::open(&state.data_dir, &prefs)?;
        let never = AtomicBool::new(false);
        let ctl = Ctl {
            cancel: &never,
            progress: &|_, _, _| {},
        };
        let removed = backups::remove_old_store(&state.db, Path::new(&old), &store, &ctl)?;
        let latest = backups::prefs(&state.db.lock())?;
        backups::put_prefs(
            &state.db.lock(),
            &Prefs {
                previous: None,
                ..latest
            },
        )?;
        let message = match removed {
            backups::OldCopy::Deleted => None,
            backups::OldCopy::Gone => Some(format!("The folder {old} no longer exists, so there was nothing to delete.")),
            backups::OldCopy::Kept(count) => Some(format!(
                "The old location had {} that the current location doesn't have, so GameLobbies kept them in {old}. All other old copies were deleted. If you don't need them, delete that folder yourself.",
                plural(count, "backup"),
            )),
        };
        Ok(Overview {
            message,
            ..overview(state)?
        })
    })
    .await;
    changed(&app, None);
    result
}

#[tauri::command]
pub async fn save_backups_open_folder(app: AppHandle) -> CmdResult<()> {
    let dir = blocking(&app, |state| {
        let prefs = backups::prefs(&state.db.lock())?;
        Ok(Store::open(&state.data_dir, &prefs)?.dir)
    })
    .await?;
    crate::platform::shell_open(dir.to_string_lossy().into_owned())
        .await
        .map_err(err)
}

pub fn start(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let _gate = state.save_backups.gate.lock().await;
        let result = blocking(&app, |state| {
            backups::interrupt_jobs(&state.db.lock())?;
            let (prefs, mappings) = {
                let conn = state.db.lock();
                (backups::prefs(&conn)?, backups::all_mappings(&conn)?)
            };
            restore::sweep(&state.data_dir, &mappings);
            match Store::peek(&state.data_dir, &prefs) {
                Some(store) if Store::is_store(&store.dir) => {
                    backups::clean_up(&state.db, &Store::open(&state.data_dir, &prefs)?)
                }
                _ => Ok(()),
            }
        })
        .await;
        if let Err(e) = result {
            log::warn!("Save backups could not be checked at start-up: {e}");
        }
    });
}

struct Pending<'a>(&'a SaveBackupsState, String);

impl Drop for Pending<'_> {
    fn drop(&mut self) {
        lock(&self.0.pending).remove(&self.1);
    }
}

pub fn after_sessions(app: &AppHandle, ended: Vec<String>) {
    for game_id in ended {
        let state = app.state::<AppState>();
        if !lock(&state.save_backups.pending).insert(game_id.clone()) {
            continue;
        }
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let state = app.state::<AppState>();
            let _pending = Pending(&state.save_backups, game_id.clone());
            automatic_backup(&app, &game_id).await;
        });
    }
}

fn wants_automatic(state: &AppState, game_id: &str) -> Result<Option<(Game, Prefs)>> {
    let (game, prefs, choice, mapped) = {
        let conn = state.db.lock();
        let Some(game) = db::get_game(&conn, game_id)? else {
            return Ok(None);
        };
        (
            game,
            backups::prefs(&conn)?,
            backups::game_override(&conn, game_id)?,
            backups::mappings(&conn, game_id)?,
        )
    };
    let emulated = game.routes.iter().any(is_emulated);
    if !automatic(&prefs, choice, emulated) {
        return Ok(None);
    }
    if mapped.is_empty() {
        let found: Vec<Candidate> = candidates(state, game_id)?
            .into_iter()
            .filter(|c| c.confidence == Confidence::Exact)
            .collect();
        let [only] = found.as_slice() else {
            return Ok(None);
        };
        use_found(state, game_id, only)?;
    } else if !mapped.iter().any(|m| m.enabled) {
        return Ok(None);
    }
    Ok(Some((game, prefs)))
}

async fn automatic_backup(app: &AppHandle, game_id: &str) {
    tokio::time::sleep(SETTLE).await;
    let id = game_id.to_string();
    let (game, prefs) = match blocking(app, move |state| wants_automatic(state, &id)).await {
        Ok(Some(found)) => found,
        Ok(None) => return,
        Err(e) => return log::warn!("An automatic save backup could not start: {e}"),
    };
    let notify = |kind: &str, message: &str| {
        let wanted = if kind == "saved" {
            prefs.notify_success
        } else {
            prefs.notify_failure
        };
        if wanted {
            let _ = app.emit(
                "save-backups:notice",
                Notice {
                    game_id,
                    title: &game.title,
                    kind,
                    message,
                },
            );
        }
    };
    for attempt in 0..=MAX_RETRIES {
        let id = game_id.to_string();
        let running = blocking(app, move |state| Ok(run_state(state, &id))).await;
        let (now, detail) = running.unwrap_or((GameState::Unknown, None));
        if now == GameState::Closed {
            break;
        }
        let reason = format!(
            "The automatic backup is waiting until the game has closed. {}",
            detail.unwrap_or_default()
        );
        let last = attempt == MAX_RETRIES;
        let text = if last {
            "The automatic backup was skipped because GameLobbies couldn't confirm that the game has closed. Use Back up now when it's closed.".to_string()
        } else {
            reason
        };
        if attempt == 0 || last {
            let state = app.state::<AppState>();
            let job = uuid::Uuid::new_v4().to_string();
            let conn = state.db.lock();
            let stored = backups::start_job(&conn, &job, game_id, "backup")
                .and_then(|()| backups::finish_job(&conn, &job, "deferred", Some(&text)));
            drop(conn);
            if let Err(e) = stored {
                log::warn!("Could not store why a save backup waits: {e:#}");
            }
            changed(app, Some(game_id));
        }
        if last {
            return notify("deferred", &text);
        }
        tokio::time::sleep(RETRY).await;
    }
    let id = game_id.to_string();
    let result = run(app, game_id, "backup", true, move |state, ctl| {
        if run_state(state, &id).0 != GameState::Closed {
            return Ok((
                None,
                Finish {
                    state: "deferred",
                    message: Some(
                        "The game may be running again. It is backed up after the next session."
                            .into(),
                    ),
                },
            ));
        }
        back_up(state, &id, None, Reason::GameClosed, ctl).map(|(made, f)| (Some(made), f))
    })
    .await;
    match result {
        Ok(Some(made)) if made.created > 0 => notify(
            "saved",
            made.warning.as_deref().unwrap_or("Saves backed up."),
        ),
        Ok(_) => {}
        Err(e) if e.is::<files::Cancelled>() => {}
        Err(e) => notify("failed", &format!("{e:#}")),
    }
    log::debug!("Automatic save backup finished at {}.", now_ms());
}

#[cfg(test)]
#[path = "save_backup_commands.tests.rs"]
mod tests;
