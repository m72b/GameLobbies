//! PC games that are not in the library yet: noticing them, offering to add them and counting
//! the time already played.
//!
//! The tracker's poll ([`crate::tracker`]) already reads the running processes and the windows
//! once per interval. With `tracking`, `detectExternalLaunches` and `suggestUnknownGames` on, the
//! same data is used to find programs that look like a game but belong to no library game:
//!
//! 1. [`candidates`] (pure) keeps the processes that own a play window and are not excluded:
//!    GameLobbies itself, helpers, anything in the Windows folder or a store client's own
//!    folder, emulators, programs a library game already owns, programs the user said are not
//!    games, shared runtimes (`java`, `python`, ...) and well-known non-games (browsers, chat,
//!    media players, editors, ...; see [`non_game_group`]).
//! 2. Each candidate gets a signal. **Strong**: a game engine's window class, engine files
//!    beside the program ([`engine_evidence`], read once per program), or a store library
//!    folder. **Weak**: the foreground window fills its whole monitor without a title bar and is
//!    not an overlay ([`window_signals`]); a maximized window keeps its caption, so it never
//!    counts.
//! 3. [`Unknown`] (pure, the clock is injected) turns the sightings into entries. An entry is
//!    *ready* to be asked about after [`STRONG_READY_MS`] of strong signal or [`WEAK_READY_MS`]
//!    of accumulated weak signal. A gap longer than [`EXIT_GRACE_MS`] (the game quit, or the PC
//!    slept) ends a run: its span moves to the entry's `past` list and a later start begins a new
//!    span. A ready entry stays listed after its program quits (`running = false`) so the user
//!    can answer afterwards; an entry that never got ready is dropped once its program is gone.
//!    Everything is in memory only, and the number of entries and spans is bounded.
//!
//! Adding a program (`unknown_game_commands`) only writes the game; it never writes sessions.
//! Crediting has ONE path, [`crate::tracker`]'s poll: every entry whose program is now owned by
//! a library target (added from here, or found by a scan) is *claimed* ([`Unknown::claims`]).
//! Claims are settled per game (`tracker::settle_claims`), since a launcher and the game it starts
//! can both be claimed by one game: their runs are merged ([`merge_spans`]), every part already
//! stored as a session of the game or followed by the tracker is cut away ([`subtract_spans`]),
//! and the rest becomes finished `detected` sessions plus playtime in one transaction per game
//! ([`credit_runs`]). Only when the game is running in that same poll does the part of its
//! current run after the stored time become the session in progress (`Sessions::seed`), so the
//! next save stores its full length; a run whose program just quit is written as finished,
//! ending when it was last seen. A failed write keeps the entries for the next poll; no second of
//! play is ever credited twice.
//!
//! The renderer names an entry only by its random id: it is shown the program path, but never
//! sends one back, so it can't make GameLobbies add or start any other program. Adding needs the
//! user's confirmation in a native dialog.

use crate::tracker::{is_helper_executable, is_within, normalize_path, PathGuard, Targets};
use crate::tracker::{EXIT_GRACE_MS, MIN_SESSION_SECONDS};
use crate::{db, platform::ProcessInfo, platform::WindowEntry};
use anyhow::Result;
use rusqlite::{params, Connection};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

/// Strong signal needed before a program is offered.
pub const STRONG_READY_MS: i64 = 60_000;
/// Accumulated weak signal (a borderless full-screen foreground window) needed instead.
pub const WEAK_READY_MS: i64 = 3 * 60_000;
/// Programs remembered at once.
pub const MAX_ENTRIES: usize = 100;
/// Past runs remembered per program (the oldest are dropped).
pub const MAX_SPANS: usize = 100;
/// Programs whose files and title were read (cleared when full).
const MAX_FACTS: usize = 512;

// ---------------------------------------------------------------------------
// What the renderer sees

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A program anywhere on the disk: it can be added as a Custom game.
    Program,
    /// Installed by a store (a store library folder, `WindowsApps`, `XboxGames`): the store's own
    /// entry is the right one, so it is not added as a Custom game; a library scan finds it.
    Store,
}

/// One program waiting for an answer. `id` is random and says nothing about the path.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UnknownGame {
    pub id: String,
    pub title: String,
    pub exe: String,
    pub kind: Kind,
    pub running: bool,
    /// When the program was first seen (ms).
    pub started_at: i64,
    /// Time noticed so far, earlier runs included.
    pub seconds: i64,
}

// ---------------------------------------------------------------------------
// Exclusions (pure)

/// Runtimes that cannot be started alone as a game: the game is a script or a package they run.
const RUNTIME_STEMS: &[&str] = &[
    "java", "javaw", "javaws", "python", "pythonw", "node", "nodejs", "electron", "wscript",
    "cscript", "mshta", "dotnet", "rundll32", "regsvr32", "msiexec", "mono", "love", "nw", "nwjs",
    "wine", "wine64",
];

