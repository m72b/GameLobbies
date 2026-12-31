//! Which library ROM game a running emulator has loaded.
//!
//! An emulator is one program shared by many games, so its process alone says nothing about the
//! game (see `tracker`, "Emulator games"). This module looks at a few emulator processes, and
//! only at them, to name the ROM game in them, so the tracker can (1) follow emulators the user
//! opened outside GameLobbies (as `detected` sessions, with `detectExternalLaunches` on) and
//! (2) move the session when the user switches game inside the emulator.
//!
//! **Which processes.** Only a configured emulator profile's executable or a known emulator's
//! file name (`catalog::match_executable`; a name that is also an ordinary word, such as
//! `eden.exe`, only inside an emulator library root), and only while it owns a play window; or a
//! process GameLobbies started for a ROM route (`Tracker::watch_rom_process`; never the program
//! of a PC game started through a custom launcher or a launch type). [`EmuProcess`] and
//! [`Request`] can only be made here, from those checks. No other process is ever opened: anti-cheat drivers watch for handle access to games, and other programs' files are
//! none of our business. Process memory is never read and `PROCESS_VM_READ` is never asked for:
//! emulator internals change between versions, and reading another process's memory is what
//! scanners flag as malware.
//!
//! **What a game is.** [`RomIndex`] maps the library's installed ROM routes (long-form,
//! normalized paths) to their game: the launch target itself, the files a `.cue`/`.gdi`/`.m3u`
//! lists (an emulator opens the `.bin`/`.chd`, not the sheet; parsed with bounded size and
//! count, off the async threads, no lock held), the image beside a `.ccd`/`.mds`, and for folder
//! formats (PS3, PS4, Wii U, Xbox 360 folders; `catalog::FolderFormat`) any file inside the
//! game's folder. A path that belongs to two games is ambiguous and matches nothing. Windows
//! names an open file by where it really is (a mapped drive as its share, a `subst` drive or a
//! junction as its target), so each indexed folder is also stored as Windows resolves it, asked
//! once per folder when the index is built, never per poll. The tracker rebuilds the index in the
//! background, only when ROM routes, emulator profiles or emulator roots changed, re-reading only
//! sheets whose size or write time changed ([`SheetCache`], [`fingerprint`]).
//!
//! **Evidence**, most trusted first ([`Watcher::observe`]):
//! 1. Files the emulator has open: the handle list of that one process
//!    (`NtQueryInformationProcess(ProcessHandleInformation)`, not the system-wide handle table),
//!    each file handle duplicated, checked to be a disk file with `GetFileType` BEFORE it is
//!    named (naming a pipe can block forever), then `GetFinalPathNameByHandleW`. Counts, buffers
//!    and time are bounded, every handle is closed, and the whole inspection runs on a blocking
//!    thread with a timeout; while a stuck inspection is still running, no other one starts.
//!    Files on network volumes (told apart by the device, with no network round trip) are named
//!    on a separate thread the inspection doesn't wait for past its deadline: an unresponsive
//!    share leaves only that thread waiting, and network files are skipped until it returns.
//!    After [`MAX_FAILED_INSPECTIONS`] unfinished inspections in a row, a detected game known only
//!    from its files is no longer reported.
//! 2. The command line (`ProcessCommandLineInformation`, limited query rights): it names the
//!    first game, but goes stale when the user switches game inside the emulator.
//! 3. RetroArch's content history, only when it was written after the process started: it says
//!    which game was loaded last, not that it is still loaded. Written after the process
//!    started, it is newer than the command line, so it wins over it.
//! 4. The window title, matched conservatively against the library's ROM games of the
//!    emulator's systems: an exact cleaned title or file stem, and exactly one game.
//!
//! Files and the title say what is loaded NOW; the command line and the history are claims about
//! a moment in the past, so a present-tense answer for another game makes them stale once the
//! switch is confirmed. While loading, emulators open many files briefly (a game list, covers),
//! so an answer counts only when exactly one game matches, and the same answer must come in two
//! consecutive polls before a game starts or replaces another.
//!
//! **When a game ends.** Some emulators read a small ROM into memory and close the file, so a
//! vanished handle proves nothing. The identified game is kept while the window title is
//! unchanged (numbers such as the FPS ignored, [`title_signature`]); it ends when nothing
//! identifies a game any more AND the title changed, when another game is confirmed, or when the
//! process exits. In an emulator the user opened, a game held only by a command line or history
//! claim also ends when the title changes with nothing in the present naming it (an hour in a
//! menu is not play), and that claim can't start it again; one title change within
//! [`LOAD_GRACE_POLLS`] of the start is allowed, as emulators show the game's name once it has
//! loaded. In a launched emulator an uncontradicted claim keeps its game until the process
//! exits, as a launch from GameLobbies always did.
//!
//! **Launched processes.** A positive identification overrides the launched-game attribution for
//! that process ([`Output::overridden`]); a launched emulator in which nothing is ever identified
//! counts for its launched game until it exits, exactly as before. With `detectExternalLaunches`
//! off only launched processes are looked at; another game identified there ends the launched
//! game's session but is not tracked itself (the session policy only picks up detected games
//! with detection on).
//!
//! Everything here except [`inspect`] and the Windows module is pure and unit-tested.

use crate::catalog;
use crate::tracker::{is_within, normalize_path, PathGuard};
use crate::types::{EmulatorProfile, Game};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Largest cue/gdi/m3u sheet or `retroarch.cfg` read.
pub const MAX_SHEET_BYTES: u64 = 256 * 1024;
/// Files one sheet may list (the rest are ignored).
pub const MAX_SHEET_ENTRIES: usize = 64;
/// Largest RetroArch history read.
pub const MAX_HISTORY_BYTES: u64 = 2 * 1024 * 1024;
/// Distinct open files kept per process.
pub const MAX_OPEN_FILES: usize = 4096;
/// Handles of one process looked at.
pub const MAX_HANDLES: usize = 65_536;
/// Command-line arguments looked at.
pub const MAX_ARGS: usize = 64;
/// A whole poll's inspection; past it the poll goes on without the evidence.
pub const INSPECT_TIMEOUT: Duration = Duration::from_secs(4);
/// Consecutive polls with the same answer before a game starts or replaces another.
pub const CONFIRM_POLLS: u8 = 2;
/// Shortest title key used for title matching (shorter names match too much).
const MIN_TITLE_KEY: usize = 3;
/// Title pieces combined at most when matching (`Castlevania - Symphony of the Night`).
const MAX_TITLE_TOKENS: usize = 12;

// ---------------------------------------------------------------------------
// Matching

/// What a piece of evidence names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Match {
    None,
    One(String),
    /// Several games: no answer (but a claim may pick one of them).
    Many(BTreeSet<String>),
}

impl Match {
    fn from_set(found: BTreeSet<String>) -> Self {
        match found.len() {
            0 => Match::None,
            1 => Match::One(found.into_iter().next().unwrap_or_default()),
            _ => Match::Many(found),
        }
    }

