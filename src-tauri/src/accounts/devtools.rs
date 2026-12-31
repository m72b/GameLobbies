// Logs why a store sign-in page fails, from WebView2 DevTools protocol events.
// Never log what a page says or what the user typed: `Network.requestWillBeSent` is not subscribed,
// `Network.enable` uses `maxPostDataSize: 0`, only classes, hosts and paths are logged (no query,
// fragment, cookie or form value), and the `Runtime` domain stays off (bot checks look for it).

use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

pub const MAX_LINES: usize = 150;

pub const EVENTS: [&str; 3] = [
    "Log.entryAdded",
    "Network.responseReceived",
    "Network.loadingFailed",
];

pub const NETWORK_ENABLE: &str =
    r#"{"maxPostDataSize":0,"maxTotalBufferSize":0,"maxResourceBufferSize":0}"#;

pub const DOMAINS: [(&str, &str); 2] = [("Log.enable", "{}"), ("Network.enable", NETWORK_ENABLE)];

pub fn place(raw: &str) -> String {
    match url::Url::parse(raw) {
        Ok(url) if url.host_str().is_some() => {
            let mut out = format!("{}{}", url.host_str().unwrap_or_default(), url.path());
            out.truncate(120);
            out
        }
        Ok(url) => format!("{}:", url.scheme()),
        Err(_) => "?".into(),
    }
}

static ERROR_CLASS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(Uncaught )?(\(in promise\) )?([A-Z][A-Za-z]{0,40}(Error|Exception))\b")
        .expect("valid regex")
});
static NET_ERROR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"net::ERR_[A-Z_]{1,60}").expect("valid regex"));
static STATUS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^Failed to load resource: the server responded with a status of (\d{3})")
        .expect("valid regex")
});
static REFUSED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^Refused to (load|connect|execute|frame|apply|evaluate|create|run)\b")
        .expect("valid regex")
});

pub fn safe_text(raw: &str) -> String {
    let first = raw.lines().next().unwrap_or_default().trim();
    if let Some(c) = ERROR_CLASS.captures(first) {
        return format!(
            "{}{}{}",
            c.get(1).map_or("", |m| m.as_str()),
            c.get(2).map_or("", |m| m.as_str()),
            &c[3]
        );
    }
    if let Some(c) = STATUS.captures(first) {
        return format!("Failed to load resource (HTTP {})", &c[1]);
    }
    if let Some(m) = NET_ERROR.find(first) {
        return m.as_str().to_string();
    }
    if let Some(c) = REFUSED.captures(first) {
        let csp = if first.contains("Content Security Policy") {
            " (Content Security Policy)"
        } else {
            ""
        };
        return format!("Refused to {}{csp}", &c[1]);
    }
    "(message hidden)".into()
}

fn token(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-' || *c == ':')
        .take(60)
        .collect()
}

#[derive(Default, Debug)]
pub struct PageLog {
    lines: usize,
}

impl PageLog {
    pub fn line(&mut self, event: &str, json: &str) -> Option<String> {
        if self.lines >= MAX_LINES || !EVENTS.contains(&event) {
            return None;
        }
        let v: Value = serde_json::from_str(json).ok()?;
        let s = |p: &str| v.pointer(p).and_then(Value::as_str);
        let out = match event {
            "Log.entryAdded" if s("/entry/level") == Some("error") => {
                let at = s("/entry/url").map(place).unwrap_or_default();
                Some(format!(
                    "console error [{}]: {} ({at})",
                    token(s("/entry/source").unwrap_or("?")),
                    safe_text(s("/entry/text").unwrap_or(""))
                ))
            }
            "Network.responseReceived" => {
                let status = v.pointer("/response/status").and_then(Value::as_f64)? as i64;
                (status >= 400).then(|| {
                    let at = s("/response/url").map(place).unwrap_or_default();
                    format!(
                        "HTTP {status} for {} ({at})",
                        token(s("/type").unwrap_or("request"))
                    )
                })
            }
            "Network.loadingFailed" => {
                let blocked = s("/blockedReason")
                    .map(|r| format!(", blocked: {}", token(r)))
                    .unwrap_or_default();
                let canceled = if v.pointer("/canceled").and_then(Value::as_bool) == Some(true) {
                    ", canceled"
                } else {
                    ""
                };
                Some(format!(
                    "request failed: {} for {}{blocked}{canceled}",
                    safe_text(s("/errorText").unwrap_or("?")),
                    token(s("/type").unwrap_or("request"))
                ))
            }
            _ => None,
        };
        if out.is_some() {
            self.lines += 1;
        }
        out
    }
}

#[cfg(test)]
#[path = "devtools.tests.rs"]
mod tests;
