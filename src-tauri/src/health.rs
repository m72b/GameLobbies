// Library health: launch routes whose files are gone, and duplicate games or routes, stored as
// `scan_review` items with keys built from what they are about (a check refreshes open items;
// resolved ones stay resolved).
// Nothing here lets renderer text become a route's executable, target, arguments or install path:
// a repair uses a path the Rust search found (and re-checks when applied) or one chosen in a native
// picker, after `check_replacement`. Nothing deletes a file on disk.

use crate::db::{self, Db};
use crate::local::{self, LOCAL_SOURCE, ROM_SOURCE};
use crate::localscan::{key_of, path_key};
use crate::review::{self, ReviewItem};
use crate::roots::{self, LibraryRoot};
use crate::tracker::is_within;
use crate::types::{Game, GameRoute};
use anyhow::{anyhow, bail, Result};
use regex::Regex;
use rusqlite::{params, Connection};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

pub const MISSING_FILE: &str = "missing-file";
pub const HEALTH_DUPLICATE: &str = "health-duplicate";
pub const DUPLICATE_ROUTE: &str = "duplicate-route";
pub const KINDS: [&str; 3] = [MISSING_FILE, HEALTH_DUPLICATE, DUPLICATE_ROUTE];

const MAX_CANDIDATES: usize = 5;
const SEARCH_MAX_ENTRIES: usize = 400_000;
const SEARCH_MAX_DEPTH: usize = 12;
const SEARCH_BUDGET: Duration = Duration::from_secs(20);

pub static RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[derive(Serialize, Debug, Default, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HealthSummary {
    pub missing: usize,
    pub offline: usize,
    pub with_suggestions: usize,
    pub duplicate_games: usize,
    pub duplicate_routes: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    Present,
    Missing,
    DriveNotConnected,
}

pub fn volume_root(path: &Path) -> Option<PathBuf> {
    use std::path::Component;
    let mut root = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => root.push(prefix.as_os_str()),
            Component::RootDir => {
                root.push(component.as_os_str());
                return Some(root);
            }
            _ => return None,
        }
    }
    None
}

