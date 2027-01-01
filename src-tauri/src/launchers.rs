// Custom launchers: programs the user sets up to start some of their games (route `sourceId`
// `launcher:<id>`, store `Custom`). The renderer is untrusted.
// Paths are set only from a native-picker result (`picks`) or kept as stored; the renderer never
// sends one. Program: an absolute local `.exe`, or for `openFirst` a user-picked `.cmd` script bound
// to its confirmation by content hash. Arguments follow the emulator rules (`launch::check_arguments`)
// and the only placeholder is `{target}`, as a whole argument. Launches never use a shell: every
// template token is one argv entry. Targets are checked again at every launch. Changing what runs
// (program, start mode) is confirmed natively (`needs_confirmation`). A label-only launcher (no
// program) never runs a `launcher:<id>` route. Icons: a built-in name or an image copied into the
// covers folder (magic bytes, size cap, never SVG), referenced by bare file name.

use crate::db;
use crate::emulators::{drive_path_ok, executable_path_ok};
use crate::launch::{check_arguments, tokenize_arguments};
use crate::localscan::key_of;
use crate::types::{now_ms, Game, GamePatch, GameRoute};
use anyhow::{anyhow, bail, Result};
use regex::Regex;
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

pub const SOURCE_PREFIX: &str = "launcher:";
pub const TARGET: &str = "{target}";
pub const MAX_IDENTIFIER_CHARS: usize = 200;
pub const MAX_NAME_CHARS: usize = 64;
pub const MAX_TEMPLATE_CHARS: usize = 2_048;
pub const MAX_ICON_BYTES: u64 = 5 * 1024 * 1024;
pub const MAX_LAUNCHERS: usize = 200;
const MAX_COMMAND_SCRIPT_BYTES: u64 = 1_048_576;

pub const BUILTIN_ICONS: [&str; 24] = [
    "gamepad-2",
    "joystick",
    "rocket",
    "swords",
    "sword",
    "shield",
    "crown",
    "castle",
    "ghost",
    "skull",
    "bot",
    "puzzle",
    "dices",
    "trophy",
    "star",
    "heart",
    "flame",
    "zap",
    "car",
    "terminal",
    "code",
    "wrench",
    "package",
    "folder",
];

const ICON_RULES: crate::art::ImageRules = crate::art::ImageRules {
    extensions: &["png", "jpg", "jpeg", "webp", "gif"],
    kinds: "PNG, JPEG, WebP or GIF",
    max_bytes: MAX_ICON_BYTES,
};

static ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_-]{1,64}$").unwrap());
static COLOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^#[0-9A-Fa-f]{6}$").unwrap());
static ICON_FILE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^launcher-icon-[0-9a-f]{32}\.(png|jpg|webp|gif)$").unwrap());

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetKind {
    File,
    Folder,
    Identifier,
}

impl TargetKind {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "file" => Some(Self::File),
            "folder" => Some(Self::Folder),
            "identifier" => Some(Self::Identifier),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Folder => "folder",
            Self::Identifier => "identifier",
        }
    }

    const ORDER: [Self; 3] = [Self::File, Self::Folder, Self::Identifier];

    fn noun(self) -> &'static str {
        match self {
            Self::File => "a file",
            Self::Folder => "a folder",
            Self::Identifier => "an identifier",
        }
    }
}

fn join_or(words: &[String]) -> String {
    let mut out = String::new();
    for word in words {
        out = if out.is_empty() {
            word.clone()
        } else {
            crate::messages::tr("{1} or {2}", &[&out, word])
        };
    }
    out
}

