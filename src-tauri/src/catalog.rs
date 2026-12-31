// Built-in data for local game and emulator support (pure, no I/O): systems with folder-name
// aliases and formats, known emulators with default argument templates, and title helpers.
// Aliases match case-, space- and punctuation-insensitively (`alias_key`).

use regex::Regex;
use serde::Serialize;
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct System {
    pub id: &'static str,
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub extensions: &'static [&'static str],
    #[serde(skip)]
    pub folder_formats: &'static [FolderFormat],
}

#[derive(Debug, Clone, Copy)]
pub struct FolderFormat {
    pub markers: &'static [&'static str],
    pub targets: &'static [&'static str],
}

const PS3_FOLDER: FolderFormat = FolderFormat {
    markers: &[
        "PS3_DISC.SFB",
        "PS3_GAME/PARAM.SFO",
        "PS3_GAME/USRDIR/EBOOT.BIN",
        "USRDIR/EBOOT.BIN",
    ],
    targets: &["PS3_GAME/USRDIR/EBOOT.BIN", "USRDIR/EBOOT.BIN"],
};
const PS4_FOLDER: FolderFormat = FolderFormat {
    markers: &["sce_sys/param.sfo", "eboot.bin"],
    targets: &["eboot.bin"],
};
const WIIU_FOLDER: FolderFormat = FolderFormat {
    markers: &["code/app.xml", "meta/meta.xml"],
    targets: &[],
};
const X360_FOLDER: FolderFormat = FolderFormat {
    markers: &["default.xex"],
    targets: &["default.xex"],
};

const CART_ARCHIVES: &[&str] = &[".zip", ".7z"];

macro_rules! exts {
    ($($e:literal),* $(,)?) => { &[$($e),*] };
}

pub const PC: &str = "pc";

