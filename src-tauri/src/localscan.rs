// Filesystem side of library roots: folder listing and game discovery. Nothing here touches the
// database.
// Symbolic links, junctions and reparse points are never followed; Hidden/System attributes are
// ignored; a folder that can't be listed completely is recorded as unreadable so nothing under it
// is treated as gone; depth and entry caps (`ScanLimits`) mark the result `truncated`. A game's
// system comes from the nearest folder named like a catalog alias; index formats (`.m3u`, `.cue`,
// `.gdi`, `.ccd`, `.mds`) win over the files they list, with references only inside their own
// folder. A shortcut with arguments, documents or scripts is never added until the user confirmed
// exactly that target and those arguments.

use crate::catalog::{self, System, PC};
use crate::tracker::normalize_path;
use anyhow::{bail, Result};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

pub const MAX_PATH_CHARS: usize = 4_096;
const MAX_INDEX_BYTES: u64 = 1024 * 1024;
const MAX_SAMPLES: usize = 20;
pub const MAX_UNREADABLE: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanLimits {
    pub max_depth: usize,
    pub max_entries: usize,
}

impl ScanLimits {
    pub const GAMES_QUICK: Self = Self {
        max_depth: 8,
        max_entries: 250_000,
    };
    pub const GAMES_FULL: Self = Self {
        max_depth: 16,
        max_entries: 3_000_000,
    };
    pub const EMULATORS_QUICK: Self = Self {
        max_depth: 5,
        max_entries: 200_000,
    };
    pub const EMULATORS_FULL: Self = Self {
        max_depth: 8,
        max_entries: 3_000_000,
    };

    pub fn games(full: bool) -> Self {
        if full {
            Self::GAMES_FULL
        } else {
            Self::GAMES_QUICK
        }
    }

    pub fn emulators(full: bool) -> Self {
        if full {
            Self::EMULATORS_FULL
        } else {
            Self::EMULATORS_QUICK
        }
    }
}

impl Default for ScanLimits {
    fn default() -> Self {
        Self::GAMES_QUICK
    }
}

#[derive(Debug, Clone)]
pub struct Item {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
}

#[derive(Debug, Default)]
pub struct Listing {
    pub items: Vec<Item>,
    pub complete: bool,
}

fn skipped_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    name.starts_with('.')
        || lower == "$recycle.bin"
        || lower == "system volume information"
        || catalog::SKIPPED_FILE_NAMES.contains(&lower.as_str())
}