    fn one(&self) -> Option<&str> {
        match self {
            Match::One(id) => Some(id),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default)]
struct RomGame {
    system: Option<String>,
    /// `catalog::title_key` of the title, the file stem and (folder formats) the folder name.
    keys: Vec<String>,
}

/// The library's installed ROM games by the files an emulator opens for them.
#[derive(Debug, Default)]
pub struct RomIndex {
    /// Normalized long path → games using it (two or more = ambiguous).
    files: HashMap<String, BTreeSet<String>>,
    /// (normalized game folder, game id) of folder-format games.
    folders: Vec<(String, String)>,
    games: HashMap<String, RomGame>,
    /// Normalized executable of each emulator profile → its systems.
    profiles: HashMap<String, Vec<String>>,
    /// Emulator library roots (normalized): an ambiguous emulator file name counts there.
    roots: Vec<String>,
}

/// The file names a `.cue`, `.gdi` or `.m3u` sheet lists, as written (at most
/// [`MAX_SHEET_ENTRIES`]). Other formats list nothing.
pub fn sheet_entries(ext: &str, text: &str) -> Vec<String> {
    let lines = text
        .lines()
        .map(|l| l.trim_matches(['\u{feff}', ' ', '\t']));
    let entries: Vec<String> = match ext {
        ".cue" => lines
            .filter_map(|line| {
                let rest = line
                    .get(..5)
                    .filter(|head| head.eq_ignore_ascii_case("file "))
                    .map(|_| line[5..].trim())?;
                if let Some(quoted) = rest.strip_prefix('"') {
                    return quoted.split_once('"').map(|(name, _)| name.to_string());
                }
                // Unquoted: the name, then the file type (`BINARY`, `WAVE`, ...).
                rest.rsplit_once(char::is_whitespace)
                    .map(|(name, _)| name.trim().to_string())
                    .or_else(|| Some(rest.to_string()))
            })
            .collect(),
        ".gdi" => lines
            .skip(1)
            .filter_map(|line| {
                // `track start type sector-size file offset`; the file may be quoted.
                let mut rest = line;
                for _ in 0..4 {
                    rest = rest.trim_start();
                    rest = &rest[rest.find(char::is_whitespace)?..];
                }
                let rest = rest.trim();
                if let Some(quoted) = rest.strip_prefix('"') {
                    return quoted.split_once('"').map(|(name, _)| name.to_string());
                }
                rest.split_whitespace().next().map(String::from)
            })
            .collect(),
        ".m3u" | ".m3u8" => lines
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(String::from)
            .collect(),
        _ => Vec::new(),
    };
    entries
        .into_iter()
        .filter(|e| !e.is_empty())
        .take(MAX_SHEET_ENTRIES)
        .collect()
}

/// `name` from a sheet in folder `dir` (both normalized), as a normalized path.
fn resolve_entry(dir: &str, name: &str) -> Option<String> {
    normalize_path(name).or_else(|| normalize_path(&format!("{dir}\\{name}")))
}

fn file_stem(path: &str) -> &str {
    let name = path.rsplit('\\').next().unwrap_or(path);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

fn parent(path: &str) -> Option<&str> {
    path.rsplit_once('\\').map(|(dir, _)| dir)
}

/// The game folder of a folder-format launch target (normalized): `...\game\PS3_GAME\USRDIR\
/// EBOOT.BIN` → `...\game`; a Wii U `...\game\code\x.rpx` → `...\game`. `system` limits the
/// formats tried when the route names one.
pub fn folder_root(target: &str, system: Option<&str>) -> Option<String> {
    let systems = catalog::SYSTEMS
        .iter()
        .filter(|s| system.is_none_or(|id| s.id == id));
    // A game folder is never a drive root.
    let usable = |root: &str| root.contains('\\') && !root.ends_with('\\');
    for s in systems {
        for format in s.folder_formats {
            if format.targets.is_empty() {
                // Wii U: the .rpx in code\.
                let code = parent(target).filter(|dir| dir.rsplit('\\').next() == Some("code"));
                if let Some(root) = code.and_then(parent).filter(|r| usable(r)) {
                    if target.ends_with(".rpx") {
                        return Some(root.to_string());
                    }
                }
            }
            for t in format.targets {
                let tail = format!("\\{}", t.to_lowercase().replace('/', "\\"));
                if let Some(root) = target.strip_suffix(&tail).filter(|r| usable(r)) {
                    return Some(root.to_string());
                }
            }
        }
    }
    None
}

/// Sheets (`.cue`, `.gdi`, `.m3u`) read by earlier index builds, by path, with the size and
/// last write time they had: a rebuild reads only the sheets that changed.
#[derive(Debug, Default)]
pub struct SheetCache {
    sheets: HashMap<String, (u64, i64, Option<String>)>,
}

impl SheetCache {
    /// A sheet's text, from the cache while its size and write time are unchanged. Blocking.
    fn read(&mut self, path: &str, used: &mut HashSet<String>) -> Option<String> {
        used.insert(path.to_string());
        let meta = std::fs::metadata(path).ok()?;
        let written = meta
            .modified()
            .ok()
            .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
            .and_then(|d| i64::try_from(d.as_millis()).ok())
            .unwrap_or(0);
        if let Some((len, at, text)) = self.sheets.get(path) {
            if *len == meta.len() && *at == written {
                return text.clone();
            }
        }
        let text = read_bounded(Path::new(path), MAX_SHEET_BYTES);
        self.sheets
            .insert(path.to_string(), (meta.len(), written, text.clone()));
        text
    }

    /// Forgets sheets no ROM route uses any more.
    fn keep(&mut self, used: &HashSet<String>) {
        self.sheets.retain(|path, _| used.contains(path));
    }
}

/// What the ROM index is made of: installed ROM routes (with their game's title), emulator
/// profiles and emulator roots. Equal fingerprints build equal indexes, so a library edit that
/// touches none of these needs no rebuild.
pub fn fingerprint(games: &[Game], profiles: &[EmulatorProfile], roots: &[String]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut parts: Vec<String> = Vec::new();
    for game in games {
        for r in game
            .routes
            .iter()
            .filter(|r| r.source_id == crate::local::ROM_SOURCE)
        {
            parts.push(format!(
                "r\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{:?}\u{1f}{:?}",
                game.id, game.title, r.launch_target, r.installed, r.system
            ));
        }
    }
    for p in profiles {
        parts.push(format!("p\u{1f}{}\u{1f}{:?}", p.executable, p.systems));
    }
    for root in roots {
        parts.push(format!("e\u{1f}{root}"));
    }
    parts.sort();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut hasher);
    hasher.finish()
}

impl RomIndex {
    /// [`RomIndex::build_with`] without emulator roots or folder resolution (tests).
    #[cfg(test)]
    pub fn build(
        games: &[Game],
        profiles: &[EmulatorProfile],
        key: impl FnMut(&str) -> Option<String>,
        read: impl FnMut(&str) -> Option<String>,
    ) -> Self {
        Self::build_with(games, profiles, &[], key, read, |_| None)
    }