const BROWSERS: &[&str] = &[
    "chrome",
    "msedge",
    "msedgewebview2",
    "firefox",
    "brave",
    "opera",
    "vivaldi",
    "iexplore",
    "chromium",
    "thorium",
    "waterfox",
    "librewolf",
    "tor",
    "safari",
    "yandex",
    "maxthon",
    "arc",
    "floorp",
    "zen",
    "webview2",
    "cefclient",
];

const CHAT: &[&str] = &[
    "discord",
    "discordptb",
    "discordcanary",
    "slack",
    "teams",
    "msteams",
    "ms-teams",
    "zoom",
    "skype",
    "telegram",
    "whatsapp",
    "signal",
    "element",
    "webex",
    "ciscocollabhost",
    "lync",
    "viber",
    "wechat",
    "qq",
    "outlook",
    "olk",
    "thunderbird",
    "ts3client",
    "teamspeak",
    "mumble",
    "guilded",
    "revolt",
    "mattermost",
    "rocketchat",
    "kakaotalk",
    "dingtalk",
    "feishu",
    "lark",
    "gotomeeting",
    "bluejeans",
    "chime",
];

const MEDIA: &[&str] = &[
    "vlc",
    "mpc-hc",
    "mpc-be",
    "potplayer",
    "potplayermini",
    "wmplayer",
    "spotify",
    "itunes",
    "applemusic",
    "foobar2000",
    "musicbee",
    "winamp",
    "aimp",
    "mpv",
    "kodi",
    "plex",
    "plexamp",
    "jellyfin",
    "video.ui",
    "music.ui",
    "mediaplayer",
    "netflix",
    "disneyplus",
    "tidal",
    "deezer",
    "audacity",
    "smplayer",
    "mplayer",
    "gomplayer",
    "kmplayer",
    "bsplayer",
    "stremio",
];

const RECORDING: &[&str] = &[
    "obs",
    "streamlabs",
    "streamlabs desktop",
    "streamlabs obs",
    "medal",
    "nvidia share",
    "nvcontainer",
    "nvsphelper",
    "nvidia overlay",
    "geforcenow",
    "amdow",
    "radeonsoftware",
    "cncmd",
    "bandicam",
    "bdcam",
    "fraps",
    "xsplit",
    "xsplit.core",
    "xsplit.gamecaster",
    "overwolf",
    "overwolfbrowser",
    "overwolfhelper",
    "overwolfupdater",
    "gamebar",
    "gamebarftserver",
    "gamebarpresencewriter",
    "msiafterburner",
    "rtss",
    "rtsshooksloader",
    "hwinfo",
    "cpuz",
    "gpuz",
    "wallpaper32",
    "wallpaper64",
    "wallpaperservice",
    "lively",
    "rainmeter",
    "streamdeck",
    "voicemeeter",
    "voicemeeterpro",
    "icue",
    "lghub",
    "synapse3",
    "razercentral",
];

const OFFICE: &[&str] = &[
    "winword",
    "excel",
    "powerpnt",
    "onenote",
    "msaccess",
    "mspub",
    "visio",
    "acrobat",
    "acrord32",
    "acrord",
    "foxitreader",
    "foxitpdfreader",
    "sumatrapdf",
    "notepad",
    "notepad++",
    "mspaint",
    "paintdotnet",
    "i_view",
    "xnview",
    "imageglass",
    "photoshop",
    "illustrator",
    "inkscape",
    "krita",
    "lightroom",
    "soffice",
    "soffice.bin",
    "swriter",
    "scalc",
    "simpress",
    "wps",
    "wpsoffice",
    "et",
    "wpp",
    "calibre",
    "ebook-viewer",
    "evernote",
    "obsidian",
    "notion",
    "typora",
    "joplin",
    "calc",
    "calculator",
    "snippingtool",
    "screenclippinghost",
    "photos",
    "aseprite",
    "darktable",
    "rawtherapee",
    "digikam",
    "honeyview",
    "qimgv",
];

const EDITORS: &[&str] = &[
    "code",
    "code - insiders",
    "cursor",
    "devenv",
    "rider",
    "idea",
    "pycharm",
    "webstorm",
    "clion",
    "goland",
    "phpstorm",
    "datagrip",
    "rubymine",
    "appcode",
    "studio",
    "sublime_text",
    "atom",
    "vim",
    "gvim",
    "nvim-qt",
    "emacs",
    "eclipse",
    "netbeans",
    "zed",
    "windsurf",
    "windowsterminal",
    "wt",
    "cmd",
    "powershell",
    "pwsh",
    "conhost",
    "openconsole",
    "mintty",
    "alacritty",
    "wezterm-gui",
    "hyper",
    "tabby",
    "putty",
    "kitty",
    "mobaxterm",
    "git-bash",
    "bash",
    "wsl",
    "wslhost",
    "sourcetree",
    "githubdesktop",
    "gitkraken",
    "postman",
    "insomnia",
    "dbeaver",
    "heidisql",
    "ssms",
    "docker desktop",
    "winmerge",
    "windbg",
    "x64dbg",
    "x32dbg",
    "ida",
    "dnspy",
    "ilspy",
    "processhacker",
    "procexp",
    "procmon",
    "wireshark",
    "fiddler",
    "charles",
];