pub fn list_dir(dir: &Path) -> std::io::Result<Listing> {
    let mut listing = Listing {
        items: Vec::new(),
        complete: true,
    };
    for entry in std::fs::read_dir(dir)? {
        let Ok(entry) = entry else {
            listing.complete = false;
            continue;
        };
        let Ok(file_type) = entry.file_type() else {
            listing.complete = false;
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            const REPARSE_POINT: u32 = 0x400;
            match entry.metadata() {
                Ok(meta) if meta.file_attributes() & REPARSE_POINT == 0 => {}
                Ok(_) => continue,
                Err(_) => {
                    listing.complete = false;
                    continue;
                }
            }
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if skipped_name(&name) {
            continue;
        }
        listing.items.push(Item {
            path: entry.path(),
            name,
            is_dir: file_type.is_dir(),
        });
    }
    listing.items.sort_by_key(|i| i.name.to_lowercase());
    Ok(listing)
}

pub fn title_from_executable(exe: &Path) -> String {
    if let Some(name) = crate::platform::exe_product_name(exe) {
        return name;
    }
    let stem = exe
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    catalog::clean_title(&stem)
}

fn pc_title(folder_name: &str, exe: Option<&Path>) -> String {
    let from_folder = catalog::clean_title(folder_name);
    if from_folder.chars().any(char::is_alphabetic) {
        return from_folder;
    }
    match exe.filter(|e| e.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe"))) {
        Some(exe) => title_from_executable(exe),
        None => from_folder,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ShortcutKind {
    Uri(String),
    Exe(PathBuf),
    Confirmed,
    NeedsConfirmation { target: String, arguments: String },
    Invalid(String),
    Unreadable,
}

pub(crate) fn has_odd_chars(text: &str) -> bool {
    text.chars()
        .any(|c| c.is_control() || crate::validation::is_bidi_or_hidden(c))
}

pub fn classify_shortcut(
    path: &Path,
    confirmations: &HashMap<String, (String, String)>,
) -> ShortcutKind {
    let ext = path
        .file_name()
        .and_then(|n| catalog::extension_of(&n.to_string_lossy()))
        .unwrap_or_default();
    match ext.as_str() {
        ".url" => match crate::platform::read_url_shortcut(path) {
            Ok(link) => match crate::launch::validate_launch_uri(&link) {
                Ok(uri) => ShortcutKind::Uri(uri),
                Err(_) => ShortcutKind::Invalid(
                    "This internet shortcut doesn't open a supported game store link.".into(),
                ),
            },
            Err(_) if !path.is_file() => ShortcutKind::Unreadable,
            Err(_) => ShortcutKind::Invalid("This internet shortcut has no usable link.".into()),
        },
        ".lnk" => match crate::platform::resolve_shortcut(path) {
            Ok((target, arguments)) => {
                if has_odd_chars(&target) || has_odd_chars(&arguments) {
                    return ShortcutKind::Invalid(
                        "This shortcut contains hidden or line-break characters.".into(),
                    );
                }
                if arguments.trim().is_empty() && crate::emulators::executable_ok(&target) {
                    return ShortcutKind::Exe(PathBuf::from(target));
                }
                if target.trim().is_empty() {
                    return ShortcutKind::Invalid(
                        "This shortcut doesn't point at a file on this PC.".into(),
                    );
                }
                let confirmed = confirmations.get(&key_of(path));
                if confirmed == Some(&(target.clone(), arguments.clone())) {
                    ShortcutKind::Confirmed
                } else {
                    ShortcutKind::NeedsConfirmation { target, arguments }
                }
            }
            Err(_) => ShortcutKind::Unreadable,
        },
        _ => ShortcutKind::Invalid("Not a shortcut.".into()),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RomGame {
    pub system: &'static str,
    pub path: PathBuf,
    pub title: String,
    pub format: String,
    pub other_discs: Vec<PathBuf>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PcGame {
    pub folder: Option<PathBuf>,
    pub source: PathBuf,
    pub target: String,
    pub file: PathBuf,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UncertainRom {
    pub path: PathBuf,
    pub title: String,
    pub systems: Vec<&'static str>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AmbiguousPc {
    pub folder: PathBuf,
    pub title: String,
    pub candidates: Vec<PathBuf>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PendingShortcut {
    pub shortcut: PathBuf,
    pub folder: Option<PathBuf>,
    pub title: String,
    pub target: String,
    pub arguments: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Unsupported {
    pub path: String,
    pub reason: String,
}

#[derive(Debug, Default)]
pub struct GameScan {
    pub roms: Vec<RomGame>,
    pub pcs: Vec<PcGame>,
    pub ambiguous: Vec<AmbiguousPc>,
    pub shortcuts: Vec<PendingShortcut>,
    pub unsupported: Vec<Unsupported>,
    pub unreadable: Vec<String>,
    pub skipped: usize,
    pub samples: Vec<String>,
    pub truncated: bool,
    pub visited: usize,
    pub uncertain: Vec<UncertainRom>,
    pub emulator_folders: usize,
}

#[derive(Debug, Default, Clone)]
pub struct ScanInputs {
    pub ignored: HashSet<String>,
    pub exe_choices: HashMap<String, String>,
    pub shortcut_ok: HashMap<String, (String, String)>,
    pub limits: ScanLimits,
    pub excluded: HashSet<String>,
    pub mixed: bool,
    pub emulator_dirs: HashSet<String>,
    pub skip_files: HashSet<String>,
}

/// Files and game folders a folder-watch scan leaves out for now because they may still be
/// copying. Implementations must answer `false` for anything already in the library.
pub trait Hold {
    fn file(&self, path: &Path) -> bool;
    fn folder(&self, folder: &Path, main: Option<&Path>) -> bool;
    /// An index file (`.cue`, `.m3u`, ...) whose listed files may still be copying.
    fn index(&self, path: &Path) -> bool;
    /// Asked again, once every file beside it has been looked at, for a file that was not held.
    fn recheck(&self, path: &Path) -> bool;
}

pub fn path_key(raw: &str) -> Option<String> {
    normalize_path(&crate::platform::long_path(Path::new(raw.trim())).to_string_lossy())
}

pub fn key_of(path: &Path) -> String {
    path_key(&path.to_string_lossy()).unwrap_or_default()
}

pub fn listed_key(path: &Path) -> String {
    normalize_path(&path.to_string_lossy()).unwrap_or_default()
}

pub(crate) fn configuration_link(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.strip_suffix(".lnk").is_some_and(|stem| {
        stem.split(|c: char| !c.is_alphanumeric()).any(|part| {
            matches!(
                part,
                "configure" | "config" | "settings" | "setup" | "configuration"
            )
        })
    })
}

fn paired_configuration(items: &[Item], name: &str) -> bool {
    if !configuration_link(name) {
        return false;
    }
    let stem = stem_of(name).to_ascii_lowercase();
    let generic = matches!(
        stem.as_str(),
        "configure" | "config" | "settings" | "setup" | "configuration"
    );
    items.iter().any(|other| {
        !other.is_dir
            && is_shortcut(&other.name)
            && !configuration_link(&other.name)
            && !stem_of(&other.name).is_empty()
            && (generic || stem.contains(&stem_of(&other.name).to_ascii_lowercase()))
    })
}

fn is_shortcut(name: &str) -> bool {
    matches!(
        catalog::extension_of(name).as_deref(),
        Some(".lnk") | Some(".url")
    )
}

struct GameWalker<'a> {
    inputs: &'a ScanInputs,
    out: GameScan,
    consumed: HashSet<String>,
    progress: &'a mut dyn FnMut(usize, &Path),
    top: BTreeMap<String, (usize, usize)>,
    hold: Option<&'a dyn Hold>,
}

impl GameWalker<'_> {
    fn held_file(&self, path: &Path) -> bool {
        self.inputs.skip_files.contains(&listed_key(path))
            || self.hold.is_some_and(|h| h.file(path))
    }

    fn held_folder(&self, folder: &Path, main: Option<&Path>) -> bool {
        self.hold.is_some_and(|h| h.folder(folder, main))
    }

    fn skip(&mut self, path: &Path, reason: &str) {
        self.out.skipped += 1;
        if self.out.samples.len() < MAX_SAMPLES {
            self.out
                .samples
                .push(format!("{} ({reason})", path.to_string_lossy()));
        }
    }

    fn ignored(&self, path: &Path) -> bool {
        self.inputs.ignored.contains(&listed_key(path))
    }

    fn excluded(&self, path: &Path, depth: usize) -> bool {
        if self.inputs.excluded.is_empty() {
            return false;
        }
        let key = listed_key(path);
        self.inputs.excluded.contains(&key)
            || (depth == 0
                && self
                    .inputs
                    .excluded
                    .iter()
                    .any(|nested| crate::tracker::is_within(&key, nested)))
    }

    fn count_entries(&mut self, n: usize) -> bool {
        self.out.visited += n;
        if self.out.visited > self.inputs.limits.max_entries {
            self.out.truncated = true;
        }
        !self.out.truncated
    }

    fn unreadable(&mut self, path: &Path) {
        if self.out.unreadable.len() < MAX_UNREADABLE {
            self.out
                .unreadable
                .push(path.to_string_lossy().into_owned());
        } else {
            self.out.truncated = true;
        }
    }

    fn visit(&mut self, dir: &Path, depth: usize, system: Option<&'static System>, top: &str) {
        if self.out.truncated {
            return;
        }
        (self.progress)(self.out.visited, dir);
        let listing = match list_dir(dir) {
            Ok(listing) => listing,
            Err(_) => return self.unreadable(dir),
        };
        if !listing.complete {
            self.unreadable(dir);
        }
        if !self.count_entries(listing.items.len()) {
            return;
        }
        let items: Vec<Item> = listing
            .items
            .into_iter()
            .filter(|i| i.path.as_os_str().len() <= MAX_PATH_CHARS && !self.ignored(&i.path))
            .filter(|i| !self.excluded(&i.path, depth))
            .collect();
        if system.is_some_and(|s| s.id == PC) {
            return self.pc_folder(&items, top);
        }
        if system.is_none() && self.inputs.mixed {
            return self.mixed_folder(&items, depth, top);
        }
        let before = self.out.roms.len();
        match system {
            Some(system) => self.rom_files(system, &items),
            None => {
                for item in items.iter().filter(|i| !i.is_dir) {
                    if !ignored_extension(&item.name) {
                        self.skip(&item.path, "not inside a system folder");
                        if !top.is_empty() {
                            self.top.entry(top.into()).or_default().1 += 1;
                        }
                    }
                }
            }
        }
        if !top.is_empty() {
            self.top.entry(top.into()).or_default().0 += self.out.roms.len() - before;
        }
        for item in items.iter().filter(|i| i.is_dir) {
            if self.out.truncated {
                return;
            }
            let child_system = catalog::system_for_folder(&item.name).or(system);
            let child_top = if depth == 0 { item.name.as_str() } else { top };
            if depth == 0 {
                self.top.entry(child_top.into()).or_default();
            }
            if let Some(sys) = child_system.filter(|s| s.id != PC) {
                if let Some(game) = folder_game(sys, &item.path, &item.name) {
                    if self.held_folder(&item.path, Some(&game.path)) {
                        continue;
                    }
                    self.out.roms.push(game);
                    self.top.entry(child_top.into()).or_default().0 += 1;
                    continue;
                }
            }
            if depth + 1 > self.inputs.limits.max_depth {
                continue;
            }
            self.visit(&item.path, depth + 1, child_system, child_top);
        }
    }

    fn rom_files(&mut self, system: &'static System, items: &[Item]) {
        let is_index = |i: &Item| {
            let ext = catalog::extension_of(&i.name).unwrap_or_default();
            catalog::INDEX_FORMATS.contains(&ext.as_str())
        };
        let candidates: Vec<&Item> = items.iter().filter(|i| !i.is_dir).collect();
        // Index files are looked at first, so a hold can see that a .cue is still copying before
        // it decides on the tracks beside it.
        let mut order: Vec<usize> = (0..candidates.len()).collect();
        order.sort_by_key(|&n| !is_index(candidates[n]));
        let mut held = vec![false; candidates.len()];
        for n in order {
            held[n] = self.held_file(&candidates[n].path);
        }
        if let Some(hold) = self.hold {
            for (n, item) in candidates.iter().enumerate() {
                held[n] = held[n] || hold.recheck(&item.path);
            }
        }
        let mut files: Vec<&Item> = candidates
            .into_iter()
            .zip(held)
            .filter(|(_, held)| !held)
            .map(|(item, _)| item)
            .collect();
        if let Some(hold) = self.hold {
            files.retain(|i| {
                let ext = catalog::extension_of(&i.name).unwrap_or_default();
                !(catalog::INDEX_FORMATS.contains(&ext.as_str()) && hold.index(&i.path))
            });
        }
        for item in &files {
            let ext = catalog::extension_of(&item.name).unwrap_or_default();
            if catalog::INDEX_FORMATS.contains(&ext.as_str())
                && system.extensions.contains(&ext.as_str())
            {
                for referenced in index_references(&item.path, &ext) {
                    self.consumed.insert(listed_key(&referenced));
                }
            }
        }
        let mut singles: Vec<(&Item, String)> = Vec::new();
        for item in files {
            if self.consumed.contains(&listed_key(&item.path)) {
                continue;
            }
            let ext = catalog::extension_of(&item.name).unwrap_or_default();
            if !system.extensions.contains(&ext.as_str()) {
                if !ignored_extension(&item.name) {
                    self.skip(&item.path, &format!("not a {} format", system.name));
                }
                continue;
            }
            let stem = stem_of(&item.name);
            if system.id == "switch" && catalog::switch_extra_content(stem) {
                self.skip(&item.path, "Switch update or DLC");
                continue;
            }
            singles.push((item, ext));
        }
        let mut discs: BTreeMap<(String, String), Vec<(u32, &Item)>> = BTreeMap::new();
        let mut rest = Vec::new();
        for (item, ext) in singles {
            match catalog::disc_info(stem_of(&item.name)) {
                Some((n, base)) => discs
                    .entry((base.to_lowercase(), ext.clone()))
                    .or_default()
                    .push((n, item)),
                None => rest.push((item, ext)),
            }
        }
        for ((_, ext), mut group) in discs {
            group.sort_by_key(|(n, item)| (*n, item.name.to_lowercase()));
            let (_, first) = group[0];
            self.out.roms.push(RomGame {
                system: system.id,
                path: first.path.clone(),
                title: catalog::clean_title(stem_of(&first.name)),
                format: ext,
                other_discs: group[1..].iter().map(|(_, i)| i.path.clone()).collect(),
            });
        }
        for (item, ext) in rest {
            self.out.roms.push(RomGame {
                system: system.id,
                path: item.path.clone(),
                title: catalog::clean_title(stem_of(&item.name)),
                format: ext,
                other_discs: Vec::new(),
            });
        }
    }

    fn shortcut(&mut self, folder: Option<&Path>, shortcut: &Path, title: String) -> bool {
        let source = folder.unwrap_or(shortcut).to_path_buf();
        let target = match classify_shortcut(shortcut, &self.inputs.shortcut_ok) {
            ShortcutKind::Uri(uri) => uri,
            ShortcutKind::Exe(exe) => exe.to_string_lossy().into_owned(),
            ShortcutKind::Confirmed => shortcut.to_string_lossy().into_owned(),
            ShortcutKind::NeedsConfirmation { target, arguments } => {
                self.out.shortcuts.push(PendingShortcut {
                    shortcut: shortcut.to_path_buf(),
                    folder: folder.map(Path::to_path_buf),
                    title,
                    target,
                    arguments,
                });
                return true;
            }
            ShortcutKind::Invalid(reason) => {
                self.out.unsupported.push(Unsupported {
                    path: shortcut.to_string_lossy().into_owned(),
                    reason,
                });
                self.skip(shortcut, "unusable shortcut");
                return false;
            }
            ShortcutKind::Unreadable => {
                self.unreadable(&source);
                return false;
            }
        };
        self.out.pcs.push(PcGame {
            folder: folder.map(Path::to_path_buf),
            source,
            target,
            file: shortcut.to_path_buf(),
            title,
        });
        true
    }

    fn pc_folder(&mut self, items: &[Item], top: &str) {
        let mut found = 0;
        for item in items {
            if !item.is_dir {
                let ext = catalog::extension_of(&item.name).unwrap_or_default();
                if paired_configuration(items, &item.name) {
                    continue;
                }
                if is_shortcut(&item.name) {
                    if self.held_file(&item.path) {
                        continue;
                    }
                    let title = catalog::clean_title(stem_of(&item.name));
                    found += usize::from(self.shortcut(None, &item.path, title));
                } else if !ignored_extension(&item.name) || ext == ".exe" {
                    self.skip(&item.path, "put each PC game in its own folder");
                }
                continue;
            }
            found += self.pc_dir(item, None);
        }
        if !top.is_empty() {
            self.top.entry(top.into()).or_default().0 += found;
        }
    }

    fn exe_choice(&self, item: &Item) -> Option<PathBuf> {
        self.inputs
            .exe_choices
            .get(&listed_key(&item.path))
            .map(PathBuf::from)
            .filter(|p| p.is_file())
    }

    fn pc_dir(&mut self, item: &Item, pick: Option<Pick>) -> usize {
        let title = catalog::clean_title(&item.name);
        if let Some(choice) = self.exe_choice(item) {
            if self.held_folder(&item.path, Some(&choice)) {
                return 0;
            }
            if is_shortcut(&choice.to_string_lossy()) {
                return usize::from(self.shortcut(Some(&item.path), &choice, title));
            }
            self.out.pcs.push(PcGame {
                folder: Some(item.path.clone()),
                source: item.path.clone(),
                target: choice.to_string_lossy().into_owned(),
                title: pc_title(&item.name, Some(&choice)),
                file: choice,
            });
            return 1;
        }
        let pick = pick.unwrap_or_else(|| pick_executable(&item.path, &item.name));
        let main = match &pick {
            Pick::One(p) | Pick::Shortcut(p) => Some(p.as_path()),
            _ => None,
        };
        if !matches!(pick, Pick::None | Pick::Unreadable) && self.held_folder(&item.path, main) {
            return 0;
        }
        match pick {
            Pick::One(target) => {
                self.out.pcs.push(PcGame {
                    folder: Some(item.path.clone()),
                    source: item.path.clone(),
                    title: pc_title(&item.name, Some(&target)),
                    target: target.to_string_lossy().into_owned(),
                    file: target,
                });
                1
            }
            Pick::Shortcut(shortcut) => {
                usize::from(self.shortcut(Some(&item.path), &shortcut, title))
            }
            Pick::Ambiguous(candidates) => {
                self.out.ambiguous.push(AmbiguousPc {
                    folder: item.path.clone(),
                    title,
                    candidates,
                });
                1
            }
            Pick::None => {
                self.out.unsupported.push(Unsupported {
                    path: item.path.to_string_lossy().into_owned(),
                    reason: "No game executable or shortcut found in this PC game folder.".into(),
                });
                self.skip(&item.path, "no executable");
                0
            }
            Pick::Unreadable => {
                self.unreadable(&item.path);
                0
            }
        }
    }

    fn mixed_folder(&mut self, items: &[Item], depth: usize, top: &str) {
        let (mut found, mut skipped) = (0, 0);
        let mut loose: Vec<&Item> = Vec::new();
        for item in items.iter().filter(|i| !i.is_dir) {
            let ext = catalog::extension_of(&item.name).unwrap_or_default();
            if paired_configuration(items, &item.name) || self.held_file(&item.path) {
                continue;
            }
            if is_shortcut(&item.name) {
                let title = catalog::clean_title(stem_of(&item.name));
                found += usize::from(self.shortcut(None, &item.path, title));
            } else if ext == ".exe" {
                if catalog::match_executable(&item.name).is_none() {
                    self.skip(&item.path, "put each PC game in its own folder");
                    skipped += 1;
                }
            } else if ignored_extension(&item.name) {
            } else if LOOSE_GENERIC_EXTENSIONS.contains(&ext.as_str())
                || catalog::systems_for_extension(&ext).is_empty()
            {
                self.skip(&item.path, "not a game, shortcut or ROM format");
                skipped += 1;
            } else {
                loose.push(item);
            }
        }
        if !top.is_empty() {
            self.top.entry(top.into()).or_default().1 += skipped;
        }
        found += self.loose_roms(&loose);
        if !top.is_empty() {
            self.top.entry(top.into()).or_default().0 += found;
        }
        for item in items.iter().filter(|i| i.is_dir) {
            if self.out.truncated {
                return;
            }
            let child_top = if depth == 0 { item.name.as_str() } else { top };
            if depth == 0 {
                self.top.entry(child_top.into()).or_default();
            }
            let key = listed_key(&item.path);
            if let Some(sys) = catalog::system_for_folder(&item.name) {
                if sys.id != PC {
                    if let Some(game) = folder_game(sys, &item.path, &item.name) {
                        if self.held_folder(&item.path, Some(&game.path)) {
                            continue;
                        }
                        self.out.roms.push(game);
                        self.top.entry(child_top.into()).or_default().0 += 1;
                        continue;
                    }
                }
                if depth < self.inputs.limits.max_depth {
                    self.visit(&item.path, depth + 1, Some(sys), child_top);
                }
                continue;
            }
            let mut listed = 0;
            let emulator =
                self.inputs.emulator_dirs.contains(&key) || holds_emulator(&item.path, &mut listed);
            if !self.count_entries(listed) {
                return;
            }
            if emulator {
                self.out.emulator_folders += 1;
                self.top.entry(child_top.into()).or_default().0 += 1;
                continue;
            }
            let holds_nested_emulator = self
                .inputs
                .emulator_dirs
                .iter()
                .any(|dir| crate::tracker::is_within(&key, dir));
            let game = if self.exe_choice(item).is_some() {
                Some(None)
            } else if holds_nested_emulator {
                None
            } else {
                let mut listed = 0;
                let pick = mixed_pick(&item.path, &item.name, &mut listed);
                if !self.count_entries(listed) {
                    return;
                }
                pick.map(Some)
            };
            match game {
                Some(pick) => {
                    let n = self.pc_dir(item, pick);
                    self.top.entry(child_top.into()).or_default().0 += n;
                }
                None if depth < self.inputs.limits.max_depth => {
                    self.visit(&item.path, depth + 1, None, child_top)
                }
                None => {}
            }
        }
    }

    fn loose_roms(&mut self, items: &[&Item]) -> usize {
        let mut by_system: BTreeMap<&'static str, Vec<Item>> = BTreeMap::new();
        let mut several_systems = Vec::new();
        for item in items {
            let ext = catalog::extension_of(&item.name).unwrap_or_default();
            match catalog::systems_for_extension(&ext).as_slice() {
                [only] => by_system.entry(only.id).or_default().push((*item).clone()),
                [] => {}
                several => several_systems.push((*item, several.iter().map(|s| s.id).collect())),
            }
        }
        let before = self.out.roms.len();
        for (id, files) in by_system {
            if let Some(system) = catalog::system(id) {
                self.rom_files(system, &files);
            }
        }
        let mut uncertain = 0;
        for (item, systems) in several_systems {
            if self.consumed.contains(&listed_key(&item.path)) {
                continue;
            }
            self.out.uncertain.push(UncertainRom {
                path: item.path.clone(),
                title: catalog::clean_title(stem_of(&item.name)),
                systems,
            });
            uncertain += 1;
        }
        self.out.roms.len() - before + uncertain
    }
}

const LOOSE_GENERIC_EXTENSIONS: &[&str] = &[
    ".zip", ".7z", ".gz", ".bin", ".img", ".md", ".elf", ".pkg", ".dol", ".m3u", ".sub", ".mdf",
];

const GENERIC_EXE_FOLDERS: &[&str] = &[
    "bin", "bin32", "bin64", "x64", "x86", "x86_64", "win32", "win64", "windows", "binaries",
    "release", "game", "app", "program",
];

fn generic_exe_folder(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|n| GENERIC_EXE_FOLDERS.contains(&n.to_string_lossy().to_lowercase().as_str()))
}

fn holds_emulator(dir: &Path, listed: &mut usize) -> bool {
    list_dir(dir).is_ok_and(|listing| {
        *listed += listing.items.len();
        listing
            .items
            .iter()
            .any(|i| !i.is_dir && catalog::match_executable(&i.name).is_some())
    })
}

pub fn mixed_pick(folder: &Path, name: &str, listed: &mut usize) -> Option<Pick> {
    let own =
        |p: &PathBuf| p.parent() == Some(folder) || p.parent().is_some_and(generic_exe_folder);
    match pick_executable_counted(folder, name, listed) {
        Pick::One(p) => own(&p).then_some(Pick::One(p)),
        Pick::Ambiguous(c) => {
            let game = c.iter().any(|p| p.parent() == Some(folder)) || c.iter().all(own);
            game.then_some(Pick::Ambiguous(c))
        }
        Pick::None => {
            let listing = list_dir(folder).ok()?;
            *listed += listing.items.len();
            for sub in listing
                .items
                .iter()
                .filter(|i| i.is_dir && generic_exe_folder(&i.path))
            {
                if let found @ (Pick::One(_) | Pick::Ambiguous(_)) =
                    pick_executable_counted(&sub.path, name, listed)
                {
                    return Some(found);
                }
            }
            None
        }
        other => Some(other),
    }
}

fn stem_of(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

fn ignored_extension(name: &str) -> bool {
    catalog::extension_of(name).is_some_and(|e| catalog::IGNORED_EXTENSIONS.contains(&e.as_str()))
}

fn local_reference(dir: &Path, name: &str) -> Option<PathBuf> {
    let name = name.trim();
    if name.is_empty() || name.contains('\0') || name.contains(':') {
        return None;
    }
    let candidate = Path::new(name);
    if !candidate
        .components()
        .all(|c| matches!(c, Component::Normal(_)))
    {
        return None;
    }
    Some(dir.join(candidate))
}

fn index_references(path: &Path, ext: &str) -> Vec<PathBuf> {
    let dir = path.parent().unwrap_or(Path::new(""));
    if ext == ".ccd" || ext == ".mds" {
        let stem = stem_of(&path.file_name().unwrap_or_default().to_string_lossy()).to_string();
        let others: &[&str] = if ext == ".ccd" {
            &[".img", ".sub", ".bin"]
        } else {
            &[".mdf"]
        };
        return others
            .iter()
            .map(|e| dir.join(format!("{stem}{e}")))
            .collect();
    }
    if std::fs::metadata(path).map_or(true, |m| m.len() > MAX_INDEX_BYTES) {
        return Vec::new();
    }
    let Ok(bytes) = std::fs::read(path) else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&bytes);
    let mut out = Vec::new();
    for line in text.lines().take(10_000) {
        let line = line.trim().trim_start_matches('\u{feff}');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let name = match ext {
            ".m3u" => Some(line.to_string()),
            ".cue" => cue_file(line),
            ".gdi" => gdi_file(line),
            _ => None,
        };
        if let Some(reference) = name.and_then(|n| local_reference(dir, &n)) {
            out.push(reference);
        }
    }
    out
}

fn cue_file(line: &str) -> Option<String> {
    let rest = line
        .strip_prefix("FILE")
        .or_else(|| line.strip_prefix("file"))?;
    let rest = rest.trim();
    if let Some(quoted) = rest.strip_prefix('"') {
        return quoted.split_once('"').map(|(name, _)| name.to_string());
    }
    rest.rsplit_once(' ')
        .map(|(name, _)| name.trim().to_string())
}

fn gdi_file(line: &str) -> Option<String> {
    if let Some(start) = line.find('"') {
        let rest = &line[start + 1..];
        return rest.split_once('"').map(|(name, _)| name.to_string());
    }
    let fields: Vec<&str> = line.split_whitespace().collect();
    (fields.len() >= 6).then(|| fields[4].to_string())
}

pub(crate) fn find_ci(dir: &Path, rel: &str) -> Option<PathBuf> {
    let mut current = dir.to_path_buf();
    for part in rel.split('/') {
        let next = list_dir(&current)
            .ok()?
            .items
            .into_iter()
            .find(|i| i.name.eq_ignore_ascii_case(part))?;
        current = next.path;
    }
    Some(current)
}

fn folder_game(system: &'static System, dir: &Path, name: &str) -> Option<RomGame> {
    for format in system.folder_formats {
        if !format.markers.iter().any(|m| find_ci(dir, m).is_some()) {
            continue;
        }
        let target = if format.targets.is_empty() {
            find_ci(dir, "code")
                .and_then(|code| {
                    list_dir(&code).ok()?.items.into_iter().find(|i| {
                        !i.is_dir && catalog::extension_of(&i.name).as_deref() == Some(".rpx")
                    })
                })?
                .path
        } else {
            format.targets.iter().find_map(|t| find_ci(dir, t))?
        };
        let title = find_ci(dir, "PS3_GAME/PARAM.SFO")
            .or_else(|| find_ci(dir, "PARAM.SFO"))
            .or_else(|| find_ci(dir, "sce_sys/param.sfo"))
            .and_then(|p| sfo_title(&p))
            .unwrap_or_else(|| catalog::clean_title(name));
        return Some(RomGame {
            system: system.id,
            path: target,
            title,
            format: "folder".into(),
            other_discs: Vec::new(),
        });
    }
    None
}

fn sfo_title(path: &Path) -> Option<String> {
    if std::fs::metadata(path).ok()?.len() > 64 * 1024 {
        return None;
    }
    parse_sfo_title(&std::fs::read(path).ok()?)
}

fn parse_sfo_title(data: &[u8]) -> Option<String> {
    let u16_at = |o: usize| Some(u16::from_le_bytes(data.get(o..o + 2)?.try_into().ok()?));
    let u32_at = |o: usize| Some(u32::from_le_bytes(data.get(o..o + 4)?.try_into().ok()?) as usize);
    if data.get(0..4)? != b"\0PSF" {
        return None;
    }
    let keys = u32_at(8)?;
    let values = u32_at(12)?;
    let count = u32_at(16)?.min(256);
    for i in 0..count {
        let entry = 20 + i * 16;
        let key_offset = keys + u16_at(entry)? as usize;
        let key_end = data.get(key_offset..)?.iter().position(|b| *b == 0)? + key_offset;
        if &data[key_offset..key_end] != b"TITLE" {
            continue;
        }
        let len = u32_at(entry + 4)?;
        let start = values + u32_at(entry + 12)?;
        let raw = data.get(start..start.checked_add(len)?)?;
        let text = String::from_utf8_lossy(raw)
            .trim_end_matches('\0')
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        return (!text.is_empty()).then_some(text);
    }
    None
}

#[derive(Debug, PartialEq)]
pub enum Pick {
    One(PathBuf),
    Shortcut(PathBuf),
    Ambiguous(Vec<PathBuf>),
    None,
    Unreadable,
}

pub fn pick_executable(folder: &Path, name: &str) -> Pick {
    pick_executable_counted(folder, name, &mut 0)
}

pub fn pick_executable_counted(folder: &Path, name: &str, listed: &mut usize) -> Pick {
    let Ok(ranked) = crate::importers::registry::ranked_executables_counted(folder, name, listed)
    else {
        return Pick::Unreadable;
    };
    let ranked: Vec<(PathBuf, usize)> = ranked
        .into_iter()
        .filter(|(p, _)| !crate::tracker::is_helper_executable(&listed_key(p)))
        .collect();
    match ranked.as_slice() {
        [] => {}
        [(only, _)] => return Pick::One(only.clone()),
        [(first, a), (_, b), ..] if a > b => return Pick::One(first.clone()),
        _ => {
            let top = ranked[0].1;
            return Pick::Ambiguous(
                ranked
                    .iter()
                    .filter(|(_, s)| top > 0 && *s == top || top == 0)
                    .take(20)
                    .map(|(p, _)| p.clone())
                    .collect(),
            );
        }
    }
    let listing = match list_dir(folder) {
        Ok(listing) if listing.complete => listing,
        _ => return Pick::Unreadable,
    };
    *listed += listing.items.len();
    let shortcuts: Vec<PathBuf> = listing
        .items
        .iter()
        .filter(|i| {
            !i.is_dir && is_shortcut(&i.name) && !paired_configuration(&listing.items, &i.name)
        })
        .map(|i| i.path.clone())
        .collect();
    match shortcuts.len() {
        0 => Pick::None,
        1 => Pick::Shortcut(shortcuts[0].clone()),
        _ => Pick::Ambiguous(shortcuts.into_iter().take(20).collect()),
    }
}

#[cfg(test)]
pub fn scan_games(
    root: &Path,
    inputs: &ScanInputs,
    progress: &mut dyn FnMut(usize, &Path),
) -> Result<GameScan> {
    scan_games_with(root, inputs, progress, None)
}

pub fn scan_games_with(
    root: &Path,
    inputs: &ScanInputs,
    progress: &mut dyn FnMut(usize, &Path),
    hold: Option<&dyn Hold>,
) -> Result<GameScan> {
    let long_root = crate::platform::long_path(root);
    let root = long_root.as_path();
    if let Err(e) = std::fs::read_dir(root) {
        bail!("{} can't be read: {e}", root.display());
    }
    let root_name = root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut walker = GameWalker {
        inputs,
        out: GameScan::default(),
        consumed: HashSet::new(),
        progress,
        top: BTreeMap::new(),
        hold,
    };
    let system = catalog::system_for_folder(&root_name);
    walker.visit(root, 0, system, "");
    let mut out = walker.out;
    if system.is_none() && inputs.mixed {
        for (folder, (games, skipped)) in walker.top {
            if games == 0 && skipped > 0 {
                out.unsupported.push(Unsupported {
                    path: root.join(&folder).to_string_lossy().into_owned(),
                    reason: format!(
                        "Nothing in \"{folder}\" could be added: no game folder with an executable, shortcut, emulator or ROM was found. Put each PC game in its own folder, or ROMs in a folder named after their system."
                    ),
                });
            }
        }
    } else if system.is_none() {
        for (folder, (games, skipped)) in walker.top {
            if games == 0 && skipped > 0 {
                out.unsupported.push(Unsupported {
                    path: root.join(&folder).to_string_lossy().into_owned(),
                    reason: format!(
                        "\"{folder}\" isn't a known system folder name (e.g. PS2, Switch, PC)."
                    ),
                });
            }
        }
    }
    let consumed = walker.consumed;
    out.roms
        .retain(|g| g.format == "folder" || !consumed.contains(&listed_key(&g.path)));
    Ok(out)
}

#[cfg(test)]
#[path = "localscan.tests.rs"]
pub(crate) mod tests;
