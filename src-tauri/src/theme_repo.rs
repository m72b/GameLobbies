// The theme repository: an HTTPS index of themes that can be browsed and applied. An index is data
// only. Theme files are fetched by name from the index's own folder and go through the same token
// validation as any remote theme; nothing from them is run or used as CSS or HTML.

use crate::theme::{fetch_text, parse_theme, MAX_THEME_BYTES};
use crate::types::ThemeTokens;
use crate::validation::{display_text, is_https_url};
use anyhow::{anyhow, bail, Result};
use futures_util::stream::{self, StreamExt};
use regex::Regex;
use serde::Serialize;
use serde_json::Value;
use std::sync::LazyLock;
use url::{Host, Url};

pub const DEFAULT_INDEX_URL: &str =
    "https://raw.githubusercontent.com/m72b/GameLobbies/main/themes/index.json";
const MAX_INDEX_BYTES: usize = 64 * 1024;
const MAX_ENTRIES: usize = 40;
const FETCH_AT_ONCE: usize = 6;
const SUPPORTED_VERSION: i64 = 1;

static FILE_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^[a-z0-9][a-z0-9._-]{0,63}\.(json|css)$").unwrap());

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub author: String,
    pub description: String,
    pub file: String,
    pub url: Url,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RepoTheme {
    pub name: String,
    pub author: String,
    pub description: String,
    pub file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<ThemeTokens>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Repo {
    pub url: String,
    pub themes: Vec<RepoTheme>,
}

/// The index URL must be HTTPS on a public-looking DNS name on port 443: no address literals,
/// no single-label or local names, and no credentials.
pub fn index_url(raw: &str) -> Result<Url> {
    let raw = raw.trim();
    if raw.chars().count() > 2_048 || !is_https_url(raw) {
        bail!("The theme index must be an HTTPS address without a sign-in.");
    }
    let url = Url::parse(raw)?;
    let Some(Host::Domain(host)) = url.host() else {
        bail!("The theme index must use a website name, not an IP address.");
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let local = !host.contains('.')
        || ["localhost", "local", "internal", "lan", "home", "corp"]
            .iter()
            .any(|suffix| host == *suffix || host.ends_with(&format!(".{suffix}")));
    if local {
        bail!("The theme index must be on a public website.");
    }
    if url.port().is_some_and(|port| port != 443) {
        bail!("The theme index must use the standard HTTPS port.");
    }
    if url.query().is_some() || url.fragment().is_some() {
        bail!("The theme index address cannot have a query or a fragment.");
    }
    Ok(url)
}

/// A theme file is a plain file name in the folder of the index.
pub fn entry_url(index: &Url, file: &str) -> Result<Url> {
    if !FILE_NAME.is_match(file) || file.contains("..") {
        bail!("\"{file}\" is not a valid theme file name.");
    }
    let folder = match index.path().rfind('/') {
        Some(end) => &index.path()[..=end],
        None => "/",
    };
    let url = index.join(file)?;
    if url.scheme() != index.scheme()
        || url.host() != index.host()
        || url.port_or_known_default() != index.port_or_known_default()
        || url.path() != format!("{folder}{file}")
        || url.query().is_some()
        || url.fragment().is_some()
    {
        bail!("\"{file}\" is not in the theme index's folder.");
    }
    Ok(url)
}

pub fn parse_index(index: &Url, body: &str) -> Result<Vec<Entry>> {
    let value: Value =
        serde_json::from_str(body).map_err(|_| anyhow!("The theme index is not valid JSON."))?;
    let map = value
        .as_object()
        .ok_or_else(|| anyhow!("The theme index must be an object."))?;
    match map.get("version").and_then(Value::as_i64) {
        Some(SUPPORTED_VERSION) => {}
        Some(version) if version > SUPPORTED_VERSION => {
            bail!("This theme index needs a newer GameLobbies.")
        }
        _ => bail!("The theme index has no supported version."),
    }
    let list = map
        .get("themes")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("The theme index has no list of themes."))?;
    let mut entries: Vec<Entry> = Vec::new();
    for item in list {
        if entries.len() >= MAX_ENTRIES {
            break;
        }
        let text = |key: &str, max: usize| {
            item.get(key)
                .and_then(Value::as_str)
                .map(|raw| display_text(raw, max))
                .unwrap_or_default()
        };
        let file = item.get("file").and_then(Value::as_str).unwrap_or_default();
        let name = text("name", 60);
        let Ok(url) = entry_url(index, file) else {
            continue;
        };
        if name.is_empty()
            || entries
                .iter()
                .any(|entry| entry.file.eq_ignore_ascii_case(file))
        {
            continue;
        }
        entries.push(Entry {
            name,
            author: text("author", 60),
            description: text("description", 200),
            file: file.to_string(),
            url,
        });
    }
    Ok(entries)
}

async fn fetch_index(raw: Option<&str>) -> Result<(Url, Vec<Entry>)> {
    let url = index_url(
        raw.filter(|r| !r.trim().is_empty())
            .unwrap_or(DEFAULT_INDEX_URL),
    )?;
    let body = fetch_text(&url, MAX_INDEX_BYTES).await?;
    let entries = parse_index(&url, &body)?;
    Ok((url, entries))
}

pub async fn list(raw: Option<&str>) -> Result<Repo> {
    let (url, entries) = fetch_index(raw).await?;
    let themes = stream::iter(entries)
        .map(|entry| async move {
            let loaded = match fetch_text(&entry.url, MAX_THEME_BYTES).await {
                Ok(body) => parse_theme(entry.url.path(), &body),
                Err(error) => Err(error),
            };
            let (theme, error) = match loaded {
                Ok(theme) => (Some(theme), None),
                Err(error) => (None, Some(format!("{error:#}"))),
            };
            RepoTheme {
                name: entry.name,
                author: entry.author,
                description: entry.description,
                file: entry.file,
                theme,
                error,
            }
        })
        .buffered(FETCH_AT_ONCE)
        .collect()
        .await;
    Ok(Repo {
        url: url.to_string(),
        themes,
    })
}

/// The theme for a file the index lists, and the address it came from.
pub async fn load(raw: &str, file: &str) -> Result<(ThemeTokens, String)> {
    let (_, entries) = fetch_index(Some(raw)).await?;
    let entry = entries
        .into_iter()
        .find(|entry| entry.file == file)
        .ok_or_else(|| anyhow!("That theme is not in the index."))?;
    let body = fetch_text(&entry.url, MAX_THEME_BYTES).await?;
    Ok((parse_theme(entry.url.path(), &body)?, entry.url.to_string()))
}

#[cfg(test)]
#[path = "theme_repo.tests.rs"]
mod tests;