/// Name prefixes of programs with many variants (`UnrealEditor-Win64-DebugGame`, `godot_v4...`).
const CREATIVE_PREFIXES: &[&str] = &[
    "unrealeditor",
    "ue4editor",
    "ue5editor",
    "godot",
    "gimp",
    "affinity",
    "houdini",
    "adobe ",
    "ableton",
    "vegas",
    "marmoset",
    "ultimaker-cura",
    "prusaslicer",
    "bambu-studio",
    "cheatengine",
];

const CREATIVE: &[&str] = &[
    "unity",
    "unity hub",
    "unityhub",
    "blender",
    "blender-launcher",
    "maya",
    "3dsmax",
    "cinema 4d",
    "c4d",
    "zbrush",
    "gamemaker",
    "gamemakerstudio",
    "construct",
    "spine",
    "tiled",
    "ldtk",
    "reaper",
    "resolve",
    "afterfx",
    "kdenlive",
    "handbrake",
    "shotcut",
    "openshot",
    "lmms",
    "fusion360",
    "acad",
    "sketchup",
    "sldworks",
    "freecad",
    "meshlab",
    "openscad",
];

const REMOTE: &[&str] = &[
    "mstsc",
    "msra",
    "anydesk",
    "parsec",
    "parsecd",
    "moonlight",
    "steamlink",
    "rustdesk",
    "vmplayer",
    "vmconnect",
    "vmmem",
    "vboxsvc",
    "rdcman",
    "sunshine",
    "scrcpy",
    "vysor",
    "apowermirror",
    "airserver",
    "letsview",
    "droidcam",
    "bluestacks",
    "bluestacksx",
    "hd-player",
    "dnplayer",
    "ldplayer",
    "noxplayer",
    "nox",
    "memu",
    "memuplay",
    "msiappplayer",
    "wsaclient",
];

const REMOTE_PREFIXES: &[&str] = &["teamviewer", "vmware", "virtualbox", "qemu-system"];

const STORES: &[&str] = &[
    "steam",
    "steamwebhelper",
    "steamservice",
    "steamclient",
    "gamingapp",
    "xboxpcapp",
    "xboxapp",
    "gamingservices",
    "gamingservicesnet",
    "epicgameslauncher",
    "epicwebhelper",
    "galaxyclient",
    "galaxyclient helper",
    "origin",
    "originwebhelperservice",
    "eadesktop",
    "eabackgroundservice",
    "ealauncher",
    "upc",
    "ubisoftconnect",
    "ubisoftgamelauncher",
    "ubisoftextension",
    "battle.net",
    "battlenet",
    "blizzard",
    "bethesda.net_launcher",
    "rockstarservice",
    "playnite",
    "playnite.desktopapp",
    "playnite.fullscreenapp",
    "itch",
    "amazon games",
    "heroic",
    "legendary",
    "riotclientservices",
    "riotclientux",
    "riotclientuxrender",
    "leagueclient",
    "leagueclientux",
    "leagueclientuxrender",
    "wegame",
    "garena",
    "launchbox",
    "bigbox",
    "gog galaxy",
    "nexonlauncher",
    "paradoxlauncher",
    "paradox launcher",
    "twitch",
    "curseforge",
    "modrinth",
    "thunderstore",
    "r2modman",
    "vortex",
    "modorganizer",
    "gamelobbies",
    "gamelobby",
    "game-lobby",
];

/// The stem without a trailing architecture marker (`obs64` → `obs`, `rider64` → `rider`).
fn trim_arch(stem: &str) -> &str {
    for suffix in ["_x64", "-x64", "_x86", "-x86", "64", "32"] {
        if let Some(rest) = stem.strip_suffix(suffix) {
            if !rest.is_empty() {
                return rest;
            }
        }
    }
    stem
}

/// The runtime a stem names: `python3.11`, `java`, `javaw`, ...
pub(crate) fn is_runtime_stem(stem: &str) -> bool {
    let numbered = |name: &str| {
        stem.strip_prefix(name).is_some_and(|rest| {
            !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit() || c == '.')
        })
    };
    RUNTIME_STEMS.contains(&stem) || numbered("python") || numbered("pythonw")
}

/// The group of well-known non-game programs a lower-case executable stem belongs to.
pub fn non_game_group(stem: &str) -> Option<&'static str> {
    let trimmed = trim_arch(stem);
    let listed = |list: &[&str]| list.contains(&stem) || list.contains(&trimmed);
    let prefixed = |list: &[&str]| list.iter().any(|p| stem.starts_with(p));
    Some(if listed(BROWSERS) {
        "browser"
    } else if listed(CHAT) {
        "chat"
    } else if listed(MEDIA) {
        "media"
    } else if listed(RECORDING) {
        "recording"
    } else if listed(OFFICE) {
        "office"
    } else if listed(EDITORS) {
        "editor"
    } else if listed(CREATIVE) || prefixed(CREATIVE_PREFIXES) {
        "creative"
    } else if listed(REMOTE) || prefixed(REMOTE_PREFIXES) {
        "remote"
    } else if listed(STORES) {
        "store client"
    } else {
        return None;
    })
}