pub fn presence(path: &Path) -> Presence {
    let long = crate::platform::long_path(path);
    if long.exists() {
        return Presence::Present;
    }
    match volume_root(&long) {
        Some(root) if !root.exists() => Presence::DriveNotConnected,
        _ => Presence::Missing,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Subject {
    pub path: String,
    pub folder: bool,
}

pub fn subject_of(route: &GameRoute) -> Option<Subject> {
    if route.installed != Some(true) {
        return None;
    }
    if crate::launchers::is_launcher_route(route) {
        let target = route.launch_target.trim();
        return crate::emulators::drive_path_ok(target).then(|| Subject {
            path: target.to_string(),
            folder: route.install_path.as_deref().map(str::trim) == Some(target),
        });
    }
    if !(route.source_id == ROM_SOURCE || route.source_id == LOCAL_SOURCE) {
        return None;
    }
    let target = route.launch_target.trim();
    if !target.contains("://") && Path::new(target).is_absolute() {
        return Some(Subject {
            path: target.to_string(),
            folder: Path::new(target).extension().is_none(),
        });
    }
    let install = route.install_path.as_deref().map(str::trim)?;
    (Path::new(install).is_absolute()).then(|| Subject {
        path: install.to_string(),
        folder: true,
    })
}

#[derive(Debug, Clone)]
pub struct MissingRoute {
    pub game_id: String,
    pub title: String,
    pub route_id: String,
    pub source_id: String,
    pub system: Option<String>,
    pub subject: Subject,
    pub offline: bool,
}

impl MissingRoute {
    fn key(&self) -> String {
        let path = path_key(&self.subject.path).unwrap_or_else(|| self.subject.path.to_lowercase());
        format!("{MISSING_FILE}:{}:{path}", self.game_id)
    }

    fn file_name(&self) -> String {
        Path::new(&self.subject.path)
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    }
}

pub fn find_missing(games: &[Game]) -> Vec<MissingRoute> {
    let mut out = Vec::new();
    for game in games {
        for route in &game.routes {
            let Some(subject) = subject_of(route) else {
                continue;
            };
            let offline = match presence(Path::new(&subject.path)) {
                Presence::Present => continue,
                Presence::Missing => false,
                Presence::DriveNotConnected => true,
            };
            out.push(MissingRoute {
                game_id: game.id.clone(),
                title: game.title.clone(),
                route_id: db::route_identity(route),
                source_id: route.source_id.clone(),
                system: route.system.clone(),
                subject,
                offline,
            });
        }
    }
    out
}

fn search_roots(
    roots: &[LibraryRoot],
    wanted: &HashMap<String, bool>,
    budget: Duration,
) -> HashMap<String, Vec<PathBuf>> {
    let mut found: HashMap<String, Vec<PathBuf>> = HashMap::new();
    if wanted.is_empty() {
        return found;
    }
    let started = Instant::now();
    let mut visited = 0usize;
    for root in roots.iter().filter(|r| r.enabled && r.kind == "games") {
        let base = crate::platform::long_path(Path::new(&root.path));
        let mut stack = vec![(base, 0usize)];
        while let Some((dir, depth)) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                visited += 1;
                if visited > SEARCH_MAX_ENTRIES || started.elapsed() > budget {
                    return found;
                }
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                if crate::storage::is_reparse(&meta) {
                    continue;
                }
                let kind = meta.file_type();
                let name = entry.file_name().to_string_lossy().to_lowercase();
                if let Some(&want_folder) = wanted.get(&name) {
                    if want_folder == kind.is_dir() {
                        found.entry(name).or_default().push(entry.path());
                    }
                }
                if kind.is_dir() && depth < SEARCH_MAX_DEPTH {
                    stack.push((entry.path(), depth + 1));
                }
            }
        }
    }
    found
}

pub fn find_moved(missing: &[MissingRoute], roots: &[LibraryRoot]) -> HashMap<String, Vec<String>> {
    find_moved_within(missing, roots, SEARCH_BUDGET)
}

fn find_moved_within(
    missing: &[MissingRoute],
    roots: &[LibraryRoot],
    budget: Duration,
) -> HashMap<String, Vec<String>> {
    let wanted: HashMap<String, bool> = missing
        .iter()
        .filter(|m| !m.offline)
        .map(|m| (m.file_name(), m.subject.folder))
        .filter(|(name, _)| !name.is_empty())
        .collect();
    let hits = search_roots(roots, &wanted, budget);
    let mut out = HashMap::new();
    for m in missing.iter().filter(|m| !m.offline) {
        let Some(paths) = hits.get(&m.file_name()) else {
            continue;
        };
        let old_key = path_key(&m.subject.path);
        let old_parent = Path::new(&m.subject.path)
            .parent()
            .and_then(Path::file_name)
            .map(|n| n.to_string_lossy().to_lowercase());
        let mut paths: Vec<&PathBuf> = paths
            .iter()
            .filter(|p| path_key(&p.to_string_lossy()) != old_key)
            .collect();
        paths.sort_by_key(|p| {
            let parent = p
                .parent()
                .and_then(Path::file_name)
                .map(|n| n.to_string_lossy().to_lowercase());
            (parent != old_parent, p.to_string_lossy().len())
        });
        let list: Vec<String> = paths
            .into_iter()
            .take(MAX_CANDIDATES)
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        if !list.is_empty() {
            out.insert(m.key(), list);
        }
    }
    out
}

