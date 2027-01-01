// Backloggd tables, added by the idempotent migration (no `user_version` change, none in backups):
// `backloggd_account`, `backloggd_ledger` (one row per tracked session, never deleted, so merging,
// editing or restoring sessions can't make time count again), `backloggd_entries` (per account,
// unit and day; an entry with an attempt in flight is settled only by reading its day back or by
// the user), `backloggd_games` and `backloggd_visits` (when each visit to the site started, for
// the limits; kept two days), `backloggd_sends` (the fields a user asked to fill in, what they were
// shown, and the result of each field) and `backloggd_reviews` (the review text last seen on or sent
// to Backloggd, kept on this PC only).

use super::fields::{self, DateFormat, FieldResult, Values};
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
         CREATE TABLE IF NOT EXISTS backloggd_moves(fromSlug TEXT PRIMARY KEY,toSlug TEXT NOT NULL,updatedAt INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS backloggd_visits(id INTEGER PRIMARY KEY,at INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS backloggd_sends(id INTEGER PRIMARY KEY AUTOINCREMENT,account TEXT NOT NULL,gameId TEXT NOT NULL,title TEXT NOT NULL DEFAULT '',slug TEXT NOT NULL,logId TEXT,fields TEXT NOT NULL,shown TEXT NOT NULL,state TEXT NOT NULL DEFAULT 'waiting',results TEXT,message TEXT,committing INTEGER NOT NULL DEFAULT 0,attempts INTEGER NOT NULL DEFAULT 0,createdAt INTEGER NOT NULL,updatedAt INTEGER NOT NULL);
         CREATE INDEX IF NOT EXISTS backloggd_sends_account ON backloggd_sends(account,state,id);
         CREATE TABLE IF NOT EXISTS backloggd_reviews(account TEXT NOT NULL,gameId TEXT NOT NULL,text TEXT NOT NULL,spoilers INTEGER NOT NULL DEFAULT 0,source TEXT NOT NULL,seenAt INTEGER NOT NULL,PRIMARY KEY(account,gameId));",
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
        db.execute_batch(
            "ALTER TABLE backloggd_ledger ADD COLUMN chosen INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    db.execute_batch(
        "CREATE INDEX IF NOT EXISTS backloggd_ledger_first ON backloggd_ledger(firstStartedAt);",
    )?;
    Ok(())
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Account {
    pub connected_at: Option<i64>,
    pub username: Option<String>,
    pub auto: bool,
    pub delete_profile: bool,
}

impl Account {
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

pub fn connect(db: &Connection, username: &str, now: i64) -> Result<bool> {
    let tx = db.unchecked_transaction()?;
    let last = account(&tx)?.username;
    let changed = last.as_deref().is_some_and(|l| l != username);
    if let Some(old) = last.as_deref().filter(|_| changed) {
        close_account(&tx, old, now)?;
        drop_sends(&tx, old, OTHER_ACCOUNT_SEND, now)?;
        remove_value(&tx, "dateFormat")?;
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
        drop_sends(&tx, user, DISCONNECTED_SEND, now)?;
    }
    tx.commit()?;
    Ok(())
}

// ----- sends of a game's fields -----

pub const OTHER_ACCOUNT_SEND: &str =
    "Another Backloggd account is connected now. This was not sent.";
pub const DISCONNECTED_SEND: &str = "Backloggd was disconnected. This was not sent.";
pub const LINKED_SEND: &str =
    "This game was linked to one with another Backloggd page, so this was not sent. Open Log to Backloggd again.";
pub const INTERRUPTED: &str = "GameLobbies stopped before this was sent. Nothing was sent.";
pub const INTERRUPTED_SAVING: &str =
    "GameLobbies stopped after it began to change Backloggd. Open Log to Backloggd to see what Backloggd shows.";
pub const MAX_SENDS: i64 = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendState {
    Waiting,
    Sending,
    Sent,
    Failed,
    Check,
    NeedsYou,
}

impl SendState {
    pub const ALL: [SendState; 6] = [
        Self::Waiting,
        Self::Sending,
        Self::Sent,
        Self::Failed,
        Self::Check,
        Self::NeedsYou,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Sending => "sending",
            Self::Sent => "sent",
            Self::Failed => "failed",
            Self::Check => "check",
            Self::NeedsYou => "needsYou",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.as_str() == raw)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SendRow {
    pub id: i64,
    pub account: String,
    pub game_id: String,
    pub title: String,
    pub slug: String,
    pub log_id: Option<String>,
    pub values: Values,
    pub shown: Values,
    pub state: SendState,
    pub results: Vec<FieldResult>,
    pub message: Option<String>,
    pub committing: bool,
    pub attempts: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

const SEND: &str = "SELECT s.id,s.account,s.gameId,COALESCE(g.title,s.title),s.slug,s.logId,s.fields,s.shown,s.state,s.results,s.message,s.committing,s.attempts,s.createdAt,s.updatedAt FROM backloggd_sends s LEFT JOIN games g ON g.id=s.gameId";

fn read_send(r: &rusqlite::Row) -> rusqlite::Result<SendRow> {
    let json = |i: usize| -> rusqlite::Result<Values> {
        Ok(serde_json::from_str(&r.get::<_, String>(i)?).unwrap_or_default())
    };
    let state: String = r.get(8)?;
    Ok(SendRow {
        id: r.get(0)?,
        account: r.get(1)?,
        game_id: r.get(2)?,
        title: r.get(3)?,
        slug: r.get(4)?,
        log_id: r.get(5)?,
        values: json(6)?,
        shown: json(7)?,
        state: SendState::parse(&state).unwrap_or(SendState::Failed),
        results: r
            .get::<_, Option<String>>(9)?
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default(),
        message: r.get(10)?,
        committing: r.get::<_, i64>(11)? != 0,
        attempts: r.get(12)?,
        created_at: r.get(13)?,
        updated_at: r.get(14)?,
    })
}

pub fn send_row(db: &Connection, id: i64) -> Result<Option<SendRow>> {
    Ok(db
        .query_row(&format!("{SEND} WHERE s.id=?"), [id], read_send)
        .optional()?)
}

pub fn recent_sends(db: &Connection, account: &str, limit: i64) -> Result<Vec<SendRow>> {
    let mut stmt = db.prepare(&format!(
        "{SEND} WHERE s.account=? ORDER BY s.updatedAt DESC,s.id DESC LIMIT ?"
    ))?;
    let rows = stmt
        .query_map(params![account, limit], read_send)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

#[allow(clippy::too_many_arguments)]
/// Queues a send. A send of the same game and log that still waits is merged into it, the new
/// values winning, so nothing the user asked for earlier is dropped; one that started is left alone.
pub fn queue_send(
    db: &Connection,
    account: &str,
    game_id: &str,
    slug: &str,
    log_id: Option<&str>,
    values: &Values,
    shown: &Values,
    now: i64,
) -> Result<i64> {
    let tx = db.unchecked_transaction()?;
    let mut values = values.clone();
    let mut shown = shown.clone();
    let mut log_id = log_id.map(str::to_string);
    let waiting: Vec<i64> = tx
        .prepare("SELECT id FROM backloggd_sends WHERE account=? AND gameId=? AND state IN ('waiting','needsYou') ORDER BY id")?
        .query_map(params![account, game_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for id in waiting {
        let Some(old) = send_row(&tx, id)? else {
            continue;
        };
        let other_log = matches!((&old.log_id, &log_id), (Some(a), Some(b)) if a != b);
        if old.slug != slug || other_log {
            continue;
        }
        log_id = log_id.or(old.log_id.clone());
        (values, shown) = fields::merge_sends((&old.values, &old.shown), (&values, &shown));
        tx.execute("DELETE FROM backloggd_sends WHERE id=?", [id])?;
    }
    let (values, shown, log_id) = (&values, &shown, log_id.as_deref());
    let title: String = tx
        .query_row("SELECT title FROM games WHERE id=?", [game_id], |r| {
            r.get(0)
        })
        .optional()?
        .unwrap_or_default();
    tx.execute(
        "INSERT INTO backloggd_sends(account,gameId,title,slug,logId,fields,shown,state,createdAt,updatedAt) VALUES(?1,?2,?3,?4,?5,?6,?7,'waiting',?8,?8)",
        params![
            account,
            game_id,
            title,
            slug,
            log_id,
            serde_json::to_string(values)?,
            serde_json::to_string(shown)?,
            now
        ],
    )?;
    let id = tx.last_insert_rowid();
    tx.execute(
        "DELETE FROM backloggd_sends WHERE account=?1 AND state IN ('sent','failed','check') AND id NOT IN (SELECT id FROM backloggd_sends WHERE account=?1 ORDER BY updatedAt DESC,id DESC LIMIT ?2)",
        params![account, MAX_SENDS],
    )?;
    tx.commit()?;
    Ok(id)
}

/// Games were linked: the waiting sends of the games that are gone move to the kept game when it
/// has the same Backloggd page, and are merged with its own, the newer values winning; otherwise
/// they fail with a message. A send that started is never moved.
pub fn link_sends(db: &Connection, keep: &str, gone: &[String], now: i64) -> Result<()> {
    let page = resolve_slug(db, keep)?.map(|(slug, _)| slug);
    let waiting = |game: &str| -> Result<Vec<i64>> {
        Ok(db
            .prepare("SELECT id FROM backloggd_sends WHERE gameId=? AND state IN ('waiting','needsYou') ORDER BY id")?
            .query_map([game], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    };
    for game in gone.iter().filter(|g| g.as_str() != keep) {
        for id in waiting(game)? {
            let Some(row) = send_row(db, id)? else {
                continue;
            };
            if page.as_deref() == Some(row.slug.as_str()) {
                db.execute(
                    "UPDATE backloggd_sends SET gameId=?2,updatedAt=?3 WHERE id=?1",
                    params![id, keep, now],
                )?;
            } else {
                db.execute(
                    "UPDATE backloggd_sends SET gameId=?4,state='failed',message=?2,updatedAt=?3 WHERE id=?1",
                    params![id, LINKED_SEND, now, keep],
                )?;
            }
        }
    }
    let mut last: Option<SendRow> = None;
    for id in waiting(keep)? {
        let Some(row) = send_row(db, id)? else {
            continue;
        };
        let Some(old) = last.take().filter(|old| {
            old.account == row.account
                && old.slug == row.slug
                && !matches!((&old.log_id, &row.log_id), (Some(a), Some(b)) if a != b)
        }) else {
            last = Some(row);
            continue;
        };
        let (values, shown) =
            fields::merge_sends((&old.values, &old.shown), (&row.values, &row.shown));
        db.execute(
            "UPDATE backloggd_sends SET fields=?2,shown=?3,logId=?4,updatedAt=?5 WHERE id=?1",
            params![
                id,
                serde_json::to_string(&values)?,
                serde_json::to_string(&shown)?,
                row.log_id.clone().or(old.log_id.clone()),
                now
            ],
        )?;
        db.execute("DELETE FROM backloggd_sends WHERE id=?", [old.id])?;
        last = send_row(db, id)?;
    }
    Ok(())
}

/// The send that goes next: the oldest that waits, of the connected account.
pub fn next_send(db: &Connection) -> Result<Option<SendRow>> {
    let Some((user, _)) = account(db)?.current().map(|(u, c)| (u.to_string(), c)) else {
        return Ok(None);
    };
    Ok(db
        .query_row(
            &format!("{SEND} WHERE s.account=? AND s.state='waiting' ORDER BY s.id LIMIT 1"),
            [user],
            read_send,
        )
        .optional()?)
}

/// Starts a send that waits; false if it no longer waits (it was cancelled meanwhile).
pub fn begin_send(db: &Connection, id: i64, now: i64) -> Result<bool> {
    Ok(db.execute(
        "UPDATE backloggd_sends SET state='sending',committing=0,attempts=attempts+1,message=NULL,updatedAt=?2 WHERE id=?1 AND state='waiting'",
        params![id, now],
    )? == 1)
}

/// Stored before Save is clicked: a send that stops after this is never sent again by itself.
/// Stored before the first change on Backloggd's form: from then on the send may be public, and a
/// stop or restart ends in `check`, never in a send by itself.
pub fn mark_committing(db: &Connection, id: i64, now: i64) -> Result<()> {
    let changed = db.execute(
        "UPDATE backloggd_sends SET committing=1,updatedAt=?2 WHERE id=?1 AND state='sending'",
        params![id, now],
    )?;
    anyhow::ensure!(changed == 1, "the send is no longer running");
    Ok(())
}

pub fn finish_send(
    db: &Connection,
    id: i64,
    state: SendState,
    results: &[FieldResult],
    message: Option<&str>,
    now: i64,
) -> Result<()> {
    db.execute(
        "UPDATE backloggd_sends SET state=?2,results=?3,message=?4,updatedAt=?5 WHERE id=?1",
        params![
            id,
            state.as_str(),
            serde_json::to_string(results)?,
            message,
            now
        ],
    )?;
    if matches!(state, SendState::Sent | SendState::Check) {
        forget_review_text(db, id)?;
    }
    Ok(())
}

/// A send that can't go again doesn't keep the review text it sent.
fn forget_review_text(db: &Connection, id: i64) -> Result<()> {
    let Some(row) = send_row(db, id)? else {
        return Ok(());
    };
    let blank = |mut v: Values| {
        if let Some(r) = v.review.as_mut() {
            r.text.clear();
        }
        v
    };
    if row.values.review.is_some() || row.shown.review.is_some() {
        db.execute(
            "UPDATE backloggd_sends SET fields=?2,shown=?3 WHERE id=?1",
            params![
                id,
                serde_json::to_string(&blank(row.values))?,
                serde_json::to_string(&blank(row.shown))?
            ],
        )?;
    }
    Ok(())
}

/// Sends that were running when GameLobbies stopped: one that had begun to change the form needs a
/// look, the others changed nothing.
pub fn recover_sends(db: &Connection, now: i64) -> Result<usize> {
    let a = db.execute(
        "UPDATE backloggd_sends SET state='check',message=?1,updatedAt=?2 WHERE state='sending' AND committing<>0",
        params![INTERRUPTED_SAVING, now],
    )?;
    let b = db.execute(
        "UPDATE backloggd_sends SET state='failed',message=?1,updatedAt=?2 WHERE state='sending'",
        params![INTERRUPTED, now],
    )?;
    Ok(a + b)
}

/// Sends that waited for the user to sign in or finish a check go again once that is done. Nothing
/// of them was filled in, as that stop happens only while pages load.
pub fn requeue_needs(db: &Connection, now: i64) -> Result<usize> {
    Ok(db.execute(
        "UPDATE backloggd_sends SET state='waiting',message=NULL,updatedAt=?1 WHERE state='needsYou'",
        [now],
    )?)
}

fn drop_sends(db: &Connection, account: &str, message: &str, now: i64) -> Result<()> {
    db.execute(
        "UPDATE backloggd_sends SET state='failed',message=?2,updatedAt=?3 WHERE account=?1 AND state IN ('waiting','needsYou')",
        params![account, message, now],
    )?;
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendChange {
    Done,
    Refused(&'static str),
}

/// Removes a send from the list. One that is running can't be removed.
pub fn cancel_send(db: &Connection, id: i64) -> Result<SendChange> {
    let Some(row) = send_row(db, id)? else {
        return Ok(SendChange::Done);
    };
    if row.state == SendState::Sending {
        return Ok(SendChange::Refused(
            "This is being sent now and can't be cancelled.",
        ));
    }
    db.execute("DELETE FROM backloggd_sends WHERE id=?", [id])?;
    Ok(SendChange::Done)
}

/// Sends a failed send again. One whose result is unknown is read first, never repeated by itself.
pub fn retry_send(db: &Connection, id: i64, now: i64) -> Result<SendChange> {
    let Some(row) = send_row(db, id)? else {
        return Ok(SendChange::Refused("This entry no longer exists."));
    };
    match row.state {
        SendState::Failed => {
            db.execute(
                "UPDATE backloggd_sends SET state='waiting',committing=0,message=NULL,results=NULL,updatedAt=?2 WHERE id=?1",
                params![id, now],
            )?;
            Ok(SendChange::Done)
        }
        SendState::Check => Ok(SendChange::Refused(
            "Open Log to Backloggd to see what Backloggd shows, then send again.",
        )),
        _ => Ok(SendChange::Done),
    }
}

/// When the last read of a game's log started, so a send right after it needs no gap. Only a read
/// that worked is stored.
pub fn set_last_read(db: &Connection, game_id: &str, at: i64) -> Result<()> {
    set_value(db, "lastRead", &format!("{at} {game_id}"))
}

pub fn last_read(db: &Connection) -> Result<Option<(i64, String)>> {
    Ok(get_value(db, "lastRead")?.and_then(|v| {
        let (at, game) = v.split_once(' ')?;
        Some((at.parse().ok()?, game.to_string()))
    }))
}

pub fn date_format(db: &Connection) -> Result<Option<DateFormat>> {
    Ok(get_value(db, "dateFormat")?.and_then(|v| DateFormat::from_code(&v)))
}

pub fn set_date_format(db: &Connection, format: Option<DateFormat>) -> Result<()> {
    match format {
        Some(f) => set_value(db, "dateFormat", &f.code()),
        None => Ok(()),
    }
}

pub fn forget_date_format(db: &Connection) -> Result<()> {
    remove_value(db, "dateFormat")
}

/// No read or send of a game's log follows its last change for this long.
pub const AFTER_CHANGE_MS: i64 = 60_000;

/// When a send last changed a game's log (its page), stored when the send ends.
pub fn set_last_change(db: &Connection, slug: &str, at: i64) -> Result<()> {
    set_value(db, "lastChange", &format!("{at} {slug}"))
}

/// Until when a game's page waits after its last change, if it still does. A change in the future
/// (the clock was moved back) is written back as now, so the wait ends.
pub fn change_wait(db: &Connection, slug: &str, now: i64) -> Result<Option<i64>> {
    let Some((at, page)) = get_value(db, "lastChange")?.and_then(|v| {
        let (at, page) = v.split_once(' ')?;
        Some((at.parse::<i64>().ok()?, page.to_string()))
    }) else {
        return Ok(None);
    };
    if at > now {
        set_last_change(db, &page, now)?;
    }
    Ok((page == slug)
        .then_some(at.min(now) + AFTER_CHANGE_MS)
        .filter(|until| *until > now))
}

/// Backloggd keeps Playing the moment it is clicked, so the games of the visit's days show it here
/// too at once, even if the visit fails afterwards. Returns the games whose status changed here.
pub fn playing_set(db: &Connection, plans: &[JobPlan]) -> Result<Vec<String>> {
    let mut changed = Vec::new();
    for plan in plans {
        for game in entry_games(db, plan.entry_id)? {
            if crate::backlog::playing_on_backloggd(db, &game)? && !changed.contains(&game) {
                changed.push(game);
            }
        }
    }
    Ok(changed)
}
/// The end of a visit: the gap to the next one counts from here.
pub fn end_visit(db: &Connection, now: i64) -> Result<()> {
    set_value(db, "visitEnd", &now.to_string())
}

fn after_end(db: &Connection, now: i64, at: (i64, plan::Wait)) -> Result<(i64, plan::Wait)> {
    let mut end = number(db, "visitEnd")?;
    if end > now {
        end_visit(db, now)?;
        end = now;
    }
    let gap_at = end + plan::job_gap_ms(failures(db)?);
    Ok(if end > 0 && gap_at > at.0 {
        (gap_at, plan::Wait::Gap)
    } else {
        at
    })
}

// ----- the review as Backloggd has it -----

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeenReview {
    pub text: String,
    pub spoilers: bool,
    pub source: &'static str,
    pub seen_at: i64,
}

pub fn set_seen_review(
    db: &Connection,
    account: &str,
    game_id: &str,
    text: &str,
    spoilers: bool,
    sent: bool,
    now: i64,
) -> Result<()> {
    db.execute(
        "INSERT INTO backloggd_reviews(account,gameId,text,spoilers,source,seenAt) VALUES(?1,?2,?3,?4,?5,?6)
         ON CONFLICT(account,gameId) DO UPDATE SET text=excluded.text,spoilers=excluded.spoilers,source=excluded.source,seenAt=excluded.seenAt",
        params![
            account,
            game_id,
            text,
            spoilers as i64,
            if sent { "sent" } else { "read" },
            now
        ],
    )?;
    Ok(())
}

pub fn seen_review(db: &Connection, account: &str, game_id: &str) -> Result<Option<SeenReview>> {
    Ok(db
        .query_row(
            "SELECT text,spoilers,source,seenAt FROM backloggd_reviews WHERE account=? AND gameId=?",
            params![account, game_id],
            |r| {
                Ok(SeenReview {
                    text: r.get(0)?,
                    spoilers: r.get::<_, i64>(1)? != 0,
                    source: if r.get::<_, String>(2)? == "sent" {
                        "sent"
                    } else {
                        "read"
                    },
                    seen_at: r.get(3)?,
                })
            },
        )
        .optional()?)
}

/// Review texts and sends of games that are no longer in the library are not kept.
pub fn forget_removed(db: &Connection) -> Result<()> {
    db.execute(
        "DELETE FROM backloggd_reviews WHERE gameId NOT IN (SELECT id FROM games)",
        [],
    )?;
    db.execute(
        "DELETE FROM backloggd_sends WHERE state<>'sending' AND gameId NOT IN (SELECT id FROM games)",
        [],
    )?;
    Ok(())
}

fn number(db: &Connection, key: &str) -> Result<i64> {
    Ok(get_value(db, key)?
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0))
}

/// The start of a visit is stored before the first page loads, so a crash or restart still
/// counts it. A start in the future (the clock was moved back) is moved to now.
pub fn record_visit(db: &Connection, now: i64) -> Result<()> {
    db.execute("UPDATE backloggd_visits SET at=?1 WHERE at>?1", [now])?;
    db.execute(
        "DELETE FROM backloggd_visits WHERE at<=?",
        [now - 2 * plan::DAY_MS],
    )?;
    db.execute("INSERT INTO backloggd_visits(at) VALUES(?)", [now])?;
    Ok(())
}

pub fn visits(db: &Connection, now: i64) -> Result<Vec<i64>> {
    let mut stmt = db.prepare("SELECT MIN(at,?1) FROM backloggd_visits WHERE at>?2")?;
    let rows = stmt
        .query_map(params![now, now - plan::DAY_MS], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pause {
    pub until: i64,
    pub reason: Option<plan::Stop>,
}

/// A pause never lasts longer than the longest one from now, even after the clock moved back.
pub fn pause(db: &Connection, now: i64) -> Result<Pause> {
    let until = number(db, "pauseUntil")?.min(now + plan::MAX_PAUSE_MS);
    Ok(Pause {
        until,
        reason: (until > now)
            .then(|| get_value(db, "pauseReason"))
            .transpose()?
            .flatten()
            .and_then(|r| plan::Stop::parse(&r)),
    })
}

pub fn failures(db: &Connection) -> Result<u32> {
    Ok(number(db, "failures")?.clamp(0, 100) as u32)
}

pub fn set_failures(db: &Connection, failures: u32) -> Result<()> {
    set_value(db, "failures", &failures.to_string())
}

/// Stops all Backloggd work for a while; stops in a row wait longer.
pub fn stop(db: &Connection, reason: plan::Stop, now: i64) -> Result<i64> {
    let tx = db.unchecked_transaction()?;
    let strikes = (number(&tx, "strikes")?.clamp(0, 100) + 1) as u32;
    let until = now + plan::pause_ms(reason, strikes);
    let until = until.max(pause(&tx, now)?.until);
    set_value(&tx, "strikes", &strikes.to_string())?;
    set_value(&tx, "pauseUntil", &until.to_string())?;
    set_value(&tx, "pauseReason", reason.as_str())?;
    tx.commit()?;
    Ok(until)
}

pub fn clear_strikes(db: &Connection) -> Result<()> {
    remove_value(db, "strikes")
}

/// Times left in the future by a clock that was moved back are written back as now. Only reading them
/// as now would move them along with the clock, and the wait would never end.
pub fn next_visit(db: &Connection, now: i64) -> Result<(i64, plan::Wait)> {
    db.execute("UPDATE backloggd_visits SET at=?1 WHERE at>?1", [now])?;
    let longest = now + plan::MAX_PAUSE_MS;
    if number(db, "pauseUntil")? > longest {
        set_value(db, "pauseUntil", &longest.to_string())?;
    }
    let at = plan::next_visit(&visits(db, now)?, now, failures(db)?, pause(db, now)?.until);
    after_end(db, now, at)
}

/// When a send of a game's fields may visit Backloggd: right after a read of its own window that
/// worked, without the gap; never within a minute of the page's last change.
pub fn next_send_visit(
    db: &Connection,
    now: i64,
    game_id: &str,
    slug: &str,
) -> Result<(i64, plan::Wait)> {
    next_visit(db, now)?;
    let failures = failures(db)?;
    let read = last_read(db)?
        .filter(|(_, g)| g == game_id && failures == 0)
        .map(|(at, _)| at);
    let visits = visits(db, now)?;
    let own =
        read.is_some_and(|at| visits.iter().max() == Some(&at) && now - at <= plan::READ_SEND_MS);
    let mut at = plan::next_send_visit(&visits, now, failures, pause(db, now)?.until, read);
    if !own {
        at = after_end(db, now, at)?;
    }
    if let Some(until) = change_wait(db, slug, now)? {
        if until > at.0 {
            at = (until, plan::Wait::Gap);
        }
    }
    Ok(at)
}

/// Roughly how many visits the work already waiting needs: a day with an attempt in flight goes
/// alone, other days of one page go together.
pub fn queued_visits(db: &Connection, now: i64, auto: bool) -> Result<usize> {
    let mut per_unit: HashMap<Unit, usize> = HashMap::new();
    let mut alone = 0;
    for e in due(db, now + 30 * plan::DAY_MS, &HashSet::new(), auto)? {
        if e.in_flight() {
            alone += 1;
        } else {
            *per_unit.entry(e.unit).or_default() += 1;
        }
    }
    Ok(alone
        + per_unit
            .values()
            .map(|n| n.div_ceil(MAX_BATCH))
            .sum::<usize>())
}

/// The library games whose play an entry sent, a linked game counting as the game it is part of.
pub fn entry_games(db: &Connection, entry_id: i64) -> Result<Vec<String>> {
    let mut stmt = db.prepare(
        "SELECT DISTINCT COALESCE(k.gameId,l.gameId) FROM backloggd_ledger l LEFT JOIN game_links k ON k.memberId=l.gameId
         WHERE l.entryId=?1 AND EXISTS(SELECT 1 FROM games g WHERE g.id=COALESCE(k.gameId,l.gameId)) ORDER BY 1",
    )?;
    let rows = stmt
        .query_map([entry_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GamePrefs {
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

pub fn adopt_page(db: &Connection, game_id: &str, now: i64) -> Result<()> {
    let tx = db.unchecked_transaction()?;
    if let Some((user, _)) = account(&tx)?.current() {
        move_to_page(&tx, user, game_id, now)?;
        refresh_entries_for(&tx, user, now)?;
    }
    tx.commit()?;
    Ok(())
}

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
                let game_ok = game.is_some_and(GameInfo::eligible);
                let mut eligible = row.eligible && (!open || row.account != user || game_ok);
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

pub fn recent(db: &Connection, account: &str, limit: i64) -> Result<Vec<EntryRow>> {
    let mut stmt = db.prepare(&format!(
        "{ENTRY} WHERE e.account=? ORDER BY e.updatedAt DESC,e.id DESC LIMIT ?"
    ))?;
    let rows = stmt
        .query_map(params![account, limit], read_entry)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pool {
    pub credited: i64,
    pub seconds: i64,
    pub rows: Vec<(i64, i64)>,
    pub games: HashSet<String>,
    pub chosen_seconds: i64,
    pub chosen_rows: Vec<(i64, i64)>,
}

impl Pool {
    pub fn part(&self, chosen_only: bool) -> (Vec<(i64, i64)>, i64) {
        if chosen_only {
            (self.chosen_rows.clone(), self.chosen_seconds)
        } else {
            (self.rows.clone(), self.seconds)
        }
    }
}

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

pub fn refresh(
    db: &Connection,
    local_day: impl Fn(i64) -> Option<String>,
    now: i64,
) -> Result<bool> {
    sight(db, local_day, now)?;
    refresh_entries(db, now)
}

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

pub fn next_job(
    db: &Connection,
    now: i64,
    running: &HashSet<String>,
    auto: bool,
) -> Result<Option<EntryRow>> {
    Ok(due(db, now, running, auto)?.into_iter().next())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobPlan {
    pub entry_id: i64,
    pub account: String,
    pub slug: String,
    pub day: String,
    pub add: i64,
    pub pending: Option<(i64, i64)>,
    pub already_logged: bool,
    pub status_owed: bool,
    pub playing_allowed: bool,
    pub chosen_only: bool,
    pub rows: Vec<(i64, i64)>,
}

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

pub const MAX_BATCH: usize = 20;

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
    let playing = out.iter().any(|d| d.playing_allowed);
    for d in &mut out {
        d.playing_allowed = playing;
    }
    Ok(out)
}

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

pub fn apply_outcome(db: &Connection, id: i64, outcome: &Outcome, now: i64) -> Result<()> {
    apply_outcome_with(db, id, outcome, now, true)
}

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
            playing_set,
            ..
        } => {
            anyhow::ensure!(
                e.before == Some(*before) && e.target == Some(*target),
                "the outcome is not the stored attempt"
            );
            credit(&tx, id, now)?;
            if *playing_set {
                for game in entry_games(&tx, id)? {
                    crate::backlog::playing_on_backloggd(&tx, &game)?;
                }
            }
            if !status_not_set && settled {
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
        Outcome::Redirect { .. } | Outcome::Needs(_) | Outcome::Stopped(_) | Outcome::Cancelled => {
        }
    }
    tx.commit()?;
    Ok(())
}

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

pub fn requeue(db: &Connection, id: i64, now: i64) -> Result<()> {
    db.execute(
        "UPDATE backloggd_entries SET state='waiting',attempts=0,nextAt=0,forced=1,message=NULL,updatedAt=?2 WHERE id=?1 AND beforeMinutes IS NULL",
        params![id, now],
    )?;
    Ok(())
}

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
pub fn apply_batch(
    db: &Connection,
    plans: &[JobPlan],
    results: &[(String, Outcome)],
    now: i64,
) -> Result<()> {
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
