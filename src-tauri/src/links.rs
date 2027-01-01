// Linked games: library entries combined into one game whose routes are the entries' versions,
// named routes, route launch options, and unlinking.
// Nothing is deleted: routes, sessions, screenshots and memories move to the kept game, other
// entries' per-game details stay "parked" under their original ids so unlinking finds them again.
// The renderer sends ids and flags only, never route contents; route names are display text only
// and never part of route identity. Launch options are accepted only where GameLobbies starts a
// program without a shell, are confirmed natively with the exact program, argv and working folder,
// and run only for the command line they were confirmed for (`launch_args_confirmed`).

use crate::db;
use crate::launchers::CustomLauncher;
use crate::local::{LOCAL_SOURCE, ROM_SOURCE};
use crate::types::*;
use crate::validation::{self, display_text, plain_text};
use anyhow::{anyhow, bail, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

pub const MAX_ROUTE_NAME: usize = 60;
pub const MAX_LINK_GAMES: usize = 16;
pub const MAX_ARGS_CHARS: usize = 1_000;
pub const MAX_ARGS: usize = 24;
pub const MAX_ARG_CHARS: usize = 200;
pub const MAX_CONFIRM_CHARS: usize = 2_000;

pub fn migrate(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS game_links(memberId TEXT PRIMARY KEY,gameId TEXT NOT NULL,linkedAt INTEGER NOT NULL,snapshot TEXT NOT NULL);
         CREATE INDEX IF NOT EXISTS game_links_game ON game_links(gameId);
         CREATE TABLE IF NOT EXISTS launch_args_confirmed(exeKey TEXT NOT NULL,argv TEXT NOT NULL,confirmedAt INTEGER NOT NULL,PRIMARY KEY(exeKey,argv));",
    )?;
    Ok(())
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct LinkSnapshot {
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_cover: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub genre: Option<String>,
    pub favorite: bool,
    pub hidden: bool,
    pub playtime_seconds: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_played: Option<i64>,
    pub route_keys: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shared_keys: Vec<String>,
    pub session_starts: Vec<i64>,
    pub screenshot_ids: Vec<String>,
    pub memory_ids: Vec<i64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub completion_ids: Vec<i64>,
    pub took: Vec<String>,
}

const RECORD_FIELDS: [&str; 4] = ["memberId", "gameId", "linkedAt", "snapshot"];
const SNAPSHOT_FIELDS: [&str; 15] = [
    "title",
    "cover",
    "defaultCover",
    "genre",
    "favorite",
    "hidden",
    "playtimeSeconds",
    "lastPlayed",
    "routeKeys",
    "sharedKeys",
    "sessionStarts",
    "screenshotIds",
    "memoryIds",
    "completionIds",
    "took",
];

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LinkRecord {
    pub member_id: String,
    pub game_id: String,
    pub linked_at: i64,
    pub snapshot: LinkSnapshot,
}

fn read_link(row: &rusqlite::Row) -> rusqlite::Result<(String, String, i64, String)> {
    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
}

fn to_record((member_id, game_id, linked_at, raw): (String, String, i64, String)) -> LinkRecord {
    LinkRecord {
        member_id,
        game_id,
        linked_at,
        snapshot: serde_json::from_str(&raw).unwrap_or_else(|e| {
            log::warn!(
                "A game link record could not be read and is treated as empty ({:?} error).",
                e.classify()
            );
            LinkSnapshot::default()
        }),
    }
}

pub fn records_of(conn: &Connection, game_id: &str) -> Result<Vec<LinkRecord>> {
    let mut stmt = conn.prepare(
        "SELECT memberId,gameId,linkedAt,snapshot FROM game_links WHERE gameId=? ORDER BY linkedAt DESC,rowid DESC",
    )?;
    let rows = stmt
        .query_map([game_id], read_link)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows.into_iter().map(to_record).collect())
}

pub fn backup_records(conn: &Connection) -> Result<Vec<LinkRecord>> {
    Ok(all_records(conn)?
        .into_iter()
        .map(|mut r| {
            r.snapshot.screenshot_ids.clear();
            r.snapshot.memory_ids.clear();
            r.snapshot.completion_ids.clear();
            r
        })
        .collect())
}

pub const MAX_BACKUP_LINKS: usize = 100_000;

const MAX_TIME_MS: i64 = 8_640_000_000_000_000;

fn id_ok(id: &str) -> bool {
    !id.is_empty() && id.chars().count() <= 512 && !id.chars().any(char::is_control)
}

pub fn validate_backup(value: &serde_json::Value) -> Result<Vec<LinkRecord>> {
    let list = value
        .as_array()
        .filter(|l| l.len() <= MAX_BACKUP_LINKS)
        .ok_or_else(|| anyhow!("Backup game links are invalid."))?;
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(list.len());
    for entry in list {
        let unknown_field = |value: &serde_json::Value, known: &[&str]| {
            value
                .as_object()
                .is_none_or(|o| o.keys().any(|k| !known.contains(&k.as_str())))
        };
        if unknown_field(entry, &RECORD_FIELDS)
            || entry
                .get("snapshot")
                .is_some_and(|s| unknown_field(s, &SNAPSHOT_FIELDS))
        {
            bail!("Backup game links are invalid.");
        }
        let mut record: LinkRecord = serde_json::from_value(entry.clone())
            .map_err(|e| anyhow!("Backup game links are invalid: {e}"))?;
        let s = &mut record.snapshot;
        s.title = plain_text(&s.title);
        let too_long =
            |v: &Option<String>, max: usize| v.as_ref().is_some_and(|v| v.chars().count() > max);
        if !id_ok(&record.member_id)
            || !id_ok(&record.game_id)
            || record.member_id == record.game_id
            || !seen.insert(record.member_id.clone())
            || s.title.chars().count() > 300
            || too_long(&s.cover, 8_192)
            || too_long(&s.default_cover, 8_192)
            || too_long(&s.genre, 500)
            || !(0..=60_000_000_000).contains(&s.playtime_seconds)
            || !(0..=MAX_TIME_MS).contains(&record.linked_at)
            || s.last_played
                .is_some_and(|t| !(0..=MAX_TIME_MS).contains(&t))
            || (s.route_keys.is_empty() && s.shared_keys.is_empty())
            || s.route_keys.len() > 128
            || s.shared_keys.len() > 128
            || s.route_keys
                .iter()
                .chain(&s.shared_keys)
                .any(|k| k.is_empty() || k.chars().count() > 8_400)
            || s.session_starts.len() > crate::sessions::MAX_BACKUP_SESSIONS
            || s.took.iter().any(|k| Part::from_key(k).is_none())
        {
            bail!("Backup game links are invalid.");
        }
        s.screenshot_ids.clear();
        s.memory_ids.clear();
        s.completion_ids.clear();
        out.push(record);
    }
    Ok(out)
}

pub fn all_records(conn: &Connection) -> Result<Vec<LinkRecord>> {
    let mut stmt = conn.prepare(
        "SELECT memberId,gameId,linkedAt,snapshot FROM game_links ORDER BY gameId,linkedAt,rowid",
    )?;
    let rows = stmt
        .query_map([], read_link)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows.into_iter().map(to_record).collect())
}

fn put_record(conn: &Connection, record: &LinkRecord) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO game_links(memberId,gameId,linkedAt,snapshot) VALUES(?,?,?,?)",
        params![
            record.member_id,
            record.game_id,
            record.linked_at,
            serde_json::to_string(&record.snapshot)?
        ],
    )?;
    Ok(())
}

