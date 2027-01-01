// Emulator profiles: discovery in emulator roots, status and default selection.
// Discovery stays within `ScanLimits`, never follows links or junctions, recognises executables by
// file name only, never enters the subfolders of a folder that holds an emulator or the folders in
// `catalog::HEAVY_EMULATOR_DIRS`. Merging keeps everything the user can edit, adds a second
// executable of a known emulator disabled, never re-adds removed ones and never deletes missing
// ones. `available` is filled in after the database lock is released.

use crate::catalog::{self, KnownEmulator};
use crate::db;
use crate::localscan::{list_dir, listed_key, path_key, ScanLimits, MAX_UNREADABLE};
use crate::tracker::{is_within, normalize_path};
use crate::types::{now_ms, EmulatorProfile};
use anyhow::{bail, Result};
use rusqlite::Connection;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

pub fn with_status(mut p: EmulatorProfile) -> EmulatorProfile {
    p.available = executable_ok(&p.executable);
    p.needs_configuration = needs_configuration(&p);
    p
}

pub fn refresh_available(profiles: Vec<EmulatorProfile>) -> Vec<EmulatorProfile> {
    profiles.into_iter().map(with_status).collect()
}

pub fn drive_path_ok(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() > 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
        && normalize_path(path).is_some()
}

pub fn executable_path_ok(executable: &str) -> bool {
    drive_path_ok(executable) && executable.to_lowercase().ends_with(".exe")
}

pub fn executable_ok(executable: &str) -> bool {
    executable_path_ok(executable) && Path::new(executable).is_file()
}

pub fn needs_configuration(p: &EmulatorProfile) -> bool {
    p.detected_as
        .as_deref()
        .and_then(catalog::known_emulator)
        .is_some_and(|known| {
            known.needs_configuration
                && (p.args.contains(catalog::RETROARCH_CORE_PLACEHOLDER)
                    || p.args.trim() == known.default_args.trim())
        })
}

fn usable_for(p: &EmulatorProfile, system: &str) -> bool {
    p.enabled && p.available && !p.needs_configuration && p.systems.iter().any(|s| s == system)
}

fn rank(p: &EmulatorProfile, system: &str) -> (usize, i64, usize, String, String) {
    let manual = usize::from(p.source != "manual");
    let preference = p
        .detected_as
        .as_deref()
        .and_then(|id| catalog::preference(id, system))
        .unwrap_or(50);
    (
        manual,
        p.added_at,
        preference,
        p.name.to_lowercase(),
        p.executable.to_lowercase(),
    )
}

pub fn default_for_system<'a>(
    profiles: &'a [EmulatorProfile],
    system: &str,
) -> Option<&'a EmulatorProfile> {
    profiles
        .iter()
        .filter(|p| usable_for(p, system))
        .min_by(|a, b| rank(a, system).cmp(&rank(b, system)))
}

#[derive(Debug, Clone)]
pub struct Found {
    pub path: PathBuf,
    pub known: &'static KnownEmulator,
}

#[derive(Debug, Default)]
pub struct Discovery {
    pub found: Vec<Found>,
    pub folders: Vec<PathBuf>,
    pub unreadable: Vec<String>,
    pub truncated: bool,
    pub visited: usize,
}

fn is_heavy_dir(name: &str) -> bool {
    catalog::HEAVY_EMULATOR_DIRS.contains(&name.to_lowercase().as_str())
}

pub fn discover(
    root: &Path,
    ignored: &HashSet<String>,
    excluded: &HashSet<String>,
    limits: ScanLimits,
    progress: &mut dyn FnMut(usize, &Path),
) -> Result<Discovery> {
    let mut out = Discovery::default();
    let long_root = crate::platform::long_path(root);
    let root = long_root.as_path();
    let first = match list_dir(root) {
        Ok(listing) => listing,
        Err(e) => bail!("{} can't be read: {e}", root.display()),
    };
    let note_unreadable = |out: &mut Discovery, path: &Path| {
        if out.unreadable.len() < MAX_UNREADABLE {
            out.unreadable.push(path.to_string_lossy().into_owned());
        }
    };
    let mut stack = vec![(root.to_path_buf(), first, 0usize)];
    while let Some((dir, listing, depth)) = stack.pop() {
        if !listing.complete {
            note_unreadable(&mut out, &dir);
        }
        if out.visited + listing.items.len() > limits.max_entries {
            out.truncated = true;
            break;
        }
        out.visited += listing.items.len();
        progress(out.visited, &dir);
        let mut here: BTreeMap<&'static str, (usize, &'static KnownEmulator, PathBuf)> =
            BTreeMap::new();
        let mut emulator_folder = false;
        for item in listing.items.iter().filter(|i| !i.is_dir) {
            let Some((known, rank)) = catalog::match_executable(&item.name) else {
                continue;
            };
            emulator_folder = true;
            if ignored.contains(&normalize_path(&item.path.to_string_lossy()).unwrap_or_default()) {
                continue;
            }
            let better = here.get(known.id).is_none_or(|(r, _, _)| rank < *r);
            if better {
                here.insert(known.id, (rank, known, item.path.clone()));
            }
        }
        if emulator_folder {
            out.folders.push(dir.clone());
        }
        out.found.extend(
            here.into_values()
                .map(|(_, known, path)| Found { path, known }),
        );
        if emulator_folder || depth >= limits.max_depth {
            continue;
        }
        for item in listing.items.iter().filter(|i| i.is_dir).rev() {
            if is_heavy_dir(&item.name) || excluded.contains(&listed_key(&item.path)) {
                continue;
            }
            match list_dir(&item.path) {
                Ok(children) => stack.push((item.path.clone(), children, depth + 1)),
                Err(_) => note_unreadable(&mut out, &item.path),
            }
        }
    }
    out.found.sort_by_key(|f| {
        f.path
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
            .collect::<Vec<_>>()
    });
    Ok(out)
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct EmulatorCounts {
    pub added: usize,
    pub updated: usize,
    pub unavailable: usize,
}

