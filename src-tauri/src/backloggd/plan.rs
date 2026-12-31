//! The pure parts of Backloggd logging: the session ledger's matching and arithmetic, slugs and
//! pages, the navigation allow-list, what a page snapshot means, the exactly-once check and the
//! entry state machine. Nothing here touches the window, the database or the clock.

use std::collections::{BTreeMap, HashMap, HashSet};
use url::Url;

/// A page and day with less tracked play than this is not logged.
pub const MIN_DAY_SECONDS: i64 = 60;
/// A game's sessions are logged only once it stopped this long ago.
pub const SETTLE_MS: i64 = 90_000;
/// A failed entry is tried again on its own this many times, then waits for the user.
pub const MAX_AUTO_ATTEMPTS: i64 = 3;
/// An attempt whose outcome is unknown is read back this many times, then the user is asked.
pub const MAX_UNKNOWN_ATTEMPTS: i64 = 4;
/// Longest IGDB / Backloggd slug accepted.
pub const MAX_SLUG: usize = 100;
/// Most months the calendar is stepped back.
pub const MAX_MONTHS_BACK: u32 = 24;
/// The hosts the Backloggd window may show (exact names).
pub const HOSTS: [&str; 2] = ["backloggd.com", "www.backloggd.com"];
pub const HOME: &str = "https://backloggd.com/";
pub const LOGIN: &str = "https://backloggd.com/login/";

// ---------------------------------------------------------------------------
// Entry states

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EntryState {
    Waiting,
    /// An attempt is in flight: its outcome is not known yet (read back before anything else).
    Sending,
    Sent,
    Failed,
    NeedsGame,
    Check,
}

impl EntryState {
    pub const ALL: [EntryState; 6] = [
        Self::Waiting,
        Self::Sending,
        Self::Sent,
        Self::Failed,
        Self::NeedsGame,
        Self::Check,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Sending => "sending",
            Self::Sent => "sent",
            Self::Failed => "failed",
            Self::NeedsGame => "needsGame",
            Self::Check => "check",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.as_str() == raw)
    }
}

/// What `backloggd_retry` does with an entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetryAction {
    /// Back to `waiting`, at once, even when automatic logging is paused.
    Requeue,
    /// Look for the game's page again; `waiting` when one is found.
    FindGame,
    /// Already on its way or done: nothing to do.
    Noop,
    /// Only `backloggd_resolve` may settle it.
    Refuse,
}

/// `in_flight`: the entry holds an attempt whose outcome is not known; only reading the day
/// back (or the user, for `check`) may settle it.
pub fn retry_action(state: EntryState, in_flight: bool) -> RetryAction {
    match state {
        EntryState::Check => RetryAction::Refuse,
        _ if in_flight => RetryAction::Noop,
        EntryState::Failed => RetryAction::Requeue,
        EntryState::NeedsGame => RetryAction::FindGame,
        EntryState::Waiting | EntryState::Sending | EntryState::Sent => RetryAction::Noop,
    }
}

// ---------------------------------------------------------------------------
// The session ledger
//
// Every tracked session gets a ledger row the first time it is seen: its local day (fixed then,
// whatever the time zone or an edit does later), the account, and whether it may be logged.
// The row then counts the session's seconds that are already on Backloggd (`credited`). A page
// and day owes `floor((credited + uncredited) / 60) - sent minutes`; after a send everything
// counted is credited, so the remainder below a minute carries over exactly.

/// A session in the library now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Live {
    pub id: i64,
    pub game_id: String,
    pub started_at: i64,
    pub edited: bool,
}

/// A ledger row as matching sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Known {
    pub key: i64,
    pub session_id: i64,
    pub started_at: i64,
    /// The start the session had when it was first seen (a backup from before an edit
    /// restores this one).
    pub first_started_at: i64,
    pub game_id: String,
    /// The session was in the library at the last look.
    pub present: bool,
}

impl Known {
    fn starts_at(&self, start: i64) -> bool {
        self.started_at == start || self.first_started_at == start
    }
}

