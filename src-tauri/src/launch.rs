// Launching games through store routes, local executables and emulators.
// Emulator launches never build a command line string and never use a shell: the argument template
// is split into tokens first, placeholders are replaced inside those tokens, and every token is
// exactly one argv entry, so a ROM path can't add, split or inject arguments. Only `.exe`
// emulators are started (Windows runs `.bat`/`.cmd` through `cmd.exe`).

use crate::localscan::{classify_shortcut, ShortcutKind};
use crate::platform::{on_thread, resolve, shell_open, spawn_detached, spawn_detached_in};
use crate::state::AppState;
use crate::types::{non_empty, now_ms, EmulatorProfile, Game, GameRoute};
use crate::{db, emulators, launchers, local};
use anyhow::{anyhow, bail, Result};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

const LAUNCH_SCHEMES: [&str; 10] = [
    "steam",
    "com.epicgames.launcher",
    "goggalaxy",
    "eaapp",
    "origin2",
    "battlenet",
    "uplay",
    "xbox",
    "ms-xbox-gamepass",
    "googleplaygames",
];

pub const OWNED_ONLY_PREFIX: &str = "owned-only:";

pub fn is_owned_only(target: &str) -> bool {
    target.starts_with(OWNED_ONLY_PREFIX)
}

pub fn owned_only_message(title: &str, store: &str, target: &str) -> String {
    if target.starts_with("owned-only:playstation:") {
        return format!("{title} is a PlayStation console game, so it can't be started on this PC. Play it on your PS4 or PS5.");
    }
    format!("{title} can't be started from GameLobbies: it is owned on {store} but has no launcher link. Install and start it from the store's own app or website.")
}

pub const MAX_TEMPLATE_TOKENS: usize = 128;

pub fn validate_launch_uri(raw: &str) -> Result<String> {
    if raw.chars().any(|c| c.is_control() || c == '\\') {
        bail!("Launch links can't contain backslashes or control characters.");
    }
    let url = url::Url::parse(raw).map_err(|_| anyhow!("Launch link is not a valid URL."))?;
    let scheme = url.scheme();
    if !LAUNCH_SCHEMES.contains(&scheme) {
        bail!("Launch links using {scheme}: are not allowed.");
    }
    let prefix = format!("{scheme}://");
    if url.cannot_be_a_base()
        || url.host_str().is_none_or(str::is_empty)
        || !raw
            .get(..prefix.len())
            .is_some_and(|p| p.eq_ignore_ascii_case(&prefix))
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
    {
        bail!("Launch links must look like {scheme}://... with no user name or port.");
    }
    Ok(url.to_string())
}

fn require_drive_path(target: &str, link: Result<String>) -> Result<()> {
    if emulators::drive_path_ok(target) {
        return Ok(());
    }
    match link {
        Err(e) if target.contains(':') => Err(e),
        _ => bail!("The launch target is not a full path or a supported store link."),
    }
}

pub fn parse_launch_arguments(value: Option<&str>) -> Vec<String> {
    let Some(value) = value.filter(|v| !v.is_empty()) else {
        return Vec::new();
    };
    if let Ok(args) = serde_json::from_str::<Vec<String>>(value) {
        return args;
    }
    value.split_whitespace().map(str::to_owned).collect()
}

pub fn tokenize_template(template: &str) -> Result<Vec<String>> {
    tokenize_arguments(template, "emulator")
}

pub(crate) fn tokenize_arguments(template: &str, noun: &str) -> Result<Vec<String>> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_token = false;
    let mut quote: Option<char> = None;
    for c in template.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => current.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                in_token = true;
            }
            None if c.is_whitespace() => {
                if in_token {
                    tokens.push(std::mem::take(&mut current));
                    in_token = false;
                }
            }
            None => {
                current.push(c);
                in_token = true;
            }
        }
    }
    if quote.is_some() {
        bail!("The {noun} arguments have an unclosed quote.");
    }
    if in_token {
        tokens.push(current);
    }
    if tokens.len() > MAX_TEMPLATE_TOKENS {
        bail!("The {noun} arguments have too many parts (at most {MAX_TEMPLATE_TOKENS}).");
    }
    Ok(tokens)
}