pub static SYSTEMS: &[System] = &[
    System {
        id: "ps1",
        name: "PlayStation",
        aliases: &[
            "PS1",
            "PSX",
            "PSOne",
            "PlayStation",
            "PlayStation 1",
            "Sony 1",
            "Sony PlayStation",
            "Sony PlayStation 1",
        ],
        extensions: exts![
            ".cue", ".chd", ".pbp", ".m3u", ".ccd", ".bin", ".img", ".iso", ".ecm", ".mds"
        ],
        folder_formats: &[],
    },
    System {
        id: "ps2",
        name: "PlayStation 2",
        aliases: &["PS2", "PlayStation 2", "Sony 2", "Sony PlayStation 2"],
        extensions: exts![
            ".iso", ".chd", ".cso", ".zso", ".cue", ".bin", ".gz", ".m3u", ".mdf", ".nrg"
        ],
        folder_formats: &[],
    },
    System {
        id: "ps3",
        name: "PlayStation 3",
        aliases: &["PS3", "PlayStation 3", "Sony 3", "Sony PlayStation 3"],
        extensions: exts![".iso", ".pkg"],
        folder_formats: &[PS3_FOLDER],
    },
    System {
        id: "ps4",
        name: "PlayStation 4",
        aliases: &["PS4", "PlayStation 4", "Sony 4", "Sony PlayStation 4"],
        extensions: exts![".pkg"],
        folder_formats: &[PS4_FOLDER],
    },
    System {
        id: "psp",
        name: "PlayStation Portable",
        aliases: &[
            "PSP",
            "PlayStation Portable",
            "Sony PSP",
            "Sony PlayStation Portable",
        ],
        extensions: exts![".iso", ".cso", ".chd", ".pbp", ".elf"],
        folder_formats: &[],
    },
    System {
        id: "psvita",
        name: "PlayStation Vita",
        aliases: &[
            "PS Vita",
            "PSVita",
            "Vita",
            "PSV",
            "PlayStation Vita",
            "Sony Vita",
        ],
        extensions: exts![".vpk"],
        folder_formats: &[],
    },
    System {
        id: "gc",
        name: "GameCube",
        aliases: &["GameCube", "GC", "NGC", "Nintendo GameCube"],
        extensions: exts![".iso", ".gcm", ".rvz", ".gcz", ".ciso", ".wia", ".dol", ".elf"],
        folder_formats: &[],
    },
    System {
        id: "wii",
        name: "Wii",
        aliases: &["Wii", "Nintendo Wii"],
        extensions: exts![".iso", ".wbfs", ".rvz", ".gcz", ".ciso", ".wia", ".wad"],
        folder_formats: &[],
    },
    System {
        id: "wiiu",
        name: "Wii U",
        aliases: &["Wii U", "WiiU", "Nintendo Wii U"],
        extensions: exts![".wud", ".wux", ".wua", ".rpx"],
        folder_formats: &[WIIU_FOLDER],
    },
    System {
        id: "switch",
        name: "Nintendo Switch",
        aliases: &["Switch", "Nintendo Switch", "NS", "NSW"],
        extensions: exts![".nsp", ".xci", ".nsz", ".xcz", ".nro"],
        folder_formats: &[],
    },
    System {
        id: "n3ds",
        name: "Nintendo 3DS",
        aliases: &["3DS", "N3DS", "Nintendo 3DS", "New 3DS"],
        extensions: exts![".3ds", ".cci", ".cxi", ".cia", ".3dsx", ".zcci", ".zcxi", ".z3dsx"],
        folder_formats: &[],
    },
    System {
        id: "nds",
        name: "Nintendo DS",
        aliases: &["DS", "NDS", "Nintendo DS", "DSi", "Nintendo DSi"],
        extensions: exts![".nds", ".dsi", ".srl", ".zip", ".7z"],
        folder_formats: &[],
    },
    System {
        id: "gba",
        name: "Game Boy Advance",
        aliases: &["GBA", "Game Boy Advance", "Gameboy Advance", "Nintendo GBA"],
        extensions: exts![".gba", ".agb", ".zip", ".7z"],
        folder_formats: &[],
    },
    System {
        id: "gb",
        name: "Game Boy / Game Boy Color",
        aliases: &[
            "GB",
            "GBC",
            "Game Boy",
            "Gameboy",
            "Game Boy Color",
            "Game Boy Colour",
            "Gameboy Color",
            "Gameboy Colour",
            "GB GBC",
            "Nintendo Game Boy",
        ],
        extensions: exts![".gb", ".gbc", ".sgb", ".zip", ".7z"],
        folder_formats: &[],
    },
    System {
        id: "n64",
        name: "Nintendo 64",
        aliases: &["N64", "Nintendo 64"],
        extensions: exts![".z64", ".n64", ".v64", ".zip", ".7z"],
        folder_formats: &[],
    },
    System {
        id: "snes",
        name: "Super Nintendo",
        aliases: &[
            "SNES",
            "Super Nintendo",
            "Super NES",
            "Super Famicom",
            "SFC",
            "Super Nintendo Entertainment System",
        ],
        extensions: exts![".sfc", ".smc", ".fig", ".swc", ".bs", ".zip", ".7z"],
        folder_formats: &[],
    },
    System {
        id: "nes",
        name: "NES",
        aliases: &[
            "NES",
            "Famicom",
            "FC",
            "Nintendo Entertainment System",
            "Famicom Disk System",
            "FDS",
        ],
        extensions: exts![".nes", ".fds", ".unf", ".unif", ".zip", ".7z"],
        folder_formats: &[],
    },
    System {
        id: "genesis",
        name: "Genesis / Mega Drive",
        aliases: &[
            "Genesis",
            "Mega Drive",
            "Megadrive",
            "MD",
            "Sega Genesis",
            "Sega Mega Drive",
            "Genesis Mega Drive",
        ],
        extensions: exts![".md", ".gen", ".smd", ".bin", ".zip", ".7z"],
        folder_formats: &[],
    },
    System {
        id: "dreamcast",
        name: "Dreamcast",
        aliases: &["Dreamcast", "DC", "Sega Dreamcast"],
        extensions: exts![".gdi", ".cdi", ".chd", ".cue", ".m3u"],
        folder_formats: &[],
    },
    System {
        id: "saturn",
        name: "Saturn",
        aliases: &["Saturn", "Sega Saturn"],
        extensions: exts![".cue", ".chd", ".ccd", ".mds", ".iso", ".m3u"],
        folder_formats: &[],
    },
    System {
        id: "xbox",
        name: "Xbox",
        aliases: &["Xbox", "Original Xbox", "Microsoft Xbox", "OG Xbox"],
        extensions: exts![".iso", ".xiso"],
        folder_formats: &[],
    },
    System {
        id: "xbox360",
        name: "Xbox 360",
        aliases: &["Xbox 360", "X360", "360", "Microsoft Xbox 360"],
        extensions: exts![".iso", ".xex", ".zar"],
        folder_formats: &[X360_FOLDER],
    },
    System {
        id: "arcade",
        name: "Arcade",
        aliases: &["Arcade", "MAME", "FBNeo", "FinalBurn Neo", "FBA", "Naomi"],
        extensions: CART_ARCHIVES,
        folder_formats: &[],
    },
    System {
        id: PC,
        name: "PC (Windows)",
        aliases: &[
            "PC",
            "Windows",
            "PC Game",
            "PC Games",
            "Windows Games",
            "Win",
            "Win32",
            "Win64",
        ],
        extensions: &[],
        folder_formats: &[],
    },
];

