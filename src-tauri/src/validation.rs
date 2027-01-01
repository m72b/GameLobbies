// Input validation for everything that crosses the renderer → Rust boundary.
// Mirrors the zod schemas of the Electron build: unknown fields are rejected,
// strings are trimmed where they were before, and sizes are bounded.

use crate::types::*;
use anyhow::{anyhow, bail, Result};
use regex::Regex;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use std::sync::LazyLock;

static COLOR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^#(?:[\da-f]{3,4}|[\da-f]{6}|[\da-f]{8})$").unwrap());
static PIXELS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d{1,2}px$").unwrap());
static FONT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"^[\w ,"'-]{1,80}$"#).unwrap());
static EXTENSION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^\.[\da-z]{1,16}$").unwrap());

const ROUTE_KEYS: &[&str] = &[
    "sourceId",
    "store",
    "appId",
    "launchTarget",
    "launchArgs",
    "installPath",
    "owned",
    "installed",
    "installStates",
    "playtimeMinutes",
    "lastPlayed",
    "emulatorId",
    "system",
    "launcherId",
    "assigned",
    "name",
];
const GAME_KEYS: &[&str] = &[
    "id",
    "title",
    "cover",
    "defaultCover",
    "store",
    "genre",
    "playtimeMinutes",
    "playtimeSeconds",
    "lastPlayed",
    "hidden",
    "favorite",
    "routes",
];
const THEME_KEYS: &[&str] = &[
    "name",
    "bg",
    "surface",
    "surface2",
    "accent",
    "text",
    "muted",
    "radius",
    "gap",
    "font",
    "hover",
    "backgroundImage",
];
const SETTINGS_KEYS: &[&str] = &[
    "scanIntervalHours",
    "posterWidth",
    "showBadges",
    "animations",
    "tracking",
    "theme",
    "themeUrl",
    "themeName",
    "steamGridDbAutoFetch",
    "showOnlyInstalled",
    "steamGridDbStyles",
    "steamGridDbAnimated",
    "steamGridDbNsfw",
    "steamGridDbHumor",
    "detectExternalLaunches",
    "suggestUnknownGames",
    "trackingExcludedGameIds",
    "autoCheckUpdates",
    "disabledStores",
    "minimizeOnLaunch",
    "launchOnBoot",
    "minimizeToTray",
    "closeToTray",
    "motion",
    "wikimediaEnabled",
    "achievementNotifications",
    "gridDensity",
    "language",
    "accentColor",
    "background",
    "logo",
    "backlogAutoPlaying",
    "watchFolders",
    "controllerButtons",
    "controllerSwapConfirm",
];
const RETIRED_SETTINGS_KEYS: &[&str] = &["steamId", "steamApiKey", "legendaryPath"];
const EMULATOR_KEYS: &[&str] = &[
    "id",
    "name",
    "executable",
    "args",
    "romFolders",
    "extensions",
    "systems",
    "enabled",
    "source",
    "detectedAs",
    "available",
    "needsConfiguration",
    "addedAt",
];
const BACKUP_KEYS: &[&str] = &[
    "games",
    "settings",
    "emulators",
    "gamePageCustom",
    "gameNotes",
    "gameAdded",
    "playSessions",
    "customLaunchers",
    "gameLinks",
    "collections",
    "backlog",
    "reviews",
    "beatTimes",
    "gameAchievementSources",
    "retroMatches",
    "blockedGames",
];
const LAUNCHER_KEYS: &[&str] = &[
    "id",
    "name",
    "iconKind",
    "iconValue",
    "color",
    "executable",
    "argsTemplate",
    "targetKind",
    "targetKinds",
    "startMode",
    "workingDir",
    "sortOrder",
    "createdAt",
    "available",
];
const RETIRED_BACKUP_KEYS: &[&str] = &[
    "connections",
    "libraryConnections",
    "steamId",
    "steamApiKey",
    "legendaryPath",
];
const PAGE_CUSTOM_KEYS: &[&str] = &["gameId", "hero", "logo", "logoPosition", "logoScale"];
pub const PAGE_IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "avif", "gif"];
pub const LOBBY_COVER_PREFIX: &str = "lobby-cover://";
static COVER_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^[A-Za-z0-9_-][A-Za-z0-9_.-]{0,199}\.(png|jpe?g|webp|avif|gif)$").unwrap()
});

fn object<'a>(value: &'a Value, what: &str) -> Result<&'a Map<String, Value>> {
    value
        .as_object()
        .ok_or_else(|| anyhow!("{what} must be an object."))
}