pub fn check_replacement(original: &Subject, picked: &Path) -> Result<()> {
    if !picked.is_absolute() || crate::tracker::normalize_path(&picked.to_string_lossy()).is_none()
    {
        bail!("Choose a file on a local drive.");
    }
    if original.folder {
        if !picked.is_dir() {
            bail!("Choose a folder.");
        }
        return Ok(());
    }
    if !picked.is_file() {
        bail!("That file doesn't exist.");
    }
    let ext = |p: &Path| {
        p.extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    };
    let (want, got) = (ext(Path::new(&original.path)), ext(picked));
    if want != got {
        bail!(
            "That is a different kind of file (.{got}); this route needs a .{want} file.",
            want = if want.is_empty() { "?" } else { &want }
        );
    }
    Ok(())
}

fn relocated(
    old: &GameRoute,
    subject: &Subject,
    new: &Path,
    fresh: Option<&GameRoute>,
    roots: &[LibraryRoot],
) -> GameRoute {
    let mut route = old.clone();
    let new_text = new.to_string_lossy().into_owned();
    if let Some(fresh) = fresh {
        route.launch_target = fresh.launch_target.clone();
        route.launch_args = fresh.launch_args.clone();
        route.app_id = fresh.app_id.clone();
        route.install_path = fresh.install_path.clone();
    } else if subject.folder {
        if old.app_id.as_deref() == Some(key_of(Path::new(&subject.path)).as_str()) {
            route.app_id = Some(key_of(new));
        }
        if Path::new(old.launch_target.trim()) == Path::new(&subject.path) {
            route.launch_target = new_text.clone();
        }
        route.install_path = Some(new_text);
    } else {
        let old_path = Path::new(&subject.path);
        let install = old
            .install_path
            .as_deref()
            .map(Path::new)
            .and_then(|install| old_path.strip_prefix(install).ok())
            .and_then(|rel| {
                let depth = rel.components().count();
                let mut up = new;
                for _ in 0..depth {
                    up = up.parent()?;
                }
                (new.strip_prefix(up).ok()? == rel).then(|| up.to_path_buf())
            })
            .or_else(|| new.parent().map(Path::to_path_buf));
        let old_install_key = old
            .install_path
            .as_deref()
            .map(|p| key_of(Path::new(p)))
            .unwrap_or_default();
        if old.app_id.as_deref() == Some(key_of(old_path).as_str()) {
            route.app_id = Some(key_of(new));
        } else if old.app_id.as_deref() == Some(old_install_key.as_str()) {
            route.app_id = install.as_deref().map(key_of);
        }
        route.launch_target = new_text;
        route.install_path = install.map(|p| p.to_string_lossy().into_owned());
        if route.source_id == crate::local::LOCAL_SOURCE {
            route.launch_args = None;
        }
    }
    route.installed = Some(true);
    let new_key = key_of(new);
    let states: BTreeMap<String, bool> = roots
        .iter()
        .filter(|r| r.enabled && is_within(&roots::root_key(r), &new_key))
        .map(|r| (db::root_state_key(&r.id), true))
        .collect();
    route.install_states = (!states.is_empty()).then_some(states);
    route
}

// PlayStation account games count as "pc" here: a game owned on PlayStation and on a PC store is
// something the user may want as one entry, unlike two ROMs of different systems.
fn game_systems(game: &Game) -> BTreeSet<String> {
    game.routes
        .iter()
        .map(|r| r.system.clone().unwrap_or_else(|| "pc".into()))
        .collect()
}

static CONSOLE_SUFFIX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)[\s:\-\u{2013}\u{2014}]+(?:for\s+)?(?:ps[45]|playstation\s*[45])(?:\s*(?:&|\+|/|,|and)\s*(?:ps[45]|playstation\s*[45]))*(?:\s+(?:version|edition))?\s*$",
    )
    .unwrap()
});

// Sony often puts the console in the title ("ELDEN RING PS4 & PS5"); other stores never do.
fn duplicate_title_key(game: &Game) -> String {
    if !game
        .routes
        .iter()
        .any(|r| r.source_id == "playstation-account")
    {
        return crate::catalog::title_key(&game.title);
    }
    let plain = crate::catalog::clean_title(&game.title.replace(['\u{2122}', '\u{ae}'], ""));
    let short = CONSOLE_SUFFIX.replace(&plain, "");
    crate::catalog::title_key(if short.trim().is_empty() {
        &plain
    } else {
        &short
    })
}