pub fn alias_key(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

pub fn system(id: &str) -> Option<&'static System> {
    SYSTEMS.iter().find(|s| s.id == id)
}

pub fn is_system_id(id: &str) -> bool {
    system(id).is_some()
}

pub fn system_for_folder(name: &str) -> Option<&'static System> {
    let key = alias_key(name);
    if key.is_empty() {
        return None;
    }
    SYSTEMS
        .iter()
        .find(|s| s.aliases.iter().any(|alias| alias_key(alias) == key))
}

pub fn extension_of(file_name: &str) -> Option<String> {
    let (_, ext) = file_name.rsplit_once('.')?;
    (!ext.is_empty() && ext.len() <= 16).then(|| format!(".{}", ext.to_lowercase()))
}

pub fn systems_for_extension(ext: &str) -> Vec<&'static System> {
    SYSTEMS
        .iter()
        .filter(|s| s.extensions.contains(&ext))
        .collect()
}

pub const INDEX_FORMATS: &[&str] = &[".m3u", ".cue", ".gdi", ".ccd", ".mds"];

pub const IGNORED_EXTENSIONS: &[&str] = &[
    ".txt", ".nfo", ".diz", ".md", ".pdf", ".jpg", ".jpeg", ".png", ".gif", ".bmp", ".webp",
    ".sav", ".srm", ".state", ".sfv", ".md5", ".sha1", ".crc", ".xml", ".json", ".ini", ".cfg",
    ".log", ".db", ".dat", ".url", ".lnk", ".sub", ".sbi", ".mdf", ".ecm", ".bak", ".htm", ".html",
    ".dll", ".exe",
];

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KnownEmulator {
    pub id: &'static str,
    pub name: &'static str,
    pub executables: &'static [&'static str],
    pub prefixes: &'static [&'static str],
    pub systems: &'static [&'static str],
    pub default_args: &'static str,
    pub needs_configuration: bool,
    pub note: &'static str,
}

pub const RETROARCH_CORE_PLACEHOLDER: &str = "CORE_NAME";

pub const HELPER_EXE_WORDS: &[&str] = &[
    "update", "uninst", "unins", "setup", "install", "room", "cli", "cmd", "tool", "launcher",
    "helper", "crash", "debug", "server", "nogui", "headless", "manager",
];

pub const HEAVY_EMULATOR_DIRS: &[&str] = &[
    "dev_hdd0",
    "dev_hdd1",
    "dev_flash",
    "dev_flash2",
    "dev_flash3",
    "dev_usb000",
    "dev_usb",
    "dev_bdvd",
    "dev_blind",
    "shaders",
    "shader",
    "shadercache",
    "shader_cache",
    "cache",
    "caches",
    "pipelinecache",
    "cores",
    "assets",
    "system",
    "saves",
    "savestates",
    "states",
    "sstates",
    "screenshots",
    "snaps",
    "thumbnails",
    "nand",
    "sdmc",
    "user",
    "users",
    "playlists",
    "database",
    "overlays",
    "autoconfig",
    "downloads",
    "logs",
    "memcards",
    "games",
    "roms",
    "isos",
    "textures",
    "load",
    "dump",
    "dumps",
    "covers",
    "cheats",
    "gamesettings",
    "inputprofiles",
    "resources",
    "translations",
    "locale",
    "lang",
    "languages",
    "data",
    "qt",
    "plugins",
    "platforms",
    "imageformats",
    "styles",
    "iconengines",
    "__pycache__",
    "node_modules",
];

