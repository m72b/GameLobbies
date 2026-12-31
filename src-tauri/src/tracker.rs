//! Running-game detection, play sessions and playtime.
//!
//! One background monitor ([`start`], spawned at app setup) polls the process list every
//! [`POLL_INTERVAL`] while `settings.tracking` is on. Each running executable is attributed to
//! the library game whose install folder contains it ([`Targets::attribute`]; the most
//! specific folder wins when install folders nest). A game whose install folder is too generic
//! to use (a drive root, `D:\Games`, Downloads) but that is started by an `.exe` is matched by
//! that exact program instead (`Targets::owner`; the Windows folder, store client folders and
//! emulator folders are still refused). With `detectExternalLaunches` on, any
//! installed game is detected however it was started; with it off, only games launched from
//! GameLobbies ([`Tracker::watch`]) are tracked, and the process list isn't read at all while
//! nothing is launching or running. With it on, the process list is read while the library has
//! install folders or ROM games, something is tracked, or suggestions are on.
//!
//! False positives are avoided by:
//! - [`PathGuard`]: install folders that are drive roots, generic container folders
//!   (`Program Files`, `steamapps\common`, `Games`, ...), system/user folders (or their
//!   parents), or a store client's own folder are never used.
//! - [`is_helper_executable`]: crash handlers, uninstallers, installers, redistributables and
//!   anti-cheat setup programs never count as the game running.
//! - GameLobbies's own executable is ignored.
//! - A matched process only counts while it owns a play window
//!   (`platform::is_play_window`: visible, not DWM-cloaked, not a tool window, an owner-less
//!   or app window with a real size; minimized counts). Windows are enumerated at most once per
//!   poll, and only when some process matches a game, an emulator runs or suggestions are on;
//!   window titles are read for emulator processes only. Services and wallpaper renderers never
//!   count.
//! - [`Policy`] (from the settings at every poll): excluded games, and detected games while
//!   `detectExternalLaunches` is off, are closed on the next poll and never picked up.
//!
//! Sessions are driven by the pure state machine [`Sessions`] (clock injected, unit-tested)
//! that turns each poll into [`Effect`]s written by [`apply`]:
//! - A session is stored once it reaches [`MIN_SESSION_SECONDS`] (shorter ones are dropped
//!   entirely); after that its length and the game's playtime are saved on every poll, so a
//!   crash loses at most one interval. `endedAt` stays empty while it runs.
//! - When the process has been gone for [`EXIT_GRACE_MS`] the session is closed at the last
//!   time it was seen. A gap longer than that (e.g. the PC slept) also splits the session.
//! - A GameLobbies launch waits in the `launching` state for up to [`START_TIMEOUT_MS`].
//!
//! Locking: the session state (`Tracker::sessions`) may be held while taking the database
//! lock, never the other way round. The install-folder snapshot (`Tracker::targets`), the ROM
//! index (`Tracker::roms`), the emulator watcher (`Tracker::emulators`) and the launched
//! processes (`Tracker::watched`) are leaf locks. No lock is held across an `.await`.
//!
//! Emulator games: a ROM route's install folder is its ROM folder and the emulator is shared
//! by many games, so ROM routes are never detection targets, and neither is anything inside
//! an emulator library root or an emulator's folder. Instead, [`crate::emulator_watch`] names
//! the library ROM game a running emulator has loaded (from the files it has open, its command
//! line, RetroArch's content history and its window title; see that module), and the poll
//! merges the answers into the same `seen` map, so sessions, exclusions, the grace period and
//! saving work as for PC games:
//! - With `detectExternalLaunches` on, an emulator the user opened (a profile's executable or a
//!   known emulator, owning a play window) is tracked as a `detected` session of the game it
//!   runs, and only while a game is identified in it.
//! - [`Tracker::watch_rom_process`] follows the emulator process GameLobbies started for a ROM
//!   route (by process id and executable path, no window needed). Until a game is identified in it, it counts for the
//!   launched game until it exits, as it always did; once one is, the identification decides,
//!   so switching game inside the emulator moves the session. With detection off, a different
//!   game identified there ends the launched game's session but is not tracked itself.
//! - The ROM index is rebuilt in the background after a library change ([`refresh`]; only when
//!   ROM routes, emulator profiles or emulator roots changed), so a slow share never delays a
//!   poll; the previous index stays in use meanwhile. Emulators are only looked at while the
//!   library has ROM games. The same refresh reads the programs the library's `.lnk` launch
//!   targets start (COM, on a thread of its own, cached by size and write time), so a game added
//!   from a shortcut with arguments owns its program (`Targets::build_with`).
//!
//! Programs that are not in the library: with `tracking`, `detectExternalLaunches` and
//! `suggestUnknownGames` on, the same poll feeds `unknown_games` (candidates from the process
//! and window lists, a pure state machine for what to ask about). The poll is also the ONE place
//! that credits time played before such a program was added: entries whose program a library
//! target owns are claimed and settled per game ([`settle_claims`]): their runs are merged, time
//! already stored or tracked is cut away, the rest is written as finished detected sessions, and
//! a run that goes on in this very poll is seeded into [Sessions] (`Sessions::seed`). `Tracker::unknown` is a leaf lock like
//! `targets`: it is never held across another lock or an `.await`, and the poll takes it in
//! short sections between the session and database locks. Event `unknown-games:changed`
//! carries the whole list when it, a `running` flag or a full minute changes.
//!
//! Events: `tracking:changed` (payload `RunningGame[]`) whenever the running set or a state
//! changes, and at least every [`HEARTBEAT_MS`] while something runs; `library:changed` when
//! stored playtime changes (first save, each full minute, session end).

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
/// How long a game's process may be missing before its session is closed.
pub const EXIT_GRACE_MS: i64 = 30_000;
pub const START_TIMEOUT_MS: i64 = 10 * 60_000;
/// Sessions shorter than this are not stored and add no playtime.
pub const MIN_SESSION_SECONDS: i64 = 10;
pub const HEARTBEAT_MS: i64 = 60_000;

// ---------------------------------------------------------------------------
// Paths (pure)

/// Lower-case absolute path with `\` separators, no `\\?\` prefix, no `.`/`..`/empty
/// segments and no trailing separator (a drive root keeps it: `c:\`). Trailing dots and
/// spaces are dropped from segments, as Windows does. `None` for relative paths.
pub fn normalize_path(raw: &str) -> Option<String> {
    let mut path = raw.trim().replace('/', "\\");
    if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        path = format!(r"\\{rest}");
    } else if let Some(rest) = path.strip_prefix(r"\\?\") {
        path = rest.to_string();
    }
    let path = path.to_lowercase();
    let (root, rest, min_segments) = if let Some(rest) = path.strip_prefix(r"\\") {
        // \\server\share is the root of a UNC path.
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

/// True when normalized `path` is `folder` or inside it.
pub fn is_within(folder: &str, path: &str) -> bool {
    path == folder
        || (path.len() > folder.len()
            && path.starts_with(folder)
            && (folder.ends_with('\\') || path.as_bytes()[folder.len()] == b'\\'))
}

/// Folder segments below the root (`c:\a\b` → 2; `\\server\share\a` → 1).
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

/// Folder names that hold many games (or programs) and are never one game's install folder.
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
];

/// A store client's folder. Only its game library subfolders (absolute, normalized) may hold
/// install folders; anything else inside it is the client itself.
#[derive(Clone, Debug, Default)]
pub struct Launcher {
    pub folder: String,
    pub libraries: Vec<String>,
}

/// Decides which install folders are specific enough to attribute processes to.
#[derive(Clone, Debug, Default)]
pub struct PathGuard {
    /// System and user folders: never an install folder, nor a parent of one of them.
    pub system: Vec<String>,
    /// Trees no game is installed in (the Windows folder).
    pub forbidden: Vec<String>,
    pub launchers: Vec<Launcher>,
    /// GameLobbies's own executable.
    pub self_exe: Option<String>,
}

impl PathGuard {
    /// Builds the guard from the environment and the Steam library list. Called once.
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
        // Steam client and library folders (D:\SteamLibrary etc.): only steamapps\common.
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