fn substitute(token: &str, rom: &str, romdir: &str, romname: &str) -> (String, bool) {
    let mut out = String::with_capacity(token.len() + rom.len());
    let mut used_rom = false;
    let mut rest = token;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let (value, len) = if tail.starts_with("{romdir}") {
            (romdir, "{romdir}".len())
        } else if tail.starts_with("{romname}") {
            (romname, "{romname}".len())
        } else if tail.starts_with("{rom}") {
            used_rom = true;
            (rom, "{rom}".len())
        } else {
            ("{", 1)
        };
        out.push_str(value);
        rest = &tail[len..];
    }
    out.push_str(rest);
    (out, used_rom)
}

pub fn build_emulator_argv(template: &str, rom: &Path) -> Result<Vec<String>> {
    let rom_text = rom.to_string_lossy();
    let romdir = rom
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let romname = rom
        .file_stem()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut used_rom = false;
    let mut argv = Vec::new();
    for token in tokenize_template(template)? {
        if token == "{romname}" && (romname.starts_with('-') || romname.starts_with('/')) {
            bail!("The game file name \"{romname}\" starts with \"-\" or \"/\", so it can't be passed on its own as {{romname}}. Rename the file or change the emulator arguments.");
        }
        let (arg, used) = substitute(&token, &rom_text, &romdir, &romname);
        used_rom |= used;
        argv.push(arg);
    }
    if !used_rom {
        argv.push(rom_text.into_owned());
    }
    Ok(argv)
}

const PLACEHOLDERS: [&str; 3] = ["{rom}", "{romdir}", "{romname}"];
const SHELL_CHARACTERS: [char; 7] = ['&', '|', '<', '>', '^', '%', '`'];

const DEBUGGING_OPTIONS: [&str; 16] = [
    "inspect",
    "remote-debugging",
    "gpu-launcher",
    "no-sandbox",
    "load-extension",
    "disable-web-security",
    "renderer-cmd-prefix",
    "js-flags",
    "browser-subprocess-path",
    "proxy-server",
    "proxy-pac-url",
    "host-rules",
    "host-resolver-rules",
    "ignore-certificate-errors",
    "disable-gpu-sandbox",
    "require",
];

pub(crate) fn check_no_debugging_options(template: &str, noun: &str) -> Result<()> {
    for token in tokenize_arguments(template, noun)? {
        if let Some(option) = token.split('=').find_map(debugging_option) {
            bail!("The {noun} argument \"{token}\" is not allowed: {option} options can run other programs or open the {noun} to remote control.");
        }
    }
    Ok(())
}

fn debugging_option(piece: &str) -> Option<String> {
    let lower = piece.trim().to_ascii_lowercase();
    let name = lower
        .strip_prefix("--")
        .or_else(|| lower.strip_prefix('-'))
        .or_else(|| lower.strip_prefix('/'))?;
    let refused =
        DEBUGGING_OPTIONS.iter().any(|o| name.starts_with(o)) || name.contains("cmd-prefix");
    refused.then(|| format!("--{name}"))
}

pub fn check_template(template: &str, executable: &str) -> Result<()> {
    check_arguments(
        template,
        executable,
        &PLACEHOLDERS,
        "emulator",
        r"cores\snes9x_libretro.dll",
    )
}