pub const SKIPPED_FILE_NAMES: &[&str] = &["desktop.ini", "thumbs.db"];

macro_rules! emu {
    ($id:literal, $name:literal, [$($exe:literal),* $(,)?], [$($prefix:literal),* $(,)?],
     [$($sys:literal),* $(,)?], $args:literal, $needs:literal, $note:literal) => {
        KnownEmulator {
            id: $id,
            name: $name,
            executables: &[$($exe),*],
            prefixes: &[$($prefix),*],
            systems: &[$($sys),*],
            default_args: $args,
            needs_configuration: $needs,
            note: $note,
        }
    };
}

pub static EMULATORS: &[KnownEmulator] = &[
    emu!("dolphin", "Dolphin", ["dolphin.exe"], [], ["gc", "wii"], "-b -e {rom}", false,
        "GameCube and Wii."),
    emu!("pcsx2", "PCSX2",
        ["pcsx2-qtx64-avx2.exe", "pcsx2-qtx64.exe", "pcsx2-qt.exe", "pcsx2.exe", "pcsx2x64.exe",
         "pcsx2x64-avx2.exe"], [],
        ["ps2"], "-batch -- {rom}", false, "PlayStation 2."),
    emu!("rpcs3", "RPCS3", ["rpcs3.exe"], [], ["ps3"], "--no-gui {rom}", false,
        "PlayStation 3. Folder games launch their EBOOT.BIN."),
    emu!("duckstation", "DuckStation",
        ["duckstation-qt-x64-releaseltcg.exe", "duckstation-qt-arm64-releaseltcg.exe",
         "duckstation-qt.exe", "duckstation.exe", "duckstation-nogui-x64-releaseltcg.exe",
         "duckstation-nogui.exe"], [],
        ["ps1"], "-batch -- {rom}", false, "PlayStation."),
    emu!("ppsspp", "PPSSPP", ["ppssppwindows64.exe", "ppssppwindows.exe", "ppssppwindowsarm64.exe"],
        [], ["psp"], "{rom}", false, "PlayStation Portable."),
    emu!("ryujinx", "Ryujinx", ["ryujinx.exe", "ryujinx.ava.exe"], [], ["switch"], "{rom}", false,
        "Nintendo Switch (Ryujinx and forks such as Ryubing)."),
    emu!("eden", "Eden", ["eden.exe"], [], ["switch"], "-g {rom}", false, "Nintendo Switch."),
    emu!("citron", "Citron", ["citron.exe"], [], ["switch"], "-g {rom}", false, "Nintendo Switch."),
    emu!("eglantine", "Eglantine", ["eglantine.exe"], [], ["switch"], "-g {rom}", false,
        "Nintendo Switch (Eden-based)."),
    emu!("lichii", "Lichii", ["lichii.exe"], [], ["switch"], "-g {rom}", false,
        "Nintendo Switch (Eden-based)."),
    emu!("orchid", "Orchid", ["orchid.exe"], [], ["switch"], "-g {rom}", false,
        "Nintendo Switch (Eden-based)."),
    emu!("selevet", "Selevet", ["selevet.exe"], [], ["switch"], "-g {rom}", false,
        "Nintendo Switch (Eden-based)."),
    emu!("sudachi", "Sudachi", ["sudachi.exe"], [], ["switch"], "-g {rom}", false,
        "Nintendo Switch."),
    emu!("suyu", "suyu", ["suyu.exe"], [], ["switch"], "-g {rom}", false, "Nintendo Switch."),
    emu!("torzu", "torzu", ["torzu.exe"], [], ["switch"], "-g {rom}", false, "Nintendo Switch."),
    emu!("yuzu", "yuzu", ["yuzu.exe"], [], ["switch"], "-g {rom}", false, "Nintendo Switch."),
    emu!("cemu", "Cemu", ["cemu.exe"], [], ["wiiu"], "-g {rom}", false, "Wii U."),
    emu!("xemu", "xemu", ["xemu.exe"], [], ["xbox"], "-dvd_path {rom}", false,
        "Original Xbox (needs its BIOS files configured in xemu)."),
    emu!("xenia-canary", "Xenia Canary", ["xenia_canary.exe"], [], ["xbox360"], "{rom}", false,
        "Xbox 360."),
    emu!("xenia", "Xenia", ["xenia.exe"], [], ["xbox360"], "{rom}", false, "Xbox 360."),
    emu!("melonds", "melonDS", ["melonds.exe"], [], ["nds"], "{rom}", false, "Nintendo DS."),
    emu!("desmume", "DeSmuME", ["desmume.exe"], ["desmume"], ["nds"], "{rom}", false,
        "Nintendo DS."),
    emu!("azahar", "Azahar", ["azahar.exe"], [], ["n3ds"], "{rom}", false, "Nintendo 3DS."),
    emu!("lime3ds", "Lime3DS", ["lime3ds.exe", "lime3ds-gui.exe", "lime3ds-qt.exe"], [], ["n3ds"],
        "{rom}", false, "Nintendo 3DS."),
    emu!("citra", "Citra", ["citra-qt.exe", "citra.exe"], [], ["n3ds"], "{rom}", false,
        "Nintendo 3DS."),
    emu!("mgba", "mGBA", ["mgba.exe"], [], ["gba", "gb"], "{rom}", false,
        "Game Boy Advance, Game Boy and Game Boy Color."),
    emu!("vbam", "VisualBoyAdvance-M", ["visualboyadvance-m.exe", "vbam.exe"], [], ["gba", "gb"],
        "{rom}", false, "Game Boy Advance, Game Boy and Game Boy Color."),
    emu!("project64", "Project64", ["project64.exe"], [], ["n64"], "{rom}", false,
        "Nintendo 64."),
    emu!("snes9x", "Snes9x", ["snes9x-x64.exe", "snes9x.exe"], [], ["snes"], "{rom}", false,
        "Super Nintendo."),
    emu!("bsnes", "bsnes", ["bsnes.exe", "bsnes_hd.exe"], [], ["snes"], "{rom}", false,
        "Super Nintendo (bsnes and bsnes-hd)."),
    emu!("mesen", "Mesen", ["mesen.exe"], [], ["nes", "snes", "gb"], "{rom}", false,
        "NES, SNES and Game Boy (Mesen 2)."),
    emu!("fceux", "FCEUX", ["fceux64.exe", "fceux.exe"], [], ["nes"], "{rom}", false, "NES."),
    emu!("kega-fusion", "Kega Fusion", ["fusion.exe"], [], ["genesis"], "{rom}", false,
        "Genesis / Mega Drive."),
    emu!("flycast", "Flycast", ["flycast.exe"], [], ["dreamcast"], "{rom}", false, "Dreamcast."),
    emu!("redream", "Redream", ["redream.exe"], [], ["dreamcast"], "{rom}", false, "Dreamcast."),
    emu!("vita3k", "Vita3K", ["vita3k.exe"], [], ["psvita"], "{rom}", false,
        "PlayStation Vita. Opening a .vpk installs it in Vita3K."),
    emu!("shadps4", "shadPS4", ["shadps4.exe"], [], ["ps4"], "-g {rom}", false,
        "PlayStation 4. Folder games launch their eboot.bin."),
    emu!("fbneo", "FinalBurn Neo", ["fbneo64.exe", "fbneo.exe"], [], ["arcade"], "{romname}", true,
        "Arcade. FinalBurn Neo starts a game by its ROM set name and looks for it in its own ROM folders: add your arcade folder in FinalBurn Neo first, then confirm the arguments here."),
    emu!("bizhawk", "BizHawk", ["emuhawk.exe"], [],
        ["nes", "snes", "gb", "gba", "n64", "nds", "genesis", "ps1", "saturn"], "{rom}", false,
        "Many systems; dedicated emulators are preferred when present."),
    emu!("mednafen", "Mednafen", ["mednafen.exe"], [],
        ["ps1", "saturn", "nes", "snes", "gba", "gb", "genesis"], "{rom}", false,
        "Many systems; dedicated emulators are preferred when present."),
    emu!("retroarch", "RetroArch", ["retroarch.exe"], [],
        ["nes", "snes", "gb", "gba", "n64", "nds", "genesis", "ps1", "psp", "saturn",
         "dreamcast", "arcade"],
        "-L cores\\CORE_NAME_libretro.dll {rom}", true,
        "Needs a core: replace CORE_NAME in the arguments (e.g. snes9x, mgba, swanstation)."),
];