    /// Whether a normalized install folder may be used to attribute processes.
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
                return false; // The client folder itself, or a folder containing it.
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

    /// True for a path inside a store client's own folder (not in one of its game libraries).
    pub fn in_client_folder(&self, path: &str) -> bool {
        self.launchers.iter().any(|l| {
            is_within(&l.folder, path) && !l.libraries.iter().any(|lib| is_within(lib, path))
        })
    }

    /// True for a path inside one of a store client's game library folders.
    pub fn in_store_library(&self, path: &str) -> bool {
        self.launchers
            .iter()
            .any(|l| l.libraries.iter().any(|lib| is_within(lib, path)))
    }

    /// Whether one executable (normalized) may be matched exactly as a game's program even
    /// though its folder is too generic to use: not in the Windows folder, not in a store
    /// client's own folder.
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

/// Executable name fragments of helpers that run beside (or instead of) a game.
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

/// Folder names that only hold installers and redistributables.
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

/// True for a normalized executable path that is a crash handler, uninstaller, installer,
/// redistributable or anti-cheat helper rather than the game itself.
pub fn is_helper_executable(exe: &str) -> bool {
    let name = file_name(exe);
    let stem = name.strip_suffix(".exe").unwrap_or(name);
    if HELPER_NAME_PARTS.iter().any(|part| stem.contains(part)) || stem.starts_with("vc_") {
        return true;
    }
    let mut folders = exe.split('\\').rev().skip(1);
    folders.any(|folder| HELPER_FOLDERS.contains(&folder))
}

/// Normalized install folders of the library, most specific first.
#[derive(Debug, Default)]
pub struct Targets {
    /// (folder + `\`, game id), longest folder first.
    entries: Vec<(String, String)>,
    /// Normalized executable → game id, for installed non-ROM routes whose install folder is
    /// unusable (a drive root, `D:\Games`, Downloads, ...) but whose launch target is an `.exe`:
    /// only that exact program counts. Wins over a folder match.
    exact: HashMap<String, String>,
    /// Emulator and library-root folders (normalized), as given to [`Targets::build`].
    excluded: Vec<String>,
    /// Normalized executables of the configured emulator profiles.
    emulator_exes: HashSet<String>,
    /// The programs the library's installed PC routes start (normalized `.exe` launch targets,
    /// and the programs their shortcuts point at): a program noticed before it was added is
    /// credited even without a game signal when it is exactly one of these.
    programs: HashSet<String>,
}

/// A shortcut's program that may own a game's processes: a real program outside the Windows
/// folder and store clients, not a runtime, browser, chat, store client or other well-known
/// non-game program (those would claim every use of that program for one game).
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
    /// [`Targets::build_with`] without shortcut targets (tests).
    #[cfg(test)]
    pub fn build(games: &[Game], guard: &PathGuard, excluded: &[String]) -> Self {
        Self::build_with(games, guard, excluded, &HashMap::new())
    }

    /// Uses every installed route's install folder that the guard allows. ROM routes (and
    /// any route with an emulator) are skipped, as are folders that are inside, equal to or
    /// contain one of `excluded` (emulator roots and emulator folders, normalized). A route
    /// with no usable folder (or one that overlaps an emulator folder) is matched by its exact
    /// program instead: its `.exe` launch target, or for a `.lnk` launch target the program
    /// `shortcuts` (normalized `.lnk` → normalized target, read off the async threads) says it
    /// starts, when that is a plausible game program. Never a program in a folder the guard
    /// forbids, a store client's folder or an excluded emulator folder, and never an emulator.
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

    /// True for exactly a program the library's PC routes start (see `programs`).
    pub fn is_program(&self, exe: &str) -> bool {
        self.programs.contains(exe)
    }

    /// Adds the configured emulator programs (normalized), which the unknown-game detection
    /// must never suggest.
    pub fn with_emulator_exes(mut self, exes: impl IntoIterator<Item = String>) -> Self {
        self.emulator_exes = exes.into_iter().collect();
        self
    }

    /// True for a program that is an emulator: a configured emulator profile's executable,
    /// anything inside an emulator or emulator-root folder, or a known emulator's file name
    /// (an ambiguous one, `catalog::AMBIGUOUS_EXECUTABLES`, only in those places).
    pub fn is_emulator(&self, exe: &str) -> bool {
        self.emulator_exes.contains(exe)
            || catalog::match_distinctive_executable(file_name(exe)).is_some()
            || self.excluded.iter().any(|e| is_within(e, exe))
    }

    /// The library game whose target owns the executable (normalized): an exact program match,
    /// else the most specific install folder.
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

    /// Running processes that belong to a library game: (game id, process). Helpers and Game
    /// Lobby itself are skipped; nested install folders go to the most specific one.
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

    /// Maps each game being played to its executable: a candidate process counts only when it
    /// owns a play window (`with_window` holds those process ids; see
    /// `platform::is_play_window`). Background services and tray helpers never count.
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

// ---------------------------------------------------------------------------
// Sessions (pure state machine; `now` is injected)

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// Started from GameLobbies.
    Launch,
    /// Found running (started from a store client, a shortcut, ...).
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

/// One tracked game, as sent to the renderer (`tracking:changed`, `tracking_status`).
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RunningGame {
    pub game_id: String,
    pub state: RunState,
    /// Launch request time while launching; session start while running.
    pub started_at: i64,
    pub session_seconds: i64,
    pub source: Source,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exe: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// A GameLobbies launch was first seen running: set `lastPlayed`.
    MarkPlayed { game_id: String, at: i64 },
    /// Store the session so far (inserting it when `session_id` is `None`) and add `credit`
    /// seconds to the game's playtime.
    Save {
        game_id: String,
        session_id: Option<i64>,
        started_at: i64,
        seconds: i64,
        credit: i64,
        source: Source,
    },
    /// The session ended.
    Close {
        session_id: i64,
        ended_at: i64,
        seconds: i64,
    },
}

#[derive(Debug, Default)]
pub struct Tick {
    pub effects: Vec<Effect>,
    /// The running set, a state or a minute count changed: emit `tracking:changed`.
    pub running_changed: bool,
    /// Stored playtime changed: emit `library:changed`.
    pub library_changed: bool,
    /// Games whose played session (one that was stored) ended because the game stopped, not
    /// because tracking was turned off or the game was merged: Steam's achievement progress
    /// may have changed (chievements::after_sessions).
    pub ended: Vec<String>,
}

#[derive(Debug, Clone)]
struct Run {
    started_at: i64,
    last_seen_at: i64,
    exe: String,
    session_id: Option<i64>,
    /// Session seconds already added to the game's playtime.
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

/// What may be tracked, from the settings at each poll.
#[derive(Debug, Clone, Default)]
pub struct Policy {
    /// `detectExternalLaunches`.
    pub detect_external: bool,
    /// `trackingExcludedGameIds`.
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

/// Tracked games keyed by game id.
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

    /// When the tracked run of a game started: `None` when the game isn't tracked or is still
    /// launching (no run yet).
    pub fn run_start(&self, game_id: &str) -> Option<i64> {
        self.entries
            .get(game_id)
            .and_then(|e| e.run.as_ref())
            .map(|r| r.started_at)
    }

    /// A GameLobbies launch: wait for the game's process. No-op if it is already tracked.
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

    /// A game that was added to the library while it was already running (suggested by
    /// `unknown_games`): starts a detected session whose run began at `started_at`, so the
    /// next tick stores its full length. Does nothing (false) when the game is tracked already
    /// or the policy does not allow it.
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

    /// Advances every tracked game given the games being played now (game id → executable).
    /// Games the policy no longer allows (excluded, or detected while detection is off) are
    /// closed first, keeping the time already saved. With `policy.detect_external`, games
    /// seen running that aren't tracked yet are picked up.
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
                    // Gone longer than the grace period (or the PC slept): a new session.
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

    /// Tracking was turned off: close every session and forget all games.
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

    /// Records the id of a session stored by [`apply`].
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

