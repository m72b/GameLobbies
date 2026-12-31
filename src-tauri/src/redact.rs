// Defensive redaction for anything that leaves the app as text (log file, diagnostics report):
// credential-looking pairs, Steam API keys and SteamID64s, sign-in query values, cookie headers,
// JWTs, bearer tokens and long token-like strings; the user's profile folder becomes
// `%USERPROFILE%`. A second line of defence: no code path should format a secret into text.

use regex::{Captures, Regex};
use std::sync::OnceLock;

pub const PROFILE_PLACEHOLDER: &str = "%USERPROFILE%";
const REDACTED: &str = "[redacted]";

fn regex(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("valid redaction pattern"))
}

fn named_secret() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    regex(
        &CELL,
        r#"(?i)\b((?:[a-z0-9]+[_-])*(?:api[_-]?key|apikey|secret|token|password|passwd|authorization|credential|dpapi|signature|signing[_-]?key|private[_-]?key)[a-z0-9_-]*)(["']?\s*[=:]\s*["']?)(?:bearer\s+)?[^\s"',&;)}\]]+"#,
    )
}

fn query_key() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    regex(&CELL, r#"(?i)([?&;](?:key|steamid|y)=)[^\s&#"'<>]+"#)
}

fn query_signin() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    regex(
        &CELL,
        r#"(?i)([?&;#](?:code|authorization_code|gamekeys|openid\.[a-z0-9_.]+)=)[^\s&#"'<>]+"#,
    )
}

fn cookie_header() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    regex(&CELL, r"(?i)\b((?:set-)?cookie\s*:\s*)[^\r\n]+")
}

fn jwt() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    regex(
        &CELL,
        r"\beyJ[A-Za-z0-9_-]{4,}\.[A-Za-z0-9_-]{4,}(?:\.[A-Za-z0-9_-]*)?",
    )
}

fn steam_id64() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    regex(&CELL, r"\b7656119\d{10}\b")
}

fn bearer() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    regex(&CELL, r"(?i)\b(bearer|basic)\s+[A-Za-z0-9._~+/=-]{8,}")
}

fn long_hex() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    regex(&CELL, r"\b[0-9a-fA-F]{32,}\b")
}

fn long_token() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    regex(&CELL, r"[A-Za-z0-9_+=-]{24,}")
}

fn user_dir() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    regex(&CELL, r#"(?i)\b[a-z]:[\\/]+users[\\/]+[^\\/\s"'<>|:*?]+"#)
}

fn redact_paths(text: &str, profile: Option<&str>) -> String {
    let mut out = text.to_string();
    if let Some(profile) = profile.map(|p| p.trim_end_matches(['\\', '/'])) {
        if !profile.is_empty() {
            let pattern = profile
                .split(['\\', '/'])
                .map(regex::escape)
                .collect::<Vec<_>>()
                .join(r"[\\/]+");
            if let Ok(re) = Regex::new(&format!("(?i){pattern}")) {
                out = re.replace_all(&out, PROFILE_PLACEHOLDER).into_owned();
            }
        }
    }
    user_dir()
        .replace_all(&out, PROFILE_PLACEHOLDER)
        .into_owned()
}

pub fn redact_with(text: &str, profile: Option<&str>) -> String {
    let text =
        named_secret().replace_all(text, |c: &Captures| format!("{}{}{REDACTED}", &c[1], &c[2]));
    let text = cookie_header().replace_all(&text, |c: &Captures| format!("{}{REDACTED}", &c[1]));
    let text = query_key().replace_all(&text, |c: &Captures| format!("{}{REDACTED}", &c[1]));
    let text = query_signin().replace_all(&text, |c: &Captures| format!("{}{REDACTED}", &c[1]));
    let text = jwt().replace_all(&text, REDACTED);
    let text = steam_id64().replace_all(&text, REDACTED);
    let text = bearer().replace_all(&text, |c: &Captures| format!("{} {REDACTED}", &c[1]));
    let text = long_hex().replace_all(&text, REDACTED);
    let text = long_token().replace_all(&text, |c: &Captures| {
        let run = &c[0];
        let has_digit = run.bytes().any(|b| b.is_ascii_digit());
        let has_letter = run.bytes().any(|b| b.is_ascii_alphabetic());
        if has_digit && has_letter {
            REDACTED.to_string()
        } else {
            run.to_string()
        }
    });
    redact_paths(&text, profile)
}

pub fn redact(text: &str) -> String {
    redact_with(text, std::env::var("USERPROFILE").ok().as_deref())
}

#[cfg(test)]
#[path = "redact.tests.rs"]
mod tests;
