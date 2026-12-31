// Names the library ROM game a running emulator has loaded, so the tracker can follow emulators
// opened outside GameLobbies and move the session when the user switches game.
// Do not widen what is inspected. Only an emulator's own process is ever looked at (a configured
// profile's executable or a known emulator, while it owns a play window; or a process GameLobbies
// started for a ROM route), never another process: anti-cheat drivers watch for handle access to
// games. `EmuProcess` and `Request` can only be made from those checks. Process memory is never
// read and `PROCESS_VM_READ` is never asked for (scanners flag it as malware).
// Handle inspection: ask for the handle's type (`GetFileType`) BEFORE its name, since naming a pipe
// can block forever; counts, buffers and time are bounded, every handle is closed, the work runs
// on a blocking thread with a timeout, and network volumes are named on a separate thread.
// Evidence, most trusted first: open files, command line, RetroArch history, window title. An
// answer counts only when exactly one game matches and it comes in two consecutive polls. Only
// `inspect` and the Windows module are not pure.

use crate::catalog;
use crate::tracker::{is_within, normalize_path, PathGuard};
use crate::types::{EmulatorProfile, Game};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub const MAX_SHEET_BYTES: u64 = 256 * 1024;
pub const MAX_SHEET_ENTRIES: usize = 64;
pub const MAX_HISTORY_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_OPEN_FILES: usize = 4096;
pub const MAX_HANDLES: usize = 65_536;
pub const MAX_ARGS: usize = 64;
pub const INSPECT_TIMEOUT: Duration = Duration::from_secs(4);
pub const CONFIRM_POLLS: u8 = 2;
const MIN_TITLE_KEY: usize = 3;
const MAX_TITLE_TOKENS: usize = 12;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Match {
    None,
    One(String),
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
    keys: Vec<String>,
}