    /// The game was removed (its sessions are already deleted).
    pub fn forget(&mut self, game_id: &str) {
        if self.entries.remove(game_id).is_some() {
            self.pending_change = true;
        }
    }

    /// `source_id` was merged into `target_id` (sessions already moved). The source's run
    /// continues as the target's unless the target is tracked too; then it is closed.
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

    /// Playtime was reset (all sessions deleted): running games start a fresh session now.
    pub fn reset(&mut self, now: i64) {
        for entry in self.entries.values_mut() {
            if let Some(run) = entry.run.as_mut() {
                *run = Run::new(now, &run.exe.clone());
                self.pending_change = true;
            }
        }
    }

    /// What the renderer sees.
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

/// Writes a tick's effects. Failures are logged; tracking carries on.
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

// ---------------------------------------------------------------------------
// The monitor

/// A process GameLobbies started for a game: an emulator for a ROM route, or a custom
/// launcher's or launch type's program for a PC game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchedProcess {
    pub pid: u32,
    /// Normalized executable path; guards against process id reuse.
    pub exe: String,
    /// Started for a ROM route, so the process is an emulator. Only these are ever inspected
    /// by `emulator_watch`; a PC game's program (perhaps under anti-cheat) never is.
    pub rom: bool,
}

/// Games whose launched process is running now: matched by process id and executable.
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
    /// Emulator processes started by GameLobbies, by game id (a leaf lock).
    watched: Mutex<HashMap<String, WatchedProcess>>,
    targets: Mutex<Arc<Targets>>,
    /// False when the library changed since `targets` was built.
    targets_current: AtomicBool,
    /// Programs that look like games but are not in the library (a leaf lock).
    unknown: Mutex<UnknownGames>,
    /// The library's ROM games by the files an emulator opens for them (a leaf lock). Replaced
    /// by the background refresh; the poll uses whatever is there.
    roms: Mutex<Arc<RomIndex>>,
    /// False when the library changed since the last background refresh started.
    refresh_current: AtomicBool,
    /// A background refresh is running.
    refreshing: AtomicBool,
    /// What the background refresh keeps between runs (a leaf lock).
    refresh_cache: Mutex<RefreshCache>,
    /// Normalized `.lnk` launch target → the program it starts (normalized), read off the async
    /// threads by the background refresh (a leaf lock).
    shortcut_targets: Mutex<Arc<HashMap<String, String>>>,
    /// What each emulator process has loaded (a leaf lock).
    emulators: Mutex<emulator_watch::Watcher>,
    /// An emulator inspection is running; a stuck one keeps the next from starting.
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

    /// The programs that may be games (a leaf lock: never held while taking another lock or
    /// across an .await).
    pub fn unknown(&self) -> MutexGuard<'_, UnknownGames> {
        self.unknown
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The session state. May be held while locking the database, never the reverse.
    pub fn sessions(&self) -> MutexGuard<'_, Sessions> {
        self.sessions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn guard(&self) -> &PathGuard {
        self.guard.get_or_init(PathGuard::from_environment)
    }

    /// Runs a poll now instead of waiting for the next interval.
    pub fn wake(&self) {
        self.wake.notify_one();
    }

    /// Games were added, removed or edited: rebuild the install folders on the next poll.
    pub fn library_changed(&self) {
        self.targets_current.store(false, Ordering::SeqCst);
        self.refresh_current.store(false, Ordering::SeqCst);
        self.wake();
    }