/// Which ledger row each live session is (`None`: a new session). Session ids can be reused
/// after a delete and a restored session gets a new one, so an id alone proves nothing:
/// 1. same id, and the start it has now or had when first seen;
/// 2. same id with a start changed by an edit (the session is marked edited), only when the
///    row's session was there at the last look and is of the same game: a reused id whose new
///    session was then edited is a new session;
/// 3. a row nobody claimed with that start, now or when first seen (a restored or re-created
///    session; the same game first, otherwise only when exactly one row has that start).
pub fn match_sessions(live: &[Live], known: &[Known]) -> Vec<Option<i64>> {
    let mut out: Vec<Option<i64>> = vec![None; live.len()];
    let mut claimed: HashSet<i64> = HashSet::new();
    let by_id: HashMap<i64, Vec<&Known>> = known.iter().fold(HashMap::new(), |mut m, k| {
        m.entry(k.session_id).or_default().push(k);
        m
    });
    for (i, l) in live.iter().enumerate() {
        if let Some(k) = by_id
            .get(&l.id)
            .and_then(|rows| rows.iter().find(|k| k.starts_at(l.started_at)))
        {
            if claimed.insert(k.key) {
                out[i] = Some(k.key);
            }
        }
    }
    for (i, l) in live.iter().enumerate() {
        if out[i].is_some() || !l.edited {
            continue;
        }
        if let Some(k) = by_id.get(&l.id).and_then(|rows| {
            rows.iter()
                .find(|k| !claimed.contains(&k.key) && k.present && k.game_id == l.game_id)
        }) {
            claimed.insert(k.key);
            out[i] = Some(k.key);
        }
    }
    for (i, l) in live.iter().enumerate() {
        if out[i].is_some() {
            continue;
        }
        let free: Vec<&Known> = known
            .iter()
            .filter(|k| k.starts_at(l.started_at) && !claimed.contains(&k.key))
            .collect();
        let pick = free
            .iter()
            .find(|k| k.game_id == l.game_id)
            .or(if free.len() == 1 { free.first() } else { None });
        if let Some(k) = pick {
            claimed.insert(k.key);
            out[i] = Some(k.key);
        }
    }
    out
}
/// What decides whether a session may be logged.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GameInfo {
    pub hidden: bool,
    /// Excluded from tracking or from Backloggd.
    pub excluded: bool,
}

impl GameInfo {
    pub fn eligible(&self) -> bool {
        !self.hidden && !self.excluded
    }
}

/// Whether a session may be logged, when it is seen: it started after the account was
/// connected and its game is in the library, shown and not excluded. A session still running
/// is looked at again on every sight and loses this for good when its game is hidden or
/// excluded meanwhile; a finished one keeps what it had.
pub fn eligible_now(game: Option<&GameInfo>, started_at: i64, connected_at: i64) -> bool {
    started_at >= connected_at && game.is_some_and(GameInfo::eligible)
}

/// Seconds of a session not on Backloggd yet.
pub fn uncredited(live_seconds: i64, credited: i64) -> i64 {
    (live_seconds.max(0) - credited.max(0)).max(0)
}

/// Minutes a page and day owes: whole minutes of everything counted, minus what was sent.
pub fn owed(credited_total: i64, pool_seconds: i64, sent_minutes: i64) -> i64 {
    let total = credited_total.max(0) + pool_seconds.max(0);
    if total < MIN_DAY_SECONDS {
        return 0;
    }
    (total / 60 - sent_minutes).max(0)
}

/// Whether a game's sessions may be looked at now: it is not running, and its last session
/// ended at least [`SETTLE_MS`] ago.
pub fn settled(running: bool, last_end: Option<i64>, now: i64) -> bool {
    !running && last_end.is_none_or(|end| end <= now - SETTLE_MS)
}

/// How long an entry waits after its `attempts`-th failure: 5, 20, 80 minutes, ... at most a day.
pub fn entry_backoff_ms(attempts: i64) -> i64 {
    let step = attempts.clamp(1, 8) - 1;
    (5 * 60_000i64 * 4i64.pow(step as u32)).min(24 * 3_600_000)
}

/// The pause before the next job: at least 30 s, doubling after each failure in a row, at most
/// 30 minutes.
pub fn job_gap_ms(failures: u32) -> i64 {
    (30_000i64 << failures.min(6)).min(30 * 60_000)
}

/// The unit an entry is about: a Backloggd page, or a game whose page is not known yet.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Unit {
    Page(String),
    Game(String),
}

impl Unit {
    pub fn encode(&self) -> String {
        match self {
            Self::Page(slug) => format!("page:{slug}"),
            Self::Game(id) => format!("game:{id}"),
        }
    }