fn scan_covers(a: &Game, b: &Game) -> bool {
    let local_systems = |g: &Game| -> BTreeSet<String> {
        g.routes
            .iter()
            .filter(|r| {
                (r.source_id == ROM_SOURCE || r.source_id == LOCAL_SOURCE)
                    && r.installed == Some(true)
            })
            .filter_map(|r| r.system.clone())
            .collect()
    };
    !local_systems(a).is_disjoint(&local_systems(b))
}

fn is_path_route(route: &GameRoute) -> bool {
    (route.source_id == ROM_SOURCE || route.source_id == LOCAL_SOURCE)
        && Path::new(route.launch_target.trim()).is_absolute()
        && !route.launch_target.contains("://")
}

#[derive(Debug, Clone, PartialEq)]
pub struct DuplicatePair {
    pub a: String,
    pub b: String,
    pub reasons: BTreeSet<&'static str>,
}

impl DuplicatePair {
    fn key(&self) -> String {
        format!("{HEALTH_DUPLICATE}:{},{}", self.a, self.b)
    }
}

pub fn find_duplicate_games(games: &[Game]) -> Vec<DuplicatePair> {
    let by_id: HashMap<&str, &Game> = games.iter().map(|g| (g.id.as_str(), g)).collect();
    let mut titles: HashMap<String, BTreeSet<&str>> = HashMap::new();
    let mut app_ids: HashMap<String, BTreeSet<&str>> = HashMap::new();
    let mut files: HashMap<String, BTreeSet<&str>> = HashMap::new();
    for game in games {
        let title = duplicate_title_key(game);
        if !title.is_empty() {
            titles.entry(title).or_default().insert(&game.id);
        }
        for route in &game.routes {
            if is_path_route(route) {
                if let Some(key) = path_key(&route.launch_target) {
                    files.entry(key).or_default().insert(&game.id);
                }
            } else if let Some(app) = route.app_id.as_deref().filter(|a| !a.is_empty()) {
                if route.source_id != ROM_SOURCE && route.source_id != LOCAL_SOURCE {
                    app_ids
                        .entry(format!(
                            "{}:{}",
                            route.store.to_lowercase(),
                            app.to_lowercase()
                        ))
                        .or_default()
                        .insert(&game.id);
                }
            }
        }
    }
    let mut pairs: BTreeMap<(String, String), BTreeSet<&'static str>> = BTreeMap::new();
    let mut add = |ids: &BTreeSet<&str>, reason: &'static str| {
        let ids: Vec<&&str> = ids.iter().collect();
        for (i, a) in ids.iter().enumerate() {
            for b in &ids[i + 1..] {
                pairs
                    .entry((a.to_string(), b.to_string()))
                    .or_default()
                    .insert(reason);
            }
        }
    };
    for ids in titles.values().filter(|ids| ids.len() > 1) {
        let ids: BTreeSet<&str> = ids.iter().copied().collect();
        let list: Vec<&str> = ids.iter().copied().collect();
        for (i, a) in list.iter().enumerate() {
            for b in &list[i + 1..] {
                let (ga, gb) = (by_id[a], by_id[b]);
                if !game_systems(ga).is_disjoint(&game_systems(gb)) && !scan_covers(ga, gb) {
                    let mut pair = BTreeSet::new();
                    pair.insert(*a);
                    pair.insert(*b);
                    add(&pair, "title");
                }
            }
        }
    }
    for ids in app_ids.values().filter(|ids| ids.len() > 1) {
        add(ids, "store-id");
    }
    for ids in files.values().filter(|ids| ids.len() > 1) {
        add(ids, "same-file");
    }
    pairs
        .into_iter()
        .map(|((a, b), reasons)| DuplicatePair { a, b, reasons })
        .collect()
}