    fn emulators(&self) -> MutexGuard<'_, emulator_watch::Watcher> {
        self.emulators.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// The ROM index in use (empty until the first background refresh finished).
    fn current_roms(&self) -> Arc<RomIndex> {
        self.roms.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    fn shortcut_targets(&self) -> Arc<HashMap<String, String>> {
        self.shortcut_targets
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// Starts the background refresh when the library changed since the last one and none is
    /// running. The poll never waits for it: the old ROM index and shortcut targets stay in use
    /// until it replaces them (and wakes the monitor).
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

    /// The install folders, rebuilt from the database only when the library changed.
    /// Locks the database briefly; must not be called while holding it.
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

    /// A game was launched from GameLobbies. Returns false when it can't be tracked (tracking
    /// off, the game excluded, or no usable install folder); the caller then just marks it
    /// played.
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

    /// An emulator GameLobbies started for `game_id` (process `pid`, executable `exe`).
    /// Returns false when it can't be tracked (tracking off, the game excluded); the caller
    /// then just marks it played. The session ends when that process exits, or follows the game
    /// `emulator_watch` identifies in it once it identifies one.
    pub fn watch_process(&self, game_id: &str, pid: u32, exe: &str, settings: &Settings) -> bool {
        self.watch_launched(game_id, pid, exe, settings, false)
    }

    /// [`Tracker::watch_process`] for the emulator started for a ROM route: `emulator_watch`
    /// may look at this process to tell which game it runs.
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

/// Starts the monitor. Called once at app setup.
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

/// The programs of this poll that may be games nobody told GameLobbies about (see
/// `unknown_games`). `None` when a background task failed: the poll is skipped.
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
                    // Refused when a dismissal or an unignore changed the list after the
                    // generation was taken: this poll uses what it read, the next reads again.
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
        // Engine files and the version resource are read once per program, off the async
        // threads and with no lock held.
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

/// What the background refresh keeps between runs.
#[derive(Debug, Default)]
struct RefreshCache {
    /// `emulator_watch::fingerprint` of the last ROM index built.
    fingerprint: Option<u64>,
    sheets: emulator_watch::SheetCache,
    /// Normalized `.lnk` → (its size and write time when read, the program it starts).
    shortcuts: HashMap<String, ShortcutRead>,
}

type ShortcutRead = (Option<(u64, i64)>, Option<String>);

/// Size and last write time of a file (ms), to tell whether it changed.
fn file_stamp(path: &str) -> Option<(u64, i64)> {
    let meta = std::fs::metadata(path).ok()?;
    let written = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    Some((meta.len(), i64::try_from(written.as_millis()).ok()?))
}

/// The programs `links` (normalized `.lnk` paths) start, read through the shell link COM object
/// only for shortcuts that are new or changed since `known`. Blocking (COM): run it on a thread
/// of its own.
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

/// The `.lnk` launch targets of the library's installed PC routes, normalized.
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

/// The background refresh after a library change: the programs the library's shortcuts start,
/// and the ROM index (rebuilt only when ROM routes, emulator profiles or emulator roots changed,
/// reading only sheets that changed). The database is locked briefly; the slow parts run off
/// the async threads with no lock held. Returns whether anything the poll uses changed.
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
                // The install folders are rebuilt with them at the next poll.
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

/// The ROM games the emulator processes of this poll have loaded. The watcher lock is taken
/// twice, briefly, never across the inspection's `.await`.
async fn emulator_games(
    tracker: &Tracker,
    roms: &RomIndex,
    emulators: &[EmuProcess],
    windows: &[crate::platform::WindowEntry],
) -> emulator_watch::Output {
    // Also forgets the processes that exited.
    let requests = tracker.emulators().requests(emulators, roms);
    let inspected = emulator_watch::inspect(requests, tracker.inspecting.clone()).await;
    let pids: HashSet<u32> = emulators.iter().map(EmuProcess::pid).collect();
    let titles = emulator_watch::window_titles(windows, &pids);
    tracker
        .emulators()
        .observe(emulators, inspected.as_ref(), &titles, roms)
}

/// What [settle_claims] did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Settled {
    /// Entries to forget: credited, or deliberately not credited (an excluded game).
    pub claimed: Vec<String>,
    /// Stored playtime changed.
    pub credited: bool,
}

/// Writes the time played before programs were added (see unknown_games). Claims are settled per
/// game, because several programs of one folder (a launcher and its game) can be claimed by the
/// same game at once and their runs overlap:
/// - all runs of the game's claims are merged into one timeline, and every part that overlaps a
///   session already stored for the game, or the run the tracker follows now, is cut away
///   ([`unknown_games::credit_runs`], one transaction per game), so nothing is counted twice;
/// - when the game is running in this poll (`seen`, the poll's game id → executable) and isn't
///   tracked yet, the part of its current run after the stored time starts a session backdated
///   to that point ([`Sessions::seed`]); everything else is written as finished sessions.
///   A program that has just quit (still inside its grace period, not in `seen`) is NOT seeded:
///   that run would never be seen again and its time would be lost; it is written as a finished
///   run ending when it was last seen.
///
/// An excluded game is claimed without crediting. When the database write fails, none of the
/// game's entries are claimed, so the next poll tries again.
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
        // The merged run holding the latest current span is the one that goes on.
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
        // A run the tracker already follows owns its time from its start on.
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
    // Suggesting programs that are not in the library needs tracking and external detection too.
    let suggest = tracking && policy.detect_external && settings.suggest_unknown_games;
    let mut targets: Option<Arc<Targets>> = None;
    let mut sightings: Vec<unknown_games::Sighting> = Vec::new();
    let seen = if !tracking || (!policy.detect_external && tracker.sessions().is_empty()) {
        HashMap::new()
    } else {
        let found = tracker.targets(&state.db);
        targets = Some(found.clone());
        // Emulators are looked at only when the library has ROM games: launched ones always,
        // the others with external detection on. The index is rebuilt in the background.
        tracker.refresh_library(app);
        let roms = tracker.current_roms();
        let external_emulators = policy.detect_external && !roms.is_empty();
        if found.is_empty() && tracker.sessions().is_empty() && !suggest && !external_emulators {
            HashMap::new()
        } else {
            let mut processes = match tauri::async_runtime::spawn_blocking(running_processes).await
            {
                Ok(Ok(processes)) => processes,
                // Skip this poll rather than treat every game as stopped.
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
            // Windows are enumerated once per poll, and only when some process could belong to
            // a game, an emulator runs, or suggestions look for new ones. Titles are read for
            // the emulators' windows only.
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
            // The ROM game each emulator has loaded (see `emulator_watch`).
            let identified = emulator_games(tracker, &roms, &emulators, &windows).await;
            // Launched emulators count by process, without a window check, until a game is
            // identified in them.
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
    // The unanswered programs: updated with this poll's sightings (or forgotten when the
    // suggestions are off), then those that a library game owns now are claimed below. The
    // lock is a leaf and is released before any other lock is taken.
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
        // The one place time before a program was added is credited (`unknown_games`): the
        // finished runs become sessions, a run that goes on starts a session at its start.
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
        // A watched process whose game is no longer tracked is forgotten.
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
    // A finished session may have unlocked achievements: refresh them in the background (never
    // waits for Steam here).
    if !tick.ended.is_empty() {
        crate::achievements::after_sessions(app, tick.ended);
    }
}
/// Ends every tracked play session now, keeping the time saved up to the last poll, as when
/// tracking is turned off. Called before an update installer closes the app so no session is
/// left open. Games still running are picked up again as new sessions by the next poll.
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
mod tests {
    use super::*;
    use crate::types::GameRoute;

    fn n(path: &str) -> String {
        normalize_path(path).unwrap()
    }

    fn guard() -> PathGuard {
        PathGuard {
            system: [
                r"C:\Windows",
                r"C:\Program Files",
                r"C:\Program Files (x86)",
                r"C:\ProgramData",
                r"C:\Users\me",
                r"C:\Users\me\AppData\Local",
                r"C:\Users\me\AppData\Roaming",
                r"C:\Users\me\AppData\Local\Programs",
            ]
            .map(n)
            .to_vec(),
            forbidden: vec![n(r"C:\Windows")],
            launchers: vec![
                launcher(r"C:\Program Files (x86)\Steam", &["steamapps\\common"]),
                launcher(r"D:\SteamLibrary", &["steamapps\\common"]),
                launcher(r"C:\Program Files (x86)\Epic Games\Launcher", &[]),
                launcher(r"C:\Program Files (x86)\GOG Galaxy", &["games"]),
                launcher(r"C:\Program Files\Electronic Arts\EA Desktop", &[]),
                launcher(
                    r"C:\Program Files (x86)\Ubisoft\Ubisoft Game Launcher",
                    &["games"],
                ),
                launcher(r"C:\Program Files (x86)\Battle.net", &[]),
            ],
            self_exe: Some(n(r"C:\Users\me\AppData\Local\GameLobbies\GameLobbies.exe")),
        }
    }

    #[test]
    fn normalizes_windows_paths() {
        assert_eq!(n(r"C:\Games\Foo\"), r"c:\games\foo");
        assert_eq!(n("c:/Games//Foo/./bin/../x.EXE"), r"c:\games\foo\x.exe");
        assert_eq!(n(r"\\?\C:\Games\Foo"), r"c:\games\foo");
        assert_eq!(n(r"\\?\UNC\nas\share\Games\Foo"), r"\\nas\share\games\foo");
        assert_eq!(n(r"C:\"), r"c:\");
        assert_eq!(n(r"C:\.."), r"c:\");
        assert_eq!(n(r"C:\Games\Foo. \x"), r"c:\games\foo\x");
        assert_eq!(normalize_path(r"Games\Foo"), None);
        assert_eq!(normalize_path("C:"), None);
        assert_eq!(normalize_path(r"\\nas"), None);
        assert_eq!(normalize_path(""), None);
        assert!(is_within(r"c:\games\foo", r"c:\games\foo\x.exe"));
        assert!(is_within(r"c:\", r"c:\games"));
        assert!(!is_within(r"c:\games\foo", r"c:\games\foobar\x.exe"));
        assert!(!is_within(r"c:\games\foo\x", r"c:\games\foo"));
    }

    #[test]
    fn rejects_roots_generic_system_and_launcher_folders() {
        let g = guard();
        for bad in [
            r"C:\",
            r"D:\",
            r"\\nas\share",
            r"C:\Program Files",
            r"C:\Program Files (x86)",
            r"C:\Users",
            r"C:\Users\me",
            r"C:\Users\me\AppData\Local",
            r"C:\Users\me\AppData\Local\Programs",
            r"C:\Windows",
            r"C:\Windows\System32\SomeTool",
            r"C:\Program Files (x86)\Steam",
            r"C:\Program Files (x86)\Steam\steamapps",
            r"C:\Program Files (x86)\Steam\steamapps\common",
            r"C:\Program Files (x86)\Steam\bin",
            r"D:\SteamLibrary",
            r"D:\SteamLibrary\steamapps\common",
            r"E:\SteamLibrary\steamapps\common",
            r"C:\Program Files (x86)\Epic Games",
            r"C:\Program Files (x86)\Epic Games\Launcher",
            r"C:\Program Files (x86)\Epic Games\Launcher\Portal\Binaries",
            r"C:\Program Files (x86)\GOG Galaxy",
            r"C:\Program Files (x86)\GOG Galaxy\Games",
            r"C:\Program Files\Electronic Arts\EA Desktop",
            r"C:\Program Files\Electronic Arts",
            r"C:\Program Files (x86)\Ubisoft\Ubisoft Game Launcher",
            r"C:\Program Files (x86)\Ubisoft\Ubisoft Game Launcher\games",
            r"C:\Program Files (x86)\Battle.net",
            r"D:\Games",
            r"D:\XboxGames",
            r"C:\GOG Games",
        ] {
            assert!(!g.allows_install_path(&n(bad)), "{bad} should be rejected");
        }
        for good in [
            r"C:\Program Files (x86)\Steam\steamapps\common\Portal 2",
            r"D:\SteamLibrary\steamapps\common\Hades",
            r"C:\Program Files\Epic Games\Fortnite",
            r"C:\Program Files (x86)\GOG Galaxy\Games\Witcher 3",
            r"C:\GOG Games\Cyberpunk 2077",
            r"C:\Program Files (x86)\Ubisoft\Ubisoft Game Launcher\games\Anno 1800",
            r"C:\Program Files (x86)\Overwatch",
            r"C:\Program Files\EA Games\Battlefield 2042",
            r"D:\Cyberpunk 2077",
            r"C:\XboxGames\Halo Infinite\Content",
            r"C:\Users\me\AppData\Roaming\itch\apps\celeste",
        ] {
            assert!(g.allows_install_path(&n(good)), "{good} should be allowed");
        }
    }

    #[test]
    fn helper_executables_are_ignored() {
        for helper in [
            r"c:\games\foo\unitycrashhandler64.exe",
            r"c:\games\foo\unins000.exe",
            r"c:\games\foo\uninstall.exe",
            r"c:\games\foo\setup.exe",
            r"c:\games\foo\installer.exe",
            r"c:\games\foo\vc_redist.x64.exe",
            r"c:\games\foo\_commonredist\vcredist\2019\vc_redist.x64.exe",
            r"c:\games\foo\_commonredist\directx\jun2010\dxsetup.exe",
            r"c:\games\foo\easyanticheat\easyanticheat_eos_setup.exe",
            r"c:\games\foo\battleye\beservice_x64.exe",
            r"c:\games\foo\engine\binaries\win64\crashreportclient.exe",
            r"c:\games\foo\crashpad_handler.exe",
            r"c:\games\foo\ue4prereqsetup_x64.exe",
            r"c:\games\foo\__installer\touchup.exe",
        ] {
            assert!(is_helper_executable(helper), "{helper} is a helper");
        }
        for game in [
            r"c:\games\foo\foo.exe",
            r"c:\games\foo\bin\x64\game.exe",
            r"c:\games\foo\start_protected_game.exe",
            r"c:\games\foo\launcher.exe",
        ] {
            assert!(!is_helper_executable(game), "{game} is a game");
        }
    }

    fn game(id: &str, paths: &[&str]) -> Game {
        Game {
            id: id.into(),
            title: id.into(),
            store: "Custom".into(),
            routes: paths
                .iter()
                .map(|p| GameRoute {
                    source_id: "custom".into(),
                    store: "Custom".into(),
                    launch_target: "x".into(),
                    install_path: Some(p.to_string()),
                    installed: Some(true),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn attributes_processes_to_the_most_specific_install_folder() {
        let g = guard();
        let mut uninstalled = game("old", &[r"E:\Old Game"]);
        uninstalled.routes[0].installed = Some(false);
        let targets = Targets::build(
            &[
                game("outer", &[r"D:\Games\Collection"]),
                game("inner", &[r"D:\Games\Collection\Episode 2\"]),
                game(
                    "generic",
                    &[r"C:\Program Files (x86)\Steam\steamapps\common"],
                ),
                game("root", &[r"D:\"]),
                game("lobby", &[r"C:\Users\me\AppData\Local\GameLobbies"]),
                uninstalled,
            ],
            &g,
            &[],
        );
        assert!(targets.has_game("outer") && targets.has_game("inner"));
        assert!(!targets.has_game("generic") && !targets.has_game("root"));
        assert!(!targets.has_game("old"));
        let processes = procs(&[
            r"D:\Games\Collection\Episode 2\ep2.exe",
            r"D:\Games\Collection\launcher.exe",
            r"C:\Program Files (x86)\Steam\steamapps\common\Other\other.exe",
            r"D:\Games\CollectionX\nope.exe",
            r"C:\Users\me\AppData\Local\GameLobbies\GameLobbies.exe",
            r"D:\random.exe",
        ]);
        let found = targets.attribute(&processes, &g, &all_pids(&processes));
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(found["inner"], r"D:\Games\Collection\Episode 2\ep2.exe");
        assert_eq!(found["outer"], r"D:\Games\Collection\launcher.exe");
        // Only a helper running: not counted as the game.
        let helpers = procs(&[r"D:\Games\Collection\UnityCrashHandler64.exe"]);
        assert!(targets.candidates(&helpers, &g).is_empty());
        assert!(targets
            .attribute(&helpers, &g, &all_pids(&helpers))
            .is_empty());
        // GameLobbies's own process never counts, even inside a game's install folder.
        assert!(targets.has_game("lobby") && !found.contains_key("lobby"));
    }

    const T0: i64 = 1_700_000_000_000;

    fn on() -> Policy {
        Policy {
            detect_external: true,
            ..Default::default()
        }
    }

    fn off() -> Policy {
        Policy::default()
    }

    fn procs(paths: &[&str]) -> Vec<ProcessInfo> {
        paths
            .iter()
            .enumerate()
            .map(|(i, p)| ProcessInfo {
                path: p.to_string(),
                pid: 100 + i as u32,
            })
            .collect()
    }

    fn all_pids(processes: &[ProcessInfo]) -> HashSet<u32> {
        processes.iter().map(|p| p.pid).collect()
    }

    fn seen(ids: &[&str]) -> HashMap<String, String> {
        ids.iter()
            .map(|id| (id.to_string(), format!(r"C:\Games\{id}\{id}.exe")))
            .collect()
    }

    fn saves(tick: &Tick) -> Vec<(i64, i64, Option<i64>)> {
        tick.effects
            .iter()
            .filter_map(|e| match e {
                Effect::Save {
                    seconds,
                    credit,
                    session_id,
                    ..
                } => Some((*seconds, *credit, *session_id)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn detected_session_accumulates_and_closes_after_the_grace_period() {
        let mut s = Sessions::default();
        let t = s.tick(T0, &seen(&["a"]), &on());
        assert!(t.running_changed && t.effects.is_empty());
        let snap = s.snapshot(T0);
        assert_eq!(snap.len(), 1);
        assert_eq!(
            (snap[0].state, snap[0].source, snap[0].started_at),
            (RunState::Running, Source::Detected, T0)
        );
        assert_eq!(snap[0].exe.as_deref(), Some(r"C:\Games\a\a.exe"));
        // Under the minimum: nothing stored yet.
        assert!(s.tick(T0 + 5_000, &seen(&["a"]), &on()).effects.is_empty());
        let t = s.tick(T0 + 10_000, &seen(&["a"]), &on());
        assert_eq!(saves(&t), [(10, 10, None)]);
        assert!(t.library_changed);
        s.set_session_id("a", T0, 7);
        let t = s.tick(T0 + 15_000, &seen(&["a"]), &on());
        assert_eq!(saves(&t), [(15, 5, Some(7))]);
        assert!(!t.running_changed && !t.library_changed);
        let t = s.tick(T0 + 40_000, &seen(&["a"]), &on());
        assert_eq!(saves(&t), [(40, 25, Some(7))]);
        assert!(!t.running_changed && !t.library_changed);
        // Each full minute is announced.
        let t = s.tick(T0 + 61_000, &seen(&["a"]), &on());
        assert_eq!(saves(&t), [(61, 21, Some(7))]);
        assert!(t.running_changed && t.library_changed);
        // Gone, but within the grace period: still running, nothing saved.
        let t = s.tick(T0 + 80_000, &seen(&[]), &on());
        assert!(t.effects.is_empty() && !t.running_changed);
        assert_eq!(s.snapshot(T0 + 80_000).len(), 1);
        // Grace over: closed at the last sighting.
        let t = s.tick(T0 + 95_000, &seen(&[]), &on());
        assert_eq!(
            t.effects,
            [Effect::Close {
                session_id: 7,
                ended_at: T0 + 61_000,
                seconds: 61
            }]
        );
        assert!(t.running_changed && s.is_empty());
    }

    #[test]
    fn only_processes_with_a_play_window_count() {
        let g = guard();
        let targets = Targets::build(
            &[
                game(
                    "wallpaper",
                    &[r"M:\SteamLibrary\steamapps\common\wallpaper_engine"],
                ),
                game(
                    "service",
                    &[r"C:\Program Files\WindowsApps\OneGameLauncher_2.2.9.0_x64"],
                ),
                game("game", &[r"D:\Games\Hades"]),
            ],
            &g,
            &[],
        );
        let processes = procs(&[
            r"M:\SteamLibrary\steamapps\common\wallpaper_engine\bin\webwallpaper64.exe",
            r"C:\Program Files\WindowsApps\OneGameLauncher_2.2.9.0_x64\Service\OneGameLauncherService.exe",
            r"D:\Games\Hades\Hades.exe",
            r"D:\Games\Hades\x64\Hades.exe",
        ]);
        // All four match a game by path...
        assert_eq!(targets.candidates(&processes, &g).len(), 4);
        // ...but only the processes owning a play window count (here the second Hades exe).
        let found = targets.attribute(&processes, &g, &HashSet::from([103]));
        assert_eq!(found.len(), 1);
        assert_eq!(found["game"], r"D:\Games\Hades\x64\Hades.exe");
        assert!(targets
            .attribute(&processes, &g, &HashSet::new())
            .is_empty());
    }

    #[test]
    fn turning_detection_off_closes_detected_sessions_at_once() {
        let mut s = Sessions::default();
        s.launch("launched", T0);
        s.tick(T0, &seen(&["launched", "external"]), &on());
        s.tick(T0 + 12_000, &seen(&["launched", "external"]), &on());
        s.set_session_id("launched", T0, 1);
        s.set_session_id("external", T0, 2);
        // Next poll after the settings change: still running, but no longer allowed.
        let t = s.tick(T0 + 14_000, &seen(&["launched", "external"]), &off());
        assert!(t.running_changed && t.library_changed);
        assert!(t.effects.contains(&Effect::Close {
            session_id: 2,
            ended_at: T0 + 12_000,
            seconds: 12
        }));
        let snap = s.snapshot(T0 + 14_000);
        assert_eq!(snap.len(), 1);
        assert_eq!(
            (snap[0].game_id.as_str(), snap[0].source),
            ("launched", Source::Launch)
        );
        // Not picked up again while detection stays off.
        s.tick(T0 + 20_000, &seen(&["launched", "external"]), &off());
        assert_eq!(s.snapshot(T0 + 20_000).len(), 1);
        // Tracking off: everything closes.
        let t = s.stop_all();
        assert_eq!(
            t.effects,
            [Effect::Close {
                session_id: 1,
                ended_at: T0 + 20_000,
                seconds: 20
            }]
        );
        assert!(t.running_changed && s.is_empty());
    }

    #[test]
    fn excluded_games_are_never_tracked_and_running_ones_close() {
        let excluded = |ids: &[&str]| Policy {
            detect_external: true,
            excluded: ids.iter().map(|s| s.to_string()).collect(),
        };
        let mut s = Sessions::default();
        let t = s.tick(T0, &seen(&["a", "b"]), &excluded(&["b"]));
        assert!(t.running_changed);
        assert_eq!(s.snapshot(T0).len(), 1);
        s.tick(T0 + 10_000, &seen(&["a", "b"]), &excluded(&["b"]));
        s.set_session_id("a", T0, 5);
        // Excluding a running game closes its session on the next poll.
        let t = s.tick(T0 + 15_000, &seen(&["a", "b"]), &excluded(&["a", "b"]));
        assert_eq!(
            t.effects,
            [Effect::Close {
                session_id: 5,
                ended_at: T0 + 10_000,
                seconds: 10
            }]
        );
        assert!(s.is_empty());
        // A launch of an excluded game that slipped in is dropped too.
        s.launch("a", T0 + 16_000);
        s.tick(T0 + 20_000, &seen(&["a"]), &excluded(&["a"]));
        assert!(s.is_empty());
        let settings = Settings {
            tracking_excluded_game_ids: vec!["a".into()],
            ..Settings::default()
        };
        let policy = Policy::from_settings(&settings);
        assert!(policy.detect_external);
        assert!(!policy.allows("a", Source::Launch));
        assert!(policy.allows("b", Source::Detected));
        assert!(!Policy::default().allows("b", Source::Detected));
        assert!(Policy::default().allows("b", Source::Launch));
    }

    #[test]
    fn short_sessions_are_dropped() {
        let mut s = Sessions::default();
        s.tick(T0, &seen(&["a"]), &on());
        s.tick(T0 + 5_000, &seen(&["a"]), &on());
        assert!(s.tick(T0 + 20_000, &seen(&[]), &on()).effects.is_empty());
        let t = s.tick(T0 + 40_000, &seen(&[]), &on());
        assert!(t.effects.is_empty() && t.running_changed && !t.library_changed);
        assert!(s.is_empty());
    }

    #[test]
    fn ended_lists_games_whose_stored_session_stopped() {
        let mut s = Sessions::default();
        s.tick(T0, &seen(&["a", "b", "short"]), &on());
        s.tick(T0 + 12_000, &seen(&["a", "b"]), &on());
        s.set_session_id("a", T0, 1);
        s.set_session_id("b", T0, 2);
        // Still running, or gone inside the grace period: nothing ended.
        assert!(s
            .tick(T0 + 14_000, &seen(&["a", "b"]), &on())
            .ended
            .is_empty());
        assert!(s.tick(T0 + 20_000, &seen(&[]), &on()).ended.is_empty());
        // Only `a` comes back; `b` is closed after the grace period. `short` never stored a
        // session, so it is not listed.
        s.tick(T0 + 22_000, &seen(&["a"]), &on());
        let t = s.tick(T0 + 50_000, &seen(&["a"]), &on());
        assert_eq!(t.ended, ["b"]);
        // Switching tracking off is not the game stopping.
        let t = s.stop_all();
        assert!(!t.effects.is_empty() && t.ended.is_empty());

        // Nor is an excluded game or a merge.
        let mut s = Sessions::default();
        s.tick(T0, &seen(&["a", "c"]), &on());
        s.tick(T0 + 12_000, &seen(&["a", "c"]), &on());
        s.set_session_id("a", T0, 1);
        s.set_session_id("c", T0, 3);
        let excluded = Policy {
            detect_external: true,
            excluded: HashSet::from(["a".to_string()]),
        };
        let t = s.tick(T0 + 14_000, &seen(&["a", "c"]), &excluded);
        assert!(!t.effects.is_empty() && t.ended.is_empty());
        let mut s = Sessions::default();
        s.tick(T0, &seen(&["a", "c"]), &on());
        s.tick(T0 + 12_000, &seen(&["a", "c"]), &on());
        s.set_session_id("c", T0, 3);
        let t = s.merge("a", "c");
        assert!(!t.effects.is_empty() && t.ended.is_empty());

        // A session that stopped and started again after the grace period: the first one ended.
        let mut s = Sessions::default();
        s.tick(T0, &seen(&["a"]), &on());
        s.tick(T0 + 12_000, &seen(&["a"]), &on());
        s.set_session_id("a", T0, 1);
        let t = s.tick(T0 + 12_000 + EXIT_GRACE_MS + 1, &seen(&["a"]), &on());
        assert_eq!(t.ended, ["a"]);
    }

    #[test]
    fn a_returning_process_within_the_grace_period_continues_the_session() {
        let mut s = Sessions::default();
        s.tick(T0, &seen(&["a"]), &on());
        s.tick(T0 + 20_000, &seen(&["a"]), &on());
        s.set_session_id("a", T0, 1);
        s.tick(T0 + 40_000, &seen(&[]), &on());
        let t = s.tick(T0 + 45_000, &seen(&["a"]), &on());
        assert_eq!(saves(&t), [(45, 25, Some(1))]);
        // A gap longer than the grace period (e.g. sleep) splits the session.
        let t = s.tick(T0 + 200_000, &seen(&["a"]), &on());
        assert_eq!(
            t.effects,
            [Effect::Close {
                session_id: 1,
                ended_at: T0 + 45_000,
                seconds: 45
            }]
        );
        assert_eq!(s.snapshot(T0 + 200_000)[0].started_at, T0 + 200_000);
    }

    #[test]
    fn launches_wait_for_the_process_and_time_out() {
        let mut s = Sessions::default();
        s.launch("a", T0);
        let snap = s.snapshot(T0 + 1_000);
        assert_eq!(
            (snap[0].state, snap[0].source, snap[0].exe.clone()),
            (RunState::Launching, Source::Launch, None)
        );
        // External detection is off: other running games are ignored.
        let t = s.tick(T0 + 5_000, &seen(&["b"]), &off());
        assert!(t.running_changed, "the launch itself is announced");
        assert_eq!(s.snapshot(T0).len(), 1);
        let t = s.tick(T0 + 60_000, &seen(&["a"]), &off());
        assert_eq!(
            t.effects,
            [Effect::MarkPlayed {
                game_id: "a".into(),
                at: T0 + 60_000
            }]
        );
        assert_eq!(s.snapshot(T0 + 60_000)[0].state, RunState::Running);
        let t = s.tick(T0 + 70_000, &seen(&["a"]), &off());
        assert!(matches!(
            t.effects[0],
            Effect::Save {
                source: Source::Launch,
                ..
            }
        ));

        let mut s = Sessions::default();
        s.launch("slow", T0);
        assert!(s.tick(T0, &seen(&[]), &off()).running_changed);
        assert!(
            !s.tick(T0 + START_TIMEOUT_MS, &seen(&[]), &off())
                .running_changed
        );
        assert!(!s.is_empty());
        let t = s.tick(T0 + START_TIMEOUT_MS + 1, &seen(&[]), &off());
        assert!(t.running_changed && t.effects.is_empty() && s.is_empty());
    }

    #[test]
    fn stopping_merging_and_resetting() {
        let mut s = Sessions::default();
        s.tick(T0, &seen(&["a", "b"]), &on());
        s.tick(T0 + 10_000, &seen(&["a", "b"]), &on());
        s.set_session_id("a", T0, 1);
        s.set_session_id("b", T0, 2);
        // b merged into a while both run: b's session is closed.
        let t = s.merge("a", "b");
        assert_eq!(
            t.effects,
            [Effect::Close {
                session_id: 2,
                ended_at: T0 + 10_000,
                seconds: 10
            }]
        );
        // a merged into c (not tracked): the run continues as c's.
        assert!(s.merge("c", "a").effects.is_empty());
        let t = s.tick(T0 + 15_000, &seen(&["c"]), &on());
        assert_eq!(saves(&t), [(15, 5, Some(1))]);
        s.reset(T0 + 20_000);
        let t = s.tick(T0 + 30_000, &seen(&["c"]), &on());
        assert_eq!(saves(&t), [(10, 10, None)]);
        s.set_session_id("c", T0 + 20_000, 3);
        let t = s.stop_all();
        assert_eq!(
            t.effects,
            [Effect::Close {
                session_id: 3,
                ended_at: T0 + 30_000,
                seconds: 10
            }]
        );
        assert!(s.is_empty());
        s.launch("d", T0);
        s.forget("d");
        assert!(s.is_empty());
    }

    #[test]
    fn effects_are_written_to_the_database() {
        let db = Db::memory().unwrap();
        let conn = db.lock();
        db::save_game(
            &conn,
            &crate::types::GamePatch::from(&game("a", &[r"D:\A"])),
        )
        .unwrap();
        let mut s = Sessions::default();
        s.tick(T0, &seen(&["a", "ghost"]), &on());
        let t = s.tick(T0 + 12_000, &seen(&["a", "ghost"]), &on());
        apply(&conn, &mut s, t.effects);
        let t = s.tick(T0 + 20_000, &seen(&["a", "ghost"]), &on());
        apply(&conn, &mut s, t.effects);
        let rows = db::play_sessions(&conn, "a", 10).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            (rows[0].seconds, rows[0].ended_at, rows[0].source.as_str()),
            (20, None, "detected")
        );
        let g = db::get_game(&conn, "a").unwrap().unwrap();
        assert_eq!((g.playtime_seconds, g.last_played), (Some(20), Some(T0)));
        // A game missing from the library gets no session row.
        assert!(db::play_sessions(&conn, "ghost", 10).unwrap().is_empty());
        s.tick(T0 + 40_000, &seen(&[]), &on());
        let t = s.tick(T0 + 60_000, &seen(&[]), &on());
        apply(&conn, &mut s, t.effects);
        let rows = db::play_sessions(&conn, "a", 10).unwrap();
        assert_eq!((rows[0].seconds, rows[0].ended_at), (20, Some(T0 + 20_000)));
    }

    #[test]
    fn running_games_serialize_for_the_renderer() {
        let mut s = Sessions::default();
        s.launch("a", T0);
        s.tick(T0, &seen(&["b"]), &on());
        let json = serde_json::to_value(s.snapshot(T0 + 3_000)).unwrap();
        assert_eq!(
            json,
            serde_json::json!([
                { "gameId": "a", "state": "launching", "startedAt": T0, "sessionSeconds": 0, "source": "launch" },
                { "gameId": "b", "state": "running", "startedAt": T0, "sessionSeconds": 3, "source": "detected", "exe": r"C:\Games\b\b.exe" }
            ])
        );
    }

    #[test]
    fn rom_routes_and_emulator_folders_are_never_detection_targets() {
        let g = guard();
        let mut rom = game("rom", &[r"D:\Roms\GBA"]);
        rom.routes[0].source_id = "rom".into();
        let mut assigned = game("assigned", &[r"D:\Roms\SNES"]);
        assigned.routes[0].emulator_id = Some("emu".into());
        let targets = Targets::build(
            &[
                rom,
                assigned,
                game("inside-emu-root", &[r"E:\Emulators\Dolphin"]),
                game("emu-folder", &[r"F:\Tools\mGBA"]),
                game("pc", &[r"D:\Games\PC\Celeste"]),
            ],
            &g,
            &[n(r"E:\Emulators"), n(r"F:\Tools\mGBA")],
        );
        for id in ["rom", "assigned", "inside-emu-root", "emu-folder"] {
            assert!(!targets.has_game(id), "{id}");
        }
        assert!(targets.has_game("pc"));
        // A shared emulator running never makes ROM games look running.
        let processes = procs(&[
            r"F:\Tools\mGBA\mGBA.exe",
            r"E:\Emulators\Dolphin\Dolphin.exe",
        ]);
        assert!(targets
            .attribute(&processes, &g, &all_pids(&processes))
            .is_empty());
        // Only the process GameLobbies started (pid and exe both match) counts.
        let watched: HashMap<String, WatchedProcess> = [(
            "rom".to_string(),
            WatchedProcess {
                pid: processes[0].pid,
                exe: n(&processes[0].path),
                rom: true,
            },
        )]
        .into();
        let running = watched_running(&watched, &processes);
        assert_eq!(running.keys().collect::<Vec<_>>(), ["rom"]);
        let reused: HashMap<String, WatchedProcess> = [(
            "rom".to_string(),
            WatchedProcess {
                pid: processes[1].pid,
                exe: n(&processes[0].path),
                rom: true,
            },
        )]
        .into();
        assert!(
            watched_running(&reused, &processes).is_empty(),
            "pid reused by another exe"
        );
    }

    fn exe_game(id: &str, folder: Option<&str>, target: &str) -> Game {
        let mut g = game(id, &[]);
        g.routes = vec![GameRoute {
            source_id: "local".into(),
            store: "Custom".into(),
            launch_target: target.into(),
            install_path: folder.map(String::from),
            installed: Some(true),
            ..Default::default()
        }];
        g
    }

    #[test]
    fn a_game_in_a_generic_folder_is_matched_by_its_exact_program() {
        let g = guard();
        let targets = Targets::build(
            &[
                exe_game("games-dir", Some(r"D:\Games"), r"D:\Games\foo.exe"),
                exe_game("root", Some(r"D:\"), r"D:\bar.exe"),
                exe_game("downloads", None, r"C:\Users\me\Downloads\baz.exe"),
                exe_game("folder", Some(r"D:\Games\Qux"), r"D:\Games\Qux\qux.exe"),
                exe_game("windows", None, r"C:\Windows\System32\mspaint.exe"),
                exe_game("client", None, r"C:\Program Files (x86)\Steam\steam.exe"),
                exe_game("emu", None, r"F:\Tools\mGBA\mgba.exe"),
                exe_game("uri", Some(r"D:\Games"), "steam://rungameid/1"),
                exe_game("script", Some(r"D:\Games"), r"D:\Games\start.bat"),
            ],
            &g,
            &[n(r"F:\Tools\mGBA")],
        );
        for id in ["games-dir", "root", "downloads", "folder"] {
            assert!(targets.has_game(id), "{id}");
        }
        for id in ["windows", "client", "emu", "uri", "script"] {
            assert!(!targets.has_game(id), "{id}");
        }
        assert!(!targets.is_empty());
        assert_eq!(targets.owner(&n(r"D:\Games\foo.exe")), Some("games-dir"));
        assert_eq!(targets.owner(&n(r"D:\bar.exe")), Some("root"));
        // Only that exact program, not its neighbours; an allowed folder keeps matching its tree.
        assert_eq!(targets.owner(&n(r"D:\Games\other.exe")), None);
        assert_eq!(targets.owner(&n(r"D:\Games\Qux\bin\x.exe")), Some("folder"));
        let processes = procs(&[
            r"D:\Games\foo.exe",
            r"D:\Games\other.exe",
            r"C:\Users\me\Downloads\baz.exe",
            r"D:\Games\Qux\qux.exe",
        ]);
        let found = targets.attribute(&processes, &g, &all_pids(&processes));
        let mut ids: Vec<&str> = found.keys().map(String::as_str).collect();
        ids.sort_unstable();
        assert_eq!(ids, ["downloads", "folder", "games-dir"]);
        // A helper with the same folder never counts.
        let helper = procs(&[r"D:\Games\setup.exe"]);
        assert!(targets.candidates(&helper, &g).is_empty());
        // Only games with no targets make the set empty.
        assert!(Targets::build(&[exe_game("x", Some(r"D:\Games"), "x")], &g, &[]).is_empty());
    }

    #[test]
    fn emulators_and_store_places_are_told_apart() {
        let g = guard();
        let targets = Targets::build(&[], &g, &[n(r"E:\Emulators")])
            .with_emulator_exes([n(r"F:\Tools\MyEmu.exe")]);
        assert!(targets.is_emulator(&n(r"D:\x\Dolphin.exe")));
        assert!(targets.is_emulator(&n(r"F:\Tools\MyEmu.exe")));
        assert!(targets.is_emulator(&n(r"E:\Emulators\any\thing.exe")));
        assert!(!targets.is_emulator(&n(r"D:\Games\foo.exe")));
        assert!(g.in_client_folder(&n(r"C:\Program Files (x86)\Steam\bin\x.exe")));
        assert!(!g.in_client_folder(&n(r"C:\Program Files (x86)\Steam\steamapps\common\A\a.exe")));
        assert!(g.in_store_library(&n(r"C:\Program Files (x86)\Steam\steamapps\common\A\a.exe")));
        assert!(!g.in_store_library(&n(r"D:\Games\a.exe")));
    }

    #[test]
    fn seeding_starts_a_backdated_session_that_the_next_tick_stores() {
        let mut s = Sessions::default();
        // Not allowed: nothing is created.
        assert!(!s.seed("a", T0, T0 + 50_000, r"C:\a.exe", &off()));
        assert!(s.is_empty());
        let excluded = Policy {
            detect_external: true,
            excluded: HashSet::from(["a".to_string()]),
        };
        assert!(!s.seed("a", T0, T0 + 50_000, r"C:\a.exe", &excluded));
        assert!(s.seed("a", T0, T0 + 50_000, r"C:\a.exe", &on()));
        // Tracked already: left alone.
        assert!(!s.seed("a", T0 - 10_000, T0 + 50_000, r"C:\a.exe", &on()));
        let snap = s.snapshot(T0 + 50_000);
        assert_eq!(
            (snap[0].started_at, snap[0].session_seconds, snap[0].source),
            (T0, 50, Source::Detected)
        );
        let t = s.tick(T0 + 55_000, &seen(&["a"]), &on());
        assert_eq!(saves(&t), [(55, 55, None)]);
        assert!(t.running_changed || t.library_changed);
    }

    #[test]
    fn a_game_beside_an_emulator_folder_is_matched_by_its_exact_program() {
        // D:\Portable holds the game and an emulator's folder: the folder can't be a target, so
        // the game's own program is; an emulator program never is.
        let g = guard();
        let targets = Targets::build(
            &[
                exe_game("beside", Some(r"D:\Portable"), r"D:\Portable\game.exe"),
                exe_game(
                    "emu-named",
                    Some(r"D:\Portable"),
                    r"D:\Portable\dolphin.exe",
                ),
                exe_game("in-emu", Some(r"D:\Portable"), r"D:\Portable\Dolphin\x.exe"),
            ],
            &g,
            &[n(r"D:\Portable\Dolphin")],
        );
        assert_eq!(targets.owner(&n(r"D:\Portable\game.exe")), Some("beside"));
        assert_eq!(targets.owner(&n(r"D:\Portable\other.exe")), None);
        assert_eq!(targets.owner(&n(r"D:\Portable\dolphin.exe")), None);
        assert_eq!(targets.owner(&n(r"D:\Portable\Dolphin\x.exe")), None);
        assert!(targets.is_program(&n(r"D:\Portable\game.exe")));
    }

    #[test]
    fn a_shortcut_launch_owns_the_game_program_it_starts() {
        let g = guard();
        let shortcuts: HashMap<String, String> = [
            (r"c:\users\me\desktop\hero.lnk", r"d:\games\hero\hero.exe"),
            (
                r"c:\users\me\desktop\web.lnk",
                r"c:\program files\browser\chrome.exe",
            ),
            (r"c:\users\me\desktop\jar.lnk", r"c:\java\bin\javaw.exe"),
            (
                r"c:\users\me\desktop\sys.lnk",
                r"c:\windows\system32\cmd.exe",
            ),
            (r"c:\users\me\desktop\store.lnk", r"c:\apps\steam.exe"),
        ]
        .into_iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
        let lnk =
            |id: &str, name: &str| exe_game(id, None, &format!(r"C:\Users\me\Desktop\{name}"));
        let games = [
            lnk("hero", "Hero.lnk"),
            lnk("web", "Web.lnk"),
            lnk("jar", "Jar.lnk"),
            lnk("sys", "Sys.lnk"),
            lnk("store", "Store.lnk"),
            lnk("unread", "Unread.lnk"),
        ];
        let targets = Targets::build_with(&games, &g, &[], &shortcuts);
        assert_eq!(targets.owner(&n(r"D:\Games\Hero\Hero.exe")), Some("hero"));
        assert!(targets.is_program(&n(r"D:\Games\Hero\Hero.exe")));
        for exe in [
            r"C:\Program Files\Browser\chrome.exe",
            r"C:\Java\bin\javaw.exe",
            r"C:\Windows\System32\cmd.exe",
            r"C:\Apps\steam.exe",
        ] {
            assert_eq!(targets.owner(&n(exe)), None, "{exe}");
        }
        // Without the shortcut read yet, nothing is owned (the next refresh adds it).
        assert!(Targets::build(&games, &g, &[]).is_empty());
    }

    #[test]
    fn ambiguous_emulator_names_are_emulators_only_in_emulator_places() {
        let g = guard();
        let targets = Targets::build(&[], &g, &[n(r"E:\Emulators")])
            .with_emulator_exes([n(r"F:\Switch\eden.exe")]);
        assert!(!targets.is_emulator(&n(r"D:\Games\Eden\eden.exe")));
        assert!(!targets.is_emulator(&n(r"D:\Games\Fusion\Fusion.exe")));
        assert!(targets.is_emulator(&n(r"E:\Emulators\Eden\eden.exe")));
        assert!(targets.is_emulator(&n(r"F:\Switch\eden.exe")));
        assert!(targets.is_emulator(&n(r"D:\x\Dolphin.exe")));
        // So a game called Eden is a game: it can own its program.
        let targets = Targets::build(
            &[exe_game("eden", Some(r"D:\Games"), r"D:\Games\eden.exe")],
            &g,
            &[],
        );
        assert_eq!(targets.owner(&n(r"D:\Games\eden.exe")), Some("eden"));
    }
}
