// Installed games of the smaller store clients: Rockstar, Riot, HoYoPlay, Wargaming, Humble App,
// IndieGala, Legacy Games, Big Fish, Game Jolt, Meta Quest and Google Play Games. Everything is read only, from each
// client's own records. A game whose files are gone is left out; a game on a drive that is not
// connected stops that store's scan, so its entries stay as they are.

use super::registry::{
    executable_path, expand_path, query_registry, title_case, RegistryEntry, UninstallCache,
};
use super::states;
use crate::types::{Game, GameRoute};
use anyhow::{bail, Context, Result};
use regex::Regex;
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

pub struct Client {
    pub id: &'static str,
    pub name: &'static str,
    pub source: &'static str,
    scan: fn(&Client) -> Result<Vec<Game>>,
}

impl Client {
    pub fn scan(&self) -> Result<Vec<Game>> {
        (self.scan)(self)
    }
}

pub static CLIENTS: [Client; 11] = [
    Client {
        id: "rockstar",
        name: "Rockstar Games",
        source: "rockstar-installed",
        scan: |c| {
            let mut cache = UninstallCache::default();
            rockstar(c, cache.entries()?)
        },
    },
    Client {
        id: "riot",
        name: "Riot Games",
        source: "riot-installed",
        scan: |c| match std::env::var_os("ProgramData") {
            Some(base) => {
                let mut cache = UninstallCache::default();
                riot(c, &Path::new(&base).join("Riot Games"), cache.entries()?)
            }
            None => Ok(Vec::new()),
        },
    },
    Client {
        id: "hoyoplay",
        name: "HoYoPlay",
        source: "hoyoplay-installed",
        scan: |c| {
            let mut entries = query_registry(r"HKCU\SOFTWARE\Cognosphere\HYP")?;
            entries.extend(query_registry(r"HKCU\SOFTWARE\miHoYo\HYP")?);
            hoyoplay(c, &entries)
        },
    },
    Client {
        id: "wargaming",
        name: "Wargaming",
        source: "wargaming-installed",
        scan: |c| {
            let mut cache = UninstallCache::default();
            wargaming(c, cache.entries()?)
        },
    },
    Client {
        id: "humble",
        name: "Humble",
        source: "humble-installed",
        scan: |c| match appdata("APPDATA", r"Humble App\config.json") {
            Some(file) => humble(c, &file),
            None => Ok(Vec::new()),
        },
    },
    Client {
        id: "indiegala",
        name: "IndieGala",
        source: "indiegala-installed",
        scan: |c| match appdata("APPDATA", r"IGClient\storage\installed.json") {
            Some(file) => indiegala(c, &file),
            None => Ok(Vec::new()),
        },
    },
    Client {
        id: "legacy",
        name: "Legacy Games",
        source: "legacy-installed",
        scan: |c| legacy(c, &query_registry(r"HKCU\SOFTWARE\Legacy Games")?),
    },
    Client {
        id: "bigfish",
        name: "Big Fish Games",
        source: "bigfish-installed",
        scan: |c| {
            let key = r"HKLM\SOFTWARE\WOW6432Node\Big Fish Games\Persistence\GameDB";
            bigfish(c, &query_registry(key)?)
        },
    },
    Client {
        id: "gamejolt",
        name: "Game Jolt",
        source: "gamejolt-installed",
        scan: |c| match appdata("LOCALAPPDATA", r"game-jolt-client\User Data\Default") {
            Some(folder) => gamejolt(c, &folder),
            None => Ok(Vec::new()),
        },
    },
    Client {
        id: "meta",
        name: "Meta Quest",
        source: "meta-installed",
        scan: |c| {
            let libraries: Vec<PathBuf> =
                query_registry(r"HKCU\SOFTWARE\Oculus VR, LLC\Oculus\Libraries")?
                    .iter()
                    .map(|e| expand_path(&e.text(&["originalpath"])))
                    .filter(|p| !p.is_empty())
                    .map(PathBuf::from)
                    .collect();
            meta(c, &libraries)
        },
    },
    Client {
        id: "googleplay",
        name: "Google Play Games",
        source: "googleplay-installed",
        scan: |c| match appdata("APPDATA", GOOGLE_PLAY_SHORTCUTS) {
            Some(folder) => googleplay(c, &folder),
            None => Ok(Vec::new()),
        },
    },
];