fn strict(value: &Value, allowed: &[&str], what: &str) -> Result<Value> {
    let map = object(value, what)?;
    let mut clean = Map::new();
    for (key, v) in map {
        if !allowed.contains(&key.as_str()) {
            bail!("{what} has an unrecognized field \"{key}\".");
        }
        if !v.is_null() {
            clean.insert(key.clone(), v.clone());
        }
    }
    Ok(Value::Object(clean))
}

fn decode<T: DeserializeOwned>(value: Value, what: &str) -> Result<T> {
    serde_json::from_value(value).map_err(|e| anyhow!("{what} is invalid: {e}"))
}

pub fn is_bidi_or_hidden(c: char) -> bool {
    matches!(
        c,
        '\u{200E}'
            | '\u{200F}'
            | '\u{061C}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FEFF}'
    )
}

pub fn escape_for_prompt(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_control() || is_bidi_or_hidden(c) {
            out.push_str(&format!("<U+{:04X}>", c as u32));
        } else {
            out.push(c);
        }
    }
    out
}

pub fn plain_text(raw: &str) -> String {
    let text: String = raw
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| !c.is_control() && !is_bidi_or_hidden(*c))
        .collect();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn display_text(raw: &str, max: usize) -> String {
    let text = plain_text(raw);
    if text.chars().count() <= max {
        return text;
    }
    let cut: String = text.chars().take(max.saturating_sub(1)).collect();
    format!("{}\u{2026}", cut.trim_end())
}

fn short_text(value: &mut String, max: usize, what: &str) -> Result<()> {
    *value = value.trim().to_string();
    let len = value.chars().count();
    if len == 0 || len > max {
        bail!("{what} must be between 1 and {max} characters.");
    }
    Ok(())
}

fn max_len(value: &Option<String>, max: usize, what: &str) -> Result<()> {
    if value.as_ref().is_some_and(|v| v.chars().count() > max) {
        bail!("{what} must be at most {max} characters.");
    }
    Ok(())
}

fn range(value: Option<i64>, min: i64, max: i64, what: &str) -> Result<()> {
    if value.is_some_and(|v| v < min || v > max) {
        bail!("{what} must be between {min} and {max}.");
    }
    Ok(())
}

fn store(value: &str) -> Result<()> {
    if !STORES.contains(&value) {
        bail!("Unknown store \"{value}\".");
    }
    Ok(())
}

pub fn is_https_url(raw: &str) -> bool {
    url::Url::parse(raw).is_ok_and(|u| {
        u.scheme() == "https"
            && u.username().is_empty()
            && u.password().is_none()
            && u.host().is_some()
    })
}

pub fn https_url(raw: &str) -> Result<String> {
    if !is_https_url(raw) {
        bail!("URL must use HTTPS without credentials.");
    }
    Ok(raw.to_string())
}

fn route(value: &Value) -> Result<GameRoute> {
    let mut r: GameRoute = decode(strict(value, ROUTE_KEYS, "Launch route")?, "Launch route")?;
    short_text(&mut r.source_id, 128, "Route source")?;
    store(&r.store)?;
    max_len(&r.app_id, 8_192, "Route app ID")?;
    max_len(&r.emulator_id, 256, "Route emulator")?;
    if let Some(system) = &r.system {
        if !crate::catalog::is_system_id(system) {
            bail!("Unknown system \"{system}\".");
        }
    }
    short_text(&mut r.launch_target, 8_192, "Launch target")?;
    if r.launch_target.chars().any(char::is_control) {
        bail!("Launch target contains control characters.");
    }
    if r.install_path
        .as_deref()
        .is_some_and(|p| p.chars().any(char::is_control))
    {
        bail!("Install path contains control characters.");
    }
    let prefix = crate::launchers::SOURCE_PREFIX;
    if r.source_id
        .get(..prefix.len())
        .is_some_and(|p| p.eq_ignore_ascii_case(prefix))
        && !r.source_id.starts_with(prefix)
    {
        bail!("A custom launcher route is invalid.");
    }
    if crate::launchers::is_launcher_route(&r) {
        let id_ok = crate::launchers::launcher_id_of(&r)
            .is_some_and(|id| crate::launchers::check_id(id).is_ok_and(|clean| clean == id));
        if !id_ok || !crate::launchers::route_target_ok(&r.launch_target) {
            bail!("A custom launcher route is invalid.");
        }
    }
    if let Some(id) = r.launcher_id.as_deref() {
        if !id.is_empty() && crate::launchers::check_id(id).ok().as_deref() != Some(id) {
            bail!("A launch route's launcher label is invalid.");
        }
    }
    if r.assigned == Some(true)
        && !crate::launchers::is_launcher_route(&r)
        && r.launcher_id.as_deref().is_none_or(str::is_empty)
    {
        r.assigned = None;
    }
    max_len(&r.launch_args, 8_192, "Launch arguments")?;
    max_len(&r.install_path, 8_192, "Install path")?;
    if r.install_states
        .as_ref()
        .is_some_and(|s| s.keys().any(|k| k.chars().count() > 128))
    {
        bail!("Install state keys must be at most 128 characters.");
    }
    range(r.playtime_minutes, 0, 1_000_000_000, "Route playtime")?;
    range(r.last_played, 0, 8_640_000_000_000_000, "Route last played")?;
    r.name = r.name.as_deref().and_then(stored_route_name);
    Ok(r)
}