/// A Microsoft or Windows system package inside `WindowsApps` (Calculator, Photos, the Xbox
/// app...), which has no game in it. Xbox games are `Microsoft.<digits>...`, so those stay.
fn is_system_package(exe: &str) -> bool {
    let mut segments = exe.split('\\');
    if !segments.any(|s| s == "windowsapps") {
        return false;
    }
    let Some(package) = segments.next() else {
        return false;
    };
    package.starts_with("windows.")
        || package.starts_with("microsoftwindows.")
        || package
            .strip_prefix("microsoft.")
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_alphabetic()))
}

fn has_segment(path: &str, name: &str) -> bool {
    path.split('\\').any(|s| s == name)
}

fn file_stem(exe: &str) -> &str {
    let name = exe.rsplit('\\').next().unwrap_or(exe);
    name.strip_suffix(".exe").unwrap_or(name)
}

// ---------------------------------------------------------------------------
// Window signals (pure)

/// Window classes that name a game engine. Each is the class the engine's own window code
/// registers; `glfw` is matched as a prefix (`GLFW30`, `GLFW31`).
const ENGINE_CLASSES: &[&str] = &[
    "unitywndclass",
    "unrealwindow",
    "valve001",
    "sdl_app",
    "yygamemakeryy",
    "engine",
    "cryengine",
    "lwjgl",
    "sfml_window",
];

pub fn is_engine_class(class: &str) -> bool {
    let lower = class.to_lowercase();
    ENGINE_CLASSES.contains(&lower.as_str()) || lower.starts_with("glfw")
}

/// Browser and web-view windows (Electron apps and browsers are full screen without a title bar
/// too, and are never a game by that alone).
pub fn is_chromium_class(class: &str) -> bool {
    let lower = class.to_lowercase();
    lower.starts_with("chrome_widgetwin")
        || lower.starts_with("chrome_renderwidgethosthwnd")
        || lower.starts_with("cefbrowser")
        || lower == "mozillawindowclass"
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PidSignals {
    /// A play window with a game engine's class.
    pub engine_class: bool,
    /// The foreground play window fills its monitor, has no caption, is no overlay and is no
    /// browser window.
    pub fullscreen_foreground: bool,
}

/// The window signals of every process that owns a play window.
pub fn window_signals(windows: &[WindowEntry]) -> HashMap<u32, PidSignals> {
    let mut signals: HashMap<u32, PidSignals> = HashMap::new();
    for w in windows
        .iter()
        .filter(|w| crate::platform::is_play_window(&w.info))
    {
        let entry = signals.entry(w.info.pid).or_default();
        entry.engine_class |= is_engine_class(&w.class);
        entry.fullscreen_foreground |= w.info.foreground
            && w.info.covers_monitor
            && !w.info.captioned
            && !w.info.overlay
            && !w.info.minimized
            && !is_chromium_class(&w.class);
    }
    signals
}

// ---------------------------------------------------------------------------
// Candidates (pure)

pub struct Env<'a> {
    pub guard: &'a PathGuard,
    pub targets: &'a Targets,
    /// Normalized executables the user said are not games.
    pub ignored: &'a HashSet<String>,
}

/// A process that may be a game nobody told GameLobbies about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    /// Normalized executable.
    pub key: String,
    /// As reported by Windows.
    pub exe: String,
    pub kind: Kind,
    /// Strong by where it is (a store library folder).
    pub strong_location: bool,
    pub strong_class: bool,
    pub weak: bool,
}

/// Where a program that passed every exclusion lies: its kind and whether the place alone is a
/// strong signal. `None` when the program is excluded.
pub fn classify(exe: &str, env: &Env) -> Option<(Kind, bool)> {
    if !exe.ends_with(".exe")
        || env.guard.is_self(exe)
        || is_helper_executable(exe)
        || env.guard.forbidden.iter().any(|f| is_within(f, exe))
        || env.guard.in_client_folder(exe)
        || env.targets.is_emulator(exe)
        || env.targets.owner(exe).is_some()
        || env.ignored.contains(exe)
        || is_system_package(exe)
    {
        return None;
    }
    let stem = file_stem(exe);
    if is_runtime_stem(stem) || non_game_group(stem).is_some() {
        return None;
    }
    let library = env.guard.in_store_library(exe);
    let xbox = has_segment(exe, "xboxgames");
    let kind = if library || xbox || has_segment(exe, "windowsapps") {
        Kind::Store
    } else {
        Kind::Program
    };
    Some((kind, library || xbox))
}

/// The candidates among `processes`, given every window of this poll: one per executable.
pub fn candidates(processes: &[ProcessInfo], windows: &[WindowEntry], env: &Env) -> Vec<Candidate> {
    let signals = window_signals(windows);
    let mut found: Vec<Candidate> = Vec::new();
    for process in processes {
        let Some(signal) = signals.get(&process.pid) else {
            continue;
        };
        let Some(key) = normalize_path(&process.path) else {
            continue;
        };
        if let Some(existing) = found.iter_mut().find(|c| c.key == key) {
            existing.strong_class |= signal.engine_class;
            existing.weak |= signal.fullscreen_foreground;
            continue;
        }
        let Some((kind, strong_location)) = classify(&key, env) else {
            continue;
        };
        found.push(Candidate {
            key,
            exe: process.path.clone(),
            kind,
            strong_location,
            strong_class: signal.engine_class,
            weak: signal.fullscreen_foreground,
        });
    }
    found
}

