// Library roots to library: runs emulator and game discovery, applies the results with the shared
// upsert/reconcile rules, keeps review items and resolves them. Works on a `Db` without Tauri; the
// database is locked only while results are applied, never during a walk.
// Rules to keep: games are matched only by route identity (similar titles become `duplicate`
// review items, never merged); every route carries `root:<rootId>`; a root that is offline,
// unreadable or truncated changes nothing, and a scan that would mark more than half of a root's
// routes missing is held back (`removalsHeld`); a scan never enters another registered root nested
// in it; scans never set `emulatorId`; routes found in a launcher's folder only add a route to an
// existing game.

use crate::catalog;
use crate::db::{self, Db};
use crate::emulators::{self, EmulatorCounts};
use crate::launchers::{self, CustomLauncher, TargetKind};
use crate::localscan::{
    self, classify_shortcut, key_of, path_key, GameScan, ScanInputs, ShortcutKind,
};
use crate::review::{
    self, AMBIGUOUS_EXE, DUPLICATE, SHORTCUT, UNCERTAIN_ROM, UNREADABLE, UNSUPPORTED,
};
use crate::roots::{LibraryRoot, RootGuard};
use crate::tracker::{is_within, normalize_path};
use crate::types::{now_ms, EmulatorProfile, Game, GameRoute};
use anyhow::{anyhow, bail, Result};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

pub const ROM_SOURCE: &str = "rom";
pub const LOCAL_SOURCE: &str = "local";
const MAX_REVIEW_PER_KIND: usize = 200;
const MAX_SAMPLES: usize = 20;

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub phase: &'static str,
    pub root: String,
    pub processed: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current: Option<String>,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RootOutcome {
    pub id: String,
    pub path: String,
    pub kind: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub truncated: bool,
    pub unreadable: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
    pub full: bool,
    #[serde(skip)]
    pub discarded: bool,
}

pub fn truncation_notice(path: &str, kind: &str, cap: usize, full: bool) -> String {
    let what = if kind == "emulators" {
        "Emulators"
    } else {
        "Games"
    };
    let cap = group_thousands(cap);
    if full {
        format!(
            "{path} has a very large number of files (more than {cap}), so even the full scan stopped early. {what} found so far were kept and nothing was marked missing. Consider adding smaller subfolders instead."
        )
    } else {
        format!(
            "{path} has a very large number of files (more than {cap}), so the quick scan stopped early. {what} found so far were kept and nothing was marked missing. A full scan can take several minutes."
        )
    }
}

fn group_thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GameCounts {
    pub added: usize,
    pub updated: usize,
    pub removed_or_uninstalled: usize,
    pub skipped: usize,
    pub failed: usize,
    pub removals_held: usize,
    #[serde(default)]
    pub routes_added: usize,
    #[serde(default)]
    pub roms_matched: usize,
    #[serde(default)]
    pub needs_review: usize,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ScanSummary {
    pub roots: Vec<RootOutcome>,
    pub emulators: EmulatorCounts,
    pub games: GameCounts,
    pub review: usize,
    pub unsupported_samples: Vec<String>,
    pub duration_ms: i64,
}

fn rom_route(root_id: &str, rom: &localscan::RomGame) -> GameRoute {
    let path = rom.path.to_string_lossy().into_owned();
    GameRoute {
        source_id: ROM_SOURCE.into(),
        store: "Emulator".into(),
        app_id: Some(key_of(&rom.path)),
        launch_target: path,
        install_path: rom.path.parent().map(|p| p.to_string_lossy().into_owned()),
        installed: Some(true),
        install_states: Some([(db::root_state_key(root_id), true)].into()),
        system: Some(rom.system.into()),
        ..Default::default()
    }
}

fn pc_route(
    root_id: Option<&str>,
    folder: Option<&Path>,
    source: &Path,
    target: &str,
) -> GameRoute {
    GameRoute {
        source_id: LOCAL_SOURCE.into(),
        store: "Custom".into(),
        app_id: Some(key_of(source)),
        launch_target: target.to_string(),
        install_path: folder.map(|f| f.to_string_lossy().into_owned()),
        installed: Some(true),
        install_states: root_id.map(|id| [(db::root_state_key(id), true)].into()),
        system: Some(catalog::PC.into()),
        ..Default::default()
    }
}

fn launcher_route(
    l: &CustomLauncher,
    root_id: Option<&str>,
    target: &Path,
    kind: TargetKind,
) -> GameRoute {
    let text = target.to_string_lossy().into_owned();
    GameRoute {
        source_id: launchers::source_id(&l.id),
        store: "Custom".into(),
        app_id: Some(key_of(target)),
        install_path: match kind {
            TargetKind::Folder => Some(text.clone()),
            _ => target.parent().map(|p| p.to_string_lossy().into_owned()),
        },
        launch_target: text,
        installed: Some(true),
        install_states: root_id.map(|id| [(db::root_state_key(id), true)].into()),
        ..Default::default()
    }
}

fn launcher_target(
    l: &CustomLauncher,
    file: &Path,
    folder: Option<&Path>,
) -> Option<(PathBuf, TargetKind)> {
    if l.allows(TargetKind::File) {
        return Some((file.to_path_buf(), TargetKind::File));
    }
    match folder {
        Some(folder) if l.allows(TargetKind::Folder) => {
            Some((folder.to_path_buf(), TargetKind::Folder))
        }
        _ => None,
    }
}

#[derive(Clone, Copy)]
pub enum RootMode<'a> {
    Library,
    Launcher(&'a CustomLauncher),
}

impl RootMode<'_> {
    fn label(&self) -> Option<String> {
        match self {
            RootMode::Launcher(l) if launchers::is_label_only(l) => Some(l.id.clone()),
            _ => None,
        }
    }

    fn program(&self) -> Option<&CustomLauncher> {
        match self {
            RootMode::Launcher(l) if !launchers::is_label_only(l) => Some(l),
            _ => None,
        }
    }
}

fn labelled(mut route: GameRoute, label: Option<&String>) -> GameRoute {
    route.launcher_id = label.cloned();
    route
}

fn route_path_keys(route: &GameRoute) -> Vec<String> {
    let mut keys = Vec::new();
    for raw in [route.app_id.as_deref(), Some(route.launch_target.as_str())]
        .into_iter()
        .flatten()
    {
        if crate::emulators::drive_path_ok(raw) {
            if let Some(key) = normalize_path(raw) {
                if !keys.contains(&key) {
                    keys.push(key);
                }
            }
        }
    }
    keys
}

/// Path keys of every installed file or folder route: what a watch scan must never leave out.
pub(crate) fn installed_file_keys(conn: &Connection) -> Result<HashSet<String>> {
    let mut keys = HashSet::new();
    for game in db::all_games(conn)? {
        for route in &game.routes {
            if is_file_route(route) && route.installed == Some(true) {
                keys.extend(route_path_keys(route));
            }
        }
    }
    Ok(keys)
}

