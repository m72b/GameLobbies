// Finds save folders and decides which folders may be used as one.
// The catalog (save_catalog.json) is keyed by store and app ID, never by title. Its paths start with
// a Windows known folder, which is asked from Windows, so a moved Documents folder is followed.
// Games that aren't in the catalog are looked up in the bundled community list (save_community.rs),
// also by store number; those folders are always a choice, never used without the user's consent.
// When no route of a game is listed by number, the community list is searched for its exact title.
// Such a folder is offered only if it exists, says that it was matched by name, and belongs to no
// single version (an empty route key). A route that runs in an emulator is never matched by name.
// Steam's own per-game cloud folder (`userdata/<account>/<app id>/remote`) is offered as well, but
// only as a choice: a PC can have several Steam accounts. `exact` is reserved for one catalog match
// whose folders exist. `Guard` refuses drives, user and system folders and anything that contains
// them, the app's own data and the backup store, so a broad folder can't be backed up by mistake.

use crate::db::route_identity;
use crate::localscan::path_key;
use crate::save_backups::StoredRoot;
use crate::save_community as community;
use crate::save_files as files;
use crate::tracker::is_within;
use crate::types::{non_empty, Game, GameRoute};
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

const MAX_TITLE: usize = 50;
const MAX_FOLDER_NAME: usize = 25;
const MAX_CHOICES: usize = 8;
const UNITY_LOGS: [&str; 3] = ["Player.log", "Player-prev.log", "output_log.txt"];

#[derive(Clone, Debug, Default)]
pub struct Folders {
    pub documents: Option<PathBuf>,
    pub saved_games: Option<PathBuf>,
    pub local: Option<PathBuf>,
    pub local_low: Option<PathBuf>,
    pub roaming: Option<PathBuf>,
    pub profile: Option<PathBuf>,
    pub public: Option<PathBuf>,
    pub program_data: Option<PathBuf>,
    pub steam: Vec<PathBuf>,
}

#[cfg(windows)]
fn known_folder(id: &windows_sys::core::GUID) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::SHGetKnownFolderPath;
    let mut raw: *mut u16 = std::ptr::null_mut();
    // SAFETY: Windows allocates a null-terminated string, which is copied and freed exactly once.
    let path = unsafe {
        let result = SHGetKnownFolderPath(id, 0, std::ptr::null_mut(), &mut raw);
        let path = (result == 0 && !raw.is_null()).then(|| {
            let mut len = 0;
            while *raw.add(len) != 0 {
                len += 1;
            }
            std::ffi::OsString::from_wide(std::slice::from_raw_parts(raw, len))
        });
        CoTaskMemFree(raw as *const _);
        path
    };
    path.map(PathBuf::from).filter(|p| p.is_absolute())
}

impl Folders {
    #[cfg(windows)]
    pub fn from_windows() -> Self {
        use windows_sys::Win32::UI::Shell::{
            FOLDERID_Documents, FOLDERID_LocalAppData, FOLDERID_LocalAppDataLow, FOLDERID_Profile,
            FOLDERID_ProgramData, FOLDERID_Public, FOLDERID_RoamingAppData, FOLDERID_SavedGames,
        };
        Self {
            documents: known_folder(&FOLDERID_Documents),
            saved_games: known_folder(&FOLDERID_SavedGames),
            local: known_folder(&FOLDERID_LocalAppData),
            local_low: known_folder(&FOLDERID_LocalAppDataLow),
            roaming: known_folder(&FOLDERID_RoamingAppData),
            profile: known_folder(&FOLDERID_Profile),
            public: known_folder(&FOLDERID_Public),
            program_data: known_folder(&FOLDERID_ProgramData),
            steam: crate::importers::steam::steam_client_dirs(),
        }
    }

    #[cfg(not(windows))]
    pub fn from_windows() -> Self {
        Self::default()
    }

    fn base(&self, variable: &str) -> Option<&Path> {
        let base = match variable {
            "<documents>" => &self.documents,
            "<savedGames>" => &self.saved_games,
            "<localAppData>" => &self.local,
            "<localLow>" => &self.local_low,
            "<roamingAppData>" => &self.roaming,
            "<profile>" => &self.profile,
            "<public>" => &self.public,
            "<programData>" => &self.program_data,
            _ => return None,
        };
        base.as_deref()
    }

    fn expand(&self, template: &str) -> Option<PathBuf> {
        let (variable, rest) = template.split_once('/')?;
        files::check_relative(rest).ok()?;
        Some(files::join(self.base(variable)?, rest))
    }

