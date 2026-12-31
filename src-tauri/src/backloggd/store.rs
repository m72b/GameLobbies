//! Backloggd tables (added by the idempotent migration; no `user_version` change; none of them
//! is in backups):
//!
//! - `backloggd_account`: key/value: `connectedAt`, `username` (kept after a disconnect, to
//!   tell a returning account from another one), `auto`, `deleteProfile`;
//! - `backloggd_ledger`: one row per tracked session, made the first time it is seen: its local
//!   day and account (fixed then), whether it may be logged, its seconds already on Backloggd
//!   (`credited`), and its part of the attempt in flight (`attempt`, `entryId`). Rows are never
//!   deleted: merging, splitting, editing, deleting or restoring sessions can't make their time
//!   count again (see [`plan::match_sessions`]);
//! - `backloggd_entries`: one row per account, unit (a Backloggd page, or a game whose page is
//!   not known yet) and day: minutes sent, the state, and the attempt in flight
//!   (`beforeMinutes`, `targetMinutes`). An entry with an attempt in flight is settled only by
//!   reading its day back (or by the user, for `check`); nothing else moves it;
//! - `backloggd_games`: the page the user chose, and the exclusion.

use super::job::Outcome;
use super::plan::{self, EntryState, GameInfo, Live, Unit};
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::{BTreeMap, HashMap, HashSet};