const GOOGLE_PLAY_SHORTCUTS: &str = r"Microsoft\Windows\Start Menu\Programs\Google Play Games";
const MAX_SHORTCUT_BYTES: u64 = 1024 * 1024;

/// Routes that start a store client, which then starts the game: the client itself is never the game.
pub fn starts_client(route: &GameRoute) -> bool {
    matches!(
        route.source_id.as_str(),
        "riot-installed" | "hoyoplay-installed" | "wargaming-installed"
    )
}

const MAX_JSON_BYTES: u64 = 64 * 1024 * 1024;
const MAX_TITLE_CHARS: usize = 200;

fn appdata(variable: &str, rest: &str) -> Option<PathBuf> {
    std::env::var_os(variable).map(|base| PathBuf::from(base).join(rest))
}

fn valid_id(id: &str) -> bool {
    static ID: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$").unwrap());
    ID.is_match(id)
}

fn present(client: &Client, path: &Path) -> Result<bool> {
    if !crate::emulators::drive_path_ok(&path.to_string_lossy()) {
        return Ok(false);
    }
    if path.exists() {
        return Ok(true);
    }
    if path.ancestors().last().is_some_and(Path::exists) {
        return Ok(false);
    }
    bail!(
        "{}: the drive with {} is not connected. Existing entries were left unchanged. Connect the drive, or uninstall that game in its store if the drive is gone.",
        client.name,
        path.display()
    )
}

fn inside(folder: &Path, relative: &str) -> Option<PathBuf> {
    let relative = relative.trim().replace('/', "\\");
    let relative = Path::new(&relative);
    let plain = relative
        .components()
        .all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
    (plain && !relative.as_os_str().is_empty()).then(|| folder.join(relative))
}

fn is_exe(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
        && path.is_file()
}

fn exe_inside(folder: &Path, relative: &str) -> Option<PathBuf> {
    inside(folder, relative).filter(|p| is_exe(p))
}

fn best_exe(folder: &Path, title: &str) -> Option<PathBuf> {
    let entry = RegistryEntry {
        key: String::new(),
        values: [("displayname".to_string(), title.to_string())].into(),
    };
    executable_path(&entry, &folder.to_string_lossy())
}

fn json(path: &Path) -> Result<Option<Value>> {
    let meta = match std::fs::metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("Could not read {}", path.display())),
    };
    if meta.len() > MAX_JSON_BYTES {
        bail!("{} is too large to read.", path.display());
    }
    let bytes =
        std::fs::read(path).with_context(|| format!("Could not read {}", path.display()))?;
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    serde_json::from_slice(bytes)
        .map(Some)
        .with_context(|| format!("{} is not readable JSON", path.display()))
}

fn text<'a>(value: &'a Value, pointer: &str) -> &'a str {
    value
        .pointer(pointer)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
}

struct Found {
    id: String,
    title: String,
    program: PathBuf,
    args: Vec<String>,
    folder: PathBuf,
}

#[derive(Default)]
struct Games(BTreeMap<String, Game>);

impl Games {
    fn add(&mut self, client: &Client, found: Found) -> Result<()> {
        let title = crate::validation::display_text(&found.title, MAX_TITLE_CHARS);
        if !valid_id(&found.id) || title.is_empty() {
            log::warn!(
                "{}: an installed game has no usable name or id.",
                client.name
            );
            return Ok(());
        }
        let path = |p: &Path| {
            crate::platform::resolve(&p.to_string_lossy())
                .to_string_lossy()
                .into_owned()
        };
        let id = format!("{}:{}", client.id, found.id.to_lowercase());
        let launch_args = match found.args.is_empty() {
            true => None,
            false => Some(serde_json::to_string(&found.args)?),
        };
        self.0.entry(id.clone()).or_insert(Game {
            id,
            title,
            store: client.name.into(),
            routes: vec![GameRoute {
                source_id: client.source.into(),
                store: client.name.into(),
                app_id: Some(found.id),
                launch_target: path(&found.program),
                launch_args,
                install_path: Some(path(&found.folder)),
                installed: Some(true),
                install_states: states(client.source, true),
                ..Default::default()
            }],
            ..Default::default()
        });
        Ok(())
    }

