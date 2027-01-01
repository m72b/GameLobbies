// The pure parts of filling in a game's Backloggd log: which fields there are, what the page shows
// for each (or that it is unknown, and why), dates in a format that is learned and never guessed,
// the clicks a status change takes, and what a send request may hold. Nothing here touches the
// window, the database or the clock.

use super::plan::{self, Status};
use super::script::{FieldRead, PageFields};
use serde::{Deserialize, Serialize};

pub const MAX_REVIEW_CHARS: usize = crate::reviews::MAX_REVIEW_CHARS;
pub const MAX_MINUTES: i64 = 9999 * 60 + 59;
pub const MAX_PLATFORM: u32 = 9_999_999;
/// The statuses GameLobbies may send; the page may show all of `Status::WORDS`.
pub const OURS: [Status; 5] = [
    Status::Playing,
    Status::Completed,
    Status::Shelved,
    Status::Abandoned,
    Status::Backlog,
];
/// IGDB's id of Windows PC, the platform of every game GameLobbies launches from a PC store.
pub const WINDOWS_PC: u32 = 6;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub enum Field {
    Status,
    Rating,
    StartedOn,
    FinishedOn,
    Platform,
    Mastered,
    TimePlayed,
    TimeToFinish,
    Review,
}

impl Field {
    pub const ALL: [Field; 9] = [
        Self::Status,
        Self::Rating,
        Self::StartedOn,
        Self::FinishedOn,
        Self::Platform,
        Self::Mastered,
        Self::TimePlayed,
        Self::TimeToFinish,
        Self::Review,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Status => "status",
            Self::Rating => "rating",
            Self::StartedOn => "startedOn",
            Self::FinishedOn => "finishedOn",
            Self::Platform => "platform",
            Self::Mastered => "mastered",
            Self::TimePlayed => "timePlayed",
            Self::TimeToFinish => "timeToFinish",
            Self::Review => "review",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReviewValue {
    pub text: String,
    pub spoilers: bool,
}

/// Values of a log's fields. A field that is absent is unknown (in what the page shows) or not sent
/// (in a request). Status is a word of `Status::WORDS` or `none`; rating is 0 (none) to 10 half
/// stars; a date is `YYYY-MM-DD` or empty; platform is an IGDB id or 0 (none); times are minutes.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Values {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_on: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_on: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mastered: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_played: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_to_finish: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<ReviewValue>,
}

/// One field's value, as a comparable piece of `Values`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Word(String),
    Number(i64),
    Flag(bool),
    Day(String),
    Review(ReviewValue),
}

impl Values {
    pub fn get(&self, field: Field) -> Option<Value> {
        match field {
            Field::Status => self.status.clone().map(Value::Word),
            Field::Rating => self.rating.map(|n| Value::Number(n.into())),
            Field::StartedOn => self.started_on.clone().map(Value::Day),
            Field::FinishedOn => self.finished_on.clone().map(Value::Day),
            Field::Platform => self.platform.map(|n| Value::Number(n.into())),
            Field::Mastered => self.mastered.map(Value::Flag),
            Field::TimePlayed => self.time_played.map(Value::Number),
            Field::TimeToFinish => self.time_to_finish.map(Value::Number),
            Field::Review => self.review.clone().map(Value::Review),
        }
    }

    /// Only this field, with this value.
    pub fn one(field: Field, value: Value) -> Values {
        let mut out = Values::default();
        out.set(field, value);
        out
    }

    pub fn set(&mut self, field: Field, value: Value) {
        match (field, value) {
            (Field::Status, Value::Word(w)) => self.status = Some(w),
            (Field::Rating, Value::Number(n)) => self.rating = u8::try_from(n).ok(),
            (Field::StartedOn, Value::Day(d)) => self.started_on = Some(d),
            (Field::FinishedOn, Value::Day(d)) => self.finished_on = Some(d),
            (Field::Platform, Value::Number(n)) => self.platform = u32::try_from(n).ok(),
            (Field::Mastered, Value::Flag(f)) => self.mastered = Some(f),
            (Field::TimePlayed, Value::Number(n)) => self.time_played = Some(n),
            (Field::TimeToFinish, Value::Number(n)) => self.time_to_finish = Some(n),
            (Field::Review, Value::Review(r)) => self.review = Some(r),
            _ => {}
        }
    }