fn attach_to_existing(conn: &Connection, games: &mut [Game]) -> Result<HashSet<usize>> {
    let existing = db::all_games(conn)?;
    let mut identities: HashSet<String> = HashSet::new();
    let mut by_path: HashMap<String, HashSet<String>> = HashMap::new();
    for game in &existing {
        for route in &game.routes {
            identities.insert(db::route_identity(route));
            for key in route_path_keys(route) {
                by_path.entry(key).or_default().insert(game.id.clone());
            }
        }
    }
    let mut attached = HashSet::new();
    for (index, game) in games.iter_mut().enumerate() {
        let Some(route) = game.routes.first() else {
            continue;
        };
        if identities.contains(&db::route_identity(route)) {
            continue;
        }
        let mut owners: HashSet<String> = HashSet::new();
        for key in route_path_keys(route) {
            owners.extend(by_path.get(&key).into_iter().flatten().cloned());
        }
        if owners.len() == 1 {
            game.id = owners.into_iter().next().unwrap_or_default();
            attached.insert(index);
        }
    }
    Ok(attached)
}

fn is_file_route(route: &GameRoute) -> bool {
    route.source_id == LOCAL_SOURCE
        || route.source_id == ROM_SOURCE
        || launchers::is_launcher_route(route)
}

fn has_emulator(profiles: &[EmulatorProfile], system: &str) -> bool {
    crate::emulators::default_for_system(profiles, system).is_some()
}

fn new_game(prefix: &str, title: &str, store: &str, route: GameRoute) -> Game {
    Game {
        id: format!("{prefix}:{}", uuid::Uuid::new_v4()),
        title: title.chars().take(300).collect(),
        store: store.into(),
        routes: vec![route],
        ..Default::default()
    }
}

fn scan_inputs(conn: &Connection) -> Result<ScanInputs> {
    let mut stmt = conn.prepare("SELECT folderKey,executable FROM local_exe_choice")?;
    let exe_choices = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<HashMap<String, String>>>()?;
    Ok(ScanInputs {
        ignored: db::ignore_keys(conn, db::IGNORE_PATH)?,
        exe_choices,
        shortcut_ok: db::shortcut_confirmations(conn)?,
        limits: localscan::ScanLimits::default(),
        ..Default::default()
    })
}

fn known_routes(conn: &Connection) -> Result<HashMap<String, (bool, String)>> {
    Ok(db::all_games(conn)?
        .into_iter()
        .flat_map(|g| g.routes)
        .map(|r| {
            (
                db::route_identity(&r),
                (r.installed == Some(true), r.launch_target.clone()),
            )
        })
        .collect())
}

#[cfg(test)]
pub fn apply_game_scan(
    conn: &mut Connection,
    root: &LibraryRoot,
    scan: &GameScan,
    root_readable: bool,
) -> Result<(GameCounts, Option<String>)> {
    apply_root_scan(conn, root, scan, root_readable, RootMode::Library, &[])
}

fn matched_system(
    rom: &localscan::UncertainRom,
    profiles: &[EmulatorProfile],
) -> Option<&'static str> {
    let covered: Vec<&'static str> = rom
        .systems
        .iter()
        .copied()
        .filter(|s| has_emulator(profiles, s))
        .collect();
    match covered.as_slice() {
        [only] => Some(only),
        _ => None,
    }
}