// ---------------------------------------------------------------------------
// Facts read from the disk, once per program

/// Whether files beside the program (or its path) show a game engine: Unity (`UnityPlayer.dll`,
/// `<name>_Data`), GameMaker (`data.win`), Godot (`<name>.pck`), Steamworks
/// (`steam_api.dll`/`steam_api64.dll`), Ren'Py (a `renpy` folder) or Unreal (the program is in
/// `...\Binaries\Win64` or `...\Binaries\WinGDK`). `exists` answers for a file or folder, so
/// the test needs no disk.
pub fn engine_evidence(exe: &Path, exists: impl Fn(&Path) -> bool) -> bool {
    let lower = exe.to_string_lossy().to_lowercase().replace('/', "\\");
    if lower.contains("\\binaries\\win64\\") || lower.contains("\\binaries\\wingdk\\") {
        return true;
    }
    let (Some(dir), Some(stem)) = (exe.parent(), exe.file_stem()) else {
        return false;
    };
    let stem = stem.to_string_lossy();
    let beside = |name: &str| exists(&dir.join(name));
    beside("UnityPlayer.dll")
        || beside(&format!("{stem}_Data"))
        || beside("data.win")
        || beside(&format!("{stem}.pck"))
        || beside("steam_api.dll")
        || beside("steam_api64.dll")
        || beside("renpy")
}

/// Build-configuration suffixes that are not part of a game's name (`Foo-Win64-Shipping`).
const TITLE_SUFFIXES: &[&str] = &[
    "-win64-shipping",
    "-wingdk-shipping",
    "-win32-shipping",
    "-shipping",
    "_shipping",
    "-win64",
    "_win64",
    "-win32",
    "_win32",
    "_x64",
    "-x64",
    "_x86",
    "-x86",
    " x64",
    " x86",
];

/// A display title without build suffixes. Falls back to the input when nothing readable
/// would be left.
pub fn tidy_title(raw: &str) -> String {
    let mut title = raw.trim().to_string();
    loop {
        let lower = title.to_lowercase();
        let Some(suffix) = TITLE_SUFFIXES.iter().find(|s| lower.ends_with(**s)) else {
            break;
        };
        // ASCII suffixes: the byte length is the same in the original.
        title.truncate(title.len() - suffix.len());
        title = title.trim_end_matches([' ', '-', '_', '.']).to_string();
    }
    if title.chars().any(char::is_alphabetic) {
        title
    } else {
        raw.trim().to_string()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    pub engine_files: bool,
    pub title: String,
}

/// Reads the files and the version resource of a program. Blocking: call it off the async
/// threads and never while holding a lock.
pub fn read_facts(exe: &str) -> Facts {
    let path = Path::new(exe);
    Facts {
        engine_files: engine_evidence(path, |p| p.exists()),
        title: tidy_title(&crate::localscan::title_from_executable(path)),
    }
}

// ---------------------------------------------------------------------------
// The state machine

/// One poll's view of a program, ready for [`Unknown::tick`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sighting {
    pub key: String,
    pub exe: String,
    pub title: String,
    pub kind: Kind,
    pub strong: bool,
    pub weak: bool,
}

/// One run of a program: first and last sighting (ms).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: i64,
    pub last_seen: i64,
}

impl Span {
    pub fn seconds(&self) -> i64 {
        (self.last_seen - self.start).max(0) / 1000
    }
}

#[derive(Clone, Debug)]
struct Entry {
    id: String,
    key: String,
    exe: String,
    title: String,
    kind: Kind,
    first_seen: i64,
    strong_ms: i64,
    weak_ms: i64,
    ready: bool,
    /// Some sighting carried a strong or weak game signal (outside a dismissal).
    signaled: bool,
    /// Dismissed for now: collects no signal until the program starts again.
    dormant: bool,
    current: Option<Span>,
    past: Vec<Span>,
}