    /// Builds the index. `key` turns a stored path into a normalized long path (the disk is
    /// asked only for 8.3 names); `read` returns a sheet's text (bounded) or `None`;
    /// `canonical` gives the folder Windows resolves a normalized folder to (a mapped network
    /// drive, a `subst` drive or a junction lead elsewhere), asked once per distinct folder, so
    /// the open-file paths, which Windows reports resolved, match either way. `roots`: the
    /// emulator library roots (normalized).
    pub fn build_with(
        games: &[Game],
        profiles: &[EmulatorProfile],
        roots: &[String],
        mut key: impl FnMut(&str) -> Option<String>,
        mut read: impl FnMut(&str) -> Option<String>,
        mut canonical: impl FnMut(&str) -> Option<String>,
    ) -> Self {
        let mut index = RomIndex {
            roots: roots.to_vec(),
            ..Default::default()
        };
        for game in games {
            for route in game
                .routes
                .iter()
                .filter(|r| r.source_id == crate::local::ROM_SOURCE)
                .filter(|r| r.installed != Some(false))
            {
                let Some(target) = key(&route.launch_target) else {
                    continue;
                };
                let entry = index.games.entry(game.id.clone()).or_default();
                if entry.system.is_none() {
                    entry.system = route.system.clone();
                }
                let mut keys = vec![
                    catalog::title_key(&game.title),
                    catalog::title_key(file_stem(&target)),
                ];
                let ext = catalog::extension_of(&target).unwrap_or_default();
                let mut files = vec![target.clone()];
                if let Some(dir) = parent(&target) {
                    match ext.as_str() {
                        ".cue" | ".gdi" | ".m3u" | ".m3u8" => {
                            for name in read(&target)
                                .map(|text| sheet_entries(&ext, &text))
                                .unwrap_or_default()
                            {
                                let Some(listed) = resolve_entry(dir, &name) else {
                                    continue;
                                };
                                // An .m3u lists discs that are sheets themselves (one level).
                                let inner = catalog::extension_of(&listed).unwrap_or_default();
                                if matches!(ext.as_str(), ".m3u" | ".m3u8")
                                    && matches!(inner.as_str(), ".cue" | ".gdi")
                                {
                                    if let Some(inner_dir) = parent(&listed) {
                                        for name in read(&listed)
                                            .map(|text| sheet_entries(&inner, &text))
                                            .unwrap_or_default()
                                        {
                                            files.extend(resolve_entry(inner_dir, &name));
                                        }
                                    }
                                }
                                files.push(listed);
                            }
                        }
                        // The image is the file beside the control file.
                        ".ccd" => {
                            let stem = &target[..target.len() - 4];
                            files.extend([format!("{stem}.img"), format!("{stem}.sub")]);
                        }
                        ".mds" => files.push(format!("{}.mdf", &target[..target.len() - 4])),
                        _ => {}
                    }
                }
                if let Some(root) = folder_root(&target, route.system.as_deref()) {
                    keys.push(catalog::title_key(root.rsplit('\\').next().unwrap_or("")));
                    index.folders.push((root, game.id.clone()));
                }
                let entry = index.games.entry(game.id.clone()).or_default();
                for k in keys {
                    if k.len() >= MIN_TITLE_KEY && !entry.keys.contains(&k) {
                        entry.keys.push(k);
                    }
                }
                for file in files {
                    index.files.entry(file).or_default().insert(game.id.clone());
                }
            }
        }
        // The same files under the folder Windows resolves each folder to.
        let mut resolved: HashMap<String, Option<String>> = HashMap::new();
        let mut resolve = |dir: &str| -> Option<String> {
            resolved
                .entry(dir.to_string())
                .or_insert_with(|| canonical(dir).filter(|c| c != dir))
                .clone()
        };
        let aliases: Vec<(String, BTreeSet<String>)> = index
            .files
            .iter()
            .filter_map(|(path, ids)| {
                let (dir, name) = path.rsplit_once('\\')?;
                Some((format!("{}\\{name}", resolve(dir)?), ids.clone()))
            })
            .collect();
        for (alias, ids) in aliases {
            index.files.entry(alias).or_default().extend(ids);
        }
        let folder_aliases: Vec<(String, String)> = index
            .folders
            .iter()
            .filter_map(|(root, id)| Some((resolve(root)?, id.clone())))
            .collect();
        index.folders.extend(folder_aliases);
        index.folders.sort();
        index.folders.dedup();
        for profile in profiles {
            if let Some(exe) = normalize_path(&profile.executable) {
                index
                    .profiles
                    .entry(exe)
                    .or_default()
                    .extend(profile.systems.iter().cloned());
            }
        }
        index
    }

    /// [`RomIndex::build_with`] from the disk: long-form keys, sheets through `cache`, folders
    /// resolved as Windows resolves open files. Blocking: call it off the async threads, with
    /// no lock held.
    pub fn from_library(
        games: &[Game],
        profiles: &[EmulatorProfile],
        roots: &[String],
        cache: &mut SheetCache,
    ) -> Self {
        let mut used = HashSet::new();
        let index = Self::build_with(
            games,
            profiles,
            roots,
            crate::localscan::path_key,
            |path| cache.read(path, &mut used),
            win::canonical_folder,
        );
        cache.keep(&used);
        index
    }

    /// No ROM game in the library.
    pub fn is_empty(&self) -> bool {
        self.games.is_empty()
    }

    /// A configured profile's executable, or a known emulator's file name (normalized `exe`).
    /// A name that is also an ordinary word (`catalog::AMBIGUOUS_EXECUTABLES`: `eden.exe`,
    /// `fusion.exe`, ...) counts only inside an emulator library root.
    pub fn is_emulator_program(&self, exe: &str) -> bool {
        let name = exe.rsplit('\\').next().unwrap_or(exe);
        self.profiles.contains_key(exe)
            || catalog::match_distinctive_executable(name).is_some()
            || (catalog::match_executable(name).is_some()
                && self.roots.iter().any(|root| is_within(root, exe)))
    }

    /// The systems an emulator runs: its profile's, else the catalog's for its file name.
    pub fn emulator_systems(&self, exe: &str) -> Vec<String> {
        if let Some(systems) = self.profiles.get(exe).filter(|s| !s.is_empty()) {
            return systems.clone();
        }
        catalog::emulator_for_executable(exe.rsplit('\\').next().unwrap_or(exe))
            .map(|e| e.systems.iter().map(|s| s.to_string()).collect())
            .unwrap_or_default()
    }

    /// The games `paths` (normalized) belong to. `whole_folder`: a folder-format game's folder
    /// itself counts (a command-line argument), not only files inside it (open files).
    pub fn match_paths<'a>(
        &self,
        paths: impl IntoIterator<Item = &'a str>,
        whole_folder: bool,
    ) -> Match {
        let mut found = BTreeSet::new();
        for path in paths {
            if let Some(ids) = self.files.get(path) {
                found.extend(ids.iter().cloned());
            }
            for (root, id) in &self.folders {
                if is_within(root, path) && (whole_folder || path != root) {
                    found.insert(id.clone());
                }
            }
        }
        Match::from_set(found)
    }

    /// The game the window titles of one emulator name: a title piece (or run of pieces) whose
    /// cleaned key equals a game's title or file stem key, among the library's games of
    /// `systems`. No systems known: no title matching.
    pub fn match_titles(&self, titles: &[String], systems: &[String]) -> Match {
        if systems.is_empty() || titles.is_empty() {
            return Match::None;
        }
        let keys: HashSet<String> = titles.iter().flat_map(|t| title_keys(t)).collect();
        if keys.is_empty() {
            return Match::None;
        }
        let found: BTreeSet<String> = self
            .games
            .iter()
            .filter(|(_, g)| g.system.as_ref().is_some_and(|s| systems.contains(s)))
            .filter(|(_, g)| g.keys.iter().any(|k| keys.contains(k)))
            .map(|(id, _)| id.clone())
            .collect();
        Match::from_set(found)
    }
}

