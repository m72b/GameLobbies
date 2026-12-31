// Battle.net account games from Blizzard's own (unofficial, may change) account endpoints.
// A game is matched to a fixed table of app codes by its English name; an unknown game is listed as
// owned with no link, never with a guessed one.

use super::apply::{FetchOutcome, OwnedGame};
use super::http::{clean_name, FetchError, StoreHttp, MAX_GAMES};
use crate::launch::OWNED_ONLY_PREFIX;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use url::Url;

pub const API_HOSTS: &[&str] = &["account.battle.net"];
pub const COOKIE_DOMAINS: &[&str] = &["battle.net"];
pub const START_URL: &str = "https://account.battle.net/overview";

const CODES: &[(&str, &str)] = &[
    ("World of Warcraft", "WoW"),
    ("Diablo III", "D3"),
    ("Diablo III: Reaper of Souls", "D3"),
    ("StarCraft II", "S2"),
    ("Hearthstone", "WTCG"),
    ("Heroes of the Storm", "Hero"),
    ("Overwatch", "Pro"),
    ("Overwatch 2", "Pro"),
    ("Warcraft III: Reforged", "W3"),
    ("StarCraft: Remastered", "S1"),
    ("Diablo II: Resurrected", "OSI"),
    ("Diablo IV", "Fen"),
    ("Call of Duty: Black Ops 4", "VIPR"),
    ("Call of Duty: Modern Warfare", "ODIN"),
    ("Call of Duty: Black Ops Cold War", "ZEUS"),
    ("Call of Duty: Vanguard", "FORE"),
    ("Crash Bandicoot 4: It's About Time", "WLBY"),
    ("Blizzard Arcade Collection", "RTRO"),
];

pub fn signed_in_page(url: &Url) -> bool {
    url.scheme() == "https"
        && url.host_str() == Some("account.battle.net")
        && url.path().trim_end_matches('/') == "/overview"
}

fn code_for(name: &str) -> Option<&'static str> {
    let key = crate::catalog::title_key(name);
    CODES
        .iter()
        .find(|(known, _)| crate::catalog::title_key(known) == key)
        .map(|(_, code)| *code)
}

fn store_id(name: &str) -> Option<(String, Option<String>)> {
    if let Some(code) = code_for(name) {
        return Some((code.to_string(), Some(format!("battlenet://{code}"))));
    }
    let slug: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>()
        .split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let slug: String = slug.chars().take(64).collect();
    (!slug.is_empty()).then(|| (format!("title-{slug}"), None))
}

fn games_of(list: &[Value], out: &mut HashMap<String, OwnedGame>) {
    for entry in list.iter().take(MAX_GAMES) {
        let Some(title) = entry
            .get("localizedGameName")
            .and_then(Value::as_str)
            .and_then(clean_name)
        else {
            continue;
        };
        let Some((id, link)) = store_id(&title) else {
            continue;
        };
        let launch = link.or_else(|| Some(format!("{OWNED_ONLY_PREFIX}battlenet:{id}")));
        out.entry(id.clone()).or_insert(OwnedGame {
            store_id: id,
            title,
            launch,
            playtime_seconds: None,
            last_played_ms: None,
        });
    }
}

pub fn parse_games_and_subs(body: &[u8]) -> Result<Vec<Value>, FetchError> {
    let value: Value = serde_json::from_slice(body)
        .map_err(|_| FetchError::Invalid("it is not the expected JSON."))?;
    value
        .get("gameAccounts")
        .and_then(Value::as_array)
        .cloned()
        .ok_or(FetchError::Rejected)
}

pub fn parse_battletag(body: &[u8]) -> Option<String> {
    let value: Value = serde_json::from_slice(body).ok()?;
    ["battleTag", "battletag", "BattleTag"]
        .iter()
        .find_map(|k| value.get(*k).and_then(Value::as_str))
        .and_then(super::http::display_name)
}

pub fn parse_classic(body: &[u8]) -> Result<Vec<Value>, FetchError> {
    let value: Value = serde_json::from_slice(body)
        .map_err(|_| FetchError::Invalid("it is not the expected JSON."))?;
    Ok(value
        .get("classicGames")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default())
}

pub fn outcome(accounts: &[Value], classic: Option<&[Value]>) -> FetchOutcome {
    let mut games = HashMap::new();
    games_of(accounts, &mut games);
    if let Some(classic) = classic {
        games_of(classic, &mut games);
    }
    let mut games: Vec<OwnedGame> = games.into_values().collect();
    games.sort_by(|a, b| a.store_id.cmp(&b.store_id));
    let owned_ids: HashSet<String> = games.iter().map(|g| g.store_id.clone()).collect();
    FetchOutcome {
        games,
        owned_ids,
        complete: classic.is_some(),
        playtime_checked: HashSet::new(),
    }
}

pub async fn probe(http: &StoreHttp) -> Result<Option<String>, FetchError> {
    let url = Url::parse("https://account.battle.net/api/games-and-subs").expect("valid URL");
    let body = http.get(url).await?;
    parse_games_and_subs(&body)?;
    Ok(parse_battletag(&body))
}

pub async fn fetch(http: &StoreHttp) -> Result<FetchOutcome, FetchError> {
    let accounts = parse_games_and_subs(
        &http
            .get(Url::parse("https://account.battle.net/api/games-and-subs").expect("valid URL"))
            .await?,
    )?;
    let classic = http
        .get(Url::parse("https://account.battle.net/api/classic-games").expect("valid URL"))
        .await
        .and_then(|body| parse_classic(&body))
        .ok();
    Ok(outcome(&accounts, classic.as_deref()))
}

#[cfg(test)]
#[path = "battlenet.tests.rs"]
mod tests;