pub fn stored_route_name(raw: &str) -> Option<String> {
    let text = display_text(raw, crate::links::MAX_ROUTE_NAME);
    (!text.is_empty()).then_some(text)
}

pub fn route_name(raw: &str) -> Result<Option<String>> {
    let text = plain_text(raw);
    let max = crate::links::MAX_ROUTE_NAME;
    if text.chars().count() > max {
        bail!("A route name can be at most {max} characters.");
    }
    Ok((!text.is_empty()).then_some(text))
}

fn routes(value: Option<&Value>) -> Result<Option<Vec<GameRoute>>> {
    let Some(value) = value else { return Ok(None) };
    let list = value
        .as_array()
        .ok_or_else(|| anyhow!("Routes must be a list."))?;
    if list.len() > 128 {
        bail!("A game can have at most 128 launch routes.");
    }
    list.iter().map(route).collect::<Result<_>>().map(Some)
}

fn launch_identity(r: &GameRoute) -> [Option<&str>; 9] {
    fn text(v: &Option<String>) -> Option<&str> {
        v.as_deref().filter(|s| !s.is_empty())
    }
    [
        Some(r.source_id.as_str()),
        Some(r.launch_target.as_str()),
        text(&r.launch_args),
        text(&r.app_id),
        text(&r.install_path),
        text(&r.emulator_id),
        text(&r.system),
        text(&r.launcher_id),
        (r.assigned == Some(true)).then_some("assigned"),
    ]
}

fn is_renderer_uri_route(stored: &[GameRoute], r: &GameRoute) -> bool {
    let text = |v: &Option<String>| v.as_deref().filter(|s| !s.is_empty()).map(str::to_owned);
    let folder_ok = text(&r.install_path).is_none_or(|path| {
        stored
            .iter()
            .any(|s| text(&s.install_path) == Some(path.clone()))
    });
    let app_id_ok =
        text(&r.app_id).is_none_or(|id| stored.iter().any(|s| text(&s.app_id) == Some(id.clone())));
    r.source_id != crate::local::ROM_SOURCE
        && !crate::launchers::is_launcher_route(r)
        && r.emulator_id.as_deref().is_none_or(str::is_empty)
        && r.system.as_deref().is_none_or(str::is_empty)
        && r.launcher_id.as_deref().is_none_or(str::is_empty)
        && r.assigned != Some(true)
        && r.launch_args.as_deref().is_none_or(str::is_empty)
        && folder_ok
        && app_id_ok
        && crate::launch::validate_launch_uri(&r.launch_target)
            .is_ok_and(|uri| renderer_link_ok(&uri))
}