fn kinds_text(kinds: &[TargetKind]) -> String {
    let nouns: Vec<String> = kinds
        .iter()
        .map(|k| match k {
            TargetKind::File => crate::messages::word("file"),
            TargetKind::Folder => crate::messages::word("folder"),
            TargetKind::Identifier => crate::messages::word("store id"),
        })
        .collect();
    match nouns.split_last() {
        None => String::new(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => crate::messages::tr("{1} or {2}", &[&rest.join(", "), last]),
    }
}

pub fn parse_kinds(raw: &[String]) -> Result<Vec<TargetKind>> {
    let mut parsed = Vec::new();
    for name in raw {
        let kind = TargetKind::parse(name).ok_or_else(|| {
            anyhow!("Choose what the launcher's games use: files, folders or identifiers.")
        })?;
        parsed.push(kind);
    }
    let kinds: Vec<TargetKind> = TargetKind::ORDER
        .into_iter()
        .filter(|k| parsed.contains(k))
        .collect();
    if kinds.is_empty() {
        bail!("Choose at least one thing the launcher's games use: files, folders or identifiers.");
    }
    Ok(kinds)
}

pub fn kind_names(kinds: &[TargetKind]) -> Vec<String> {
    kinds.iter().map(|k| k.as_str().to_string()).collect()
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum StartMode {
    #[default]
    Through,
    OpenFirst,
}

pub fn is_command_script(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".cmd")
}

pub fn program_path_ok(path: &str, mode: StartMode) -> bool {
    if is_command_script(path) {
        mode == StartMode::OpenFirst && drive_path_ok(path)
    } else {
        executable_path_ok(path)
    }
}

pub fn command_script_fingerprint(path: &str) -> Option<String> {
    if !is_command_script(path) || !drive_path_ok(path) {
        return None;
    }
    let metadata = std::fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_COMMAND_SCRIPT_BYTES {
        return None;
    }
    let contents = std::fs::read(path).ok()?;
    if contents.len() as u64 > MAX_COMMAND_SCRIPT_BYTES {
        return None;
    }
    Some(format!("{:x}", Sha256::digest(contents)))
}

impl StartMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Through => "through",
            Self::OpenFirst => "openFirst",
        }
    }

    pub fn from_stored(raw: Option<&str>) -> Self {
        match raw {
            Some("openFirst") => Self::OpenFirst,
            _ => Self::Through,
        }
    }

    pub fn is_through(&self) -> bool {
        *self == Self::Through
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CustomLauncher {
    pub id: String,
    pub name: String,
    pub icon_kind: String,
    pub icon_value: String,
    pub color: String,
    pub executable: String,
    pub args_template: String,
    pub target_kind: String,
    #[serde(default)]
    pub target_kinds: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub working_dir: Option<String>,
    #[serde(default, skip_serializing_if = "StartMode::is_through")]
    pub start_mode: StartMode,
    #[serde(default)]
    pub sort_order: i64,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub available: bool,
}

impl CustomLauncher {
    #[cfg(test)]
    pub fn kind(&self) -> Result<TargetKind> {
        Ok(self.kinds()?[0])
    }

    pub fn kinds(&self) -> Result<Vec<TargetKind>> {
        let names = if self.target_kinds.is_empty() {
            std::slice::from_ref(&self.target_kind)
        } else {
            self.target_kinds.as_slice()
        };
        parse_kinds(names).map_err(|_| anyhow!("The launcher's target kinds are invalid."))
    }

    pub fn allows(&self, kind: TargetKind) -> bool {
        self.kinds().is_ok_and(|k| k.contains(&kind))
    }
}

pub fn is_label_only(l: &CustomLauncher) -> bool {
    l.executable.is_empty()
}

pub fn route_launcher(route: &GameRoute) -> Option<&str> {
    launcher_id_of(route).or(route.launcher_id.as_deref().filter(|id| !id.is_empty()))
}

pub fn launcher_id_of(route: &GameRoute) -> Option<&str> {
    route
        .source_id
        .strip_prefix(SOURCE_PREFIX)
        .filter(|id| !id.is_empty())
}

pub fn source_id(launcher_id: &str) -> String {
    format!("{SOURCE_PREFIX}{launcher_id}")
}

pub fn is_launcher_route(route: &GameRoute) -> bool {
    route.source_id.starts_with(SOURCE_PREFIX)
}

pub fn check_id(raw: &str) -> Result<String> {
    let id = raw.trim();
    if !ID.is_match(id) {
        bail!("The launcher id is invalid.");
    }
    Ok(id.to_string())
}

pub fn check_name(raw: &str) -> Result<String> {
    if raw.chars().any(char::is_control) {
        bail!("The launcher name can't contain control characters.");
    }
    let name = raw.trim();
    let len = name.chars().count();
    if len == 0 || len > MAX_NAME_CHARS {
        bail!("The launcher name must be between 1 and {MAX_NAME_CHARS} characters.");
    }
    Ok(name.to_string())
}

pub fn check_color(raw: &str) -> Result<String> {
    if !COLOR.is_match(raw) {
        bail!("The launcher colour must be a hex colour like #4f8cff.");
    }
    Ok(raw.to_ascii_lowercase())
}

pub fn icon_file_ok(name: &str) -> bool {
    ICON_FILE.is_match(name)
}

pub fn check_icon(kind: &str, value: &str) -> Result<()> {
    match kind {
        "builtin" if BUILTIN_ICONS.contains(&value) => Ok(()),
        "builtin" => bail!("Choose one of the built-in icons."),
        "image" if icon_file_ok(value) => Ok(()),
        "image" => {
            bail!("The launcher icon image is not valid. Choose it again with \"Use an image…\".")
        }
        _ => bail!("The launcher icon is invalid."),
    }
}

pub fn check_identifier(raw: &str) -> Result<String> {
    if raw.chars().any(char::is_control) {
        bail!("The identifier can't contain tabs, line breaks or other control characters.");
    }
    let id = raw.trim_matches(' ');
    if id.is_empty() {
        bail!("Enter the game's identifier.");
    }
    if id.chars().count() > MAX_IDENTIFIER_CHARS {
        bail!("The identifier must be at most {MAX_IDENTIFIER_CHARS} characters.");
    }
    if id.contains('\\') || id.contains('/') {
        bail!("The identifier can't contain \"\\\" or \"/\". To use a file or folder, set the launcher's target to File or Folder.");
    }
    let allowed = |c: char| c.is_ascii_alphanumeric() || " ._:@#()'+,!-".contains(c);
    if let Some(c) = id.chars().find(|c| !allowed(*c)) {
        bail!(
            "The identifier can't contain \"{c}\". Use letters, digits, spaces and . _ : @ # ( ) ' + , ! -"
        );
    }
    if id.starts_with('-') {
        bail!("The identifier can't start with \"-\": the launcher would read it as an option.");
    }
    if id.starts_with('@') {
        bail!("The identifier can't start with \"@\": the launcher could read it as a file of more arguments.");
    }
    let bytes = id.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        bail!("The identifier can't start like a drive (\"C:\"): the launcher could read it as a file path.");
    }
    if id.contains("..") {
        bail!("The identifier can't contain \"..\".");
    }
    Ok(id.to_string())
}

pub fn target_shape_ok(kind: TargetKind, target: &str) -> bool {
    match kind {
        TargetKind::File | TargetKind::Folder => {
            !target.chars().any(char::is_control) && drive_path_ok(target)
        }
        TargetKind::Identifier => check_identifier(target).is_ok_and(|id| id == target),
    }
}

pub fn route_target_ok(target: &str) -> bool {
    target_shape_ok(TargetKind::File, target) || target_shape_ok(TargetKind::Identifier, target)
}

pub fn check_target_any(kinds: &[TargetKind], target: &str) -> Result<()> {
    let fitting: Vec<TargetKind> = kinds
        .iter()
        .copied()
        .filter(|k| target_shape_ok(*k, target))
        .collect();
    if fitting.is_empty() {
        let nouns: Vec<&str> = kinds.iter().map(|k| k.noun()).collect();
        bail!(
            "This game's target doesn't fit the launcher (it expects {}). Add the game again.",
            nouns.join(" or ")
        );
    }
    let mut first = None;
    for kind in fitting {
        match check_target(kind, target) {
            Ok(()) => return Ok(()),
            Err(e) => {
                first.get_or_insert(e);
            }
        }
    }
    Err(first.unwrap_or_else(|| anyhow!("This game's target doesn't fit the launcher.")))
}

pub fn check_target(kind: TargetKind, target: &str) -> Result<()> {
    if !target_shape_ok(kind, target) {
        bail!(
            "This game's target doesn't fit the launcher (it expects {}). Add the game again.",
            kind.noun()
        );
    }
    let path = Path::new(target);
    match kind {
        TargetKind::File if !path.is_file() => bail!("The game's file was not found: {target}"),
        TargetKind::Folder if !path.is_dir() => bail!("The game's folder was not found: {target}"),
        _ => Ok(()),
    }
}

pub fn check_launcher_template(template: &str, executable: &str) -> Result<()> {
    if template.chars().count() > MAX_TEMPLATE_CHARS {
        bail!("The launcher arguments must be at most {MAX_TEMPLATE_CHARS} characters.");
    }
    check_arguments(
        template,
        executable,
        &[TARGET],
        "launcher",
        r"plugins\settings.ini",
    )?;
    for token in tokenize_arguments(template, "launcher")? {
        if token != TARGET && (token.contains('{') || token.contains('}')) {
            bail!("The launcher argument \"{token}\" is not allowed: {{target}} must be an argument on its own (like --start {{target}}), and no other placeholders exist.");
        }
    }
    Ok(())
}

