// The pure parts of Backloggd logging: the session ledger's matching and arithmetic, slugs and
// pages, the navigation allow-list, what a page snapshot means, the exactly-once check and the
// entry state machine. Nothing here touches the window, the database or the clock.

use std::collections::{BTreeMap, HashMap, HashSet};
use url::Url;

pub const MIN_DAY_SECONDS: i64 = 60;
pub const SETTLE_MS: i64 = 15 * 60_000;
pub const MAX_AUTO_ATTEMPTS: i64 = 3;
pub const MAX_UNKNOWN_ATTEMPTS: i64 = 4;
pub const MAX_SLUG: usize = 100;
pub const MAX_MONTHS_BACK: u32 = 24;
pub const HOSTS: [&str; 2] = ["backloggd.com", "www.backloggd.com"];
pub const HOME: &str = "https://backloggd.com/";
pub const LOGIN: &str = "https://backloggd.com/login/";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EntryState {
    Waiting,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetryAction {
    Requeue,
    FindGame,
    Noop,
    Refuse,
}

pub fn retry_action(state: EntryState, in_flight: bool) -> RetryAction {
    match state {
        EntryState::Check => RetryAction::Refuse,
        _ if in_flight => RetryAction::Noop,
        EntryState::Failed => RetryAction::Requeue,
        EntryState::NeedsGame => RetryAction::FindGame,
        EntryState::Waiting | EntryState::Sending | EntryState::Sent => RetryAction::Noop,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Live {
    pub id: i64,
    pub game_id: String,
    pub started_at: i64,
    pub edited: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Known {
    pub key: i64,
    pub session_id: i64,
    pub started_at: i64,
    pub first_started_at: i64,
    pub game_id: String,
    pub present: bool,
}

impl Known {
    fn starts_at(&self, start: i64) -> bool {
        self.started_at == start || self.first_started_at == start
    }
}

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
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GameInfo {
    pub hidden: bool,
    pub excluded: bool,
}

impl GameInfo {
    pub fn eligible(&self) -> bool {
        !self.hidden && !self.excluded
    }
}

pub fn eligible_now(game: Option<&GameInfo>, started_at: i64, connected_at: i64) -> bool {
    started_at >= connected_at && game.is_some_and(GameInfo::eligible)
}

pub fn uncredited(live_seconds: i64, credited: i64) -> i64 {
    (live_seconds.max(0) - credited.max(0)).max(0)
}

pub fn owed(credited_total: i64, pool_seconds: i64, sent_minutes: i64) -> i64 {
    let total = credited_total.max(0) + pool_seconds.max(0);
    if total < MIN_DAY_SECONDS {
        return 0;
    }
    (total / 60 - sent_minutes).max(0)
}

pub fn settled(running: bool, last_end: Option<i64>, now: i64) -> bool {
    !running && last_end.is_none_or(|end| end <= now - SETTLE_MS)
}

pub fn entry_backoff_ms(attempts: i64) -> i64 {
    let step = attempts.clamp(1, 8) - 1;
    (5 * 60_000i64 * 4i64.pow(step as u32)).min(24 * 3_600_000)
}

pub const HOUR_MS: i64 = 3_600_000;
pub const DAY_MS: i64 = 24 * HOUR_MS;
pub const MIN_GAP_MS: i64 = 3 * 60_000;
pub const MAX_GAP_MS: i64 = 6 * HOUR_MS;
pub const VISITS_PER_HOUR: usize = 6;
pub const VISITS_PER_DAY: usize = 24;
pub const MAX_PAUSE_MS: i64 = 7 * DAY_MS;
pub const VISIT_MS: i64 = 2 * 60_000;

pub fn job_gap_ms(failures: u32) -> i64 {
    (MIN_GAP_MS << failures.min(8)).min(MAX_GAP_MS)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    Gap,
    Hour,
    Day,
    Pause,
}

/// When the next visit to Backloggd may start. `visits` are the start times of earlier visits;
/// one in the future (the clock was moved back) counts as now.
pub fn next_visit(visits: &[i64], now: i64, failures: u32, pause_until: i64) -> (i64, Wait) {
    next_visit_gap(visits, now, job_gap_ms(failures), pause_until)
}

/// A send the user pressed may follow the read of its own window at once: no gap after that read,
/// but the limits per hour and per day and any pause still hold.
pub const READ_SEND_MS: i64 = 30 * 60_000;

pub fn next_send_visit(
    visits: &[i64],
    now: i64,
    failures: u32,
    pause_until: i64,
    read_at: Option<i64>,
) -> (i64, Wait) {
    let last = visits.iter().map(|v| (*v).min(now)).max();
    let own_read =
        read_at.is_some_and(|at| Some(at) == last && (0..=READ_SEND_MS).contains(&(now - at)));
    let gap = if own_read { 0 } else { job_gap_ms(failures) };
    next_visit_gap(visits, now, gap, pause_until)
}

fn next_visit_gap(visits: &[i64], now: i64, gap: i64, pause_until: i64) -> (i64, Wait) {
    let mut times: Vec<i64> = visits.iter().map(|v| (*v).min(now)).collect();
    times.sort_unstable();
    let mut at = now;
    let mut why = Wait::Gap;
    if let Some(last) = times.last() {
        at = at.max(last + gap);
    }
    loop {
        let limited = |window: i64, most: usize| -> Option<i64> {
            let inside: Vec<i64> = times.iter().copied().filter(|t| *t > at - window).collect();
            (inside.len() >= most).then(|| inside[inside.len() - most] + window)
        };
        if let Some(t) = limited(DAY_MS, VISITS_PER_DAY) {
            at = t;
            why = Wait::Day;
        } else if let Some(t) = limited(HOUR_MS, VISITS_PER_HOUR) {
            at = t;
            why = Wait::Hour;
        } else {
            break;
        }
    }
    if pause_until > at {
        return (pause_until, Wait::Pause);
    }
    (at, why)
}

/// When each of `count` more visits would end, after `queued` visits of work already waiting.
pub fn visit_ends(
    visits: &[i64],
    now: i64,
    failures: u32,
    pause_until: i64,
    queued: usize,
    count: usize,
) -> Vec<i64> {
    let mut times: Vec<i64> = visits.iter().map(|v| (*v).min(now)).collect();
    let mut out = Vec::with_capacity(count);
    let mut clock = now;
    for n in 0..queued + count {
        let (at, _) = next_visit(&times, clock, failures, pause_until);
        times.push(at);
        clock = at;
        if n >= queued {
            out.push(at + VISIT_MS);
        }
    }
    out
}

/// Why Backloggd's work stopped by itself for a while: the site refused it or showed a page
/// GameLobbies did not expect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    RateLimited { retry_after_ms: Option<i64> },
    Refused,
    Check,
    Page,
}

impl Stop {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RateLimited { .. } => "rateLimited",
            Self::Refused => "refused",
            Self::Check => "check",
            Self::Page => "page",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "rateLimited" => Some(Self::RateLimited {
                retry_after_ms: None,
            }),
            "refused" => Some(Self::Refused),
            "check" => Some(Self::Check),
            "page" => Some(Self::Page),
            _ => None,
        }
    }

    fn base_ms(self) -> i64 {
        match self {
            Self::RateLimited { .. } => 2 * HOUR_MS,
            Self::Refused | Self::Check | Self::Page => 6 * HOUR_MS,
        }
    }
}

/// How long all Backloggd work waits after a stop. `strikes` counts stops in a row, this one
/// included; each doubles the wait. A longer Retry-After from the site is honored.
pub fn pause_ms(stop: Stop, strikes: u32) -> i64 {
    let step = strikes.clamp(1, 12) - 1;
    let grown = (stop.base_ms() << step).min(MAX_PAUSE_MS);
    match stop {
        Stop::RateLimited {
            retry_after_ms: Some(asked),
        } => grown.max(asked.clamp(0, MAX_PAUSE_MS)),
        _ => grown,
    }
}

/// A response from Backloggd that refuses GameLobbies: 429 or 403 for the page itself or one of
/// its requests. Only the status and Retry-After (in seconds) are read.
pub fn refusal(json: &str) -> Option<Stop> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let kind = v.get("type").and_then(serde_json::Value::as_str)?;
    if !matches!(kind, "Document" | "XHR" | "Fetch") {
        return None;
    }
    let response = v.get("response")?;
    let url = Url::parse(response.get("url")?.as_str()?).ok()?;
    if !matches!(url.host(), Some(url::Host::Domain(h)) if HOSTS.contains(&h)) {
        return None;
    }
    match response.get("status").and_then(serde_json::Value::as_f64)? as i64 {
        429 => {
            let retry_after_ms = response
                .get("headers")
                .and_then(serde_json::Value::as_object)
                .and_then(|headers| {
                    headers
                        .iter()
                        .find(|(name, _)| name.eq_ignore_ascii_case("retry-after"))
                })
                .and_then(|(_, value)| value.as_str())
                .and_then(|value| {
                    let value = value.trim();
                    (!value.is_empty()
                        && value.len() <= 9
                        && value.bytes().all(|c| c.is_ascii_digit()))
                    .then(|| value.parse::<i64>().ok())
                    .flatten()
                })
                .map(|seconds| seconds.saturating_mul(1000).min(MAX_PAUSE_MS));
            Some(Stop::RateLimited { retry_after_ms })
        }
        403 => Some(Stop::Refused),
        _ => None,
    }
}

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