pub fn renderer_link_ok(uri: &str) -> bool {
    static ID: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[A-Za-z0-9%._~!*'()-]{1,256}$").unwrap());
    static OFFER_IDS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[A-Za-z0-9.:_,-]{1,256}$").unwrap());
    static GAME_CODE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[A-Za-z0-9]{1,16}$").unwrap());
    let Ok(url) = url::Url::parse(uri) else {
        return false;
    };
    if url.fragment().is_some() {
        return false;
    }
    let host = url.host_str().unwrap_or_default();
    let path = url.path();
    let segments: Vec<&str> = path.strip_prefix('/').unwrap_or(path).split('/').collect();
    let pairs: Vec<(String, String)> = url.query_pairs().into_owned().collect();
    let no_query = url.query().is_none();
    let digits = |s: &str| (1..=20).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
    let host_is = |name: &str| host.eq_ignore_ascii_case(name);
    match url.scheme() {
        "steam" => {
            no_query
                && (host_is("run") || host_is("rungameid"))
                && matches!(segments.as_slice(), [id] | [id, ""] if digits(id))
        }
        "com.epicgames.launcher" => {
            let value = |key: &str| {
                let mut found = pairs.iter().filter(|(k, _)| k == key);
                match (found.next(), found.next()) {
                    (Some((_, v)), None) => Some(v.as_str()),
                    _ => None,
                }
            };
            host_is("apps")
                && matches!(segments.as_slice(), [id] if ID.is_match(id))
                && pairs.iter().all(|(k, _)| k == "action" || k == "silent")
                && matches!(value("action"), Some("launch" | "install"))
                && (pairs.iter().all(|(k, _)| k != "silent")
                    || matches!(value("silent"), Some("true" | "false")))
        }
        "goggalaxy" => {
            no_query
                && host_is("openGameView")
                && matches!(segments.as_slice(), [id] if ID.is_match(id))
        }
        "uplay" => {
            no_query && host_is("launch") && matches!(segments.as_slice(), [id, "0"] if digits(id))
        }
        "origin2" => {
            host_is("game")
                && segments == ["launch"]
                && matches!(pairs.as_slice(), [(k, v)] if k == "offerIds" && OFFER_IDS.is_match(v))
        }
        "battlenet" => no_query && GAME_CODE.is_match(host) && (path.is_empty() || path == "/"),
        _ => false,
    }
}

pub fn check_renderer_routes(stored: &[GameRoute], incoming: &[GameRoute]) -> Result<()> {
    for route in incoming {
        if is_renderer_uri_route(stored, route) {
            continue;
        }
        let identity = launch_identity(route);
        if !stored.iter().any(|s| launch_identity(s) == identity) {
            bail!("Launch routes for programs and files can't be changed here. Use \"Add local game\" or scan your libraries instead.");
        }
    }
    Ok(())
}

pub fn game_patch(value: &Value) -> Result<GamePatch> {
    let clean = strict(value, GAME_KEYS, "Game")?;
    let routes = routes(clean.get("routes"))?;
    let mut without_routes = clean.clone();
    without_routes.as_object_mut().unwrap().remove("routes");
    let mut g: GamePatch = decode(without_routes, "Game")?;
    g.routes = routes;
    short_text(&mut g.id, 512, "Game ID")?;
    if let Some(title) = g.title.as_mut() {
        *title = plain_text(title);
        short_text(title, 300, "Title")?;
    }
    if let Some(s) = &g.store {
        store(s)?;
    }
    max_len(&g.cover, 8_192, "Cover")?;
    max_len(&g.default_cover, 8_192, "Default cover")?;
    max_len(&g.genre, 500, "Genre")?;
    range(g.playtime_minutes, 0, 1_000_000_000, "Playtime")?;
    range(g.playtime_seconds, 0, 60_000_000_000, "Playtime")?;
    range(g.last_played, 0, 8_640_000_000_000_000, "Last played")?;
    Ok(g)
}

pub fn game(value: &Value) -> Result<Game> {
    let map = object(value, "Game")?;
    for key in [
        "id",
        "title",
        "store",
        "playtimeMinutes",
        "hidden",
        "favorite",
        "routes",
    ] {
        if map.get(key).is_none_or(Value::is_null) {
            bail!("Game is missing \"{key}\".");
        }
    }
    let p = game_patch(value)?;
    Ok(Game {
        id: p.id,
        title: p.title.unwrap_or_default(),
        cover: p.cover,
        default_cover: p.default_cover,
        store: p.store.unwrap_or_default(),
        genre: p.genre,
        playtime_minutes: p.playtime_minutes.unwrap_or(0),
        playtime_seconds: p.playtime_seconds,
        last_played: p.last_played,
        hidden: p.hidden.unwrap_or(false),
        favorite: p.favorite.unwrap_or(false),
        routes: p.routes.unwrap_or_default(),
    })
}

pub fn theme(value: &Value) -> Result<ThemeTokens> {
    let mut t: ThemeTokens = decode(strict(value, THEME_KEYS, "Theme")?, "Theme")?;
    short_text(&mut t.name, 80, "Theme name")?;
    for color in [&t.bg, &t.surface, &t.surface2, &t.accent, &t.text, &t.muted] {
        if !COLOR.is_match(color) {
            bail!("Theme color \"{color}\" is not a hex color.");
        }
    }
    if !PIXELS.is_match(&t.radius) || !PIXELS.is_match(&t.gap) {
        bail!("Theme radius and gap must be pixel values.");
    }
    if !FONT.is_match(&t.font) {
        bail!("Theme font is invalid.");
    }
    if !["lift", "glow", "none"].contains(&t.hover.as_str()) {
        bail!("Theme hover must be lift, glow, or none.");
    }
    if let Some(image) = &t.background_image {
        https_url(image)?;
    }
    Ok(t)
}

fn int_field(map: &Map<String, Value>, key: &str, min: i64, max: i64) -> Result<()> {
    if let Some(v) = map.get(key) {
        let n = v
            .as_i64()
            .ok_or_else(|| anyhow!("{key} must be a whole number."))?;
        range(Some(n), min, max, key)?;
    }
    Ok(())
}

fn bool_field(map: &Map<String, Value>, key: &str) -> Result<()> {
    if map.get(key).is_some_and(|v| !v.is_boolean()) {
        bail!("{key} must be true or false.");
    }
    Ok(())
}

pub const MAX_EXCLUDED_GAMES: usize = 5_000;
pub const MAX_GAME_ID_LEN: usize = 512;

fn excluded_game_ids(value: &Value) -> Result<()> {
    let items = value
        .as_array()
        .ok_or_else(|| anyhow!("trackingExcludedGameIds must be a list."))?;
    if items.len() > MAX_EXCLUDED_GAMES {
        bail!("trackingExcludedGameIds may list at most {MAX_EXCLUDED_GAMES} games.");
    }
    let mut seen = std::collections::HashSet::new();
    for item in items {
        let id = item
            .as_str()
            .filter(|id| !id.is_empty() && id.chars().count() <= MAX_GAME_ID_LEN)
            .ok_or_else(|| {
                anyhow!("trackingExcludedGameIds must contain game ids of up to {MAX_GAME_ID_LEN} characters.")
            })?;
        if !seen.insert(id) {
            bail!("trackingExcludedGameIds lists a game more than once.");
        }
    }
    Ok(())
}

fn grid_styles(value: &Value) -> Result<()> {
    let items = value
        .as_array()
        .ok_or_else(|| anyhow!("steamGridDbStyles must be a list."))?;
    let mut seen: Vec<&str> = Vec::new();
    for item in items {
        let style = item
            .as_str()
            .filter(|s| STEAM_GRID_DB_STYLES.contains(s))
            .ok_or_else(|| {
                anyhow!(
                    "steamGridDbStyles may only contain: {}.",
                    STEAM_GRID_DB_STYLES.join(", ")
                )
            })?;
        if seen.contains(&style) {
            bail!("steamGridDbStyles lists \"{style}\" more than once.");
        }
        seen.push(style);
    }
    Ok(())
}

static SOLID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A#[0-9a-fA-F]{6}\z").unwrap());

fn app_background(value: &Value) -> Result<AppBackground> {
    let background: AppBackground = decode(value.clone(), "Background")?;
    if !BACKGROUND_KINDS.contains(&background.kind.as_str()) {
        bail!("Background must be \"theme\", \"solid\", \"gradient\" or \"image\".");
    }
    if !SOLID.is_match(&background.color) || !SOLID.is_match(&background.color2) {
        bail!("Background colors must be colors like #1b2030.");
    }
    if !(0..=359).contains(&background.angle) || !(65..=95).contains(&background.dim) {
        bail!("Background angle or darkness is out of range.");
    }
    if !background.image.is_empty() && !crate::appearance::wallpaper_name_ok(&background.image) {
        bail!("Background image is not a wallpaper.");
    }
    Ok(background)
}

fn app_logo(value: &Value) -> Result<AppLogo> {
    let logo: AppLogo = decode(value.clone(), "Logo")?;
    if !LOGO_KINDS.contains(&logo.kind.as_str()) {
        bail!("Logo must be \"accent\", \"original\", \"solid\", \"gradient\" or \"image\".");
    }
    if !SOLID.is_match(&logo.color) || !SOLID.is_match(&logo.color2) {
        bail!("Logo colors must be colors like #34d17a.");
    }
    if !(0..=359).contains(&logo.angle) {
        bail!("Logo angle is out of range.");
    }
    if !logo.image.is_empty() && !crate::appearance::logo_name_ok(&logo.image) {
        bail!("Logo image is not a logo picture.");
    }
    Ok(logo)
}

pub fn settings_patch(value: &Value) -> Result<Map<String, Value>> {
    let Value::Object(mut map) = strict(value, SETTINGS_KEYS, "Settings")? else {
        unreachable!()
    };
    int_field(&map, "scanIntervalHours", 0, 168)?;
    int_field(&map, "posterWidth", 120, 250)?;
    for key in [
        "showBadges",
        "animations",
        "tracking",
        "steamGridDbAutoFetch",
        "showOnlyInstalled",
        "backlogAutoPlaying",
        "watchFolders",
        "steamGridDbAnimated",
        "steamGridDbNsfw",
        "steamGridDbHumor",
        "detectExternalLaunches",
        "suggestUnknownGames",
        "autoCheckUpdates",
        "minimizeOnLaunch",
        "launchOnBoot",
        "minimizeToTray",
        "closeToTray",
        "wikimediaEnabled",
        "achievementNotifications",
        "controllerSwapConfirm",
    ] {
        bool_field(&map, key)?;
    }
    if let Some(v) = map.get("motion") {
        if !v
            .as_str()
            .is_some_and(|m| crate::types::MOTION_CHOICES.contains(&m))
        {
            bail!("motion must be \"system\", \"full\", \"reduced\" or \"off\".");
        }
    }
    if let Some(v) = map.get("controllerButtons") {
        if !v
            .as_str()
            .is_some_and(|b| crate::types::CONTROLLER_BUTTON_CHOICES.contains(&b))
        {
            bail!("controllerButtons must be \"auto\", \"xbox\", \"playstation\" or \"nintendo\".");
        }
    }
    if let Some(v) = map.get("gridDensity") {
        if !v
            .as_str()
            .is_some_and(|d| crate::types::GRID_DENSITY_CHOICES.contains(&d))
        {
            bail!("gridDensity must be \"comfortable\", \"default\" or \"compact\".");
        }
    }
    if let Some(v) = map.get("language") {
        if !v
            .as_str()
            .is_some_and(|l| crate::types::LANGUAGE_CHOICES.contains(&l))
        {
            bail!("language must be \"system\", \"en\", \"ar\", \"es\" or \"fr\".");
        }
    }
    if let Some(v) = map.get("accentColor") {
        if !v
            .as_str()
            .is_some_and(|c| c == "theme" || SOLID.is_match(c))
        {
            bail!("accentColor must be \"theme\" or a color like #75d18a.");
        }
    }
    if let Some(v) = map.get("background") {
        app_background(v)?;
    }
    if let Some(v) = map.get("logo") {
        app_logo(v)?;
    }
    if let Some(v) = map.get("steamGridDbStyles") {
        grid_styles(v)?;
    }
    if let Some(v) = map.get("trackingExcludedGameIds") {
        excluded_game_ids(v)?;
    }
    if let Some(v) = map.get("disabledStores") {
        store_ids(v)?;
    }
    if let Some(t) = map.get("theme") {
        let t = theme(t)?;
        map.insert("theme".into(), serde_json::to_value(t)?);
    }
    if let Some(v) = map.get("themeUrl") {
        https_url(
            v.as_str()
                .ok_or_else(|| anyhow!("themeUrl must be text."))?,
        )?;
    }
    if let Some(v) = map.get("themeName") {
        max_len(
            &Some(
                v.as_str()
                    .ok_or_else(|| anyhow!("themeName must be text."))?
                    .to_string(),
            ),
            80,
            "Theme name",
        )?;
    }
    Ok(map)
}

pub fn settings(value: &Value) -> Result<Settings> {
    let map = settings_patch(value)?;
    for key in [
        "scanIntervalHours",
        "posterWidth",
        "showBadges",
        "animations",
        "tracking",
        "theme",
    ] {
        if !map.contains_key(key) {
            bail!("Settings are missing \"{key}\".");
        }
    }
    decode(Value::Object(map), "Settings")
}

pub fn emulator(value: &Value) -> Result<EmulatorProfile> {
    let mut p: EmulatorProfile = decode(
        strict(value, EMULATOR_KEYS, "Emulator profile")?,
        "Emulator profile",
    )?;
    short_text(&mut p.id, 256, "Emulator ID")?;
    short_text(&mut p.name, 128, "Emulator name")?;
    short_text(&mut p.executable, 8_192, "Emulator executable")?;
    if !crate::emulators::executable_path_ok(&p.executable) {
        bail!(
            r"The emulator executable must be a full path to an .exe file, like C:\Emulators\Dolphin\Dolphin.exe."
        );
    }
    max_len(&Some(p.args.clone()), 8_192, "Emulator arguments")?;
    if p.rom_folders.len() > 128 || p.extensions.len() > 256 {
        bail!("Too many ROM folders or extensions.");
    }
    for folder in &mut p.rom_folders {
        short_text(folder, 8_192, "ROM folder")?;
    }
    if let Some(bad) = p.extensions.iter().find(|e| !EXTENSION.is_match(e)) {
        bail!("\"{bad}\" is not a file extension like .iso.");
    }
    if p.systems.len() > 32 {
        bail!("An emulator can list at most 32 systems.");
    }
    let mut seen = std::collections::HashSet::new();
    for system in &p.systems {
        if !crate::catalog::is_system_id(system) {
            bail!("Unknown system \"{system}\".");
        }
        if !seen.insert(system) {
            bail!("System \"{system}\" is listed twice.");
        }
    }
    if !["manual", "discovered"].contains(&p.source.as_str()) {
        bail!("Emulator source must be \"manual\" or \"discovered\".");
    }
    if let Some(id) = &p.detected_as {
        if crate::catalog::known_emulator(id).is_none() {
            bail!("Unknown emulator \"{id}\".");
        }
    }
    p.available = true;
    p.needs_configuration = false;
    Ok(p)
}

fn store_ids(value: &Value) -> Result<()> {
    let list = value
        .as_array()
        .ok_or_else(|| anyhow!("disabledStores must be a list."))?;
    let mut seen = std::collections::HashSet::new();
    for item in list {
        let id = item
            .as_str()
            .filter(|id| STORE_SOURCES.iter().any(|(known, _)| known == id))
            .ok_or_else(|| anyhow!("disabledStores has an unknown store."))?;
        if !seen.insert(id) {
            bail!("disabledStores lists a store twice.");
        }
    }
    Ok(())
}

fn without(value: &Value, retired: &[&str]) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(key, _)| !retired.contains(&key.as_str()))
                .map(|(key, v)| (key.clone(), v.clone()))
                .collect(),
        ),
        other => other.clone(),
    }
}