    fn bases(&self, variable: &str, route: &GameRoute) -> Vec<PathBuf> {
        match variable {
            "<steamUserdata>" => self.steam.iter().map(|s| s.join("userdata")).collect(),
            "<install>" => non_empty(&route.install_path)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .into_iter()
                .collect(),
            _ => self
                .base(variable)
                .map(Path::to_path_buf)
                .into_iter()
                .collect(),
        }
    }
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CatalogEntry {
    title: String,
    ids: BTreeMap<String, Vec<String>>,
    roots: Vec<StoredRoot>,
    #[serde(default)]
    exclusions: Vec<String>,
}

static CATALOG: LazyLock<Vec<CatalogEntry>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("save_catalog.json")).unwrap_or_else(|e| {
        log::error!("The save folder catalog could not be read: {e}");
        Vec::new()
    })
});

fn store_of(route: &GameRoute) -> Option<&'static str> {
    match route.source_id.as_str() {
        "steam" => Some("steam"),
        "gog-galaxy" | "gog-account" => Some("gog"),
        "epic" => Some("epic"),
        _ => None,
    }
}

pub fn store_id(route: &GameRoute) -> Option<(&'static str, &str)> {
    Some((store_of(route)?, non_empty(&route.app_id)?))
}

fn catalog_entry(route: &GameRoute) -> Option<&'static CatalogEntry> {
    let (store, app_id) = store_id(route)?;
    CATALOG.iter().find(|e| {
        e.ids
            .get(store)
            .is_some_and(|ids| ids.iter().any(|i| i == app_id))
    })
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Confidence {
    Exact,
    Choose,
    NotFound,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub id: String,
    pub route_key: String,
    pub route_label: String,
    pub label: String,
    pub confidence: Confidence,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub roots: Vec<StoredRoot>,
    pub exclusions: Vec<String>,
}

fn candidate_id(route_key: &str, roots: &[StoredRoot]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(route_key.as_bytes());
    for root in roots {
        hasher.update(format!("\0{}\0{}", root.id, files::fold(&root.path)));
    }
    files::hex(&hasher.finalize())[..32].to_string()
}

fn steam_cloud_folders(folders: &Folders, app_id: &str) -> Vec<PathBuf> {
    if app_id.is_empty() || app_id.len() > 12 || !app_id.bytes().all(|b| b.is_ascii_digit()) {
        return Vec::new();
    }
    let mut found = Vec::new();
    for steam in &folders.steam {
        let Ok(accounts) = std::fs::read_dir(steam.join("userdata")) else {
            continue;
        };
        for account in accounts.flatten() {
            let name = account.file_name().to_string_lossy().into_owned();
            if name.is_empty() || name.len() > 20 || !name.bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            let remote = account.path().join(app_id).join("remote");
            let used = std::fs::read_dir(&remote).is_ok_and(|mut e| e.next().is_some());
            if used && !crate::platform::is_reparse_point(&remote) {
                found.push(remote);
            }
        }
    }
    found.sort();
    found
}

struct Suggestion {
    label: String,
    confidence: Confidence,
    note: String,
    paths: Vec<String>,
    exclusions: Vec<String>,
}

fn drop_nested(paths: &mut Vec<String>) {
    let all: Vec<String> = paths.iter().map(|p| key(p)).collect();
    let mut kept: Vec<String> = Vec::new();
    paths.retain(|p| {
        let own = key(p);
        let inside = all.iter().any(|a| *a != own && is_within(a, &own));
        let keep = !inside && !kept.contains(&own);
        if keep {
            kept.push(own);
        }
        keep
    });
}

pub fn list_for<'a>(games: impl Iterator<Item = &'a Game> + Clone) -> community::List {
    community::List::for_games(
        games.clone().flat_map(|g| &g.routes).filter_map(store_id),
        games.map(|g| g.title.as_str()),
    )
}

fn community_folders(
    entries: &[&community::Entry],
    store: Option<&str>,
    route: &GameRoute,
    folders: &Folders,
    guard: &Guard,
) -> Vec<Suggestion> {
    let mut out: Vec<Suggestion> = Vec::new();
    for entry in entries {
        for found in entry_folders(entry, store, route, folders, guard) {
            if !out.iter().any(|o| o.paths == found.paths) {
                out.push(found);
            }
        }
    }
    if out.iter().any(|s| s.confidence == Confidence::Choose) {
        out.retain(|s| s.confidence == Confidence::Choose);
    }
    out.truncate(MAX_CHOICES);
    out
}