pub fn apply_discovered(conn: &Connection, discovery: &Discovery) -> Result<EmulatorCounts> {
    let mut counts = EmulatorCounts::default();
    let ignored = db::ignore_keys(conn, db::IGNORE_EMULATOR)?;
    let mut profiles = db::emulator_profiles(conn)?;
    let mut seen = HashSet::new();
    let scan_time = now_ms();
    for found in &discovery.found {
        let display = found.path.to_string_lossy().into_owned();
        let Some(key) = path_key(&display) else {
            continue;
        };
        if ignored.contains(&key) || !seen.insert(key.clone()) {
            continue;
        }
        let existing = profiles
            .iter()
            .find(|p| path_key(&p.executable).as_deref() == Some(key.as_str()));
        match existing {
            Some(p) => {
                if p.detected_as.is_none() {
                    let mut next = p.clone();
                    next.detected_as = Some(found.known.id.into());
                    if next.systems.is_empty() {
                        next.systems = found.known.systems.iter().map(|s| s.to_string()).collect();
                    }
                    db::save_emulator(conn, &next)?;
                    counts.updated += 1;
                }
            }
            None => {
                let mut profile = new_profile(&found.path, found.known);
                profile.added_at = scan_time;
                if profiles
                    .iter()
                    .any(|p| p.detected_as.as_deref() == Some(found.known.id))
                {
                    profile.enabled = false;
                }
                profiles = db::save_emulator(conn, &profile)?;
                counts.added += 1;
            }
        }
    }
    Ok(counts)
}

pub fn unavailable_in_root(profiles: &[EmulatorProfile], root: &str) -> usize {
    profiles
        .iter()
        .filter(|p| !p.available)
        .filter(|p| path_key(&p.executable).is_some_and(|exe| is_within(root, &exe)))
        .count()
}

const GENERIC_EMULATOR_FOLDERS: &[&str] = &[
    "bin",
    "x64",
    "x86",
    "x86_64",
    "win64",
    "win32",
    "windows",
    "release",
    "app",
    "emulator",
    "emulators",
    "current",
    "latest",
    "portable",
    "build",
    "program",
];

pub fn profile_name(path: &Path, known: &KnownEmulator) -> String {
    let folder = path
        .parent()
        .and_then(Path::file_name)
        .map(|n| n.to_string_lossy().trim().to_string())
        .unwrap_or_default();
    let key = catalog::alias_key(&folder);
    if key.is_empty()
        || folder.chars().count() > 64
        || GENERIC_EMULATOR_FOLDERS.contains(&folder.to_lowercase().as_str())
        || key == catalog::alias_key(known.name)
    {
        return known.name.to_string();
    }
    folder
}

pub fn accept_renderer_profile(
    stored: Option<&EmulatorProfile>,
    mut incoming: EmulatorProfile,
    picked: impl Fn(&str) -> Option<String>,
) -> Result<(EmulatorProfile, bool)> {
    let same_path =
        |a: &str, b: &str| normalize_path(a).is_some_and(|k| Some(k) == normalize_path(b));
    let mut used_pick = false;
    match stored.filter(|s| same_path(&s.executable, &incoming.executable)) {
        Some(stored) => incoming.executable = stored.executable.clone(),
        None => {
            let Some(path) = picked(&incoming.executable) else {
                bail!("Choose the emulator's executable with Browse… (it can't be typed in).");
            };
            incoming.executable = path;
            used_pick = true;
        }
    }
    if used_pick || stored.is_none_or(|s| s.args != incoming.args) {
        crate::launch::check_template(&incoming.args, &incoming.executable)?;
    }
    Ok((incoming, used_pick))
}

pub fn needs_confirmation(stored: Option<&EmulatorProfile>, next: &EmulatorProfile) -> bool {
    stored.is_none_or(|s| s.executable != next.executable || s.args != next.args)
}

pub fn confirmation_prompt(p: &EmulatorProfile) -> Result<String> {
    let mut argv = crate::launch::tokenize_template(&p.args)?;
    if !argv.iter().any(|a| a.contains("{rom}")) {
        argv.push("{rom}".into());
    }
    let lines: Vec<String> = argv
        .iter()
        .enumerate()
        .map(|(i, arg)| format!("  {}. {arg}", i + 1))
        .collect();
    Ok(crate::messages::tr(
        "Save this emulator?\n\nProgram:\n  {1}\n\nArguments (one per line; {{rom}} is the game file, {{romdir}} its folder, {{romname}} its name):\n{2}\n\nName: {3}\n\nGameLobbies runs exactly this whenever you play a game with this emulator. Save it only if you set it up yourself.",
        &[
            &p.executable,
            &lines.join("\n"),
            &crate::validation::display_text(&p.name, 80),
        ],
    ))
}

pub fn new_profile(path: &Path, known: &KnownEmulator) -> EmulatorProfile {
    EmulatorProfile {
        id: format!("emu:{}", uuid::Uuid::new_v4()),
        name: profile_name(path, known),
        executable: path.to_string_lossy().into_owned(),
        args: known.default_args.into(),
        rom_folders: Vec::new(),
        extensions: Vec::new(),
        systems: known.systems.iter().map(|s| s.to_string()).collect(),
        enabled: true,
        source: "discovered".into(),
        detected_as: Some(known.id.into()),
        available: true,
        needs_configuration: false,
        added_at: now_ms(),
    }
}

#[cfg(test)]
#[path = "emulators.tests.rs"]
mod tests;