pub fn build_argv(template: &str, target: &str) -> Result<Vec<String>> {
    let mut argv = Vec::new();
    let mut used = false;
    for token in tokenize_arguments(template, "launcher")? {
        if token == TARGET {
            argv.push(target.to_string());
            used = true;
        } else if token.contains('{') || token.contains('}') {
            bail!("The launcher argument \"{token}\" is not allowed.");
        } else {
            argv.push(token);
        }
    }
    if !used {
        argv.push(target.to_string());
    }
    Ok(argv)
}

pub fn validate(mut l: CustomLauncher) -> Result<CustomLauncher> {
    l.id = check_id(&l.id)?;
    l.name = check_name(&l.name)?;
    check_icon(&l.icon_kind, &l.icon_value)?;
    l.color = check_color(&l.color)?;
    l.executable = l.executable.trim().to_string();
    let kinds = l.kinds()?;
    if !l.target_kinds.is_empty()
        && TargetKind::parse(&l.target_kind).is_none_or(|k| !kinds.contains(&k))
    {
        bail!("The launcher's target kinds are invalid.");
    }
    l.target_kinds = kind_names(&kinds);
    l.target_kind = kinds[0].as_str().into();
    if is_label_only(&l) {
        if !l.args_template.trim().is_empty() || l.working_dir.is_some() {
            bail!("A launcher without a program can't have arguments or a working folder.");
        }
        if l.start_mode != StartMode::Through {
            bail!("A launcher without a program has nothing to open first.");
        }
        l.args_template = String::new();
    } else {
        if l.start_mode == StartMode::OpenFirst && kinds.contains(&TargetKind::Identifier) {
            bail!("A launcher that is opened first starts each game directly from its own file, so its games can't use identifiers. Turn off Identifier, or choose \"Start games through it\".");
        }
        if l.executable.chars().any(char::is_control)
            || !program_path_ok(&l.executable, l.start_mode)
        {
            bail!(
                r"Choose a full path to an .exe file, or a .cmd script for an open-first launcher, on a local drive."
            );
        }
        let template_program = if is_command_script(&l.executable) {
            Path::new(&l.executable).with_extension("exe")
        } else {
            PathBuf::from(&l.executable)
        };
        check_launcher_template(&l.args_template, &template_program.to_string_lossy())?;
    }
    if let Some(dir) = &l.working_dir {
        if dir.chars().any(char::is_control) || !drive_path_ok(dir) {
            bail!("The launcher's working folder must be a full path on a local drive.");
        }
    }
    if !(0..=1_000_000).contains(&l.sort_order) || l.created_at < 0 {
        bail!("The launcher's order or date is invalid.");
    }
    l.available = false;
    Ok(l)
}

#[derive(Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LauncherInput {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    pub icon_kind: String,
    pub icon_value: String,
    pub color: String,
    #[serde(default)]
    pub args_template: String,
    #[serde(default)]
    pub target_kind: String,
    #[serde(default)]
    pub target_kinds: Vec<String>,
    pub working_dir: String,
    #[serde(default)]
    pub use_executable_pick: bool,
    #[serde(default)]
    pub no_program: bool,
    #[serde(default)]
    pub use_folder_pick: bool,
    #[serde(default)]
    pub start_mode: Option<StartMode>,
}

pub struct SaveContext<'a> {
    pub stored: Option<&'a CustomLauncher>,
    pub executable_pick: Option<String>,
    pub folder_pick: Option<String>,
    pub has_games: bool,
    pub used_kinds: Vec<TargetKind>,
    pub icon_exists: &'a dyn Fn(&str) -> bool,
}

pub struct Accepted {
    pub launcher: CustomLauncher,
    pub used_executable_pick: bool,
    pub used_folder_pick: bool,
}

pub fn accept_renderer_launcher(input: LauncherInput, ctx: SaveContext<'_>) -> Result<Accepted> {
    let stored = ctx.stored;
    if input.id.is_some() && stored.is_none() {
        bail!("That launcher no longer exists.");
    }
    let kind_input = if input.target_kinds.is_empty() {
        vec![input.target_kind.clone()]
    } else {
        input.target_kinds.clone()
    };
    let kinds = parse_kinds(&kind_input)?;
    if let Some(s) = stored {
        if ctx.has_games && is_label_only(s) != input.no_program {
            bail!("This launcher already has games or games folders, so its program can't be added or removed. Create another launcher instead.");
        }
        if let Some(missing) = ctx.used_kinds.iter().find(|k| !kinds.contains(k)) {
            bail!(
                "Some of this launcher's games use {}, so that can't be turned off. Remove those games first or create another launcher.",
                match missing {
                    TargetKind::File => "files",
                    TargetKind::Folder => "folders",
                    TargetKind::Identifier => "identifiers",
                }
            );
        }
    }
    if input.no_program {
        if !input.args_template.trim().is_empty() || input.working_dir != "executable" {
            bail!("A launcher without a program can't have arguments or a working folder.");
        }
        if input.start_mode == Some(StartMode::OpenFirst) {
            bail!("A launcher without a program has nothing to open first.");
        }
        check_icon(&input.icon_kind, &input.icon_value)?;
        let unchanged_icon = stored
            .is_some_and(|s| s.icon_kind == input.icon_kind && s.icon_value == input.icon_value);
        if input.icon_kind == "image" && !unchanged_icon && !(ctx.icon_exists)(&input.icon_value) {
            bail!("The icon image was not found. Choose it again with \"Use an image…\".");
        }
        let launcher = validate(CustomLauncher {
            id: match stored {
                Some(s) => s.id.clone(),
                None => uuid::Uuid::new_v4().simple().to_string(),
            },
            name: input.name,
            icon_kind: input.icon_kind,
            icon_value: input.icon_value,
            color: input.color,
            executable: String::new(),
            args_template: String::new(),
            target_kind: kinds[0].as_str().into(),
            target_kinds: kind_names(&kinds),
            working_dir: None,
            start_mode: StartMode::Through,
            sort_order: stored.map_or(0, |s| s.sort_order),
            created_at: stored.map_or_else(now_ms, |s| s.created_at),
            available: false,
        })?;
        return Ok(Accepted {
            launcher,
            used_executable_pick: false,
            used_folder_pick: false,
        });
    }
    let (executable, used_executable_pick) = if input.use_executable_pick {
        let pick = ctx.executable_pick.ok_or_else(|| {
            anyhow!("Choose the launcher's executable again with Browse… (the choice expired).")
        })?;
        (pick, true)
    } else {
        match stored.filter(|s| !is_label_only(s)) {
            Some(s) => (s.executable.clone(), false),
            None => {
                bail!("Choose the launcher's executable with Browse… (it can't be typed in).")
            }
        }
    };
    let (working_dir, used_folder_pick) = match input.working_dir.as_str() {
        "executable" => (None, false),
        "folder" if input.use_folder_pick => {
            let pick = ctx.folder_pick.ok_or_else(|| {
                anyhow!("Choose the working folder again with Browse… (the choice expired).")
            })?;
            (Some(pick), true)
        }
        "folder" => match stored.and_then(|s| s.working_dir.clone()) {
            Some(dir) => (Some(dir), false),
            None => bail!("Choose the working folder with Browse…."),
        },
        _ => bail!("The working folder setting is invalid."),
    };
    check_icon(&input.icon_kind, &input.icon_value)?;
    let unchanged_icon =
        stored.is_some_and(|s| s.icon_kind == input.icon_kind && s.icon_value == input.icon_value);
    if input.icon_kind == "image" && !unchanged_icon && !(ctx.icon_exists)(&input.icon_value) {
        bail!("The icon image was not found. Choose it again with \"Use an image…\".");
    }
    let launcher = validate(CustomLauncher {
        id: match stored {
            Some(s) => s.id.clone(),
            None => uuid::Uuid::new_v4().simple().to_string(),
        },
        name: input.name,
        icon_kind: input.icon_kind,
        icon_value: input.icon_value,
        color: input.color,
        executable,
        args_template: input.args_template,
        target_kind: kinds[0].as_str().into(),
        target_kinds: kind_names(&kinds),
        working_dir,
        start_mode: input
            .start_mode
            .or_else(|| stored.filter(|s| !is_label_only(s)).map(|s| s.start_mode))
            .unwrap_or_default(),
        sort_order: stored.map_or(0, |s| s.sort_order),
        created_at: stored.map_or_else(now_ms, |s| s.created_at),
        available: false,
    })?;
    Ok(Accepted {
        launcher,
        used_executable_pick,
        used_folder_pick,
    })
}