pub fn apply_root_scan(
    conn: &mut Connection,
    root: &LibraryRoot,
    scan: &GameScan,
    root_readable: bool,
    mode: RootMode<'_>,
    profiles: &[EmulatorProfile],
) -> Result<(GameCounts, Option<String>)> {
    let mut counts = GameCounts {
        skipped: scan.skipped,
        failed: scan.unreadable.len(),
        ..Default::default()
    };
    let label = mode.label();
    let mut skipped_by_launcher: Vec<String> = Vec::new();
    let mut games: Vec<Game> = Vec::new();
    let mut uncertain_open: Vec<&localscan::UncertainRom> = Vec::new();
    match mode.program() {
        Some(l) => {
            let mut add = |title: &str, file: &Path, folder: Option<&Path>| match launcher_target(
                l, file, folder,
            ) {
                Some((target, kind)) => games.push(new_game(
                    "custom",
                    title,
                    "Custom",
                    launcher_route(l, Some(&root.id), &target, kind),
                )),
                None => skipped_by_launcher.push(file.to_string_lossy().into_owned()),
            };
            for rom in &scan.roms {
                add(&rom.title, &rom.path, None);
            }
            for rom in &scan.uncertain {
                add(&rom.title, &rom.path, None);
            }
            for pc in &scan.pcs {
                add(&pc.title, &pc.file, pc.folder.as_deref());
            }
            if !l.allows(TargetKind::File) {
                for item in &scan.ambiguous {
                    add(&item.title, &item.folder, Some(&item.folder));
                }
            }
            for item in &scan.shortcuts {
                if launcher_target(l, &item.shortcut, item.folder.as_deref()).is_none() {
                    skipped_by_launcher.push(item.shortcut.to_string_lossy().into_owned());
                }
            }
        }
        None => {
            for rom in &scan.roms {
                games.push(new_game(
                    "rom",
                    &rom.title,
                    "Emulator",
                    labelled(rom_route(&root.id, rom), label.as_ref()),
                ));
            }
            for rom in &scan.uncertain {
                match matched_system(rom, profiles) {
                    Some(system) => {
                        let certain = localscan::RomGame {
                            system,
                            path: rom.path.clone(),
                            title: rom.title.clone(),
                            format: String::new(),
                            other_discs: Vec::new(),
                        };
                        games.push(new_game(
                            "rom",
                            &rom.title,
                            "Emulator",
                            labelled(rom_route(&root.id, &certain), label.as_ref()),
                        ));
                    }
                    None => uncertain_open.push(rom),
                }
            }
            games.extend(scan.pcs.iter().map(|pc| {
                new_game(
                    "local",
                    &pc.title,
                    "Custom",
                    labelled(
                        pc_route(Some(&root.id), pc.folder.as_deref(), &pc.source, &pc.target),
                        label.as_ref(),
                    ),
                )
            }));
        }
    }
    counts.skipped += skipped_by_launcher.len();
    for game in &games {
        let route = &game.routes[0];
        if route.source_id == ROM_SOURCE
            && route
                .system
                .as_deref()
                .is_some_and(|s| has_emulator(profiles, s))
        {
            counts.roms_matched += 1;
        }
    }
    let attached = match mode {
        RootMode::Launcher(_) => attach_to_existing(conn, &mut games)?,
        RootMode::Library => HashSet::new(),
    };
    let known = known_routes(conn)?;
    let mut found: HashSet<String> = HashSet::new();
    for (index, game) in games.iter().enumerate() {
        let identity = db::route_identity(&game.routes[0]);
        match known.get(&identity) {
            None if attached.contains(&index) => counts.routes_added += 1,
            None => counts.added += 1,
            Some((installed, target)) => {
                if !installed || *target != game.routes[0].launch_target {
                    counts.updated += 1;
                }
            }
        }
        found.insert(identity);
    }
    let pending_identity = |source: &Path| match mode.program() {
        Some(l) => format!("{}:{}", launchers::source_id(&l.id), key_of(source)),
        None => format!("{LOCAL_SOURCE}:{}", key_of(source)),
    };
    for item in &scan.ambiguous {
        found.insert(pending_identity(&item.folder));
    }
    for item in &scan.shortcuts {
        let source = match mode.program() {
            Some(l) => launcher_target(l, &item.shortcut, item.folder.as_deref())
                .map(|(target, _)| target)
                .unwrap_or_else(|| item.shortcut.clone()),
            None => item.folder.clone().unwrap_or_else(|| item.shortcut.clone()),
        };
        found.insert(pending_identity(&source));
    }
    for rom in &uncertain_open {
        found.insert(format!("{ROM_SOURCE}:{}", key_of(&rom.path)));
    }
    db::upsert_imported_games(conn, &games)?;
    let mut warning = None;
    if !scan.truncated {
        if !root_readable {
            warning = Some(
                "The folder couldn't be read when the scan finished, so nothing was marked missing."
                    .to_string(),
            );
        } else {
            let unreadable: Vec<String> =
                scan.unreadable.iter().filter_map(|p| path_key(p)).collect();
            let applied = db::reconcile_local_root(conn, &root.id, &found, &|route| {
                let key = non_empty_key(route);
                unreadable.iter().any(|u| is_within(u, &key))
            })?;
            counts.removed_or_uninstalled = applied.marked;
            counts.removals_held = applied.held;
            if applied.held > 0 {
                warning = Some(format!(
                    "{} games looked missing at once, so none were marked missing. If they really are gone, check the folder and rescan, or remove and re-add it.",
                    applied.held
                ));
            }
        }
    }
    let mut keep = HashSet::new();
    let ask_exe = mode.program().is_none_or(|l| l.allows(TargetKind::File));
    for item in scan
        .ambiguous
        .iter()
        .filter(|_| ask_exe)
        .take(MAX_REVIEW_PER_KIND)
    {
        let key = format!("{AMBIGUOUS_EXE}:{}", key_of(&item.folder));
        review::upsert(
            conn,
            AMBIGUOUS_EXE,
            &key,
            Some(&root.id),
            &json!({
                "title": item.title,
                "folder": item.folder.to_string_lossy(),
                "candidates": item.candidates.iter().map(|c| c.to_string_lossy()).collect::<Vec<_>>(),
                "rootId": root.id,
            }),
        )?;
        keep.insert(key);
    }
    for item in scan.unsupported.iter().take(MAX_REVIEW_PER_KIND) {
        let key = format!("{UNSUPPORTED}:{}", path_key(&item.path).unwrap_or_default());
        review::upsert(
            conn,
            UNSUPPORTED,
            &key,
            Some(&root.id),
            &json!({ "path": item.path, "reason": item.reason, "rootId": root.id }),
        )?;
        keep.insert(key);
    }
    for path in skipped_by_launcher.iter().take(MAX_REVIEW_PER_KIND) {
        let key = format!("{UNSUPPORTED}:{}", path_key(path).unwrap_or_default());
        review::upsert(
            conn,
            UNSUPPORTED,
            &key,
            Some(&root.id),
            &json!({ "path": path, "reason": "The launcher doesn't take files, and this game has no folder of its own to pass instead. Let the launcher use files to add it.", "rootId": root.id }),
        )?;
        keep.insert(key);
    }
    for rom in uncertain_open.iter().take(MAX_REVIEW_PER_KIND) {
        let key = format!("{UNCERTAIN_ROM}:{}", key_of(&rom.path));
        let emulators: Vec<Value> = profiles
            .iter()
            .filter(|p| p.enabled && rom.systems.iter().any(|s| p.systems.iter().any(|ps| ps == s)))
            .map(|p| {
                json!({
                    "id": p.id,
                    "name": p.name,
                    "systems": p.systems.iter().filter(|s| rom.systems.contains(&s.as_str())).collect::<Vec<_>>(),
                })
            })
            .collect();
        let systems: Vec<Value> = rom
            .systems
            .iter()
            .map(|s| json!({ "id": s, "name": catalog::system(s).map_or(*s, |x| x.name) }))
            .collect();
        review::upsert(
            conn,
            UNCERTAIN_ROM,
            &key,
            Some(&root.id),
            &json!({
                "title": rom.title,
                "path": rom.path.to_string_lossy(),
                "systems": systems,
                "emulators": emulators,
                "rootId": root.id,
            }),
        )?;
        keep.insert(key);
    }
    for item in scan
        .shortcuts
        .iter()
        .filter(|item| {
            mode.program().is_none_or(|l| {
                launcher_target(l, &item.shortcut, item.folder.as_deref()).is_some()
            })
        })
        .take(MAX_REVIEW_PER_KIND)
    {
        let key = format!("{SHORTCUT}:{}", key_of(&item.shortcut));
        review::upsert(
            conn,
            SHORTCUT,
            &key,
            Some(&root.id),
            &shortcut_details(item, Some(&root.id)),
        )?;
        keep.insert(key);
    }
    for path in scan.unreadable.iter().take(MAX_REVIEW_PER_KIND) {
        let key = format!("{UNREADABLE}:{}", path_key(path).unwrap_or_default());
        review::upsert(
            conn,
            UNREADABLE,
            &key,
            Some(&root.id),
            &json!({ "path": path, "reason": "This folder couldn't be read.", "rootId": root.id }),
        )?;
        keep.insert(key);
    }
    if !scan.truncated {
        review::prune(
            conn,
            Some(&root.id),
            &[
                AMBIGUOUS_EXE,
                UNSUPPORTED,
                UNREADABLE,
                SHORTCUT,
                UNCERTAIN_ROM,
            ],
            &keep,
        )?;
    }
    counts.needs_review = review::open_count_for_root(conn, &root.id)?;
    Ok((counts, warning))
}

pub fn root_still_readable(root: &Path) -> bool {
    root.is_dir() && std::fs::read_dir(root).is_ok()
}

fn shortcut_details(item: &localscan::PendingShortcut, root_id: Option<&str>) -> Value {
    json!({
        "title": item.title,
        "shortcut": item.shortcut.to_string_lossy(),
        "target": item.target,
        "arguments": item.arguments,
        "folder": item.folder.as_ref().map(|f| f.to_string_lossy().into_owned()),
        "rootId": root_id,
    })
}

pub fn launcher_shortcut_pending(
    path: &Path,
    confirmations: &HashMap<String, (String, String)>,
) -> Result<Option<localscan::PendingShortcut>> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !matches!(
        catalog::extension_of(&name).as_deref(),
        Some(".lnk") | Some(".url")
    ) {
        return Ok(None);
    }
    match classify_shortcut(path, confirmations) {
        ShortcutKind::Exe(_) | ShortcutKind::Uri(_) | ShortcutKind::Confirmed => Ok(None),
        ShortcutKind::NeedsConfirmation { target, arguments } => {
            let stem = name.rsplit_once('.').map_or(name.as_str(), |(s, _)| s);
            Ok(Some(localscan::PendingShortcut {
                shortcut: path.to_path_buf(),
                folder: None,
                title: catalog::clean_title(stem),
                target,
                arguments,
            }))
        }
        ShortcutKind::Invalid(reason) => bail!("{reason}"),
        ShortcutKind::Unreadable => bail!("That shortcut can't be read."),
    }
}