pub fn day_at_offset(ms: i64, offset_minutes: i64) -> String {
    let (y, m, d) = civil_from_days((ms + offset_minutes * 60_000).div_euclid(86_400_000));
    format_day(y, m, d)
}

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

pub fn months_back(today: &str, day: &str) -> Option<u32> {
    let (ty, tm, _) = parse_day(today)?;
    let (dy, dm, _) = parse_day(day)?;
    let diff = (ty * 12 + i64::from(tm)) - (dy * 12 + i64::from(dm));
    (0..=i64::from(MAX_MONTHS_BACK))
        .contains(&diff)
        .then_some(diff as u32)
}

pub fn valid_slug(raw: &str) -> bool {
    !raw.is_empty()
        && raw.len() <= MAX_SLUG
        && raw
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        && raw.as_bytes()[0] != b'-'
}

pub fn page_url(slug: &str) -> String {
    debug_assert!(valid_slug(slug));
    format!("https://backloggd.com/games/{slug}/")
}

pub fn page_path(slug: &str) -> String {
    format!("/games/{slug}/")
}

fn slug_of_games_path(path: &str) -> Option<String> {
    let rest = path.strip_prefix("/games/")?;
    let slug = rest.strip_suffix('/').unwrap_or(rest);
    valid_slug(slug).then(|| slug.to_string())
}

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