pub fn migrate(db: &Connection) -> Result<()> {
    db.execute_batch(
        "DROP TABLE IF EXISTS backloggd_days;
         CREATE TABLE IF NOT EXISTS backloggd_account(key TEXT PRIMARY KEY,value TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS backloggd_ledger(id INTEGER PRIMARY KEY,sessionId INTEGER NOT NULL,startedAt INTEGER NOT NULL,gameId TEXT NOT NULL,account TEXT NOT NULL,day TEXT NOT NULL,eligible INTEGER NOT NULL,seconds INTEGER NOT NULL DEFAULT 0,present INTEGER NOT NULL DEFAULT 1,closed INTEGER NOT NULL DEFAULT 0,endedAt INTEGER,credited INTEGER NOT NULL DEFAULT 0,attempt INTEGER NOT NULL DEFAULT 0,entryId INTEGER,firstSeen INTEGER NOT NULL);
         CREATE INDEX IF NOT EXISTS backloggd_ledger_session ON backloggd_ledger(sessionId);
         CREATE INDEX IF NOT EXISTS backloggd_ledger_start ON backloggd_ledger(startedAt);
         CREATE TABLE IF NOT EXISTS backloggd_entries(id INTEGER PRIMARY KEY,account TEXT NOT NULL,unit TEXT NOT NULL,day TEXT NOT NULL,gameId TEXT NOT NULL,title TEXT NOT NULL DEFAULT '',sentMinutes INTEGER NOT NULL DEFAULT 0,pendingMinutes INTEGER NOT NULL DEFAULT 0,state TEXT NOT NULL DEFAULT 'waiting',beforeMinutes INTEGER,targetMinutes INTEGER,first INTEGER NOT NULL DEFAULT 0,statusNotSet INTEGER NOT NULL DEFAULT 0,message TEXT,attempts INTEGER NOT NULL DEFAULT 0,nextAt INTEGER NOT NULL DEFAULT 0,forced INTEGER NOT NULL DEFAULT 0,updatedAt INTEGER NOT NULL,UNIQUE(account,unit,day));
         CREATE INDEX IF NOT EXISTS backloggd_entries_updated ON backloggd_entries(updatedAt,id);
         CREATE TABLE IF NOT EXISTS backloggd_games(gameId TEXT PRIMARY KEY,page TEXT,excluded INTEGER NOT NULL DEFAULT 0,since INTEGER NOT NULL DEFAULT 0,updatedAt INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS backloggd_moves(fromSlug TEXT PRIMARY KEY,toSlug TEXT NOT NULL,updatedAt INTEGER NOT NULL);",
    )?;
    let columns: HashSet<String> = db
        .prepare("SELECT name FROM pragma_table_info('backloggd_ledger')")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if !columns.contains("firstStartedAt") {
        db.execute_batch(
            "ALTER TABLE backloggd_ledger ADD COLUMN firstStartedAt INTEGER;
             UPDATE backloggd_ledger SET firstStartedAt=startedAt WHERE firstStartedAt IS NULL;",
        )?;
    }
    if !columns.contains("chosen") {
        // A session the user chose to send (on the game's page): allowed for the connected
        // account, and sent even while automatic logging is paused.
        db.execute_batch(
            "ALTER TABLE backloggd_ledger ADD COLUMN chosen INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    db.execute_batch(
        "CREATE INDEX IF NOT EXISTS backloggd_ledger_first ON backloggd_ledger(firstStartedAt);",
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------
// The account

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Account {
    pub connected_at: Option<i64>,
    /// The connected account, or the last one.
    pub username: Option<String>,
    pub auto: bool,
    pub delete_profile: bool,
}

impl Account {
    /// The account connected now.
    pub fn current(&self) -> Option<(&str, i64)> {
        Some((self.username.as_deref()?, self.connected_at?))
    }
}

fn get_value(db: &Connection, key: &str) -> Result<Option<String>> {
    Ok(db
        .query_row(
            "SELECT value FROM backloggd_account WHERE key=?",
            [key],
            |r| r.get(0),
        )
        .optional()?)
}

pub fn set_value(db: &Connection, key: &str, value: &str) -> Result<()> {
    db.execute(
        "INSERT INTO backloggd_account(key,value) VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![key, value],
    )?;
    Ok(())
}

pub fn remove_value(db: &Connection, key: &str) -> Result<()> {
    db.execute("DELETE FROM backloggd_account WHERE key=?", [key])?;
    Ok(())
}

pub fn account(db: &Connection) -> Result<Account> {
    Ok(Account {
        connected_at: get_value(db, "connectedAt")?.and_then(|v| v.parse().ok()),
        username: get_value(db, "username")?.filter(|u| plan::valid_username(u)),
        auto: get_value(db, "auto")?.is_none_or(|v| v != "0"),
        delete_profile: get_value(db, "deleteProfile")?.is_some_and(|v| v == "1"),
    })
}

/// Connected now as `username`. Another account than the last one closes the last one's
/// days that were on their way or waiting for a check, without sending them. Returns whether
/// the account changed.
pub fn connect(db: &Connection, username: &str, now: i64) -> Result<bool> {
    let tx = db.unchecked_transaction()?;
    let last = account(&tx)?.username;
    let changed = last.as_deref().is_some_and(|l| l != username);
    if let Some(old) = last.as_deref().filter(|_| changed) {
        close_account(&tx, old, now)?;
        // The account coming back: its days that were closed while unconfirmed are read back
        // again (reading never writes; a mismatch asks the user).
        tx.execute(
            "UPDATE backloggd_entries SET state='sending',nextAt=0,message=?2,updatedAt=?3 WHERE account=?1 AND beforeMinutes IS NOT NULL AND targetMinutes IS NOT NULL AND state='failed'",
            params![username, UNSURE, now],
        )?;
    }
    set_value(&tx, "connectedAt", &now.to_string())?;
    set_value(&tx, "username", username)?;
    remove_value(&tx, "deleteProfile")?;
    tx.commit()?;
    Ok(changed)
}

/// Another account is connected: nothing of `old` is sent any more.
fn close_account(db: &Connection, old: &str, now: i64) -> Result<()> {
    db.execute(
        "UPDATE backloggd_ledger SET eligible=0 WHERE account=?",
        [old],
    )?;
    db.execute(
        "UPDATE backloggd_entries SET state='failed',forced=0,message=?2,updatedAt=?3 WHERE account=?1 AND (beforeMinutes IS NOT NULL OR state IN ('sending','check'))",
        params![
            old,
            "Another Backloggd account is connected now. This day was not sent.",
            now
        ],
    )?;
    refresh_entries_for(db, old, now)?;
    Ok(())
}

/// Forgets the connection (keeps what was sent and the user name) and drops what was not sent.
pub fn disconnect(db: &Connection, now: i64) -> Result<()> {
    let tx = db.unchecked_transaction()?;
    let account = account(&tx)?;
    remove_value(&tx, "connectedAt")?;
    set_value(&tx, "deleteProfile", "1")?;
    if let Some(user) = account.username.as_deref() {
        tx.execute(
            "UPDATE backloggd_ledger SET eligible=0 WHERE account=?",
            [user],
        )?;
        refresh_entries_for(&tx, user, now)?;
    }
    tx.commit()?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Games

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GamePrefs {
    /// The page the user chose (normalized).
    pub page: Option<String>,
    pub excluded: bool,
}

pub fn game_prefs(db: &Connection, game_id: &str) -> Result<GamePrefs> {
    Ok(db
        .query_row(
            "SELECT page,excluded FROM backloggd_games WHERE gameId=?",
            [game_id],
            |r| {
                Ok(GamePrefs {
                    page: r
                        .get::<_, Option<String>>(0)?
                        .filter(|p| plan::slug_of_page(p).is_some()),
                    excluded: r.get::<_, i64>(1)? != 0,
                })
            },
        )
        .optional()?
        .unwrap_or_default())
}

pub fn game_exists(db: &Connection, game_id: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM games WHERE id=?)",
        [game_id],
        |r| r.get(0),
    )?)
}

/// Stores a game's page and exclusion. Excluding drops its time not sent yet, for good. A page
/// chosen for a game whose days wait for one sends them.
pub fn set_game(
    db: &Connection,
    game_id: &str,
    slug: Option<&str>,
    excluded: bool,
    now: i64,
) -> Result<()> {
    let tx = db.unchecked_transaction()?;
    let page = slug.map(plan::page_url);
    tx.execute(
        "INSERT INTO backloggd_games(gameId,page,excluded,since,updatedAt) VALUES(?1,?2,?3,0,?4)
         ON CONFLICT(gameId) DO UPDATE SET page=excluded.page,excluded=excluded.excluded,updatedAt=excluded.updatedAt",
        params![game_id, page, excluded as i64, now],
    )?;
    let account = account(&tx)?;
    if let Some((user, _)) = account.current() {
        if excluded {
            tx.execute(
                "UPDATE backloggd_ledger SET eligible=0 WHERE account=? AND gameId=?",
                params![user, game_id],
            )?;
        } else {
            move_to_page(&tx, user, game_id, now)?;
        }
        refresh_entries_for(&tx, user, now)?;
    }
    tx.commit()?;
    Ok(())
}

/// The game's days that waited for a page go to its page, when it has one now.
pub fn adopt_page(db: &Connection, game_id: &str, now: i64) -> Result<()> {
    let tx = db.unchecked_transaction()?;
    if let Some((user, _)) = account(&tx)?.current() {
        move_to_page(&tx, user, game_id, now)?;
        refresh_entries_for(&tx, user, now)?;
    }
    tx.commit()?;
    Ok(())
}

/// Days that waited for a page keep their entry (and its id) when they can; when the page
/// already has an entry that day, they join it.
fn move_to_page(db: &Connection, user: &str, game_id: &str, now: i64) -> Result<()> {
    let Some((slug, _)) = resolve_slug(db, game_id)? else {
        return Ok(());
    };
    let waiting: Vec<(i64, String)> = {
        let mut stmt = db.prepare(
            "SELECT id,day FROM backloggd_entries WHERE account=? AND unit=? AND state='needsGame' AND beforeMinutes IS NULL",
        )?;
        let rows = stmt
            .query_map(
                params![user, Unit::Game(game_id.to_string()).encode()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?
            .collect::<rusqlite::Result<_>>()?;
        rows
    };
    let unit = Unit::Page(slug).encode();
    for (id, day) in waiting {
        let taken: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM backloggd_entries WHERE account=? AND unit=? AND day=?)",
            params![user, unit, day],
            |r| r.get(0),
        )?;
        if taken {
            db.execute("DELETE FROM backloggd_entries WHERE id=?", [id])?;
        } else {
            db.execute(
                "UPDATE backloggd_entries SET unit=?2,state='waiting',message=NULL,attempts=0,nextAt=0,forced=1,updatedAt=?3 WHERE id=?1",
                params![id, unit, now],
            )?;
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageSource {
    User,
    Igdb,
}

/// The slug to log a game under: the user's page, else the IGDB page of its metadata, else
/// the one IGDB id Wikidata gives (if exactly one), then followed through pages Backloggd
/// moved (at most twice). Never guessed from the title.
pub fn resolve_slug(db: &Connection, game_id: &str) -> Result<Option<(String, PageSource)>> {
    let Some((mut slug, source)) = own_slug(db, game_id)? else {
        return Ok(None);
    };
    for _ in 0..2 {
        let moved: Option<String> = db
            .query_row(
                "SELECT toSlug FROM backloggd_moves WHERE fromSlug=?",
                [&slug],
                |r| r.get(0),
            )
            .optional()?;
        match moved.filter(|to| plan::valid_slug(to) && *to != slug) {
            Some(to) => slug = to,
            None => break,
        }
    }
    Ok(Some((slug, source)))
}

/// The game's own slug, before moves.
fn own_slug(db: &Connection, game_id: &str) -> Result<Option<(String, PageSource)>> {
    if let Some(slug) = game_prefs(db, game_id)?
        .page
        .as_deref()
        .and_then(plan::slug_of_page)
    {
        return Ok(Some((slug, PageSource::User)));
    }
    let igdb = crate::db::cached_metadata(db, game_id)?
        .and_then(|m| m.json)
        .and_then(|j| serde_json::from_str::<serde_json::Value>(&j).ok())
        .and_then(|v| {
            v.get("url")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
        })
        .and_then(|url| plan::slug_from_igdb_url(&url));
    if let Some(slug) = igdb {
        return Ok(Some((slug, PageSource::Igdb)));
    }
    let wiki = crate::wikimedia::cached(db, game_id)?
        .filter(|m| m.status == "matched")
        .and_then(|m| m.json)
        .and_then(|j| serde_json::from_str::<crate::wikimedia::WikiMetadata>(&j).ok())
        .map(|m| m.igdb)
        .unwrap_or_default();
    Ok(match wiki.as_slice() {
        [one] if plan::valid_slug(one) => Some((one.clone(), PageSource::Igdb)),
        _ => None,
    })
}

/// Games with what decides whether their sessions may be logged, and their titles.
pub fn game_infos(db: &Connection) -> Result<HashMap<String, (String, GameInfo)>> {
    let tracking_excluded: HashSet<String> = crate::db::get_settings(db)?
        .tracking_excluded_game_ids
        .into_iter()
        .collect();
    let mut excluded = HashSet::new();
    {
        let mut stmt = db.prepare("SELECT gameId FROM backloggd_games WHERE excluded<>0")?;
        for row in stmt.query_map([], |r| r.get::<_, String>(0))? {
            excluded.insert(row?);
        }
    }
    let mut out = HashMap::new();
    let mut stmt = db.prepare("SELECT id,title,hidden FROM games")?;
    for row in stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)? != 0,
        ))
    })? {
        let (id, title, hidden) = row?;
        let info = GameInfo {
            hidden,
            excluded: excluded.contains(&id) || tracking_excluded.contains(&id),
        };
        out.insert(id, (title, info));
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// The ledger

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LedgerRow {
    pub id: i64,
    pub session_id: i64,
    pub started_at: i64,
    pub first_started_at: i64,
    pub game_id: String,
    pub account: String,
    pub day: String,
    pub eligible: bool,
    pub seconds: i64,
    pub present: bool,
    pub closed: bool,
    pub ended_at: Option<i64>,
    pub credited: i64,
    pub attempt: i64,
    pub entry_id: Option<i64>,
    /// Chosen by the user on the game's page.
    pub chosen: bool,
}

pub fn ledger(db: &Connection) -> Result<Vec<LedgerRow>> {
    let mut stmt = db.prepare("SELECT id,sessionId,startedAt,COALESCE(firstStartedAt,startedAt),gameId,account,day,eligible,seconds,present,closed,endedAt,credited,attempt,entryId,chosen FROM backloggd_ledger ORDER BY id")?;
    let rows = stmt
        .query_map([], |r| {
            Ok(LedgerRow {
                id: r.get(0)?,
                session_id: r.get(1)?,
                started_at: r.get(2)?,
                first_started_at: r.get(3)?,
                game_id: r.get(4)?,
                account: r.get(5)?,
                day: r.get(6)?,
                eligible: r.get::<_, i64>(7)? != 0,
                seconds: r.get(8)?,
                present: r.get::<_, i64>(9)? != 0,
                closed: r.get::<_, i64>(10)? != 0,
                ended_at: r.get(11)?,
                credited: r.get(12)?,
                attempt: r.get(13)?,
                entry_id: r.get(14)?,
                chosen: r.get::<_, i64>(15)? != 0,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

struct LiveSession {
    live: Live,
    ended_at: Option<i64>,
    seconds: i64,
}

/// Looks at the library's sessions and brings the ledger up to date: a session seen for the
/// first time gets its day (in the time zone of now), its account and whether it may be logged;
/// a known one gets its current game and length.
pub fn sight(db: &Connection, local_day: impl Fn(i64) -> Option<String>, now: i64) -> Result<()> {
    let account = account(db)?;
    let Some((user, connected_at)) = account.current() else {
        return Ok(());
    };
    let games = game_infos(db)?;
    let live: Vec<LiveSession> = {
        let mut stmt = db.prepare(
            "SELECT id,gameId,startedAt,endedAt,seconds,edited FROM play_sessions
             WHERE startedAt>=?1 OR endedAt IS NULL
                OR id IN (SELECT sessionId FROM backloggd_ledger)
                OR startedAt IN (SELECT startedAt FROM backloggd_ledger)
                OR startedAt IN (SELECT firstStartedAt FROM backloggd_ledger)",
        )?;
        let rows = stmt
            .query_map([connected_at], |r| {
                Ok(LiveSession {
                    live: Live {
                        id: r.get(0)?,
                        game_id: r.get(1)?,
                        started_at: r.get(2)?,
                        edited: r.get::<_, i64>(5)? != 0,
                    },
                    ended_at: r.get(3)?,
                    seconds: r.get::<_, i64>(4)?.max(0),
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        rows
    };
    let known = ledger(db)?;
    let by_key: HashMap<i64, &LedgerRow> = known.iter().map(|k| (k.id, k)).collect();
    let keys = plan::match_sessions(
        &live.iter().map(|l| l.live.clone()).collect::<Vec<_>>(),
        &known
            .iter()
            .map(|k| plan::Known {
                key: k.id,
                session_id: k.session_id,
                started_at: k.started_at,
                first_started_at: k.first_started_at,
                game_id: k.game_id.clone(),
                present: k.present,
            })
            .collect::<Vec<_>>(),
    );
    let tx = db.unchecked_transaction()?;
    tx.execute("UPDATE backloggd_ledger SET present=0", [])?;
    for (session, key) in live.iter().zip(keys) {
        let l = &session.live;
        let game = games.get(&l.game_id).map(|(_, g)| g);
        let open = session.ended_at.is_none();
        match key.and_then(|k| by_key.get(&k)) {
            Some(row) => {
                // A running session loses its right to be logged when its game is hidden or
                // excluded meanwhile; a finished one keeps it.
                let game_ok = game.is_some_and(GameInfo::eligible);
                let mut eligible = row.eligible && (!open || row.account != user || game_ok);
                // A choice is undone by hiding or excluding the game, like any unsent time.
                let unchoose = row.chosen && row.account == user && !game_ok && row.attempt == 0;
                if unchoose {
                    eligible = false;
                }
                tx.execute(
                    "UPDATE backloggd_ledger SET sessionId=?2,startedAt=?3,gameId=?4,seconds=?5,present=1,closed=?6,endedAt=?7,eligible=?8,chosen=CASE WHEN ?9 THEN 0 ELSE chosen END WHERE id=?1",
                    params![
                        row.id,
                        l.id,
                        l.started_at,
                        l.game_id,
                        session.seconds,
                        !open as i64,
                        session.ended_at,
                        eligible as i64,
                        unchoose
                    ],
                )?;
            }
            None => {
                if l.started_at < connected_at {
                    continue;
                }
                let Some(day) = local_day(l.started_at) else {
                    continue;
                };
                tx.execute(
                    "INSERT INTO backloggd_ledger(sessionId,startedAt,firstStartedAt,gameId,account,day,eligible,seconds,present,closed,endedAt,firstSeen) VALUES(?1,?2,?2,?3,?4,?5,?6,?7,1,?8,?9,?10)",
                    params![
                        l.id,
                        l.started_at,
                        l.game_id,
                        user,
                        day,
                        // Sessions are seen while they run, before they can be edited: one seen
                        // for the first time already edited was played before the connection
                        // (or is a copy restored from a backup) and is never logged.
                        (!l.edited && plan::eligible_now(game, l.started_at, connected_at))
                            as i64,
                        session.seconds,
                        !open as i64,
                        session.ended_at,
                        now
                    ],
                )?;
            }
        }
    }
    tx.commit()?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Entries

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryRow {
    pub id: i64,
    pub account: String,
    pub unit: Unit,
    pub day: String,
    pub game_id: String,
    pub title: String,
    pub sent: i64,
    pub pending: i64,
    pub state: EntryState,
    pub before: Option<i64>,
    pub target: Option<i64>,
    pub first: bool,
    pub status_not_set: bool,
    pub message: Option<String>,
    pub attempts: i64,
    pub next_at: i64,
    pub forced: bool,
    pub updated_at: i64,
}

impl EntryRow {
    /// An attempt whose outcome is not known yet: only reading the day back settles it.
    pub fn in_flight(&self) -> bool {
        self.before.is_some() && self.target.is_some()
    }
}

const ENTRY: &str = "SELECT e.id,e.account,e.unit,e.day,e.gameId,COALESCE(g.title,e.title),e.sentMinutes,e.pendingMinutes,e.state,e.beforeMinutes,e.targetMinutes,e.first,e.statusNotSet,e.message,e.attempts,e.nextAt,e.forced,e.updatedAt FROM backloggd_entries e LEFT JOIN games g ON g.id=e.gameId";

fn read_entry(r: &rusqlite::Row) -> rusqlite::Result<EntryRow> {
    let unit: String = r.get(2)?;
    let state: String = r.get(8)?;
    Ok(EntryRow {
        id: r.get(0)?,
        account: r.get(1)?,
        unit: Unit::decode(&unit).unwrap_or(Unit::Game(String::new())),
        day: r.get(3)?,
        game_id: r.get(4)?,
        title: r.get(5)?,
        sent: r.get(6)?,
        pending: r.get(7)?,
        // An unknown state (a newer version's) is treated as needing the user.
        state: EntryState::parse(&state).unwrap_or(EntryState::Check),
        before: r.get(9)?,
        target: r.get(10)?,
        first: r.get::<_, i64>(11)? != 0,
        status_not_set: r.get::<_, i64>(12)? != 0,
        message: r.get(13)?,
        attempts: r.get(14)?,
        next_at: r.get(15)?,
        forced: r.get::<_, i64>(16)? != 0,
        updated_at: r.get(17)?,
    })
}

pub fn entry(db: &Connection, id: i64) -> Result<Option<EntryRow>> {
    Ok(db
        .query_row(&format!("{ENTRY} WHERE e.id=?"), [id], read_entry)
        .optional()?)
}

pub fn entries(db: &Connection, account: &str) -> Result<Vec<EntryRow>> {
    let mut stmt = db.prepare(&format!("{ENTRY} WHERE e.account=? ORDER BY e.day,e.id"))?;
    let rows = stmt
        .query_map([account], read_entry)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// The account's entries, newest first, at most `limit`.
pub fn recent(db: &Connection, account: &str, limit: i64) -> Result<Vec<EntryRow>> {
    let mut stmt = db.prepare(&format!(
        "{ENTRY} WHERE e.account=? ORDER BY e.updatedAt DESC,e.id DESC LIMIT ?"
    ))?;
    let rows = stmt
        .query_map(params![account, limit], read_entry)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// What a page and day has: its credited seconds, the seconds that may still be sent, and the
/// ledger rows (with their seconds) that would go with the next send.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pool {
    pub credited: i64,
    pub seconds: i64,
    pub rows: Vec<(i64, i64)>,
    /// Games whose sessions are in it.
    pub games: HashSet<String>,
    /// The part the user chose (sent even while automatic logging is paused).
    pub chosen_seconds: i64,
    pub chosen_rows: Vec<(i64, i64)>,
}

impl Pool {
    /// The rows and seconds a send carries: everything, or only the chosen part.
    pub fn part(&self, chosen_only: bool) -> (Vec<(i64, i64)>, i64) {
        if chosen_only {
            (self.chosen_rows.clone(), self.chosen_seconds)
        } else {
            (self.rows.clone(), self.seconds)
        }
    }
}

/// Every pool of an account, by (unit, day). A session counts for the entry it was sent with
/// (or is on its way with), otherwise for its game's page now. Sessions not finished, not in the
/// library any more, of games hidden or excluded now, or not allowed to be logged, add nothing.
fn pools(db: &Connection, user: &str) -> Result<BTreeMap<(Unit, String), Pool>> {
    let games = game_infos(db)?;
    let entry_units: HashMap<i64, (Unit, String)> = entries(db, user)?
        .into_iter()
        .map(|e| (e.id, (e.unit, e.day)))
        .collect();
    let mut units: HashMap<String, Unit> = HashMap::new();
    let mut out: BTreeMap<(Unit, String), Pool> = BTreeMap::new();
    for row in ledger(db)?.into_iter().filter(|r| r.account == user) {
        let key = match row.entry_id.and_then(|id| entry_units.get(&id)) {
            Some(bound) => bound.clone(),
            None => {
                let unit = match units.get(&row.game_id) {
                    Some(u) => u.clone(),
                    None => {
                        let u = match resolve_slug(db, &row.game_id)? {
                            Some((slug, _)) => Unit::Page(slug),
                            None => Unit::Game(row.game_id.clone()),
                        };
                        units.insert(row.game_id.clone(), u.clone());
                        u
                    }
                };
                (unit, row.day.clone())
            }
        };
        let pool = out.entry(key).or_default();
        pool.credited += row.credited;
        let held = !games.get(&row.game_id).is_some_and(|(_, g)| g.eligible());
        if row.eligible && row.present && row.closed && !held {
            let amount = plan::uncredited(row.seconds, row.credited);
            if amount > 0 {
                pool.seconds += amount;
                pool.rows.push((row.id, amount));
                pool.games.insert(row.game_id.clone());
                if row.chosen {
                    pool.chosen_seconds += amount;
                    pool.chosen_rows.push((row.id, amount));
                }
            }
        }
    }
    Ok(out)
}

/// Brings the connected account's entries up to date with its ledger.
pub fn refresh_entries(db: &Connection, now: i64) -> Result<bool> {
    match account(db)?.current() {
        Some((user, _)) => refresh_entries_for(db, user, now),
        None => Ok(false),
    }
}

fn refresh_entries_for(db: &Connection, user: &str, now: i64) -> Result<bool> {
    let pools = pools(db, user)?;
    let games = game_infos(db)?;
    let existing: HashMap<(Unit, String), EntryRow> = entries(db, user)?
        .into_iter()
        .map(|e| ((e.unit.clone(), e.day.clone()), e))
        .collect();
    let bound: HashSet<i64> = ledger(db)?.iter().filter_map(|r| r.entry_id).collect();
    let mut changed = false;
    let mut keys: Vec<(Unit, String)> = pools
        .iter()
        .filter(|(_, p)| p.seconds > 0)
        .map(|(k, _)| k.clone())
        .collect();
    let extra: Vec<(Unit, String)> = existing
        .keys()
        .filter(|k| !keys.contains(k))
        .cloned()
        .collect();
    keys.extend(extra);
    for key in keys {
        let pool = pools.get(&key).cloned().unwrap_or_default();
        let e = existing.get(&key);
        let owed = plan::owed(pool.credited, pool.seconds, e.map_or(0, |e| e.sent));
        match e {
            None if owed > 0 => {
                let game_id = pool.games.iter().min().cloned().unwrap_or_default();
                let title = games
                    .get(&game_id)
                    .map(|(t, _)| t.clone())
                    .unwrap_or_default();
                let state = match key.0 {
                    Unit::Page(_) => EntryState::Waiting,
                    Unit::Game(_) => EntryState::NeedsGame,
                };
                db.execute(
                    "INSERT INTO backloggd_entries(account,unit,day,gameId,title,pendingMinutes,state,message,updatedAt) VALUES(?,?,?,?,?,?,?,?,?)",
                    params![
                        user,
                        key.0.encode(),
                        key.1,
                        game_id,
                        title,
                        owed,
                        state.as_str(),
                        (state == EntryState::NeedsGame).then_some("Choose this game's Backloggd page."),
                        now
                    ],
                )?;
                changed = true;
            }
            None => {}
            // On its way, or waiting for the user: only the minutes shown follow.
            Some(e)
                if e.in_flight() || matches!(e.state, EntryState::Check | EntryState::Sending) =>
            {
                if e.pending != owed {
                    db.execute(
                        "UPDATE backloggd_entries SET pendingMinutes=? WHERE id=?",
                        params![owed, e.id],
                    )?;
                    changed = true;
                }
            }
            Some(e) if owed == 0 => {
                if e.state == EntryState::Sent && e.pending == 0 {
                    continue;
                }
                if e.sent == 0 && !bound.contains(&e.id) {
                    db.execute("DELETE FROM backloggd_entries WHERE id=?", [e.id])?;
                } else {
                    db.execute(
                        "UPDATE backloggd_entries SET state='sent',pendingMinutes=0,message=NULL,forced=0,updatedAt=? WHERE id=?",
                        params![now, e.id],
                    )?;
                }
                changed = true;
            }
            Some(e) => {
                let state = match (&e.unit, e.state) {
                    (Unit::Game(_), _) => EntryState::NeedsGame,
                    (Unit::Page(_), EntryState::Sent | EntryState::NeedsGame) => {
                        EntryState::Waiting
                    }
                    (Unit::Page(_), s) => s,
                };
                if e.pending != owed || e.state != state {
                    let restart = state != e.state;
                    db.execute(
                        "UPDATE backloggd_entries SET pendingMinutes=?2,state=?3,attempts=CASE WHEN ?4 THEN 0 ELSE attempts END,nextAt=CASE WHEN ?4 THEN 0 ELSE nextAt END,message=CASE WHEN ?4 THEN NULL ELSE message END,updatedAt=?5 WHERE id=?1",
                        params![e.id, owed, state.as_str(), restart, now],
                    )?;
                    changed = true;
                }
            }
        }
    }
    Ok(changed)
}

/// Looks at the sessions and updates the entries (when an account is connected).
pub fn refresh(
    db: &Connection,
    local_day: impl Fn(i64) -> Option<String>,
    now: i64,
) -> Result<bool> {
    sight(db, local_day, now)?;
    refresh_entries(db, now)
}

/// The last end of each game's sessions, and the games with a session still open.
pub fn session_ends(db: &Connection) -> Result<(HashMap<String, i64>, HashSet<String>)> {
    let mut ends = HashMap::new();
    let mut stmt = db.prepare(
        "SELECT gameId,MAX(endedAt) FROM play_sessions WHERE endedAt IS NOT NULL GROUP BY gameId",
    )?;
    for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
        let (id, end) = row?;
        ends.insert(id, end);
    }
    let mut stmt = db.prepare("SELECT DISTINCT gameId FROM play_sessions WHERE endedAt IS NULL")?;
    let open = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok((ends, open))
}

/// The entries that may be sent now, in order: ones on their way first (their outcome is read
/// back), then the oldest day. Only pages (not games waiting for one), only when every game in
/// it is settled; `failed` entries only for their first few attempts; while `auto` is off, only
/// entries the user asked for (a retry, or chosen sessions).
pub fn due(
    db: &Connection,
    now: i64,
    running: &HashSet<String>,
    auto: bool,
) -> Result<Vec<EntryRow>> {
    let Some((user, _)) = account(db)?.current().map(|(u, c)| (u.to_string(), c)) else {
        return Ok(Vec::new());
    };
    let pools = pools(db, &user)?;
    let (ends, open) = session_ends(db)?;
    let rows = ledger(db)?;
    let bound_games: HashMap<i64, HashSet<String>> = rows
        .iter()
        .filter_map(|r| r.entry_id.map(|e| (e, r.game_id.clone())))
        .fold(HashMap::new(), |mut m, (e, g)| {
            m.entry(e).or_default().insert(g);
            m
        });
    // Attempts in flight that carry chosen sessions are read back even while paused.
    let chosen_in_flight: HashSet<i64> = rows
        .iter()
        .filter(|r| r.chosen && r.attempt > 0)
        .filter_map(|r| r.entry_id)
        .collect();
    let mut candidates: Vec<EntryRow> = entries(db, &user)?
        .into_iter()
        .filter(|e| matches!(e.unit, Unit::Page(_)))
        .filter(|e| match e.state {
            EntryState::Sending => e.in_flight(),
            EntryState::Waiting => e.pending > 0 || e.in_flight(),
            EntryState::Failed => {
                !e.in_flight()
                    && e.pending > 0
                    && (e.forced || e.attempts < plan::MAX_AUTO_ATTEMPTS)
            }
            _ => false,
        })
        .filter(|e| {
            // While paused, only what the user asked for: a retry, or chosen sessions that are
            // worth a minute by themselves (other sessions of that day don't slip along).
            let chosen = if e.in_flight() {
                chosen_in_flight.contains(&e.id)
            } else {
                pools
                    .get(&(e.unit.clone(), e.day.clone()))
                    .is_some_and(|p| plan::owed(p.credited, p.chosen_seconds, e.sent) > 0)
            };
            e.next_at <= now && (auto || e.forced || chosen)
        })
        .filter(|e| {
            let mut games: HashSet<String> = pools
                .get(&(e.unit.clone(), e.day.clone()))
                .map(|p| p.games.clone())
                .unwrap_or_default();
            games.extend(bound_games.get(&e.id).cloned().unwrap_or_default());
            games.iter().all(|g| {
                plan::settled(
                    running.contains(g) || open.contains(g),
                    ends.get(g).copied(),
                    now,
                )
            })
        })
        .collect();
    candidates.sort_by_key(|e| (!e.in_flight(), e.day.clone(), e.id));
    Ok(candidates)
}

/// The next entry to send (see [`due`]).
pub fn next_job(
    db: &Connection,
    now: i64,
    running: &HashSet<String>,
    auto: bool,
) -> Result<Option<EntryRow>> {
    Ok(due(db, now, running, auto)?.into_iter().next())
}

/// Everything one job needs, read when it starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobPlan {
    pub entry_id: i64,
    pub account: String,
    pub slug: String,
    pub day: String,
    pub add: i64,
    pub pending: Option<(i64, i64)>,
    pub already_logged: bool,
    /// An earlier entry of this page could not be set to Playing.
    pub status_owed: bool,
    /// The newest session of the entry's games is recent enough for Playing.
    pub playing_allowed: bool,
    /// Only the chosen sessions go (automatic logging is paused).
    pub chosen_only: bool,
    /// Ledger rows and seconds that go with this send.
    pub rows: Vec<(i64, i64)>,
}

/// The job for an entry, or `None` when there is nothing to do. While `auto` is off only the
/// chosen sessions go, unless the user asked for this entry again.
pub fn prepare(db: &Connection, entry_id: i64, now: i64, auto: bool) -> Result<Option<JobPlan>> {
    let Some(e) = entry(db, entry_id)? else {
        return Ok(None);
    };
    let Some(slug) = e.unit.slug().map(str::to_string) else {
        return Ok(None);
    };
    if account(db)?.current().map(|(u, _)| u) != Some(e.account.as_str()) {
        return Ok(None);
    }
    let pool = pools(db, &e.account)?
        .remove(&(e.unit.clone(), e.day.clone()))
        .unwrap_or_default();
    let chosen_only = !auto && !e.forced;
    let (rows, seconds) = pool.part(chosen_only);
    let add = plan::owed(pool.credited, seconds, e.sent);
    let pending = e.before.zip(e.target);
    if pending.is_none() && add <= 0 {
        return Ok(None);
    }
    let already_logged: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM backloggd_entries WHERE account=? AND unit=? AND sentMinutes>0)",
        params![e.account, e.unit.encode()],
        |r| r.get(0),
    )?;
    let status_owed: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM backloggd_entries WHERE account=? AND unit=? AND statusNotSet<>0)",
        params![e.account, e.unit.encode()],
        |r| r.get(0),
    )?;
    // Playing only for a game played in the last 30 days (a send of old days leaves it).
    let mut games: Vec<String> = pool.games.iter().cloned().collect();
    games.extend(
        ledger(db)?
            .into_iter()
            .filter(|r| r.entry_id == Some(entry_id))
            .map(|r| r.game_id),
    );
    let mut newest: Option<i64> = None;
    for game in games {
        let end: Option<i64> = db.query_row(
            "SELECT MAX(endedAt) FROM play_sessions WHERE gameId=?",
            [&game],
            |r| r.get(0),
        )?;
        newest = newest.max(end);
    }
    Ok(Some(JobPlan {
        entry_id,
        account: e.account,
        slug,
        day: e.day,
        add,
        pending,
        already_logged,
        status_owed,
        playing_allowed: plan::playing_allowed(newest, now),
        chosen_only,
        rows,
    }))
}

/// Most days one save carries.
pub const MAX_BATCH: usize = 20;

/// The days one job sends: the lead entry and, when it is a fresh send, the other fresh days
/// of the same page that may be sent now (oldest first, at most [`MAX_BATCH`]). A day that
/// failed before only goes alone, as the lead, so one bad day can't hold the others back.
/// Days whose attempt is in flight are read back one at a time.
pub fn prepare_batch(
    db: &Connection,
    lead: &EntryRow,
    now: i64,
    running: &HashSet<String>,
    auto: bool,
    today: &str,
) -> Result<Vec<JobPlan>> {
    let Some(first) = prepare(db, lead.id, now, auto)? else {
        return Ok(Vec::new());
    };
    if first.pending.is_some() {
        return Ok(vec![first]);
    }
    let mut out = vec![first];
    for e in due(db, now, running, auto)? {
        if out.len() >= MAX_BATCH {
            break;
        }
        if e.id == lead.id
            || e.unit != lead.unit
            || e.in_flight()
            || e.state != EntryState::Waiting
            || e.attempts > 0
            || plan::months_back(today, &e.day).is_none()
        {
            continue;
        }
        if let Some(day) = prepare(db, e.id, now, auto)? {
            if day.pending.is_none() && day.add > 0 {
                out.push(day);
            }
        }
    }
    out.sort_by(|a, b| a.day.cmp(&b.day));
    // Playing and the status are decided once per batch, from what all its games say.
    let playing = out.iter().any(|d| d.playing_allowed);
    for d in &mut out {
        d.playing_allowed = playing;
    }
    Ok(out)
}

/// Whether a day of a batch still owes exactly what was planned (checked before its dialog is
/// opened; [`begin_attempt`] checks again when the attempt is stored).
pub fn still_owed(db: &Connection, plan: &JobPlan) -> Result<bool> {
    let Some(e) = entry(db, plan.entry_id)? else {
        return Ok(false);
    };
    if account(db)?.current().map(|(u, _)| u) != Some(e.account.as_str())
        || e.unit.slug() != Some(plan.slug.as_str())
        || e.before.zip(e.target) != plan.pending
        || !matches!(
            e.state,
            EntryState::Waiting | EntryState::Failed | EntryState::Sending
        )
    {
        return Ok(false);
    }
    let pool = pools(db, &e.account)?
        .remove(&(e.unit.clone(), e.day.clone()))
        .unwrap_or_default();
    let (rows, seconds) = pool.part(plan.chosen_only);
    Ok(rows == plan.rows && plan::owed(pool.credited, seconds, e.sent) == plan.add)
}

/// The attempt is stored before it is saved on Backloggd: the day's time before, the new
/// total, and the sessions that go with it. An earlier attempt of the entry is replaced only
/// when the job read it back as not saved (`plan.pending`).
pub fn begin_attempt(
    db: &Connection,
    plan: &JobPlan,
    before: i64,
    target: i64,
    now: i64,
) -> Result<()> {
    let tx = db.unchecked_transaction()?;
    let e = entry(&tx, plan.entry_id)?.ok_or_else(|| anyhow::anyhow!("the entry is gone"))?;
    anyhow::ensure!(e.account == plan.account, "another account");
    anyhow::ensure!(
        e.before.zip(e.target) == plan.pending,
        "the entry changed meanwhile"
    );
    anyhow::ensure!(
        target - before == plan.add && plan.add > 0,
        "nothing to send"
    );
    // What is owed is read again here: the game may have been excluded, hidden or moved to
    // another page, or a session deleted, since the job started.
    anyhow::ensure!(
        account(&tx)?.current().map(|(u, _)| u) == Some(e.account.as_str()),
        "the account changed meanwhile"
    );
    anyhow::ensure!(
        e.unit.slug() == Some(plan.slug.as_str())
            && matches!(
                e.state,
                EntryState::Waiting | EntryState::Failed | EntryState::Sending
            ),
        "the entry may not be sent now"
    );
    let pool = pools(&tx, &e.account)?
        .remove(&(e.unit.clone(), e.day.clone()))
        .unwrap_or_default();
    let (rows, seconds) = pool.part(plan.chosen_only);
    anyhow::ensure!(
        rows == plan.rows && plan::owed(pool.credited, seconds, e.sent) == plan.add,
        "what is owed changed meanwhile"
    );
    tx.execute(
        "UPDATE backloggd_ledger SET attempt=0,entryId=CASE WHEN credited>0 THEN entryId END WHERE entryId=?",
        [plan.entry_id],
    )?;
    for (row, seconds) in &plan.rows {
        tx.execute(
            "UPDATE backloggd_ledger SET attempt=?2,entryId=?3 WHERE id=?1 AND account=?4",
            params![row, seconds, plan.entry_id, plan.account],
        )?;
    }
    tx.execute(
        "UPDATE backloggd_entries SET state='sending',beforeMinutes=?2,targetMinutes=?3,message=NULL,updatedAt=?4 WHERE id=?1",
        params![plan.entry_id, before, target, now],
    )?;
    tx.commit()?;
    Ok(())
}

/// The attempt went through: its sessions are credited and `target - before` minutes more are
/// sent.
fn credit(db: &Connection, id: i64, now: i64) -> Result<()> {
    db.execute(
        "UPDATE backloggd_ledger SET credited=credited+attempt,attempt=0 WHERE entryId=?",
        [id],
    )?;
    db.execute(
        "UPDATE backloggd_entries SET sentMinutes=sentMinutes+MAX(0,COALESCE(targetMinutes,0)-COALESCE(beforeMinutes,0)),beforeMinutes=NULL,targetMinutes=NULL,pendingMinutes=0,state='sent',attempts=0,nextAt=0,forced=0,message=NULL,updatedAt=?2 WHERE id=?1",
        params![id, now],
    )?;
    Ok(())
}

pub const UNSURE: &str = "Checking whether the last send reached Backloggd.";
const CHECK: &str =
    "Backloggd shows another time for this day. Check it there, then say whether it was logged.";
const UNSURE_TOO_OFTEN: &str =
    "GameLobbies can't tell whether this day reached Backloggd. Check it there, then say whether it was logged.";

/// Stores what a job did.
pub fn apply_outcome(db: &Connection, id: i64, outcome: &Outcome, now: i64) -> Result<()> {
    apply_outcome_with(db, id, outcome, now, true)
}

/// [`apply_outcome`]; `settled`: the status of the page was dealt with by this job, so older
/// "set the status yourself" flags of the page are cleared (once per batch, decided by the
/// batch as a whole).
fn apply_outcome_with(
    db: &Connection,
    id: i64,
    outcome: &Outcome,
    now: i64,
    settled: bool,
) -> Result<()> {
    let tx = db.unchecked_transaction()?;
    let Some(e) = entry(&tx, id)? else {
        return Ok(());
    };
    match outcome {
        Outcome::Saved {
            before,
            target,
            first,
            status_not_set,
            ..
        } => {
            anyhow::ensure!(
                e.before == Some(*before) && e.target == Some(*target),
                "the outcome is not the stored attempt"
            );
            credit(&tx, id, now)?;
            if !status_not_set && settled {
                // The status is settled now: earlier days of the page no longer ask for it.
                tx.execute(
                    "UPDATE backloggd_entries SET statusNotSet=0,message=NULL WHERE account=?1 AND unit=?2 AND statusNotSet<>0",
                    params![e.account, e.unit.encode()],
                )?;
            }
            tx.execute(
                "UPDATE backloggd_entries SET first=MAX(first,?2),statusNotSet=?3,message=?4 WHERE id=?1",
                params![
                    id,
                    *first as i64,
                    *status_not_set as i64,
                    status_not_set
                        .then_some("Logged. Set the game's status on Backloggd yourself.")
                ],
            )?;
        }
        Outcome::AlreadyLogged { before, target, .. } => {
            anyhow::ensure!(
                e.before == Some(*before) && e.target == Some(*target),
                "the outcome is not the stored attempt"
            );
            credit(&tx, id, now)?;
        }
        // Read back as not saved with nothing left to send: the attempt is let go (only the
        // one that was read back).
        Outcome::NotSaved { before, target } => {
            if e.before == Some(*before) && e.target == Some(*target) {
                tx.execute(
                    "UPDATE backloggd_ledger SET attempt=0,entryId=CASE WHEN credited>0 THEN entryId END WHERE entryId=?",
                    [id],
                )?;
                tx.execute(
                    "UPDATE backloggd_entries SET state='waiting',beforeMinutes=NULL,targetMinutes=NULL,attempts=0,nextAt=0,message=NULL,updatedAt=?2 WHERE id=?1",
                    params![id, now],
                )?;
                refresh_entries_for(&tx, &e.account, now)?;
            }
        }
        Outcome::Check { .. } => {
            tx.execute(
                "UPDATE backloggd_entries SET state='check',forced=0,message=?2,updatedAt=?3 WHERE id=?1",
                params![id, CHECK, now],
            )?;
        }
        // Stopped after the attempt was stored, or Save not confirmed: still in flight. Only
        // reading the day back settles it; after a few tries the user is asked.
        Outcome::Failed { .. } | Outcome::Unknown { .. } if e.in_flight() => {
            let attempts = e.attempts + 1;
            if attempts >= plan::MAX_UNKNOWN_ATTEMPTS {
                tx.execute(
                    "UPDATE backloggd_entries SET state='check',attempts=?2,forced=0,message=?3,updatedAt=?4 WHERE id=?1",
                    params![id, attempts, UNSURE_TOO_OFTEN, now],
                )?;
            } else {
                tx.execute(
                    "UPDATE backloggd_entries SET state='sending',attempts=?2,nextAt=?3,forced=0,message=?4,updatedAt=?5 WHERE id=?1",
                    params![id, attempts, now + plan::entry_backoff_ms(attempts) / 2, UNSURE, now],
                )?;
            }
        }
        Outcome::Failed { .. } | Outcome::Unknown { .. } => {
            let message = match outcome {
                Outcome::Failed { message, .. } => *message,
                _ => "Backloggd did not confirm the send.",
            };
            let attempts = e.attempts + 1;
            tx.execute(
                "UPDATE backloggd_entries SET state='failed',attempts=?2,nextAt=?3,forced=0,message=?4,updatedAt=?5 WHERE id=?1",
                params![id, attempts, now + plan::entry_backoff_ms(attempts), message, now],
            )?;
        }
        Outcome::Redirect { slug } if !e.in_flight() && plan::valid_slug(slug) => {
            redirect(&tx, &e, slug, now)?;
        }
        Outcome::Redirect { .. } | Outcome::Needs(_) | Outcome::Cancelled => {}
    }
    tx.commit()?;
    Ok(())
}

/// The entry's page leads to another one (an edition to its base game, or a page Backloggd
/// moved): the move is remembered, not stored as the user's own link, so every game on the old
/// page is logged on the new one; the entry moves there (into the entry already there, when
/// that one has no attempt in flight).
fn redirect(db: &Connection, e: &EntryRow, slug: &str, now: i64) -> Result<()> {
    if let Some(old) = e.unit.slug().filter(|old| *old != slug) {
        db.execute(
            "INSERT INTO backloggd_moves(fromSlug,toSlug,updatedAt) VALUES(?1,?2,?3)
             ON CONFLICT(fromSlug) DO UPDATE SET toSlug=excluded.toSlug,updatedAt=excluded.updatedAt",
            params![old, slug, now],
        )?;
    }
    let unit = Unit::Page(slug.to_string()).encode();
    let there: Option<EntryRow> = db
        .query_row(
            &format!("{ENTRY} WHERE e.account=? AND e.unit=? AND e.day=?"),
            params![e.account, unit, e.day],
            read_entry,
        )
        .optional()?;
    match there {
        Some(t) if t.id != e.id && !t.in_flight() && t.state != EntryState::Check => {
            db.execute(
                "UPDATE backloggd_ledger SET entryId=?2 WHERE entryId=?1",
                params![e.id, t.id],
            )?;
            db.execute(
                "UPDATE backloggd_entries SET sentMinutes=sentMinutes+?2,updatedAt=?3 WHERE id=?1",
                params![t.id, e.sent, now],
            )?;
            db.execute("DELETE FROM backloggd_entries WHERE id=?", [e.id])?;
        }
        // The page's entry that day is busy: counted like a failure, so it stops on its own.
        Some(_) => {
            let attempts = e.attempts + 1;
            db.execute(
                "UPDATE backloggd_entries SET state='failed',attempts=?2,nextAt=?3,message=?4,updatedAt=?5 WHERE id=?1",
                params![
                    e.id,
                    attempts,
                    now + plan::entry_backoff_ms(attempts),
                    "Waiting for another send of this day to finish.",
                    now
                ],
            )?;
        }
        None => {
            db.execute(
                "UPDATE backloggd_entries SET unit=?2,updatedAt=?3 WHERE id=?1",
                params![e.id, unit, now],
            )?;
        }
    }
    refresh_entries_for(db, &e.account, now)?;
    Ok(())
}

/// The user asked to send a failed entry again (now, even while paused). Never for an entry
/// with an attempt in flight.
pub fn requeue(db: &Connection, id: i64, now: i64) -> Result<()> {
    db.execute(
        "UPDATE backloggd_entries SET state='waiting',attempts=0,nextAt=0,forced=1,message=NULL,updatedAt=?2 WHERE id=?1 AND beforeMinutes IS NULL",
        params![id, now],
    )?;
    Ok(())
}

/// Settles a `check` entry: `logged` = the attempt is on Backloggd; otherwise its sessions are
/// let go and the day is sent again.
pub fn resolve_check(db: &Connection, id: i64, logged: bool, now: i64) -> Result<()> {
    let tx = db.unchecked_transaction()?;
    let e = entry(&tx, id)?.ok_or_else(|| anyhow::anyhow!("the entry is gone"))?;
    anyhow::ensure!(e.state == EntryState::Check, "not waiting for a check");
    if logged && e.in_flight() {
        credit(&tx, id, now)?;
    } else {
        tx.execute(
            "UPDATE backloggd_ledger SET attempt=0,entryId=CASE WHEN credited>0 THEN entryId END WHERE entryId=?",
            [id],
        )?;
        tx.execute(
            "UPDATE backloggd_entries SET state='waiting',beforeMinutes=NULL,targetMinutes=NULL,attempts=0,nextAt=0,forced=1,message=NULL,updatedAt=?2 WHERE id=?1",
            params![id, now],
        )?;
    }
    refresh_entries_for(&tx, &e.account, now)?;
    tx.commit()?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Past sessions the user chooses on a game's page

/// Most past sessions listed or chosen at once.
pub const MAX_PAST: usize = 1000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PastSession {
    pub id: i64,
    pub started_at: i64,
    pub ended_at: i64,
    pub seconds: i64,
    pub day: String,
    pub state: plan::PastState,
}

/// The game's finished sessions, newest first (at most [`MAX_PAST`]), with what each offers.
/// The caller looks at the sessions first ([`sight`]), so a session's ledger row is the present
/// one with its id.
pub fn past_sessions(
    db: &Connection,
    game_id: &str,
    local_day: impl Fn(i64) -> Option<String>,
    now: i64,
) -> Result<Vec<PastSession>> {
    let account = account(db)?;
    let user = account.current().map(|(u, _)| u.to_string());
    let today = local_day(now).unwrap_or_else(|| plan::day_at_offset(now, 0));
    let all = ledger(db)?;
    // Time that is on Backloggd or on its way, for any row, present or not, found by its id or
    // by either of its starts: a session that matches is never offered (a new session wrongly
    // shown as sent is acceptable; time sent twice is not).
    let touched: Vec<&LedgerRow> = all
        .iter()
        .filter(|r| r.credited > 0 || r.attempt > 0)
        .collect();
    let sent_ids: HashSet<i64> = touched.iter().map(|r| r.session_id).collect();
    let sent_starts: HashSet<i64> = touched
        .iter()
        .flat_map(|r| [r.started_at, r.first_started_at])
        .collect();
    let rows: HashMap<i64, &LedgerRow> = all
        .iter()
        .filter(|r| r.present)
        .map(|r| (r.session_id, r))
        .collect();
    // What would really be sent now: a session waits only when its day owes a minute with it
    // (only chosen time counts while automatic logging is paused).
    let (pools, entries_by_key, entries_by_id) = match user.as_deref() {
        Some(u) => {
            let list = entries(db, u)?;
            (
                pools(db, u)?,
                list.iter()
                    .map(|e| ((e.unit.clone(), e.day.clone()), e.sent))
                    .collect::<HashMap<_, _>>(),
                list.iter()
                    .map(|e| (e.id, (e.unit.clone(), e.day.clone())))
                    .collect::<HashMap<_, _>>(),
            )
        }
        None => (BTreeMap::new(), HashMap::new(), HashMap::new()),
    };
    let would_send = |r: &LedgerRow| -> Result<bool> {
        if !account.auto && !r.chosen {
            return Ok(false);
        }
        let key = match r.entry_id.and_then(|id| entries_by_id.get(&id)) {
            Some(k) => k.clone(),
            None => match resolve_slug(db, &r.game_id)? {
                Some((slug, _)) => (Unit::Page(slug), r.day.clone()),
                // Waiting for a page: it goes once one is chosen.
                None => return Ok(true),
            },
        };
        let Some(pool) = pools.get(&key) else {
            return Ok(false);
        };
        let sent = entries_by_key.get(&key).copied().unwrap_or(0);
        let part = if account.auto {
            pool.seconds
        } else {
            pool.chosen_seconds
        };
        Ok(plan::owed(pool.credited, part, sent) > 0)
    };
    let mut stmt = db.prepare(
        "SELECT id,startedAt,endedAt,seconds FROM play_sessions WHERE gameId=? AND endedAt IS NOT NULL ORDER BY startedAt DESC,id DESC LIMIT ?",
    )?;
    let found: Vec<(i64, i64, i64, i64)> = stmt
        .query_map(params![game_id, MAX_PAST as i64], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, i64>(3)?.max(0)))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut out = Vec::new();
    for (id, started_at, ended_at, seconds) in found {
        let row = rows
            .get(&id)
            .copied()
            .filter(|r| r.started_at == started_at);
        let Some(day) = row.map(|r| r.day.clone()).or_else(|| local_day(started_at)) else {
            continue;
        };
        let sent = sent_ids.contains(&id) || sent_starts.contains(&started_at);
        let waits = match row {
            Some(r) if Some(r.account.as_str()) == user.as_deref() && r.eligible => would_send(r)?,
            _ => false,
        };
        let state = plan::past_state(
            seconds,
            plan::months_back(&today, &day).is_some(),
            Some(plan::PastRow {
                mine: true,
                eligible: waits,
                credited: i64::from(sent),
                attempt: 0,
            }),
        );
        out.push(PastSession {
            id,
            started_at,
            ended_at,
            seconds,
            day,
            state,
        });
    }
    Ok(out)
}

/// Makes the chosen sessions of a game allowed for the connected account (a row is made for a
/// session the ledger never saw, with its day fixed now as usual). Only sessions that are
/// `available` are taken; the others are skipped. Another account's row that sent nothing
/// moves to the connected account; one with sent time never does. Returns how many were taken.
pub fn choose(
    db: &Connection,
    game_id: &str,
    ids: &[i64],
    local_day: impl Fn(i64) -> Option<String> + Copy,
    now: i64,
) -> Result<usize> {
    let tx = db.unchecked_transaction()?;
    let Some((user, _)) = account(&tx)?.current().map(|(u, c)| (u.to_string(), c)) else {
        anyhow::bail!("Connect Backloggd first.");
    };
    let listed: HashMap<i64, PastSession> = past_sessions(&tx, game_id, local_day, now)?
        .into_iter()
        .map(|s| (s.id, s))
        .collect();
    let rows: HashMap<i64, LedgerRow> = ledger(&tx)?
        .into_iter()
        .filter(|r| r.present)
        .map(|r| (r.session_id, r))
        .collect();
    let mut taken = 0;
    let mut seen = HashSet::new();
    for id in ids {
        if !seen.insert(*id) {
            continue;
        }
        let Some(s) = listed
            .get(id)
            .filter(|s| s.state == plan::PastState::Available)
        else {
            continue;
        };
        match rows.get(id).filter(|r| r.started_at == s.started_at) {
            Some(r) => {
                tx.execute(
                    "UPDATE backloggd_ledger SET account=?2,eligible=1,chosen=1,entryId=CASE WHEN account=?2 THEN entryId END WHERE id=?1 AND credited=0 AND attempt=0",
                    params![r.id, user],
                )?;
            }
            None => {
                tx.execute(
                    "INSERT INTO backloggd_ledger(sessionId,startedAt,firstStartedAt,gameId,account,day,eligible,seconds,present,closed,endedAt,firstSeen,chosen) VALUES(?1,?2,?2,?3,?4,?5,1,?6,1,1,?7,?8,1)",
                    params![id, s.started_at, game_id, user, s.day, s.seconds, s.ended_at, now],
                )?;
            }
        }
        taken += 1;
    }
    refresh_entries_for(&tx, &user, now)?;
    tx.commit()?;
    Ok(taken)
}
/// Stores what a batch did, day by day (each day on its own, exactly once): a day the job did
/// not report on is left as it was.
pub fn apply_batch(
    db: &Connection,
    plans: &[JobPlan],
    results: &[(String, Outcome)],
    now: i64,
) -> Result<()> {
    // One status decision per batch: when any saved day still owes the status, no day of
    // this batch clears the page's flag.
    let settled = !results.iter().any(|(_, o)| {
        matches!(
            o,
            Outcome::Saved {
                status_not_set: true,
                ..
            }
        )
    });
    let mut first_error = None;
    for plan in plans {
        if let Some((_, outcome)) = results.iter().find(|(d, _)| *d == plan.day) {
            if let Err(e) = apply_outcome_with(db, plan.entry_id, outcome, now, settled) {
                // Each day is stored on its own: one that fails doesn't keep the others back.
                log::error!(
                    "Backloggd: could not store the outcome of {}: {e:#}",
                    plan.day
                );
                first_error.get_or_insert(e);
            }
        }
    }
    match first_error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// A job that ran out of time: only days whose attempt was stored (really tried) count a
/// failure; they stay in flight and are read back. The others are left as they were.
pub fn timed_out(db: &Connection, plans: &[JobPlan], now: i64) -> Result<()> {
    let failed = Outcome::Failed {
        message: "Backloggd took too long to answer.",
        step: "timeout",
        page: None,
    };
    for plan in plans {
        if entry(db, plan.entry_id)?.is_some_and(|e| e.in_flight()) {
            if let Err(e) = apply_outcome(db, plan.entry_id, &failed, now) {
                log::error!(
                    "Backloggd: could not store the timeout of {}: {e:#}",
                    plan.day
                );
            }
        }
    }
    Ok(())
}