pub fn restore_records(conn: &Connection, records: &[LinkRecord]) -> Result<HashSet<String>> {
    let backup_games: HashSet<&str> = records.iter().map(|r| r.game_id.as_str()).collect();
    let mut order: Vec<&LinkRecord> = records.iter().collect();
    order.sort_by_key(|r| r.linked_at);
    let mut restored = HashSet::new();
    for record in order {
        let member = record.member_id.as_str();
        let Some(game) = db::get_game(conn, &record.game_id)? else {
            continue;
        };
        let keys: HashSet<String> = game.routes.iter().map(db::route_identity).collect();
        let own = keys
            .iter()
            .filter(|k| record.snapshot.route_keys.contains(k))
            .count();
        let matched = own
            + keys
                .iter()
                .filter(|k| record.snapshot.shared_keys.contains(k))
                .count();
        let linked: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM game_links WHERE memberId=?1 OR gameId=?1)",
            [member],
            |r| r.get(0),
        )?;
        if matched == 0
            || own == keys.len()
            || linked
            || backup_games.contains(member)
            || db::get_game(conn, member)?.is_some()
        {
            continue;
        }
        let added = conn.execute(
            "INSERT OR IGNORE INTO game_links(memberId,gameId,linkedAt,snapshot) VALUES(?,?,?,?)",
            params![
                record.member_id,
                record.game_id,
                record.linked_at,
                serde_json::to_string(&record.snapshot)?
            ],
        )?;
        if added == 1 {
            restored.insert(record.member_id.clone());
        }
    }
    Ok(restored)
}

fn ordered_records(conn: &Connection, game_id: &str) -> Result<Vec<LinkRecord>> {
    let mut list = records_of(conn, game_id)?;
    list.reverse();
    Ok(list)
}

fn within(inner: &LinkRecord, outer: &LinkRecord) -> bool {
    let outer = &outer.snapshot;
    !inner.snapshot.route_keys.is_empty()
        && inner
            .snapshot
            .route_keys
            .iter()
            .all(|k| outer.route_keys.contains(k) || outer.shared_keys.contains(k))
}

fn took(record: &LinkRecord, part: Part) -> bool {
    record.snapshot.took.iter().any(|k| k == part.key())
}

fn container(list: &[LinkRecord], i: usize) -> Option<usize> {
    (i + 1..list.len()).find(|&j| within(&list[i], &list[j]))
}

fn holder(list: &[LinkRecord], i: usize, part: Part, game_id: &str) -> String {
    let scope = container(list, i);
    if let Some(j) =
        (i + 1..list.len()).find(|&j| container(list, j) == scope && took(&list[j], part))
    {
        return list[j].member_id.clone();
    }
    match scope {
        None => game_id.to_string(),
        Some(c) if took(&list[c], part) => holder(list, c, part, game_id),
        Some(c) => list[c].member_id.clone(),
    }
}

pub(crate) fn release_member(conn: &Connection, member_id: &str) -> Result<()> {
    let Some(game_id) = conn
        .query_row(
            "SELECT gameId FROM game_links WHERE memberId=?",
            [member_id],
            |r| r.get::<_, String>(0),
        )
        .optional()?
    else {
        return Ok(());
    };
    let list = ordered_records(conn, &game_id)?;
    if let Some(i) = list.iter().position(|r| r.member_id == member_id) {
        for part in Part::ALL.into_iter().filter(|p| took(&list[i], *p)) {
            let holder = holder(&list, i, part, &game_id);
            swap(conn, part, member_id, &holder)?;
        }
        move_within(conn, &list[i], member_id)?;
    }
    conn.execute("DELETE FROM game_links WHERE memberId=?", [member_id])?;
    Ok(())
}

fn move_within(conn: &Connection, leaving: &LinkRecord, to: &str) -> Result<()> {
    for record in records_of(conn, &leaving.game_id)? {
        if record.member_id != leaving.member_id && within(&record, leaving) {
            conn.execute(
                "UPDATE game_links SET gameId=?1 WHERE memberId=?2",
                params![to, record.member_id],
            )?;
        }
    }
    Ok(())
}