pub fn lobby_cover_name(raw: &str) -> Option<&str> {
    let name = raw.strip_prefix(LOBBY_COVER_PREFIX)?;
    if !COVER_NAME.is_match(name) || name.contains("..") {
        return None;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit());
    (!device).then_some(name)
}

pub fn page_art_value(raw: &str) -> Result<String> {
    let raw = raw.trim();
    if raw.starts_with(LOBBY_COVER_PREFIX) {
        return lobby_cover_name(raw)
            .map(|name| format!("{LOBBY_COVER_PREFIX}{name}"))
            .ok_or_else(|| anyhow!("That image file name is not valid."));
    }
    if crate::wikimedia::licence::valid_image_url(raw) {
        return Ok(raw.to_string());
    }
    let url = crate::steamgriddb::validate_cover_url(raw)
        .map_err(|_| anyhow!("Only SteamGridDB images or your own image files can be used."))?;
    if url::Url::parse(&url).is_ok_and(|u| u.path().to_ascii_lowercase().ends_with(".webm")) {
        bail!("Videos can't be used as game page art.");
    }
    Ok(url)
}

pub fn logo_layout(position: &str, scale: f64) -> Result<(LogoPosition, f64)> {
    let position = LogoPosition::parse(position).ok_or_else(|| {
        anyhow!("Logo position must be bottom-left, top-center, center or bottom-center.")
    })?;
    if !valid_logo_scale(scale) {
        bail!("Logo size must be between {LOGO_SCALE_MIN} and {LOGO_SCALE_MAX}.");
    }
    Ok((position, scale))
}

