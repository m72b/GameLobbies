// The page script ([`PAGE_JS`]) and its results. The script runs in Backloggd's page, which
// can change anything it sees, so every result is untrusted input: size-capped, parsed into
// fixed shapes with no unknown fields, and range-checked here before anything uses it.

use super::plan::{self, Consent, PageFacts, StartBox, StatusControls};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use std::collections::BTreeMap;

pub const PAGE_JS: &str = include_str!("page.js");
pub const MAX_RESULT_BYTES: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Probe,
    Rect,
    Game,
    Editor,
    Calendar,
    Watch,
    Dialog,
    Clear,
    Leave,
    Fields,
    Structure,
}

impl Op {
    pub fn name(self) -> &'static str {
        match self {
            Self::Probe => "probe",
            Self::Rect => "rect",
            Self::Game => "game",
            Self::Editor => "editor",
            Self::Calendar => "calendar",
            Self::Watch => "watch",
            Self::Dialog => "dialog",
            Self::Clear => "clear",
            Self::Leave => "leave",
            Self::Fields => "fields",
            Self::Structure => "structure",
        }
    }
}

/// The only names a click may go to. `page.js` finds each by its own exact selectors.
pub const TARGETS: [&str; 19] = [
    "consentDecline",
    "logButton",
    "journalTab",
    "jumpToday",
    "monthPrev",
    "day",
    "startLabel",
    "update",
    "save",
    "playing",
    "statusSelector",
    "playType",
    "toggle",
    "rating",
    "platformToggle",
    "platformOption",
    "mastered",
    "tracking",
    "spoilers",
];

/// The fields `Op::Clear` and `Op::Leave` may type into, besides the day dialog's hours and minutes.
pub const TYPED: [&str; 7] = [
    "startedOn",
    "finishedOn",
    "playedHours",
    "playedMinutes",
    "finishedHours",
    "finishedMinutes",
    "review",
];

/// The fields answer can hold a review, so it may be larger than the others.
pub const MAX_FIELDS_BYTES: usize = 256 * 1024;