    pub fn fields(&self) -> Vec<Field> {
        Field::ALL
            .into_iter()
            .filter(|f| self.get(*f).is_some())
            .collect()
    }
}

/// Whether a value counts as empty on Backloggd, so filling it replaces nothing.
pub fn is_empty(value: &Value) -> bool {
    match value {
        Value::Word(w) => w == "none",
        Value::Number(n) => *n == 0,
        Value::Flag(f) => !f,
        Value::Day(d) => d.is_empty(),
        Value::Review(r) => r.text.trim().is_empty() && !r.spoilers,
    }
}

/// The review text as the page and GameLobbies compare it: line ends as `\n`, no trailing spaces.
pub fn review_text(raw: &str) -> String {
    raw.replace("\r\n", "\n")
        .replace('\r', "\n")
        .trim_end()
        .to_string()
}

fn ours(word: &str) -> Option<Status> {
    plan::Status::of_word(word).filter(|s| OURS.contains(s))
}

/// Checks a request from the screens before it is queued. Returns the first problem.
pub fn check_request(values: &Values, shown: &Values) -> Result<(), &'static str> {
    if values.fields().is_empty() {
        return Err("Tick at least one field to send.");
    }
    if values.status.as_deref().is_some_and(|w| ours(w).is_none()) {
        return Err("GameLobbies can send only Playing, Completed, Shelved, Abandoned or Backlog.");
    }
    if values.rating.is_some_and(|n| !(1..=10).contains(&n)) {
        return Err("A rating is half a star to five stars.");
    }
    for day in [&values.started_on, &values.finished_on]
        .into_iter()
        .flatten()
    {
        if plan::parse_day(day).is_none() {
            return Err("A date is not valid.");
        }
    }
    if values.platform.is_some_and(|p| p == 0 || p > MAX_PLATFORM) {
        return Err("That platform is not one of Backloggd's.");
    }
    for minutes in [values.time_played, values.time_to_finish]
        .into_iter()
        .flatten()
    {
        if !(0..=MAX_MINUTES).contains(&minutes) {
            return Err("The hours are out of range.");
        }
    }
    if let Some(review) = &values.review {
        if review_text(&review.text).is_empty() {
            return Err("An empty review can't be sent.");
        }
        if review.text.chars().count() > MAX_REVIEW_CHARS || review.text.contains('\0') {
            return Err("The review is too long or holds an invalid character.");
        }
    }
    let shown_ok = serde_json::to_string(shown).map(|s| s.len() <= 200_000);
    if !shown_ok.unwrap_or(false) {
        return Err("The values shown are too large.");
    }
    Ok(())
}

// ----- dates -----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Ymd,
    Mdy,
    Dmy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateFormat {
    Numeric(Order, char),
    MonthDayYear,
    DayMonthYear,
}

const SEPARATORS: [char; 3] = ['-', '/', '.'];
const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];
pub const ISO: DateFormat = DateFormat::Numeric(Order::Ymd, '-');

impl DateFormat {
    pub fn all() -> Vec<DateFormat> {
        let mut out = Vec::new();
        for order in [Order::Ymd, Order::Mdy, Order::Dmy] {
            for sep in SEPARATORS {
                out.push(Self::Numeric(order, sep));
            }
        }
        out.push(Self::MonthDayYear);
        out.push(Self::DayMonthYear);
        out
    }

    pub fn code(self) -> String {
        match self {
            Self::Numeric(order, sep) => {
                let o = match order {
                    Order::Ymd => "ymd",
                    Order::Mdy => "mdy",
                    Order::Dmy => "dmy",
                };
                format!("{o}{sep}")
            }
            Self::MonthDayYear => "mdy-text".into(),
            Self::DayMonthYear => "dmy-text".into(),
        }
    }

    pub fn from_code(raw: &str) -> Option<DateFormat> {
        Self::all().into_iter().find(|f| f.code() == raw)
    }