pub fn page_custom_entry(value: &Value) -> Result<GamePageCustomEntry> {
    let clean = strict(value, PAGE_CUSTOM_KEYS, "Game page customization")?;
    let map = object(&clean, "Game page customization")?;
    let game_id = map
        .get("gameId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty() && id.chars().count() <= MAX_GAME_ID_LEN)
        .ok_or_else(|| anyhow!("Game page customization has an invalid gameId."))?;
    let art = |key: &str| -> Result<Option<String>> {
        match map.get(key) {
            None => Ok(None),
            Some(Value::String(s)) => page_art_value(s)
                .map(Some)
                .map_err(|e| anyhow!("Game page customization {key}: {e}")),
            Some(_) => bail!("Game page customization {key} must be text."),
        }
    };
    let position = match map.get("logoPosition") {
        None => LogoPosition::default().as_str(),
        Some(v) => v
            .as_str()
            .ok_or_else(|| anyhow!("Game page customization logoPosition must be text."))?,
    };
    let scale = match map.get("logoScale") {
        None => DEFAULT_LOGO_SCALE,
        Some(v) => v
            .as_f64()
            .ok_or_else(|| anyhow!("Game page customization logoScale must be a number."))?,
    };
    let (logo_position, logo_scale) = logo_layout(position, scale)?;
    Ok(GamePageCustomEntry {
        game_id: game_id.to_string(),
        hero: art("hero")?,
        logo: art("logo")?,
        logo_position,
        logo_scale,
    })
}

pub fn backup(value: &Value) -> Result<Backup> {
    let clean = strict(&without(value, RETIRED_BACKUP_KEYS), BACKUP_KEYS, "Backup")?;
    let games = clean
        .get("games")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("Backup has no games list."))?;
    if games.len() > 100_000 {
        bail!("Backup has too many games.");
    }
    let games = games.iter().map(game).collect::<Result<Vec<_>>>()?;
    let settings = clean
        .get("settings")
        .map(|s| settings(&without(s, RETIRED_SETTINGS_KEYS)))
        .transpose()?;
    let emulators = match clean.get("emulators") {
        Some(Value::Array(list)) if list.len() <= 1_000 => {
            Some(list.iter().map(emulator).collect::<Result<Vec<_>>>()?)
        }
        Some(_) => bail!("Backup emulators are invalid."),
        None => None,
    };
    let game_page_custom = match clean.get("gamePageCustom") {
        Some(Value::Array(list)) if list.len() <= 100_000 => Some(
            list.iter()
                .map(page_custom_entry)
                .collect::<Result<Vec<_>>>()?,
        ),
        Some(_) => bail!("Backup game page customizations are invalid."),
        None => None,
    };
    let game_notes = match clean.get("gameNotes") {
        Some(v) => {
            let parsed: crate::notes::NotesBackup = serde_json::from_value(v.clone())
                .map_err(|e| anyhow!("Backup notes are invalid: {e}"))?;
            crate::notes::validate_backup(&parsed)?;
            Some(parsed)
        }
        None => None,
    };
    let game_added = match clean.get("gameAdded") {
        Some(Value::Array(list)) if list.len() <= 100_000 => Some(
            list.iter()
                .map(|entry| {
                    let entry: crate::storage::GameAddedEntry =
                        serde_json::from_value(entry.clone())
                            .map_err(|_| anyhow!("Backup recently-added entries are invalid."))?;
                    if entry.game_id.is_empty() || entry.game_id.len() > 512 {
                        bail!("Backup recently-added entries are invalid.");
                    }
                    Ok(entry)
                })
                .collect::<Result<Vec<_>>>()?,
        ),
        Some(_) => bail!("Backup recently-added entries are invalid."),
        None => None,
    };
    let play_sessions = clean
        .get("playSessions")
        .map(|list| crate::sessions::validate_backup(list, now_ms()))
        .transpose()?;
    let launchers = match clean.get("customLaunchers") {
        Some(Value::Array(list)) if list.len() <= crate::launchers::MAX_LAUNCHERS => {
            let mut seen = std::collections::HashSet::new();
            let mut out = Vec::with_capacity(list.len());
            for entry in list {
                let launcher = backup_launcher(entry)?;
                if !seen.insert(launcher.id.clone()) {
                    bail!(
                        "Backup lists the custom launcher \"{}\" twice.",
                        launcher.name
                    );
                }
                out.push(launcher);
            }
            Some(out)
        }
        Some(_) => bail!("Backup custom launchers are invalid."),
        None => None,
    };
    let game_links = clean
        .get("gameLinks")
        .map(crate::links::validate_backup)
        .transpose()?;
    let collections = clean
        .get("collections")
        .map(crate::collections::validate_backup)
        .transpose()?;
    let backlog = clean
        .get("backlog")
        .map(crate::backlog::validate_backup)
        .transpose()?;
    let reviews = clean
        .get("reviews")
        .map(crate::reviews::validate_backup)
        .transpose()?;
    let beat_times = clean
        .get("beatTimes")
        .map(crate::beat_times::validate_backup)
        .transpose()?;
    let game_achievement_sources = clean
        .get("gameAchievementSources")
        .map(crate::achievements::validate_backup)
        .transpose()?;
    let retro_matches = clean
        .get("retroMatches")
        .map(crate::achievements::retro_db::validate_backup)
        .transpose()?;
    let blocked_games = clean
        .get("blockedGames")
        .map(crate::blocked::validate_backup)
        .transpose()?;
    Ok(Backup {
        games,
        settings,
        emulators,
        game_page_custom,
        game_notes,
        game_added,
        play_sessions,
        launchers,
        game_links,
        collections,
        backlog,
        reviews,
        beat_times,
        game_achievement_sources,
        retro_matches,
        blocked_games,
    })
}

pub fn backup_launcher(value: &Value) -> Result<crate::launchers::CustomLauncher> {
    let launcher = decode(
        strict(value, LAUNCHER_KEYS, "Custom launcher")?,
        "Custom launcher",
    )?;
    crate::launchers::validate(launcher).map_err(|e| anyhow!("Backup custom launcher: {e:#}"))
}

#[cfg(test)]
#[path = "validation.tests.rs"]
mod tests;