    fn list(self) -> Vec<Game> {
        self.0.into_values().collect()
    }
}

/// Google Play Games makes a Start menu shortcut for each installed game. Its target is a launch
/// link stored as UTF-16 in the shortcut's id list, which Windows doesn't report as a path.
fn googleplay_app(shortcut: &[u8]) -> Option<String> {
    static LINK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"googleplaygames://launch/\?id=([A-Za-z][A-Za-z0-9_]*(?:\.[A-Za-z][A-Za-z0-9_]*)+)[&\x00]",
        )
        .unwrap()
    });
    if !shortcut.starts_with(&[0x4c, 0, 0, 0, 0x01, 0x14, 0x02, 0]) {
        return None;
    }
    [0, 1].iter().find_map(|offset| {
        let units: Vec<u16> = shortcut[*offset..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect();
        LINK.captures(&String::from_utf16_lossy(&units))
            .map(|found| found[1].to_string())
    })
}

fn googleplay(client: &Client, folder: &Path) -> Result<Vec<Game>> {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).with_context(|| format!("Could not read {}", folder.display())),
    };
    let mut games = BTreeMap::new();
    for entry in entries {
        let path = entry?.path();
        let shortcut = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
        if !shortcut || std::fs::metadata(&path)?.len() > MAX_SHORTCUT_BYTES {
            continue;
        }
        let bytes =
            std::fs::read(&path).with_context(|| format!("Could not read {}", path.display()))?;
        let Some(app) = googleplay_app(&bytes).filter(|app| valid_id(app)) else {
            continue;
        };
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let title = crate::validation::display_text(&name, MAX_TITLE_CHARS);
        if title.is_empty() {
            continue;
        }
        let id = format!("{}:{}", client.id, app.to_lowercase());
        let route = GameRoute {
            source_id: client.source.into(),
            store: client.name.into(),
            launch_target: format!("googleplaygames://launch/?id={app}&lid=1&pid=1"),
            app_id: Some(app),
            installed: Some(true),
            install_states: states(client.source, true),
            ..Default::default()
        };
        games
            .entry(id.clone())
            .or_insert_with(|| super::single_route_game(id, title, client.name, None, route));
    }
    Ok(games.into_values().collect())
}

fn skipped(client: &Client, title: &str) {
    log::warn!(
        "{}: no program was found for \"{}\".",
        client.name,
        crate::validation::display_text(title, 80)
    );
}

fn rockstar(client: &Client, entries: &[RegistryEntry]) -> Result<Vec<Game>> {
    static TITLE_ID: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)(?:launcher|uninstall)\.exe.*-uninstall=([a-z0-9._-]+)"#).unwrap()
    });
    let mut games = Games::default();
    for entry in entries {
        let uninstall = entry.text(&["uninstallstring"]);
        let Some(id) = TITLE_ID.captures(&uninstall).map(|c| c[1].to_string()) else {
            continue;
        };
        if !entry
            .text(&["publisher"])
            .to_lowercase()
            .contains("rockstar")
        {
            continue;
        }
        let folder = PathBuf::from(entry.install_path());
        if !present(client, &folder)? {
            continue;
        }
        let title = entry.text(&["displayname"]);
        let Some(program) = play_exe(&folder).or_else(|| best_exe(&folder, &title)) else {
            skipped(client, &title);
            continue;
        };
        games.add(
            client,
            Found {
                id,
                title,
                program,
                args: Vec::new(),
                folder,
            },
        )?;
    }
    Ok(games.list())
}

fn play_exe(folder: &Path) -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| is_exe(p))
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().to_lowercase().starts_with("play"))
        })
        .collect();
    found.sort();
    found.into_iter().next()
}