    pub fn write(self, day: &str) -> Option<String> {
        let (y, m, d) = plan::parse_day(day)?;
        let short = |m: u32| {
            let name = MONTHS[(m - 1) as usize];
            let mut s: String = name[..3].to_string();
            s[..1].make_ascii_uppercase();
            s
        };
        Some(match self {
            Self::Numeric(Order::Ymd, s) => format!("{y:04}{s}{m:02}{s}{d:02}"),
            Self::Numeric(Order::Mdy, s) => format!("{m:02}{s}{d:02}{s}{y:04}"),
            Self::Numeric(Order::Dmy, s) => format!("{d:02}{s}{m:02}{s}{y:04}"),
            Self::MonthDayYear => format!("{} {d}, {y:04}", short(m)),
            Self::DayMonthYear => format!("{d} {} {y:04}", short(m)),
        })
    }

    pub fn parse(self, raw: &str) -> Option<String> {
        let raw = raw.trim();
        let (y, m, d) = match self {
            Self::Numeric(order, sep) => {
                let parts: Vec<&str> = raw.split(sep).collect();
                let [a, b, c] = parts.as_slice() else {
                    return None;
                };
                let (y, m, d) = match order {
                    Order::Ymd => (*a, *b, *c),
                    Order::Mdy => (*c, *a, *b),
                    Order::Dmy => (*c, *b, *a),
                };
                if y.len() != 4 || !(1..=2).contains(&m.len()) || !(1..=2).contains(&d.len()) {
                    return None;
                }
                (number(y)?, number(m)?, number(d)?)
            }
            Self::MonthDayYear | Self::DayMonthYear => {
                let words: Vec<&str> = raw.split([' ', ',']).filter(|w| !w.is_empty()).collect();
                let [a, b, c] = words.as_slice() else {
                    return None;
                };
                let (month, day) = if self == Self::MonthDayYear {
                    (*a, *b)
                } else {
                    (*b, *a)
                };
                if c.len() != 4 || !(1..=2).contains(&day.len()) {
                    return None;
                }
                (number(c)?, month_of(month)?, number(day)?)
            }
        };
        let day = plan::format_day(i64::from(y), m, d);
        real_day(&day).then_some(day)
    }
}

fn number(raw: &str) -> Option<u32> {
    (!raw.is_empty() && raw.bytes().all(|c| c.is_ascii_digit()))
        .then(|| raw.parse().ok())
        .flatten()
}

fn month_of(raw: &str) -> Option<u32> {
    let lower = raw.trim_end_matches('.').to_ascii_lowercase();
    if lower.len() < 3 {
        return None;
    }
    MONTHS
        .iter()
        .position(|m| *m == lower || (lower.len() == 3 && m.starts_with(&lower)))
        .map(|i| i as u32 + 1)
}

/// A day that exists in the calendar, not only one that looks like a date.
pub fn real_day(day: &str) -> bool {
    let Some((y, m, d)) = plan::parse_day(day) else {
        return false;
    };
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let days = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    d <= days[(m - 1) as usize]
}

/// Two sends of one game as one: the newer values win field by field, and each field keeps what
/// the user was shown with it (the older one where the newer window couldn't read it). A field only
/// the older send ticked (a review included) stays in.
pub fn merge_sends(older: (&Values, &Values), newer: (&Values, &Values)) -> (Values, Values) {
    let (mut values, mut shown) = (newer.0.clone(), newer.1.clone());
    for field in older.0.fields() {
        if values.get(field).is_some() {
            continue;
        }
        if let Some(v) = older.0.get(field) {
            values.set(field, v);
        }
        if let Some(v) = older.1.get(field) {
            shown.set(field, v);
        }
    }
    for field in values.fields() {
        if shown.get(field).is_none() {
            if let Some(v) = older.1.get(field) {
                shown.set(field, v);
            }
        }
    }
    (values, shown)
}