pub fn request_shortcut_confirmation(
    conn: &Connection,
    item: &localscan::PendingShortcut,
) -> Result<()> {
    request_shortcut_confirmation_for(conn, item, None)
}

pub fn request_shortcut_confirmation_for(
    conn: &Connection,
    item: &localscan::PendingShortcut,
    launcher_id: Option<&str>,
) -> Result<()> {
    let key = format!("{SHORTCUT}:{}", key_of(&item.shortcut));
    let mut details = shortcut_details(item, None);
    if let (Some(id), Value::Object(map)) = (launcher_id, &mut details) {
        map.insert("launcherId".into(), json!(id));
    }
    review::upsert(conn, SHORTCUT, &key, None, &details)
}

fn non_empty_key(route: &GameRoute) -> String {
    route
        .app_id
        .clone()
        .filter(|a| !a.is_empty())
        .unwrap_or_else(|| route.launch_target.to_lowercase())
}

type DuplicateGroup = BTreeMap<String, (String, Vec<String>)>;

pub fn refresh_duplicates(conn: &Connection) -> Result<()> {
    let mut groups: BTreeMap<(String, String), DuplicateGroup> = BTreeMap::new();
    let mut from_launcher_folder: HashSet<(String, String)> = HashSet::new();
    let mut store_only: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for (game, _) in db::games_with_user_data(conn)? {
        let title_key = catalog::title_key(&game.title);
        if !game.routes.is_empty() && !game.routes.iter().any(is_file_route) {
            if !title_key.is_empty() {
                store_only
                    .entry(title_key.clone())
                    .or_default()
                    .push((game.id.clone(), game.title.clone()));
            }
            continue;
        }
        for route in &game.routes {
            let launcher_route = launchers::is_launcher_route(route);
            if !(route.source_id == ROM_SOURCE || route.source_id == LOCAL_SOURCE || launcher_route)
                || route.installed != Some(true)
            {
                continue;
            }
            let system = match (&route.system, launcher_route) {
                (Some(system), _) => system.clone(),
                (None, true) => catalog::PC.to_string(),
                (None, false) => continue,
            };
            if title_key.is_empty() {
                continue;
            }
            let folder_find = route
                .install_states
                .as_ref()
                .is_some_and(|s| s.keys().any(|k| k.starts_with("root:")))
                && (launcher_route || route.launcher_id.is_some());
            if folder_find && system == catalog::PC {
                from_launcher_folder.insert((system.clone(), title_key.clone()));
            }
            if launcher_route
                && (!folder_find || !crate::emulators::drive_path_ok(&route.launch_target))
            {
                continue;
            }
            let title_key = title_key.clone();
            groups
                .entry((system, title_key))
                .or_default()
                .entry(game.id.clone())
                .or_insert_with(|| (game.title.clone(), Vec::new()))
                .1
                .push(route.launch_target.clone());
        }
    }
    for (system, title_key) in &from_launcher_folder {
        for (id, title) in store_only.get(title_key).into_iter().flatten() {
            if let Some(group) = groups.get_mut(&(system.clone(), title_key.clone())) {
                group
                    .entry(id.clone())
                    .or_insert_with(|| (title.clone(), Vec::new()));
            }
        }
    }
    let mut keep = HashSet::new();
    for ((system, title_key), games) in groups {
        if games.len() < 2 {
            continue;
        }
        let ids: Vec<&String> = games.keys().collect();
        let key = format!(
            "{DUPLICATE}:{system}:{title_key}:{}",
            ids.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(",")
        );
        let first_title = games
            .values()
            .next()
            .map(|g| g.0.clone())
            .unwrap_or_default();
        let details = json!({
            "system": system,
            "title": first_title,
            "games": games.iter().map(|(id, (title, paths))| json!({
                "gameId": id, "title": title, "paths": paths
            })).collect::<Vec<_>>(),
        });
        review::upsert(conn, DUPLICATE, &key, None, &details)?;
        keep.insert(key);
    }
    review::prune(conn, None, &[DUPLICATE], &keep)
}

#[cfg(test)]
pub fn scan_roots(
    db: &Db,
    roots: &[LibraryRoot],
    full: bool,
    progress: &mut dyn FnMut(Progress),
) -> Result<ScanSummary> {
    scan_roots_with(db, roots, full, &RootGuard::default(), progress)
}

fn add_emulator_counts(total: &mut EmulatorCounts, counts: &EmulatorCounts) {
    total.added += counts.added;
    total.updated += counts.updated;
    total.unavailable += counts.unavailable;
}

fn launcher_emulators(
    db: &Db,
    root: &LibraryRoot,
    all_roots: &[LibraryRoot],
    full: bool,
    guard: &RootGuard,
    progress: &mut dyn FnMut(Progress),
) -> Result<Option<(EmulatorCounts, HashSet<String>, usize)>> {
    if !guard.allows_emulators(&root.path) {
        return Ok(None);
    }
    let ignored = db::ignore_keys(&db.lock(), db::IGNORE_EMULATOR)?;
    let nested = crate::roots::nested_roots(root, all_roots);
    let mut report = |processed: usize, current: &Path| {
        progress(Progress {
            phase: "emulators",
            root: root.path.clone(),
            processed,
            total: None,
            current: Some(current.to_string_lossy().into_owned()),
        })
    };
    let found = emulators::discover(
        Path::new(&root.path),
        &ignored,
        &nested,
        localscan::ScanLimits::emulators(full),
        &mut report,
    )?;
    let mut counts = emulators::apply_discovered(&db.lock(), &found)?;
    let raw = db::emulator_profiles(&db.lock())?;
    let profiles = emulators::refresh_available(raw);
    counts.unavailable = emulators::unavailable_in_root(&profiles, &root.key());
    let folders = found
        .folders
        .iter()
        .map(|f| localscan::listed_key(f))
        .collect();
    Ok(Some((counts, folders, found.found.len())))
}

/// What a folder-watch scan adds to a normal quick scan: files that may still be copying are left
/// out, and the results are thrown away (nothing added, nothing marked missing) when `current`
/// says something was removed or moved while the folder was being read.
pub struct WatchScan<'a> {
    pub hold: &'a dyn localscan::Hold,
    pub current: &'a dyn Fn() -> bool,
    pub settle: std::time::Duration,
}

pub fn scan_roots_with(
    db: &Db,
    roots: &[LibraryRoot],
    full: bool,
    guard: &RootGuard,
    progress: &mut dyn FnMut(Progress),
) -> Result<ScanSummary> {
    scan_roots_inner(db, roots, full, guard, None, progress)
}

pub fn scan_root_watched(
    db: &Db,
    root: &LibraryRoot,
    guard: &RootGuard,
    watch: &WatchScan<'_>,
) -> Result<ScanSummary> {
    scan_roots_inner(
        db,
        std::slice::from_ref(root),
        false,
        guard,
        Some(watch),
        &mut |_| {},
    )
}