fn route_target_key(route: &GameRoute) -> String {
    let args = route
        .launch_args
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_lowercase();
    let target = if is_path_route(route) {
        path_key(&route.launch_target).unwrap_or_else(|| route.launch_target.to_lowercase())
    } else if let Some(app) = route.app_id.as_deref().filter(|a| !a.is_empty()) {
        format!("{}:{}", route.store.to_lowercase(), app.to_lowercase())
    } else {
        route.launch_target.trim().to_lowercase()
    };
    format!("{}|{target}|{args}", route.source_id.to_lowercase())
}

pub fn find_duplicate_routes(game: &Game) -> Vec<(String, Vec<usize>)> {
    let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, route) in game.routes.iter().enumerate() {
        groups.entry(route_target_key(route)).or_default().push(i);
    }
    groups.into_iter().filter(|(_, v)| v.len() > 1).collect()
}

fn game_summary(game: &Game) -> Value {
    json!({
        "gameId": game.id,
        "title": game.title,
        "store": game.store,
        "playtimeMinutes": game.playtime_seconds.unwrap_or(game.playtime_minutes * 60) / 60,
        "paths": game.routes.iter().filter(|r| is_path_route(r)).map(|r| r.launch_target.clone()).collect::<Vec<_>>(),
    })
}

fn previous_candidates(conn: &Connection) -> Result<HashMap<String, Vec<String>>> {
    Ok(review::list(conn, false)?
        .into_iter()
        .filter(|i| i.kind == MISSING_FILE)
        .map(|i| {
            let list = i
                .details
                .get("candidates")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(String::from)
                        .collect()
                })
                .unwrap_or_default();
            (item_key(conn, &i.id).unwrap_or_default(), list)
        })
        .collect())
}

fn item_key(conn: &Connection, id: &str) -> Option<String> {
    conn.query_row("SELECT key FROM scan_review WHERE id=?", [id], |r| r.get(0))
        .ok()
}

fn record_duplicates(
    conn: &Connection,
    pairs: &[DuplicatePair],
    by_id: &HashMap<&str, &Game>,
) -> Result<HashSet<String>> {
    let mut keys = HashSet::new();
    for pair in pairs {
        let (Some(a), Some(b)) = (by_id.get(pair.a.as_str()), by_id.get(pair.b.as_str())) else {
            continue;
        };
        let key = pair.key();
        let details = json!({
            "reasons": pair.reasons,
            "games": [game_summary(a), game_summary(b)],
        });
        review::upsert(conn, HEALTH_DUPLICATE, &key, None, &details)?;
        keys.insert(key);
    }
    Ok(keys)
}

/// The duplicate-games part of [`refresh`] alone: no files are looked at, so it can run after
/// every change to the library.
pub fn refresh_duplicates(conn: &Connection) -> Result<usize> {
    let games = db::all_games(conn)?;
    let by_id: HashMap<&str, &Game> = games.iter().map(|g| (g.id.as_str(), g)).collect();
    let keep = record_duplicates(conn, &find_duplicate_games(&games), &by_id)?;
    review::prune(conn, None, &[HEALTH_DUPLICATE], &keep)?;
    Ok(keep.len())
}