/// A format as a date picker describes itself, such as `DD/MM/YYYY` or `MMM D, YYYY`.
pub fn parse_hint(raw: &str) -> Option<DateFormat> {
    let hint = raw.trim().to_ascii_uppercase();
    if hint.is_empty() || hint.len() > 20 {
        return None;
    }
    let words: Vec<&str> = hint.split([' ', ',']).filter(|w| !w.is_empty()).collect();
    let kind = |w: &str| w.chars().next().filter(|c| w.chars().all(|x| x == *c));
    if let [a, b, c] = words.as_slice() {
        let (a, b, c) = (kind(a)?, kind(b)?, kind(c)?);
        let month_name = words.iter().any(|w| w.starts_with("MMM"));
        return match (a, b, c, month_name) {
            ('M', 'D', 'Y', true) => Some(DateFormat::MonthDayYear),
            ('D', 'M', 'Y', true) => Some(DateFormat::DayMonthYear),
            _ => None,
        };
    }
    let sep = SEPARATORS.into_iter().find(|s| hint.contains(*s))?;
    let parts: Vec<&str> = hint.split(sep).collect();
    let [a, b, c] = parts.as_slice() else {
        return None;
    };
    if parts.iter().any(|p| p.len() > 4) {
        return None;
    }
    let order = match (kind(a)?, kind(b)?, kind(c)?) {
        ('Y', 'M', 'D') => Order::Ymd,
        ('M', 'D', 'Y') => Order::Mdy,
        ('D', 'M', 'Y') => Order::Dmy,
        _ => return None,
    };
    Some(DateFormat::Numeric(order, sep))
}

/// The date format this page is known to use: the picker's own description, the learned format
/// when a date on the page that reads only one way agrees with it, or the only format a date on
/// the page can be. The flag says the learned format was contradicted and must be forgotten.
pub fn page_format(page: &PageFields, learned: Option<DateFormat>) -> (Option<DateFormat>, bool) {
    let raws: Vec<&str> = [&page.started_on, &page.finished_on]
        .into_iter()
        .flatten()
        .map(|f| f.value.trim())
        .filter(|v| !v.is_empty())
        .collect();
    if let Some(hint) = parse_hint(&page.date_hint) {
        return (Some(hint), learned.is_some_and(|l| l != hint));
    }
    let contradicted = learned.is_some_and(|l| {
        raws.iter().any(|raw| match read_date(raw, None) {
            DateRead::Day(day, _) => l.parse(raw).as_deref() != Some(day.as_str()),
            _ => l.parse(raw).is_none(),
        })
    });
    let learned = learned.filter(|_| !contradicted);
    let agrees = learned.filter(|l| {
        raws.iter().any(|raw| {
            matches!(read_date(raw, None), DateRead::Day(day, _) if l.parse(raw).as_deref() == Some(day.as_str()))
        })
    });
    let only = raws.iter().find_map(|raw| match read_date(raw, None) {
        DateRead::Day(_, Some(format)) => Some(format),
        _ => None,
    });
    (agrees.or(only), contradicted)
}

/// A day whose numbers read the same in every order, so typing it can't be misread.
pub fn unambiguous_day(day: &str) -> bool {
    plan::parse_day(day).is_some_and(|(_, m, d)| d > 12 || d == m)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DateRead {
    Empty,
    /// The day, and the format when only one format reads the text.
    Day(String, Option<DateFormat>),
    Unclear,
}

/// What a date field's text means. A format learned before wins; otherwise every known format is
/// tried, and the text counts only if all that read it agree on the day.
pub fn read_date(raw: &str, learned: Option<DateFormat>) -> DateRead {
    let raw = raw.trim();
    if raw.is_empty() {
        return DateRead::Empty;
    }
    if raw.len() > 40 || raw.chars().any(char::is_control) {
        return DateRead::Unclear;
    }
    if let Some(day) = learned.and_then(|f| f.parse(raw)) {
        return DateRead::Day(day, learned);
    }
    let found: Vec<(DateFormat, String)> = DateFormat::all()
        .into_iter()
        .filter_map(|f| f.parse(raw).map(|d| (f, d)))
        .collect();
    let Some((_, first)) = found.first() else {
        return DateRead::Unclear;
    };
    if found.iter().any(|(_, d)| d != first) {
        return DateRead::Unclear;
    }
    let format = (found.len() == 1).then(|| found[0].0);
    DateRead::Day(first.clone(), format)
}

// ----- status -----

/// The status parts the page shows: the Played switch with its kind, and the three other switches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatusRead {
    pub played: bool,
    pub kind: Option<Status>,
    pub playing: bool,
    pub backlog: bool,
    pub wishlist: bool,
}