pub fn build(op: Op, arg: &serde_json::Value) -> String {
    let op = serde_json::to_string(op.name()).expect("a string encodes");
    let arg = serde_json::to_string(arg).expect("a JSON value encodes");
    format!("({})({op},{arg})", PAGE_JS.trim_end())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptError {
    Invalid(&'static str),
    Failed,
}

pub fn parse<T: DeserializeOwned>(json: &str) -> Result<T, ScriptError> {
    parse_sized(json, MAX_RESULT_BYTES)
}

fn parse_sized<T: DeserializeOwned>(json: &str, max: usize) -> Result<T, ScriptError> {
    if json.len() > max {
        return Err(ScriptError::Invalid("too large"));
    }
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|_| ScriptError::Invalid("not JSON"))?;
    let object = value
        .as_object()
        .ok_or(ScriptError::Invalid("not an object"))?;
    if object.contains_key("error") {
        return Err(ScriptError::Failed);
    }
    serde_json::from_value(value).map_err(|_| ScriptError::Invalid("unexpected shape"))
}

fn short(raw: &str, max: usize) -> Result<(), ScriptError> {
    if raw.len() <= max && !raw.chars().any(char::is_control) {
        Ok(())
    } else {
        Err(ScriptError::Invalid("a text is too long"))
    }
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Probe {
    genuine: bool,
    consent: String,
    signed_in: bool,
    user: Option<String>,
    login: bool,
    path: String,
    visible: String,
    ready: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeResult {
    pub facts: PageFacts,
    pub visible: &'static str,
    pub complete: bool,
}

pub fn probe(json: &str) -> Result<ProbeResult, ScriptError> {
    let p: Probe = parse(json)?;
    let consent = match p.consent.as_str() {
        "none" => Consent::None,
        "decline" => Consent::Decline,
        "blocked" => Consent::Blocked,
        _ => return Err(ScriptError::Invalid("unknown consent state")),
    };
    short(&p.path, 200)?;
    if !p.path.starts_with('/') {
        return Err(ScriptError::Invalid("not a path"));
    }
    let user = match p.user {
        Some(u) if plan::valid_username(&u) => Some(u),
        Some(_) => return Err(ScriptError::Invalid("not a user name")),
        None => None,
    };
    let visible = match p.visible.as_str() {
        "visible" => "visible",
        "hidden" => "hidden",
        _ => "other",
    };
    Ok(ProbeResult {
        facts: PageFacts {
            genuine: p.genuine,
            consent,
            signed_in: p.signed_in && user.is_some(),
            user,
            login: p.login,
            path: p.path,
        },
        visible,
        complete: p.ready == "complete",
    })
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct RawRect {
    found: bool,
    x: Option<f64>,
    y: Option<f64>,
    w: Option<f64>,
    h: Option<f64>,
    vw: Option<f64>,
    vh: Option<f64>,
    why: Option<String>,
    by: Option<Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

pub fn rect_reason(json: &str) -> Result<Option<String>, ScriptError> {
    let r: RawRect = parse(json)?;
    if r.found {
        return Ok(None);
    }
    let why = match r.why.as_deref() {
        Some("missing") => "missing",
        Some("forbidden") => "a control GameLobbies never clicks",
        Some("hidden") => "hidden",
        Some("outside") => "outside the window",
        Some("covered") => "covered",
        _ => "not usable",
    };
    let by = r.by.unwrap_or_default();
    if by.len() > 6 || !by.iter().all(|t| token_ok(t)) {
        return Err(ScriptError::Invalid("not a structural description"));
    }
    let by: Vec<String> = by.into_iter().filter(|t| !t.is_empty()).collect();
    Ok(Some(if by.is_empty() {
        why.to_string()
    } else {
        format!("{why} by {}", by.join("."))
    }))
}

pub fn rect(json: &str) -> Result<Option<Point>, ScriptError> {
    let r: RawRect = parse(json)?;
    if !r.found {
        return Ok(None);
    }
    let bad = ScriptError::Invalid("not a usable position");
    let (Some(x), Some(y), Some(w), Some(h), Some(vw), Some(vh)) = (r.x, r.y, r.w, r.h, r.vw, r.vh)
    else {
        return Err(bad);
    };
    let all_finite = [x, y, w, h, vw, vh].iter().all(|v| v.is_finite());
    if !all_finite
        || w < 1.0
        || h < 1.0
        || !(1.0..=20_000.0).contains(&vw)
        || !(1.0..=20_000.0).contains(&vh)
        || !(0.0..vw).contains(&x)
        || !(0.0..vh).contains(&y)
    {
        return Err(bad);
    }
    Ok(Some(Point { x, y }))
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct RawGame {
    log_button: bool,
    base_links: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GamePage {
    pub log_button: bool,
    pub base_slugs: Vec<String>,
}

pub fn game(json: &str) -> Result<GamePage, ScriptError> {
    let g: RawGame = parse(json)?;
    if g.base_links.len() > 3 {
        return Err(ScriptError::Invalid("too many links"));
    }
    let mut base_slugs = Vec::new();
    for href in &g.base_links {
        let slug =
            plan::slug_from_base_link(href).ok_or(ScriptError::Invalid("not a game link"))?;
        if !base_slugs.contains(&slug) {
            base_slugs.push(slug);
        }
    }
    Ok(GamePage {
        log_button: g.log_button,
        base_slugs,
    })
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct RawStatus {
    known: bool,
    counts: BTreeMap<String, u32>,
    active: Vec<String>,
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct RawEditor {
    open: bool,
    filled: bool,
    started_on_empty: bool,
    status: RawStatus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Editor {
    pub open: bool,
    pub filled: bool,
    pub started_on_empty: bool,
    pub status: StatusControls,
}

fn status_word(word: &str) -> Result<(), ScriptError> {
    plan::Status::of_word(word)
        .map(|_| ())
        .ok_or(ScriptError::Invalid("not a status word"))
}

pub fn editor(json: &str) -> Result<Editor, ScriptError> {
    let e: RawEditor = parse(json)?;
    if e.status.counts.len() > plan::Status::WORDS.len() || e.status.active.len() > 20 {
        return Err(ScriptError::Invalid("too many status controls"));
    }
    for (word, n) in &e.status.counts {
        status_word(word)?;
        if *n > 50 {
            return Err(ScriptError::Invalid("too many status controls"));
        }
    }
    for word in &e.status.active {
        status_word(word)?;
        if e.status.counts.get(word).copied().unwrap_or(0) == 0 {
            return Err(ScriptError::Invalid(
                "an active control that was not counted",
            ));
        }
    }
    Ok(Editor {
        open: e.open,
        filled: e.open && e.filled,
        started_on_empty: e.started_on_empty,
        status: StatusControls {
            known: e.status.known,
            counts: e.status.counts,
            active: e.status.active,
        },
    })
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Calendar {
    pub entry_days: Vec<String>,
    pub ready: bool,
    pub month: Option<String>,
    pub any_entry: bool,
    pub target: bool,
    pub target_entry: bool,
    pub earlier_entry: bool,
}

pub fn calendar(json: &str) -> Result<Calendar, ScriptError> {
    let c: Calendar = parse(json)?;
    if c.target_entry && !c.target {
        return Err(ScriptError::Invalid("an entry on a day that is not shown"));
    }
    if ((c.target_entry || c.earlier_entry) && !c.any_entry)
        || c.any_entry == c.entry_days.is_empty()
        || c.entry_days.len() > 62
        || c.entry_days.iter().any(|d| plan::parse_day(d).is_none())
    {
        return Err(ScriptError::Invalid("entries that do not add up"));
    }
    if let Some(month) = &c.month {
        if plan::parse_day(&format!("{month}-01")).is_none() {
            return Err(ScriptError::Invalid("not a month"));
        }
    }
    Ok(c)
}

#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Watch {
    pub loads: u32,
    pub ok: bool,
}

pub fn watch(json: &str) -> Result<Watch, ScriptError> {
    parse(json)
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct RawDialog {
    open: bool,
    hours: String,
    minutes: String,
    start_present: bool,
    start_disabled: bool,
    start_checked: bool,
    loads: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dialog {
    pub open: bool,
    pub total: Option<i64>,
    pub start: StartBox,
    pub loads: u32,
}

pub fn dialog(json: &str) -> Result<Dialog, ScriptError> {
    let d: RawDialog = parse(json)?;
    short(&d.hours, 10)?;
    short(&d.minutes, 10)?;
    Ok(Dialog {
        open: d.open,
        total: plan::parse_minutes(&d.hours, &d.minutes),
        start: StartBox {
            present: d.start_present,
            disabled: d.start_disabled,
            checked: d.start_checked,
        },
        loads: d.loads,
    })
}

#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Cleared {
    pub ok: bool,
}

pub fn cleared(json: &str) -> Result<Cleared, ScriptError> {
    parse(json)
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct RawItem {
    tag: String,
    id: String,
    classes: Vec<String>,
    attrs: Vec<String>,
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct RawStructure {
    items: Vec<RawItem>,
    form: RawForm,
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct RawForm {
    method: bool,
    action_id: bool,
    remove: bool,
}

fn token_ok(raw: &str) -> bool {
    raw.len() <= 40
        && raw
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}

pub fn structure(json: &str) -> Result<Vec<String>, ScriptError> {
    let s: RawStructure = parse(json)?;
    if s.items.len() > 60 {
        return Err(ScriptError::Invalid("too many controls"));
    }
    let mut lines = vec![format!(
        "form: hidden _method input {}, action ends in an id {}, delete control {}",
        yes(s.form.method),
        yes(s.form.action_id),
        yes(s.form.remove)
    )];
    for item in s.items {
        let tokens_ok = token_ok(&item.tag)
            && !item.tag.is_empty()
            && token_ok(&item.id)
            && item.classes.len() <= 8
            && item.attrs.len() <= 12
            && item.classes.iter().chain(&item.attrs).all(|t| token_ok(t));
        if !tokens_ok {
            return Err(ScriptError::Invalid("not a structural description"));
        }
        let mut line = item.tag;
        if !item.id.is_empty() {
            line.push('#');
            line.push_str(&item.id);
        }
        for class in item.classes.iter().filter(|c| !c.is_empty()) {
            line.push('.');
            line.push_str(class);
        }
        let attrs: Vec<&str> = item
            .attrs
            .iter()
            .map(String::as_str)
            .filter(|a| !a.is_empty())
            .collect();
        if !attrs.is_empty() {
            line.push_str(&format!(" [{}]", attrs.join(" ")));
        }
        lines.push(line);
    }
    Ok(lines)
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FieldRead<T> {
    pub value: T,
    pub locked: bool,
    /// The page's text was longer than it reads, so alue is only its start.
    #[serde(default)]
    pub cut: bool,
}

#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BoxRead {
    pub on: bool,
    pub locked: bool,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LogsRead {
    pub count: u32,
    pub ids: Vec<String>,
    pub current: String,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct StatusParts {
    pub played: bool,
    pub playing: bool,
    pub backlog: bool,
    pub wishlist: bool,
    pub word: String,
    /// The hidden `#status` field, which should follow the label's word.
    #[serde(default)]
    pub input: String,
    pub selector: bool,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PlatformRead {
    pub options: Vec<u32>,
    pub selected: Vec<u32>,
    pub other: bool,
    pub multiple: bool,
    pub locked: bool,
    pub menu: bool,
}

#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TrackingRead {
    pub open: bool,
}

/// The log editor's fields as the page shows them. A field that is `None` has no single usable
/// control on the page.
#[derive(Deserialize, Debug, Clone, Default, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PageFields {
    pub open: bool,
    pub main: bool,
    #[serde(default)]
    pub logs: Option<LogsRead>,
    #[serde(default)]
    pub status: Option<StatusParts>,
    #[serde(default)]
    pub status_menu: bool,
    /// The start date picker's own description of its format (`data-date-format` or placeholder).
    #[serde(default)]
    pub date_hint: String,
    #[serde(default)]
    pub rating: Option<FieldRead<u8>>,
    #[serde(default)]
    pub started_on: Option<FieldRead<String>>,
    #[serde(default)]
    pub finished_on: Option<FieldRead<String>>,
    #[serde(default)]
    pub platform: Option<PlatformRead>,
    #[serde(default)]
    pub mastered: Option<BoxRead>,
    #[serde(default)]
    pub tracking: Option<TrackingRead>,
    #[serde(default)]
    pub played_hours: Option<FieldRead<String>>,
    #[serde(default)]
    pub played_minutes: Option<FieldRead<String>>,
    #[serde(default)]
    pub finished_hours: Option<FieldRead<String>>,
    #[serde(default)]
    pub finished_minutes: Option<FieldRead<String>>,
    #[serde(default)]
    pub sync_sessions: Option<BoxRead>,
    #[serde(default)]
    pub review: Option<FieldRead<String>>,
    #[serde(default)]
    pub spoilers: Option<BoxRead>,
}

fn digits(raw: &str, max: usize) -> bool {
    raw.len() <= max && raw.bytes().all(|c| c.is_ascii_digit())
}

pub fn fields(json: &str) -> Result<PageFields, ScriptError> {
    let mut f: PageFields = parse_sized(json, MAX_FIELDS_BYTES)?;
    if !f.open || !f.main {
        return Ok(PageFields {
            open: f.open,
            ..Default::default()
        });
    }
    if let Some(logs) = &f.logs {
        if logs.ids.len() > 20
            || logs.count > 500
            || !logs.ids.iter().all(|id| digits(id, 12))
            || !digits(&logs.current, 12)
        {
            return Err(ScriptError::Invalid("not a list of logs"));
        }
    }
    if let Some(s) = &f.status {
        if !s.word.is_empty() && plan::Status::of_word(&s.word).is_none() {
            return Err(ScriptError::Invalid("not a status word"));
        }
        short(&s.input, 21 * 4)?;
    }
    if f.rating.as_ref().is_some_and(|r| r.value > 10) {
        return Err(ScriptError::Invalid("not a rating"));
    }
    short(&f.date_hint, 21 * 4)?;
    for date in [&f.started_on, &f.finished_on].into_iter().flatten() {
        short(&date.value, 41 * 4)?;
    }
    for time in [
        &f.played_hours,
        &f.played_minutes,
        &f.finished_hours,
        &f.finished_minutes,
    ]
    .into_iter()
    .flatten()
    {
        short(&time.value, 11 * 4)?;
    }
    if let Some(p) = &f.platform {
        if p.options.len() > 400
            || p.selected.len() > 5
            || p.options
                .iter()
                .chain(&p.selected)
                .any(|id| *id == 0 || *id > 9_999_999)
        {
            return Err(ScriptError::Invalid("not a list of platforms"));
        }
    }
    if let Some(review) = &mut f.review {
        if review.value.chars().count() > crate::reviews::MAX_REVIEW_CHARS {
            return Err(ScriptError::Invalid("a text is too long"));
        }
        review.value = review
            .value
            .chars()
            .filter(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t'))
            .collect();
    }
    Ok(f)
}

fn yes(value: bool) -> &'static str {
    if value {
        "yes"
    } else {
        "no"
    }
}