pub fn refresh(db: &Db, search: bool) -> Result<HealthSummary> {
    let (games, roots, previous) = {
        let conn = db.lock();
        (
            db::all_games(&conn)?,
            roots::list(&conn)?,
            previous_candidates(&conn)?,
        )
    };
    let roots = roots::with_online(roots);
    let missing = find_missing(&games);
    let suggestions = if search {
        find_moved(&missing, &roots)
    } else {
        HashMap::new()
    };
    let pairs = find_duplicate_games(&games);
    let by_id: HashMap<&str, &Game> = games.iter().map(|g| (g.id.as_str(), g)).collect();

    let conn = db.lock();
    let mut keep = HashSet::new();
    let mut summary = HealthSummary::default();
    for m in &missing {
        let key = m.key();
        let candidates = if search {
            suggestions.get(&key).cloned().unwrap_or_default()
        } else {
            previous.get(&key).cloned().unwrap_or_default()
        };
        if m.offline {
            summary.offline += 1;
        } else {
            summary.missing += 1;
        }
        if !candidates.is_empty() {
            summary.with_suggestions += 1;
        }
        let details = json!({
            "gameId": m.game_id,
            "title": m.title,
            "routeId": m.route_id,
            "sourceId": m.source_id,
            "system": m.system,
            "path": m.subject.path,
            "folder": m.subject.folder,
            "status": if m.offline { "offline" } else { "missing" },
            "drive": volume_root(Path::new(&m.subject.path)).map(|p| p.to_string_lossy().into_owned()),
            "candidates": candidates,
        });
        review::upsert(&conn, MISSING_FILE, &key, None, &details)?;
        keep.insert(key);
    }
    let pair_keys = record_duplicates(&conn, &pairs, &by_id)?;
    summary.duplicate_games = pair_keys.len();
    keep.extend(pair_keys);
    for game in &games {
        for (target, indexes) in find_duplicate_routes(game) {
            let key = format!("{DUPLICATE_ROUTE}:{}:{target}", game.id);
            let details = json!({
                "gameId": game.id,
                "title": game.title,
                "routes": indexes.iter().map(|&i| {
                    let r = &game.routes[i];
                    json!({"store": r.store, "target": r.launch_target, "installed": r.installed})
                }).collect::<Vec<_>>(),
            });
            review::upsert(&conn, DUPLICATE_ROUTE, &key, None, &details)?;
            keep.insert(key);
            summary.duplicate_routes += 1;
        }
    }
    review::prune(&conn, None, &KINDS, &keep)?;
    Ok(summary)
}

fn open_item(conn: &Connection, id: &str, kind: &str) -> Result<ReviewItem> {
    let item =
        review::get(conn, id)?.ok_or_else(|| anyhow!("That review item no longer exists."))?;
    if item.status != "open" {
        bail!("That review item was already resolved.");
    }
    if item.kind != kind {
        bail!("That action doesn't apply to this item.");
    }
    Ok(item)
}

fn text(item: &ReviewItem, key: &str) -> Result<String> {
    item.details
        .get(key)
        .and_then(Value::as_str)
        .map(String::from)
        .ok_or_else(|| anyhow!("This item is incomplete. Check the library again."))
}

struct Target {
    game_id: String,
    route_id: String,
    subject: Subject,
    candidates: Vec<String>,
}

fn target_of(item: &ReviewItem) -> Result<Target> {
    Ok(Target {
        game_id: text(item, "gameId")?,
        route_id: text(item, "routeId")?,
        subject: Subject {
            path: text(item, "path")?,
            folder: item
                .details
                .get("folder")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        },
        candidates: item
            .details
            .get("candidates")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_default(),
    })
}

pub fn repair_context(db: &Db, id: &str) -> Result<RepairContext> {
    let conn = db.lock();
    let item = open_item(&conn, id, MISSING_FILE)?;
    if item.details.get("status").and_then(Value::as_str) == Some("offline") {
        bail!("That drive isn't connected. Connect it, or choose Ignore or Remove this route.");
    }
    Ok(RepairContext {
        target: target_of(&item)?,
        roots: roots::with_online(roots::list(&conn)?),
        confirmed: db::shortcut_confirmations(&conn)?,
    })
}

pub struct RepairContext {
    target: Target,
    roots: Vec<LibraryRoot>,
    confirmed: HashMap<String, (String, String)>,
}

impl RepairContext {
    pub fn subject(&self) -> &Subject {
        &self.target.subject
    }
}

