// Running-game detection, play sessions and playtime: one background monitor polls the process
// list while `settings.tracking` is on and feeds the pure `Sessions` state machine, whose `Effect`s
// `apply` writes.
// Locking: the session state (`Tracker::sessions`) may be held while taking the database lock,
// never the other way round. `targets`, `roms`, `emulators`, `watched` and `unknown` are leaf locks,
// never held across another lock. No lock is held across an `.await`.
// False positives are avoided by `PathGuard` (generic folders and store clients are never install
// targets), `is_helper_executable`, ignoring GameLobbies's own executable, and counting a process
// only while it owns a play window. ROM routes are never detection targets: `emulator_watch` names
// the loaded game, and only for emulators. `settle_claims` is the one place that credits time played
// before an unknown program was added; no second is credited twice. Events: `tracking:changed`,
// `library:changed`, `unknown-games:changed`.

use crate::catalog;
use crate::db::{self, Db};
use crate::emulator_watch::{self, EmuProcess, RomIndex};
use crate::platform::{play_window_pids, running_processes, top_level_windows, ProcessInfo};
use crate::state::AppState;
use crate::types::{now_ms, Game, Settings};
use crate::unknown_games::{self, Unknown as UnknownGames};
use rusqlite::Connection;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::Notify;

pub const POLL_INTERVAL: Duration = Duration::from_secs(5);
pub const EXIT_GRACE_MS: i64 = 30_000;
pub const START_TIMEOUT_MS: i64 = 10 * 60_000;
pub const MIN_SESSION_SECONDS: i64 = 10;
pub const HEARTBEAT_MS: i64 = 60_000;