/// Reads a text file of at most `limit` bytes; `None` when it is missing or larger.
pub fn read_bounded(path: &Path, limit: u64) -> Option<String> {
    use std::io::Read;
    let file = std::fs::File::open(path).ok()?;
    if file.metadata().ok()?.len() > limit {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > limit {
        return None;
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

// ---------------------------------------------------------------------------
// Window titles (pure)

/// Separators emulators put between their name, version, renderer and the game.
const TITLE_SEPARATORS: &[&str] = &[" || ", " | ", "|", " — ", " – ", " - ", " :: ", ": ", " · "];

/// Emulator names are never a game's title (`Dolphin`, `RetroArch`, ...).
fn is_emulator_name(key: &str) -> bool {
    catalog::EMULATORS
        .iter()
        .any(|e| catalog::alias_key(e.name) == key || catalog::alias_key(e.id) == key)
}

/// The keys a title can match: every run of consecutive pieces between separators, cleaned with
/// `catalog::title_key` (tags in brackets dropped, letters and digits only). Short keys and
/// emulator names are left out.
pub fn title_keys(title: &str) -> Vec<String> {
    let mut marked = title.to_string();
    for sep in TITLE_SEPARATORS {
        marked = marked.replace(sep, "\u{1f}");
    }
    let tokens: Vec<&str> = marked
        .split('\u{1f}')
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .take(MAX_TITLE_TOKENS)
        .collect();
    let mut keys = Vec::new();
    for start in 0..tokens.len() {
        for end in start..tokens.len() {
            let key = catalog::title_key(&tokens[start..=end].join(" "));
            if key.len() >= MIN_TITLE_KEY && !is_emulator_name(&key) && !keys.contains(&key) {
                keys.push(key);
            }
        }
    }
    keys
}

/// What must stay the same for "the title is unchanged": the titles without digits (an FPS
/// counter, a speed percentage, a frame count), lower case, spaces collapsed.
pub fn title_signature(titles: &[String]) -> String {
    let mut parts: Vec<String> = titles
        .iter()
        .map(|t| {
            t.chars()
                .filter(|c| !c.is_ascii_digit())
                .flat_map(char::to_lowercase)
                .collect::<String>()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    parts.sort();
    parts.join("\n")
}

// ---------------------------------------------------------------------------
// Command line and RetroArch history (pure)

/// Splits a Windows command line like `CommandLineToArgvW`: the program first (quoted or up to
/// a space), then arguments with the usual backslash and quote rules.
pub fn split_command_line(line: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut chars = line.trim_start().chars().peekable();
    // The program name: no escapes.
    let mut program = String::new();
    if chars.peek() == Some(&'"') {
        chars.next();
        for c in chars.by_ref() {
            if c == '"' {
                break;
            }
            program.push(c);
        }
    } else {
        while let Some(&c) = chars.peek() {
            if c == ' ' || c == '\t' {
                break;
            }
            program.push(c);
            chars.next();
        }
    }
    args.push(program);
    loop {
        while matches!(chars.peek(), Some(' ' | '\t')) {
            chars.next();
        }
        if chars.peek().is_none() || args.len() > MAX_ARGS {
            break;
        }
        let mut arg = String::new();
        let mut quoted = false;
        let mut slashes = 0usize;
        while let Some(&c) = chars.peek() {
            match c {
                '\\' => {
                    slashes += 1;
                    chars.next();
                }
                '"' => {
                    arg.extend(std::iter::repeat_n('\\', slashes / 2));
                    chars.next();
                    if slashes % 2 == 1 {
                        arg.push('"');
                    } else if quoted && chars.peek() == Some(&'"') {
                        // `""` inside quotes is a literal quote.
                        arg.push('"');
                        chars.next();
                    } else {
                        quoted = !quoted;
                    }
                    slashes = 0;
                }
                ' ' | '\t' if !quoted => break,
                _ => {
                    arg.extend(std::iter::repeat_n('\\', slashes));
                    slashes = 0;
                    arg.push(c);
                    chars.next();
                }
            }
        }
        arg.extend(std::iter::repeat_n('\\', slashes));
        args.push(arg);
    }
    args
}

/// The absolute paths among a command line's arguments (the program left out), normalized. An
/// `--option=value` argument offers its value.
pub fn command_line_paths(line: &str) -> Vec<String> {
    split_command_line(line)
        .iter()
        .skip(1)
        .flat_map(|arg| {
            let value = arg.split_once('=').map(|(_, v)| v);
            [Some(arg.as_str()), value]
        })
        .flatten()
        .filter_map(normalize_path)
        .collect()
}

/// A content path inside an archive (`D:\roms\x.zip#x.sfc`) is the archive.
fn strip_archive_member(path: &str) -> &str {
    // ASCII lower case keeps every byte offset of `path` (`to_lowercase` can change lengths).
    let lower = path.to_ascii_lowercase();
    for ext in [".zip#", ".7z#", ".rar#"] {
        if let Some(at) = lower.find(ext) {
            return &path[..at + ext.len() - 1];
        }
    }
    path
}

/// The content RetroArch loaded last: the first item of a content history playlist (JSON, or the
/// old format of six lines per item), normalized.
pub fn history_first_path(text: &str) -> Option<String> {
    let text = text.trim_start_matches('\u{feff}').trim_start();
    let raw = if text.starts_with('{') {
        let value: serde_json::Value = serde_json::from_str(text).ok()?;
        value
            .get("items")?
            .as_array()?
            .first()?
            .get("path")?
            .as_str()?
            .to_string()
    } else {
        text.lines().next()?.trim().to_string()
    };
    normalize_path(strip_archive_member(&raw))
}

/// One `key = "value"` of a `retroarch.cfg`.
fn cfg_value<'a>(cfg: &'a str, key: &str) -> Option<&'a str> {
    cfg.lines().find_map(|line| {
        let (k, v) = line.split_once('=')?;
        (k.trim() == key).then(|| v.trim().trim_matches('"'))
    })
}

/// Where RetroArch beside `exe_dir` may keep its content history: the paths `cfg` names
/// (`content_history_path`, `playlist_directory`; `:` stands for RetroArch's folder), then the
/// default places. The newest of those that exist is the one in use.
pub fn history_candidates(exe_dir: &str, cfg: Option<&str>) -> Vec<String> {
    let expand = |value: &str| -> Option<String> {
        let value = value.trim();
        if value.is_empty() || value == "default" {
            return None;
        }
        match value.strip_prefix(':') {
            Some(rest) => normalize_path(&format!(
                "{exe_dir}\\{}",
                rest.trim_start_matches(['\\', '/'])
            )),
            None => normalize_path(value),
        }
    };
    let mut found = Vec::new();
    if let Some(cfg) = cfg {
        found.extend(cfg_value(cfg, "content_history_path").and_then(expand));
        if let Some(dir) = cfg_value(cfg, "playlist_directory").and_then(expand) {
            found.push(format!("{dir}\\builtin\\content_history.lpl"));
            found.push(format!("{dir}\\content_history.lpl"));
        }
    }
    for rel in [
        "playlists\\builtin\\content_history.lpl",
        "playlists\\content_history.lpl",
        "content_history.lpl",
    ] {
        found.push(format!("{exe_dir}\\{rel}"));
    }
    let mut unique = Vec::new();
    for path in found {
        if !unique.contains(&path) {
            unique.push(path);
        }
    }
    unique
}

fn is_retroarch(exe: &str) -> bool {
    exe.rsplit('\\').next() == Some("retroarch.exe")
}

// ---------------------------------------------------------------------------
// The processes and what was found in them

/// An emulator process of this poll. Only [`emulator_processes`] makes one (its fields are
/// private), so nothing but an emulator program or a ROM-route launch can ever reach the code
/// that reads a process's handles or command line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmuProcess {
    pid: u32,
    /// Normalized executable.
    exe: String,
    /// As reported by Windows (what `seen` carries).
    path: String,
    /// The ROM game GameLobbies launched this process for.
    launched: Option<String>,
    /// Owns a play window this poll.
    window: bool,
}

impl EmuProcess {
    pub fn pid(&self) -> u32 {
        self.pid
    }
}

/// The emulator processes among `processes`: emulator programs
/// ([`RomIndex::is_emulator_program`]) with `detect_external` on, and the processes GameLobbies
/// started for a ROM route (`launched`: the tracker's watched processes by game id; those
/// started for PC games, through a custom launcher or a launch type, are never taken). Window
/// flags are filled in later ([`set_windows`]), once the windows were listed.
pub fn emulator_processes(
    processes: &[crate::platform::ProcessInfo],
    index: &RomIndex,
    launched: &HashMap<String, crate::tracker::WatchedProcess>,
    detect_external: bool,
    guard: &PathGuard,
) -> Vec<EmuProcess> {
    let rom_launches: HashMap<u32, (&str, &str)> = launched
        .iter()
        .filter(|(_, w)| w.rom)
        .map(|(game, w)| (w.pid, (game.as_str(), w.exe.as_str())))
        .collect();
    processes
        .iter()
        .filter_map(|p| {
            let exe = normalize_path(&p.path)?;
            if guard.is_self(&exe) {
                return None;
            }
            let launched_game = rom_launches
                .get(&p.pid)
                .filter(|(_, launched_exe)| *launched_exe == exe)
                .map(|(game, _)| game.to_string());
            let wanted = launched_game.is_some()
                || (detect_external
                    && index.is_emulator_program(&exe)
                    && !crate::tracker::is_helper_executable(&exe));
            wanted.then(|| EmuProcess {
                pid: p.pid,
                exe,
                path: p.path.clone(),
                launched: launched_game,
                window: false,
            })
        })
        .collect()
}

pub fn set_windows(processes: &mut [EmuProcess], with_window: &HashSet<u32>) {
    for p in processes {
        p.window = with_window.contains(&p.pid);
    }
}

/// The titles of each process's play windows (only processes in `pids`).
pub fn window_titles(
    windows: &[crate::platform::WindowEntry],
    pids: &HashSet<u32>,
) -> HashMap<u32, Vec<String>> {
    let mut titles: HashMap<u32, Vec<String>> = HashMap::new();
    for w in windows
        .iter()
        .filter(|w| pids.contains(&w.info.pid) && crate::platform::is_play_window(&w.info))
    {
        let title = w.title.trim();
        if !title.is_empty() {
            titles
                .entry(w.info.pid)
                .or_default()
                .push(title.to_string());
        }
    }
    titles
}

/// What to read from one process on the blocking thread. Only [`Watcher::requests`] makes one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pid: u32,
    /// Normalized executable.
    exe: String,
    command_line: bool,
    /// RetroArch only: the history files to look at (`Some(empty)` = find them first).
    history: Option<Vec<String>>,
}

/// RetroArch's content history as found in one poll.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HistoryRead {
    /// The files looked at (remembered for the next polls).
    pub candidates: Vec<String>,
    /// Last write of the newest one (ms).
    pub written: Option<i64>,
    /// Its first item; read only when it was written after the process started.
    pub path: Option<String>,
}