impl Entry {
    fn new(s: &Sighting, now: i64) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            key: s.key.clone(),
            exe: s.exe.clone(),
            title: s.title.clone(),
            kind: s.kind,
            first_seen: now,
            strong_ms: 0,
            weak_ms: 0,
            ready: false,
            signaled: false,
            dormant: false,
            current: None,
            past: Vec::new(),
        }
    }

    fn begin(&mut self, now: i64) {
        self.current = Some(Span {
            start: now,
            last_seen: now,
        });
        self.dormant = false;
    }

    /// Ends the current run; runs shorter than a session are forgotten.
    fn close_span(&mut self) {
        if let Some(span) = self.current.take() {
            if span.seconds() >= MIN_SESSION_SECONDS {
                self.past.push(span);
                if self.past.len() > MAX_SPANS {
                    self.past.remove(0);
                }
            }
        }
    }

    fn observe(&mut self, now: i64, s: &Sighting) {
        self.exe = s.exe.clone();
        if !self.dormant && (s.strong || s.weak) {
            self.signaled = true;
        }
        match self.current {
            Some(span) if now - span.last_seen <= EXIT_GRACE_MS => {
                let delta = (now - span.last_seen).max(0);
                if let Some(current) = self.current.as_mut() {
                    current.last_seen = span.last_seen.max(now);
                }
                if !self.dormant {
                    if s.strong {
                        self.strong_ms += delta;
                    }
                    if s.weak {
                        self.weak_ms += delta;
                    }
                }
            }
            Some(_) => {
                // Gone longer than the grace period (or the PC slept): a new run.
                self.close_span();
                self.begin(now);
            }
            None => self.begin(now),
        }
        if !self.ready
            && !self.dormant
            && (self.strong_ms >= STRONG_READY_MS || self.weak_ms >= WEAK_READY_MS)
        {
            self.ready = true;
        }
    }

    fn seconds(&self) -> i64 {
        self.past.iter().map(Span::seconds).sum::<i64>()
            + self.current.map_or(0, |span| span.seconds())
    }

    fn view(&self) -> UnknownGame {
        UnknownGame {
            id: self.id.clone(),
            title: self.title.clone(),
            exe: self.exe.clone(),
            kind: self.kind,
            running: self.current.is_some(),
            started_at: self.first_seen,
            seconds: self.seconds(),
        }
    }
}

/// An entry that a library game now owns, to be written by the tracker's poll.
#[derive(Clone, Debug, PartialEq)]
pub struct Claim {
    pub id: String,
    pub game_id: String,
    pub exe: String,
    pub past: Vec<Span>,
    /// The run that is going on now.
    pub current: Option<Span>,
}

/// What is known about the unanswered programs. A leaf lock: never held across another lock or
/// an `.await`.
#[derive(Debug, Default)]
pub struct Unknown {
    entries: Vec<Entry>,
    facts: HashMap<String, Facts>,
    /// Normalized executables on the not-a-game list; `None` until read from the database.
    ignored: Option<Arc<HashSet<String>>>,
    /// Counts every change of the stored list made through [`Unknown::add_ignored`] or
    /// [`Unknown::forget_ignored`]. A poll that read the database before such a change must not
    /// store what it read ([`Unknown::set_ignored`] refuses it).
    ignored_generation: u64,
    /// (id, running, full minutes) of the listed entries when last announced.
    announced: Vec<(String, bool, i64)>,
}

impl Unknown {
    /// The not-a-game list, if it has been loaded.
    pub fn ignored(&self) -> Option<Arc<HashSet<String>>> {
        self.ignored.clone()
    }

    /// The generation to hand back to [`Unknown::set_ignored`] after reading the database.
    pub fn ignored_generation(&self) -> u64 {
        self.ignored_generation
    }

    /// Keeps the list read from the database, unless it changed since `generation` was taken
    /// (the read may miss that change): then it stays unloaded and the next poll reads it again.
    /// Returns whether it was kept.
    pub fn set_ignored(&mut self, generation: u64, keys: HashSet<String>) -> bool {
        if generation != self.ignored_generation {
            return false;
        }
        self.ignored = Some(Arc::new(keys));
        true
    }

    /// The list changed in the database: read it again at the next poll.
    pub fn forget_ignored(&mut self) {
        self.ignored = None;
        self.ignored_generation += 1;
    }

    /// Programs just stored on the not-a-game list. When the list is loaded they are added to
    /// it; when it isn't (before the first poll, or after [`Unknown::forget_ignored`]) it stays
    /// unloaded, so the next poll reads the whole list, these included, from the database. A
    /// partial set would let the programs already on the list be asked about again.
    pub fn add_ignored(&mut self, keys: impl IntoIterator<Item = String>) {
        self.ignored_generation += 1;
        if let Some(loaded) = self.ignored.as_deref() {
            let mut set = loaded.clone();
            set.extend(keys);
            self.ignored = Some(Arc::new(set));
        }
    }

    /// Programs among `found` whose files and title were not read yet: (key, executable).
    pub fn missing_facts(&self, found: &[Candidate]) -> Vec<(String, String)> {
        found
            .iter()
            .filter(|c| !self.facts.contains_key(&c.key))
            .map(|c| (c.key.clone(), c.exe.clone()))
            .collect()
    }

    pub fn remember_facts(&mut self, read: Vec<(String, Facts)>) {
        if self.facts.len() + read.len() > MAX_FACTS {
            self.facts.clear();
        }
        self.facts.extend(read);
    }

    /// Candidates with their facts as sightings; those whose facts are unknown are left out.
    pub fn sightings(&self, found: &[Candidate]) -> Vec<Sighting> {
        found
            .iter()
            .filter_map(|c| {
                let facts = self.facts.get(&c.key)?;
                Some(Sighting {
                    key: c.key.clone(),
                    exe: c.exe.clone(),
                    title: facts.title.clone(),
                    kind: c.kind,
                    strong: c.strong_location || c.strong_class || facts.engine_files,
                    weak: c.weak,
                })
            })
            .collect()
    }