pub fn match_executable(file_name: &str) -> Option<(&'static KnownEmulator, usize)> {
    let lower = file_name.to_lowercase();
    if let Some((known, index)) = EMULATORS.iter().find_map(|e| {
        e.executables
            .iter()
            .position(|x| *x == lower)
            .map(|i| (e, i))
    }) {
        return Some((known, index));
    }
    let stem = lower.strip_suffix(".exe")?;
    if HELPER_EXE_WORDS.iter().any(|w| stem.contains(w)) {
        return None;
    }
    EMULATORS
        .iter()
        .find(|e| e.prefixes.iter().any(|p| stem.starts_with(p)))
        .map(|e| (e, e.executables.len()))
}

pub const AMBIGUOUS_EXECUTABLES: &[&str] = &[
    "fusion.exe",
    "eden.exe",
    "citron.exe",
    "eglantine.exe",
    "lichii.exe",
    "orchid.exe",
    "selevet.exe",
    "sudachi.exe",
    "azahar.exe",
    "redream.exe",
];

pub fn is_ambiguous_executable(file_name: &str) -> bool {
    AMBIGUOUS_EXECUTABLES.contains(&file_name.to_lowercase().as_str())
}

pub fn match_distinctive_executable(file_name: &str) -> Option<&'static KnownEmulator> {
    (!is_ambiguous_executable(file_name))
        .then(|| emulator_for_executable(file_name))
        .flatten()
}