impl Subject {
    pub fn extension(&self) -> String {
        Path::new(&self.path)
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    }
}

pub fn prepare_relocation(ctx: &RepairContext, new: &Path) -> Result<Option<GameRoute>> {
    check_replacement(&ctx.target.subject, new)?;
    let ext = new
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let launcher_route = ctx
        .target
        .route_id
        .starts_with(crate::launchers::SOURCE_PREFIX);
    if ctx.target.subject.folder || launcher_route || (ext != "lnk" && ext != "url") {
        return Ok(None);
    }
    match local::game_for_file(new, &ctx.confirmed)? {
        local::LocalFile::Game(game) => Ok(game.routes.into_iter().next()),
        local::LocalFile::NeedsConfirmation(pending) => bail!(
            "That shortcut runs {} with the arguments \"{}\". Add it with \"Add local game\" to confirm it first.",
            pending.target,
            pending.arguments
        ),
    }
}

pub fn apply_relocation(
    db: &Db,
    id: &str,
    ctx: &RepairContext,
    new: &Path,
    fresh: Option<GameRoute>,
) -> Result<()> {
    let conn = db.lock();
    let item = open_item(&conn, id, MISSING_FILE)?;
    let target = target_of(&item)?;
    if target.route_id != ctx.target.route_id || target.game_id != ctx.target.game_id {
        bail!("That item changed. Check the library again.");
    }
    let game = db::get_game(&conn, &target.game_id)?.ok_or_else(|| anyhow!("Game not found."))?;
    let mut routes = game.routes.clone();
    let index = routes
        .iter()
        .position(|r| db::route_identity(r) == target.route_id)
        .ok_or_else(|| anyhow!("That launch route no longer exists."))?;
    routes[index] = relocated(
        &routes[index],
        &target.subject,
        new,
        fresh.as_ref(),
        &ctx.roots,
    );
    db::set_routes(&conn, &target.game_id, routes)?;
    review::resolve(&conn, id, "repaired")
}

pub fn suggested_path(ctx: &RepairContext, index: usize) -> Result<PathBuf> {
    let candidate = ctx.target.candidates.get(index).ok_or_else(|| {
        anyhow!("That suggestion is no longer available. Check the library again.")
    })?;
    let key = path_key(candidate).ok_or_else(|| anyhow!("That suggestion isn't usable."))?;
    if !ctx
        .roots
        .iter()
        .any(|r| r.enabled && r.kind == "games" && is_within(&roots::root_key(r), &key))
    {
        bail!("That location is no longer inside a library folder.");
    }
    let same_name = Path::new(candidate)
        .file_name()
        .map(|n| n.to_ascii_lowercase())
        == Path::new(&ctx.target.subject.path)
            .file_name()
            .map(|n| n.to_ascii_lowercase());
    if !same_name {
        bail!("That suggestion doesn't match the missing file.");
    }
    Ok(PathBuf::from(candidate))
}

pub fn ensure_still_suggested(ctx: &RepairContext, path: &Path) -> Result<()> {
    let key = path_key(&path.to_string_lossy());
    if key.is_some() && ctx.target.candidates.iter().any(|c| path_key(c) == key) {
        return Ok(());
    }
    bail!("That suggestion is no longer available. Check the library again.")
}

pub fn ignore_missing(db: &Db, id: &str) -> Result<()> {
    let conn = db.lock();
    open_item(&conn, id, MISSING_FILE)?;
    review::resolve(&conn, id, "ignored")
}

pub fn remove_route(db: &Db, id: &str) -> Result<()> {
    let conn = db.lock();
    let item = open_item(&conn, id, MISSING_FILE)?;
    let target = target_of(&item)?;
    let game = db::get_game(&conn, &target.game_id)?.ok_or_else(|| anyhow!("Game not found."))?;
    let index = game
        .routes
        .iter()
        .position(|r| db::route_identity(r) == target.route_id)
        .ok_or_else(|| anyhow!("That launch route no longer exists."))?;
    if game.routes.len() < 2 {
        bail!("This is the game's only launch route. Remove the game from its page instead, or choose Ignore.");
    }
    let mut routes = game.routes;
    routes.remove(index);
    db::set_routes(&conn, &target.game_id, routes)?;
    review::resolve(&conn, id, "route-removed")
}