    /// Drops the oldest program that is not running to make room; false when every one runs.
    fn make_room(&mut self) -> bool {
        let oldest = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.current.is_none())
            .min_by_key(|(_, e)| e.past.last().map_or(e.first_seen, |s| s.last_seen))
            .map(|(i, _)| i);
        match oldest {
            Some(i) => {
                self.entries.remove(i);
                true
            }
            None => false,
        }
    }

    /// Advances every entry given the programs seen now.
    pub fn tick(&mut self, now: i64, sightings: &[Sighting]) {
        // Programs that are gone first, so a program that quit makes room for a new one.
        let seen: HashSet<&str> = sightings.iter().map(|s| s.key.as_str()).collect();
        for entry in self
            .entries
            .iter_mut()
            .filter(|e| !seen.contains(e.key.as_str()))
        {
            if entry
                .current
                .is_some_and(|span| now - span.last_seen > EXIT_GRACE_MS)
            {
                entry.close_span();
            }
        }
        // A program that never got ready and is gone is forgotten.
        self.entries.retain(|e| e.ready || e.current.is_some());
        for s in sightings {
            let index = match self.entries.iter().position(|e| e.key == s.key) {
                Some(i) => i,
                None => {
                    if self.entries.len() >= MAX_ENTRIES && !self.make_room() {
                        continue;
                    }
                    self.entries.push(Entry::new(s, now));
                    self.entries.len() - 1
                }
            };
            self.entries[index].observe(now, s);
        }
    }
    /// Turning the suggestions off: forget every unanswered program. True when any was listed.
    pub fn clear(&mut self) -> bool {
        let listed = self.entries.iter().any(|e| e.ready);
        self.entries.clear();
        self.facts.clear();
        listed
    }

    /// The programs ready to be asked about, oldest first.
    pub fn list(&self) -> Vec<UnknownGame> {
        let mut ready: Vec<&Entry> = self.entries.iter().filter(|e| e.ready).collect();
        ready.sort_by(|a, b| {
            a.first_seen
                .cmp(&b.first_seen)
                .then_with(|| a.id.cmp(&b.id))
        });
        ready.into_iter().map(Entry::view).collect()
    }

    /// A listed program by id: (title, executable, kind).
    pub fn get(&self, id: &str) -> Option<UnknownGame> {
        self.entries
            .iter()
            .find(|e| e.ready && e.id == id)
            .map(Entry::view)
    }

    /// The user's answer "not now" (`forever` = false): a program that is running keeps being
    /// watched but is not offered again until it is started again; one that is not running is
    /// forgotten. `forever`: forgotten at once (the caller stores it on the not-a-game list).
    /// False when `id` is not listed. Either way everything noticed so far is forgotten: a
    /// running program's current run starts again at `now`, so a later add credits only the
    /// time after the answer.
    pub fn dismiss(&mut self, id: &str, forever: bool, now: i64) -> bool {
        let Some(index) = self.entries.iter().position(|e| e.ready && e.id == id) else {
            return false;
        };
        let entry = &mut self.entries[index];
        if forever || entry.current.is_none() {
            self.entries.remove(index);
        } else {
            entry.ready = false;
            entry.dormant = true;
            entry.signaled = false;
            entry.strong_ms = 0;
            entry.weak_ms = 0;
            entry.past.clear();
            entry.current = Some(Span {
                start: now,
                last_seen: now,
            });
        }
        true
    }

    /// The entries whose program a library game owns now. `owner` maps a normalized executable
    /// to the owning game id. Only entries that showed they are being played are claimed: ready
    /// ones, ones that had a strong or weak signal, or ones whose program is exactly one a
    /// library game starts (`is_program`). Another program with a window in a broad folder that
    /// was added (a tool beside the game) is not credited.
    pub fn claims(
        &self,
        owner: impl Fn(&str) -> Option<String>,
        is_program: impl Fn(&str) -> bool,
    ) -> Vec<Claim> {
        self.entries
            .iter()
            .filter(|e| e.ready || e.signaled || is_program(&e.key))
            .filter_map(|e| {
                Some(Claim {
                    id: e.id.clone(),
                    game_id: owner(&e.key)?,
                    exe: e.exe.clone(),
                    past: e.past.clone(),
                    current: e.current,
                })
            })
            .collect()
    }

    /// Forgets claimed entries after their time was written (or deliberately not credited).
    pub fn remove_claimed(&mut self, ids: &[String]) {
        self.entries.retain(|e| !ids.contains(&e.id));
    }

    /// True when the listed programs, their running flags or their full minutes differ from the
    /// last time this returned true: `unknown-games:changed` is sent then, not at every poll.
    pub fn take_changed(&mut self) -> bool {
        let now: Vec<(String, bool, i64)> = self
            .list()
            .into_iter()
            .map(|g| (g.id, g.running, g.seconds / 60))
            .collect();
        if now == self.announced {
            return false;
        }
        self.announced = now;
        true
    }
}