pub(crate) fn check_arguments(
    template: &str,
    executable: &str,
    placeholders: &[&str],
    noun: &str,
    example: &str,
) -> Result<()> {
    if template.chars().any(char::is_control) {
        bail!("The {noun} arguments can't contain tabs, line breaks or other control characters.");
    }
    if let Some(c) = template.chars().find(|c| SHELL_CHARACTERS.contains(c)) {
        bail!("The {noun} arguments can't contain \"{c}\". Arguments are passed to the {noun} directly, without a command prompt.");
    }
    if let Some(c) = template
        .chars()
        .find(|c| !(c.is_ascii_graphic() || *c == ' ' || c.is_alphanumeric()))
    {
        bail!(
            "The {noun} arguments can't contain \"{c}\" (U+{:04X}). Use plain ASCII punctuation.",
            c as u32
        );
    }
    let folder = Path::new(executable)
        .parent()
        .and_then(|p| crate::tracker::normalize_path(&p.to_string_lossy()))
        .ok_or_else(|| anyhow!("The {noun} executable must be a full path to an .exe file."))?;
    check_no_debugging_options(template, noun)?;
    for token in tokenize_arguments(template, noun)? {
        for piece in token.split(['=', ';', ',']) {
            check_template_piece(piece, &folder, placeholders, noun).map_err(|reason| {
                anyhow!("The {noun} argument \"{token}\" is not allowed: {reason} Paths in the arguments must be inside the {noun}'s folder, like {example}.")
            })?;
        }
    }
    Ok(())
}

fn check_template_piece(
    piece: &str,
    folder: &str,
    placeholders: &[&str],
    noun: &str,
) -> Result<(), String> {
    let is_separator = |c: char| c == '\\' || c == '/';
    let climbs = || piece.split(is_separator).any(|s| s.trim_end() == "..");
    if piece.is_empty() {
        return Ok(());
    }
    if placeholders.iter().any(|p| piece.starts_with(p)) {
        return if climbs() {
            Err("it leaves the game's folder with \"..\".".into())
        } else {
            Ok(())
        };
    }
    if piece.starts_with(['-', '/', '@']) && placeholders.iter().any(|p| piece.contains(p)) {
        return Err(format!(
            "it glues the game file to an option (\"-L{}\") or to \"@\".",
            placeholders[0]
        ));
    }
    if piece.contains(r"\\") || piece.contains("//") {
        return Err("it names a network location.".into());
    }
    if piece.contains(':') {
        let bytes = piece.as_bytes();
        let absolute = bytes.len() > 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && is_separator(bytes[2] as char)
            && !piece[2..].contains(':');
        if !absolute {
            return Err("it has a \":\" that isn't part of a full path.".into());
        }
        return match crate::tracker::normalize_path(piece) {
            Some(key) if !climbs() && crate::tracker::is_within(folder, &key) => Ok(()),
            _ => Err(format!("it points outside the {noun}'s folder.")),
        };
    }
    if !piece.contains(is_separator) {
        return Ok(());
    }
    if is_slash_option(piece) {
        return Ok(());
    }
    let first = piece.chars().next().unwrap_or(' ');
    if !(first.is_alphanumeric() || first == '_' || first == '.') {
        return Err(format!("it is not a path inside the {noun}'s folder."));
    }
    if climbs() {
        return Err(format!("it leaves the {noun}'s folder with \"..\"."));
    }
    Ok(())
}