pub fn needs_confirmation(stored: Option<&CustomLauncher>, next: &CustomLauncher) -> bool {
    stored.is_none_or(|s| {
        s.executable != next.executable
            || s.args_template != next.args_template
            || s.kinds().ok() != next.kinds().ok()
            || s.working_dir != next.working_dir
            || s.start_mode != next.start_mode
    })
}

pub fn confirmation_prompt(l: &CustomLauncher) -> Result<String> {
    if is_label_only(l) {
        let name = crate::validation::display_text(&l.name, 80);
        return Ok(crate::messages::tr(
            "Save the launcher \"{1}\"?\n\nIt has no program. Games found in its games folders run directly, like games found in your library folders, and show \"{2}\" as where they are played from. Emulators found there are added to your emulator list with their standard settings.\n\nShortcuts with arguments still need your confirmation under Review before they are added.",
            &[&name, &name],
        ));
    }
    let folder = working_folder(l);
    if l.start_mode == StartMode::OpenFirst {
        let kept = if l.args_template.trim().is_empty() {
            String::new()
        } else {
            crate::messages::tr(
                "\n\nArguments kept for \"Start games through it\" (not used now; one per line, {1} is the game's {2}):\n{3}",
                &[
                    TARGET,
                    &kinds_text(&l.kinds()?),
                    &crate::links::numbered(&build_argv(&l.args_template, TARGET)?),
                ],
            )
        };
        let mut prompt = crate::messages::tr(
            "Save this launcher?

Program:
  {1}

GameLobbies opens this program on its own (no arguments) when you play one of its games and it isn't running, waits until you continue, then starts the game directly from its own file: an .exe or shortcut like a game in your library folders, a ROM with its emulator. Nothing is passed to this program, and the game gets the same checks as when it is started without a launcher.

Any game in your library can then be linked to this launcher without asking again (except another launcher's games, which always ask); it starts the same way, from that game's own file.

Working folder (for the program):
  {2}{3}

Name: {4}

If you give the launcher games folders, they are also searched for emulators, which are added to your emulator list with their standard settings. Save it only if you set it up yourself.",
            &[
                &crate::validation::escape_for_prompt(&l.executable),
                &crate::validation::escape_for_prompt(&folder),
                &kept,
                &crate::validation::display_text(&l.name, 80),
            ],
        );
        if is_command_script(&l.executable) {
            let fingerprint = command_script_fingerprint(&l.executable)
                .ok_or_else(|| anyhow!("The .cmd file is missing or larger than 1 MB."))?;
            prompt.push_str(&crate::messages::tr(
                "\n\nThis .cmd script runs through Windows Command Prompt and can execute commands on your PC. Save only if you wrote or trust it. SHA-256: {1}",
                &[&fingerprint],
            ));
        }
        return Ok(prompt);
    }
    let argv = build_argv(&l.args_template, TARGET)?;
    let nouns: Vec<String> = l
        .kinds()?
        .into_iter()
        .map(|k| match k {
            TargetKind::File => crate::messages::word("file"),
            TargetKind::Folder => crate::messages::word("folder"),
            TargetKind::Identifier => crate::messages::word("identifier"),
        })
        .collect();
    let what = crate::messages::tr("the game's {1}", &[&join_or(&nouns)]);
    let kinds = kinds_text(&l.kinds()?);
    Ok(crate::messages::tr(
        "Save this launcher?\n\nProgram:\n  {1}\n\nAny game in your library can then be linked to this launcher without asking again; it runs this command with that game's own {2}.\n\nArguments (one per line; {3} is {4}):\n{5}\n\nWorking folder:\n  {6}\n\nName: {7}\n\nGameLobbies runs exactly this whenever you play one of this launcher's games. If you give the launcher games folders, they are also searched for emulators, which are added to your emulator list with their standard settings. Save it only if you set it up yourself.",
        &[
            &crate::validation::escape_for_prompt(&l.executable),
            &kinds,
            TARGET,
            &what,
            &crate::links::numbered(&argv),
            &crate::validation::escape_for_prompt(&folder),
            &crate::validation::display_text(&l.name, 80),
        ],
    ))
}

fn working_folder(l: &CustomLauncher) -> String {
    match &l.working_dir {
        Some(dir) => dir.clone(),
        None => Path::new(&l.executable)
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default(),
    }
}

pub fn import_icon(covers_dir: &Path, source: &Path) -> Result<String> {
    crate::art::import_image_as(covers_dir, source, &ICON_RULES, |ext| {
        format!("launcher-icon-{}.{ext}", uuid::Uuid::new_v4().simple())
    })
}

pub fn icon_exists(covers_dir: &Path, name: &str) -> bool {
    icon_file_ok(name)
        && std::fs::symlink_metadata(covers_dir.join(name)).is_ok_and(|m| m.is_file())
}

#[derive(Debug, PartialEq)]
pub struct LauncherLaunch {
    pub program: PathBuf,
    pub argv: Vec<String>,
    pub cwd: PathBuf,
}

pub fn prepare_launch(l: &CustomLauncher, route: &GameRoute) -> Result<LauncherLaunch> {
    if l.start_mode != StartMode::Through {
        bail!(
            "{} is opened first, so its games don't run through its program.",
            l.name
        );
    }
    let program = checked_program(l, route)?;
    check_launcher_template(&l.args_template, &l.executable)?;
    let target = route.launch_target.as_str();
    check_target_any(&l.kinds()?, target)?;
    let argv = build_argv(&l.args_template, target)?;
    let cwd = checked_cwd(l, &program)?;
    Ok(LauncherLaunch { program, argv, cwd })
}

#[derive(Debug, PartialEq)]
pub struct LauncherOpen {
    pub program: PathBuf,
    pub cwd: PathBuf,
}

pub fn prepare_open_first(l: &CustomLauncher, route: &GameRoute) -> Result<LauncherOpen> {
    if l.start_mode != StartMode::OpenFirst {
        bail!("{} runs its games through its program.", l.name);
    }
    let program = checked_program(l, route)?;
    let target = route.launch_target.as_str();
    if target_shape_ok(TargetKind::Identifier, target) {
        bail!(
            "This game uses an identifier, and {} is opened first, which starts games directly from their own file. Set {} to start games through it, or add the game again from its file.",
            l.name,
            l.name
        );
    }
    check_target_any(&l.kinds()?, target)?;
    let cwd = checked_cwd(l, &program)?;
    Ok(LauncherOpen { program, cwd })
}

fn checked_program(l: &CustomLauncher, route: &GameRoute) -> Result<PathBuf> {
    if launcher_id_of(route) != Some(l.id.as_str()) {
        bail!("This game belongs to another launcher.");
    }
    if is_label_only(l) {
        bail!(
            "{} has no program, so it can't start this game. Add the game from {}'s games folder instead.",
            l.name,
            l.name
        );
    }
    if !program_path_ok(&l.executable, l.start_mode) {
        bail!(
            "{} needs a local .exe, or a .cmd file in open-first mode.",
            l.name
        );
    }
    let program = PathBuf::from(&l.executable);
    if !program.is_file() {
        bail!("{}'s executable was not found: {}", l.name, l.executable);
    }
    Ok(program)
}

fn checked_cwd(l: &CustomLauncher, program: &Path) -> Result<PathBuf> {
    match &l.working_dir {
        Some(dir) => {
            if !drive_path_ok(dir) || !Path::new(dir).is_dir() {
                bail!("{}'s working folder was not found: {dir}", l.name);
            }
            Ok(PathBuf::from(dir))
        }
        None => program
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| anyhow!("{}'s folder is invalid.", l.name)),
    }
}

