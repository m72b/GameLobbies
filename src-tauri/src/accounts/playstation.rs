// PlayStation account games, read the way library.playstation.com reads them: Sony's web GraphQL
// endpoint with the page's persisted queries, authenticated only by the web session's cookies
// (no app client id, no token exchange). Unofficial and may change. Console games can't run on a
// PC, so every entry is owned-only and Play says so.

use super::apply::{FetchOutcome, OwnedGame};
use super::http::{clean_name, FetchError, StoreHttp, MAX_GAMES, MAX_PAGES};
use crate::launch::OWNED_ONLY_PREFIX;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use url::Url;

pub const API_HOSTS: &[&str] = &["web.np.playstation.com"];
pub const COOKIE_DOMAINS: &[&str] = &["playstation.com"];
pub const LOGIN_HOSTS: &[&str] = &["playstation.com", "account.sony.com"];
pub const GRAPHQL_URL: &str = "https://web.np.playstation.com/api/graphql/v1/op";
pub const START_URL: &str = "https://web.np.playstation.com/api/session/v1/signin?redirect_uri=https://io.playstation.com/central/auth/login%3FpostSignInURL=https://www.playstation.com/home%26cancelURL=https://www.playstation.com/home&smcid=web:pdc";
pub const APOLLO_HEADER: (&str, &str) = ("x-apollo-operation-name", "pn_psn");

const PURCHASED: &str = "getPurchasedGameList";
const PURCHASED_HASH: &str = "827a423f6a8ddca4107ac01395af2ec0eafd8396fc7fa204aaf9b7ed2eefa168";
const PURCHASED_FIELD: &str = "purchasedTitlesRetrieve";
const PLAYED: &str = "getUserGameList";
const PLAYED_HASH: &str = "e780a6d8b921ef0c59ec01ea5c5255671272ca0d819edb61320914cf7a78b3ae";
const PLAYED_FIELD: &str = "gameLibraryTitlesRetrieve";
pub const PAGE_SIZE: usize = 100;
pub const PLAYED_LIMIT: usize = 100;

pub fn signed_in_page(url: &Url) -> bool {
    url.scheme() == "https" && url.host_str() == Some("www.playstation.com") && url.port().is_none()
}

pub fn graphql() -> Url {
    Url::parse(GRAPHQL_URL).expect("valid URL")
}

fn operation(base: &Url, name: &str, variables: Value, hash: &str) -> Url {
    let extensions = json!({ "persistedQuery": { "version": 1, "sha256Hash": hash } });
    let mut url = base.clone();
    url.query_pairs_mut()
        .clear()
        .append_pair("operationName", name)
        .append_pair("variables", &variables.to_string())
        .append_pair("extensions", &extensions.to_string());
    url
}

pub fn purchased_url(base: &Url, start: usize, size: usize) -> Url {
    operation(
        base,
        PURCHASED,
        json!({
            "isActive": true,
            "platform": ["ps4", "ps5"],
            "size": size,
            "start": start,
            "sortBy": "ACTIVE_DATE",
            "sortDirection": "desc"
        }),
        PURCHASED_HASH,
    )
}