impl StatusRead {
    pub fn status(self) -> Option<Status> {
        if self.played {
            return self.kind;
        }
        Some(if self.playing {
            Status::Playing
        } else if self.backlog {
            Status::Backlog
        } else if self.wishlist {
            Status::Wishlist
        } else {
            Status::None
        })
    }
}

pub fn status_word(status: Status) -> &'static str {
    Status::WORDS
        .iter()
        .find(|(_, s)| *s == status)
        .map(|(w, _)| *w)
        .unwrap_or("none")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusStep {
    PlayType(&'static str),
    Toggle(&'static str),
}

/// The clicks that turn the page's status into `target`, or why GameLobbies leaves it alone.
/// Completed, Shelved and Abandoned are chosen in Backloggd's status window and replace Playing.
/// Playing and Backlog never switch a finished status off: that is done on Backloggd.
pub fn status_steps(now: StatusRead, target: Status) -> Result<Vec<StatusStep>, &'static str> {
    let mut steps = Vec::new();
    match target {
        Status::Completed | Status::Shelved | Status::Abandoned => {
            if !(now.played && now.kind == Some(target)) {
                steps.push(StatusStep::PlayType(status_word(target)));
            }
            if now.playing {
                steps.push(StatusStep::Toggle("playing"));
            }
        }
        Status::Playing | Status::Backlog => {
            if now.played {
                return Err("Backloggd shows a finished status. Change it there.");
            }
            if target == Status::Playing && !now.playing {
                steps.push(StatusStep::Toggle("playing"));
            }
            if target == Status::Backlog {
                if now.playing {
                    steps.push(StatusStep::Toggle("playing"));
                }
                if !now.backlog {
                    steps.push(StatusStep::Toggle("backlog"));
                }
            }
        }
        _ => {
            return Err(
                "GameLobbies can send only Playing, Completed, Shelved, Abandoned or Backlog.",
            )
        }
    }
    Ok(steps)
}

/// Whether the page now shows exactly `target` the way `status_steps` leaves it.
pub fn status_reached(now: StatusRead, target: Status) -> bool {
    match target {
        Status::Completed | Status::Shelved | Status::Abandoned => {
            now.played && now.kind == Some(target) && !now.playing
        }
        Status::Playing => !now.played && now.playing,
        Status::Backlog => !now.played && !now.playing && now.backlog,
        _ => false,
    }
}

// ----- what the page shows -----

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FieldState {
    pub field: Field,
    pub known: bool,
    pub can_set: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
}

pub const NO_CONTROL: &str = "Backloggd's form has no usable control for this.";
pub const LOCKED: &str = "Backloggd shows this control as locked.";
pub const UNCLEAR_DATE: &str = "Backloggd shows a date GameLobbies can't read for certain.";
pub const JOURNAL_TIME: &str = "Backloggd counts your journal days.";
pub const MANY_LOGS: &str = "This game has more than one log on Backloggd. Fill it in there.";
pub const NO_LOGS: &str = "Backloggd's list of logs could not be read.";
pub const TOO_LONG: &str = "Backloggd shows a review longer than GameLobbies can keep.";
pub const STATUS_UNSURE: &str = "Backloggd's status field doesn't match the status it shows.";
pub const NO_FORMAT: &str =
    "Backloggd hasn't shown how it writes dates yet. Fill in this date there once.";

/// Everything one look at the log editor says: the values it shows and which fields can be filled.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub values: Values,
    pub states: Vec<FieldState>,
    pub logs: Option<u32>,
    pub log_id: Option<String>,
    pub status: Option<StatusRead>,
    pub learned: Option<DateFormat>,
    pub platforms: Vec<u32>,
    pub platform_selected: Vec<u32>,
    pub sync_sessions: Option<bool>,
    pub tracking_open: bool,
    /// A date on the page contradicts the format learned before.
    pub forget_format: bool,
}