fn is_slash_option(piece: &str) -> bool {
    let mut rest = piece.chars();
    rest.next() == Some('/')
        && rest.next().is_some_and(|c| c.is_ascii_alphabetic())
        && rest.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

pub(crate) fn first_relative_path(argv: &[String]) -> Option<&str> {
    argv.iter().map(String::as_str).find(|token| {
        token.split(['=', ';', ',']).any(|piece| {
            piece.contains(['\\', '/']) && !piece.contains(':') && !is_slash_option(piece)
        })
    })
}

pub fn emulator_for_route(
    profiles: &[EmulatorProfile],
    route: &GameRoute,
) -> Result<EmulatorProfile> {
    if let Some(profile) = route
        .emulator_id
        .as_deref()
        .and_then(|id| profiles.iter().find(|p| p.id == id))
    {
        return Ok(profile.clone());
    }
    route
        .system
        .as_deref()
        .and_then(|s| emulators::default_for_system(profiles, s))
        .cloned()
        .ok_or_else(|| {
            anyhow!("No emulator is set up for this game. Add an emulator folder or choose an emulator for it.")
        })
}

pub fn prepare_emulator_launch(
    profile: &EmulatorProfile,
    route: &GameRoute,
) -> Result<(PathBuf, Vec<String>, PathBuf)> {
    if !profile.enabled {
        bail!(
            "{} is disabled. Enable it in Settings or choose another emulator.",
            profile.name
        );
    }
    if emulators::needs_configuration(profile) {
        bail!(
            "{} needs to be configured first: edit its arguments (replace CORE_NAME with a core).",
            profile.name
        );
    }
    let exe = Path::new(&profile.executable);
    if !exe.is_absolute() || !profile.executable.to_lowercase().ends_with(".exe") {
        bail!(
            "{}'s executable must be a full path to an .exe file.",
            profile.name
        );
    }
    if !exe.is_file() {
        bail!(
            "{}'s executable was not found: {}",
            profile.name,
            profile.executable
        );
    }
    let rom = Path::new(&route.launch_target);
    if !rom.is_absolute() || crate::tracker::normalize_path(&route.launch_target).is_none() {
        bail!("The game file path is not a full path.");
    }
    if !rom.exists() {
        bail!("The game file was not found: {}", route.launch_target);
    }
    check_no_debugging_options(&profile.args, "emulator")?;
    let argv = build_emulator_argv(&profile.args, rom)?;
    let cwd = exe
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| anyhow!("{}'s folder is invalid.", profile.name))?;
    Ok((exe.to_path_buf(), argv, cwd))
}

#[derive(Debug, PartialEq)]
pub enum LocalLaunch {
    Exe(PathBuf),
    Shortcut(PathBuf),
    Uri(String),
}

pub fn check_launcher_shortcut(
    target: &str,
    confirmations: &HashMap<String, (String, String)>,
) -> Result<()> {
    let lower = target.to_lowercase();
    let path = Path::new(target);
    if !(lower.ends_with(".lnk") || lower.ends_with(".url")) || path.is_dir() {
        return Ok(());
    }
    match classify_shortcut(path, confirmations) {
        ShortcutKind::Exe(_) | ShortcutKind::Uri(_) | ShortcutKind::Confirmed => Ok(()),
        ShortcutKind::NeedsConfirmation { target, arguments } => bail!(
            "This shortcut runs {target} {arguments}, which you haven't confirmed (or it changed since you did). Rescan the launcher's games folder, or add the game again, and confirm it under Review."
        ),
        ShortcutKind::Invalid(reason) => bail!("{reason}"),
        ShortcutKind::Unreadable => bail!("The shortcut was not found or can't be read."),
    }
}

pub fn local_launch(
    target: &str,
    confirmations: &HashMap<String, (String, String)>,
) -> Result<LocalLaunch> {
    let link = validate_launch_uri(target);
    if let Ok(uri) = link {
        return Ok(LocalLaunch::Uri(uri));
    }
    require_drive_path(target, link)?;
    let lower = target.to_lowercase();
    if lower.ends_with(".exe") {
        if !emulators::executable_ok(target) {
            bail!("The game's executable was not found: {target}");
        }
        return Ok(LocalLaunch::Exe(PathBuf::from(target)));
    }
    if lower.ends_with(".lnk") {
        let path = Path::new(target);
        return match classify_shortcut(path, confirmations) {
            ShortcutKind::Exe(exe) => Ok(LocalLaunch::Exe(exe)),
            ShortcutKind::Confirmed => Ok(LocalLaunch::Shortcut(path.to_path_buf())),
            ShortcutKind::NeedsConfirmation { target, arguments } => bail!(
                "This shortcut changed since you confirmed it (it now runs {target} {arguments}). Rescan and confirm it again in Review."
            ),
            ShortcutKind::Invalid(reason) => bail!("{reason}"),
            ShortcutKind::Unreadable => bail!("The shortcut was not found or can't be read."),
            ShortcutKind::Uri(_) => bail!("This shortcut can't be started."),
        };
    }
    bail!("This game can only start an .exe, a confirmed shortcut or a store link. Add it again with \"Add local game\".")
}