fn scan_roots_inner(
    db: &Db,
    roots: &[LibraryRoot],
    full: bool,
    guard: &RootGuard,
    watch: Option<&WatchScan<'_>>,
    progress: &mut dyn FnMut(Progress),
) -> Result<ScanSummary> {
    let started = Instant::now();
    let mut summary = ScanSummary::default();
    let all_roots = crate::roots::list(&db.lock())?;
    let mut ordered: Vec<&LibraryRoot> = roots.iter().filter(|r| r.enabled).collect();
    ordered.sort_by_key(|r| (r.kind != "emulators", r.launcher_id.is_none()));
    for root in ordered {
        let root_started = Instant::now();
        let root_path = PathBuf::from(&root.path);
        let mut outcome = RootOutcome {
            id: root.id.clone(),
            path: root.path.clone(),
            kind: root.kind.clone(),
            ok: true,
            full,
            ..Default::default()
        };
        let phase = if root.kind == "emulators" {
            "emulators"
        } else {
            "games"
        };
        progress(Progress {
            phase,
            root: root.path.clone(),
            processed: 0,
            total: None,
            current: None,
        });
        let mut report = |processed: usize, current: &Path| {
            progress(Progress {
                phase,
                root: root.path.clone(),
                processed,
                total: None,
                current: Some(current.to_string_lossy().into_owned()),
            })
        };
        let mut root_counts = json!({});
        if root.kind == "emulators" {
            let ignored = db::ignore_keys(&db.lock(), db::IGNORE_EMULATOR)?;
            let limits = localscan::ScanLimits::emulators(full);
            let nested = crate::roots::nested_roots(root, &all_roots);
            match emulators::discover(&root_path, &ignored, &nested, limits, &mut report) {
                Ok(found) => {
                    let mut counts = emulators::apply_discovered(&db.lock(), &found)?;
                    let raw = db::emulator_profiles(&db.lock())?;
                    let profiles = emulators::refresh_available(raw);
                    counts.unavailable = emulators::unavailable_in_root(&profiles, &root.key());
                    summary.emulators.added += counts.added;
                    summary.emulators.updated += counts.updated;
                    summary.emulators.unavailable += counts.unavailable;
                    outcome.truncated = found.truncated;
                    if found.truncated {
                        outcome.notice = Some(truncation_notice(
                            &root.path,
                            &root.kind,
                            limits.max_entries,
                            full,
                        ));
                    }
                    outcome.unreadable = found.unreadable.len();
                    root_counts = json!({ "emulators": counts, "visited": found.visited });
                }
                Err(e) => {
                    outcome.ok = false;
                    outcome.error = Some(format!("{e:#}"));
                }
            }
        } else {
            let launcher = match &root.launcher_id {
                Some(id) => match launchers::get(&db.lock(), id)? {
                    Some(l) => Some(l),
                    None => {
                        outcome.ok = false;
                        outcome.error = Some("This folder's launcher no longer exists.".into());
                        summary.roots.push(outcome);
                        continue;
                    }
                },
                None => None,
            };
            let mut inputs = scan_inputs(&db.lock())?;
            inputs.limits = localscan::ScanLimits::games(full);
            inputs.excluded = crate::roots::nested_roots(root, &all_roots);
            let mut emulator_counts = None;
            if let Some(l) = &launcher {
                inputs.mixed = true;
                if let Some(exe) = path_key(&l.executable) {
                    inputs.skip_files.insert(exe);
                }
                match launcher_emulators(db, root, &all_roots, full, guard, progress) {
                    Ok(Some((counts, folders, _))) => {
                        add_emulator_counts(&mut summary.emulators, &counts);
                        inputs.emulator_dirs = folders;
                        emulator_counts = Some(counts);
                    }
                    Ok(None) => {
                        outcome.warning = Some("Emulators aren't looked for in Downloads, the Desktop or a Temp folder. Move them to a folder of their own and add it under Library folders.".into());
                    }
                    Err(_) => {}
                }
            }
            let mut report = |processed: usize, current: &Path| {
                progress(Progress {
                    phase,
                    root: root.path.clone(),
                    processed,
                    total: None,
                    current: Some(current.to_string_lossy().into_owned()),
                })
            };
            match localscan::scan_games_with(
                &root_path,
                &inputs,
                &mut report,
                watch.map(|w| w.hold),
            ) {
                Ok(scan) => {
                    if let Some(w) = watch {
                        std::thread::sleep(w.settle);
                        if !(w.current)() {
                            outcome.discarded = true;
                            summary.roots.push(outcome);
                            continue;
                        }
                    }
                    let readable = root_still_readable(&root_path);
                    let raw = db::emulator_profiles(&db.lock())?;
                    let profiles = emulators::refresh_available(raw);
                    let mode = match &launcher {
                        Some(l) => RootMode::Launcher(l),
                        None => RootMode::Library,
                    };
                    let (counts, warning) =
                        apply_root_scan(&mut db.lock(), root, &scan, readable, mode, &profiles)?;
                    if warning.is_some() {
                        outcome.warning = warning;
                    }
                    let g = &mut summary.games;
                    g.added += counts.added;
                    g.updated += counts.updated;
                    g.removed_or_uninstalled += counts.removed_or_uninstalled;
                    g.skipped += counts.skipped;
                    g.failed += counts.failed;
                    g.removals_held += counts.removals_held;
                    g.routes_added += counts.routes_added;
                    g.roms_matched += counts.roms_matched;
                    g.needs_review += counts.needs_review;
                    outcome.truncated = scan.truncated;
                    if scan.truncated && scan.visited > inputs.limits.max_entries {
                        outcome.notice = Some(truncation_notice(
                            &root.path,
                            &root.kind,
                            inputs.limits.max_entries,
                            full,
                        ));
                    }
                    outcome.unreadable = scan.unreadable.len();
                    for sample in scan
                        .unsupported
                        .iter()
                        .map(|u| format!("{} ({})", u.path, u.reason))
                        .chain(scan.samples.iter().cloned())
                    {
                        if summary.unsupported_samples.len() < MAX_SAMPLES {
                            summary.unsupported_samples.push(sample);
                        }
                    }
                    root_counts = match emulator_counts {
                        Some(e) => json!({ "games": counts, "emulators": e }),
                        None => json!({ "games": counts }),
                    };
                }
                Err(e) => {
                    outcome.ok = false;
                    outcome.error = Some(format!("{e:#}"));
                }
            }
        }
        let mut result = serde_json::to_value(&outcome)?;
        if let (Value::Object(map), Value::Object(extra)) = (&mut result, root_counts) {
            map.extend(extra);
            map.insert(
                "durationMs".into(),
                json!(root_started.elapsed().as_millis() as i64),
            );
        }
        if watch.is_none() || !outcome.ok {
            crate::roots::record_result(&db.lock(), &root.id, now_ms(), &result)?;
        }
        summary.roots.push(outcome);
    }
    progress(Progress {
        phase: "library",
        root: String::new(),
        processed: 0,
        total: None,
        current: None,
    });
    {
        let conn = db.lock();
        refresh_duplicates(&conn)?;
        summary.review = review::open_count(&conn)?;
    }
    summary.duration_ms = started.elapsed().as_millis() as i64;
    progress(Progress {
        phase: "done",
        root: String::new(),
        processed: 0,
        total: None,
        current: None,
    });
    Ok(summary)
}