pub fn keep_separate(db: &Db, id: &str) -> Result<()> {
    let conn = db.lock();
    let item =
        review::get(&conn, id)?.ok_or_else(|| anyhow!("That review item no longer exists."))?;
    if item.status != "open" || (item.kind != HEALTH_DUPLICATE && item.kind != DUPLICATE_ROUTE) {
        bail!("That action doesn't apply to this item.");
    }
    review::resolve(&conn, id, "kept-separate")
}

pub fn remember_separate(conn: &Connection, a: &str, b: &str) -> Result<()> {
    let (a, b) = if a <= b { (a, b) } else { (b, a) };
    let key = format!("{HEALTH_DUPLICATE}:{a},{b}");
    let details = json!({
        "reasons": Vec::<&str>::new(),
        "games": [{"gameId": a, "title": "", "store": "", "playtimeMinutes": 0, "paths": []}, {"gameId": b, "title": "", "store": "", "playtimeMinutes": 0, "paths": []}],
    });
    review::upsert(conn, HEALTH_DUPLICATE, &key, None, &details)?;
    conn.execute(
        "UPDATE scan_review SET status='resolved',resolution='kept-separate',updatedAt=? WHERE key=?",
        params![crate::types::now_ms(), key],
    )?;
    Ok(())
}

#[cfg(test)]
pub fn merge_pair(db: &Db, id: &str, target: Option<&str>) -> Result<(String, String)> {
    let mut conn = db.lock();
    let item = open_item(&conn, id, HEALTH_DUPLICATE)?;
    let ids: Vec<String> = item
        .details
        .get("games")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|g| g.get("gameId").and_then(Value::as_str).map(String::from))
        .collect();
    let [first, second] = ids.as_slice() else {
        bail!("This item doesn't list two games.");
    };
    let target = target.unwrap_or(first);
    let source = if target == first {
        second
    } else if target == second {
        first
    } else {
        bail!("Choose one of the listed games to keep.");
    };
    db::merge_games(&mut conn, target, source)?;
    review::resolve(&conn, id, "linked")?;
    Ok((target.to_string(), source.clone()))
}

pub fn merge_routes(db: &Db, id: &str) -> Result<()> {
    let conn = db.lock();
    let item = open_item(&conn, id, DUPLICATE_ROUTE)?;
    let game_id = text(&item, "gameId")?;
    let game = db::get_game(&conn, &game_id)?.ok_or_else(|| anyhow!("Game not found."))?;
    let groups = find_duplicate_routes(&game);
    if groups.is_empty() {
        bail!("These routes are no longer duplicates.");
    }
    let mut drop = HashSet::new();
    let mut routes = game.routes.clone();
    for (_, indexes) in groups {
        let keep = indexes
            .iter()
            .copied()
            .find(|&i| game.routes[i].installed == Some(true))
            .unwrap_or(indexes[0]);
        for &i in indexes.iter().filter(|&&i| i != keep) {
            let name = routes[keep].name.clone();
            routes[keep] = db::merge_route(&game.routes[i], &routes[keep]);
            if name.is_some() {
                routes[keep].name = name;
            }
            drop.insert(i);
        }
    }
    let routes: Vec<GameRoute> = routes
        .into_iter()
        .enumerate()
        .filter(|(i, _)| !drop.contains(i))
        .map(|(_, r)| r)
        .collect();
    db::set_routes(&conn, &game_id, routes)?;
    review::resolve(&conn, id, "merged-routes")
}

#[cfg(test)]
#[path = "health.tests.rs"]
mod tests;