pub fn normalize_path(raw: &str) -> Option<String> {
    let mut path = raw.trim().replace('/', "\\");
    if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        path = format!(r"\\{rest}");
    } else if let Some(rest) = path.strip_prefix(r"\\?\") {
        path = rest.to_string();
    }
    let path = path.to_lowercase();
    let (root, rest, min_segments) = if let Some(rest) = path.strip_prefix(r"\\") {
        (String::from(r"\"), rest, 2)
    } else {
        let bytes = path.as_bytes();
        if bytes.len() < 3
            || !bytes[0].is_ascii_alphabetic()
            || bytes[1] != b':'
            || bytes[2] != b'\\'
        {
            return None;
        }
        (path[..2].to_string(), &path[3..], 0)
    };
    let mut segments: Vec<&str> = Vec::new();
    for part in rest.split('\\') {
        match part {
            "" | "." => {}
            ".." => {
                if segments.len() > min_segments {
                    segments.pop();
                }
            }
            part => {
                let part = part.trim_end_matches(['.', ' ']);
                if !part.is_empty() {
                    segments.push(part);
                }
            }
        }
    }
    if segments.len() < min_segments {
        return None;
    }
    Some(if segments.is_empty() {
        format!("{root}\\")
    } else {
        format!("{root}\\{}", segments.join("\\"))
    })
}

pub fn is_within(folder: &str, path: &str) -> bool {
    path == folder
        || (path.len() > folder.len()
            && path.starts_with(folder)
            && (folder.ends_with('\\') || path.as_bytes()[folder.len()] == b'\\'))
}

fn depth(path: &str) -> usize {
    let segments = path.split('\\').filter(|s| !s.is_empty()).count();
    if path.starts_with(r"\\") {
        segments.saturating_sub(2)
    } else {
        segments.saturating_sub(1)
    }
}

fn file_name(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

const GENERIC_FOLDERS: &[&str] = &[
    "program files",
    "program files (x86)",
    "programdata",
    "windows",
    "users",
    "public",
    "appdata",
    "local",
    "locallow",
    "roaming",
    "programs",
    "temp",
    "desktop",
    "documents",
    "downloads",
    "games",
    "my games",
    "steam",
    "steamlibrary",
    "steam library",
    "steamapps",
    "common",
    "epic games",
    "epicgames",
    "gog games",
    "gog galaxy",
    "gog.com",
    "xboxgames",
    "windowsapps",
    "modifiablewindowsapps",
    "ea games",
    "origin games",
    "electronic arts",
    "ubisoft",
    "ubisoft game launcher",
    "battle.net",
    "amazon games",
    "itch",
    "apps",
    "riot games",
    "rockstar games",
    "hoyoplay",
    "wargaming.net",
    "humble",
    "humble games",
    "indiegala",
    "legacy games",
    "big fish games",
    "oculus",
    "software",
];

#[derive(Clone, Debug, Default)]
pub struct Launcher {
    pub folder: String,
    pub libraries: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct PathGuard {
    pub system: Vec<String>,
    pub forbidden: Vec<String>,
    pub launchers: Vec<Launcher>,
    pub self_exe: Option<String>,
}

impl PathGuard {
    pub fn from_environment() -> Self {
        let env = |name: &str| std::env::var(name).ok().and_then(|v| normalize_path(&v));
        let mut guard = PathGuard::default();
        let windows = env("SystemRoot")
            .or_else(|| env("windir"))
            .unwrap_or_else(|| r"c:\windows".into());
        guard.forbidden.push(windows.clone());
        guard.system.push(windows);
        for name in [
            "ProgramFiles",
            "ProgramFiles(x86)",
            "ProgramW6432",
            "CommonProgramFiles",
            "CommonProgramFiles(x86)",
            "ProgramData",
            "LOCALAPPDATA",
            "APPDATA",
            "USERPROFILE",
            "PUBLIC",
            "TEMP",
            "TMP",
        ] {
            if let Some(path) = env(name) {
                guard.system.push(path);
            }
        }
        if let Some(local) = env("LOCALAPPDATA") {
            guard.system.push(format!(r"{local}\programs"));
        }
        let mut program_dirs: Vec<String> = ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"]
            .iter()
            .filter_map(|n| env(n))
            .collect();
        program_dirs.extend([r"c:\program files".into(), r"c:\program files (x86)".into()]);
        program_dirs.sort();
        program_dirs.dedup();
        for base in &program_dirs {
            for (folder, libraries) in [
                ("steam", &["steamapps\\common"][..]),
                ("epic games\\launcher", &[][..]),
                ("gog galaxy", &["games"][..]),
                ("electronic arts\\ea desktop", &[][..]),
                ("origin", &[][..]),
                ("ubisoft\\ubisoft game launcher", &["games"][..]),
                ("battle.net", &[][..]),
                ("rockstar games\\launcher", &[][..]),
                ("rockstar games\\social club", &[][..]),
                ("hoyoplay", &["games"][..]),
                ("oculus", &["software"][..]),
                ("meta horizon", &["software"][..]),
                ("google\\play games", &[][..]),
                ("google\\play games services", &[][..]),
            ] {
                guard
                    .launchers
                    .push(launcher(&format!(r"{base}\{folder}"), libraries));
            }
        }
        if let Some(local) = env("LOCALAPPDATA") {
            guard
                .launchers
                .push(launcher(&format!(r"{local}\amazon games\app"), &[]));
            guard
                .launchers
                .push(launcher(&format!(r"{local}\itch"), &[]));
        }
        if let Some(data) = env("ProgramData") {
            guard
                .launchers
                .push(launcher(&format!(r"{data}\wargaming.net\gamecenter"), &[]));
        }
        if let Some(drive) = guard.system[0].get(..2).map(str::to_owned) {
            guard
                .launchers
                .push(launcher(&format!(r"{drive}\riot games\riot client"), &[]));
        }
        for root in crate::importers::steam::steam_roots().unwrap_or_default() {
            if let Some(root) = normalize_path(&root.to_string_lossy()) {
                guard
                    .launchers
                    .push(launcher(&root, &["steamapps\\common"]));
            }
        }
        guard.self_exe = std::env::current_exe()
            .ok()
            .and_then(|p| normalize_path(&p.to_string_lossy()));
        guard
    }

    pub fn allows_install_path(&self, path: &str) -> bool {
        if depth(path) == 0 || GENERIC_FOLDERS.contains(&file_name(path)) {
            return false;
        }
        if self.forbidden.iter().any(|f| is_within(f, path))
            || self.system.iter().any(|s| is_within(path, s))
        {
            return false;
        }
        self.launchers.iter().all(|l| {
            if is_within(path, &l.folder) {
                return false;
            }
            !is_within(&l.folder, path)
                || l.libraries
                    .iter()
                    .any(|lib| path != lib && is_within(lib, path))
        })
    }

    pub fn is_self(&self, exe: &str) -> bool {
        self.self_exe.as_deref() == Some(exe)
    }

    pub fn in_client_folder(&self, path: &str) -> bool {
        self.launchers.iter().any(|l| {
            is_within(&l.folder, path) && !l.libraries.iter().any(|lib| is_within(lib, path))
        })
    }

    pub fn in_store_library(&self, path: &str) -> bool {
        self.launchers
            .iter()
            .any(|l| l.libraries.iter().any(|lib| is_within(lib, path)))
    }

    pub fn allows_exact_executable(&self, exe: &str) -> bool {
        !self.forbidden.iter().any(|f| is_within(f, exe)) && !self.in_client_folder(exe)
    }
}

fn launcher(folder: &str, libraries: &[&str]) -> Launcher {
    let folder = normalize_path(folder).unwrap_or_default();
    Launcher {
        libraries: libraries.iter().map(|l| format!(r"{folder}\{l}")).collect(),
        folder,
    }
}

const HELPER_NAME_PARTS: &[&str] = &[
    "crashhandler",
    "crash_handler",
    "crashreport",
    "crash_report",
    "crashpad",
    "crashsender",
    "crashuploader",
    "errorreporter",
    "bugsplat",
    "bugreporter",
    "unins",
    "uninst",
    "setup",
    "install",
    "redist",
    "prereq",
    "dxwebsetup",
    "dotnetfx",
    "windowsdesktop-runtime",
    "oalinst",
    "physx",
    "easyanticheat",
    "beservice",
    "battleye",
    "touchup",
    "cleanup",
    "werfault",
];

const HELPER_FOLDERS: &[&str] = &[
    "_commonredist",
    "commonredist",
    "redist",
    "_redist",
    "redistributables",
    "__installer",
    "_installer",
    "installer",
    "installers",
    "prerequisites",
    "directx",
    "vcredist",
    "dotnet",
    "easyanticheat",
    "battleye",
];

pub fn is_helper_executable(exe: &str) -> bool {
    let name = file_name(exe);
    let stem = name.strip_suffix(".exe").unwrap_or(name);
    if HELPER_NAME_PARTS.iter().any(|part| stem.contains(part)) || stem.starts_with("vc_") {
        return true;
    }
    let mut folders = exe.split('\\').rev().skip(1);
    folders.any(|folder| HELPER_FOLDERS.contains(&folder))
}

#[derive(Debug, Default)]
pub struct Targets {
    entries: Vec<(String, String)>,
    exact: HashMap<String, String>,
    excluded: Vec<String>,
    emulator_exes: HashSet<String>,
    programs: HashSet<String>,
}

fn plausible_game_program(exe: &str, guard: &PathGuard) -> bool {
    let stem = exe
        .rsplit('\\')
        .next()
        .unwrap_or(exe)
        .strip_suffix(".exe")
        .unwrap_or("");
    !stem.is_empty()
        && guard.allows_exact_executable(exe)
        && !unknown_games::is_runtime_stem(stem)
        && unknown_games::non_game_group(stem).is_none()
}

impl Targets {
    #[cfg(test)]
    pub fn build(games: &[Game], guard: &PathGuard, excluded: &[String]) -> Self {
        Self::build_with(games, guard, excluded, &HashMap::new())
    }

    pub fn build_with(
        games: &[Game],
        guard: &PathGuard,
        excluded: &[String],
        shortcuts: &HashMap<String, String>,
    ) -> Self {
        let mut entries: Vec<(String, String)> = Vec::new();
        let mut exact: HashMap<String, String> = HashMap::new();
        let mut programs: HashSet<String> = HashSet::new();
        for game in games {
            for route in game
                .routes
                .iter()
                .filter(|r| r.installed != Some(false))
                .filter(|r| r.source_id != "rom" && r.emulator_id.is_none())
            {
                let target = normalize_path(&route.launch_target);
                let program = match target.as_deref() {
                    _ if crate::importers::clients::starts_client(route) => None,
                    Some(t) if t.ends_with(".exe") => Some(t.to_string()),
                    Some(t) if t.ends_with(".lnk") => shortcuts
                        .get(t)
                        .filter(|exe| exe.ends_with(".exe") && plausible_game_program(exe, guard))
                        .cloned(),
                    _ => None,
                };
                programs.extend(program.clone());
                let folder = route
                    .install_path
                    .as_deref()
                    .and_then(normalize_path)
                    .filter(|path| guard.allows_install_path(path))
                    .filter(|path| {
                        !excluded
                            .iter()
                            .any(|e| is_within(e, path) || is_within(path, e))
                    });
                if let Some(path) = folder {
                    entries.push((format!("{path}\\"), game.id.clone()));
                    continue;
                }
                let Some(exe) = program
                    .filter(|exe| guard.allows_exact_executable(exe))
                    .filter(|exe| !excluded.iter().any(|e| is_within(e, exe)))
                    .filter(|exe| catalog::match_distinctive_executable(file_name(exe)).is_none())
                else {
                    continue;
                };
                exact.entry(exe).or_insert_with(|| game.id.clone());
            }
        }
        entries.sort_by(|a, b| {
            b.0.len()
                .cmp(&a.0.len())
                .then_with(|| a.0.cmp(&b.0))
                .then_with(|| a.1.cmp(&b.1))
        });
        entries.dedup();
        Self {
            entries,
            exact,
            excluded: excluded.to_vec(),
            emulator_exes: HashSet::new(),
            programs,
        }
    }

    pub fn is_program(&self, exe: &str) -> bool {
        self.programs.contains(exe)
    }

    pub fn with_emulator_exes(mut self, exes: impl IntoIterator<Item = String>) -> Self {
        self.emulator_exes = exes.into_iter().collect();
        self
    }

    pub fn is_emulator(&self, exe: &str) -> bool {
        self.emulator_exes.contains(exe)
            || catalog::match_distinctive_executable(file_name(exe)).is_some()
            || self.excluded.iter().any(|e| is_within(e, exe))
    }

    pub fn owner(&self, exe: &str) -> Option<&str> {
        if let Some(id) = self.exact.get(exe) {
            return Some(id);
        }
        self.entries
            .iter()
            .find(|(p, _)| exe.starts_with(p))
            .map(|(_, id)| id.as_str())
    }

    pub fn has_game(&self, game_id: &str) -> bool {
        self.entries.iter().any(|(_, id)| id == game_id)
            || self.exact.values().any(|id| id == game_id)
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.exact.is_empty()
    }

    pub fn candidates<'a>(
        &self,
        processes: &'a [ProcessInfo],
        guard: &PathGuard,
    ) -> Vec<(String, &'a ProcessInfo)> {
        processes
            .iter()
            .filter_map(|process| {
                let exe = normalize_path(&process.path)?;
                if guard.is_self(&exe) || is_helper_executable(&exe) {
                    return None;
                }
                self.owner(&exe).map(|id| (id.to_string(), process))
            })
            .collect()
    }

    pub fn attribute(
        &self,
        processes: &[ProcessInfo],
        guard: &PathGuard,
        with_window: &HashSet<u32>,
    ) -> HashMap<String, String> {
        let mut found = HashMap::new();
        for (id, process) in self.candidates(processes, guard) {
            if with_window.contains(&process.pid) {
                found.entry(id).or_insert_with(|| process.path.clone());
            }
        }
        found
    }
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Launch,
    Detected,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Launch => "launch",
            Self::Detected => "detected",
        }
    }
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum RunState {
    Launching,
    Running,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RunningGame {
    pub game_id: String,
    pub state: RunState,
    pub started_at: i64,
    pub session_seconds: i64,
    pub source: Source,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exe: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    MarkPlayed {
        game_id: String,
        at: i64,
    },
    Save {
        game_id: String,
        session_id: Option<i64>,
        started_at: i64,
        seconds: i64,
        credit: i64,
        source: Source,
    },
    Close {
        session_id: i64,
        ended_at: i64,
        seconds: i64,
    },
}

#[derive(Debug, Default)]
pub struct Tick {
    pub effects: Vec<Effect>,
    pub running_changed: bool,
    pub library_changed: bool,
    pub ended: Vec<String>,
}

#[derive(Debug, Clone)]
struct Run {
    started_at: i64,
    last_seen_at: i64,
    exe: String,
    session_id: Option<i64>,
    credited: i64,
    notified_minute: i64,
}

impl Run {
    fn new(now: i64, exe: &str) -> Self {
        Self {
            started_at: now,
            last_seen_at: now,
            exe: exe.to_string(),
            session_id: None,
            credited: 0,
            notified_minute: 0,
        }
    }

    fn seconds(&self) -> i64 {
        (self.last_seen_at - self.started_at).max(0) / 1000
    }
}

#[derive(Debug, Clone)]
struct Entry {
    source: Source,
    requested_at: i64,
    run: Option<Run>,
}

#[derive(Debug, Clone, Default)]
pub struct Policy {
    pub detect_external: bool,
    pub excluded: HashSet<String>,
}

impl Policy {
    pub fn from_settings(settings: &Settings) -> Self {
        Self {
            detect_external: settings.detect_external_launches,
            excluded: settings
                .tracking_excluded_game_ids
                .iter()
                .cloned()
                .collect(),
        }
    }

    pub fn allows(&self, game_id: &str, source: Source) -> bool {
        !self.excluded.contains(game_id) && (self.detect_external || source == Source::Launch)
    }
}

#[derive(Debug, Default)]
pub struct Sessions {
    entries: BTreeMap<String, Entry>,
    pending_change: bool,
}

impl Sessions {
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn contains(&self, game_id: &str) -> bool {
        self.entries.contains_key(game_id)
    }

    pub fn run_start(&self, game_id: &str) -> Option<i64> {
        self.entries
            .get(game_id)
            .and_then(|e| e.run.as_ref())
            .map(|r| r.started_at)
    }

    pub fn launch(&mut self, game_id: &str, now: i64) {
        if !self.entries.contains_key(game_id) {
            self.entries.insert(
                game_id.to_string(),
                Entry {
                    source: Source::Launch,
                    requested_at: now,
                    run: None,
                },
            );
            self.pending_change = true;
        }
    }

    pub fn seed(
        &mut self,
        game_id: &str,
        started_at: i64,
        now: i64,
        exe: &str,
        policy: &Policy,
    ) -> bool {
        if self.entries.contains_key(game_id) || !policy.allows(game_id, Source::Detected) {
            return false;
        }
        let mut run = Run::new(started_at.min(now), exe);
        run.last_seen_at = now;
        self.entries.insert(
            game_id.to_string(),
            Entry {
                source: Source::Detected,
                requested_at: now,
                run: Some(run),
            },
        );
        self.pending_change = true;
        true
    }

    pub fn tick(&mut self, now: i64, seen: &HashMap<String, String>, policy: &Policy) -> Tick {
        let mut tick = Tick {
            running_changed: std::mem::take(&mut self.pending_change),
            ..Default::default()
        };
        self.entries.retain(|game_id, entry| {
            if policy.allows(game_id, entry.source) {
                return true;
            }
            if let Some(run) = entry.run.as_ref() {
                close(run, &mut tick);
            }
            tick.running_changed = true;
            false
        });
        if policy.detect_external {
            for game_id in seen.keys().filter(|id| !policy.excluded.contains(*id)) {
                self.entries.entry(game_id.clone()).or_insert(Entry {
                    source: Source::Detected,
                    requested_at: now,
                    run: None,
                });
            }
        }
        self.entries.retain(|game_id, entry| {
            let source = entry.source;
            match (seen.get(game_id), entry.run.as_mut()) {
                (Some(exe), None) => {
                    entry.run = Some(Run::new(now, exe));
                    tick.running_changed = true;
                    if source == Source::Launch {
                        tick.effects.push(Effect::MarkPlayed {
                            game_id: game_id.clone(),
                            at: now,
                        });
                    }
                    true
                }
                (Some(exe), Some(run)) if now - run.last_seen_at > EXIT_GRACE_MS => {
                    close(run, &mut tick);
                    if run.session_id.is_some() {
                        tick.ended.push(game_id.clone());
                    }
                    *run = Run::new(now, exe);
                    tick.running_changed = true;
                    true
                }
                (Some(exe), Some(run)) => {
                    run.last_seen_at = run.last_seen_at.max(now);
                    if run.exe != *exe {
                        run.exe = exe.clone();
                        tick.running_changed = true;
                    }
                    save(game_id, source, run, &mut tick);
                    true
                }
                (None, Some(run)) => {
                    if now - run.last_seen_at > EXIT_GRACE_MS {
                        close(run, &mut tick);
                        if run.session_id.is_some() {
                            tick.ended.push(game_id.clone());
                        }
                        tick.running_changed = true;
                        false
                    } else {
                        true
                    }
                }
                (None, None) => {
                    let waiting = now - entry.requested_at <= START_TIMEOUT_MS;
                    if !waiting {
                        tick.running_changed = true;
                    }
                    waiting
                }
            }
        });
        tick
    }

    pub fn stop_all(&mut self) -> Tick {
        let mut tick = Tick {
            running_changed: std::mem::take(&mut self.pending_change) || !self.is_empty(),
            ..Default::default()
        };
        for entry in self.entries.values_mut() {
            if let Some(run) = entry.run.as_mut() {
                close(run, &mut tick);
            }
        }
        self.entries.clear();
        tick
    }

    pub fn set_session_id(&mut self, game_id: &str, started_at: i64, id: i64) {
        if let Some(run) = self
            .entries
            .get_mut(game_id)
            .and_then(|e| e.run.as_mut())
            .filter(|r| r.started_at == started_at)
        {
            run.session_id = Some(id);
        }
    }

    pub fn forget(&mut self, game_id: &str) {
        if self.entries.remove(game_id).is_some() {
            self.pending_change = true;
        }
    }

    pub fn merge(&mut self, target_id: &str, source_id: &str) -> Tick {
        let mut tick = Tick::default();
        if let Some(mut entry) = self.entries.remove(source_id) {
            self.pending_change = true;
            if self.entries.contains_key(target_id) {
                if let Some(run) = entry.run.as_mut() {
                    close(run, &mut tick);
                }
            } else {
                self.entries.insert(target_id.to_string(), entry);
            }
        }
        tick
    }

    pub fn reset(&mut self, now: i64) {
        for entry in self.entries.values_mut() {
            if let Some(run) = entry.run.as_mut() {
                *run = Run::new(now, &run.exe.clone());
                self.pending_change = true;
            }
        }
    }

    pub fn snapshot(&self, now: i64) -> Vec<RunningGame> {
        self.entries
            .iter()
            .map(|(game_id, entry)| match &entry.run {
                Some(run) => RunningGame {
                    game_id: game_id.clone(),
                    state: RunState::Running,
                    started_at: run.started_at,
                    session_seconds: (now - run.started_at).max(0) / 1000,
                    source: entry.source,
                    exe: Some(run.exe.clone()),
                },
                None => RunningGame {
                    game_id: game_id.clone(),
                    state: RunState::Launching,
                    started_at: entry.requested_at,
                    session_seconds: 0,
                    source: entry.source,
                    exe: None,
                },
            })
            .collect()
    }
}

fn save(game_id: &str, source: Source, run: &mut Run, tick: &mut Tick) {
    let seconds = run.seconds();
    if seconds < MIN_SESSION_SECONDS {
        return;
    }
    if run.session_id.is_none() && run.credited == 0 {
        tick.library_changed = true;
    }
    tick.effects.push(Effect::Save {
        game_id: game_id.to_string(),
        session_id: run.session_id,
        started_at: run.started_at,
        seconds,
        credit: seconds - run.credited,
        source,
    });
    run.credited = seconds;
    let minute = seconds / 60;
    if minute > run.notified_minute {
        run.notified_minute = minute;
        tick.running_changed = true;
        tick.library_changed = true;
    }
}

fn close(run: &Run, tick: &mut Tick) {
    if let Some(session_id) = run.session_id {
        tick.effects.push(Effect::Close {
            session_id,
            ended_at: run.last_seen_at,
            seconds: run.seconds(),
        });
        tick.library_changed = true;
    }
}

pub fn apply(conn: &Connection, sessions: &mut Sessions, effects: Vec<Effect>) {
    for effect in effects {
        let result = match effect {
            Effect::MarkPlayed { game_id, at } => db::mark_game_played(conn, &game_id, at),
            Effect::Save {
                game_id,
                session_id,
                started_at,
                seconds,
                credit,
                source,
            } => (|| -> anyhow::Result<()> {
                let tx = conn.unchecked_transaction()?;
                match session_id {
                    Some(id) => db::update_session(&tx, id, seconds)?,
                    None => {
                        if let Some(id) = crate::sessions::start_session(
                            &tx,
                            &game_id,
                            started_at,
                            seconds,
                            source.as_str(),
                        )? {
                            sessions.set_session_id(&game_id, started_at, id);
                        }
                    }
                }
                db::add_tracked_playtime(&tx, &game_id, credit, started_at)?;
                tx.commit()?;
                Ok(())
            })(),
            Effect::Close {
                session_id,
                ended_at,
                seconds,
            } => db::close_session(conn, session_id, ended_at, seconds),
        };
        if let Err(e) = result {
            log::error!("Could not save play session: {e:#}");
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchedProcess {
    pub pid: u32,
    pub exe: String,
    pub rom: bool,
}

pub fn watched_running(
    watched: &HashMap<String, WatchedProcess>,
    processes: &[ProcessInfo],
) -> HashMap<String, String> {
    watched
        .iter()
        .filter_map(|(game_id, w)| {
            processes
                .iter()
                .find(|p| p.pid == w.pid && normalize_path(&p.path).as_deref() == Some(&w.exe))
                .map(|p| (game_id.clone(), p.path.clone()))
        })
        .collect()
}

#[derive(Default)]
pub struct Tracker {
    configuration: Mutex<Vec<std::process::Child>>,
    sessions: Mutex<Sessions>,
    watched: Mutex<HashMap<String, WatchedProcess>>,
    targets: Mutex<Arc<Targets>>,
    targets_current: AtomicBool,
    unknown: Mutex<UnknownGames>,
    roms: Mutex<Arc<RomIndex>>,
    refresh_current: AtomicBool,
    refreshing: AtomicBool,
    refresh_cache: Mutex<RefreshCache>,
    shortcut_targets: Mutex<Arc<HashMap<String, String>>>,
    emulators: Mutex<emulator_watch::Watcher>,
    inspecting: Arc<AtomicBool>,
    guard: OnceLock<PathGuard>,
    wake: Notify,
}

impl Tracker {
    pub(crate) fn ignore_configuration(&self, child: std::process::Child) {
        let mut children = self.configuration.lock().unwrap_or_else(|p| p.into_inner());
        children.retain_mut(|c| matches!(c.try_wait(), Ok(None)));
        children.push(child);
    }

    fn exclude_configuration(&self, processes: &mut Vec<ProcessInfo>) {
        let mut children = self.configuration.lock().unwrap_or_else(|p| p.into_inner());
        children.retain_mut(|c| matches!(c.try_wait(), Ok(None)));
        processes.retain(|p| !children.iter().any(|child| child.id() == p.pid));
    }

    pub fn unknown(&self) -> MutexGuard<'_, UnknownGames> {
        self.unknown
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn sessions(&self) -> MutexGuard<'_, Sessions> {
        self.sessions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn guard(&self) -> &PathGuard {
        self.guard.get_or_init(PathGuard::from_environment)
    }

    pub fn wake(&self) {
        self.wake.notify_one();
    }

    pub fn library_changed(&self) {
        self.targets_current.store(false, Ordering::SeqCst);
        self.refresh_current.store(false, Ordering::SeqCst);
        self.wake();
    }

    fn emulators(&self) -> MutexGuard<'_, emulator_watch::Watcher> {
        self.emulators.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn current_roms(&self) -> Arc<RomIndex> {
        self.roms.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    fn shortcut_targets(&self) -> Arc<HashMap<String, String>> {
        self.shortcut_targets
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    fn refresh_library(&self, app: &AppHandle) {
        if self.refreshing.swap(true, Ordering::SeqCst) {
            return;
        }
        if self.refresh_current.swap(true, Ordering::SeqCst) {
            self.refreshing.store(false, Ordering::SeqCst);
            return;
        }
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let state = app.state::<AppState>();
            let changed = refresh(&state.tracker, &state.db).await;
            state.tracker.refreshing.store(false, Ordering::SeqCst);
            if changed {
                state.tracker.wake();
            }
        });
    }

    pub fn targets(&self, db: &Db) -> Arc<Targets> {
        if !self.targets_current.swap(true, Ordering::SeqCst) {
            let loaded = (|| -> anyhow::Result<(Vec<Game>, Vec<String>, Vec<String>)> {
                let conn = db.lock();
                let games = db::all_games(&conn)?;
                let mut excluded: Vec<String> = crate::roots::list(&conn)?
                    .into_iter()
                    .filter(|r| r.kind == "emulators")
                    .map(|r| r.key())
                    .collect();
                let emulator_exes: Vec<String> = db::emulator_profiles(&conn)?
                    .iter()
                    .filter_map(|p| normalize_path(&p.executable))
                    .collect();
                excluded.extend(
                    emulator_exes
                        .iter()
                        .filter_map(|exe| exe.rsplit_once('\\').map(|(dir, _)| dir.to_string()))
                        .filter(|dir| depth(dir) > 0),
                );
                Ok((games, excluded, emulator_exes))
            })();
            match loaded {
                Ok((games, excluded, emulator_exes)) => {
                    let shortcuts = self.shortcut_targets();
                    let built = Arc::new(
                        Targets::build_with(&games, self.guard(), &excluded, &shortcuts)
                            .with_emulator_exes(emulator_exes),
                    );
                    *self.targets.lock().unwrap_or_else(|p| p.into_inner()) = built;
                }
                Err(e) => {
                    self.targets_current.store(false, Ordering::SeqCst);
                    log::warn!("Game process tracking could not read the library: {e:#}");
                }
            }
        }
        self.targets
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    pub fn watch(&self, db: &Db, game_id: &str, settings: &Settings) -> bool {
        if !settings.tracking
            || !cfg!(windows)
            || settings
                .tracking_excluded_game_ids
                .iter()
                .any(|id| id == game_id)
            || !self.targets(db).has_game(game_id)
        {
            return false;
        }
        self.sessions().launch(game_id, now_ms());
        self.wake();
        true
    }

    fn watched(&self) -> MutexGuard<'_, HashMap<String, WatchedProcess>> {
        self.watched.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn watch_process(&self, game_id: &str, pid: u32, exe: &str, settings: &Settings) -> bool {
        self.watch_launched(game_id, pid, exe, settings, false)
    }

    pub fn watch_rom_process(
        &self,
        game_id: &str,
        pid: u32,
        exe: &str,
        settings: &Settings,
    ) -> bool {
        self.watch_launched(game_id, pid, exe, settings, true)
    }

    fn watch_launched(
        &self,
        game_id: &str,
        pid: u32,
        exe: &str,
        settings: &Settings,
        rom: bool,
    ) -> bool {
        let Some(exe) = normalize_path(exe) else {
            return false;
        };
        if !settings.tracking
            || !cfg!(windows)
            || settings
                .tracking_excluded_game_ids
                .iter()
                .any(|id| id == game_id)
        {
            return false;
        }
        let mut sessions = self.sessions();
        self.watched()
            .insert(game_id.to_string(), WatchedProcess { pid, exe, rom });
        sessions.launch(game_id, now_ms());
        drop(sessions);
        self.wake();
        true
    }

    pub fn status(&self) -> Vec<RunningGame> {
        self.sessions().snapshot(now_ms())
    }
}

pub fn start(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut last_emit = 0;
        loop {
            poll(&app, &mut last_emit).await;
            let state = app.state::<AppState>();
            tokio::select! {
                _ = tokio::time::sleep(POLL_INTERVAL) => {}
                _ = state.tracker.wake.notified() => {}
            }
        }
    });
}

async fn unknown_sightings(
    state: &AppState,
    targets: &Targets,
    processes: &[ProcessInfo],
    windows: &[crate::platform::WindowEntry],
) -> Option<Vec<unknown_games::Sighting>> {
    let tracker = &state.tracker;
    let (loaded, generation) = {
        let unknown = tracker.unknown();
        (unknown.ignored(), unknown.ignored_generation())
    };
    let ignored = match loaded {
        Some(keys) => keys,
        None => {
            let read = db::ignore_keys(&state.db.lock(), db::IGNORE_NOT_GAME);
            match read {
                Ok(keys) => {
                    tracker.unknown().set_ignored(generation, keys.clone());
                    Arc::new(keys)
                }
                Err(e) => {
                    log::warn!("Could not read the list of programs that are not games: {e:#}");
                    Arc::new(HashSet::new())
                }
            }
        }
    };
    let env = unknown_games::Env {
        guard: tracker.guard(),
        targets,
        ignored: &ignored,
    };
    let found = unknown_games::candidates(processes, windows, &env);
    let missing = tracker.unknown().missing_facts(&found);
    if !missing.is_empty() {
        let read = tauri::async_runtime::spawn_blocking(move || {
            missing
                .into_iter()
                .map(|(key, exe)| (key, unknown_games::read_facts(&exe)))
                .collect::<Vec<_>>()
        })
        .await;
        match read {
            Ok(read) => tracker.unknown().remember_facts(read),
            Err(e) => {
                log::warn!("Game suggestions failed: {e}");
                return None;
            }
        }
    }
    let sightings = tracker.unknown().sightings(&found);
    Some(sightings)
}

#[derive(Debug, Default)]
struct RefreshCache {
    fingerprint: Option<u64>,
    sheets: emulator_watch::SheetCache,
    shortcuts: HashMap<String, ShortcutRead>,
}

type ShortcutRead = (Option<(u64, i64)>, Option<String>);

fn file_stamp(path: &str) -> Option<(u64, i64)> {
    let meta = std::fs::metadata(path).ok()?;
    let written = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    Some((meta.len(), i64::try_from(written.as_millis()).ok()?))
}

fn resolve_shortcuts(
    links: Vec<String>,
    known: HashMap<String, ShortcutRead>,
) -> HashMap<String, ShortcutRead> {
    links
        .into_iter()
        .map(|link| {
            let stamp = file_stamp(&link);
            if let Some(read) = known.get(&link).filter(|(was, _)| *was == stamp) {
                return (link, read.clone());
            }
            let target = stamp
                .and_then(|_| crate::platform::resolve_shortcut(std::path::Path::new(&link)).ok())
                .and_then(|(target, _)| crate::localscan::path_key(&target));
            (link, (stamp, target))
        })
        .collect()
}

fn shortcut_links(games: &[Game]) -> Vec<String> {
    let mut links: Vec<String> = games
        .iter()
        .flat_map(|g| g.routes.iter())
        .filter(|r| r.installed != Some(false))
        .filter(|r| r.source_id != "rom" && r.emulator_id.is_none())
        .filter_map(|r| normalize_path(&r.launch_target))
        .filter(|t| t.ends_with(".lnk"))
        .collect();
    links.sort();
    links.dedup();
    links
}

async fn refresh(tracker: &Tracker, db: &Db) -> bool {
    let loaded = (|| -> anyhow::Result<_> {
        let conn = db.lock();
        let roots: Vec<String> = crate::roots::list(&conn)?
            .into_iter()
            .filter(|r| r.kind == "emulators")
            .map(|r| r.key())
            .collect();
        Ok((db::all_games(&conn)?, db::emulator_profiles(&conn)?, roots))
    })();
    let (games, profiles, roots) = match loaded {
        Ok(loaded) => loaded,
        Err(e) => {
            tracker.refresh_current.store(false, Ordering::SeqCst);
            log::warn!("Game tracking could not read the library: {e:#}");
            return false;
        }
    };
    let cache = || {
        tracker
            .refresh_cache
            .lock()
            .unwrap_or_else(|p| p.into_inner())
    };
    let mut changed = false;
    let links = shortcut_links(&games);
    let known = std::mem::take(&mut cache().shortcuts);
    match crate::platform::on_thread(move || resolve_shortcuts(links, known)).await {
        Ok(resolved) => {
            let targets: HashMap<String, String> = resolved
                .iter()
                .filter_map(|(link, (_, target))| Some((link.clone(), target.clone()?)))
                .collect();
            if *tracker.shortcut_targets() != targets {
                *tracker
                    .shortcut_targets
                    .lock()
                    .unwrap_or_else(|p| p.into_inner()) = Arc::new(targets);
                tracker.targets_current.store(false, Ordering::SeqCst);
                changed = true;
            }
            cache().shortcuts = resolved;
        }
        Err(e) => log::warn!("Game shortcuts could not be read: {e:#}"),
    }
    let fingerprint = emulator_watch::fingerprint(&games, &profiles, &roots);
    if cache().fingerprint == Some(fingerprint) {
        return changed;
    }
    let sheets = std::mem::take(&mut cache().sheets);
    let built = tauri::async_runtime::spawn_blocking(move || {
        let mut sheets = sheets;
        let index = RomIndex::from_library(&games, &profiles, &roots, &mut sheets);
        (index, sheets)
    })
    .await;
    match built {
        Ok((index, sheets)) => {
            *tracker.roms.lock().unwrap_or_else(|p| p.into_inner()) = Arc::new(index);
            let mut cache = cache();
            cache.sheets = sheets;
            cache.fingerprint = Some(fingerprint);
            true
        }
        Err(e) => {
            tracker.refresh_current.store(false, Ordering::SeqCst);
            log::warn!("Emulator game tracking could not build its game list: {e}");
            changed
        }
    }
}

async fn emulator_games(
    tracker: &Tracker,
    roms: &RomIndex,
    emulators: &[EmuProcess],
    windows: &[crate::platform::WindowEntry],
) -> emulator_watch::Output {
    let requests = tracker.emulators().requests(emulators, roms);
    let inspected = emulator_watch::inspect(requests, tracker.inspecting.clone()).await;
    let pids: HashSet<u32> = emulators.iter().map(EmuProcess::pid).collect();
    let titles = emulator_watch::window_titles(windows, &pids);
    tracker
        .emulators()
        .observe(emulators, inspected.as_ref(), &titles, roms)
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Settled {
    pub claimed: Vec<String>,
    pub credited: bool,
}

pub fn settle_claims(
    conn: &Connection,
    sessions: &mut Sessions,
    policy: &Policy,
    claims: &[unknown_games::Claim],
    seen: &HashMap<String, String>,
    now: i64,
) -> Settled {
    let mut settled = Settled::default();
    let mut by_game: BTreeMap<&str, Vec<&unknown_games::Claim>> = BTreeMap::new();
    for claim in claims {
        by_game
            .entry(claim.game_id.as_str())
            .or_default()
            .push(claim);
    }
    for (game_id, group) in by_game {
        let ids = group.iter().map(|c| c.id.clone());
        if policy.excluded.contains(game_id) {
            settled.claimed.extend(ids);
            continue;
        }
        let spans: Vec<unknown_games::Span> = group
            .iter()
            .flat_map(|c| c.past.iter().copied().chain(c.current))
            .collect();
        let running = seen.get(game_id);
        let can_seed = running.is_some()
            && !sessions.contains(game_id)
            && policy.allows(game_id, Source::Detected);
        let live = group
            .iter()
            .filter_map(|c| c.current)
            .max_by_key(|s| s.last_seen)
            .filter(|_| can_seed)
            .and_then(|latest| {
                unknown_games::merge_spans(&spans)
                    .into_iter()
                    .find(|m| m.start <= latest.start && latest.last_seen <= m.last_seen)
            });
        let blocked: Vec<unknown_games::Span> = sessions
            .run_start(game_id)
            .map(|start| unknown_games::Span {
                start,
                last_seen: i64::MAX,
            })
            .into_iter()
            .collect();
        match unknown_games::credit_runs(conn, game_id, &spans, &blocked, live, now) {
            Ok(credited) => {
                settled.credited |= credited.stored;
                if let (Some(start), Some(exe)) = (credited.seed_from, running) {
                    sessions.seed(game_id, start, now, exe, policy);
                }
                settled.claimed.extend(ids);
            }
            Err(e) => log::error!("Could not credit the time played before adding: {e:#}"),
        }
    }
    settled
}

async fn poll(app: &AppHandle, last_emit: &mut i64) {
    let state = app.state::<AppState>();
    let tracker = &state.tracker;
    let settings = db::get_settings(&state.db.lock()).unwrap_or_default();
    let tracking = settings.tracking && cfg!(windows);
    let policy = Policy::from_settings(&settings);
    let suggest = tracking && policy.detect_external && settings.suggest_unknown_games;
    let mut targets: Option<Arc<Targets>> = None;
    let mut sightings: Vec<unknown_games::Sighting> = Vec::new();
    let seen = if !tracking || (!policy.detect_external && tracker.sessions().is_empty()) {
        HashMap::new()
    } else {
        let found = tracker.targets(&state.db);
        targets = Some(found.clone());
        tracker.refresh_library(app);
        let roms = tracker.current_roms();
        let external_emulators = policy.detect_external && !roms.is_empty();
        if found.is_empty() && tracker.sessions().is_empty() && !suggest && !external_emulators {
            HashMap::new()
        } else {
            let mut processes = match tauri::async_runtime::spawn_blocking(running_processes).await
            {
                Ok(Ok(processes)) => processes,
                Ok(Err(e)) => {
                    return log::warn!("Game process tracking could not read processes: {e}")
                }
                Err(e) => return log::warn!("Game process tracking failed: {e}"),
            };
            tracker.exclude_configuration(&mut processes);
            let watched = tracker.watched().clone();
            let mut emulators = if roms.is_empty() {
                Vec::new()
            } else {
                emulator_watch::emulator_processes(
                    &processes,
                    &roms,
                    &watched,
                    policy.detect_external,
                    tracker.guard(),
                )
            };
            let windows = if suggest
                || !emulators.is_empty()
                || !found.candidates(&processes, tracker.guard()).is_empty()
            {
                let title_pids: HashSet<u32> = emulators.iter().map(EmuProcess::pid).collect();
                match tauri::async_runtime::spawn_blocking(move || top_level_windows(&title_pids))
                    .await
                {
                    Ok(windows) => windows,
                    Err(e) => return log::warn!("Game window check failed: {e}"),
                }
            } else {
                Vec::new()
            };
            let with_window = play_window_pids(&windows);
            emulator_watch::set_windows(&mut emulators, &with_window);
            let mut seen = found.attribute(&processes, tracker.guard(), &with_window);
            let identified = emulator_games(tracker, &roms, &emulators, &windows).await;
            let mut launched_running = watched;
            launched_running.retain(|_, w| !identified.overridden.contains(&w.pid));
            seen.extend(watched_running(&launched_running, &processes));
            seen.extend(identified.seen);
            if suggest {
                match unknown_sightings(&state, &found, &processes, &windows).await {
                    Some(found) => sightings = found,
                    None => return,
                }
            }
            seen
        }
    };
    let now = now_ms();
    let claims = {
        let mut unknown = tracker.unknown();
        match (&targets, suggest) {
            (Some(targets), true) => {
                unknown.tick(now, &sightings);
                unknown.claims(
                    |key| targets.owner(key).map(String::from),
                    |key| targets.is_program(key),
                )
            }
            _ => {
                unknown.clear();
                Vec::new()
            }
        }
    };
    let mut claimed: Vec<String> = Vec::new();
    let mut credited = false;
    let (tick, snapshot) = {
        let mut sessions = tracker.sessions();
        if !claims.is_empty() {
            let settled = settle_claims(
                &state.db.lock(),
                &mut sessions,
                &policy,
                &claims,
                &seen,
                now,
            );
            claimed = settled.claimed;
            credited = settled.credited;
        }
        let mut tick = if tracking {
            sessions.tick(now, &seen, &policy)
        } else {
            sessions.stop_all()
        };
        let effects = std::mem::take(&mut tick.effects);
        if !effects.is_empty() {
            apply(&state.db.lock(), &mut sessions, effects);
        }
        tracker
            .watched()
            .retain(|game_id, _| sessions.contains(game_id));
        (tick, sessions.snapshot(now))
    };
    let unknown_list = {
        let mut unknown = tracker.unknown();
        unknown.remove_claimed(&claimed);
        unknown.take_changed().then(|| unknown.list())
    };
    if tick.library_changed || credited {
        let _ = app.emit("library:changed", ());
    }
    if tick.running_changed || (!snapshot.is_empty() && now - *last_emit >= HEARTBEAT_MS) {
        *last_emit = now;
        let _ = app.emit("tracking:changed", &snapshot);
    }
    if let Some(list) = unknown_list {
        let _ = app.emit("unknown-games:changed", &list);
    }
    if !tick.ended.is_empty() {
        crate::save_backup_commands::after_sessions(app, tick.ended.clone());
        crate::achievements::after_sessions(app, tick.ended);
    }
}
pub fn end_all_sessions(app: &AppHandle) {
    let state = app.state::<AppState>();
    let (tick, snapshot) = {
        let mut sessions = state.tracker.sessions();
        let mut tick = sessions.stop_all();
        let effects = std::mem::take(&mut tick.effects);
        if !effects.is_empty() {
            apply(&state.db.lock(), &mut sessions, effects);
        }
        (tick, sessions.snapshot(now_ms()))
    };
    if tick.library_changed {
        let _ = app.emit("library:changed", ());
    }
    if tick.running_changed {
        let _ = app.emit("tracking:changed", &snapshot);
    }
}

#[cfg(test)]
#[path = "tracker.tests.rs"]
mod tests;
