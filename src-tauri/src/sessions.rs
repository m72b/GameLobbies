// Play session history (`play_sessions`, written by `tracker`), the session journal, share
// summaries and session backups.
// A session still open when the library opens belongs to a run that ended without closing it: it
// ends at `startedAt + seconds` and is marked `interrupted`, never counted up to "now".
// `start_session` returns the existing row for a game and start time. `games.playtimeSeconds`
// includes store playtime, so it is adjusted by the change in a session's length, never recomputed.
// Exports go to a path from the native save dialog, always `.txt` or `.md`.

use crate::state::AppState;
use crate::types::{now_ms, Game};
use crate::{catalog, db, screenshots};
use anyhow::{anyhow, bail, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use tauri::{AppHandle, Emitter, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

pub const MAX_NOTE_CHARS: usize = 2000;
pub const MAX_SESSION_SCREENSHOTS: usize = 24;
pub const MAX_PAGE: i64 = 200;
pub const MIN_START_MS: i64 = 946_684_800_000;
pub const MAX_SESSION_MS: i64 = 30 * 24 * 3_600_000;
pub const MAX_BACKUP_SESSIONS: usize = 500_000;
const BACKUP_FUTURE_SLACK_MS: i64 = 24 * 3_600_000;

pub fn migrate(db: &Connection) -> Result<()> {
    let columns: HashSet<String> = db
        .prepare("SELECT name FROM pragma_table_info('play_sessions')")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for name in ["edited", "interrupted"] {
        if !columns.contains(name) {
            db.execute_batch(&format!(
                "ALTER TABLE play_sessions ADD COLUMN {name} INTEGER NOT NULL DEFAULT 0;"
            ))?;
        }
    }
    db.execute_batch(
        "CREATE INDEX IF NOT EXISTS play_sessions_started ON play_sessions(startedAt,id);
         CREATE TABLE IF NOT EXISTS session_notes(sessionId INTEGER PRIMARY KEY REFERENCES play_sessions(id) ON DELETE CASCADE,note TEXT NOT NULL,updatedAt INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS session_screenshots(sessionId INTEGER NOT NULL REFERENCES play_sessions(id) ON DELETE CASCADE,screenshotId TEXT NOT NULL REFERENCES game_screenshots(id) ON DELETE CASCADE,PRIMARY KEY(sessionId,screenshotId));
         CREATE INDEX IF NOT EXISTS session_screenshots_shot ON session_screenshots(screenshotId);",
    )?;
    recover_interrupted(db)?;
    Ok(())
}

pub fn recover_interrupted(db: &Connection) -> Result<usize> {
    Ok(db.execute(
        "UPDATE play_sessions SET endedAt=startedAt+MAX(seconds,0)*1000,interrupted=1 WHERE endedAt IS NULL",
        [],
    )?)
}

pub fn start_session(
    db: &Connection,
    game_id: &str,
    started_at: i64,
    seconds: i64,
    source: &str,
) -> Result<Option<i64>> {
    let existing: Option<i64> = db
        .query_row(
            "SELECT id FROM play_sessions WHERE gameId=? AND startedAt=? ORDER BY id LIMIT 1",
            params![game_id, started_at],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(id) = existing {
        db::update_session(db, id, seconds)?;
        return Ok(Some(id));
    }
    let id = db::insert_session(db, game_id, started_at, seconds, source)?;
    if id.is_some() {
        if let Err(e) = crate::backlog::played(db, game_id) {
            log::warn!("Could not update the status of a played game: {e:#}");
        }
    }
    Ok(id)
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SessionShot {
    pub id: String,
    pub src: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SessionEntry {
    pub id: i64,
    pub game_id: String,
    pub game_title: String,
    pub started_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<i64>,
    pub seconds: i64,
    pub source: String,
    pub edited: bool,
    pub interrupted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub screenshots: Vec<SessionShot>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Cursor {
    pub started_at: i64,
    pub id: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SessionPage {
    pub sessions: Vec<SessionEntry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<Cursor>,
    pub store_entries: Vec<crate::stats::StoreAddition>,
}

const ENTRY_SELECT: &str = "SELECT s.id,s.gameId,COALESCE(g.title,s.gameId),s.startedAt,s.endedAt,s.seconds,s.source,s.edited,s.interrupted,n.note FROM play_sessions s LEFT JOIN games g ON g.id=s.gameId LEFT JOIN session_notes n ON n.sessionId=s.id";

fn read_entry(row: &rusqlite::Row) -> rusqlite::Result<SessionEntry> {
    Ok(SessionEntry {
        id: row.get(0)?,
        game_id: row.get(1)?,
        game_title: row.get(2)?,
        started_at: row.get(3)?,
        ended_at: row.get(4)?,
        seconds: row.get::<_, i64>(5)?.max(0),
        source: row.get(6)?,
        edited: row.get::<_, i64>(7)? != 0,
        interrupted: row.get::<_, i64>(8)? != 0,
        note: row.get(9)?,
        screenshots: Vec::new(),
    })
}

fn attach_shots(db: &Connection, entries: &mut [SessionEntry]) -> Result<()> {
    let mut stmt = db.prepare(
        "SELECT t.id,t.file FROM session_screenshots l JOIN game_screenshots t ON t.id=l.screenshotId WHERE l.sessionId=? ORDER BY t.addedAt DESC,t.rowid DESC",
    )?;
    for entry in entries {
        entry.screenshots = stmt
            .query_map([entry.id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .filter(|(_, file)| screenshots::valid_relative(file).is_some())
            .map(|(id, file)| SessionShot {
                id,
                src: format!("{}{file}", screenshots::SHOT_PREFIX),
            })
            .collect();
    }
    Ok(())
}

pub fn entry(db: &Connection, id: i64) -> Result<Option<SessionEntry>> {
    let found = db
        .query_row(&format!("{ENTRY_SELECT} WHERE s.id=?"), [id], read_entry)
        .optional()?;
    let Some(entry) = found else {
        return Ok(None);
    };
    let mut entries = [entry];
    attach_shots(db, &mut entries)?;
    let [entry] = entries;
    Ok(Some(entry))
}

pub fn page(
    db: &Connection,
    game_id: Option<&str>,
    cursor: Option<Cursor>,
    limit: i64,
) -> Result<SessionPage> {
    let limit = limit.clamp(1, MAX_PAGE);
    let mut stmt = db.prepare(&format!(
        "{ENTRY_SELECT} WHERE (?1 IS NULL OR s.gameId=?1) AND (?2 IS NULL OR s.startedAt<?2 OR (s.startedAt=?2 AND s.id<?3)) ORDER BY s.startedAt DESC,s.id DESC LIMIT ?4"
    ))?;
    let mut sessions = stmt
        .query_map(
            params![
                game_id,
                cursor.map(|c| c.started_at),
                cursor.map(|c| c.id),
                limit + 1
            ],
            read_entry,
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let more = sessions.len() as i64 > limit;
    sessions.truncate(limit as usize);
    attach_shots(db, &mut sessions)?;
    let next = more.then(|| sessions.last()).flatten().map(|last| Cursor {
        started_at: last.started_at,
        id: last.id,
    });
    let store_entries = if cursor.is_none() {
        crate::stats::additions(db, game_id)?
    } else {
        Vec::new()
    };
    Ok(SessionPage {
        sessions,
        next,
        store_entries,
    })
}

struct Stored {
    game_id: String,
    ended_at: Option<i64>,
    seconds: i64,
}

fn stored(db: &Connection, id: i64) -> Result<Stored> {
    db.query_row(
        "SELECT gameId,endedAt,seconds FROM play_sessions WHERE id=?",
        [id],
        |row| {
            Ok(Stored {
                game_id: row.get(0)?,
                ended_at: row.get(1)?,
                seconds: row.get::<_, i64>(2)?.max(0),
            })
        },
    )
    .optional()?
    .ok_or_else(|| anyhow!("This session no longer exists."))
}

fn overlaps(
    db: &Connection,
    game_id: &str,
    except: Option<i64>,
    start: i64,
    end: i64,
    now: i64,
) -> Result<bool> {
    let count: i64 = db.query_row(
        "SELECT COUNT(*) FROM play_sessions WHERE gameId=?1 AND id<>COALESCE(?2,-1) AND startedAt<?4 AND COALESCE(endedAt,MAX(?5,startedAt+seconds*1000))>?3",
        params![game_id, except, start, end, now],
        |row| row.get(0),
    )?;
    Ok(count > 0)
}

pub fn validate_times(started_at: i64, ended_at: i64, now: i64) -> Result<i64> {
    if started_at < MIN_START_MS {
        bail!("The start must be after 1 January 2000.");
    }
    if ended_at <= started_at {
        bail!("The end must be after the start.");
    }
    if ended_at > now {
        bail!("The end can't be in the future.");
    }
    if ended_at - started_at < 1000 {
        bail!("A session must be at least one second long.");
    }
    if ended_at - started_at > MAX_SESSION_MS {
        bail!("A session can be at most 30 days long.");
    }
    Ok((ended_at - started_at) / 1000)
}

fn adjust_playtime(db: &Connection, game_id: &str, delta: i64) -> Result<()> {
    if delta != 0 {
        db.execute(
            "UPDATE games SET playtimeSeconds=MAX(0,playtimeSeconds+?1),playtimeMinutes=CAST(MAX(0,playtimeSeconds+?1)/60 AS INTEGER) WHERE id=?2",
            params![delta, game_id],
        )?;
    }
    Ok(())
}

pub fn update(
    db: &Connection,
    id: i64,
    started_at: i64,
    ended_at: i64,
    now: i64,
) -> Result<SessionEntry> {
    let tx = db.unchecked_transaction()?;
    let old = stored(&tx, id)?;
    if old.ended_at.is_none() {
        bail!("This session is still running. Edit it after it ends.");
    }
    let seconds = validate_times(started_at, ended_at, now)?;
    if overlaps(&tx, &old.game_id, Some(id), started_at, ended_at, now)? {
        bail!("These times overlap another session of this game.");
    }
    tx.execute(
        "UPDATE play_sessions SET startedAt=?2,endedAt=?3,seconds=?4,edited=1 WHERE id=?1",
        params![id, started_at, ended_at, seconds],
    )?;
    adjust_playtime(&tx, &old.game_id, seconds - old.seconds)?;
    tx.execute(
        "UPDATE games SET lastPlayed=MAX(COALESCE(lastPlayed,0),?2) WHERE id=?1",
        params![old.game_id, started_at],
    )?;
    tx.commit()?;
    entry(db, id)?.ok_or_else(|| anyhow!("This session no longer exists."))
}

pub fn delete(db: &Connection, id: i64) -> Result<String> {
    let tx = db.unchecked_transaction()?;
    let old = stored(&tx, id)?;
    if old.ended_at.is_none() {
        bail!("This session is still running. Delete it after it ends.");
    }
    tx.execute("DELETE FROM session_screenshots WHERE sessionId=?", [id])?;
    tx.execute("DELETE FROM session_notes WHERE sessionId=?", [id])?;
    tx.execute("DELETE FROM play_sessions WHERE id=?", [id])?;
    adjust_playtime(&tx, &old.game_id, -old.seconds)?;
    tx.commit()?;
    Ok(old.game_id)
}

pub fn clean_note(raw: &str) -> Result<String> {
    let text: String = raw
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
        .collect();
    let text = text.trim().to_string();
    if text.chars().count() > MAX_NOTE_CHARS {
        bail!("A session note can be at most {MAX_NOTE_CHARS} characters.");
    }
    Ok(text)
}

pub fn set_journal(
    db: &Connection,
    id: i64,
    note: &str,
    screenshot_ids: &[String],
    now: i64,
) -> Result<SessionEntry> {
    let note = clean_note(note)?;
    let mut ids: Vec<&str> = Vec::new();
    for shot in screenshot_ids {
        if !ids.contains(&shot.as_str()) {
            ids.push(shot);
        }
    }
    if ids.len() > MAX_SESSION_SCREENSHOTS {
        bail!("A session can have at most {MAX_SESSION_SCREENSHOTS} screenshots.");
    }
    let tx = db.unchecked_transaction()?;
    let session = stored(&tx, id)?;
    for shot in &ids {
        let owned: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM game_screenshots WHERE id=? AND gameId=?)",
            params![shot, session.game_id],
            |row| row.get(0),
        )?;
        if !owned {
            bail!("A chosen screenshot is not one of this game's screenshots.");
        }
    }
    if note.is_empty() {
        tx.execute("DELETE FROM session_notes WHERE sessionId=?", [id])?;
    } else {
        tx.execute(
            "INSERT INTO session_notes(sessionId,note,updatedAt) VALUES(?1,?2,?3) ON CONFLICT(sessionId) DO UPDATE SET note=excluded.note,updatedAt=excluded.updatedAt",
            params![id, note, now],
        )?;
    }
    tx.execute("DELETE FROM session_screenshots WHERE sessionId=?", [id])?;
    for shot in &ids {
        tx.execute(
            "INSERT INTO session_screenshots(sessionId,screenshotId) VALUES(?,?)",
            params![id, shot],
        )?;
    }
    tx.commit()?;
    entry(db, id)?.ok_or_else(|| anyhow!("This session no longer exists."))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Text,
    Markdown,
}

impl Format {
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "txt" => Ok(Self::Text),
            "md" => Ok(Self::Markdown),
            _ => bail!("Choose a text (txt) or Markdown (md) summary."),
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Text => "txt",
            Self::Markdown => "md",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Summary {
    pub title: String,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub seconds: i64,
    pub source: String,
    pub platforms: Vec<String>,
    pub emulators: Vec<(String, String)>,
    pub edited: bool,
    pub interrupted: bool,
    pub note: Option<String>,
    pub utc_offset_minutes: i32,
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

fn civil(ms: i64, offset_minutes: i32) -> (i64, u32, u32, u32, u32, usize) {
    let local = ms + offset_minutes as i64 * 60_000;
    let days = local.div_euclid(86_400_000);
    let of_day = local.rem_euclid(86_400_000) / 60_000;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    let weekday = (days + 4).rem_euclid(7) as usize;
    (
        year,
        month,
        day,
        (of_day / 60) as u32,
        (of_day % 60) as u32,
        weekday,
    )
}

pub fn format_day(ms: i64, offset_minutes: i32) -> String {
    let (y, m, d, _, _, wd) = civil(ms, offset_minutes);
    format!("{} {d} {} {y}", WEEKDAYS[wd], MONTHS[(m - 1) as usize])
}

pub fn format_clock(ms: i64, offset_minutes: i32) -> String {
    let (_, _, _, h, min, _) = civil(ms, offset_minutes);
    format!("{h:02}:{min:02}")
}

pub fn format_offset(offset_minutes: i32) -> String {
    if offset_minutes == 0 {
        return "UTC".into();
    }
    let sign = if offset_minutes < 0 { '-' } else { '+' };
    let abs = offset_minutes.unsigned_abs();
    format!("UTC{sign}{:02}:{:02}", abs / 60, abs % 60)
}

pub fn format_duration(seconds: i64) -> String {
    let total = seconds.max(0);
    if total < 60 {
        format!("{total} sec")
    } else if total < 3600 {
        format!("{} min", total / 60)
    } else {
        format!("{}h {}m", total / 3600, (total % 3600) / 60)
    }
}

fn md_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if "\\`*_{}[]()<>#+-.!|~".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

pub fn format_summary(summary: &Summary, format: Format) -> String {
    let off = summary.utc_offset_minutes;
    let md = format == Format::Markdown;
    let esc = |s: &str| if md { md_escape(s) } else { s.to_string() };
    let start_day = format_day(summary.started_at, off);
    let time = match summary.ended_at {
        Some(end) if format_day(end, off) != start_day => format!(
            "{} – {} {} ({})",
            format_clock(summary.started_at, off),
            format_day(end, off),
            format_clock(end, off),
            format_offset(off)
        ),
        Some(end) => format!(
            "{} – {} ({})",
            format_clock(summary.started_at, off),
            format_clock(end, off),
            format_offset(off)
        ),
        None => crate::messages::tr(
            "{1} – still playing ({2})",
            &[&format_clock(summary.started_at, off), &format_offset(off)],
        ),
    };
    let word = crate::messages::word;
    let mut fields: Vec<(String, String)> = vec![
        (word("Date"), start_day.clone()),
        (word("Time"), time),
        (word("Duration"), format_duration(summary.seconds)),
    ];
    if !summary.platforms.is_empty() {
        fields.push((word("Platform"), summary.platforms.join(", ")));
    }
    for (emulator, system) in &summary.emulators {
        fields.push((word("Emulator"), format!("{emulator} ({system})")));
    }
    fields.push((
        word("Started"),
        if summary.source == "launch" {
            word("Launched from GameLobbies")
        } else {
            word("Detected running")
        },
    ));
    if summary.interrupted {
        fields.push((
            word("Note on timing"),
            word(
                "GameLobbies closed unexpectedly; the end is when the game was last seen running.",
            ),
        ));
    }
    if summary.edited {
        fields.push((word("Times"), word("corrected by hand")));
    }
    let heading = crate::messages::tr("{1} — play session", &[summary.title.trim()]);
    let mut out = String::new();
    if md {
        out.push_str(&format!("# {}\n\n", esc(&heading)));
        for (label, value) in &fields {
            out.push_str(&crate::messages::tr(
                "- **{1}:** {2}",
                &[label, &esc(value)],
            ));
            out.push('\n');
        }
    } else {
        out.push_str(&heading);
        out.push('\n');
        for (label, value) in &fields {
            out.push_str(&crate::messages::tr("{1}: {2}", &[label, value]));
            out.push('\n');
        }
    }
    if let Some(note) = summary.note.as_deref().filter(|n| !n.trim().is_empty()) {
        if md {
            out.push_str(&format!("\n## {}\n\n", word("Note")));
            for line in note.lines() {
                out.push_str(&format!("> {}\n", esc(line)).replace("> \n", ">\n"));
            }
        } else {
            out.push_str(&format!(
                "\n{}\n",
                crate::messages::tr("{1}:", &[&word("Note")])
            ));
            out.push_str(note);
            out.push('\n');
        }
    }
    out
}

fn summary_for(db: &Connection, id: i64, utc_offset_minutes: i32) -> Result<Summary> {
    if !(-14 * 60..=14 * 60).contains(&utc_offset_minutes) {
        bail!("The time zone offset is invalid.");
    }
    let entry = entry(db, id)?.ok_or_else(|| anyhow!("This session no longer exists."))?;
    let game: Option<Game> = db::get_game(db, &entry.game_id)?;
    let mut platforms: Vec<String> = Vec::new();
    let mut emulators = Vec::new();
    if let Some(game) = &game {
        let profiles = db::emulator_profiles(db)?;
        for route in &game.routes {
            if route.source_id == "rom" {
                let system = route
                    .system
                    .as_deref()
                    .map(|s| catalog::system(s).map_or(s.to_string(), |sys| sys.name.into()))
                    .unwrap_or_else(|| "unknown system".into());
                let emulator = route
                    .emulator_id
                    .as_deref()
                    .and_then(|id| profiles.iter().find(|p| p.id == id))
                    .map_or("default emulator".to_string(), |p| p.name.clone());
                let pair = (emulator, system);
                if !emulators.contains(&pair) {
                    emulators.push(pair);
                }
            } else if !route.store.trim().is_empty() && !platforms.contains(&route.store) {
                platforms.push(route.store.clone());
            }
        }
        if platforms.is_empty() && emulators.is_empty() && !game.store.trim().is_empty() {
            platforms.push(game.store.clone());
        }
    }
    Ok(Summary {
        title: entry.game_title,
        started_at: entry.started_at,
        ended_at: entry.ended_at,
        seconds: entry.seconds,
        source: entry.source,
        platforms,
        emulators,
        edited: entry.edited,
        interrupted: entry.interrupted,
        note: entry.note,
        utc_offset_minutes,
    })
}

pub fn share_text(
    db: &Connection,
    id: i64,
    utc_offset_minutes: i32,
    format: Format,
) -> Result<String> {
    Ok(format_summary(
        &summary_for(db, id, utc_offset_minutes)?,
        format,
    ))
}

pub fn export_file_name(title: &str, started_at: i64, offset: i32, format: Format) -> String {
    let (y, m, d, _, _, _) = civil(started_at, offset);
    let clean: String = title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || " -_'&()".contains(c) {
                c
            } else {
                ' '
            }
        })
        .collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean: String = clean.chars().take(80).collect();
    let base = if clean.is_empty() {
        "Play session".into()
    } else {
        clean
    };
    format!("{base} {y:04}-{m:02}-{d:02}.{}", format.extension())
}

pub fn with_extension(path: std::path::PathBuf, format: Format) -> std::path::PathBuf {
    let ok = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(format.extension()));
    if ok {
        path
    } else {
        let mut name = path.file_name().unwrap_or_default().to_os_string();
        name.push(".");
        name.push(format.extension());
        path.with_file_name(name)
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionBackup {
    pub game_id: String,
    pub started_at: i64,
    pub ended_at: i64,
    pub seconds: i64,
    pub source: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub edited: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub interrupted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub screenshot_ids: Vec<String>,
}

pub fn export_all(db: &Connection) -> Result<Vec<SessionBackup>> {
    let mut stmt = db.prepare(
        "SELECT s.id,s.gameId,s.startedAt,s.endedAt,s.seconds,s.source,s.edited,s.interrupted,n.note FROM play_sessions s LEFT JOIN session_notes n ON n.sessionId=s.id WHERE s.endedAt IS NOT NULL ORDER BY s.startedAt,s.id",
    )?;
    let mut shots = db.prepare(
        "SELECT screenshotId FROM session_screenshots WHERE sessionId=? ORDER BY screenshotId",
    )?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                SessionBackup {
                    game_id: row.get(1)?,
                    started_at: row.get(2)?,
                    ended_at: row.get(3)?,
                    seconds: row.get::<_, i64>(4)?.max(0),
                    source: row.get(5)?,
                    edited: row.get::<_, i64>(6)? != 0,
                    interrupted: row.get::<_, i64>(7)? != 0,
                    note: row.get(8)?,
                    screenshot_ids: Vec::new(),
                },
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut out = Vec::with_capacity(rows.len());
    for (id, mut row) in rows {
        row.screenshot_ids = shots
            .query_map([id], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        out.push(row);
    }
    Ok(out)
}

pub fn validate_backup(value: &Value, now: i64) -> Result<Vec<SessionBackup>> {
    let Value::Array(list) = value else {
        bail!("Backup play sessions are invalid.");
    };
    if list.len() > MAX_BACKUP_SESSIONS {
        bail!("Backup has too many play sessions.");
    }
    list.iter()
        .enumerate()
        .map(|(i, raw)| {
            let what = format!("Backup play session {}", i + 1);
            let mut s: SessionBackup = serde_json::from_value(raw.clone())
                .map_err(|e| anyhow!("{what} is invalid: {e}"))?;
            if s.game_id.trim().is_empty() || s.game_id.chars().count() > 512 {
                bail!("{what} has an invalid game id.");
            }
            if !matches!(s.source.as_str(), "launch" | "detected") {
                bail!("{what} has an unknown source.");
            }
            if s.started_at < 0 || s.ended_at <= s.started_at {
                bail!("{what} must end after it starts.");
            }
            if s.ended_at > now + BACKUP_FUTURE_SLACK_MS {
                bail!("{what} ends in the future.");
            }
            if s.ended_at - s.started_at > MAX_SESSION_MS {
                bail!("{what} is longer than 30 days.");
            }
            if s.seconds < 0 || s.seconds > (s.ended_at - s.started_at) / 1000 + 1 {
                bail!("{what} has an invalid length.");
            }
            s.note = match s.note.as_deref() {
                Some(raw) => Some(clean_note(raw).map_err(|e| anyhow!("{what}: {e}"))?)
                    .filter(|n| !n.is_empty()),
                None => None,
            };
            if s.screenshot_ids.len() > MAX_SESSION_SCREENSHOTS
                || s.screenshot_ids
                    .iter()
                    .any(|id| id.is_empty() || id.len() > 128)
            {
                bail!("{what} has invalid screenshots.");
            }
            Ok(s)
        })
        .collect()
}

pub fn restore(db: &Connection, sessions: &[SessionBackup], now: i64) -> Result<usize> {
    let mut added = 0;
    for s in sessions {
        let game_exists: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM games WHERE id=?)",
            [&s.game_id],
            |row| row.get(0),
        )?;
        if !game_exists || overlaps(db, &s.game_id, None, s.started_at, s.ended_at, now)? {
            continue;
        }
        db.execute(
            "INSERT INTO play_sessions(gameId,startedAt,endedAt,seconds,source,edited,interrupted) VALUES(?,?,?,?,?,?,?)",
            params![
                s.game_id,
                s.started_at,
                s.ended_at,
                s.seconds,
                s.source,
                s.edited as i64,
                s.interrupted as i64
            ],
        )?;
        let id = db.last_insert_rowid();
        if let Some(note) = &s.note {
            db.execute(
                "INSERT INTO session_notes(sessionId,note,updatedAt) VALUES(?,?,?)",
                params![id, note, now],
            )?;
        }
        for shot in &s.screenshot_ids {
            db.execute(
                "INSERT OR IGNORE INTO session_screenshots(sessionId,screenshotId) SELECT ?1,id FROM game_screenshots WHERE id=?2 AND gameId=?3",
                params![id, shot, s.game_id],
            )?;
        }
        added += 1;
    }
    Ok(added)
}

type CmdResult<T> = Result<T, String>;

fn err(e: impl Into<anyhow::Error>) -> String {
    format!("{:#}", e.into())
}

#[tauri::command]
pub async fn sessions_page(
    state: State<'_, AppState>,
    game_id: Option<String>,
    cursor: Option<Cursor>,
    limit: Option<i64>,
) -> CmdResult<SessionPage> {
    page(
        &state.db.lock(),
        game_id.as_deref(),
        cursor,
        limit.unwrap_or(50),
    )
    .map_err(err)
}

#[tauri::command]
pub async fn sessions_update(
    app: AppHandle,
    state: State<'_, AppState>,
    id: i64,
    started_at: i64,
    ended_at: i64,
) -> CmdResult<SessionEntry> {
    let entry = update(&state.db.lock(), id, started_at, ended_at, now_ms()).map_err(err)?;
    let _ = app.emit("library:changed", ());
    Ok(entry)
}

#[tauri::command]
pub async fn sessions_delete(app: AppHandle, state: State<'_, AppState>, id: i64) -> CmdResult<()> {
    delete(&state.db.lock(), id).map_err(err)?;
    let _ = app.emit("library:changed", ());
    Ok(())
}

#[tauri::command]
pub async fn sessions_set_journal(
    state: State<'_, AppState>,
    id: i64,
    note: String,
    screenshot_ids: Vec<String>,
) -> CmdResult<SessionEntry> {
    if note.len() > MAX_NOTE_CHARS * 4 + 64 || screenshot_ids.len() > 1000 {
        return Err("The session note is too long.".into());
    }
    set_journal(&state.db.lock(), id, &note, &screenshot_ids, now_ms()).map_err(err)
}

#[tauri::command]
pub async fn sessions_share_text(
    state: State<'_, AppState>,
    id: i64,
    utc_offset_minutes: i32,
    format: String,
) -> CmdResult<String> {
    let format = Format::parse(&format).map_err(err)?;
    share_text(&state.db.lock(), id, utc_offset_minutes, format).map_err(err)
}

#[tauri::command]
pub async fn sessions_export(
    window: WebviewWindow,
    state: State<'_, AppState>,
    id: i64,
    utc_offset_minutes: i32,
    format: String,
) -> CmdResult<Option<String>> {
    let format = Format::parse(&format).map_err(err)?;
    let (text, name) = {
        let conn = state.db.lock();
        let summary = summary_for(&conn, id, utc_offset_minutes).map_err(err)?;
        let name = export_file_name(
            &summary.title,
            summary.started_at,
            utc_offset_minutes,
            format,
        );
        (format_summary(&summary, format), name)
    };
    let (tx, rx) = tokio::sync::oneshot::channel();
    let (label, ext) = match format {
        Format::Text => (crate::messages::word("Text"), "txt"),
        Format::Markdown => (crate::messages::word("Markdown"), "md"),
    };
    window
        .dialog()
        .file()
        .set_parent(&window)
        .set_file_name(name)
        .add_filter(&label, &[ext])
        .save_file(move |path| {
            let _ = tx.send(path);
        });
    let Some(path) = rx.await.ok().flatten().and_then(|p| p.into_path().ok()) else {
        return Ok(None);
    };
    let path = with_extension(path, format);
    std::fs::write(&path, text).map_err(err)?;
    Ok(Some(path.to_string_lossy().into_owned()))
}

#[cfg(test)]
#[path = "sessions.tests.rs"]
mod tests;