/// What was read from one process.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inspection {
    /// Process creation time (ms): tells a reused process id apart.
    pub created: Option<i64>,
    pub command_line: Option<String>,
    /// Normalized paths of the disk files it has open; `None` when they could not be read.
    pub open_files: Option<Vec<String>>,
    pub history: Option<HistoryRead>,
}

// ---------------------------------------------------------------------------
// The per-process state machine (pure)

/// Polls after a game started during which its window title may change once (the emulator
/// shows the game's name once it has loaded) without ending a game held only by a claim.
pub const LOAD_GRACE_POLLS: u8 = 12;
/// Inspections in a row that did not finish before a detected game known only from its open
/// files stops being reported (its files can't be checked any more).
pub const MAX_FAILED_INSPECTIONS: u32 = 3;

/// The game the command line names (unless stale) and the game the history names with the
/// time it was written (when fresh).
type Claims = (Option<String>, Option<(i64, String)>);

/// What an answer rests on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Basis {
    #[default]
    Files,
    Title,
    /// The command line or the history only.
    Claim,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Answer {
    Game(String, Basis),
    /// Several games at once (a game list being read): no answer.
    Unclear,
    Nothing,
}

#[derive(Debug, Clone, Default)]
struct State {
    exe: String,
    created: Option<i64>,
    launched: Option<String>,
    /// Paths on the command line (read once per process).
    command_line: Option<Vec<String>>,
    command_line_stale: bool,
    /// History files (RetroArch), found once.
    history_files: Option<Vec<String>>,
    /// The history write time contradicted by a confirmed switch or ended.
    history_stale: Option<i64>,
    /// The game being played in this process.
    current: Option<String>,
    /// What the current game was last confirmed by.
    basis: Basis,
    /// Polls left in which the title may change once ([`LOAD_GRACE_POLLS`]).
    load_grace: u8,
    /// An answer waiting for its second poll.
    pending: Option<(String, u8)>,
    /// A game was identified at some point: the launched attribution no longer applies.
    identified: bool,
    /// Title signature when the current game was last confirmed.
    signature: String,
}

impl State {
    fn new(p: &EmuProcess) -> Self {
        Self {
            exe: p.exe.clone(),
            launched: p.launched.clone(),
            ..Default::default()
        }
    }

    /// Remembers the title a game was confirmed with. A poll without a play window (an empty
    /// signature: the window is being recreated, a launched process has none) changes nothing.
    fn confirm_title(&mut self, signature: String) {
        if !signature.is_empty() {
            self.signature = signature;
        }
    }

    /// Makes the claims naming `game` stale, so they don't start it again.
    fn stale_claims(&mut self, game: &str, claims: &Claims) {
        if claims.0.as_deref() == Some(game) {
            self.command_line_stale = true;
        }
        if let Some((written, claimed)) = &claims.1 {
            if claimed == game {
                self.history_stale = Some(*written);
            }
        }
    }

    /// Takes in one poll's answer. `claims`: the command-line and history games it was weighed
    /// against (a confirmed switch to another game makes them stale).
    fn advance(&mut self, answer: Answer, signature: String, claims: Claims) {
        let grace = self.load_grace > 0;
        self.load_grace = self.load_grace.saturating_sub(1);
        match answer {
            Answer::Game(game, basis) => {
                if self.current.as_deref() == Some(&game) {
                    self.pending = None;
                    let changed = !signature.is_empty()
                        && !self.signature.is_empty()
                        && signature != self.signature;
                    // An emulator the user opened, held only by a claim about the past: a new
                    // title with nothing in the present naming the game means they left it (an
                    // hour in a menu is not play). Once right after loading is allowed.
                    if self.launched.is_none() && basis == Basis::Claim && changed {
                        if grace {
                            self.load_grace = 0;
                            self.signature = signature;
                        } else {
                            self.current = None;
                            self.stale_claims(&game, &claims);
                        }
                        return;
                    }
                    self.basis = basis;
                    self.confirm_title(signature);
                    return;
                }
                let count = match &self.pending {
                    Some((pending, n)) if *pending == game => n + 1,
                    _ => 1,
                };
                if count < CONFIRM_POLLS {
                    self.pending = Some((game, count));
                    return;
                }
                // Confirmed: claims about another game are stale from now on.
                let (command_line, history) = &claims;
                if command_line.as_ref().is_some_and(|c| *c != game) {
                    self.command_line_stale = true;
                }
                if let Some((written, claimed)) = history {
                    if *claimed != game {
                        self.history_stale = Some(*written);
                    }
                }
                self.current = Some(game);
                self.basis = basis;
                self.load_grace = LOAD_GRACE_POLLS;
                self.identified = true;
                self.pending = None;
                self.signature = String::new();
                self.confirm_title(signature);
            }
            Answer::Unclear => self.pending = None,
            Answer::Nothing => {
                self.pending = None;
                if self.current.is_some() && self.signature.is_empty() {
                    // Confirmed before its window had a title: that first title is the one.
                    self.confirm_title(signature);
                } else if self.current.is_some()
                    && !signature.is_empty()
                    && self.signature != signature
                {
                    // Nothing names a game and the window changed: the content was closed.
                    self.current = None;
                }
            }
        }
    }
}

