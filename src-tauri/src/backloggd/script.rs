//! The page script ([`PAGE_JS`]) and its results. The script runs in Backloggd's page, which
//! can change anything it sees, so every result is untrusted input: size-capped, parsed into
//! fixed shapes with no unknown fields, and range-checked here before anything uses it.

use super::plan::{self, Consent, PageFacts, StartBox, StatusControls};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use std::collections::BTreeMap;

pub const PAGE_JS: &str = include_str!("page.js");
/// Results larger than this are refused unread.
pub const MAX_RESULT_BYTES: usize = 64 * 1024;

/// The operations of the page script.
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
            Self::Structure => "structure",
        }
    }
}

/// The script for one operation: the file applied to JSON-encoded arguments only.
pub fn build(op: Op, arg: &serde_json::Value) -> String {
    let op = serde_json::to_string(op.name()).expect("a string encodes");
    let arg = serde_json::to_string(arg).expect("a JSON value encodes");
    format!("({})({op},{arg})", PAGE_JS.trim_end())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptError {
    /// Too large, not JSON, not the expected shape, or out of range.
    Invalid(&'static str),
    /// The script itself reported an error.
    Failed,
}

/// Parses a result into `T`: at most [`MAX_RESULT_BYTES`], a JSON object, not the script's
/// own error report.
pub fn parse<T: DeserializeOwned>(json: &str) -> Result<T, ScriptError> {
    if json.len() > MAX_RESULT_BYTES {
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

/// The facts of a probe, plus the page's visibility and load state (for the log).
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

/// Where to click an element: its centre, in CSS pixels of the viewport.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// Why an element can't be clicked, for the log: `missing`, `hidden`, `outside` the window, or
/// `covered` with the structure (tag, id, classes; never text) of what lies on top.
pub fn rect_reason(json: &str) -> Result<Option<String>, ScriptError> {
    let r: RawRect = parse(json)?;
    if r.found {
        return Ok(None);
    }
    let why = match r.why.as_deref() {
        Some("missing") => "missing",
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

/// `None` when the element is not there. A point outside the viewport, a non-finite number
/// or an empty element is refused.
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
    /// Slugs of the base game the page links to (editions, merged games).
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
    /// All of the editor's own status switches were found.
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
    /// The editor's contents are there, not only its frame.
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
    /// The days of the month shown that have an entry.
    pub entry_days: Vec<String>,
    pub ready: bool,
    /// `YYYY-MM` of the month shown, when it can be told.
    pub month: Option<String>,
    /// Some day of the month shown has an entry.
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
    /// The day's time in minutes; `None` when the fields hold something else than digits.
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

/// The editor's controls as log lines (`tag#id.class.class [attr attr]`): structure only.
pub fn structure(json: &str) -> Result<Vec<String>, ScriptError> {
    let s: RawStructure = parse(json)?;
    if s.items.len() > 60 {
        return Err(ScriptError::Invalid("too many controls"));
    }
    // What could later prove that a log exists: yes/no only.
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

fn yes(value: bool) -> &'static str {
    if value {
        "yes"
    } else {
        "no"
    }
}