// The client comes from the uninstall records: any user of this PC can write to ProgramData, so a
// path found there is never started.
fn riot(client: &Client, root: &Path, entries: &[RegistryEntry]) -> Result<Vec<Game>> {
    static CLIENT_EXE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"(?i)^\s*"?([a-z]:[\\/][^"]*[\\/]RiotClientServices\.exe)"?\s+--uninstall-product="#,
        )
        .unwrap()
    });
    let mut program = None;
    for entry in entries {
        let uninstall = entry.text(&["uninstallstring"]);
        let Some(found) = CLIENT_EXE.captures(&uninstall) else {
            continue;
        };
        let path = PathBuf::from(found[1].replace('/', "\\"));
        if program.is_none() && present(client, &path)? && is_exe(&path) {
            program = Some(path);
        }
    }
    let metadata = root.join("Metadata");
    let Some(program) = program.filter(|_| metadata.is_dir()) else {
        return Ok(Vec::new());
    };
    let mut games = Games::default();
    for item in std::fs::read_dir(&metadata)?.flatten() {
        let id = item.file_name().to_string_lossy().into_owned();
        let Some((product, line)) = id.split_once('.') else {
            continue;
        };
        if product.eq_ignore_ascii_case("riot_client") || !valid_id(product) || !valid_id(line) {
            continue;
        }
        let settings = item.path().join(format!("{id}.product_settings.yaml"));
        let settings = match std::fs::read_to_string(&settings) {
            Ok(settings) => settings,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                return Err(e).with_context(|| format!("Could not read {}", settings.display()))
            }
        };
        let folder = PathBuf::from(riot_folder(&settings));
        if !present(client, &folder)? {
            continue;
        }
        let args = vec![
            format!("--launch-product={product}"),
            format!("--launch-patchline={line}"),
        ];
        games.add(
            client,
            Found {
                title: riot_title(product, line),
                id: id.clone(),
                program: program.clone(),
                args,
                folder,
            },
        )?;
    }
    Ok(games.list())
}

fn riot_folder(settings: &str) -> String {
    settings
        .lines()
        .find_map(|line| line.trim().strip_prefix("product_install_full_path:"))
        .map(|v| v.trim().trim_matches(['"', '\'']).replace('/', "\\"))
        .unwrap_or_default()
}

fn riot_title(product: &str, line: &str) -> String {
    let name = match product {
        "league_of_legends" => "League of Legends".to_string(),
        "valorant" => "VALORANT".to_string(),
        "bacon" => "Legends of Runeterra".to_string(),
        "lion" => "2XKO".to_string(),
        other => title_case(other),
    };
    if line.eq_ignore_ascii_case("live") {
        name
    } else {
        format!("{name} ({})", line.to_uppercase())
    }
}

fn hoyoplay(client: &Client, entries: &[RegistryEntry]) -> Result<Vec<Game>> {
    let mut games = Games::default();
    for entry in entries {
        let folder = expand_path(&entry.text(&["gameinstallpath"]));
        if folder.is_empty() {
            continue;
        }
        let folder = PathBuf::from(folder);
        if !present(client, &folder)? {
            continue;
        }
        let id = Some(entry.text(&["gamebiz"]))
            .filter(|id| !id.is_empty())
            .unwrap_or_else(|| entry.id());
        if !valid_id(&id) {
            continue;
        }
        let title = match id.split('_').next().unwrap_or_default() {
            "hk4e" => "Genshin Impact".to_string(),
            "hkrpg" => "Honkai: Star Rail".to_string(),
            "nap" => "Zenless Zone Zero".to_string(),
            "bh3" => "Honkai Impact 3rd".to_string(),
            _ => folder
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
        };
        let launcher = entries
            .iter()
            .filter(|e| entry.key.starts_with(&format!("{}\\", e.key)))
            .map(|e| expand_path(&e.text(&["installpath"])))
            .filter(|p| crate::emulators::drive_path_ok(p))
            .find_map(|p| exe_inside(Path::new(&p), "launcher.exe"));
        let Some(program) = launcher else {
            skipped(client, &title);
            continue;
        };
        games.add(
            client,
            Found {
                args: vec![format!("--game={id}")],
                id,
                title,
                program,
                folder,
            },
        )?;
    }
    Ok(games.list())
}