fn entry_folders(
    entry: &community::Entry,
    store: Option<&str>,
    route: &GameRoute,
    folders: &Folders,
    guard: &Guard,
) -> Vec<Suggestion> {
    let title: String = entry.title.chars().take(MAX_TITLE).collect();
    let registry = entry.registry;
    let install = non_empty(&route.install_path).and_then(|p| resolved(Path::new(p)));
    let mut together: Vec<String> = Vec::new();
    let mut apart: Vec<String> = Vec::new();
    let mut expected = None;
    let mut truncated = false;
    for template in entry.paths_for(store) {
        let Some((variable, rest)) = template.split_once('/') else {
            continue;
        };
        let bases = folders.bases(variable, route);
        let found: Vec<String> = bases
            .iter()
            .flat_map(|base| {
                let (found, cut) = community::resolve(base, rest);
                truncated |= cut;
                found
            })
            .filter_map(|path| guard.check(&path).ok())
            .filter(|path| install.as_ref().is_none_or(|i| !is_within(&key(path), i)))
            .collect();
        if found.is_empty() && expected.is_none() && variable != "<install>" {
            expected = bases
                .first()
                .and_then(|b| community::expected(b, rest))
                .filter(|p| !p.exists() && !guard.is_broad(p));
        }
        if found.len() == 1 {
            together.extend(found);
        } else {
            apart.extend(found);
        }
    }
    drop_nested(&mut together);
    apart.retain(|p| !together.iter().any(|t| is_within(&key(t), &key(p))));
    drop_nested(&mut apart);
    let left_out = truncated || together.len() > files::MAX_ROOTS || apart.len() > MAX_CHOICES;
    together.truncate(files::MAX_ROOTS);
    apart.truncate(MAX_CHOICES);
    let note = |several: bool| {
        let mut parts = vec![if entry.second_list {
            "Source: BloodShed's extra list for Ludusavi. Check that this is where your saves are."
        } else {
            "Source: PCGamingWiki, through the Ludusavi list. Check that this is where your saves are."
        }];
        if store.is_none() {
            parts.push("It was matched by the game's name, not by a store number.");
        }
        if several {
            parts.push("There is more than one matching folder, for example one for each account.");
        }
        if left_out {
            parts.push("Some matching folders aren't shown.");
        }
        if entry.shared {
            parts.push("Another game of the same series may keep its saves in the same folder.");
        }
        if registry {
            parts.push(
                "This game also keeps save data in the Windows registry, which isn't backed up.",
            );
        }
        parts.join(" ")
    };
    let suggest = |label: String, confidence, note: String, paths: Vec<String>| Suggestion {
        exclusions: UNITY_LOGS.map(Into::into).to_vec(),
        label,
        confidence,
        note,
        paths,
    };
    let mut out = Vec::new();
    if !together.is_empty() {
        out.push(suggest(
            title.clone(),
            Confidence::Choose,
            note(false),
            together,
        ));
    }
    for path in apart {
        let name: String = Path::new(&path)
            .file_name()
            .map(|n| n.to_string_lossy().chars().take(MAX_FOLDER_NAME).collect())
            .unwrap_or_default();
        out.push(suggest(
            format!("{title} ({name})"),
            Confidence::Choose,
            note(true),
            vec![path],
        ));
    }
    if let Some(path) = expected.filter(|_| out.is_empty()) {
        out.push(suggest(
            title,
            Confidence::NotFound,
            "According to a community list, the game keeps its saves here, but the folder doesn't exist yet. Play and save once, or choose another folder.".into(),
            vec![path.to_string_lossy().into_owned()],
        ));
    }
    out
}

fn numbered_roots(paths: Vec<String>) -> Vec<StoredRoot> {
    paths
        .into_iter()
        .enumerate()
        .map(|(i, path)| StoredRoot {
            id: format!("folder-{}", i + 1),
            path,
        })
        .collect()
}

fn named_folders(
    game: &Game,
    list: &community::List,
    folders: &Folders,
    guard: &Guard,
) -> Vec<Candidate> {
    let entries = list.named(&game.title);
    let mut out: Vec<Candidate> = Vec::new();
    for route in &game.routes {
        let emulated =
            route.source_id == crate::local::ROM_SOURCE || non_empty(&route.emulator_id).is_some();
        if entries.is_empty() || emulated {
            continue;
        }
        for found in community_folders(&entries, None, route, folders, guard) {
            if found.confidence == Confidence::NotFound {
                continue;
            }
            let roots = numbered_roots(found.paths);
            let id = candidate_id("", &roots);
            if out.iter().any(|c| c.id == id) {
                continue;
            }
            out.push(Candidate {
                id,
                route_key: String::new(),
                route_label: String::new(),
                label: found.label,
                confidence: found.confidence,
                note: Some(found.note),
                roots,
                exclusions: found.exclusions,
            });
        }
    }
    out
}