/// What the watcher adds to a poll.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Output {
    /// Game id → emulator executable (as reported), merged into the poll's `seen`.
    pub seen: HashMap<String, String>,
    /// Launched processes in which a game was identified: their launched-game attribution no
    /// longer applies.
    pub overridden: HashSet<u32>,
}

/// The emulator processes being watched, by process id. A leaf lock in the tracker.
#[derive(Debug, Default)]
pub struct Watcher {
    states: HashMap<u32, State>,
    /// Inspections in a row that did not finish.
    failed: u32,
}

impl Watcher {
    /// Drops the processes that exited (or whose id now belongs to another program), starts
    /// watching new ones and says what to read from each process that is looked at this poll:
    /// those with a play window, and launched ones. A process that is neither an emulator
    /// program nor a ROM-route launch is never asked about.
    pub fn requests(&mut self, processes: &[EmuProcess], index: &RomIndex) -> Vec<Request> {
        let alive: HashMap<u32, &EmuProcess> = processes.iter().map(|p| (p.pid, p)).collect();
        self.states
            .retain(|pid, s| alive.get(pid).is_some_and(|p| p.exe == s.exe));
        let mut requests = Vec::new();
        for p in processes {
            if p.launched.is_none() && !index.is_emulator_program(&p.exe) {
                continue;
            }
            let state = self.states.entry(p.pid).or_insert_with(|| State::new(p));
            if state.launched.is_none() {
                state.launched = p.launched.clone();
            }
            if !(p.window || state.launched.is_some()) {
                continue;
            }
            requests.push(Request {
                pid: p.pid,
                exe: p.exe.clone(),
                command_line: state.command_line.is_none(),
                history: is_retroarch(&p.exe)
                    .then(|| state.history_files.clone().unwrap_or_default()),
            });
        }
        requests
    }

    /// Advances every looked-at process with what was read (`None`: the inspection did not
    /// finish this poll, so nothing advances) and the titles of its play windows, and says
    /// which games are being played in them. After [`MAX_FAILED_INSPECTIONS`] unfinished
    /// inspections in a row, a detected game known only from its open files is no longer
    /// reported (a launched one keeps counting, as it always did).
    pub fn observe(
        &mut self,
        processes: &[EmuProcess],
        inspected: Option<&HashMap<u32, Inspection>>,
        titles: &HashMap<u32, Vec<String>>,
        index: &RomIndex,
    ) -> Output {
        self.failed = if inspected.is_some() {
            0
        } else {
            self.failed.saturating_add(1)
        };
        let blind = self.failed >= MAX_FAILED_INSPECTIONS;
        let mut out = Output::default();
        for p in processes {
            let Some(state) = self.states.get_mut(&p.pid) else {
                continue;
            };
            if let Some(found) = inspected.and_then(|i| i.get(&p.pid)) {
                if let (Some(was), Some(now)) = (state.created, found.created) {
                    if was != now {
                        // The same program started again under a reused process id.
                        *state = State::new(p);
                    }
                }
                state.created = state.created.or(found.created);
                if let Some(line) = &found.command_line {
                    state
                        .command_line
                        .get_or_insert_with(|| command_line_paths(line));
                }
                if let Some(history) = &found.history {
                    if !history.candidates.is_empty() {
                        state.history_files = Some(history.candidates.clone());
                    }
                }
                let no_titles = Vec::new();
                let titles = titles.get(&p.pid).unwrap_or(&no_titles);
                let (answer, claims) = Self::answer(state, found, titles, index);
                state.advance(answer, title_signature(titles), claims);
            }
            let unchecked = blind && state.launched.is_none() && state.basis == Basis::Files;
            if let Some(game) = &state.current {
                if (p.window || state.launched.is_some()) && !unchecked {
                    out.seen.insert(game.clone(), p.path.clone());
                }
            }
            if state.identified && state.launched.is_some() {
                out.overridden.insert(p.pid);
            }
        }
        out
    }

    /// One poll's answer from the evidence, with the claims it was weighed against.
    fn answer(
        state: &State,
        found: &Inspection,
        titles: &[String],
        index: &RomIndex,
    ) -> (Answer, Claims) {
        // Present tense: open files, else the window title.
        let files = found
            .open_files
            .as_ref()
            .map(|f| index.match_paths(f.iter().map(String::as_str), false))
            .unwrap_or(Match::None);
        let (present, basis) = match files {
            Match::None => (
                index.match_titles(titles, &index.emulator_systems(&state.exe)),
                Basis::Title,
            ),
            other => (other, Basis::Files),
        };
        // Claims about the past: the history (newer, when written after the start), else the
        // command line, unless a confirmed switch contradicted them.
        let history = found.history.as_ref().and_then(|h| {
            let written = h.written?;
            let created = state.created?;
            if written <= created || state.history_stale == Some(written) {
                return None;
            }
            let path = h.path.as_deref()?;
            let game = index.match_paths([path], true).one()?.to_string();
            Some((written, game))
        });
        let command_line = state
            .command_line
            .as_ref()
            .filter(|_| !state.command_line_stale)
            .and_then(|paths| {
                index
                    .match_paths(paths.iter().map(String::as_str), true)
                    .one()
                    .map(String::from)
            });
        let claim = history
            .as_ref()
            .map(|(_, g)| g.clone())
            .or_else(|| command_line.clone());
        let answer = match present {
            Match::One(game) => Answer::Game(game, basis),
            Match::Many(games) => match claim {
                Some(c) if games.contains(&c) => Answer::Game(c, basis),
                _ => Answer::Unclear,
            },
            Match::None => claim.map_or(Answer::Nothing, |c| Answer::Game(c, Basis::Claim)),
        };
        (answer, (command_line, history))
    }
}

// ---------------------------------------------------------------------------
// Reading the processes (blocking, Windows)