fn wargaming(client: &Client, entries: &[RegistryEntry]) -> Result<Vec<Game>> {
    let mut games = Games::default();
    for entry in entries {
        let uninstall = entry.text(&["uninstallstring"]).to_lowercase();
        if !uninstall.contains("wgc_api.exe") {
            continue;
        }
        let folder = PathBuf::from(entry.install_path());
        if !present(client, &folder)? {
            continue;
        }
        let title = entry.text(&["displayname"]).replace('_', " ");
        let Some(program) = exe_inside(&folder, "wgc_api.exe") else {
            skipped(client, &title);
            continue;
        };
        games.add(
            client,
            Found {
                id: entry.id(),
                title,
                program,
                args: vec!["--open".into()],
                folder,
            },
        )?;
    }
    Ok(games.list())
}

fn humble(client: &Client, config: &Path) -> Result<Vec<Game>> {
    let Some(config) = json(config)? else {
        return Ok(Vec::new());
    };
    let mut games = Games::default();
    let list = config.get("game-collection-4").and_then(Value::as_array);
    for item in list.into_iter().flatten() {
        if !matches!(text(item, "/status"), "downloaded" | "installed") {
            continue;
        }
        let id = text(item, "/machineName");
        let folder = match text(item, "/filePath") {
            "" => inside(Path::new(text(item, "/downloadFilePath")), id),
            path => Some(PathBuf::from(path)),
        };
        let Some(folder) = folder else {
            continue;
        };
        if !present(client, &folder)? {
            continue;
        }
        let title = text(item, "/gameName");
        let Some(program) = exe_inside(&folder, text(item, "/executablePath")) else {
            skipped(client, title);
            continue;
        };
        games.add(
            client,
            Found {
                id: id.into(),
                title: title.into(),
                program,
                args: Vec::new(),
                folder,
            },
        )?;
    }
    Ok(games.list())
}

fn indiegala(client: &Client, installed: &Path) -> Result<Vec<Game>> {
    let Some(installed) = json(installed)? else {
        return Ok(Vec::new());
    };
    let mut games = Games::default();
    for item in installed.as_array().into_iter().flatten() {
        let slug = text(item, "/target/item_data/slugged_name");
        let title = text(item, "/target/item_data/name");
        let base = match text(item, "/path") {
            "" => text(item, "/path/0"),
            path => path,
        };
        let Some(folder) = inside(Path::new(base), slug).filter(|_| valid_id(slug)) else {
            continue;
        };
        if !present(client, &folder)? {
            continue;
        }
        let program = exe_inside(&folder, text(item, "/target/game_data/exe_path"))
            .or_else(|| best_exe(&folder, title));
        let Some(program) = program else {
            skipped(client, title);
            continue;
        };
        games.add(
            client,
            Found {
                id: slug.into(),
                title: title.into(),
                program,
                args: Vec::new(),
                folder,
            },
        )?;
    }
    Ok(games.list())
}

fn legacy(client: &Client, entries: &[RegistryEntry]) -> Result<Vec<Game>> {
    let mut games = Games::default();
    for entry in entries {
        let folder = PathBuf::from(expand_path(&entry.text(&["instdir"])));
        let exe = entry.text(&["gameexe"]);
        if exe.is_empty() || !present(client, &folder)? {
            continue;
        }
        let title = Some(entry.text(&["productname"]))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| entry.id());
        let Some(program) = exe_inside(&folder, &exe) else {
            skipped(client, &title);
            continue;
        };
        let id = entry.text(&["installeruuid"]);
        games.add(
            client,
            Found {
                id: id.trim_matches(['{', '}']).to_string(),
                title,
                program,
                args: Vec::new(),
                folder,
            },
        )?;
    }
    Ok(games.list())
}

const BIG_FISH_CLIENT: &str = "F7315T1L1";