#[derive(Debug, Default)]
pub struct RomIndex {
    files: HashMap<String, BTreeSet<String>>,
    folders: Vec<(String, String)>,
    games: HashMap<String, RomGame>,
    profiles: HashMap<String, Vec<String>>,
    roots: Vec<String>,
}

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
                rest.rsplit_once(char::is_whitespace)
                    .map(|(name, _)| name.trim().to_string())
                    .or_else(|| Some(rest.to_string()))
            })
            .collect(),
        ".gdi" => lines
            .skip(1)
            .filter_map(|line| {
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

pub fn folder_root(target: &str, system: Option<&str>) -> Option<String> {
    let systems = catalog::SYSTEMS
        .iter()
        .filter(|s| system.is_none_or(|id| s.id == id));
    let usable = |root: &str| root.contains('\\') && !root.ends_with('\\');
    for s in systems {
        for format in s.folder_formats {
            if format.targets.is_empty() {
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

#[derive(Debug, Default)]
pub struct SheetCache {
    sheets: HashMap<String, (u64, i64, Option<String>)>,
}

impl SheetCache {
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

    fn keep(&mut self, used: &HashSet<String>) {
        self.sheets.retain(|path, _| used.contains(path));
    }
}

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
    #[cfg(test)]
    pub fn build(
        games: &[Game],
        profiles: &[EmulatorProfile],
        key: impl FnMut(&str) -> Option<String>,
        read: impl FnMut(&str) -> Option<String>,
    ) -> Self {
        Self::build_with(games, profiles, &[], key, read, |_| None)
    }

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

    pub fn is_empty(&self) -> bool {
        self.games.is_empty()
    }

    pub fn is_emulator_program(&self, exe: &str) -> bool {
        let name = exe.rsplit('\\').next().unwrap_or(exe);
        self.profiles.contains_key(exe)
            || catalog::match_distinctive_executable(name).is_some()
            || (catalog::match_executable(name).is_some()
                && self.roots.iter().any(|root| is_within(root, exe)))
    }

    pub fn emulator_systems(&self, exe: &str) -> Vec<String> {
        if let Some(systems) = self.profiles.get(exe).filter(|s| !s.is_empty()) {
            return systems.clone();
        }
        catalog::emulator_for_executable(exe.rsplit('\\').next().unwrap_or(exe))
            .map(|e| e.systems.iter().map(|s| s.to_string()).collect())
            .unwrap_or_default()
    }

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

const TITLE_SEPARATORS: &[&str] = &[" || ", " | ", "|", " — ", " – ", " - ", " :: ", ": ", " · "];

fn is_emulator_name(key: &str) -> bool {
    catalog::EMULATORS
        .iter()
        .any(|e| catalog::alias_key(e.name) == key || catalog::alias_key(e.id) == key)
}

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

pub fn split_command_line(line: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut chars = line.trim_start().chars().peekable();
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

fn strip_archive_member(path: &str) -> &str {
    let lower = path.to_ascii_lowercase();
    for ext in [".zip#", ".7z#", ".rar#"] {
        if let Some(at) = lower.find(ext) {
            return &path[..at + ext.len() - 1];
        }
    }
    path
}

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

fn cfg_value<'a>(cfg: &'a str, key: &str) -> Option<&'a str> {
    cfg.lines().find_map(|line| {
        let (k, v) = line.split_once('=')?;
        (k.trim() == key).then(|| v.trim().trim_matches('"'))
    })
}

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmuProcess {
    pid: u32,
    exe: String,
    path: String,
    launched: Option<String>,
    window: bool,
}

impl EmuProcess {
    pub fn pid(&self) -> u32 {
        self.pid
    }
}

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pid: u32,
    exe: String,
    command_line: bool,
    history: Option<Vec<String>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HistoryRead {
    pub candidates: Vec<String>,
    pub written: Option<i64>,
    pub path: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inspection {
    pub created: Option<i64>,
    pub command_line: Option<String>,
    pub open_files: Option<Vec<String>>,
    pub history: Option<HistoryRead>,
}

pub const LOAD_GRACE_POLLS: u8 = 12;
pub const MAX_FAILED_INSPECTIONS: u32 = 3;

type Claims = (Option<String>, Option<(i64, String)>);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Basis {
    #[default]
    Files,
    Title,
    Claim,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Answer {
    Game(String, Basis),
    Unclear,
    Nothing,
}

#[derive(Debug, Clone, Default)]
struct State {
    exe: String,
    created: Option<i64>,
    launched: Option<String>,
    command_line: Option<Vec<String>>,
    command_line_stale: bool,
    history_files: Option<Vec<String>>,
    history_stale: Option<i64>,
    current: Option<String>,
    basis: Basis,
    load_grace: u8,
    pending: Option<(String, u8)>,
    identified: bool,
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

    fn confirm_title(&mut self, signature: String) {
        if !signature.is_empty() {
            self.signature = signature;
        }
    }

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
                    self.confirm_title(signature);
                } else if self.current.is_some()
                    && !signature.is_empty()
                    && self.signature != signature
                {
                    self.current = None;
                }
            }
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Output {
    pub seen: HashMap<String, String>,
    pub overridden: HashSet<u32>,
}

#[derive(Debug, Default)]
pub struct Watcher {
    states: HashMap<u32, State>,
    failed: u32,
}

impl Watcher {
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

    fn answer(
        state: &State,
        found: &Inspection,
        titles: &[String],
        index: &RomIndex,
    ) -> (Answer, Claims) {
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

    const MAX_SNAPSHOT_BYTES: usize = 4 * 1024 * 1024;
    const COMMAND_LINE_BYTES: usize = 70_000;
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

    const FILE_READ_DATA: u32 = 0x1;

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

    #[repr(C)]
    struct DeviceInformation {
        device_type: u32,
        characteristics: u32,
    }

    const REMOTE_DEVICE: u32 = 0x10;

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
        result < 0 || info.characteristics & REMOTE_DEVICE != 0
    }

    struct Remote(Owned);
    // SAFETY: a kernel handle is valid in every thread of the process; only one thread uses it.
    unsafe impl Send for Remote {}

    static REMOTE_BUSY: AtomicBool = AtomicBool::new(false);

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
#[path = "emulator_watch.tests.rs"]
mod tests;