/// Reads what `requests` ask for on a blocking thread, at most [`INSPECT_TIMEOUT`]. `None` when
/// it did not finish in time or an earlier inspection is still stuck (`busy`): the poll then
/// goes on without this evidence and nothing advances.
pub async fn inspect(
    requests: Vec<Request>,
    busy: Arc<AtomicBool>,
) -> Option<HashMap<u32, Inspection>> {
    if requests.is_empty() {
        return Some(HashMap::new());
    }
    if busy.swap(true, Ordering::SeqCst) {
        return None;
    }
    struct Release(Arc<AtomicBool>);
    impl Drop for Release {
        fn drop(&mut self) {
            self.0.store(false, Ordering::SeqCst);
        }
    }
    let release = Release(busy);
    let task = tauri::async_runtime::spawn_blocking(move || {
        let _release = release;
        let deadline = std::time::Instant::now() + INSPECT_TIMEOUT;
        requests
            .iter()
            .map(|r| (r.pid, inspect_one(r, deadline)))
            .collect::<HashMap<_, _>>()
    });
    match tokio::time::timeout(INSPECT_TIMEOUT + Duration::from_secs(1), task).await {
        Ok(Ok(found)) => Some(found),
        Ok(Err(e)) => {
            log::warn!("Emulator game check failed: {e}");
            None
        }
        Err(_) => {
            log::warn!("Emulator game check took too long; skipped until it finishes");
            None
        }
    }
}

fn modified_ms(path: &Path) -> Option<i64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    let since = modified.duration_since(std::time::UNIX_EPOCH).ok()?;
    i64::try_from(since.as_millis()).ok()
}

/// The newest of RetroArch's history files and, when it was written after `created`, its first
/// item.
fn read_history(exe: &str, known: &[String], created: Option<i64>) -> HistoryRead {
    let candidates = if known.is_empty() {
        let dir = parent(exe).unwrap_or(exe);
        let cfg = read_bounded(Path::new(&format!("{dir}\\retroarch.cfg")), MAX_SHEET_BYTES);
        history_candidates(dir, cfg.as_deref())
    } else {
        known.to_vec()
    };
    let newest = candidates
        .iter()
        .filter_map(|c| modified_ms(Path::new(c)).map(|m| (m, c)))
        .max_by_key(|(m, _)| *m);
    let mut read = HistoryRead {
        written: newest.map(|(m, _)| m),
        ..Default::default()
    };
    if let (Some((written, file)), Some(created)) = (newest, created) {
        if written > created {
            read.path = read_bounded(Path::new(file), MAX_HISTORY_BYTES)
                .and_then(|text| history_first_path(&text));
        }
    }
    read.candidates = candidates;
    read
}

fn inspect_one(request: &Request, deadline: std::time::Instant) -> Inspection {
    let created = win::created_ms(request.pid);
    Inspection {
        created,
        command_line: request
            .command_line
            .then(|| win::command_line(request.pid))
            .flatten(),
        open_files: win::open_files(request.pid, deadline),
        history: request
            .history
            .as_ref()
            .map(|known| read_history(&request.exe, known, created)),
    }
}