pub fn emulator_for_executable(file_name: &str) -> Option<&'static KnownEmulator> {
    match_executable(file_name).map(|(known, _)| known)
}

pub fn known_emulator(id: &str) -> Option<&'static KnownEmulator> {
    EMULATORS.iter().find(|e| e.id == id)
}

pub fn preference(emulator_id: &str, system_id: &str) -> Option<usize> {
    let index = EMULATORS
        .iter()
        .filter(|e| e.systems.contains(&system_id))
        .position(|e| e.id == emulator_id)?;
    Some(index + if emulator_id == "retroarch" { 100 } else { 0 })
}

static TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\s*(\([^()]*\)|\[[^\[\]]*\])").unwrap());
static DISC: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)[\(\[]\s*(?:disc|disk|cd|dvd)\s*([0-9]{1,2})(?:\s*of\s*[0-9]{1,2})?\s*[\)\]]")
        .unwrap()
});
static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());
static SWITCH_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\[([0-9a-f]{16})\]").unwrap());
static SWITCH_EXTRA_WORD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)[\(\[]\s*(?:upd|update|dlc|patch|add-?on)\b[^\)\]]*[\)\]]").unwrap()
});

pub fn clean_title(stem: &str) -> String {
    let without = TAG.replace_all(stem, "");
    let spaced = without.replace('_', " ");
    let title = SPACES.replace_all(spaced.trim(), " ").trim().to_string();
    let title = title.trim_end_matches([' ', '-', ',', '.']).to_string();
    if title.is_empty() {
        let fallback = SPACES.replace_all(stem.trim(), " ").to_string();
        if fallback.is_empty() {
            "Untitled".into()
        } else {
            fallback
        }
    } else {
        title
    }
}

pub fn title_key(title: &str) -> String {
    alias_key(&clean_title(title))
}

pub fn disc_info(stem: &str) -> Option<(u32, String)> {
    let caps = DISC.captures(stem)?;
    let number = caps[1].parse().ok()?;
    let rest = DISC.replace(stem, "");
    Some((number, SPACES.replace_all(rest.trim(), " ").to_string()))
}

pub fn switch_extra_content(stem: &str) -> bool {
    if SWITCH_EXTRA_WORD.is_match(stem) {
        return true;
    }
    SWITCH_ID
        .captures(stem)
        .is_some_and(|c| !c[1].to_lowercase().ends_with("000"))
}

#[cfg(test)]
#[path = "catalog.tests.rs"]
mod tests;