pub fn remove_root(conn: &mut Connection, root_id: &str) -> Result<(usize, usize)> {
    let key = db::root_state_key(root_id);
    let changed = db::mark_local_routes_missing(conn, Some(&key), &|_| true)?;
    crate::roots::delete(conn, root_id)?;
    review::forget_root(conn, root_id)?;
    Ok(changed)
}

pub fn remove_launcher_root(
    conn: &mut Connection,
    root_id: &str,
    mode: launchers::RemoveMode,
) -> Result<Vec<String>> {
    let key = db::root_state_key(root_id);
    let tx = conn.transaction()?;
    let mut removed = Vec::new();
    for game in db::all_games(&tx)? {
        let ours = |r: &GameRoute| {
            r.install_states
                .as_ref()
                .is_some_and(|s| s.contains_key(&key))
        };
        if !game.routes.iter().any(ours) {
            continue;
        }
        let routes: Vec<GameRoute> = match mode {
            launchers::RemoveMode::RemoveGames => {
                game.routes.iter().filter(|r| !ours(r)).cloned().collect()
            }
            launchers::RemoveMode::KeepGames => game
                .routes
                .iter()
                .cloned()
                .map(|mut r| {
                    if let Some(states) = r.install_states.as_mut() {
                        states.remove(&key);
                    }
                    r
                })
                .collect(),
        };
        if routes.is_empty() {
            db::delete_game_rows(&tx, &game.id)?;
            removed.push(game.id);
        } else {
            db::set_routes(&tx, &game.id, routes)?;
        }
    }
    crate::roots::delete(&tx, root_id)?;
    review::forget_root(&tx, root_id)?;
    tx.commit()?;
    Ok(removed)
}

#[derive(Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "action", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Resolution {
    KeepSeparate,
    Ignore {
        path: String,
    },
    ChooseExe {
        executable: String,
    },
    ConfirmShortcut,
    #[serde(rename_all = "camelCase")]
    ChooseEmulator {
        emulator_id: String,
    },
    Dismiss,
}

fn detail_paths(item: &review::ReviewItem) -> Vec<String> {
    let d = &item.details;
    let mut paths = Vec::new();
    for key in ["path", "folder", "shortcut"] {
        if let Some(p) = d.get(key).and_then(Value::as_str) {
            paths.push(p.to_string());
        }
    }
    for game in d
        .get("games")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        for p in game
            .get("paths")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(p) = p.as_str() {
                paths.push(p.to_string());
            }
        }
    }
    paths
}

#[cfg(test)]
fn duplicate_ids(item: &review::ReviewItem) -> Vec<String> {
    item.details
        .get("games")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|g| g.get("gameId").and_then(Value::as_str).map(String::from))
        .collect()
}

#[derive(Debug, Default)]
struct Checked {
    choice: Option<(String, String)>,
}

fn item_launcher(conn: &Connection, item: &review::ReviewItem) -> Result<Option<CustomLauncher>> {
    let from_root = match item.root_id.as_deref() {
        Some(id) => crate::roots::get(conn, id)?.and_then(|r| r.launcher_id),
        None => None,
    };
    let id = from_root.or_else(|| item_text(item, "launcherId"));
    match id {
        Some(id) => {
            Ok(Some(launchers::get(conn, &id)?.ok_or_else(|| {
                anyhow!("This item's launcher no longer exists.")
            })?))
        }
        None => Ok(None),
    }
}

fn add_resolved_game(conn: &mut Connection, mut game: Game, launcher: bool) -> Result<()> {
    if launcher {
        attach_to_existing(conn, std::slice::from_mut(&mut game))?;
    }
    db::upsert_imported_games(conn, &[game])
}

fn item_text(item: &review::ReviewItem, key: &str) -> Option<String> {
    item.details
        .get(key)
        .and_then(Value::as_str)
        .map(String::from)
}

pub fn shortcut_confirmation_prompt(item: &review::ReviewItem) -> Result<String> {
    if item.kind != SHORTCUT {
        bail!("Only shortcuts can be confirmed.");
    }
    let shortcut =
        item_text(item, "shortcut").ok_or_else(|| anyhow!("This item has no shortcut."))?;
    let target = item_text(item, "target").unwrap_or_default();
    let arguments = item_text(item, "arguments").unwrap_or_default();
    let arguments = if arguments.is_empty() {
        crate::messages::word("(none)")
    } else {
        arguments
    };
    Ok(crate::messages::tr(
        "Add this shortcut as a game?\n\nRuns: {1}\nArguments: {2}\nShortcut: {3}\n\nOnly continue if you recognise this program and these arguments. GameLobbies will run them every time you play this game.",
        &[
            &target,
            &arguments,
            &crate::validation::escape_for_prompt(&shortcut),
        ],
    ))
}

fn check(
    item: &review::ReviewItem,
    resolution: &Resolution,
    confirmations: &HashMap<String, (String, String)>,
) -> Result<Checked> {
    let mut checked = Checked::default();
    match resolution {
        Resolution::ChooseExe { executable } => {
            if item.kind != AMBIGUOUS_EXE {
                bail!("Only ambiguous PC games need an executable.");
            }
            let candidates: Vec<String> = item
                .details
                .get("candidates")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(String::from)
                .collect();
            let chosen = path_key(executable)
                .and_then(|k| {
                    candidates
                        .iter()
                        .find(|c| path_key(c).as_deref() == Some(k.as_str()))
                })
                .cloned()
                .ok_or_else(|| anyhow!("Choose one of the listed executables."))?;
            if !Path::new(&chosen).is_file() {
                bail!("That executable no longer exists. Rescan the folder.");
            }
            let target = if chosen.to_lowercase().ends_with(".exe") {
                chosen.clone()
            } else {
                match classify_shortcut(Path::new(&chosen), confirmations) {
                    ShortcutKind::Uri(uri) => uri,
                    ShortcutKind::Exe(exe) => exe.to_string_lossy().into_owned(),
                    ShortcutKind::Confirmed => chosen.clone(),
                    ShortcutKind::NeedsConfirmation { target, arguments } => bail!(
                        "That shortcut runs {target} {arguments}. Add it with \"Add local game\" to confirm it first."
                    ),
                    ShortcutKind::Invalid(reason) => bail!("{reason}"),
                    ShortcutKind::Unreadable => bail!("That shortcut can't be read."),
                }
            };
            checked.choice = Some((chosen, target));
        }
        Resolution::ChooseEmulator { .. } => {
            if item.kind != UNCERTAIN_ROM {
                bail!("Only uncertain ROMs need an emulator chosen.");
            }
            let path = item_text(item, "path").ok_or_else(|| anyhow!("This item has no file."))?;
            if !Path::new(&path).is_file() {
                bail!("That file no longer exists. Rescan the folder.");
            }
        }
        Resolution::ConfirmShortcut => {
            if item.kind != SHORTCUT {
                bail!("Only shortcuts can be confirmed.");
            }
            let shortcut =
                item_text(item, "shortcut").ok_or_else(|| anyhow!("This item has no shortcut."))?;
            let seen = (
                item_text(item, "target").unwrap_or_default(),
                item_text(item, "arguments").unwrap_or_default(),
            );
            match classify_shortcut(Path::new(&shortcut), &HashMap::new()) {
                ShortcutKind::NeedsConfirmation { target, arguments }
                    if (target.as_str(), arguments.as_str())
                        == (seen.0.as_str(), seen.1.as_str()) => {}
                _ => bail!(
                    "That shortcut changed or can't be read any more. Rescan to review it again."
                ),
            }
        }
        _ => {}
    }
    Ok(checked)
}