#[cfg(windows)]
mod win {
    //! The only code that opens an emulator process. Rights asked for: limited query (creation
    //! time, command line), query + duplicate handles (open files). Never `PROCESS_VM_READ`.
    use super::{MAX_HANDLES, MAX_OPEN_FILES};
    use crate::tracker::normalize_path;
    use std::collections::BTreeSet;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::OnceLock;
    use windows_sys::Wdk::Storage::FileSystem::{
        FileFsDeviceInformation, NtQueryVolumeInformationFile,
    };
    use windows_sys::Wdk::System::Threading::{
        NtQueryInformationProcess, ProcessCommandLineInformation, ProcessHandleInformation,
    };
    use windows_sys::Win32::Foundation::{
        CloseHandle, DuplicateHandle, DUPLICATE_SAME_ACCESS, FILETIME, HANDLE,
        INVALID_HANDLE_VALUE, STATUS_INFO_LENGTH_MISMATCH, UNICODE_STRING,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, GetFileInformationByHandle, GetFileType, GetFinalPathNameByHandleW,
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_NAME_NORMALIZED, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TYPE_DISK,
        OPEN_EXISTING, VOLUME_NAME_DOS,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetProcessTimes, OpenProcess, PROCESS_DUP_HANDLE,
        PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;

    /// Largest handle snapshot read (about 100 000 handles).
    const MAX_SNAPSHOT_BYTES: usize = 4 * 1024 * 1024;
    /// Command lines are at most 32 767 UTF-16 units.
    const COMMAND_LINE_BYTES: usize = 70_000;
    /// Longest path named.
    const MAX_PATH_CHARS: usize = 2048;

    struct Owned(HANDLE);

    impl Drop for Owned {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }

    fn open(pid: u32, access: u32) -> Option<Owned> {
        let handle = unsafe { OpenProcess(access, 0, pid) };
        (!handle.is_null()).then_some(Owned(handle))
    }

    /// `PROCESS_HANDLE_TABLE_ENTRY_INFO`.
    #[repr(C)]
    struct HandleEntry {
        handle_value: HANDLE,
        handle_count: usize,
        pointer_count: usize,
        granted_access: u32,
        object_type_index: u32,
        handle_attributes: u32,
        reserved: u32,
    }

    /// The head of `PROCESS_HANDLE_SNAPSHOT_INFORMATION`; the entries follow it.
    #[repr(C)]
    struct SnapshotHead {
        number_of_handles: usize,
        reserved: usize,
    }

    pub fn created_ms(pid: u32) -> Option<i64> {
        let process = open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
        let mut times: [FILETIME; 4] = unsafe { std::mem::zeroed() };
        let [created, exited, kernel, user] = &mut times;
        let ok = unsafe { GetProcessTimes(process.0, created, exited, kernel, user) };
        if ok == 0 {
            return None;
        }
        let ticks = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
        // 100 ns ticks since 1601 → ms since 1970.
        i64::try_from(ticks / 10_000)
            .ok()
            .map(|ms| ms - 11_644_473_600_000)
    }

    pub fn command_line(pid: u32) -> Option<String> {
        let process = open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
        let mut buffer = vec![0u64; COMMAND_LINE_BYTES / 8];
        let size = buffer.len() * 8;
        let mut written = 0u32;
        let status = unsafe {
            NtQueryInformationProcess(
                process.0,
                ProcessCommandLineInformation,
                buffer.as_mut_ptr().cast(),
                size as u32,
                &mut written,
            )
        };
        if status < 0 {
            return None;
        }
        let text = unsafe { &*(buffer.as_ptr() as *const UNICODE_STRING) };
        let units = usize::from(text.Length) / 2;
        let start = buffer.as_ptr() as usize;
        let at = text.Buffer as usize;
        if text.Buffer.is_null() || at < start || at + units * 2 > start + size {
            return None;
        }
        let chars = unsafe { std::slice::from_raw_parts(text.Buffer, units) };
        Some(String::from_utf16_lossy(chars))
    }

    /// `FILE_READ_DATA`: every handle an emulator reads a ROM through has it.
    const FILE_READ_DATA: u32 = 0x1;

    /// (handle, object type index, granted access) of every handle of `process`, at most
    /// [`MAX_HANDLES`].
    fn handles(process: HANDLE) -> Option<Vec<(HANDLE, u32, u32)>> {
        let mut size = 64 * 1024;
        loop {
            let mut buffer = vec![0u64; size / 8];
            let mut needed = 0u32;
            let status = unsafe {
                NtQueryInformationProcess(
                    process,
                    ProcessHandleInformation,
                    buffer.as_mut_ptr().cast(),
                    size as u32,
                    &mut needed,
                )
            };
            if status == STATUS_INFO_LENGTH_MISMATCH {
                // The table can grow between two calls: ask for some room on top.
                let next = (needed as usize + 16 * 1024)
                    .max(size * 2)
                    .next_multiple_of(8);
                if next > MAX_SNAPSHOT_BYTES {
                    return None;
                }
                size = next;
                continue;
            }
            if status < 0 {
                return None;
            }
            let head_size = std::mem::size_of::<SnapshotHead>();
            let entry_size = std::mem::size_of::<HandleEntry>();
            let head = unsafe { &*(buffer.as_ptr() as *const SnapshotHead) };
            let count = head
                .number_of_handles
                .min((size - head_size) / entry_size)
                .min(MAX_HANDLES);
            let first =
                unsafe { (buffer.as_ptr() as *const u8).add(head_size) as *const HandleEntry };
            return Some(
                (0..count)
                    .map(|i| {
                        let entry = unsafe { &*first.add(i) };
                        (
                            entry.handle_value,
                            entry.object_type_index,
                            entry.granted_access,
                        )
                    })
                    .collect(),
            );
        }
    }

    /// The object type index of files (the same in every process): found once from a file
    /// this process opens itself. `None`: every handle is checked with `GetFileType`.
    fn file_type_index() -> Option<u32> {
        static INDEX: OnceLock<Option<u32>> = OnceLock::new();
        *INDEX.get_or_init(|| {
            use std::os::windows::io::AsRawHandle;
            let file = std::fs::File::open(std::env::current_exe().ok()?).ok()?;
            let own = file.as_raw_handle() as HANDLE;
            handles(unsafe { GetCurrentProcess() })?
                .into_iter()
                .find(|(handle, _, _)| *handle == own)
                .map(|(_, index, _)| index)
        })
    }

    /// A disk file's normalized path, or `None` for a folder or a handle whose attributes can't
    /// be read (a folder opened only to list or enter it is not a ROM being read either).
    fn file_name_of(handle: HANDLE) -> Option<String> {
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        if unsafe { GetFileInformationByHandle(handle, &mut info) } == 0
            || info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0
        {
            return None;
        }
        final_path(handle)
    }

    fn final_path(handle: HANDLE) -> Option<String> {
        let mut name = vec![0u16; MAX_PATH_CHARS];
        let len = unsafe {
            GetFinalPathNameByHandleW(
                handle,
                name.as_mut_ptr(),
                name.len() as u32,
                FILE_NAME_NORMALIZED | VOLUME_NAME_DOS,
            )
        } as usize;
        if len == 0 || len >= name.len() {
            return None;
        }
        normalize_path(&String::from_utf16_lossy(&name[..len]))
    }

    /// `FILE_FS_DEVICE_INFORMATION`.
    #[repr(C)]
    struct DeviceInformation {
        device_type: u32,
        characteristics: u32,
    }

    /// `FILE_REMOTE_DEVICE`.
    const REMOTE_DEVICE: u32 = 0x10;

    /// True for a file on a network volume. Asks the I/O manager for the device (what
    /// `GetFileType` asks too), which needs no network round trip.
    fn is_remote(handle: HANDLE) -> bool {
        let mut status: IO_STATUS_BLOCK = unsafe { std::mem::zeroed() };
        let mut info = DeviceInformation {
            device_type: 0,
            characteristics: 0,
        };
        let result = unsafe {
            NtQueryVolumeInformationFile(
                handle,
                &mut status,
                (&mut info as *mut DeviceInformation).cast(),
                std::mem::size_of::<DeviceInformation>() as u32,
                FileFsDeviceInformation,
            )
        };
        // Unknown: treated as remote, so it is named off the inspection thread.
        result < 0 || info.characteristics & REMOTE_DEVICE != 0
    }

    /// A handle moved to the naming thread; closed there when named.
    struct Remote(Owned);
    // SAFETY: a kernel handle is valid in every thread of the process; only one thread uses it.
    unsafe impl Send for Remote {}

    /// A naming thread for network files is still waiting for an unresponsive share: until it
    /// returns, network files are not named (local ones still are).
    static REMOTE_BUSY: AtomicBool = AtomicBool::new(false);

    /// Names network files on a thread of their own, waiting at most until `deadline`. A share
    /// that doesn't answer leaves only that thread waiting; the inspection goes on with the
    /// local files and later inspections skip network files until the thread returns.
    fn name_remote(handles: Vec<Remote>, deadline: std::time::Instant) -> Vec<String> {
        if handles.is_empty() || REMOTE_BUSY.swap(true, Ordering::SeqCst) {
            return Vec::new();
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("emulator-remote-files".into())
            .spawn(move || {
                let names: Vec<String> = handles
                    .iter()
                    .filter_map(|h| file_name_of(h.0 .0))
                    .collect();
                drop(handles);
                REMOTE_BUSY.store(false, Ordering::SeqCst);
                let _ = tx.send(names);
            });
        if spawned.is_err() {
            REMOTE_BUSY.store(false, Ordering::SeqCst);
            return Vec::new();
        }
        let wait = deadline.saturating_duration_since(std::time::Instant::now());
        rx.recv_timeout(wait).unwrap_or_default()
    }

    /// Normalized paths of the disk files (not folders) `pid` has open. Files on network
    /// volumes are named on a separate, bounded thread ([`name_remote`]).
    pub fn open_files(pid: u32, deadline: std::time::Instant) -> Option<Vec<String>> {
        let process = open(pid, PROCESS_QUERY_INFORMATION | PROCESS_DUP_HANDLE)?;
        let file_type = file_type_index();
        let me = unsafe { GetCurrentProcess() };
        let mut found = BTreeSet::new();
        let mut remote: Vec<Remote> = Vec::new();
        for (handle, type_index, access) in handles(process.0)? {
            if file_type.is_some_and(|t| t != type_index) || access & FILE_READ_DATA == 0 {
                continue;
            }
            if std::time::Instant::now() > deadline || found.len() + remote.len() >= MAX_OPEN_FILES
            {
                break;
            }
            let mut copy: HANDLE = std::ptr::null_mut();
            let ok = unsafe {
                DuplicateHandle(
                    process.0,
                    handle,
                    me,
                    &mut copy,
                    0,
                    0,
                    DUPLICATE_SAME_ACCESS,
                )
            };
            if ok == 0 {
                continue;
            }
            let copy = Owned(copy);
            // Only disk files are named: asking a pipe for its name can block forever.
            if unsafe { GetFileType(copy.0) } != FILE_TYPE_DISK {
                continue;
            }
            if is_remote(copy.0) {
                if !REMOTE_BUSY.load(Ordering::SeqCst) {
                    remote.push(Remote(copy));
                }
                continue;
            }
            found.extend(file_name_of(copy.0));
        }
        found.extend(name_remote(remote, deadline));
        Some(found.into_iter().collect())
    }

    /// The folder Windows resolves `dir` (normalized) to: through a mapped network drive, a
    /// `subst` drive or a junction, as `GetFinalPathNameByHandleW` reports open files. Opens the
    /// folder once (no file is read). `None` when it can't be opened.
    pub fn canonical_folder(dir: &str) -> Option<String> {
        let wide: Vec<u16> = dir.encode_utf16().chain(std::iter::once(0)).collect();
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return None;
        }
        let folder = Owned(handle);
        final_path(folder.0)
    }
}

#[cfg(not(windows))]
mod win {
    pub fn created_ms(_pid: u32) -> Option<i64> {
        None
    }

    pub fn command_line(_pid: u32) -> Option<String> {
        None
    }

    pub fn open_files(_pid: u32, _deadline: std::time::Instant) -> Option<Vec<String>> {
        None
    }

    pub fn canonical_folder(_dir: &str) -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests;