    pub fn decode(raw: &str) -> Option<Self> {
        if let Some(slug) = raw.strip_prefix("page:") {
            return valid_slug(slug).then(|| Self::Page(slug.to_string()));
        }
        raw.strip_prefix("game:")
            .map(|id| Self::Game(id.to_string()))
    }

    pub fn slug(&self) -> Option<&str> {
        match self {
            Self::Page(slug) => Some(slug),
            Self::Game(_) => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Days

/// `YYYY-MM-DD` of a day count since 1970-01-01 (Howard Hinnant's civil-from-days).
pub fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

pub fn format_day(year: i64, month: u32, day: u32) -> String {
    format!("{year:04}-{month:02}-{day:02}")
}

/// The calendar day of a UTC time shifted by a fixed offset (tests, and the fallback off
/// Windows). Real days use [`super::localtime::local_day`].
pub fn day_at_offset(ms: i64, offset_minutes: i64) -> String {
    let (y, m, d) = civil_from_days((ms + offset_minutes * 60_000).div_euclid(86_400_000));
    format_day(y, m, d)
}

/// `(year, month, day)` of a strict `YYYY-MM-DD`.
pub fn parse_day(raw: &str) -> Option<(i64, u32, u32)> {
    let b = raw.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let digits = |r: std::ops::Range<usize>| -> Option<u32> {
        raw.get(r)
            .filter(|s| s.bytes().all(|c| c.is_ascii_digit()))?
            .parse()
            .ok()
    };
    let (y, m, d) = (digits(0..4)?, digits(5..7)?, digits(8..10)?);
    ((1990..=2200).contains(&y) && (1..=12).contains(&m) && (1..=31).contains(&d)).then_some((
        i64::from(y),
        m,
        d,
    ))
}

/// How many times the calendar must step back from `today`'s month to show `day`'s month.
pub fn months_back(today: &str, day: &str) -> Option<u32> {
    let (ty, tm, _) = parse_day(today)?;
    let (dy, dm, _) = parse_day(day)?;
    let diff = (ty * 12 + i64::from(tm)) - (dy * 12 + i64::from(dm));
    (0..=i64::from(MAX_MONTHS_BACK))
        .contains(&diff)
        .then_some(diff as u32)
}

// ---------------------------------------------------------------------------
// Slugs and pages

/// A Backloggd / IGDB game slug: lowercase ASCII letters, digits and `-`, starting with a
/// letter or digit, at most [`MAX_SLUG`] characters.
pub fn valid_slug(raw: &str) -> bool {
    !raw.is_empty()
        && raw.len() <= MAX_SLUG
        && raw
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        && raw.as_bytes()[0] != b'-'
}

/// The game page of a slug (the slug must be valid).
pub fn page_url(slug: &str) -> String {
    debug_assert!(valid_slug(slug));
    format!("https://backloggd.com/games/{slug}/")
}

/// The path of a slug's game page.
pub fn page_path(slug: &str) -> String {
    format!("/games/{slug}/")
}

/// The slug of a `/games/<slug>` path (with or without the final `/`), nothing else.
fn slug_of_games_path(path: &str) -> Option<String> {
    let rest = path.strip_prefix("/games/")?;
    let slug = rest.strip_suffix('/').unwrap_or(rest);
    valid_slug(slug).then(|| slug.to_string())
}

/// The slug of the IGDB page stored with the game's metadata
/// (`https://www.igdb.com/games/<slug>`).
pub fn slug_from_igdb_url(raw: &str) -> Option<String> {
    let url = Url::parse(raw).ok()?;
    let host_ok = matches!(url.host_str(), Some("www.igdb.com" | "igdb.com"));
    (url.scheme() == "https"
        && host_ok
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none())
    .then(|| slug_of_games_path(url.path()))
    .flatten()
}

/// The slug a link on a Backloggd page points to (`/games/<slug>/`, as the page writes it).
pub fn slug_from_base_link(href: &str) -> Option<String> {
    if href.len() > 200 || href.contains(['?', '#', '\\']) {
        return None;
    }
    slug_of_games_path(href)
}

/// What the user typed as a game's page, normalised: a Backloggd game page address (https,
/// http or no scheme, `www.` or not, any case, a query or fragment ignored) or a bare slug.
/// Returns the slug, which still has only `[a-z0-9-]`.
pub fn parse_user_page(raw: &str) -> Result<String, &'static str> {
    const BAD: &str = "Enter a Backloggd game page, such as https://backloggd.com/games/hades/.";
    let raw = raw.trim();
    if raw.is_empty() || raw.len() > 300 || raw.chars().any(char::is_whitespace) {
        return Err(BAD);
    }
    if !raw.contains('/') && !raw.contains(':') && !raw.contains('.') {
        let slug = raw.to_ascii_lowercase();
        return if valid_slug(&slug) {
            Ok(slug)
        } else {
            Err(BAD)
        };
    }
    let full = if raw.contains("://") {
        raw.to_string()
    } else {
        format!("https://{raw}")
    };
    let url = Url::parse(&full).map_err(|_| BAD)?;
    let host_ok = matches!(url.host(), Some(url::Host::Domain(h)) if HOSTS.contains(&h));
    if !matches!(url.scheme(), "https" | "http")
        || !host_ok
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(BAD);
    }
    slug_of_games_path(&url.path().to_ascii_lowercase()).ok_or(BAD)
}

/// The slug of a stored page address (as written by [`page_url`]).
pub fn slug_of_page(page: &str) -> Option<String> {
    parse_user_page(page).ok()
}

/// A Backloggd user name as the home page links it (`/u/<name>/`).
pub fn valid_username(raw: &str) -> bool {
    (1..=40).contains(&raw.len())
        && raw
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.'))
}

/// A line for the log with every `/u/<name>` (a user's profile path) replaced.
pub fn redact(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find("/u/") {
        out.push_str(&rest[..at + 3]);
        rest = &rest[at + 3..];
        let end = rest
            .find(|c: char| c == '/' || c == '?' || c == '#' || c == ')' || c.is_whitespace())
            .unwrap_or(rest.len());
        if end > 0 {
            out.push_str("(user)");
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// Whether a loaded path is the page that was asked for (`/` for the home page).
pub fn same_page(requested: &str, loaded: &str) -> bool {
    let norm = |p: &str| p.trim_end_matches('/').to_ascii_lowercase();
    norm(requested) == norm(loaded)
}

// ---------------------------------------------------------------------------
// Navigation allow-list

/// Top-level pages the Backloggd window may show: https on exactly backloggd.com or
/// www.backloggd.com, no port, no user name or password.
pub fn navigation_allowed(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && matches!(url.host(), Some(url::Host::Domain(h)) if HOSTS.contains(&h))
}

/// The native WebView2 check, which also sees URIs `url` cannot parse: `about:blank` only
/// before the first Backloggd page, then [`navigation_allowed`] pages only.
pub fn native_nav_ok(uri: &str, blank_ok: bool) -> bool {
    if uri == "about:blank" {
        return blank_ok;
    }
    Url::parse(uri).is_ok_and(|url| navigation_allowed(&url))
}

/// The window title for a page's host.
pub fn title(host: &str) -> String {
    format!("Backloggd – {host}")
}

// ---------------------------------------------------------------------------
// What a page snapshot means

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Consent {
    /// No consent dialog.
    None,
    /// A consent dialog with its decline button.
    Decline,
    /// A consent dialog without a decline button.
    Blocked,
}

/// What [`super::script::Probe`] found, validated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageFacts {
    pub genuine: bool,
    pub consent: Consent,
    pub signed_in: bool,
    pub user: Option<String>,
    pub login: bool,
    pub path: String,
}

/// Why the user is needed in the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NeedReason {
    /// Not Backloggd's own page (a check, a block or an error page), or a consent dialog
    /// without a decline button.
    Page,
    /// Signed out of Backloggd.
    SignedOut,
    /// Signed in to another Backloggd account than the one connected.
    OtherAccount,
}

impl NeedReason {
    pub fn message(self) -> &'static str {
        match self {
            Self::Page => {
                "Backloggd needs you to finish a check in its window. Open it to continue."
            }
            Self::SignedOut => {
                "You are signed out of Backloggd. Open its window and sign in again."
            }
            Self::OtherAccount => {
                "Backloggd is signed in to another account. Open its window and sign in to yours, or disconnect."
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Backloggd's own page, ready to use (with the user name on the home page).
    Ready {
        user: Option<String>,
    },
    /// Decline the consent dialog, then look again.
    DeclineConsent,
    Needs(NeedReason),
}

/// What to do with a loaded page. `on_allowed_host`: the window's address is a Backloggd page.
/// `home`: the home page, where being signed in is checked.
pub fn verdict(on_allowed_host: bool, facts: &PageFacts, home: bool) -> Verdict {
    if !on_allowed_host || !facts.genuine {
        return Verdict::Needs(NeedReason::Page);
    }
    match facts.consent {
        Consent::Decline => return Verdict::DeclineConsent,
        Consent::Blocked => return Verdict::Needs(NeedReason::Page),
        Consent::None => {}
    }
    if facts.login {
        return Verdict::Needs(NeedReason::SignedOut);
    }
    if home {
        if !facts.signed_in {
            return Verdict::Needs(NeedReason::SignedOut);
        }
        return Verdict::Ready {
            user: facts.user.clone(),
        };
    }
    Verdict::Ready { user: None }
}

/// What the sign-in watcher does after looking at the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WatchStep {
    Wait,
    DeclineConsent,
    /// Load the home page to see whether the user is signed in now.
    GoHome,
    /// Load the login page.
    GoLogin,
    /// Signed in as this user.
    SignedIn(String),
    /// The page the user had to deal with is Backloggd's own again.
    Resolved,
}

/// The watcher's decision. `want`: `None` while connecting (a sign-in is wanted), or the
/// reason the user was needed. `seen_login`: the login page was shown since the watch began.
pub fn watch_step(
    want: Option<NeedReason>,
    on_allowed_host: bool,
    facts: Option<&PageFacts>,
    seen_login: bool,
) -> WatchStep {
    let Some(facts) = facts.filter(|f| on_allowed_host && f.genuine) else {
        return WatchStep::Wait;
    };
    match facts.consent {
        Consent::Decline => return WatchStep::DeclineConsent,
        Consent::Blocked => return WatchStep::Wait,
        Consent::None => {}
    }
    if want == Some(NeedReason::Page) {
        return WatchStep::Resolved;
    }
    let home = facts.path == "/";
    if home {
        return match (&facts.user, facts.signed_in) {
            (Some(user), true) => WatchStep::SignedIn(user.clone()),
            _ if !seen_login => WatchStep::GoLogin,
            _ => WatchStep::Wait,
        };
    }
    let on_login =
        facts.login || facts.path.starts_with("/login") || facts.path.starts_with("/users");
    if seen_login && !on_login {
        return WatchStep::GoHome;
    }
    WatchStep::Wait
}

// ---------------------------------------------------------------------------
// The editor

/// A game's status on Backloggd, as far as it could be read. "No status" is never inferred
/// from the absence of a marker (the marker may simply not be recognised): without positive
/// evidence the status is unknown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Every status switch was found and none is on: the game is not on the user's Backloggd
    /// lists yet.
    None,
    Backlog,
    Wishlist,
    Playing,
    Played,
    Completed,
    Retired,
    Shelved,
    Abandoned,
    /// Could not be read with certainty.
    Unknown,
}

impl Status {
    /// The words a status control may be labelled with, exactly.
    pub const WORDS: [(&'static str, Status); 8] = [
        ("playing", Status::Playing),
        ("played", Status::Played),
        ("completed", Status::Completed),
        ("retired", Status::Retired),
        ("shelved", Status::Shelved),
        ("abandoned", Status::Abandoned),
        ("backlog", Status::Backlog),
        ("wishlist", Status::Wishlist),
    ];

    pub fn of_word(word: &str) -> Option<Status> {
        Self::WORDS
            .iter()
            .find(|(w, _)| *w == word)
            .map(|(_, s)| *s)
    }

    /// Logging now is the game's first play, and the status may become Playing.
    pub fn first_play(self) -> bool {
        matches!(self, Self::None | Self::Backlog | Self::Wishlist)
    }
}

/// The status controls the page script found in the open editor.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatusControls {
    /// The editor's own status switches were all found, so what is on (and off) is certain.
    pub known: bool,
    /// How many controls are labelled with each status word (exactly).
    pub counts: BTreeMap<String, u32>,
    /// The words of the controls that are switched on.
    pub active: Vec<String>,
}

/// The current status from the switched-on controls:
/// - none on: no status when every switch was found, otherwise unknown;
/// - any finished status on (Played, Completed, Retired, Shelved, Abandoned), whatever else is
///   on: that status (several of them: Played), so it is left alone;
/// - "Playing" on, perhaps with Backlog or Wishlist: Playing;
/// - only Backlog and/or Wishlist on: Backlog (or Wishlist alone).
pub fn read_status(controls: &StatusControls) -> Status {
    let active: Vec<Status> = controls
        .active
        .iter()
        .map(|w| Status::of_word(w).unwrap_or(Status::Unknown))
        .collect();
    if active.is_empty() && controls.known {
        return Status::None;
    }
    if active.is_empty() || active.contains(&Status::Unknown) {
        return Status::Unknown;
    }
    let finished: Vec<Status> = active
        .iter()
        .copied()
        .filter(|s| !matches!(s, Status::Playing | Status::Backlog | Status::Wishlist))
        .collect();
    match finished.as_slice() {
        [one] => return *one,
        [_, ..] => return Status::Played,
        [] => {}
    }
    if active.contains(&Status::Playing) {
        Status::Playing
    } else if active.contains(&Status::Backlog) {
        Status::Backlog
    } else {
        Status::Wishlist
    }
}

/// Whether the one "Playing" control was identified with certainty.
pub fn playing_identified(controls: &StatusControls) -> bool {
    controls.counts.get("playing").copied() == Some(1)
}

/// What the editor showed before GameLobbies changed anything in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FirstEvidence {
    /// GameLobbies sent a day of this page for this account before.
    pub already_logged: bool,
    /// An earlier day of this page was logged, but its status could not be set then.
    pub status_owed: bool,
    pub status: Status,
    /// The log has no start date (a missing start-date field counts as "not empty").
    pub started_on_empty: bool,
    /// The calendar shows (or may show) an earlier play: read before anything was clicked.
    pub earlier_play: bool,
    /// The game was played recently enough to be set to Playing ([`playing_allowed`]); a send
    /// of old days leaves the status alone.
    pub playing_allowed: bool,
}

/// A game is set to Playing only when its newest session is at most this old.
pub const PLAYING_RECENT_MS: i64 = 30 * 24 * 3_600_000;

/// Whether the status may become Playing: the newest session of the game ended at most
/// [`PLAYING_RECENT_MS`] ago.
pub fn playing_allowed(newest_end: Option<i64>, now: i64) -> bool {
    newest_end.is_some_and(|end| now - end <= PLAYING_RECENT_MS)
}

/// What a past session offers on the game's page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PastState {
    /// May be chosen.
    Available,
    /// Will be sent anyway.
    Waiting,
    /// On Backloggd already (or its send is unconfirmed).
    Sent,
    /// Under a second.
    TooShort,
    /// Beyond what the calendar reaches.
    TooOld,
}