pub fn played_url(base: &Url) -> Url {
    operation(
        base,
        PLAYED,
        json!({ "limit": PLAYED_LIMIT, "categories": "ps4_game,ps5_native_game" }),
        PLAYED_HASH,
    )
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageInfo {
    pub is_last: Option<bool>,
}

const AUTH_WORDS: &[&str] = &[
    "denied",
    "unauthori",
    "unauthenticated",
    "forbidden",
    "not authorized",
];

fn error_kind(errors: &[Value]) -> FetchError {
    let texts: Vec<String> = errors
        .iter()
        .flat_map(|e| {
            [
                e.get("message").and_then(Value::as_str),
                e.pointer("/extensions/code").and_then(Value::as_str),
            ]
        })
        .flatten()
        .map(str::to_ascii_lowercase)
        .collect();
    if texts
        .iter()
        .any(|t| t.contains("persistedquery") || t.contains("persisted_query"))
    {
        FetchError::Invalid("the request GameLobbies sends is out of date.")
    } else if texts
        .iter()
        .any(|t| AUTH_WORDS.iter().any(|w| t.contains(w)))
    {
        FetchError::Rejected
    } else {
        FetchError::Invalid("PlayStation reported an error.")
    }
}

pub fn parse_list(body: &[u8], field: &str) -> Result<(Vec<Value>, Option<PageInfo>), FetchError> {
    let value: Value = serde_json::from_slice(body)
        .map_err(|_| FetchError::Invalid("it is not the expected JSON."))?;
    let list = value.get("data").and_then(|d| d.get(field));
    match list {
        Some(list) if list.is_object() => {
            let games = list
                .get("games")
                .and_then(Value::as_array)
                .cloned()
                .ok_or(FetchError::Invalid("the list of games is missing."))?;
            let info = list
                .get("pageInfo")
                .filter(|p| p.is_object())
                .map(|p| PageInfo {
                    is_last: p.get("isLast").and_then(Value::as_bool),
                });
            Ok((games, info))
        }
        _ => match value.get("errors").and_then(Value::as_array) {
            Some(errors) if !errors.is_empty() => Err(error_kind(errors)),
            _ => Err(FetchError::Invalid("the list of games is missing.")),
        },
    }
}

fn concept_id(entry: &Value) -> Option<String> {
    let text = match entry.get("conceptId")? {
        Value::Number(n) => n.as_u64()?.to_string(),
        Value::String(s) => s.clone(),
        _ => return None,
    };
    let id = text.trim_start_matches('0');
    (!id.is_empty() && text.len() <= 12 && id.bytes().all(|b| b.is_ascii_digit()))
        .then(|| id.to_string())
}

fn title_id_ok(id: &str) -> bool {
    let b = id.as_bytes();
    let base = b.len() >= 9
        && b[..4].iter().all(u8::is_ascii_uppercase)
        && b[4..9].iter().all(u8::is_ascii_digit);
    base && (b.len() == 9
        || (b.len() == 12 && b[9] == b'_' && b[10..].iter().all(u8::is_ascii_digit)))
}

fn title_id(entry: &Value) -> Option<String> {
    if let Some(id) = entry.get("titleId").and_then(Value::as_str) {
        if title_id_ok(id) {
            return Some(id.to_string());
        }
    }
    let product = entry.get("productId").and_then(Value::as_str)?;
    let mut parts = product.split('-');
    let (_, middle) = (parts.next()?, parts.next()?);
    title_id_ok(middle).then(|| middle.to_string())
}

fn skipped(entry: &Value) -> bool {
    entry.get("isPreOrder").and_then(Value::as_bool) == Some(true)
        || entry.get("isActive").and_then(Value::as_bool) == Some(false)
        || entry
            .get("membership")
            .and_then(Value::as_str)
            .is_some_and(|m| m != "NONE")
}

fn is_ps5(entry: &Value) -> bool {
    entry
        .get("platform")
        .and_then(Value::as_str)
        .is_some_and(|p| p.eq_ignore_ascii_case("ps5"))
}

struct Found {
    game: OwnedGame,
    ps5: bool,
}

fn add(
    out: &mut HashMap<String, Found>,
    keys: &mut HashMap<String, String>,
    entry: &Value,
    with_concept: bool,
) {
    let Some(title) = entry
        .get("name")
        .and_then(Value::as_str)
        .and_then(clean_name)
    else {
        return;
    };
    let concept = concept_id(entry);
    if concept.is_some() != with_concept {
        return;
    }
    let key = crate::catalog::title_key(&title);
    let id = match concept {
        Some(c) => format!("concept-{c}"),
        None => match keys.get(&key).filter(|_| !key.is_empty()) {
            Some(existing) => existing.clone(),
            None => match title_id(entry) {
                Some(t) => format!("title-{t}"),
                None => return,
            },
        },
    };
    let ps5 = is_ps5(entry);
    match out.get_mut(&id) {
        Some(found) => {
            if ps5 && !found.ps5 {
                found.game.title = title;
                found.ps5 = true;
            }
        }
        None => {
            if out.len() >= MAX_GAMES {
                return;
            }
            if !key.is_empty() {
                keys.entry(key).or_insert_with(|| id.clone());
            }
            out.insert(
                id.clone(),
                Found {
                    game: OwnedGame {
                        launch: Some(format!("{OWNED_ONLY_PREFIX}playstation:{id}")),
                        store_id: id,
                        title,
                        playtime_seconds: None,
                        last_played_ms: None,
                    },
                    ps5,
                },
            );
        }
    }
}

pub fn outcome(purchased: &[Value], played: &[Value], complete: bool) -> FetchOutcome {
    let mut out = HashMap::new();
    let mut keys = HashMap::new();
    let owned: Vec<&Value> = purchased.iter().filter(|e| !skipped(e)).collect();
    // Sony's order changes with every purchase and play session; the ids must not.
    let mut entries: Vec<&Value> = owned.into_iter().chain(played.iter()).collect();
    entries.sort_by_cached_key(|e| title_id(e));
    for with_concept in [true, false] {
        for entry in &entries {
            add(&mut out, &mut keys, entry, with_concept);
        }
    }
    let mut games: Vec<OwnedGame> = out.into_values().map(|f| f.game).collect();
    games.sort_by(|a, b| a.store_id.cmp(&b.store_id));
    let owned_ids: HashSet<String> = games.iter().map(|g| g.store_id.clone()).collect();
    FetchOutcome {
        games,
        owned_ids,
        complete,
        playtime_checked: HashSet::new(),
    }
}

// Sony publishes no limit. The PSNAWP library keeps to 300 requests in 15 minutes and warns that
// heavy use can get an account banned, so GameLobbies stays at a third of that. The budget is shared
// by every sync and sign-in check while the app runs.
pub const BUDGET: usize = 100;
pub const BUDGET_WINDOW: Duration = Duration::from_secs(15 * 60);

#[derive(Default)]
struct Budget(VecDeque<Instant>);

impl Budget {
    fn take(&mut self, now: Instant) -> bool {
        while self
            .0
            .front()
            .is_some_and(|at| now.saturating_duration_since(*at) >= BUDGET_WINDOW)
        {
            self.0.pop_front();
        }
        if self.0.len() >= BUDGET {
            return false;
        }
        self.0.push_back(now);
        true
    }
}

static SPENT: Mutex<Budget> = Mutex::new(Budget(VecDeque::new()));

async fn get(http: &StoreHttp, url: Url) -> Result<Vec<u8>, FetchError> {
    if API_HOSTS.contains(&url.host_str().unwrap_or_default())
        && !super::lock(&SPENT).take(Instant::now())
    {
        return Err(FetchError::RateLimited);
    }
    http.get_with(url, &[APOLLO_HEADER]).await
}

pub async fn probe(http: &StoreHttp, base: &Url) -> Result<Option<String>, FetchError> {
    parse_list(
        &get(http, purchased_url(base, 0, 1)).await?,
        PURCHASED_FIELD,
    )?;
    Ok(None)
}

async fn purchased(http: &StoreHttp, base: &Url) -> Result<(Vec<Value>, bool), FetchError> {
    let mut all = Vec::new();
    let mut start = 0usize;
    for page in 0..MAX_PAGES {
        let read = match get(http, purchased_url(base, start, PAGE_SIZE)).await {
            Ok(body) => parse_list(&body, PURCHASED_FIELD),
            Err(e) => Err(e),
        };
        let (games, info) = match read {
            Ok(found) => found,
            Err(e) if page == 0 => return Err(e),
            Err(_) => return Ok((all, false)),
        };
        let count = games.len();
        all.extend(games);
        if all.len() >= MAX_GAMES {
            return Ok((all, false));
        }
        let last = info.and_then(|i| i.is_last);
        if last == Some(true) {
            return Ok((all, true));
        }
        if count == 0 || (last.is_none() && count < PAGE_SIZE) {
            return Ok((all, false));
        }
        start += count;
    }
    Ok((all, false))
}

pub async fn fetch(http: &StoreHttp, base: &Url) -> Result<FetchOutcome, FetchError> {
    let (bought, bought_complete) = purchased(http, base).await?;
    let played = match get(http, played_url(base)).await {
        Ok(body) => parse_list(&body, PLAYED_FIELD).map(|(games, _)| games),
        Err(e) => Err(e),
    };
    let (played, played_complete) = match played {
        Ok(games) => {
            let whole = games.len() < PLAYED_LIMIT;
            (games, whole)
        }
        Err(_) => (Vec::new(), false),
    };
    Ok(outcome(
        &bought,
        &played,
        bought_complete && played_complete,
    ))
}

#[cfg(test)]
#[path = "playstation.tests.rs"]
mod tests;