pub fn resolve(db: &Db, id: &str, resolution: &Resolution) -> Result<()> {
    let (item, confirmations) = {
        let conn = db.lock();
        let item =
            review::get(&conn, id)?.ok_or_else(|| anyhow!("That review item no longer exists."))?;
        (item, db::shortcut_confirmations(&conn)?)
    };
    if item.status != "open" {
        bail!("That review item was already resolved.");
    }
    let checked = check(&item, resolution, &confirmations)?;
    let mut conn = db.lock();
    if review::get(&conn, id)?.is_none_or(|current| current.status != "open") {
        bail!("That review item was already resolved.");
    }
    apply(&mut conn, &item, resolution, checked)
}

fn only_scan_kinds(item: &review::ReviewItem, what: &str) -> Result<()> {
    if matches!(
        item.kind.as_str(),
        DUPLICATE | AMBIGUOUS_EXE | UNSUPPORTED | UNREADABLE | SHORTCUT | UNCERTAIN_ROM
    ) {
        Ok(())
    } else {
        bail!("This item can't be {what} here. Use the buttons shown on the item.")
    }
}

fn apply(
    conn: &mut Connection,
    item: &review::ReviewItem,
    resolution: &Resolution,
    checked: Checked,
) -> Result<()> {
    let id = item.id.as_str();
    let label = match resolution {
        Resolution::KeepSeparate => {
            if item.kind != DUPLICATE {
                bail!("Only duplicates can be kept separate.");
            }
            "kept-separate"
        }
        Resolution::Ignore { path } => {
            only_scan_kinds(item, "ignored")?;
            let allowed: HashSet<String> = detail_paths(item)
                .iter()
                .filter_map(|p| path_key(p))
                .collect();
            let key = path_key(path)
                .filter(|k| allowed.contains(k))
                .ok_or_else(|| anyhow!("Choose one of the paths listed in this item."))?;
            db::add_ignore(conn, db::IGNORE_PATH, &key, path.trim())?;
            db::mark_local_routes_missing(conn, None, &|route| {
                (route.source_id == ROM_SOURCE || route.source_id == LOCAL_SOURCE)
                    && is_within(&key, &non_empty_key(route))
            })?;
            "ignored"
        }
        Resolution::ChooseExe { .. } => {
            let (chosen, target) = checked
                .choice
                .ok_or_else(|| anyhow!("Choose one of the listed executables."))?;
            let folder = item
                .details
                .get("folder")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow!("This item has no folder."))?
                .to_string();
            let title = item
                .details
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("Untitled")
                .to_string();
            conn.execute(
                "INSERT INTO local_exe_choice(folderKey,executable,chosenAt) VALUES(?,?,?) ON CONFLICT(folderKey) DO UPDATE SET executable=excluded.executable,chosenAt=excluded.chosenAt",
                params![key_of(Path::new(&folder)), chosen, now_ms()],
            )?;
            let root_id = item.root_id.clone();
            let launcher = item_launcher(conn, item)?;
            let game = match launcher.as_ref().filter(|l| !launchers::is_label_only(l)) {
                Some(l) => {
                    let (target, kind) =
                        launcher_target(l, Path::new(&chosen), Some(Path::new(&folder)))
                            .ok_or_else(|| anyhow!("{} doesn't take files or folders.", l.name))?;
                    new_game(
                        "custom",
                        &title,
                        "Custom",
                        launcher_route(l, root_id.as_deref(), &target, kind),
                    )
                }
                None => new_game(
                    "local",
                    &title,
                    "Custom",
                    labelled(
                        pc_route(
                            root_id.as_deref(),
                            Some(Path::new(&folder)),
                            Path::new(&folder),
                            &target,
                        ),
                        launcher.as_ref().map(|l| &l.id),
                    ),
                ),
            };
            add_resolved_game(conn, game, launcher.is_some())?;
            "exe-chosen"
        }
        Resolution::ChooseEmulator { emulator_id } => {
            let listed = item
                .details
                .get("emulators")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .any(|e| e.get("id").and_then(Value::as_str) == Some(emulator_id.as_str()));
            if !listed {
                bail!("Choose one of the listed emulators.");
            }
            let profile = db::emulator_profile(conn, emulator_id)?
                .ok_or_else(|| anyhow!("That emulator profile no longer exists."))?;
            let systems: Vec<String> = item
                .details
                .get("systems")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|s| s.get("id").and_then(Value::as_str).map(String::from))
                .collect();
            let system = systems
                .iter()
                .find(|s| profile.systems.contains(s))
                .ok_or_else(|| {
                    anyhow!("{} doesn't run any of this file's systems.", profile.name)
                })?;
            let system =
                catalog::system(system).ok_or_else(|| anyhow!("This item's system is unknown."))?;
            let path = PathBuf::from(item_text(item, "path").unwrap_or_default());
            let title = item_text(item, "title").unwrap_or_else(|| "Untitled".into());
            let launcher = item_launcher(conn, item)?;
            let rom = localscan::RomGame {
                system: system.id,
                path,
                title: title.clone(),
                format: String::new(),
                other_discs: Vec::new(),
            };
            let mut route = match item.root_id.as_deref() {
                Some(root) => rom_route(root, &rom),
                None => {
                    let mut r = rom_route("", &rom);
                    r.install_states = None;
                    r
                }
            };
            route.launcher_id = launcher
                .as_ref()
                .filter(|l| launchers::is_label_only(l))
                .map(|l| l.id.clone());
            route.emulator_id = Some(profile.id.clone());
            let game = new_game("rom", &title, "Emulator", route);
            add_resolved_game(conn, game, launcher.is_some())?;
            "emulator-chosen"
        }
        Resolution::ConfirmShortcut => {
            let text = |key: &str| item_text(item, key);
            let shortcut = text("shortcut").ok_or_else(|| anyhow!("This item has no shortcut."))?;
            let (seen_target, seen_args) = (
                text("target").unwrap_or_default(),
                text("arguments").unwrap_or_default(),
            );
            db::confirm_shortcut(
                conn,
                &key_of(Path::new(&shortcut)),
                &seen_target,
                &seen_args,
            )?;
            let folder = text("folder").map(PathBuf::from);
            let source = folder.clone().unwrap_or_else(|| PathBuf::from(&shortcut));
            let title = text("title").unwrap_or_else(|| "Untitled".into());
            let launcher = item_launcher(conn, item)?;
            let game = match launcher.as_ref().filter(|l| !launchers::is_label_only(l)) {
                Some(l) => {
                    let (target, kind) =
                        launcher_target(l, Path::new(&shortcut), folder.as_deref())
                            .ok_or_else(|| anyhow!("{} doesn't take files or folders.", l.name))?;
                    new_game(
                        "custom",
                        &title,
                        "Custom",
                        launcher_route(l, item.root_id.as_deref(), &target, kind),
                    )
                }
                None => new_game(
                    "local",
                    &title,
                    "Custom",
                    labelled(
                        pc_route(
                            item.root_id.as_deref(),
                            folder.as_deref(),
                            &source,
                            &shortcut,
                        ),
                        launcher.as_ref().map(|l| &l.id),
                    ),
                ),
            };
            add_resolved_game(conn, game, launcher.is_some())?;
            "shortcut-confirmed"
        }
        Resolution::Dismiss => {
            only_scan_kinds(item, "dismissed")?;
            "dismissed"
        }
    };
    review::resolve(conn, id, label)?;
    Ok(())
}