impl PastState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Available => "available",
            Self::Waiting => "waiting",
            Self::Sent => "sent",
            Self::TooShort => "tooShort",
            Self::TooOld => "tooOld",
        }
    }
}

/// A past session's ledger row, as far as choosing it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PastRow {
    /// The row belongs to the connected account.
    pub mine: bool,
    pub eligible: bool,
    pub credited: i64,
    pub attempt: i64,
}

/// What a finished session offers. Time that is on Backloggd or on its way (for any account)
/// is never offered again: another account's sent time can't move without being counted twice
/// there. Another account's unsent time, and the connected account's time that may not be
/// logged (played before connecting, while hidden or excluded, first seen edited) can be chosen.
pub fn past_state(seconds: i64, months_ok: bool, row: Option<PastRow>) -> PastState {
    if seconds < 1 {
        return PastState::TooShort;
    }
    if row.is_some_and(|r| r.credited > 0 || r.attempt > 0) {
        return PastState::Sent;
    }
    if !months_ok {
        return PastState::TooOld;
    }
    match row {
        Some(r) if r.mine && r.eligible => PastState::Waiting,
        _ => PastState::Available,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FirstPlan {
    /// This day is the game's first play on Backloggd.
    pub first: bool,
    /// Click "Playing".
    pub set_playing: bool,
    /// The status should be set to Playing but the control was not identified with certainty
    /// (or the status could not be read).
    pub status_not_set: bool,
}

/// Whether a status still allows a first play: none, Backlog, Wishlist, Playing, or unknown (never a
/// finished one).
fn may_be_first(status: Status) -> bool {
    matches!(
        status,
        Status::None | Status::Backlog | Status::Wishlist | Status::Playing | Status::Unknown
    )
}

/// The first-play decision. The status is set to Playing only from Backlog, Wishlist or no
/// status at all (with no start date either, or when it could not be set the time before), and
/// only when the Playing control is identified with certainty; a finished status is never
/// changed. Once it was dealt with, later sessions leave the status alone.
pub fn first_plan(e: FirstEvidence, controls: &StatusControls) -> FirstPlan {
    let first =
        !e.already_logged && e.started_on_empty && !e.earlier_play && may_be_first(e.status);
    let wants_playing = e.playing_allowed
        && (!e.already_logged || e.status_owed)
        && e.status.first_play()
        && (e.status != Status::None || e.started_on_empty || e.status_owed);
    let identified = playing_identified(controls);
    FirstPlan {
        first,
        set_playing: wants_playing && identified,
        status_not_set: (wants_playing && !identified)
            || (e.playing_allowed && (first || e.status_owed) && e.status == Status::Unknown),
    }
}

/// The "Started" switch of the day dialog.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StartBox {
    pub present: bool,
    pub disabled: bool,
    pub checked: bool,
}

/// Mark the day as the start of play: on a first play ([`first_plan`]), when the page allows it.
pub fn mark_started(first: bool, start: StartBox) -> bool {
    first && start.present && !start.disabled && !start.checked
}

/// Whether the calendar as the editor first showed it means an earlier play. The editor opens
/// on the month of the last play: another month than the current one, any entry in it, or a
/// month that can't be told, all count as an earlier play.
pub fn earlier_play(today: &str, shown_month: Option<&str>, any_entry: bool) -> bool {
    let current = today.get(..7);
    any_entry || shown_month.is_none() || shown_month != current
}

/// The calendar after the day dialog was applied: exactly the days that had entries before,
/// plus `day`. Anything else means the time went to another day.
pub fn entries_as_expected(before: &[String], after: &[String], day: &str) -> bool {
    let mut want: Vec<&str> = before.iter().map(String::as_str).collect();
    want.push(day);
    want.sort_unstable();
    want.dedup();
    let mut got: Vec<&str> = after.iter().map(String::as_str).collect();
    got.sort_unstable();
    got.dedup();
    want == got
}

/// The days missing from the calendar and the days it has more than expected (days only, for
/// the log).
pub fn entries_difference(
    before: &[String],
    after: &[String],
    day: &str,
) -> (Vec<String>, Vec<String>) {
    let mut want: Vec<String> = before.to_vec();
    want.push(day.to_string());
    let missing = want
        .iter()
        .filter(|d| !after.contains(d))
        .cloned()
        .collect();
    let extra = after
        .iter()
        .filter(|d| !want.contains(d))
        .cloned()
        .collect();
    (missing, extra)
}

/// A day's time as the dialog shows it: empty fields are zero, anything but a few digits is
/// refused.
pub fn parse_minutes(hours: &str, minutes: &str) -> Option<i64> {
    let field = |raw: &str| -> Option<i64> {
        let raw = raw.trim();
        if raw.is_empty() {
            return Some(0);
        }
        (raw.len() <= 5 && raw.bytes().all(|c| c.is_ascii_digit()))
            .then(|| raw.parse().ok())
            .flatten()
    };
    let (h, m) = (field(hours)?, field(minutes)?);
    (h <= 9999 && m <= 9999).then_some(h * 60 + m)
}

/// The dialog's fields for a total in minutes.
pub fn fields_for(total: i64) -> (String, String) {
    ((total / 60).to_string(), (total % 60).to_string())
}

// ---------------------------------------------------------------------------
// Exactly once

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolution {
    /// The day shows the new total: the earlier attempt was saved.
    Done,
    /// The day shows the total from before: the earlier attempt was not saved; send again.
    Retry,
    /// Something else: ask the user, never write.
    Check,
}

/// What an earlier attempt with an unknown outcome did, from the day's time now.
pub fn resolve(before: i64, target: i64, observed: i64) -> Resolution {
    if observed == target {
        Resolution::Done
    } else if observed == before {
        Resolution::Retry
    } else {
        Resolution::Check
    }
}