#[derive(Debug, PartialEq)]
pub enum StoreLaunch {
    Link(String),
    AppsFolder,
    Path(PathBuf),
}

pub fn store_launch(target: &str) -> Result<StoreLaunch> {
    let link = validate_launch_uri(target);
    if let Ok(uri) = link {
        return Ok(StoreLaunch::Link(uri));
    }
    if target.starts_with("shell:AppsFolder\\") {
        return Ok(StoreLaunch::AppsFolder);
    }
    require_drive_path(target, link)?;
    let path = resolve(target);
    if !path.exists() {
        bail!("Launch target was not found.");
    }
    Ok(StoreLaunch::Path(path))
}

fn is_rom_route(route: &GameRoute) -> bool {
    route.source_id == local::ROM_SOURCE || route.emulator_id.is_some()
}

async fn launch_local_exe(path: &Path, args: &[String]) -> Result<()> {
    match spawn_detached_in(path, args, path.parent()) {
        Ok(_) => Ok(()),
        Err(e) if e.raw_os_error() == Some(740) && args.is_empty() => {
            shell_open(path.to_string_lossy().into_owned()).await
        }
        Err(e) if e.raw_os_error() == Some(740) => bail!(
            "{} needs administrator rights, and Windows can't pass launch options that way. Remove this route's launch options on the game page, or start the game as administrator yourself.",
            path.display()
        ),
        Err(e) => Err(anyhow!("Could not start {}: {e}", path.display())),
    }
}

pub(crate) fn track_started_process(
    state: &AppState,
    game_id: &str,
    pid: u32,
    exe: &Path,
) -> Result<()> {
    track_launched(state, game_id, pid, exe, false)
}

pub(crate) fn track_started_emulator(
    state: &AppState,
    game_id: &str,
    pid: u32,
    exe: &Path,
) -> Result<()> {
    track_launched(state, game_id, pid, exe, true)
}