pub fn system_for_file(path: &Path) -> Option<&'static catalog::System> {
    let ext = catalog::extension_of(&path.file_name()?.to_string_lossy())?;
    let candidates = catalog::systems_for_extension(&ext);
    for ancestor in path.ancestors().skip(1) {
        if let Some(system) = ancestor
            .file_name()
            .and_then(|n| catalog::system_for_folder(&n.to_string_lossy()))
        {
            if candidates.iter().any(|c| c.id == system.id) {
                return Some(system);
            }
        }
    }
    match candidates.as_slice() {
        [only] => Some(only),
        _ => None,
    }
}

pub fn folder_format_system(file: &Path) -> Option<&'static catalog::System> {
    let parts: Vec<String> = file
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
        .collect();
    let mut found: Vec<(&'static catalog::System, usize)> = Vec::new();
    for system in catalog::SYSTEMS {
        for format in system.folder_formats {
            for target in format.targets {
                let wanted: Vec<String> = target.split('/').map(str::to_lowercase).collect();
                if wanted.len() >= parts.len() || parts[parts.len() - wanted.len()..] != wanted[..]
                {
                    continue;
                }
                let Some(root) = file.ancestors().nth(wanted.len()) else {
                    continue;
                };
                if format
                    .markers
                    .iter()
                    .any(|m| localscan::find_ci(root, m).is_some())
                {
                    found.push((system, wanted.len()));
                }
            }
        }
    }
    let named = file.ancestors().skip(1).find_map(|a| {
        let system = catalog::system_for_folder(&a.file_name()?.to_string_lossy())?;
        found.iter().find(|(s, _)| s.id == system.id).map(|f| f.0)
    });
    named.or_else(|| found.iter().max_by_key(|(_, len)| *len).map(|f| f.0))
}

#[derive(Debug)]
pub enum LocalFile {
    Game(Game),
    NeedsConfirmation(localscan::PendingShortcut),
}

pub fn game_for_file(
    path: &Path,
    confirmed: &HashMap<String, (String, String)>,
) -> Result<LocalFile> {
    if !path.is_absolute() || normalize_path(&path.to_string_lossy()).is_none() {
        bail!("Choose a file on a local drive.");
    }
    if !path.is_file() {
        bail!("That file doesn't exist.");
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = catalog::extension_of(&name).unwrap_or_default();
    let stem = name.rsplit_once('.').map_or(name.as_str(), |(s, _)| s);
    let title = catalog::clean_title(stem);
    let folder_of = |p: &Path| p.parent().map(Path::to_path_buf);
    if ext == ".exe" {
        let mut route = pc_route(None, None, path, &path.to_string_lossy());
        route.install_path = folder_of(path).map(|p| p.to_string_lossy().into_owned());
        return Ok(LocalFile::Game(new_game("local", &title, "Custom", route)));
    }
    if ext == ".lnk" || ext == ".url" {
        let route = match classify_shortcut(path, confirmed) {
            ShortcutKind::Uri(uri) => pc_route(None, None, path, &uri),
            ShortcutKind::Exe(exe) => {
                let mut route = pc_route(None, None, path, &exe.to_string_lossy());
                route.install_path = folder_of(&exe).map(|p| p.to_string_lossy().into_owned());
                route
            }
            ShortcutKind::Confirmed => pc_route(None, None, path, &path.to_string_lossy()),
            ShortcutKind::NeedsConfirmation { target, arguments } => {
                return Ok(LocalFile::NeedsConfirmation(localscan::PendingShortcut {
                    shortcut: path.to_path_buf(),
                    folder: None,
                    title,
                    target,
                    arguments,
                }))
            }
            ShortcutKind::Invalid(reason) => bail!("{reason}"),
            ShortcutKind::Unreadable => bail!("That shortcut can't be read."),
        };
        return Ok(LocalFile::Game(new_game("local", &title, "Custom", route)));
    }
    if catalog::systems_for_extension(&ext).is_empty() {
        bail!("That file type isn't a supported game or ROM format.");
    }
    let system = system_for_file(path);
    let route = GameRoute {
        source_id: ROM_SOURCE.into(),
        store: "Emulator".into(),
        app_id: Some(key_of(path)),
        launch_target: path.to_string_lossy().into_owned(),
        install_path: path.parent().map(|p| p.to_string_lossy().into_owned()),
        installed: Some(true),
        system: system.map(|s| s.id.to_string()),
        ..Default::default()
    };
    Ok(LocalFile::Game(new_game("rom", &title, "Emulator", route)))
}

pub fn pickable_extensions() -> Vec<String> {
    let mut exts: Vec<String> = vec!["exe".into(), "lnk".into(), "url".into()];
    for system in catalog::SYSTEMS {
        for ext in system.extensions {
            let e = ext.trim_start_matches('.').to_string();
            if !exts.contains(&e) {
                exts.push(e);
            }
        }
    }
    exts
}

pub fn set_emulator(
    conn: &Connection,
    game_id: &str,
    route_index: usize,
    emulator_id: Option<&str>,
) -> Result<()> {
    let game = db::get_game(conn, game_id)?.ok_or_else(|| anyhow!("Game not found."))?;
    let mut routes = game.routes.clone();
    let route = routes
        .get_mut(route_index)
        .ok_or_else(|| anyhow!("That launch route doesn't exist."))?;
    if route.source_id != ROM_SOURCE {
        bail!("Only ROM routes use an emulator.");
    }
    if let Some(id) = emulator_id {
        if db::emulator_profile(conn, id)?.is_none() {
            bail!("That emulator profile doesn't exist.");
        }
    }
    route.emulator_id = emulator_id.map(String::from);
    db::set_routes(conn, game_id, routes)
}

#[cfg(test)]
#[path = "local.tests.rs"]
mod tests;