pub fn program_running(processes: &[crate::platform::ProcessInfo], program: &Path) -> bool {
    let Some(want) = crate::tracker::normalize_path(&program.to_string_lossy()) else {
        return false;
    };
    processes
        .iter()
        .any(|p| crate::tracker::normalize_path(&p.path).as_deref() == Some(want.as_str()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssignCandidate {
    pub route_index: usize,
    pub kind: TargetKind,
    pub target: String,
}

pub fn is_assigned(route: &GameRoute) -> bool {
    route.assigned == Some(true)
}

fn route_target_of(route: &GameRoute, kind: TargetKind) -> Vec<String> {
    let text = |v: &Option<String>| v.as_deref().filter(|s| !s.is_empty()).map(str::to_owned);
    let mut found = Vec::new();
    match kind {
        TargetKind::File => found.push(route.launch_target.clone()),
        TargetKind::Folder => {
            found.extend(text(&route.install_path));
            found.push(route.launch_target.clone());
        }
        TargetKind::Identifier => {
            found.extend(text(&route.app_id));
            if is_launcher_route(route) {
                found.push(route.launch_target.clone());
            }
        }
    }
    found.retain(|t| target_shape_ok(kind, t));
    found
}

pub fn assign_candidates(l: &CustomLauncher, game: &Game) -> Vec<AssignCandidate> {
    let kinds = l.kinds().unwrap_or_default();
    let mut out: Vec<AssignCandidate> = Vec::new();
    for (route_index, route) in game.routes.iter().enumerate() {
        if is_assigned(route) {
            continue;
        }
        for kind in &kinds {
            for target in route_target_of(route, *kind) {
                if !out.iter().any(|c| c.kind == *kind && c.target == target) {
                    out.push(AssignCandidate {
                        route_index,
                        kind: *kind,
                        target,
                    });
                }
            }
        }
    }
    out
}

pub fn candidate_exists(c: &AssignCandidate) -> bool {
    check_target(c.kind, &c.target).is_ok()
}

pub fn assign_blocker(l: &CustomLauncher, game: &Game) -> Option<String> {
    if game
        .routes
        .iter()
        .any(|r| route_launcher(r) == Some(l.id.as_str()))
    {
        return Some(format!(
            "{} is already listed under {}.",
            game.title, l.name
        ));
    }
    if game.routes.is_empty() {
        return Some(format!(
            "{} has no way to start yet, so there is nothing to give {}.",
            game.title, l.name
        ));
    }
    None
}

pub fn no_candidate_reason(l: &CustomLauncher, game: &Game) -> String {
    let nouns: Vec<&str> = l
        .kinds()
        .unwrap_or_default()
        .into_iter()
        .map(|k| match k {
            TargetKind::File => "a file",
            TargetKind::Folder => "a folder",
            TargetKind::Identifier => "a store id",
        })
        .collect();
    format!(
        "{} starts games from {}, and none of the ways {} starts now gives one (that exists on this PC). Let {} use other kinds of targets in Settings, or add the game to it with Add game.",
        l.name,
        nouns.join(" or "),
        game.title,
        l.name
    )
}

pub fn assigned_route(l: &CustomLauncher, game: &Game, c: &AssignCandidate) -> Result<GameRoute> {
    if is_label_only(l) {
        bail!(
            "{} has no program, so it doesn't get a route of its own.",
            l.name
        );
    }
    if !l.allows(c.kind) {
        bail!("{}'s games don't use {}.", l.name, c.kind.noun());
    }
    let base = game
        .routes
        .get(c.route_index)
        .filter(|r| !is_assigned(r))
        .ok_or_else(|| anyhow!("That way to start the game no longer exists."))?;
    if !route_target_of(base, c.kind).contains(&c.target) {
        bail!("That target doesn't belong to this game.");
    }
    let path = Path::new(&c.target);
    let (app_id, install_path) = match c.kind {
        TargetKind::Identifier => (None, None),
        TargetKind::File => (
            Some(key_of(path)),
            path.parent().map(|p| p.to_string_lossy().into_owned()),
        ),
        TargetKind::Folder => (Some(key_of(path)), Some(c.target.clone())),
    };
    Ok(GameRoute {
        source_id: source_id(&l.id),
        store: "Custom".into(),
        app_id,
        launch_target: c.target.clone(),
        install_path,
        installed: base.installed,
        assigned: Some(true),
        ..Default::default()
    })
}

pub fn assign(
    l: &CustomLauncher,
    game: &Game,
    candidate: Option<&AssignCandidate>,
    route_index: Option<usize>,
) -> Result<Vec<GameRoute>> {
    if let Some(reason) = assign_blocker(l, game) {
        bail!("{reason}");
    }
    let mut routes = game.routes.clone();
    if is_label_only(l) {
        let free = |r: &GameRoute| route_launcher(r).is_none() && !is_assigned(r);
        let index = match route_index {
            Some(i) => Some(i).filter(|i| routes.get(*i).is_some_and(free)),
            None => routes.iter().position(free),
        }
        .ok_or_else(|| {
            anyhow!(
                "Every way to start {} already shows another launcher.",
                game.title
            )
        })?;
        routes[index].launcher_id = Some(l.id.clone());
        routes[index].assigned = Some(true);
        return Ok(routes);
    }
    let candidate = candidate.ok_or_else(|| anyhow!("{}", no_candidate_reason(l, game)))?;
    routes.insert(0, assigned_route(l, game, candidate)?);
    if routes.len() > 128 {
        bail!("A game can have at most 128 launch routes.");
    }
    Ok(routes)
}

pub fn unassign(game: &Game, launcher_id: &str) -> Option<Vec<GameRoute>> {
    let mut changed = false;
    let mut routes = Vec::with_capacity(game.routes.len());
    for route in &game.routes {
        if !is_assigned(route) {
            routes.push(route.clone());
            continue;
        }
        if launcher_id_of(route) == Some(launcher_id) {
            changed = true;
            continue;
        }
        if !is_launcher_route(route) && route.launcher_id.as_deref() == Some(launcher_id) {
            let mut next = route.clone();
            next.launcher_id = None;
            next.assigned = None;
            routes.push(next);
            changed = true;
            continue;
        }
        routes.push(route.clone());
    }
    changed.then_some(routes)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum DirectStart {
    #[default]
    File,
    Rom {
        emulator: Option<String>,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OpenFirstFacts {
    pub start: DirectStart,
    pub other_launcher: bool,
}

pub fn takes_another_launchers_file(l: &CustomLauncher, base: &GameRoute) -> bool {
    l.start_mode == StartMode::OpenFirst
        && is_launcher_route(base)
        && launcher_id_of(base) != Some(l.id.as_str())
}

#[cfg(test)]
pub fn assign_prompt(
    l: &CustomLauncher,
    game_title: &str,
    c: &AssignCandidate,
    options: &[String],
) -> Result<String> {
    assign_prompt_with(l, game_title, c, options, &OpenFirstFacts::default())
}

pub fn assign_prompt_with(
    l: &CustomLauncher,
    game_title: &str,
    c: &AssignCandidate,
    options: &[String],
    facts: &OpenFirstFacts,
) -> Result<String> {
    if l.start_mode == StartMode::OpenFirst {
        let mut prompt = open_first_assign_prompt(l, game_title, c, options, facts);
        if is_command_script(&l.executable) {
            let fingerprint = command_script_fingerprint(&l.executable)
                .ok_or_else(|| anyhow!("The .cmd file is missing or larger than 1 MB."))?;
            prompt.push_str(&crate::messages::tr(
                "\n\nThis .cmd script runs through Windows Command Prompt and can execute commands on your PC. Save only if you wrote or trust it. SHA-256: {1}",
                &[&fingerprint],
            ));
        }
        return Ok(prompt);
    }
    let mut argv = build_argv(&l.args_template, &c.target)?;
    let base = argv.len();
    argv.extend(options.iter().cloned());
    let folder = working_folder(l);
    let what = kinds_text(&[c.kind]);
    let kinds = kinds_text(&l.kinds()?);
    let name = crate::validation::display_text(&l.name, 80);
    let title = crate::validation::display_text(game_title, 80);
    let note = if options.is_empty() {
        String::new()
    } else {
        format!(
            " {}",
            crate::links::options_note(base, options.len(), &name)
        )
    };
    Ok(crate::messages::tr(
        "GameLobbies will run:\n  {1}\n\nGames you link to this launcher later run the same way, each with its own {2}, without asking again until the launcher's command changes.\n\nArguments (one per line, with the game's {3}):\n{4}\n\nWorking folder:\n  {5}\n\nFor the game: {6}\nLauncher: {7}\n\nPlay will use {8} from now on.{9} The game's current way to start stays under Play from, and you can remove {10} from the game page at any time.",
        &[
            &crate::validation::escape_for_prompt(&l.executable),
            &kinds,
            &what,
            &crate::links::numbered(&argv),
            &crate::validation::escape_for_prompt(&folder),
            &title,
            &name,
            &name,
            &note,
            &name,
        ],
    ))
}

fn open_first_assign_prompt(
    l: &CustomLauncher,
    game_title: &str,
    c: &AssignCandidate,
    options: &[String],
    facts: &OpenFirstFacts,
) -> String {
    let name = crate::validation::display_text(&l.name, 80);
    let title = crate::validation::display_text(game_title, 80);
    let options = if options.is_empty() {
        String::new()
    } else {
        crate::messages::tr(
            "\n\nThe game's launch options (one per line):\n{1}",
            &[&crate::links::numbered(options)],
        )
    };
    let how = match &facts.start {
        DirectStart::File => crate::messages::word("directly from its own file"),
        DirectStart::Rom {
            emulator: Some(emulator),
        } => crate::messages::tr(
            "directly: its ROM, with the emulator {1}",
            &[&crate::validation::display_text(emulator, 80)],
        ),
        DirectStart::Rom { emulator: None } => crate::messages::word("directly: its ROM, with the emulator set up for its system (none is set up yet: add one under Settings → Emulators)"),
    };
    let later = crate::messages::word(if facts.other_launcher {
        "This file belongs to another launcher's game: it starts directly, outside that launcher. Linking such a game to this launcher always asks first."
    } else {
        "Games you link to this launcher later start the same way, each from its own file, without asking again until the launcher's settings change."
    });
    crate::messages::tr(
        "When you play this game, GameLobbies opens:\n  {1}\non its own (no arguments) if it isn't running, and waits until you continue. Then it starts the game {2}:\n  {3}{4}\n\nWorking folder (for the launcher):\n  {5}\n\n{6}\n\nFor the game: {7}\nLauncher: {8}\n\nPlay will use {9} from now on. The game's current way to start stays under Play from, and you can remove {10} from the game page at any time.",
        &[
            &crate::validation::escape_for_prompt(&l.executable),
            &how,
            &crate::validation::escape_for_prompt(&c.target),
            &options,
            &crate::validation::escape_for_prompt(&working_folder(l)),
            &later,
            &title,
            &name,
            &name,
            &name,
        ],
    )
}

#[cfg(test)]
pub fn new_game(l: &CustomLauncher, title: &str, target: &str) -> Result<Game> {
    new_game_of_kind(l, title, target, l.kind()?)
}

pub fn new_game_of_kind(
    l: &CustomLauncher,
    title: &str,
    target: &str,
    kind: TargetKind,
) -> Result<Game> {
    if !l.allows(kind) {
        bail!("{}'s games don't use {}.", l.name, kind.noun());
    }
    if is_label_only(l) {
        bail!(
            "{} has no program: add games from its games folders.",
            l.name
        );
    }
    let target = match kind {
        TargetKind::Identifier => check_identifier(target)?,
        _ => {
            if !target_shape_ok(kind, target) {
                bail!("Choose a file or folder on a local drive.");
            }
            target.to_string()
        }
    };
    let path = Path::new(&target);
    let mut title = title.trim().to_string();
    if title.chars().any(char::is_control) {
        bail!("The title can't contain control characters.");
    }
    if title.is_empty() && kind != TargetKind::Identifier {
        let stem = match kind {
            TargetKind::File => path.file_stem(),
            _ => path.file_name(),
        };
        title = stem
            .map(|s| crate::catalog::clean_title(&s.to_string_lossy()))
            .unwrap_or_default();
    }
    if title.is_empty() {
        bail!("Enter a title.");
    }
    if title.chars().count() > 300 {
        bail!("The title must be at most 300 characters.");
    }
    let (app_id, install_path) = match kind {
        TargetKind::Identifier => (None, None),
        TargetKind::File => (
            Some(key_of(path)),
            path.parent().map(|p| p.to_string_lossy().into_owned()),
        ),
        TargetKind::Folder => (Some(key_of(path)), Some(target.clone())),
    };
    Ok(Game {
        id: format!("custom:{}", uuid::Uuid::new_v4()),
        title,
        store: "Custom".into(),
        routes: vec![GameRoute {
            source_id: source_id(&l.id),
            store: "Custom".into(),
            app_id,
            launch_target: target,
            install_path,
            installed: Some(true),
            ..Default::default()
        }],
        ..Default::default()
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoveMode {
    KeepGames,
    RemoveGames,
}

impl RemoveMode {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "keep" => Some(Self::KeepGames),
            "remove" => Some(Self::RemoveGames),
            _ => None,
        }
    }
}

pub fn games_of(conn: &Connection, id: &str) -> Result<Vec<String>> {
    Ok(db::all_games(conn)?
        .into_iter()
        .filter(|g| g.routes.iter().any(|r| route_launcher(r) == Some(id)))
        .map(|g| g.id)
        .collect())
}

pub fn route_targets(conn: &Connection, id: &str) -> Result<Vec<String>> {
    Ok(db::all_games(conn)?
        .into_iter()
        .flat_map(|g| g.routes)
        .filter(|r| launcher_id_of(r) == Some(id))
        .map(|r| r.launch_target)
        .collect())
}

pub fn used_kinds(targets: &[String]) -> Vec<TargetKind> {
    let mut kinds = Vec::new();
    for target in targets {
        let kind = if target_shape_ok(TargetKind::Identifier, target) {
            TargetKind::Identifier
        } else if Path::new(target).is_dir() {
            TargetKind::Folder
        } else {
            TargetKind::File
        };
        if !kinds.contains(&kind) {
            kinds.push(kind);
        }
    }
    kinds
}

pub fn remove(conn: &Connection, id: &str, mode: RemoveMode) -> Result<Option<Vec<String>>> {
    if get(conn, id)?.is_none() {
        return Ok(None);
    }
    let tx = conn.unchecked_transaction()?;
    let root_keys: Vec<String> = crate::roots::list(&tx)?
        .into_iter()
        .filter(|r| r.launcher_id.as_deref() == Some(id))
        .map(|r| {
            crate::review::forget_root(&tx, &r.id)?;
            crate::roots::delete(&tx, &r.id)?;
            Ok(db::root_state_key(&r.id))
        })
        .collect::<Result<_>>()?;
    let mut removed = Vec::new();
    for game in db::all_games(&tx)? {
        if !game.routes.iter().any(|r| route_launcher(r) == Some(id)) {
            continue;
        }
        let rest: Vec<GameRoute> = game
            .routes
            .iter()
            .filter(|r| {
                launcher_id_of(r) != Some(id)
                    && (mode == RemoveMode::KeepGames
                        || route_launcher(r) != Some(id)
                        || is_assigned(r))
            })
            .cloned()
            .map(|mut r| {
                if route_launcher(&r) == Some(id) {
                    r.launcher_id = None;
                    r.assigned = None;
                    if let Some(states) = r.install_states.as_mut() {
                        states.retain(|k, _| !root_keys.contains(k));
                    }
                }
                r
            })
            .collect();
        if mode == RemoveMode::RemoveGames && rest.is_empty() {
            db::delete_game_rows(&tx, &game.id)?;
            removed.push(game.id);
            continue;
        }
        let store = if rest.is_empty() {
            "Custom".to_string()
        } else {
            game.store.clone()
        };
        db::save_patch(
            &tx,
            &GamePatch {
                store: Some(store),
                routes: Some(rest),
                ..GamePatch::new(game.id.clone())
            },
        )?;
    }
    tx.execute("DELETE FROM custom_launchers WHERE id=?", [id])?;
    forget_confirmed(&tx, id)?;
    tx.commit()?;
    Ok(Some(removed))
}

const COLUMNS: &str =
    "id,name,iconKind,iconValue,color,executable,argsTemplate,targetKind,workingDir,sortOrder,createdAt,targetKinds,startMode";

fn read_row(row: &Row) -> rusqlite::Result<CustomLauncher> {
    let target_kind: String = row.get(7)?;
    let target_kinds = row
        .get::<_, Option<String>>(11)?
        .and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
        .filter(|k| !k.is_empty())
        .unwrap_or_else(|| vec![target_kind.clone()]);
    Ok(CustomLauncher {
        id: row.get(0)?,
        name: row.get(1)?,
        icon_kind: row.get(2)?,
        icon_value: row.get(3)?,
        color: row.get(4)?,
        executable: row.get(5)?,
        args_template: row.get(6)?,
        target_kind,
        target_kinds,
        working_dir: row.get::<_, Option<String>>(8)?.filter(|d| !d.is_empty()),
        start_mode: StartMode::from_stored(row.get::<_, Option<String>>(12)?.as_deref()),
        sort_order: row.get(9)?,
        created_at: row.get(10)?,
        available: false,
    })
}

pub fn migrate(conn: &Connection) -> Result<()> {
    let columns = table_columns(conn, "custom_launchers")?;
    if !columns.contains("targetKinds") {
        conn.execute_batch("ALTER TABLE custom_launchers ADD COLUMN targetKinds TEXT;")?;
    }
    if !columns.contains("startMode") {
        conn.execute_batch("ALTER TABLE custom_launchers ADD COLUMN startMode TEXT;")?;
    }
    let pending: Vec<(String, String)> = conn
        .prepare("SELECT id,targetKind FROM custom_launchers WHERE targetKinds IS NULL OR targetKinds=''")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, kind) in pending {
        conn.execute(
            "UPDATE custom_launchers SET targetKinds=? WHERE id=?",
            params![serde_json::to_string(&[kind])?, id],
        )?;
    }
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS launcher_confirmed(launcherId TEXT PRIMARY KEY,exeKey TEXT NOT NULL,template TEXT NOT NULL,cwdKey TEXT NOT NULL,targetKinds TEXT NOT NULL,confirmedAt INTEGER NOT NULL);",
    )?;
    if !table_columns(conn, "launcher_confirmed")?.contains("startMode") {
        conn.execute_batch("ALTER TABLE launcher_confirmed ADD COLUMN startMode TEXT;")?;
    }
    Ok(())
}

fn table_columns(conn: &Connection, table: &str) -> Result<std::collections::HashSet<String>> {
    Ok(conn
        .prepare("SELECT name FROM pragma_table_info(?)")?
        .query_map([table], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

type ConfirmedKey = (String, String, String, String, &'static str);

fn confirmed_key(l: &CustomLauncher) -> Option<ConfirmedKey> {
    if is_label_only(l) {
        return None;
    }
    let mut exe = crate::tracker::normalize_path(&l.executable)?;
    if is_command_script(&l.executable) {
        exe.push('#');
        exe.push_str(&command_script_fingerprint(&l.executable)?);
    }
    let cwd = crate::tracker::normalize_path(&working_folder(l))?;
    let template = serde_json::to_string(&l.args_template).ok()?;
    let kinds = serde_json::to_string(&kind_names(&l.kinds().ok()?)).ok()?;
    Some((exe, template, cwd, kinds, l.start_mode.as_str()))
}

pub fn record_confirmed(conn: &Connection, l: &CustomLauncher) -> Result<()> {
    match confirmed_key(l) {
        Some((exe, template, cwd, kinds, mode)) => {
            conn.execute(
                "INSERT OR REPLACE INTO launcher_confirmed(launcherId,exeKey,template,cwdKey,targetKinds,confirmedAt,startMode) VALUES(?,?,?,?,?,?,?)",
                params![l.id, exe, template, cwd, kinds, now_ms(), mode],
            )?;
        }
        None => forget_confirmed(conn, &l.id)?,
    }
    Ok(())
}

pub fn forget_confirmed(conn: &Connection, id: &str) -> Result<()> {
    conn.execute("DELETE FROM launcher_confirmed WHERE launcherId=?", [id])?;
    Ok(())
}

pub fn is_confirmed(conn: &Connection, l: &CustomLauncher) -> Result<bool> {
    let Some((exe, template, cwd, kinds, mode)) = confirmed_key(l) else {
        return Ok(false);
    };
    Ok(conn
        .query_row(
            "SELECT 1 FROM launcher_confirmed WHERE launcherId=? AND exeKey=? AND template=? AND cwdKey=? AND targetKinds=? AND IFNULL(startMode,'through')=?",
            params![l.id, exe, template, cwd, kinds, mode],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

pub fn list(conn: &Connection) -> Result<Vec<CustomLauncher>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM custom_launchers ORDER BY sortOrder,name COLLATE NOCASE,createdAt,id"
    ))?;
    let rows = stmt
        .query_map([], read_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn get(conn: &Connection, id: &str) -> Result<Option<CustomLauncher>> {
    Ok(conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM custom_launchers WHERE id=?"),
            [id],
            read_row,
        )
        .optional()?)
}

pub fn save(conn: &Connection, l: &CustomLauncher) -> Result<()> {
    conn.execute(
        &format!(
            "INSERT INTO custom_launchers({COLUMNS}) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?)
             ON CONFLICT(id) DO UPDATE SET name=excluded.name,iconKind=excluded.iconKind,iconValue=excluded.iconValue,color=excluded.color,executable=excluded.executable,argsTemplate=excluded.argsTemplate,targetKind=excluded.targetKind,workingDir=excluded.workingDir,sortOrder=excluded.sortOrder,targetKinds=excluded.targetKinds,startMode=excluded.startMode"
        ),
        params![
            l.id,
            l.name,
            l.icon_kind,
            l.icon_value,
            l.color,
            l.executable,
            l.args_template,
            l.target_kind,
            l.working_dir,
            l.sort_order,
            if l.created_at > 0 { l.created_at } else { now_ms() },
            serde_json::to_string(&match l.kinds() {
                Ok(kinds) => kind_names(&kinds),
                Err(_) => vec![l.target_kind.clone()],
            })?,
            l.start_mode.as_str(),
        ],
    )?;
    Ok(())
}

pub fn referenced_icons(conn: &Connection) -> Result<std::collections::HashSet<String>> {
    let mut stmt = conn.prepare("SELECT iconValue FROM custom_launchers WHERE iconKind='image'")?;
    let names = stmt
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(names)
}

pub fn next_sort_order(conn: &Connection) -> Result<i64> {
    let max: Option<i64> =
        conn.query_row("SELECT MAX(sortOrder) FROM custom_launchers", [], |r| {
            r.get(0)
        })?;
    Ok(max.map_or(0, |m| (m + 1).min(1_000_000)))
}

pub fn with_status(list: Vec<CustomLauncher>) -> Vec<CustomLauncher> {
    list.into_iter()
        .map(|mut l| {
            l.available = is_label_only(&l)
                || (program_path_ok(&l.executable, l.start_mode)
                    && if is_command_script(&l.executable) {
                        command_script_fingerprint(&l.executable).is_some()
                    } else {
                        Path::new(&l.executable).is_file()
                    });
            l
        })
        .collect()
}

#[cfg(test)]
#[path = "launchers.tests.rs"]
mod tests;