pub fn slug_from_base_link(href: &str) -> Option<String> {
    if href.len() > 200 || href.contains(['?', '#', '\\']) {
        return None;
    }
    slug_of_games_path(href)
}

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

pub fn slug_of_page(page: &str) -> Option<String> {
    parse_user_page(page).ok()
}

pub fn valid_username(raw: &str) -> bool {
    (1..=40).contains(&raw.len())
        && raw
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.'))
}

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

pub fn same_page(requested: &str, loaded: &str) -> bool {
    let norm = |p: &str| p.trim_end_matches('/').to_ascii_lowercase();
    norm(requested) == norm(loaded)
}

pub fn navigation_allowed(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && matches!(url.host(), Some(url::Host::Domain(h)) if HOSTS.contains(&h))
}

pub fn native_nav_ok(uri: &str, blank_ok: bool) -> bool {
    if uri == "about:blank" {
        return blank_ok;
    }
    Url::parse(uri).is_ok_and(|url| navigation_allowed(&url))
}

pub fn title(host: &str) -> String {
    format!("Backloggd – {host}")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Consent {
    None,
    Decline,
    Blocked,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageFacts {
    pub genuine: bool,
    pub consent: Consent,
    pub signed_in: bool,
    pub user: Option<String>,
    pub login: bool,
    pub path: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NeedReason {
    Page,
    SignedOut,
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
    Ready { user: Option<String> },
    DeclineConsent,
    Needs(NeedReason),
}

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WatchStep {
    Wait,
    DeclineConsent,
    GoHome,
    GoLogin,
    SignedIn(String),
    Resolved,
}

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    None,
    Backlog,
    Wishlist,
    Playing,
    Played,
    Completed,
    Retired,
    Shelved,
    Abandoned,
    Unknown,
}

impl Status {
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

    pub fn first_play(self) -> bool {
        matches!(self, Self::None | Self::Backlog | Self::Wishlist)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatusControls {
    pub known: bool,
    pub counts: BTreeMap<String, u32>,
    pub active: Vec<String>,
}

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

pub fn playing_identified(controls: &StatusControls) -> bool {
    controls.counts.get("playing").copied() == Some(1)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FirstEvidence {
    pub already_logged: bool,
    pub status_owed: bool,
    pub status: Status,
    pub started_on_empty: bool,
    pub earlier_play: bool,
    pub playing_allowed: bool,
}

pub const PLAYING_RECENT_MS: i64 = 30 * 24 * 3_600_000;

pub fn playing_allowed(newest_end: Option<i64>, now: i64) -> bool {
    newest_end.is_some_and(|end| now - end <= PLAYING_RECENT_MS)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PastState {
    Available,
    Waiting,
    Sent,
    TooShort,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PastRow {
    pub mine: bool,
    pub eligible: bool,
    pub credited: i64,
    pub attempt: i64,
}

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
    pub first: bool,
    pub set_playing: bool,
    pub status_not_set: bool,
}

fn may_be_first(status: Status) -> bool {
    matches!(
        status,
        Status::None | Status::Backlog | Status::Wishlist | Status::Playing | Status::Unknown
    )
}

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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StartBox {
    pub present: bool,
    pub disabled: bool,
    pub checked: bool,
}

pub fn mark_started(first: bool, start: StartBox) -> bool {
    first && start.present && !start.disabled && !start.checked
}

pub fn earlier_play(today: &str, shown_month: Option<&str>, any_entry: bool) -> bool {
    let current = today.get(..7);
    any_entry || shown_month.is_none() || shown_month != current
}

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

pub fn fields_for(total: i64) -> (String, String) {
    ((total / 60).to_string(), (total % 60).to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolution {
    Done,
    Retry,
    Check,
}

pub fn resolve(before: i64, target: i64, observed: i64) -> Resolution {
    if observed == target {
        Resolution::Done
    } else if observed == before {
        Resolution::Retry
    } else {
        Resolution::Check
    }
}
