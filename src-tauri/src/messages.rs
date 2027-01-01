// Text that Rust itself shows (native dialogs, the tray menu, shared text) in the language of the settings.
//
// The screens translate the messages Rust returns in `src/shared/messages.ts`. Both use the same tables,
// `src/shared/locales/messages/<language>.json`: the key is the English template with each value as {1}, {2}…
// in order, the value is the translation. English is always the fallback, so a missing entry only shows English.
// `{{` and `}}` in a template are single braces, as in `format!`.

use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    En,
    Ar,
    Es,
    Fr,
}

static CURRENT: RwLock<Language> = RwLock::new(Language::En);

const ISOLATE_START: char = '\u{2068}';
const ISOLATE_END: char = '\u{2069}';
/// A longer text is shown as it is.
const MAX_TEXT: usize = 8000;
const MAX_DEPTH: usize = 3;
/// A template must hold this many letters or marks of its own, so it can't swallow unrelated texts.
const MIN_LITERAL: usize = 6;

struct Template {
    pieces: Vec<String>,
    literal: usize,
    translation: String,
}

struct Table {
    all: HashMap<String, String>,
    exact: HashMap<String, String>,
    templates: Vec<Template>,
}

/// Remembers the language of a settings value (`system`, `en`, `ar`, `es` or `fr`).
pub fn set_language_setting(setting: &str) {
    let language = resolve(setting);
    if let Ok(mut current) = CURRENT.write() {
        *current = language;
    }
}

pub fn language() -> Language {
    CURRENT.read().map_or(Language::En, |language| *language)
}

/// The language a setting stands for. `system` is the first known language Windows prefers, as on the screens.
fn resolve(setting: &str) -> Language {
    match setting {
        "system" => system_language(),
        other => from_tag(other).unwrap_or(Language::En),
    }
}

fn from_tag(tag: &str) -> Option<Language> {
    let base = tag.split(['-', '_']).next()?.to_ascii_lowercase();
    match base.as_str() {
        "en" => Some(Language::En),
        "ar" => Some(Language::Ar),
        "es" => Some(Language::Es),
        "fr" => Some(Language::Fr),
        _ => None,
    }
}

#[cfg(windows)]
fn system_language() -> Language {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ};
    use winreg::RegKey;
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let preferred: Vec<String> = hkcu
        .open_subkey_with_flags("Control Panel\\International\\User Profile", KEY_READ)
        .and_then(|key| key.get_value::<Vec<String>, _>("Languages"))
        .unwrap_or_default();
    if let Some(found) = preferred.iter().find_map(|tag| from_tag(tag)) {
        return found;
    }
    hkcu.open_subkey_with_flags("Control Panel\\International", KEY_READ)
        .and_then(|key| key.get_value::<String, _>("LocaleName"))
        .ok()
        .and_then(|tag| from_tag(&tag))
        .unwrap_or(Language::En)
}

#[cfg(not(windows))]
fn system_language() -> Language {
    Language::En
}

fn table(language: Language) -> Option<&'static Table> {
    static ES: OnceLock<Table> = OnceLock::new();
    static FR: OnceLock<Table> = OnceLock::new();
    static AR: OnceLock<Table> = OnceLock::new();
    match language {
        Language::En => None,
        Language::Es => Some(
            ES.get_or_init(|| compile(include_str!("../../src/shared/locales/messages/es.json"))),
        ),
        Language::Fr => Some(
            FR.get_or_init(|| compile(include_str!("../../src/shared/locales/messages/fr.json"))),
        ),
        Language::Ar => Some(
            AR.get_or_init(|| compile(include_str!("../../src/shared/locales/messages/ar.json"))),
        ),
    }
}

/// Splits a key at its {N} values: the literal pieces between them.
fn pieces_of(key: &str) -> Vec<String> {
    let mut pieces = vec![String::new()];
    let mut rest = key;
    while let Some(start) = rest.find('{') {
        match rest[start + 1..].find('}') {
            Some(close)
                if close > 0
                    && rest[start + 1..start + 1 + close]
                        .bytes()
                        .all(|b| b.is_ascii_digit()) =>
            {
                pieces.last_mut().unwrap().push_str(&rest[..start]);
                pieces.push(String::new());
                rest = &rest[start + close + 2..];
            }
            _ => {
                pieces.last_mut().unwrap().push_str(&rest[..=start]);
                rest = &rest[start + 1..];
            }
        }
    }
    pieces.last_mut().unwrap().push_str(rest);
    pieces
}

fn compile(json: &str) -> Table {
    let all: HashMap<String, String> = serde_json::from_str(json).unwrap_or_default();
    let mut exact = HashMap::new();
    let mut templates = Vec::new();
    for (key, translation) in &all {
        let pieces = pieces_of(key);
        if pieces.len() < 2 {
            exact.insert(key.clone(), translation.clone());
            continue;
        }
        // two values side by side can't be told apart, and a template of mostly values is too greedy
        if pieces[1..pieces.len() - 1]
            .iter()
            .any(|piece| piece.is_empty())
        {
            continue;
        }
        let literal = pieces
            .concat()
            .chars()
            .filter(|c| !c.is_whitespace())
            .count();
        if literal < MIN_LITERAL {
            continue;
        }
        templates.push(Template {
            pieces,
            literal,
            translation: translation.clone(),
        });
    }
    templates.sort_by(|a, b| {
        b.literal
            .cmp(&a.literal)
            .then_with(|| b.pieces.concat().len().cmp(&a.pieces.concat().len()))
            .then_with(|| a.pieces.cmp(&b.pieces))
    });
    Table {
        all,
        exact,
        templates,
    }
}