fn minutes(hours: &Option<FieldRead<String>>, mins: &Option<FieldRead<String>>) -> Option<i64> {
    let (h, m) = (hours.as_ref()?, mins.as_ref()?);
    plan::parse_minutes(&h.value, &m.value)
}

/// Reads what the page shows. `learned` is the date format learned before; the one returned is
/// the format now known, if any.
#[cfg(test)]
pub fn interpret(page: &PageFields, learned: Option<DateFormat>) -> Reading {
    interpret_with(page, learned, false)
}

/// As `interpret`; with `confirmed`, a given format was already confirmed by this page in this
/// visit and is used as it is.
pub fn interpret_with(page: &PageFields, learned: Option<DateFormat>, confirmed: bool) -> Reading {
    let mut values = Values::default();
    let mut states = Vec::new();
    let (learned, forget_format) = match learned {
        Some(format) if confirmed => (Some(format), false),
        _ => page_format(page, learned),
    };
    let logs = page.logs.as_ref().map(|l| l.count);
    let log_id = page.logs.as_ref().and_then(|l| match l.ids.as_slice() {
        [one] if !one.is_empty() && (l.current.is_empty() || l.current == *one) => {
            Some(one.clone())
        }
        _ => None,
    });
    let all_blocked = match logs {
        None => Some(NO_LOGS),
        Some(n) if n > 1 => Some(MANY_LOGS),
        Some(1) if log_id.is_none() => Some(NO_LOGS),
        _ => None,
    };
    let mut state = |field: Field, known: bool, problem: Option<&'static str>| {
        let reason = all_blocked.or(problem);
        states.push(FieldState {
            field,
            known,
            can_set: reason.is_none(),
            reason,
        });
    };

    let status = page.status.as_ref().and_then(|s| {
        let kind = if s.word.is_empty() {
            None
        } else {
            plan::Status::of_word(&s.word)
        };
        let follows = status_input_agrees(s);
        (follows && (kind.is_some() || !s.played)).then_some(StatusRead {
            played: s.played,
            kind,
            playing: s.playing,
            backlog: s.backlog,
            wishlist: s.wishlist,
        })
    });
    let status_value = status.and_then(StatusRead::status);
    values.status = status_value.map(|s| status_word(s).to_string());
    let selector = page.status.as_ref().is_some_and(|s| s.selector);
    let unsure = page
        .status
        .as_ref()
        .is_some_and(|s| !status_input_agrees(s));
    let status_problem = if unsure {
        Some(STATUS_UNSURE)
    } else if status_value.is_none() || !selector {
        Some(NO_CONTROL)
    } else {
        None
    };
    state(Field::Status, status_value.is_some(), status_problem);

    match &page.rating {
        Some(r) if r.value <= 10 => {
            values.rating = Some(r.value);
            state(Field::Rating, true, r.locked.then_some(LOCKED));
        }
        _ => state(Field::Rating, false, Some(NO_CONTROL)),
    }

    for (field, raw) in [
        (Field::StartedOn, &page.started_on),
        (Field::FinishedOn, &page.finished_on),
    ] {
        let Some(raw) = raw else {
            state(field, false, Some(NO_CONTROL));
            continue;
        };
        let day = match (raw.value.trim(), learned) {
            ("", _) => Some(String::new()),
            (text, Some(format)) => format.parse(text),
            (text, None) => match read_date(text, None) {
                DateRead::Day(day, _) => Some(day),
                _ => None,
            },
        };
        let problem = if day.is_none() {
            Some(UNCLEAR_DATE)
        } else if raw.locked {
            Some(LOCKED)
        } else {
            None
        };
        let known = day.is_some();
        match field {
            Field::StartedOn => values.started_on = day,
            _ => values.finished_on = day,
        }
        state(field, known, problem);
    }

    let (platforms, platform_selected) = match &page.platform {
        Some(p) => (p.options.clone(), p.selected.clone()),
        None => (Vec::new(), Vec::new()),
    };
    match &page.platform {
        Some(p) if !p.other && p.selected.len() <= 1 => {
            values.platform = Some(p.selected.first().copied().unwrap_or(0));
            state(Field::Platform, true, p.locked.then_some(LOCKED));
        }
        Some(_) => state(Field::Platform, false, Some(NO_CONTROL)),
        None => state(Field::Platform, false, Some(NO_CONTROL)),
    }

    match &page.mastered {
        Some(m) => {
            values.mastered = Some(m.on);
            state(Field::Mastered, true, m.locked.then_some(LOCKED));
        }
        None => state(Field::Mastered, false, Some(NO_CONTROL)),
    }

    let sync = page.sync_sessions.as_ref().map(|b| b.on);
    let tracking = page.tracking.is_some();
    let played = minutes(&page.played_hours, &page.played_minutes);
    values.time_played = played;
    let locked = |a: &Option<FieldRead<String>>, b: &Option<FieldRead<String>>| {
        a.as_ref().is_some_and(|x| x.locked) || b.as_ref().is_some_and(|x| x.locked)
    };
    let played_problem = if played.is_none() || !tracking {
        Some(NO_CONTROL)
    } else if sync != Some(false) {
        Some(if sync == Some(true) {
            JOURNAL_TIME
        } else {
            NO_CONTROL
        })
    } else if locked(&page.played_hours, &page.played_minutes) {
        Some(LOCKED)
    } else {
        None
    };
    state(Field::TimePlayed, played.is_some(), played_problem);
    let finished = minutes(&page.finished_hours, &page.finished_minutes);
    values.time_to_finish = finished;
    let finished_problem = if finished.is_none() || !tracking {
        Some(NO_CONTROL)
    } else if locked(&page.finished_hours, &page.finished_minutes) {
        Some(LOCKED)
    } else {
        None
    };
    state(Field::TimeToFinish, finished.is_some(), finished_problem);

    match (&page.review, &page.spoilers) {
        (Some(r), Some(s)) if !r.cut && r.value.chars().count() <= MAX_REVIEW_CHARS => {
            values.review = Some(ReviewValue {
                text: review_text(&r.value),
                spoilers: s.on,
            });
            state(
                Field::Review,
                true,
                (r.locked || s.locked).then_some(LOCKED),
            );
        }
        (Some(_), Some(_)) => state(Field::Review, false, Some(TOO_LONG)),
        _ => state(Field::Review, false, Some(NO_CONTROL)),
    }

    Reading {
        values,
        states,
        logs,
        log_id,
        status,
        learned,
        platforms,
        platform_selected,
        sync_sessions: sync,
        tracking_open: page.tracking.as_ref().is_some_and(|t| t.open),
        forget_format,
    }
}