fn bigfish(client: &Client, entries: &[RegistryEntry]) -> Result<Vec<Game>> {
    let mut games = Games::default();
    for entry in entries {
        let id = entry.id();
        let program = PathBuf::from(expand_path(&entry.text(&["executablepath"])));
        if id.eq_ignore_ascii_case(BIG_FISH_CLIENT) || !present(client, &program)? {
            continue;
        }
        let title = entry.text(&["name"]);
        let Some(folder) = program.parent().filter(|_| is_exe(&program)) else {
            skipped(client, &title);
            continue;
        };
        games.add(
            client,
            Found {
                id,
                title,
                folder: folder.to_path_buf(),
                program,
                args: Vec::new(),
            },
        )?;
    }
    Ok(games.list())
}

fn gamejolt(client: &Client, data: &Path) -> Result<Vec<Game>> {
    let Some(packages) = json(&data.join("packages.wttf"))? else {
        return Ok(Vec::new());
    };
    let known = json(&data.join("games.wttf"))?.unwrap_or_default();
    let mut games = Games::default();
    let list = packages.get("objects").and_then(Value::as_object);
    for (id, package) in list.into_iter().flatten() {
        if package.get("install_state").is_some_and(|s| !s.is_null()) {
            continue;
        }
        let folder = PathBuf::from(text(package, "/install_dir"));
        if !present(client, &folder)? {
            continue;
        }
        let game_id = package.get("game_id").and_then(Value::as_u64).unwrap_or(0);
        let title = match text(&known, &format!("/objects/{game_id}/title")) {
            "" => text(package, "/title"),
            title => title,
        };
        let manifest = json(&folder.join(".manifest"))?.unwrap_or_default();
        let files = match text(&manifest, "/gameInfo/dir") {
            "" => folder.join("data"),
            dir => inside(&folder, dir).unwrap_or_else(|| folder.join("data")),
        };
        let listed = |os: &str| {
            let options = package.get("launch_options").and_then(Value::as_array);
            let option = options.into_iter().flatten().find(|o| text(o, "/os") == os);
            option.and_then(|o| exe_inside(&files, text(o, "/executable_path")))
        };
        let program = exe_inside(&files, text(&manifest, "/launchOptions/executable"))
            .or_else(|| listed("windows_64"))
            .or_else(|| listed("windows"));
        let Some(program) = program else {
            skipped(client, title);
            continue;
        };
        games.add(
            client,
            Found {
                id: id.clone(),
                title: title.into(),
                program,
                args: Vec::new(),
                folder,
            },
        )?;
    }
    Ok(games.list())
}

fn meta(client: &Client, libraries: &[PathBuf]) -> Result<Vec<Game>> {
    let mut games = Games::default();
    let mut seen = HashSet::new();
    for library in libraries {
        let manifests = library.join("Manifests");
        if !present(client, &manifests)? {
            continue;
        }
        let mut files: Vec<PathBuf> = std::fs::read_dir(&manifests)?
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                let name = p.to_string_lossy().to_lowercase();
                name.ends_with(".json.mini") || name.ends_with(".json")
            })
            .collect();
        files.sort();
        for file in files {
            let Some(manifest) = json(&file)? else {
                continue;
            };
            let flag = |key: &str| manifest.get(key).and_then(Value::as_bool) == Some(true);
            let name = text(&manifest, "/canonicalName");
            let launch = text(&manifest, "/launchFile");
            if flag("isCore") || flag("thirdParty") || launch.is_empty() || !valid_id(name) {
                continue;
            }
            if !seen.insert(name.to_lowercase()) {
                continue;
            }
            let folder = library.join("Software").join(name);
            if !present(client, &folder)? {
                continue;
            }
            let Some(program) = exe_inside(&folder, launch) else {
                skipped(client, name);
                continue;
            };
            let title = crate::platform::exe_product_name(&program)
                .and_then(|n| crate::platform::sensible_product_name(&n))
                .unwrap_or_else(|| title_case(name));
            games.add(
                client,
                Found {
                    id: name.into(),
                    title,
                    program,
                    args: Vec::new(),
                    folder,
                },
            )?;
        }
    }
    Ok(games.list())
}

#[cfg(test)]
#[path = "clients.tests.rs"]
mod tests;