fn track_launched(state: &AppState, game_id: &str, pid: u32, exe: &Path, rom: bool) -> Result<()> {
    let settings = db::get_settings(&state.db.lock())?;
    let exe = exe.to_string_lossy();
    let watching = if rom {
        state
            .tracker
            .watch_rom_process(game_id, pid, &exe, &settings)
    } else {
        state.tracker.watch_process(game_id, pid, &exe, &settings)
    };
    if !watching {
        db::mark_game_played(&state.db.lock(), game_id, now_ms())?;
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum LaunchOutcome {
    Started,
    #[serde(rename_all = "camelCase")]
    Waiting {
        pending_id: String,
        launcher_id: String,
        launcher_name: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LauncherWait {
    IfNotRunning,
    Never,
}

async fn launcher_program_running(program: &Path) -> bool {
    if !cfg!(windows) {
        return true;
    }
    match on_thread(crate::platform::running_processes).await {
        Ok(Ok(processes)) => launchers::program_running(&processes, program),
        Ok(Err(e)) => {
            log::warn!("Could not check whether the launcher is running: {e:#}");
            true
        }
        Err(e) => {
            log::warn!("Could not check whether the launcher is running: {e:#}");
            true
        }
    }
}

pub fn direct_route(
    game: &Game,
    route: &GameRoute,
    confirmations: &HashMap<String, (String, String)>,
) -> Result<GameRoute> {
    let target = route.launch_target.as_str();
    if !emulators::drive_path_ok(target) || target.chars().any(char::is_control) {
        bail!("This game's target is not a file, so it can't be started directly. Set its launcher to start games through it, or add the game again from its file.");
    }
    let path = Path::new(target);
    if path.is_dir() {
        bail!("This game's target is a folder ({target}), and GameLobbies only starts a game directly from a file: its .exe, a shortcut or a ROM. Link the game to its .exe or ROM file instead, or set its launcher to start games through it.");
    }
    let key = crate::tracker::normalize_path(target);
    let own = game.routes.iter().find(|r| {
        (r.source_id == local::LOCAL_SOURCE || r.source_id == local::ROM_SOURCE)
            && key.is_some()
            && crate::tracker::normalize_path(&r.launch_target) == key
    });
    let mut direct = match own {
        Some(own) => own.clone(),
        None => match local::folder_format_system(path) {
            Some(system) => GameRoute {
                source_id: local::ROM_SOURCE.into(),
                store: "Emulator".into(),
                launch_target: target.to_string(),
                system: Some(system.id.into()),
                ..Default::default()
            },
            None => match local::game_for_file(path, confirmations)? {
                local::LocalFile::Game(g) => g
                    .routes
                    .into_iter()
                    .next()
                    .ok_or_else(|| anyhow!("This game's file can't be started."))?,
                local::LocalFile::NeedsConfirmation(_) => bail!(
                    "This shortcut runs a program with arguments you haven't confirmed (or it changed since you did). Rescan the launcher's games folder, or add the game again, and confirm it under Review."
                ),
            },
        },
    };
    if let Ok(uri) = validate_launch_uri(&direct.launch_target) {
        if !crate::validation::renderer_link_ok(&uri) {
            bail!("This internet shortcut opens a link GameLobbies doesn't start directly: only a store's plain game link (like steam://rungameid/400) is allowed. Add the game from its store instead.");
        }
    }
    if non_empty(&route.launch_args).is_some() {
        if is_rom_route(&direct) {
            bail!("Launch options don't apply to ROMs started with an emulator; remove them under Launch options.");
        }
        let same = crate::tracker::normalize_path(&direct.launch_target)
            .is_some_and(|d| crate::tracker::normalize_path(&route.launch_target) == Some(d));
        if !same {
            bail!("Confirm this route's launch options again on its game page.");
        }
    }
    direct.launch_args = route.launch_args.clone();
    direct.installed = route.installed;
    direct.launcher_id = None;
    direct.assigned = None;
    Ok(direct)
}

pub fn direct_start(direct: &GameRoute, profiles: &[EmulatorProfile]) -> launchers::DirectStart {
    if is_rom_route(direct) {
        launchers::DirectStart::Rom {
            emulator: emulator_for_route(profiles, direct).ok().map(|p| p.name),
        }
    } else {
        launchers::DirectStart::File
    }
}

enum DirectLaunch {
    Emulator(PathBuf, Vec<String>, PathBuf),
    Local(LocalLaunch, Vec<String>),
}

async fn prepare_direct(db: &db::Db, route: &GameRoute) -> Result<DirectLaunch> {
    if is_rom_route(route) {
        let raw = db::emulator_profiles(&db.lock())?;
        let profiles = emulators::refresh_available(raw);
        let profile = emulator_for_route(&profiles, route)?;
        let (exe, argv, cwd) = prepare_emulator_launch(&profile, route)?;
        return Ok(DirectLaunch::Emulator(exe, argv, cwd));
    }
    if route.source_id != local::LOCAL_SOURCE {
        bail!("This game can't be started directly.");
    }
    let args = crate::links::checked_stored_args(&db.lock(), route)?;
    let confirmations = db::shortcut_confirmations(&db.lock())?;
    let owned = route.launch_target.clone();
    let how = on_thread(move || local_launch(&owned, &confirmations)).await??;
    Ok(DirectLaunch::Local(how, args))
}

async fn start_direct(
    state: &AppState,
    game_id: &str,
    route: &GameRoute,
    launch: DirectLaunch,
) -> Result<()> {
    match launch {
        DirectLaunch::Emulator(exe, argv, cwd) => {
            let pid = spawn_detached_in(&exe, &argv, Some(&cwd))
                .map_err(|e| anyhow!("Could not start {}: {e}", exe.display()))?;
            track_started_emulator(state, game_id, pid, &exe)
        }
        DirectLaunch::Local(how, args) => {
            match how {
                LocalLaunch::Exe(exe) => launch_local_exe(&exe, &args).await?,
                LocalLaunch::Shortcut(lnk) => {
                    shell_open(lnk.to_string_lossy().into_owned()).await?
                }
                LocalLaunch::Uri(uri) => shell_open(uri).await?,
            }
            watch_game(state, game_id, route)
        }
    }
}

pub(crate) fn watch_game(state: &AppState, game_id: &str, route: &GameRoute) -> Result<()> {
    if route.installed != Some(false) {
        let settings = db::get_settings(&state.db.lock())?;
        let watching = state.tracker.watch(&state.db, game_id, &settings);
        if !watching {
            db::mark_game_played(&state.db.lock(), game_id, now_ms())?;
        }
    }
    Ok(())
}

fn direct_error(e: anyhow::Error, direct: &GameRoute) -> anyhow::Error {
    if !is_rom_route(direct) || !e.to_string().starts_with("No emulator is set up") {
        return e;
    }
    let file = Path::new(&direct.launch_target)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| direct.launch_target.clone());
    match direct.system.as_deref().and_then(crate::catalog::system) {
        Some(system) => anyhow!(
            "No emulator is set up for {file} ({}). Add one under Settings → Emulators, then press Play again.",
            system.name
        ),
        None => anyhow!(
            "No emulator fits {file}: its system can't be told from its folders or its extension. Put it in a folder named after its system (like \"PS2\"), or add the game from Add local game and choose an emulator for it."
        ),
    }
}

async fn launch_open_first(
    state: &AppState,
    game: &Game,
    route: &GameRoute,
    launcher: &launchers::CustomLauncher,
    wait: LauncherWait,
) -> Result<LaunchOutcome> {
    let open = launchers::prepare_open_first(launcher, route)?;
    let confirmations = db::shortcut_confirmations(&state.db.lock())?;
    let (owned_game, owned_route) = (game.clone(), route.clone());
    let direct =
        on_thread(move || direct_route(&owned_game, &owned_route, &confirmations)).await??;
    let launch = prepare_direct(&state.db, &direct)
        .await
        .map_err(|e| direct_error(e, &direct))?;
    let command_script = launchers::is_command_script(&launcher.executable);
    if command_script && !launchers::is_confirmed(&state.db.lock(), launcher)? {
        bail!(
            "{}'s .cmd file changed or has not been confirmed. Open Settings → Custom launchers, edit it and save to review it again.",
            launcher.name
        );
    }
    if wait == LauncherWait::IfNotRunning
        && (command_script || !launcher_program_running(&open.program).await)
    {
        if command_script {
            crate::platform::shell_open_in(
                open.program.to_string_lossy().into_owned(),
                open.cwd.to_string_lossy().into_owned(),
            )
            .await?;
        } else {
            spawn_detached_in(&open.program, &[], Some(&open.cwd))
                .map_err(|e| anyhow!("Could not start {}: {e}", open.program.display()))?;
        }
        let pending_id = state
            .pending_launches
            .begin(crate::pending_launch::Pending {
                game_id: game.id.clone(),
                launcher_id: launcher.id.clone(),
                launcher_name: launcher.name.clone(),
                program: launcher.executable.clone(),
                start_mode: launcher.start_mode,
                route: route.clone(),
            });
        return Ok(LaunchOutcome::Waiting {
            pending_id,
            launcher_id: launcher.id.clone(),
            launcher_name: launcher.name.clone(),
        });
    }
    start_direct(state, &game.id, &direct, launch).await?;
    Ok(LaunchOutcome::Started)
}

pub async fn launch_game(
    app: &AppHandle,
    game: &Game,
    route_index: usize,
    wait: LauncherWait,
) -> Result<LaunchOutcome> {
    let route = game
        .routes
        .get(route_index)
        .ok_or_else(|| anyhow!("No launch route is configured."))?;
    let state = app.state::<AppState>();
    if state.save_backups.restoring(&game.id) {
        bail!("This game's saves are being restored. Try again when that has finished.");
    }
    if wait == LauncherWait::IfNotRunning
        && crate::game_shortcuts::play(&state, &game.id, route).await?
    {
        return Ok(LaunchOutcome::Started);
    }
    if let Some(launcher_id) = launchers::launcher_id_of(route) {
        let launcher = launchers::get(&state.db.lock(), launcher_id)?.ok_or_else(|| {
            anyhow!("This game's launcher was deleted. Add the game again to another launcher.")
        })?;
        if launcher.start_mode == launchers::StartMode::OpenFirst {
            return launch_open_first(&state, game, route, &launcher, wait).await;
        }
        if wait == LauncherWait::Never {
            bail!(
                "{} changed since you pressed Play. Press Play again.",
                launcher.name
            );
        }
        let confirmations = db::shortcut_confirmations(&state.db.lock())?;
        let target = route.launch_target.clone();
        on_thread(move || check_launcher_shortcut(&target, &confirmations)).await??;
        let launch = launchers::prepare_launch(&launcher, route)?;
        let argv = crate::links::launcher_launch_argv(&state.db.lock(), &launcher, route, &launch)?;
        let pid = spawn_detached_in(&launch.program, &argv, Some(&launch.cwd))
            .map_err(|e| anyhow!("Could not start {}: {e}", launch.program.display()))?;
        track_started_process(&state, &game.id, pid, &launch.program)?;
        return Ok(LaunchOutcome::Started);
    }
    if is_rom_route(route) || route.source_id == local::LOCAL_SOURCE {
        let launch = prepare_direct(&state.db, route).await?;
        start_direct(&state, &game.id, route, launch).await?;
        return Ok(LaunchOutcome::Started);
    }
    let target = route.launch_target.as_str();
    if is_owned_only(target) {
        bail!(owned_only_message(&game.title, &route.store, target));
    }
    match store_launch(target)? {
        StoreLaunch::Link(uri) => shell_open(uri).await?,
        StoreLaunch::AppsFolder => {
            let windows_dir = std::env::var_os("SystemRoot")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
            spawn_detached(&windows_dir.join("explorer.exe"), &[target.to_string()])?;
        }
        StoreLaunch::Path(path) => match non_empty(&route.launch_args) {
            Some(args) => {
                if route.source_id == "epic" {
                    bail!("This Epic Games entry still uses Legendary, which is no longer supported. Restart GameLobbies to switch it to the Epic Games Launcher.");
                }
                let args = parse_launch_arguments(Some(args));
                match spawn_detached_in(&path, &args, path.parent()) {
                    Ok(_) => {}
                    Err(e) if e.raw_os_error() == Some(740) => {
                        crate::platform::shell_open_with(path, &args).await?
                    }
                    Err(e) => bail!("Could not start {}: {e}", path.display()),
                }
            }
            None => {
                let folder = path
                    .parent()
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .into_owned();
                crate::platform::shell_open_in(path.to_string_lossy().into_owned(), folder).await?
            }
        },
    }
    watch_game(&state, &game.id, route)?;
    Ok(LaunchOutcome::Started)
}

#[cfg(test)]
#[path = "launch.tests.rs"]
pub(crate) mod tests;