// ---------------------------------------------------------------------------
// Crediting

/// The union of `spans`: overlapping or touching runs become one, sorted by start. Two programs
/// of one game (a launcher and the game it starts) seen at the same time are one run of play.
pub fn merge_spans(spans: &[Span]) -> Vec<Span> {
    let mut sorted: Vec<Span> = spans
        .iter()
        .copied()
        .filter(|s| s.last_seen >= s.start)
        .collect();
    sorted.sort_by_key(|s| (s.start, s.last_seen));
    let mut merged: Vec<Span> = Vec::with_capacity(sorted.len());
    for span in sorted {
        match merged.last_mut() {
            Some(last) if span.start <= last.last_seen => {
                last.last_seen = last.last_seen.max(span.last_seen);
            }
            _ => merged.push(span),
        }
    }
    merged
}

/// What is left of `spans` once every part that lies inside one of `blocked` is cut away (time
/// already stored or tracked for the game). A run can split in several pieces.
pub fn subtract_spans(spans: &[Span], blocked: &[Span]) -> Vec<Span> {
    let blocked = merge_spans(blocked);
    let mut left = Vec::new();
    for span in merge_spans(spans) {
        let mut start = span.start;
        for b in &blocked {
            if b.start >= span.last_seen || b.last_seen <= start {
                continue;
            }
            if b.start > start {
                left.push(Span {
                    start,
                    last_seen: b.start,
                });
            }
            start = start.max(b.last_seen);
            if start >= span.last_seen {
                break;
            }
        }
        if start < span.last_seen {
            left.push(Span {
                start,
                last_seen: span.last_seen,
            });
        }
    }
    left
}

/// The game's stored sessions that reach into `[from, to]`, as spans. A session in progress
/// counts as running until `now` (as `sessions::overlaps` does).
fn stored_spans(
    conn: &Connection,
    game_id: &str,
    from: i64,
    to: i64,
    now: i64,
) -> Result<Vec<Span>> {
    let mut stmt = conn.prepare(
        "SELECT startedAt,COALESCE(endedAt,MAX(?4,startedAt+MAX(seconds,0)*1000)) FROM play_sessions WHERE gameId=?1 AND startedAt<=?3 AND COALESCE(endedAt,MAX(?4,startedAt+MAX(seconds,0)*1000))>=?2",
    )?;
    let spans = stmt
        .query_map(params![game_id, from, to, now], |row| {
            Ok(Span {
                start: row.get(0)?,
                last_seen: row.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(spans)
}

/// What [`credit_runs`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Credited {
    /// A session was stored.
    pub stored: bool,
    /// Where the run that goes on should start its tracked session (`Sessions::seed`): the
    /// part of `live` after the last time already stored. `None` when there is no such part.
    pub seed_from: Option<i64>,
}

/// Writes runs of a game as finished `detected` sessions with their playtime, in ONE
/// transaction. Overlapping runs are merged first, and every part that overlaps a session already
/// stored for the game, or `blocked` (a run being tracked now), is cut away, so no second of play
/// is credited twice: a retried or repeated claim writes nothing new. Pieces shorter than
/// [`MIN_SESSION_SECONDS`] are dropped.
///
/// `live` is the merged run that is still going on, when the caller will seed it: its last piece
/// (the one reaching `live`'s end) is not written but returned as [`Credited::seed_from`], so
/// the tracker stores it as the session in progress. Read inside the same transaction as the
/// writes, so the answer matches what was stored.
pub fn credit_runs(
    conn: &Connection,
    game_id: &str,
    spans: &[Span],
    blocked: &[Span],
    live: Option<Span>,
    now: i64,
) -> Result<Credited> {
    let merged = merge_spans(spans);
    let (Some(first), Some(last)) = (merged.first(), merged.last()) else {
        return Ok(Credited::default());
    };
    let tx = conn.unchecked_transaction()?;
    let mut taken = stored_spans(&tx, game_id, first.start, last.last_seen, now)?;
    taken.extend_from_slice(blocked);
    let mut pieces = subtract_spans(&merged, &taken);
    let mut credited = Credited::default();
    if let Some(live) = live {
        if let Some(i) = pieces
            .iter()
            .position(|p| p.last_seen == live.last_seen && p.start >= live.start)
        {
            credited.seed_from = Some(pieces.remove(i).start);
        }
    }
    for span in pieces
        .into_iter()
        .filter(|s| s.seconds() >= MIN_SESSION_SECONDS)
    {
        let seconds = span.seconds();
        let Some(id) = crate::sessions::start_session(
            &tx,
            game_id,
            span.start,
            seconds,
            crate::tracker::Source::Detected.as_str(),
        )?
        else {
            // The game is gone from the library: nothing to credit.
            continue;
        };
        db::close_session(&tx, id, span.last_seen, seconds)?;
        db::add_tracked_playtime(&tx, game_id, seconds, span.start)?;
        credited.stored = true;
    }
    tx.commit()?;
    Ok(credited)
}

#[cfg(test)]
mod tests;