impl Reading {
    pub fn state(&self, field: Field) -> Option<&FieldState> {
        self.states.iter().find(|s| s.field == field)
    }
}

// ----- results -----

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum FieldOutcome {
    /// Backloggd shows the new value after a reload.
    Sent,
    /// Backloggd already showed this value; nothing was changed.
    Same,
    /// Left alone and never touched, with a reason.
    Skipped,
    /// Touched, but Backloggd still showed the old value, or could not be read again.
    NotConfirmed,
    /// Never touched, because the send stopped first.
    NotSent,
    /// Touched, and Backloggd shows another value than the old and the new one (in `seen`).
    Check,
    /// Not ticked, but Backloggd changed it by itself while the send ran (the new value in `seen`).
    ByItself,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FieldResult {
    pub field: Field,
    pub outcome: FieldOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// What Backloggd shows for this field, for `check` and `byItself`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<Values>,
}

pub const CHANGED_THERE: &str = "It changed on Backloggd after the window was opened.";
pub const NOT_SHOWN: &str = "Backloggd has another value that the window did not show.";
pub const NOT_TAKEN: &str = "Backloggd did not take the new value.";
pub const NOT_AMONG: &str = "Backloggd doesn't offer this platform for the game.";

/// What to do with one ticked field, given what the user was shown and what the page shows now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    Same,
    Fill,
    Skip(&'static str),
}

pub fn decide(field: Field, target: &Value, shown: Option<&Value>, now: &Reading) -> Decision {
    let state = now.state(field);
    let Some(state) = state.filter(|s| s.known) else {
        return Decision::Skip(state.and_then(|s| s.reason).unwrap_or(NO_CONTROL));
    };
    let Some(current) = now.values.get(field) else {
        return Decision::Skip(NO_CONTROL);
    };
    let same = match (&current, target) {
        (Value::Review(a), Value::Review(b)) => {
            a.text == review_text(&b.text) && a.spoilers == b.spoilers
        }
        _ => current == *target,
    };
    if same {
        return Decision::Same;
    }
    if let Some(reason) = state.reason.filter(|_| !state.can_set) {
        return Decision::Skip(reason);
    }
    // A ticked status may replace Playing, Backlog or no status whatever the window showed: the read
    // at sending decides. A finished status is replaced only if the user was shown it.
    let open_status = field == Field::Status
        && matches!(&current, Value::Word(w) if OPEN_STATUSES.contains(&w.as_str()));
    match shown {
        _ if open_status => {}
        Some(shown) if *shown != current => return Decision::Skip(CHANGED_THERE),
        None if !is_empty(&current) => return Decision::Skip(NOT_SHOWN),
        _ => {}
    }
    if let (Field::StartedOn | Field::FinishedOn, Value::Day(day)) = (field, target) {
        if now.learned.is_none() && !unambiguous_day(day) {
            return Decision::Skip(NO_FORMAT);
        }
    }
    if let (Field::Platform, Value::Number(id)) = (field, target) {
        if !now.platforms.iter().any(|p| i64::from(*p) == *id) {
            return Decision::Skip(NOT_AMONG);
        }
    }
    if let (Field::Status, Value::Word(word), Some(read)) = (field, target, now.status) {
        match ours(word).map(|s| status_steps(read, s)) {
            Some(Ok(_)) => {}
            Some(Err(reason)) => return Decision::Skip(reason),
            None => return Decision::Skip(NO_CONTROL),
        }
    }
    Decision::Fill
}

/// Whether Backloggd's hidden `#status` field agrees with the status its controls show. It holds
/// the plain word: a finished status's word, or `playing`. Its value for Backlog, Wishlist or no
/// status is not known, so there an empty or unknown value is neither proof nor a contradiction.
pub fn status_input_agrees(s: &crate::backloggd::script::StatusParts) -> bool {
    let input = s.input.trim().to_ascii_lowercase();
    if s.played {
        return input == s.word.to_ascii_lowercase();
    }
    if FINISHED_WORDS.contains(&input.as_str()) {
        return false;
    }
    if input == "playing" {
        return s.playing;
    }
    true
}

const FINISHED_WORDS: [&str; 5] = ["played", "completed", "retired", "shelved", "abandoned"];
/// Statuses a ticked status may replace even when the window didn't show them.
pub const OPEN_STATUSES: [&str; 3] = ["none", "playing", "backlog"];

/// Whether every field the send didn't touch still shows what it showed before.
pub fn untouched_changed(before: &Values, after: &Values, touched: &[Field]) -> Vec<Field> {
    Field::ALL
        .into_iter()
        .filter(|f| !touched.contains(f) && before.get(*f) != after.get(*f))
        .collect()
}

/// The platform of a game for Backloggd, only when it is certain: a game whose every way to start
/// it is a PC store on this Windows PC is Windows PC. Emulated, console, phone, streaming and custom
/// games are not guessed.
pub fn platform_of(stores: &[(String, bool)]) -> Option<u32> {
    const PC: [&str; 17] = [
        "Steam",
        "Epic Games",
        "GOG",
        "EA app",
        "Battle.net",
        "Ubisoft",
        "itch.io",
        "Amazon Games",
        "Humble",
        "Rockstar Games",
        "Riot Games",
        "HoYoPlay",
        "Wargaming",
        "IndieGala",
        "Legacy Games",
        "Big Fish Games",
        "Game Jolt",
    ];
    (!stores.is_empty()
        && stores
            .iter()
            .all(|(store, emulated)| !emulated && PC.contains(&store.as_str())))
    .then_some(WINDOWS_PC)
}

#[cfg(test)]
#[path = "fields.tests.rs"]
mod tests;