pub(crate) fn delete_members(conn: &Connection, game_id: &str) -> Result<()> {
    let members: Vec<String> = conn
        .prepare("SELECT memberId FROM game_links WHERE gameId=?")?
        .query_map([game_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    conn.execute("DELETE FROM game_links WHERE gameId=?", [game_id])?;
    for member in members {
        if db::get_game(conn, &member)?.is_none() {
            db::delete_game_rows(conn, &member)?;
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Hero,
    Igdb,
    Notes,
    Status,
    Review,
    BeatTimes,
    Input,
    Achievements,
    Retro,
}

impl Part {
    pub const ALL: [Part; 9] = [
        Part::Hero,
        Part::Igdb,
        Part::Notes,
        Part::Status,
        Part::Review,
        Part::BeatTimes,
        Part::Input,
        Part::Achievements,
        Part::Retro,
    ];

    fn table(self) -> &'static str {
        match self {
            Part::Hero => "game_page_custom",
            Part::Igdb => "game_metadata",
            Part::Notes => "game_notes",
            Part::Status => "game_status",
            Part::Review => "game_reviews",
            Part::BeatTimes => "game_beat_times",
            Part::Input => "game_input",
            Part::Achievements => "game_achievement_source",
            Part::Retro => "retro_match",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Part::Hero => "hero",
            Part::Igdb => "igdb",
            Part::Notes => "notes",
            Part::Status => "status",
            Part::Review => "review",
            Part::BeatTimes => "beattimes",
            Part::Input => "input",
            Part::Achievements => "achievements",
            Part::Retro => "retroachievements",
        }
    }

    fn from_key(key: &str) -> Option<Part> {
        Part::ALL.into_iter().find(|p| p.key() == key)
    }
}

fn has_row(conn: &Connection, part: Part, id: &str) -> Result<bool> {
    Ok(conn
        .query_row(
            &format!("SELECT 1 FROM {} WHERE gameId=?", part.table()),
            [id],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

fn has_user_igdb(conn: &Connection, id: &str) -> Result<bool> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM game_metadata WHERE gameId=? AND source='user'",
            [id],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

fn swap(conn: &Connection, part: Part, a: &str, b: &str) -> Result<()> {
    let table = part.table();
    let temp = format!("\u{1}link-swap:{a}");
    conn.execute(
        &format!("UPDATE {table} SET gameId=?1 WHERE gameId=?2"),
        params![temp, a],
    )?;
    conn.execute(
        &format!("UPDATE {table} SET gameId=?1 WHERE gameId=?2"),
        params![a, b],
    )?;
    conn.execute(
        &format!("UPDATE {table} SET gameId=?1 WHERE gameId=?2"),
        params![b, temp],
    )?;
    Ok(())
}

fn edition_trim(c: char) -> bool {
    c.is_whitespace() || ":-–—|·,/()[]".contains(c)
}

pub fn edition_name(original: &str, shared: &str) -> Option<String> {
    let original = plain_text(original);
    let shared = plain_text(shared);
    if original.is_empty() {
        return None;
    }
    let lower = |s: &str| s.chars().flat_map(char::to_lowercase).collect::<String>();
    let (o, s) = (lower(&original), lower(&shared));
    if !s.is_empty() && o.starts_with(&s) && o.chars().count() > s.chars().count() {
        let cut: String = original.chars().skip(shared.chars().count()).collect();
        let trimmed = cut.trim_matches(edition_trim).to_string();
        let rest = trimmed
            .get(..4)
            .filter(|p| p.eq_ignore_ascii_case("for "))
            .map(|_| trimmed[4..].trim().to_string())
            .unwrap_or(trimmed);
        if let Some(name) = validation::stored_route_name(&rest) {
            return Some(name);
        }
    }
    if crate::catalog::title_key(&original) == crate::catalog::title_key(&shared) {
        return None;
    }
    validation::stored_route_name(&original)
}

const XBOX_EDITIONS: [(&str, &str); 4] = [
    ("microsoft.minecraftuwp", "Bedrock Edition"),
    ("microsoft.4297127d64ec6", "Java Edition"),
    ("microsoft.minecrafteducationedition", "Education Edition"),
    ("microsoft.minecraftwindowsbeta", "Bedrock Preview"),
];

pub fn known_edition(route: &GameRoute) -> Option<String> {
    if route.source_id != "xbox-appx" {
        return None;
    }
    let aumid = non_empty(&route.app_id).unwrap_or(&route.launch_target);
    let aumid = aumid.strip_prefix("shell:AppsFolder\\").unwrap_or(aumid);
    let package = aumid
        .split(['_', '!'])
        .next()
        .unwrap_or_default()
        .to_lowercase();
    XBOX_EDITIONS
        .iter()
        .find(|(name, _)| *name == package)
        .map(|(_, edition)| edition.to_string())
}

pub fn route_hint(route: &GameRoute) -> Option<String> {
    if let Some(edition) = known_edition(route) {
        return Some(edition);
    }
    if route.source_id == LOCAL_SOURCE {
        let target = route.launch_target.trim();
        if target.to_lowercase().ends_with(".exe") {
            let stem = std::path::Path::new(target).file_stem()?.to_string_lossy();
            return validation::stored_route_name(&stem);
        }
    }
    None
}

fn label_key(route: &GameRoute) -> String {
    match crate::launchers::route_launcher(route) {
        Some(id) => format!("launcher:{id}"),
        None => route.store.to_lowercase(),
    }
}

pub fn suggest_names(games: &mut [(String, Vec<GameRoute>)], shared: &str) -> Vec<(usize, usize)> {
    let mut suggested = Vec::new();
    for (g, (title, routes)) in games.iter_mut().enumerate() {
        let name = edition_name(title, shared);
        for (r, route) in routes.iter_mut().enumerate() {
            if route.name.is_none() {
                if let Some(name) = known_edition(route).or_else(|| name.clone()) {
                    route.name = Some(name);
                    suggested.push((g, r));
                }
            }
        }
    }
    let label = |route: &GameRoute| {
        (
            label_key(route),
            route.name.clone().unwrap_or_default().to_lowercase(),
        )
    };
    let mut counts: HashMap<(String, String), usize> = HashMap::new();
    for (_, routes) in games.iter() {
        for route in routes {
            *counts.entry(label(route)).or_default() += 1;
        }
    }
    for (g, (_, routes)) in games.iter_mut().enumerate() {
        for (r, route) in routes.iter_mut().enumerate() {
            if route.name.is_none() && counts.get(&label(route)).copied().unwrap_or(0) > 1 {
                if let Some(hint) = route_hint(route) {
                    route.name = Some(hint);
                    suggested.push((g, r));
                }
            }
        }
    }
    suggested
}

pub fn route_display(route: &GameRoute) -> String {
    match route.name.as_deref() {
        Some(name) => display_text(&format!("{} · {name}", route.store), 100),
        None => display_text(&route.store, 100),
    }
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RouteRef {
    pub index: usize,
    pub source_id: String,
    pub launch_target: String,
}

impl RouteRef {
    pub fn check(&self) -> Result<()> {
        if self.index >= 128
            || self.source_id.chars().count() > 128
            || self.launch_target.chars().count() > 8_192
        {
            bail!("Launch route is invalid.");
        }
        Ok(())
    }

    pub fn find<'a>(&self, game: &'a Game) -> Result<&'a GameRoute> {
        self.check()?;
        game.routes
            .get(self.index)
            .filter(|r| r.source_id == self.source_id && r.launch_target == self.launch_target)
            .ok_or_else(|| anyhow!("This game's launch routes changed. Try again."))
    }
}

fn game(conn: &Connection, id: &str) -> Result<Game> {
    db::get_game(conn, id)?.ok_or_else(|| anyhow!("Game not found."))
}

pub fn rename_route(
    conn: &Connection,
    game_id: &str,
    route: &RouteRef,
    name: Option<String>,
) -> Result<()> {
    let game = game(conn, game_id)?;
    route.find(&game)?;
    let mut routes = game.routes;
    routes[route.index].name = name;
    db::set_routes(conn, game_id, routes)
}

pub fn args_exe(route: &GameRoute) -> Result<&str> {
    if crate::launchers::is_launcher_route(route) {
        bail!("This route runs through a custom launcher: its launch options are checked against that launcher.");
    }
    if route.source_id == ROM_SOURCE || non_empty(&route.emulator_id).is_some() {
        bail!(
            "ROMs start with their emulator's arguments. Change them under Settings → Emulators."
        );
    }
    if route.source_id != LOCAL_SOURCE {
        bail!(
            "{} starts this game itself, so GameLobbies can't pass launch options to it. Set them in {} instead.",
            display_text(&route.store, 40),
            display_text(&route.store, 40)
        );
    }
    let target = route.launch_target.trim();
    if !crate::emulators::drive_path_ok(target) || !target.to_lowercase().ends_with(".exe") {
        bail!("Only a game started from its own .exe can have launch options here (not a shortcut, folder or link).");
    }
    refuse_host_program(target)?;
    Ok(target)
}

#[derive(Debug, Clone, PartialEq)]
pub struct ArgsHost {
    pub program: String,
    pub base: Vec<String>,
    pub cwd: String,
    pub launcher: Option<String>,
    key: String,
}

impl ArgsHost {
    pub fn argv(&self, options: &[String]) -> Vec<String> {
        self.base.iter().chain(options).cloned().collect()
    }

    fn noun(&self) -> &'static str {
        if self.launcher.is_some() {
            "launcher"
        } else {
            "game"
        }
    }
}

fn exe_host(route: &GameRoute) -> Result<ArgsHost> {
    let exe = args_exe(route)?;
    let key = crate::tracker::normalize_path(exe).ok_or_else(|| {
        anyhow!("Only a game started from its own .exe can have launch options here.")
    })?;
    let cwd = std::path::Path::new(exe)
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(ArgsHost {
        program: exe.to_string(),
        base: Vec::new(),
        cwd,
        launcher: None,
        key,
    })
}

pub fn launcher_host(l: &CustomLauncher, route: &GameRoute) -> Result<ArgsHost> {
    use crate::launchers as lx;
    if lx::launcher_id_of(route) != Some(l.id.as_str()) {
        bail!("This game belongs to another launcher.");
    }
    let name = display_text(&l.name, 64);
    if lx::is_label_only(l) {
        bail!("{name} has no program, so this route can't have launch options. Its games run directly: set options on the game's own .exe route instead.");
    }
    if l.start_mode == crate::launchers::StartMode::OpenFirst {
        return exe_host(&GameRoute {
            source_id: LOCAL_SOURCE.into(),
            launch_target: route.launch_target.clone(),
            ..Default::default()
        })
        .map_err(|e| {
            anyhow!("{name} is opened first, and then the game starts from its own file. {e}")
        });
    }
    if !crate::emulators::executable_path_ok(&l.executable) {
        bail!("{name}'s program must be a full path to an .exe file.");
    }
    refuse_host_program(&l.executable)?;
    lx::check_launcher_template(&l.args_template, &l.executable)?;
    let target = route.launch_target.as_str();
    if !l
        .kinds()?
        .into_iter()
        .any(|k| lx::target_shape_ok(k, target))
    {
        bail!("This game's target doesn't fit {name}. Add the game again.");
    }
    let base = lx::build_argv(&l.args_template, target)?;
    let cwd = match &l.working_dir {
        Some(dir) => dir.clone(),
        None => std::path::Path::new(&l.executable)
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default(),
    };
    let normal = |p: &str| {
        crate::tracker::normalize_path(p)
            .ok_or_else(|| anyhow!("{name}'s program or working folder is invalid."))
    };
    let key = serde_json::to_string(&["launcher", &normal(&l.executable)?, &normal(&cwd)?])?;
    Ok(ArgsHost {
        program: l.executable.clone(),
        base,
        cwd,
        launcher: Some(name),
        key,
    })
}

pub fn args_host(conn: &Connection, route: &GameRoute) -> Result<ArgsHost> {
    match crate::launchers::launcher_id_of(route) {
        Some(id) => {
            let l = crate::launchers::get(conn, id)?.ok_or_else(|| {
                anyhow!("This game's launcher was deleted. Add the game again to another launcher.")
            })?;
            launcher_host(&l, route)
        }
        None if crate::launchers::is_launcher_route(route) => {
            bail!("This game's launcher route is invalid.")
        }
        None => exe_host(route),
    }
}

fn refuse_host_program(exe: &str) -> Result<()> {
    let refuse = || {
        anyhow!("Launch options can't be used with this program: it runs other programs or scripts from its arguments, or is part of Windows.")
    };
    let normal = crate::tracker::normalize_path(exe).ok_or_else(refuse)?;
    let windows = std::env::var_os("SystemRoot")
        .or_else(|| std::env::var_os("windir"))
        .map(|w| w.to_string_lossy().into_owned())
        .and_then(|w| crate::tracker::normalize_path(&w));
    let in_windows = |folder: &str| crate::tracker::is_within(folder, &normal);
    if windows.as_deref().is_some_and(in_windows) || in_windows(r"c:\windows") {
        return Err(refuse());
    }
    let name = normal.rsplit('\\').next().unwrap_or_default();
    let stem = name.strip_suffix(".exe").unwrap_or(name);
    let numbered = |prefix: &str| {
        stem.strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
    };
    if HOST_PROGRAMS.contains(&stem)
        || stem.starts_with("python")
        || numbered("java")
        || numbered("node")
    {
        return Err(refuse());
    }
    Ok(())
}

const HOST_PROGRAMS: [&str; 20] = [
    "cmd",
    "powershell",
    "pwsh",
    "wscript",
    "cscript",
    "mshta",
    "rundll32",
    "regsvr32",
    "msiexec",
    "node",
    "java",
    "javaw",
    "javaws",
    "javac",
    "bash",
    "sh",
    "wsl",
    "conhost",
    "pythonw",
    "powershell_ise",
];

fn quote(arg: &str) -> Option<String> {
    if !arg.is_empty() && !arg.contains(char::is_whitespace) && !arg.contains(['"', '\'']) {
        return Some(arg.to_string());
    }
    if !arg.contains('"') {
        Some(format!("\"{arg}\""))
    } else if !arg.contains('\'') {
        Some(format!("'{arg}'"))
    } else {
        None
    }
}

pub fn args_text(argv: &[String]) -> Option<String> {
    argv.iter()
        .map(|a| quote(a))
        .collect::<Option<Vec<_>>>()
        .map(|v| v.join(" "))
}

#[cfg(test)]
pub fn prepare_args(route: &GameRoute, text: &str) -> Result<Option<Vec<String>>> {
    prepare_options(&exe_host(route)?, text)
}

pub fn prepare_route_args(
    conn: &Connection,
    route: &GameRoute,
    text: &str,
) -> Result<(ArgsHost, Option<Vec<String>>)> {
    let host = args_host(conn, route)?;
    let argv = prepare_options(&host, text)?;
    Ok((host, argv))
}

pub fn prepare_options(host: &ArgsHost, text: &str) -> Result<Option<Vec<String>>> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    if text.chars().count() > MAX_ARGS_CHARS {
        bail!("Launch options can be at most {MAX_ARGS_CHARS} characters.");
    }
    let noun = host.noun();
    let example = if host.launcher.is_some() {
        r"plugins\settings.ini"
    } else {
        r"config\settings.ini"
    };
    if host.launcher.is_some() && text.contains(['{', '}']) {
        bail!("Launch options can't contain {{ or }}: the launcher's own arguments already pass the game ({{target}}).");
    }
    crate::launch::check_arguments(text, &host.program, &[], noun, example)?;
    let argv = crate::launch::tokenize_arguments(text, noun)?;
    if argv.len() > MAX_ARGS {
        bail!("A route can have at most {MAX_ARGS} launch options.");
    }
    if argv.iter().any(|a| a.chars().count() > MAX_ARG_CHARS) {
        bail!("A launch option can be at most {MAX_ARG_CHARS} characters.");
    }
    if args_text(&argv).is_none() {
        bail!("A launch option can't contain both kinds of quotes.");
    }
    if host.launcher.is_some() {
        check_launcher_options(host, &argv)?;
    }
    Ok(Some(argv))
}

fn check_launcher_options(host: &ArgsHost, options: &[String]) -> Result<()> {
    let name = host.launcher.as_deref().unwrap_or("This launcher");
    let argv = host.argv(options);
    let shown = |s: &str| validation::escape_for_prompt(s).chars().count();
    let chars =
        shown(&host.program) + shown(&host.cwd) + argv.iter().map(|a| shown(a)).sum::<usize>();
    if argv.len() > MAX_ARGS || chars > MAX_CONFIRM_CHARS {
        bail!("{name}'s command line is too long to confirm with launch options. Shorten its arguments or the game's path, or use fewer options: the whole command line can have at most {MAX_ARGS} arguments and {MAX_CONFIRM_CHARS} characters, counting {name}'s own arguments and the game's path.");
    }
    let program_folder = std::path::Path::new(&host.program)
        .parent()
        .and_then(|p| crate::tracker::normalize_path(&p.to_string_lossy()));
    let same_folder =
        program_folder.is_some() && program_folder == crate::tracker::normalize_path(&host.cwd);
    if !same_folder {
        if let Some(token) = crate::launch::first_relative_path(options) {
            bail!(
                "The launch option \"{}\" is a relative path, but {name} runs in a working folder other than its program's folder, so it wouldn't be looked up where it is checked. Use a full path inside {name}'s folder instead, like {}.",
                validation::escape_for_prompt(token),
                std::path::Path::new(&host.program)
                    .with_file_name(r"plugins\settings.ini")
                    .display()
            );
        }
    }
    Ok(())
}

#[cfg(test)]
pub fn valid_stored_args(route: &GameRoute) -> Result<Vec<String>> {
    if non_empty(&route.launch_args).is_none() {
        return Ok(Vec::new());
    }
    stored_options(&exe_host(route)?, route)
}

fn stored_options(host: &ArgsHost, route: &GameRoute) -> Result<Vec<String>> {
    if non_empty(&route.launch_args).is_none() {
        return Ok(Vec::new());
    }
    let argv = crate::launch::parse_launch_arguments(route.launch_args.as_deref());
    let text = args_text(&argv).ok_or_else(|| {
        anyhow!("This game's launch options can't be used. Edit them on its page.")
    })?;
    match prepare_options(host, &text)? {
        Some(checked) if checked == argv => Ok(argv),
        None if argv.is_empty() => Ok(argv),
        _ => bail!("This game's launch options can't be used. Edit them on its page."),
    }
}

fn confirm_key(host: &ArgsHost, options: &[String]) -> Result<(String, String)> {
    Ok((
        host.key.clone(),
        serde_json::to_string(&host.argv(options))?,
    ))
}

pub fn host_confirmed(conn: &Connection, host: &ArgsHost, options: &[String]) -> Result<bool> {
    let (key, argv) = confirm_key(host, options)?;
    Ok(conn
        .query_row(
            "SELECT 1 FROM launch_args_confirmed WHERE exeKey=? AND argv=?",
            params![key, argv],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

pub fn confirm_host_args(conn: &Connection, host: &ArgsHost, options: &[String]) -> Result<()> {
    let (key, argv) = confirm_key(host, options)?;
    conn.execute(
        "INSERT OR REPLACE INTO launch_args_confirmed(exeKey,argv,confirmedAt) VALUES(?,?,?)",
        params![key, argv, now_ms()],
    )?;
    Ok(())
}

#[cfg(test)]
pub fn confirm_args(conn: &Connection, route: &GameRoute, argv: &[String]) -> Result<()> {
    confirm_host_args(conn, &args_host(conn, route)?, argv)
}

fn checked_options(conn: &Connection, host: &ArgsHost, route: &GameRoute) -> Result<Vec<String>> {
    let argv = stored_options(host, route)?;
    if !argv.is_empty() && !host_confirmed(conn, host, &argv)? {
        bail!("Confirm this route's launch options again on its game page.");
    }
    Ok(argv)
}

pub fn checked_stored_args(conn: &Connection, route: &GameRoute) -> Result<Vec<String>> {
    if non_empty(&route.launch_args).is_none() {
        return Ok(Vec::new());
    }
    checked_options(conn, &args_host(conn, route)?, route)
}

pub fn launcher_launch_argv(
    conn: &Connection,
    l: &CustomLauncher,
    route: &GameRoute,
    launch: &crate::launchers::LauncherLaunch,
) -> Result<Vec<String>> {
    if non_empty(&route.launch_args).is_none() {
        return Ok(launch.argv.clone());
    }
    let host = launcher_host(l, route)?;
    if host.base != launch.argv
        || std::path::Path::new(&host.program) != launch.program
        || std::path::Path::new(&host.cwd) != launch.cwd
    {
        bail!("Confirm this route's launch options again on its game page.");
    }
    let options = checked_options(conn, &host, route)?;
    Ok(host.argv(&options))
}

pub fn args_need_confirmation(conn: &Connection, route: &GameRoute) -> bool {
    non_empty(&route.launch_args).is_some() && checked_stored_args(conn, route).is_err()
}

#[cfg(test)]
pub fn args_prompt(game_title: &str, route: &GameRoute, argv: &[String]) -> Result<String> {
    Ok(route_args_prompt(
        &exe_host(route)?,
        game_title,
        route,
        argv,
    ))
}

pub fn numbered(argv: &[String]) -> String {
    argv.iter()
        .enumerate()
        .map(|(i, arg)| format!("  {}. {}", i + 1, validation::escape_for_prompt(arg)))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn options_note(base: usize, options: usize, launcher: &str) -> String {
    let first = base + 1;
    let which = if options == 1 {
        crate::messages::tr("Argument {1} is", &[&first.to_string()])
    } else {
        crate::messages::tr(
            "Arguments {1} to {2} are",
            &[&first.to_string(), &(base + options).to_string()],
        )
    };
    crate::messages::tr(
        "{1} this game's launch options; the others come from {2}'s settings and the game's target.",
        &[&which, launcher],
    )
}

pub fn route_args_prompt(
    host: &ArgsHost,
    game_title: &str,
    route: &GameRoute,
    options: &[String],
) -> String {
    let facts = crate::messages::tr(
        "GameLobbies will run:\n  {1}\n\nArguments (one per line):\n{2}\n\nWorking folder:\n  {3}\n\nFor the game: {4}\nLaunch route: {5}",
        &[
            &validation::escape_for_prompt(&host.program),
            &numbered(&host.argv(options)),
            &validation::escape_for_prompt(&host.cwd),
            &display_text(game_title, 80),
            &route_display(route),
        ],
    );
    let end = crate::messages::word(
        "Play runs exactly this from now on when this route is chosen. Save only options you trust.",
    );
    match &host.launcher {
        None => format!("{facts}\n\n{end}"),
        Some(name) => format!(
            "{facts}\n{}\n\n{} {end}",
            crate::messages::tr("Launcher: {1}", &[name]),
            options_note(host.base.len(), options.len(), name)
        ),
    }
}

pub fn set_args(
    conn: &Connection,
    game_id: &str,
    route: &RouteRef,
    argv: Option<&[String]>,
) -> Result<()> {
    let game = game(conn, game_id)?;
    route.find(&game)?;
    let mut routes = game.routes;
    routes[route.index].launch_args = argv.map(serde_json::to_string).transpose()?;
    db::set_routes(conn, game_id, routes)
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LinkChoices {
    pub keep: String,
    pub title_from: String,
    #[serde(default)]
    pub custom_title: Option<String>,
    pub cover_from: String,
    pub hero_from: String,
    pub notes_from: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_from: Option<String>,
    pub igdb_from: String,
    pub favorite: bool,
}

#[derive(Debug, Default, Clone)]
struct Resolved {
    title_from: Option<String>,
    custom_title: Option<String>,
    cover: Option<String>,
    hero: Option<String>,
    notes: Option<String>,
    status: Option<String>,
    review: Option<String>,
    igdb: Option<String>,
    favorite: Option<bool>,
}

fn check_ids(ids: &[String]) -> Result<()> {
    if ids.len() < 2 {
        bail!("Choose at least two games to link.");
    }
    if ids.len() > MAX_LINK_GAMES {
        bail!("You can link at most {MAX_LINK_GAMES} games at once.");
    }
    let unique: HashSet<&String> = ids.iter().collect();
    if unique.len() != ids.len() {
        bail!("Choose two different games to link.");
    }
    Ok(())
}

fn resolve_choices(ids: &[String], choices: &LinkChoices) -> Result<(String, Resolved)> {
    let listed = |id: &String, what: &str| -> Result<String> {
        if ids.contains(id) {
            Ok(id.clone())
        } else {
            bail!("Choose the {what} from one of the games being linked.")
        }
    };
    let keep = listed(&choices.keep, "game to keep")?;
    let custom = match choices.custom_title.as_deref().map(plain_text) {
        Some(t) if t.is_empty() => None,
        Some(t) if t.chars().count() > 300 => bail!("The title can be at most 300 characters."),
        other => other,
    };
    Ok((
        keep,
        Resolved {
            title_from: Some(listed(&choices.title_from, "title")?),
            custom_title: custom,
            cover: Some(listed(&choices.cover_from, "cover")?),
            hero: Some(listed(&choices.hero_from, "page art")?),
            notes: Some(listed(&choices.notes_from, "notes")?),
            status: choices
                .status_from
                .as_ref()
                .map(|id| listed(id, "status"))
                .transpose()?,
            review: choices
                .review_from
                .as_ref()
                .map(|id| listed(id, "review"))
                .transpose()?,
            igdb: Some(listed(&choices.igdb_from, "IGDB details")?),
            favorite: Some(choices.favorite),
        },
    ))
}

fn seconds(game: &Game) -> i64 {
    game.playtime_seconds.unwrap_or(game.playtime_minutes * 60)
}

fn custom_cover(game: &Game) -> bool {
    non_empty(&game.cover).is_some() && game.cover != game.default_cover
}

fn load(conn: &Connection, ids: &[String]) -> Result<Vec<Game>> {
    ids.iter()
        .map(|id| {
            db::get_game(conn, id)?
                .ok_or_else(|| anyhow!("One of the selected games no longer exists."))
        })
        .collect()
}

fn final_title(games: &[Game], keep: &Game, resolved: &Resolved) -> String {
    if let Some(custom) = &resolved.custom_title {
        return custom.clone();
    }
    resolved
        .title_from
        .as_deref()
        .and_then(|id| games.iter().find(|g| g.id == id))
        .map_or_else(|| keep.title.clone(), |g| g.title.clone())
}

fn winner(
    conn: &Connection,
    part: Part,
    keep: &str,
    source: &str,
    resolved: &Resolved,
) -> Result<bool> {
    let choice = match part {
        Part::Hero => resolved.hero.as_deref(),
        Part::Igdb => resolved.igdb.as_deref(),
        Part::Notes => resolved.notes.as_deref(),
        Part::Status => resolved.status.as_deref(),
        Part::Review => resolved.review.as_deref(),
        Part::BeatTimes | Part::Input | Part::Achievements | Part::Retro => None,
    };
    let source_wins = match choice {
        Some(id) => id == source,
        None => match part {
            Part::Igdb => !has_user_igdb(conn, keep)? && has_user_igdb(conn, source)?,
            _ => !has_row(conn, part, keep)?,
        },
    };
    Ok(source_wins && has_row(conn, part, source)?)
}

fn column<T: rusqlite::types::FromSql>(conn: &Connection, sql: &str, id: &str) -> Result<Vec<T>> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt
        .query_map([id], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<T>>>()?;
    Ok(rows)
}

pub fn link(
    conn: &mut Connection,
    ids: &[String],
    choices: Option<&LinkChoices>,
) -> Result<(String, Vec<String>)> {
    check_ids(ids)?;
    let (keep_id, resolved) = match choices {
        Some(c) => resolve_choices(ids, c)?,
        None => (ids[0].clone(), Resolved::default()),
    };
    let games = load(conn, ids)?;
    let keep = games
        .iter()
        .find(|g| g.id == keep_id)
        .cloned()
        .ok_or_else(|| anyhow!("Game not found."))?;
    let sources: Vec<Game> = games.iter().filter(|g| g.id != keep_id).cloned().collect();
    let title = final_title(&games, &keep, &resolved);
    let mut named: Vec<(String, Vec<GameRoute>)> = std::iter::once(&keep)
        .chain(sources.iter())
        .map(|g| (g.title.clone(), g.routes.clone()))
        .collect();
    if choices.is_some() {
        suggest_names(&mut named, &title);
    }
    let now = now_ms();
    let tx = conn.transaction()?;
    let mut routes = named[0].1.clone();
    let mut total = seconds(&keep);
    let mut last = keep.last_played.unwrap_or(0);
    let mut linked = Vec::new();
    for (source, (_, source_routes)) in sources.iter().zip(named.iter().skip(1)) {
        let sid = source.id.as_str();
        let have: HashSet<String> = routes.iter().map(db::route_identity).collect();
        let mut route_keys: Vec<String> = Vec::new();
        let mut shared_keys: Vec<String> = Vec::new();
        for route in source_routes {
            let key = db::route_identity(route);
            let list = if have.contains(&key) {
                &mut shared_keys
            } else {
                &mut route_keys
            };
            if !list.contains(&key) {
                list.push(key);
            }
        }
        db::merge_routes_into(&mut routes, source_routes);
        let mut snapshot = LinkSnapshot {
            title: source.title.clone(),
            cover: source.cover.clone(),
            default_cover: source.default_cover.clone(),
            genre: source.genre.clone(),
            favorite: source.favorite,
            hidden: source.hidden,
            playtime_seconds: seconds(source),
            last_played: source.last_played,
            route_keys,
            shared_keys,
            session_starts: column(
                &tx,
                "SELECT startedAt FROM play_sessions WHERE gameId=? ORDER BY startedAt",
                sid,
            )?,
            screenshot_ids: Vec::new(),
            memory_ids: column(
                &tx,
                "SELECT id FROM game_memories WHERE gameId=? ORDER BY id",
                sid,
            )?,
            completion_ids: crate::backlog::link_game(&tx, &keep_id, sid)?,
            took: Vec::new(),
        };
        let shots: Vec<String> =
            column(&tx, "SELECT id FROM game_screenshots WHERE gameId=?", sid)?;
        tx.execute(
            "UPDATE play_sessions SET gameId=?1 WHERE gameId=?2",
            params![keep_id, sid],
        )?;
        tx.execute(
            "UPDATE OR IGNORE game_screenshots SET gameId=?1 WHERE gameId=?2",
            params![keep_id, sid],
        )?;
        snapshot.screenshot_ids = shots
            .into_iter()
            .filter(|id| {
                tx.query_row(
                    "SELECT 1 FROM game_screenshots WHERE id=? AND gameId=?",
                    params![id, keep_id],
                    |_| Ok(()),
                )
                .optional()
                .ok()
                .flatten()
                .is_some()
            })
            .collect();
        tx.execute(
            "UPDATE game_memories SET gameId=?1 WHERE gameId=?2",
            params![keep_id, sid],
        )?;
        for route in &source.routes {
            crate::game_shortcuts::hand_over(&tx, sid, &keep_id, route, false)?;
        }
        crate::save_backups::link_game(&tx, &keep_id, sid)?;
        crate::collections::link_game(&tx, &keep_id, sid)?;
        crate::achievements::retro_db::forget_automatic(&tx, sid)?;
        crate::achievements::retro_db::forget_automatic(&tx, &keep_id)?;
        for part in Part::ALL {
            if winner(&tx, part, &keep_id, sid, &resolved)? {
                swap(&tx, part, &keep_id, sid)?;
                snapshot.took.push(part.key().to_string());
                if part == Part::Igdb && resolved.igdb.as_deref() == Some(sid) {
                    tx.execute(
                        "UPDATE game_metadata SET source='user' WHERE gameId=?",
                        [&keep_id],
                    )?;
                }
            }
        }
        tx.execute(
            "UPDATE OR IGNORE install_sizes SET gameId=?1 WHERE gameId=?2",
            params![keep_id, sid],
        )?;
        tx.execute("DELETE FROM install_sizes WHERE gameId=?", [sid])?;
        tx.execute("DELETE FROM game_art WHERE gameId=?", [sid])?;
        tx.execute("DELETE FROM wikimedia_match WHERE gameId=?", [sid])?;
        tx.execute(
            "UPDATE game_links SET gameId=?1 WHERE gameId=?2",
            params![keep_id, sid],
        )?;
        put_record(
            &tx,
            &LinkRecord {
                member_id: source.id.clone(),
                game_id: keep_id.clone(),
                linked_at: now,
                snapshot,
            },
        )?;
        tx.execute("DELETE FROM games WHERE id=?", [sid])?;
        total += seconds(source);
        last = last.max(source.last_played.unwrap_or(0));
        linked.push(source.id.clone());
    }
    if routes.len() > 128 {
        bail!("A game can have at most 128 launch routes.");
    }
    let cover_game = match resolved.cover.as_deref() {
        Some(id) => games.iter().find(|g| g.id == id).cloned(),
        None => std::iter::once(&keep)
            .chain(sources.iter())
            .find(|g| custom_cover(g))
            .cloned(),
    };
    let cover = match &cover_game {
        Some(g) => g.cover.clone().or_else(|| g.default_cover.clone()),
        None => std::iter::once(&keep)
            .chain(sources.iter())
            .find_map(|g| g.cover.clone()),
    };
    let default_cover = cover_game
        .as_ref()
        .and_then(|g| g.default_cover.clone())
        .or_else(|| {
            std::iter::once(&keep)
                .chain(sources.iter())
                .find_map(|g| g.default_cover.clone())
        });
    let favorite = resolved
        .favorite
        .unwrap_or(keep.favorite || sources.iter().any(|g| g.favorite));
    db::save_patch(
        &tx,
        &GamePatch {
            title: Some(title),
            cover,
            default_cover,
            genre: keep
                .genre
                .clone()
                .or_else(|| sources.iter().find_map(|g| g.genre.clone())),
            playtime_seconds: Some(total),
            playtime_minutes: Some(total.div_euclid(60)),
            last_played: (last != 0).then_some(last),
            favorite: Some(favorite),
            hidden: Some(keep.hidden || sources.iter().any(|g| g.hidden)),
            routes: Some(routes),
            ..GamePatch::from(&keep)
        },
    )?;
    crate::backloggd::games_linked(&tx, &keep_id, &linked, now)?;
    tx.execute("DELETE FROM game_art WHERE gameId=?", [&keep_id])?;
    tx.execute(
        "DELETE FROM game_metadata WHERE gameId=? AND source<>'user'",
        [&keep_id],
    )?;
    tx.execute(
        "DELETE FROM wikimedia_match WHERE gameId=? AND source<>'user'",
        [&keep_id],
    )?;
    tx.commit()?;
    Ok((keep_id, linked))
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PreviewRoute {
    pub game_id: String,
    pub store: String,
    pub source_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub suggested: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub installed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owned: Option<bool>,
    pub target: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PreviewGame {
    pub id: String,
    pub title: String,
    pub store: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover: Option<String>,
    pub custom_cover: bool,
    pub favorite: bool,
    pub hidden: bool,
    pub playtime_seconds: i64,
    pub sessions: i64,
    pub screenshots: i64,
    pub has_hero: bool,
    pub has_notes: bool,
    pub has_review: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub igdb_name: Option<String>,
    pub igdb_chosen: bool,
    pub linked: usize,
}

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Conflicts {
    pub title: bool,
    pub cover: bool,
    pub hero: bool,
    pub notes: bool,
    pub status: bool,
    pub review: bool,
    pub igdb: bool,
    pub favorite: bool,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LinkPreview {
    pub games: Vec<PreviewGame>,
    pub routes: Vec<PreviewRoute>,
    pub conflicts: Conflicts,
    pub defaults: LinkChoices,
    pub playtime_seconds: i64,
    pub sessions: i64,
}

fn count(conn: &Connection, sql: &str, id: &str) -> Result<i64> {
    Ok(conn.query_row(sql, [id], |r| r.get(0))?)
}

fn preview_game(conn: &Connection, game: &Game) -> Result<PreviewGame> {
    let id = game.id.as_str();
    let (igdb_name, igdb_chosen) = conn
        .query_row(
            "SELECT json,source FROM game_metadata WHERE gameId=? AND igdbId IS NOT NULL",
            [id],
            |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?
        .map(|(json, source)| {
            let name = json
                .and_then(|j| serde_json::from_str::<serde_json::Value>(&j).ok())
                .and_then(|v| {
                    v.get("name")
                        .and_then(|n| n.as_str())
                        .map(|n| display_text(n, 120))
                });
            (name, source == "user")
        })
        .unwrap_or((None, false));
    Ok(PreviewGame {
        id: game.id.clone(),
        title: game.title.clone(),
        store: game.store.clone(),
        cover: game.cover.clone().or_else(|| game.default_cover.clone()),
        custom_cover: custom_cover(game),
        favorite: game.favorite,
        hidden: game.hidden,
        playtime_seconds: seconds(game),
        sessions: count(
            conn,
            "SELECT COUNT(*) FROM play_sessions WHERE gameId=?",
            id,
        )?,
        screenshots: count(
            conn,
            "SELECT COUNT(*) FROM game_screenshots WHERE gameId=?",
            id,
        )?,
        has_hero: has_row(conn, Part::Hero, id)?,
        has_notes: count(
            conn,
            "SELECT COUNT(*) FROM game_notes WHERE gameId=? AND (rating IS NOT NULL OR notes<>'')",
            id,
        )? > 0,
        has_review: has_row(conn, Part::Review, id)?,
        status: crate::backlog::status_of(conn, id)?,
        igdb_name,
        igdb_chosen,
        linked: count(conn, "SELECT COUNT(*) FROM game_links WHERE gameId=?", id)? as usize,
    })
}

pub fn preview(conn: &Connection, ids: &[String], title: Option<&str>) -> Result<LinkPreview> {
    check_ids(ids)?;
    let games = load(conn, ids)?;
    let summaries = games
        .iter()
        .map(|g| preview_game(conn, g))
        .collect::<Result<Vec<_>>>()?;
    let keep = &games[0];
    let shared = title
        .map(plain_text)
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| keep.title.clone());
    let mut named: Vec<(String, Vec<GameRoute>)> = games
        .iter()
        .map(|g| (g.title.clone(), g.routes.clone()))
        .collect();
    let suggested: HashSet<(usize, usize)> =
        suggest_names(&mut named, &shared).into_iter().collect();
    let mut combined: Vec<(GameRoute, String, bool)> = Vec::new();
    for (g, (_, routes)) in named.iter().enumerate() {
        for (r, route) in routes.iter().enumerate() {
            let key = db::route_identity(route);
            if combined
                .iter()
                .any(|(c, _, _)| db::route_identity(c) == key)
            {
                continue;
            }
            combined.push((
                route.clone(),
                games[g].id.clone(),
                suggested.contains(&(g, r)),
            ));
        }
    }
    let routes = combined
        .into_iter()
        .map(|(route, game_id, suggested)| PreviewRoute {
            game_id,
            store: route.store.clone(),
            source_id: route.source_id.clone(),
            name: route.name.clone(),
            suggested,
            installed: route.installed,
            owned: route.owned,
            target: route.launch_target.clone(),
        })
        .collect();
    let distinct = |values: Vec<String>| values.iter().collect::<HashSet<_>>().len() > 1;
    let conflicts = Conflicts {
        title: distinct(
            games
                .iter()
                .map(|g| crate::catalog::title_key(&g.title))
                .collect(),
        ),
        cover: summaries.iter().filter(|g| g.custom_cover).count() > 1
            || distinct(
                games
                    .iter()
                    .filter_map(|g| g.cover.clone().or(g.default_cover.clone()))
                    .collect(),
            ),
        hero: summaries.iter().filter(|g| g.has_hero).count() > 1,
        notes: summaries.iter().filter(|g| g.has_notes).count() > 1,
        status: distinct(summaries.iter().filter_map(|g| g.status.clone()).collect()),
        review: summaries.iter().filter(|g| g.has_review).count() > 1,
        igdb: distinct(
            summaries
                .iter()
                .filter_map(|g| g.igdb_name.clone())
                .collect(),
        ),
        favorite: summaries.iter().any(|g| g.favorite) && !summaries.iter().all(|g| g.favorite),
    };
    let first_with = |f: &dyn Fn(&PreviewGame) -> bool| {
        summaries
            .iter()
            .find(|g| f(g))
            .unwrap_or(&summaries[0])
            .id
            .clone()
    };
    let defaults = LinkChoices {
        keep: keep.id.clone(),
        title_from: keep.id.clone(),
        custom_title: None,
        cover_from: first_with(&|g| g.custom_cover),
        hero_from: first_with(&|g| g.has_hero),
        notes_from: first_with(&|g| g.has_notes),
        status_from: Some(first_with(&|g| g.status.is_some())),
        review_from: Some(first_with(&|g| g.has_review)),
        igdb_from: summaries
            .iter()
            .find(|g| g.igdb_chosen)
            .map_or_else(|| first_with(&|g| g.igdb_name.is_some()), |g| g.id.clone()),
        favorite: summaries.iter().any(|g| g.favorite),
    };
    Ok(LinkPreview {
        playtime_seconds: summaries.iter().map(|g| g.playtime_seconds).sum(),
        sessions: summaries.iter().map(|g| g.sessions).sum(),
        games: summaries,
        routes,
        conflicts,
        defaults,
    })
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UnlinkPreview {
    pub title: String,
    pub routes: Vec<String>,
    pub remaining: Vec<String>,
    pub restores: bool,
    pub sessions: i64,
    pub playtime_seconds: i64,
}

struct Plan {
    game: Game,
    moving: Vec<usize>,
    copies: Vec<usize>,
    member: Option<LinkRecord>,
    new_id: String,
    restores: bool,
    title: String,
    sessions: Vec<i64>,
    seconds: i64,
}

fn plan(conn: &Connection, game_id: &str, route: &RouteRef) -> Result<Plan> {
    let game = game(conn, game_id)?;
    let chosen = route.find(&game)?;
    let key = db::route_identity(chosen);
    let records = records_of(conn, game_id)?;
    let member = records
        .iter()
        .find(|r| r.snapshot.route_keys.contains(&key))
        .or_else(|| {
            records
                .iter()
                .find(|r| r.snapshot.shared_keys.contains(&key))
        })
        .cloned();
    let indexes = |keys: &[String]| -> Vec<usize> {
        game.routes
            .iter()
            .enumerate()
            .filter(|(_, r)| keys.contains(&db::route_identity(r)))
            .map(|(i, _)| i)
            .collect()
    };
    let (moving, copies): (Vec<usize>, Vec<usize>) = match &member {
        Some(m) => (
            indexes(&m.snapshot.route_keys),
            indexes(&m.snapshot.shared_keys),
        ),
        None => (vec![route.index], Vec::new()),
    };
    if moving.len() >= game.routes.len() {
        bail!(match &member {
            Some(_) => "Every launch route of this game came from that entry, so there is nothing to split off.",
            None => "This is the game's only launch route.",
        });
    }
    if moving.is_empty() && copies.is_empty() {
        bail!("None of that entry's launch routes are part of this game any more, so there is nothing to split off.");
    }
    let (new_id, restores, title, sessions, seconds) = match &member {
        Some(m) => {
            let free = db::get_game(conn, &m.member_id)?.is_none();
            let new_id = if free {
                m.member_id.clone()
            } else {
                format!("linked:{}", uuid::Uuid::new_v4().simple())
            };
            let mut sessions = Vec::new();
            for start in &m.snapshot.session_starts {
                if let Some(id) = conn
                    .query_row(
                        "SELECT id FROM play_sessions WHERE gameId=? AND startedAt=?",
                        params![game_id, start],
                        |r| r.get::<_, i64>(0),
                    )
                    .optional()?
                {
                    sessions.push(id);
                }
            }
            let title = Some(plain_text(&m.snapshot.title))
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| game.title.clone());
            (
                new_id,
                free,
                title,
                sessions,
                m.snapshot.playtime_seconds.clamp(0, seconds(&game)),
            )
        }
        None => {
            let label = chosen.name.clone().unwrap_or_else(|| chosen.store.clone());
            let title = display_text(&format!("{} ({label})", game.title), 300);
            (
                format!("linked:{}", uuid::Uuid::new_v4().simple()),
                false,
                title,
                Vec::new(),
                0,
            )
        }
    };
    Ok(Plan {
        game,
        moving,
        copies,
        member,
        new_id,
        restores,
        title,
        sessions,
        seconds,
    })
}

pub fn unlink_preview(conn: &Connection, game_id: &str, route: &RouteRef) -> Result<UnlinkPreview> {
    let p = plan(conn, game_id, route)?;
    let (moving, remaining): (Vec<_>, Vec<_>) = p
        .game
        .routes
        .iter()
        .enumerate()
        .partition(|(i, _)| p.moving.contains(i));
    let leaving: Vec<String> = moving
        .iter()
        .map(|(_, r)| route_display(r))
        .chain(p.copies.iter().map(|i| route_display(&p.game.routes[*i])))
        .collect();
    Ok(UnlinkPreview {
        title: p.title,
        routes: leaving,
        remaining: remaining
            .into_iter()
            .map(|(_, r)| route_display(r))
            .collect(),
        restores: p.member.is_some(),
        sessions: p.sessions.len() as i64,
        playtime_seconds: p.seconds,
    })
}

pub fn unlink(conn: &mut Connection, game_id: &str, route: &RouteRef) -> Result<String> {
    let p = plan(conn, game_id, route)?;
    let (moving, remaining): (Vec<_>, Vec<_>) = p
        .game
        .routes
        .iter()
        .cloned()
        .enumerate()
        .partition(|(i, _)| p.moving.contains(i));
    let mut moving: Vec<GameRoute> = moving.into_iter().map(|(_, r)| r).collect();
    let remaining: Vec<GameRoute> = remaining.into_iter().map(|(_, r)| r).collect();
    let own_routes = moving.len();
    moving.extend(p.copies.iter().map(|i| p.game.routes[*i].clone()));
    let game = &p.game;
    let tx = conn.transaction()?;
    if let Some(m) = &p.member {
        if p.restores {
            release_member(&tx, &m.member_id)?;
        } else {
            move_within(&tx, m, &p.new_id)?;
            tx.execute("DELETE FROM game_links WHERE memberId=?", [&m.member_id])?;
        }
    }
    let new_game = match &p.member {
        Some(m) => {
            let s = &m.snapshot;
            GamePatch {
                id: p.new_id.clone(),
                title: Some(p.title.clone()),
                cover: s.cover.clone(),
                default_cover: s.default_cover.clone(),
                store: Some(moving[0].store.clone()),
                genre: s.genre.clone(),
                playtime_seconds: Some(p.seconds),
                playtime_minutes: Some(p.seconds.div_euclid(60)),
                last_played: s.last_played,
                hidden: Some(s.hidden),
                favorite: Some(s.favorite),
                routes: Some(moving.clone()),
            }
        }
        None => {
            let store_seconds = moving
                .iter()
                .map(|r| r.playtime_minutes.unwrap_or(0) * 60)
                .sum::<i64>();
            GamePatch {
                id: p.new_id.clone(),
                title: Some(p.title.clone()),
                cover: game.default_cover.clone(),
                default_cover: game.default_cover.clone(),
                store: Some(moving[0].store.clone()),
                genre: game.genre.clone(),
                playtime_seconds: Some(store_seconds),
                playtime_minutes: Some(store_seconds.div_euclid(60)),
                last_played: moving.iter().filter_map(|r| r.last_played).max(),
                hidden: Some(game.hidden),
                favorite: Some(false),
                routes: Some(moving.clone()),
            }
        }
    };
    db::save_patch(&tx, &new_game)?;
    let left = (seconds(game) - p.seconds).max(0);
    db::save_patch(
        &tx,
        &GamePatch {
            playtime_seconds: Some(left),
            playtime_minutes: Some(left.div_euclid(60)),
            routes: Some(remaining),
            ..GamePatch::new(game_id)
        },
    )?;
    for (i, route) in moving.iter().enumerate() {
        crate::game_shortcuts::hand_over(&tx, game_id, &p.new_id, route, i >= own_routes)?;
    }
    let own_keys: Vec<String> = moving[..own_routes]
        .iter()
        .map(db::route_identity)
        .collect();
    crate::save_backups::unlink_game(
        &tx,
        game_id,
        &p.new_id,
        &own_keys,
        p.member.as_ref().map(|m| m.member_id.as_str()),
    )?;
    crate::collections::unlink_game(&tx, game_id, &p.new_id)?;
    for id in &p.sessions {
        tx.execute(
            "UPDATE play_sessions SET gameId=?1 WHERE id=?2 AND gameId=?3",
            params![p.new_id, id, game_id],
        )?;
    }
    if let Some(m) = &p.member {
        for id in &m.snapshot.screenshot_ids {
            tx.execute(
                "UPDATE OR IGNORE game_screenshots SET gameId=?1 WHERE id=?2 AND gameId=?3",
                params![p.new_id, id, game_id],
            )?;
        }
        for id in &m.snapshot.memory_ids {
            tx.execute(
                "UPDATE game_memories SET gameId=?1 WHERE id=?2 AND gameId=?3",
                params![p.new_id, id, game_id],
            )?;
        }
        crate::backlog::unlink_game(&tx, game_id, &p.new_id, &m.snapshot.completion_ids)?;
    }
    for id in [game_id, p.new_id.as_str()] {
        tx.execute("DELETE FROM game_art WHERE gameId=?", [id])?;
    }
    tx.execute(
        "DELETE FROM game_metadata WHERE gameId=? AND source<>'user'",
        [game_id],
    )?;
    tx.execute(
        "DELETE FROM wikimedia_match WHERE gameId=? AND source<>'user'",
        [game_id],
    )?;
    crate::achievements::retro_db::forget_automatic(&tx, game_id)?;
    crate::achievements::retro_db::forget_automatic(&tx, &p.new_id)?;
    crate::health::remember_separate(&tx, game_id, &p.new_id)?;
    tx.commit()?;
    Ok(p.new_id)
}

#[cfg(test)]
#[path = "links.tests.rs"]
mod tests;