pub fn detect(
    game: &Game,
    list: &community::List,
    folders: &Folders,
    guard: &Guard,
) -> Vec<Candidate> {
    let mut out: Vec<Candidate> = Vec::new();
    let mut listed = false;
    for route in &game.routes {
        let Some((store, app_id)) = store_id(route) else {
            continue;
        };
        let route_key = route_identity(route);
        if out.iter().any(|c| c.route_key == route_key) {
            continue;
        }
        let route_label = crate::links::route_display(route);
        let make =
            |label: String, confidence, note, roots: Vec<StoredRoot>, exclusions| Candidate {
                id: candidate_id(&route_key, &roots),
                route_key: route_key.clone(),
                route_label: route_label.clone(),
                label,
                confidence,
                note,
                roots,
                exclusions,
            };
        if let Some(entry) = catalog_entry(route) {
            listed = true;
            let expected: Vec<StoredRoot> = entry
                .roots
                .iter()
                .filter_map(|r| {
                    Some(StoredRoot {
                        id: r.id.clone(),
                        path: folders.expand(&r.path)?.to_string_lossy().into_owned(),
                    })
                })
                .collect();
            let existing: Vec<StoredRoot> = expected
                .iter()
                .filter_map(|r| {
                    Some(StoredRoot {
                        id: r.id.clone(),
                        path: guard.check(Path::new(&r.path)).ok()?,
                    })
                })
                .collect();
            if existing.is_empty() {
                if !expected.is_empty() {
                    out.push(make(
                        entry.title.clone(),
                        Confidence::NotFound,
                        Some("This is where the game usually keeps its saves, but the folder doesn't exist yet. Play and save once, or choose another folder.".into()),
                        expected,
                        entry.exclusions.clone(),
                    ));
                }
            } else {
                let partial = existing.len() < entry.roots.len();
                out.push(make(
                    entry.title.clone(),
                    Confidence::Exact,
                    partial.then(|| {
                        "Some of this game's usual save folders don't exist yet and are left out."
                            .to_string()
                    }),
                    existing,
                    entry.exclusions.clone(),
                ));
            }
        } else {
            let entries = list.find(store, app_id);
            listed |= !entries.is_empty();
            for found in community_folders(&entries, Some(store), route, folders, guard) {
                let roots = numbered_roots(found.paths);
                out.push(make(
                    found.label,
                    found.confidence,
                    Some(found.note),
                    roots,
                    found.exclusions,
                ));
            }
        }
        if store == "steam" {
            let offered: Vec<String> = out
                .iter()
                .filter(|c| c.confidence != Confidence::NotFound)
                .flat_map(|c| c.roots.iter().map(|r| key(&r.path)))
                .collect();
            for path in steam_cloud_folders(folders, app_id) {
                let Ok(path) = guard.check(&path) else {
                    continue;
                };
                if offered.iter().any(|o| is_within(o, &key(&path))) {
                    continue;
                }
                out.push(make(
                    "Steam Cloud folder".into(),
                    Confidence::Choose,
                    Some("Steam keeps this game's cloud files here, one folder per Steam account. Check that it is your account and holds your saves.".into()),
                    vec![StoredRoot {
                        id: "main".into(),
                        path,
                    }],
                    Vec::new(),
                ));
            }
        }
    }
    if !listed {
        out.extend(named_folders(game, list, folders, guard));
    }
    out
}

#[derive(Clone, Debug, Default)]
pub struct Guard {
    pub containers: Vec<String>,
    pub trees: Vec<String>,
    pub accounts: Vec<String>,
}

