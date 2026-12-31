// PC games that are not in the library yet: noticing them, offering to add them and counting the
// time already played. Fed by the tracker's poll; `candidates` and `Unknown` are pure (clock
// injected) and everything is in memory only.
// The renderer names an entry only by its random id: it is shown the program path but never sends
// one back, so it can't make GameLobbies add or start another program; adding needs a native
// confirmation. Adding only writes the game; crediting has ONE path, the tracker's poll
// (`settle_claims`), so no second of play is credited twice.

use crate::tracker::{is_helper_executable, is_within, normalize_path, PathGuard, Targets};
use crate::tracker::{EXIT_GRACE_MS, MIN_SESSION_SECONDS};
use crate::{db, platform::ProcessInfo, platform::WindowEntry};
use anyhow::Result;
use rusqlite::{params, Connection};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

pub const STRONG_READY_MS: i64 = 60_000;
pub const WEAK_READY_MS: i64 = 3 * 60_000;
pub const MAX_ENTRIES: usize = 100;
pub const MAX_SPANS: usize = 100;
const MAX_FACTS: usize = 512;

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Program,
    Store,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UnknownGame {
    pub id: String,
    pub title: String,
    pub exe: String,
    pub kind: Kind,
    pub running: bool,
    pub started_at: i64,
    pub seconds: i64,
}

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
    "socialclubhelper",
    "hyp",
    "wgc",
    "humble app",
    "igclient",
    "gamejoltclient",
    "legacy games launcher",
    "bfgclient",
    "oculusclient",
    "crosvm",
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

pub(crate) fn is_runtime_stem(stem: &str) -> bool {
    let numbered = |name: &str| {
        stem.strip_prefix(name).is_some_and(|rest| {
            !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit() || c == '.')
        })
    };
    RUNTIME_STEMS.contains(&stem) || numbered("python") || numbered("pythonw")
}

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

pub fn is_chromium_class(class: &str) -> bool {
    let lower = class.to_lowercase();
    lower.starts_with("chrome_widgetwin")
        || lower.starts_with("chrome_renderwidgethosthwnd")
        || lower.starts_with("cefbrowser")
        || lower == "mozillawindowclass"
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PidSignals {
    pub engine_class: bool,
    pub fullscreen_foreground: bool,
}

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

pub struct Env<'a> {
    pub guard: &'a PathGuard,
    pub targets: &'a Targets,
    pub ignored: &'a HashSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub key: String,
    pub exe: String,
    pub kind: Kind,
    pub strong_location: bool,
    pub strong_class: bool,
    pub weak: bool,
}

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

pub fn tidy_title(raw: &str) -> String {
    let mut title = raw.trim().to_string();
    loop {
        let lower = title.to_lowercase();
        let Some(suffix) = TITLE_SUFFIXES.iter().find(|s| lower.ends_with(**s)) else {
            break;
        };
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

pub fn read_facts(exe: &str) -> Facts {
    let path = Path::new(exe);
    Facts {
        engine_files: engine_evidence(path, |p| p.exists()),
        title: tidy_title(&crate::localscan::title_from_executable(path)),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sighting {
    pub key: String,
    pub exe: String,
    pub title: String,
    pub kind: Kind,
    pub strong: bool,
    pub weak: bool,
}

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
    signaled: bool,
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

#[derive(Clone, Debug, PartialEq)]
pub struct Claim {
    pub id: String,
    pub game_id: String,
    pub exe: String,
    pub past: Vec<Span>,
    pub current: Option<Span>,
}

#[derive(Debug, Default)]
pub struct Unknown {
    entries: Vec<Entry>,
    facts: HashMap<String, Facts>,
    ignored: Option<Arc<HashSet<String>>>,
    ignored_generation: u64,
    announced: Vec<(String, bool, i64)>,
}

impl Unknown {
    pub fn ignored(&self) -> Option<Arc<HashSet<String>>> {
        self.ignored.clone()
    }

    pub fn ignored_generation(&self) -> u64 {
        self.ignored_generation
    }

    pub fn set_ignored(&mut self, generation: u64, keys: HashSet<String>) -> bool {
        if generation != self.ignored_generation {
            return false;
        }
        self.ignored = Some(Arc::new(keys));
        true
    }

    pub fn forget_ignored(&mut self) {
        self.ignored = None;
        self.ignored_generation += 1;
    }

    pub fn add_ignored(&mut self, keys: impl IntoIterator<Item = String>) {
        self.ignored_generation += 1;
        if let Some(loaded) = self.ignored.as_deref() {
            let mut set = loaded.clone();
            set.extend(keys);
            self.ignored = Some(Arc::new(set));
        }
    }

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

    pub fn tick(&mut self, now: i64, sightings: &[Sighting]) {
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
    pub fn clear(&mut self) -> bool {
        let listed = self.entries.iter().any(|e| e.ready);
        self.entries.clear();
        self.facts.clear();
        listed
    }

    pub fn list(&self) -> Vec<UnknownGame> {
        let mut ready: Vec<&Entry> = self.entries.iter().filter(|e| e.ready).collect();
        ready.sort_by(|a, b| {
            a.first_seen
                .cmp(&b.first_seen)
                .then_with(|| a.id.cmp(&b.id))
        });
        ready.into_iter().map(Entry::view).collect()
    }

    pub fn get(&self, id: &str) -> Option<UnknownGame> {
        self.entries
            .iter()
            .find(|e| e.ready && e.id == id)
            .map(Entry::view)
    }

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

    pub fn remove_claimed(&mut self, ids: &[String]) {
        self.entries.retain(|e| !ids.contains(&e.id));
    }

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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Credited {
    pub stored: bool,
    pub seed_from: Option<i64>,
}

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
#[path = "unknown_games.tests.rs"]
mod tests;