/// The values of a text with the shape of a template. Scans forward only, so it is never slow.
fn capture<'a>(text: &'a str, pieces: &[String]) -> Option<Vec<&'a str>> {
    let first = pieces.first()?;
    let last = pieces.last()?;
    if text.len() < first.len() + last.len()
        || !text.starts_with(first.as_str())
        || !text.ends_with(last.as_str())
    {
        return None;
    }
    let end = text.len() - last.len();
    let mut values = Vec::new();
    let mut at = first.len();
    for piece in &pieces[1..pieces.len() - 1] {
        let found = at + text.get(at..end)?.find(piece.as_str())?;
        values.push(&text[at..found]);
        at = found + piece.len();
    }
    values.push(text.get(at..end)?);
    Some(values)
}

fn isolate(value: &str, language: Language) -> String {
    if language == Language::Ar && !value.is_empty() {
        format!("{ISOLATE_START}{value}{ISOLATE_END}")
    } else {
        value.to_string()
    }
}

/// Fills the {N} values of a template. A value that is missing leaves its mark as it is.
fn fill(template: &str, values: &[String]) -> String {
    let mut out = String::with_capacity(template.len() + 32);
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let number = after
            .find('}')
            .filter(|close| *close > 0 && after[..*close].bytes().all(|b| b.is_ascii_digit()));
        match number.and_then(|close| after[..close].parse::<usize>().ok().map(|n| (n, close))) {
            Some((n, close)) if n >= 1 && n <= values.len() => {
                out.push_str(&values[n - 1]);
                rest = &after[close + 1..];
            }
            _ => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// `{{` and `}}` of a template are single braces, as in `format!`.
fn unescape(template: &str) -> String {
    template.replace("{{", "{").replace("}}", "}")
}

/// A message with its values, in the language of the settings. The template is the English text with each value
/// written as {1}, {2}… in order; without a translation it is the English text.
pub fn tr(template: &str, values: &[&str]) -> String {
    tr_in(language(), template, values)
}

fn tr_in(language: Language, template: &str, values: &[&str]) -> String {
    let key = unescape(template);
    let found = table(language).and_then(|table| table.all.get(&key));
    let text = found.map_or(key.as_str(), String::as_str);
    let values: Vec<String> = values
        .iter()
        .map(|value| isolate(value, language))
        .collect();
    fill(text, &values)
}

/// A single word or sentence without values.
pub fn word(template: &str) -> String {
    tr(template, &[])
}

/// A text made by the code (several messages joined, or with values already in it) in the language of the settings.
/// The text is matched as a whole; a text without a translation stays as it is.
pub fn translate(text: &str) -> String {
    translate_in(language(), text)
}

fn translate_in(language: Language, text: &str) -> String {
    match table(language) {
        Some(table) => translate_with(table, language, text, 0),
        None => text.to_string(),
    }
}

fn translate_with(table: &Table, language: Language, text: &str, depth: usize) -> String {
    if text.is_empty() || text.len() > MAX_TEXT {
        return text.to_string();
    }
    if let Some(whole) = table.exact.get(text) {
        return whole.clone();
    }
    for template in &table.templates {
        if let Some(values) = capture(text, &template.pieces) {
            let shown: Vec<String> = values
                .iter()
                .map(|value| {
                    let value = if depth < MAX_DEPTH {
                        translate_with(table, language, value, depth + 1)
                    } else {
                        value.to_string()
                    };
                    isolate(&value, language)
                })
                .collect();
            return fill(&template.translation, &shown);
        }
    }
    if depth < MAX_DEPTH {
        return by_pieces(table, language, text, depth);
    }
    text.to_string()
}

/// Several messages joined by the code: lines, or sentences one after the other.
fn by_pieces(table: &Table, language: Language, text: &str, depth: usize) -> String {
    let parts = split_messages(text);
    if parts.len() < 3 {
        return text.to_string();
    }
    let mut changed = false;
    let mut out = String::with_capacity(text.len() + 32);
    for (index, part) in parts.iter().enumerate() {
        if index % 2 == 1 || part.trim().is_empty() {
            out.push_str(part);
            continue;
        }
        let next = translate_with(table, language, part, depth + 1);
        changed |= next != *part;
        out.push_str(&next);
    }
    if changed {
        out
    } else {
        text.to_string()
    }
}

/// The texts and the separators between them, alternating (text, separator, text, …).
fn split_messages(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut parts = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        let separator_end = if bytes[i] == b'\n' {
            Some(i + 1)
        } else if bytes[i] == b'\r' && bytes.get(i + 1) == Some(&b'\n') {
            Some(i + 2)
        } else if bytes[i] == b' ' && i > 0 && matches!(bytes[i - 1], b'.' | b'!' | b'?') {
            let mut end = i;
            while bytes.get(end) == Some(&b' ') {
                end += 1;
            }
            bytes
                .get(end)
                .filter(|b| b.is_ascii_uppercase() || **b == b'{')
                .map(|_| end)
        } else {
            None
        };
        match separator_end {
            Some(end) => {
                parts.push(&text[start..i]);
                parts.push(&text[i..end]);
                start = end;
                i = end;
            }
            None => i += 1,
        }
    }
    parts.push(&text[start..]);
    parts
}

#[cfg(test)]
#[path = "messages.tests.rs"]
mod tests;