fn real_path(path: &Path) -> Result<String> {
    let real = std::fs::canonicalize(path)
        .with_context(|| format!("The folder {} could not be opened", path.display()))?;
    let text = real
        .to_str()
        .ok_or_else(|| anyhow!("That folder's path can't be stored."))?;
    if text.starts_with(r"\\?\UNC\") {
        bail!("Network folders aren't supported. Choose a folder on this PC.");
    }
    let text = text.strip_prefix(r"\\?\").unwrap_or(text);
    if crate::platform::is_remote_drive(text) {
        bail!("Network folders aren't supported. Choose a folder on this PC.");
    }
    Ok(text.to_string())
}

pub fn resolved(path: &Path) -> Option<String> {
    let real = std::fs::canonicalize(path).ok()?;
    let text = real.to_str()?;
    let text = match text.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => text.strip_prefix(r"\\?\").unwrap_or(text).to_string(),
    };
    Some(key(&text))
}

pub fn key(path: &str) -> String {
    path_key(path).unwrap_or_else(|| files::fold(path))
}

impl Guard {
    pub fn new(folders: &Folders, data_dir: &Path, stores: &[PathBuf]) -> Self {
        let mut guard = Self::default();
        let text = |p: &Path| key(&p.to_string_lossy());
        for steam in &folders.steam {
            guard.accounts.push(text(&steam.join("userdata")));
        }
        for folder in [
            &folders.documents,
            &folders.saved_games,
            &folders.local,
            &folders.local_low,
            &folders.roaming,
            &folders.profile,
        ]
        .into_iter()
        .flatten()
        {
            guard.containers.push(text(folder));
        }
        if let Some(documents) = &folders.documents {
            guard.containers.push(text(&documents.join("My Games")));
        }
        if let Some(local) = &folders.local {
            guard.containers.push(text(&local.join("Packages")));
        }
        for folder in [&folders.public, &folders.program_data]
            .into_iter()
            .flatten()
        {
            guard.containers.push(text(folder));
        }
        if let Some(public) = &folders.public {
            guard.containers.push(text(&public.join("Documents")));
        }
        if let Some(profile) = &folders.profile {
            for name in ["Desktop", "Downloads", "AppData", "OneDrive", "Saved Games"] {
                guard.containers.push(text(&profile.join(name)));
            }
        }
        for steam in &folders.steam {
            for name in ["", "userdata", "steamapps", "steamapps\\common"] {
                guard.containers.push(text(&steam.join(name)));
            }
        }
        for name in [
            "ProgramFiles",
            "ProgramFiles(x86)",
            "ProgramW6432",
            "ProgramData",
            "PUBLIC",
            "USERPROFILE",
            "LOCALAPPDATA",
            "APPDATA",
            "OneDrive",
        ] {
            if let Some(path) = std::env::var(name).ok().and_then(|v| path_key(&v)) {
                guard.containers.push(path);
            }
        }
        for name in ["SystemRoot", "windir"] {
            if let Some(path) = std::env::var(name).ok().and_then(|v| path_key(&v)) {
                guard.trees.push(path);
            }
        }
        guard.trees.push(text(data_dir));
        guard.trees.extend(stores.iter().map(|s| text(s)));
        for list in [&mut guard.trees, &mut guard.containers, &mut guard.accounts] {
            let real: Vec<String> = list.iter().filter_map(|p| resolved(Path::new(p))).collect();
            list.extend(real);
        }
        guard
    }

    fn is_broad(&self, path: &Path) -> bool {
        let own = key(&path.to_string_lossy());
        self.containers
            .iter()
            .chain(&self.trees)
            .any(|c| is_within(&own, c))
    }

    pub fn check(&self, path: &Path) -> Result<String> {
        let shown = path.to_string_lossy();
        if !path.is_absolute() || shown.starts_with(r"\\") {
            bail!("Choose a folder on this PC.");
        }
        let real = real_path(path)?;
        if !Path::new(&real).is_dir() {
            bail!("{real} is not a folder.");
        }
        let own = key(&real);
        if Path::new(&real).parent().is_none() {
            bail!("A whole drive can't be a save folder. Choose the folder that holds only the saves.");
        }
        if self
            .trees
            .iter()
            .any(|t| is_within(t, &own) || is_within(&own, t))
        {
            bail!("That is a Windows folder or GameLobbies's own folder (or contains one). Choose the folder that holds only the saves.");
        }
        if self.containers.iter().any(|c| is_within(&own, c)) {
            bail!("That folder holds much more than one game's saves. Choose the folder that holds only the saves.");
        }
        let parent = Path::new(&own).parent().map(|p| key(&p.to_string_lossy()));
        if parent.is_some_and(|p| self.accounts.contains(&p)) {
            bail!("That folder holds the cloud saves of every Steam game. Choose the folder of one game inside it.");
        }
        Ok(real)
    }
}

pub fn check_roots(paths: &[String]) -> Result<()> {
    if paths.is_empty() || paths.len() > files::MAX_ROOTS {
        bail!("Choose between 1 and {} folders.", files::MAX_ROOTS);
    }
    let keys: Vec<String> = paths.iter().map(|p| key(p)).collect();
    for (i, a) in keys.iter().enumerate() {
        for b in &keys[i + 1..] {
            if is_within(a, b) || is_within(b, a) {
                bail!(
                    "The same folder can't be added twice, and one folder can't be inside another."
                );
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "save_detection.tests.rs"]
mod tests;
