// GOG account through GOG Galaxy's public OAuth client (unofficial, see `launcher_clients`).
// The user signs in in their own browser and pastes the final address; it is checked strictly
// (`parse_pasted`) and exchanged once for tokens sealed with DPAPI. The renderer never sees a token
// and the code is never logged. Ids are GOG product ids, so `gog:<id>` matches the Galaxy scan.

use super::apply::{FetchOutcome, OwnedGame};
use super::http::{clean_name, FetchError, StoreHttp, MAX_GAMES, MAX_PAGES};
use super::launcher_clients::{GOG_CLIENT_ID, GOG_CLIENT_SECRET, GOG_REDIRECT_URI};
use regex::Regex;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;
use url::Url;

pub const API_HOSTS: &[&str] = &["embed.gog.com", "api.gog.com", "gameplay.gog.com"];
pub const TOKEN_HOSTS: &[&str] = &["auth.gog.com"];
const TITLE_BATCH: usize = 50;
pub const MAX_PLAYTIME_GAMES: usize = 500;
const MAX_MINUTES: u64 = 10_000_000;
const MAX_PASTE: usize = 4096;

static USERNAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_.-]{1,64}$").expect("valid regex"));
static PRODUCT_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[0-9]{1,20}$").expect("valid regex"));
static CODE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_-]{16,1024}$").expect("valid regex"));
static TOKEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9._~+/=-]{16,4096}$").expect("valid regex"));

#[derive(Clone, Debug)]
pub struct Endpoints {
    pub auth: Url,
    pub embed: Url,
    pub api: Url,
    pub gameplay: Url,
}

impl Endpoints {
    pub fn production() -> Self {
        let url = |u: &str| Url::parse(u).expect("valid URL");
        Self {
            auth: url("https://auth.gog.com/"),
            embed: url("https://embed.gog.com/"),
            api: url("https://api.gog.com/"),
            gameplay: url("https://gameplay.gog.com/"),
        }
    }

    #[cfg(test)]
    pub fn local(base: &str) -> Self {
        let url = |p: &str| Url::parse(&format!("{base}/{p}/")).unwrap();
        Self {
            auth: url("auth"),
            embed: url("embed"),
            api: url("api"),
            gameplay: url("gameplay"),
        }
    }
}

fn join(base: &Url, path: &str) -> Url {
    base.join(path).expect("valid path")
}

pub fn auth_url() -> Url {
    let mut url = Url::parse("https://auth.gog.com/auth").expect("valid URL");
    url.query_pairs_mut()
        .append_pair("client_id", GOG_CLIENT_ID)
        .append_pair("redirect_uri", GOG_REDIRECT_URI)
        .append_pair("response_type", "code")
        .append_pair("layout", "client2");
    url
}

pub fn is_auth_url(url: &Url) -> bool {
    *url == auth_url()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasteError {
    Empty,
    TooLong,
    WrongAddress,
    NoCode,
}

impl PasteError {
    pub fn message(self) -> &'static str {
        match self {
            Self::Empty => "Paste the address GOG showed after you signed in.",
            Self::TooLong => "That is too long to be GOG's sign-in address.",
            Self::WrongAddress => "That is not GOG's sign-in address. It starts with https://embed.gog.com/on_login_success.",
            Self::NoCode => "That address has no sign-in code. Sign in again and paste the whole address.",
        }
    }
}

pub fn parse_pasted(input: &str) -> Result<String, PasteError> {
    if input.len() > MAX_PASTE {
        return Err(PasteError::TooLong);
    }
    let text = input.trim();
    if text.is_empty() {
        return Err(PasteError::Empty);
    }
    if CODE.is_match(text) {
        return Ok(text.to_string());
    }
    let url = Url::parse(text).map_err(|_| PasteError::WrongAddress)?;
    if url.scheme() != "https"
        || url.host_str() != Some("embed.gog.com")
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/on_login_success"
        || url.fragment().is_some()
    {
        return Err(PasteError::WrongAddress);
    }
    let mut codes = Vec::new();
    for (key, value) in url.query_pairs() {
        match key.as_ref() {
            "code" => codes.push(value.into_owned()),
            "origin" if value == "client" => {}
            _ => return Err(PasteError::WrongAddress),
        }
    }
    match codes.as_slice() {
        [code] if CODE.is_match(code) => Ok(code.clone()),
        [] => Err(PasteError::NoCode),
        _ => Err(PasteError::WrongAddress),
    }
}

#[derive(Clone, PartialEq)]
pub struct Tokens {
    pub access: String,
    pub refresh: String,
    pub expires_at: i64,
    pub user_id: String,
}

impl std::fmt::Debug for Tokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Tokens(user {}, values hidden)", self.user_id)
    }
}

pub fn parse_token_response(body: &[u8], now_ms: i64) -> Result<Tokens, FetchError> {
    #[derive(Deserialize)]
    struct Response {
        access_token: Option<String>,
        refresh_token: Option<String>,
        expires_in: Option<i64>,
        user_id: Option<Value>,
    }
    let r: Response = serde_json::from_slice(body)
        .map_err(|_| FetchError::Invalid("the sign-in answer is not the expected JSON."))?;
    let access = r.access_token.filter(|t| TOKEN.is_match(t));
    let refresh = r.refresh_token.filter(|t| TOKEN.is_match(t));
    let user_id = match r.user_id {
        Some(Value::String(s)) => Some(s),
        Some(Value::Number(n)) => n.as_u64().map(|n| n.to_string()),
        _ => None,
    }
    .filter(|id| PRODUCT_ID.is_match(id));
    let (Some(access), Some(refresh), Some(user_id)) = (access, refresh, user_id) else {
        return Err(FetchError::Invalid(
            "the sign-in answer is missing its tokens.",
        ));
    };
    let lifetime = r.expires_in.unwrap_or(3600).clamp(60, 30 * 86_400);
    Ok(Tokens {
        access,
        refresh,
        expires_at: now_ms + lifetime * 1000,
        user_id,
    })
}

async fn token_request(
    http: &StoreHttp,
    endpoints: &Endpoints,
    grant: &[(&str, &str)],
) -> Result<Tokens, FetchError> {
    let mut url = join(&endpoints.auth, "token");
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("client_id", GOG_CLIENT_ID);
        q.append_pair("client_secret", GOG_CLIENT_SECRET);
        for (k, v) in grant {
            q.append_pair(k, v);
        }
    }
    match http.get(url).await {
        Ok(body) => parse_token_response(&body, crate::types::now_ms()),
        Err(FetchError::Status(400 | 401)) => Err(FetchError::Rejected),
        Err(e) => Err(e),
    }
}

pub async fn exchange(
    http: &StoreHttp,
    endpoints: &Endpoints,
    code: &str,
) -> Result<Tokens, FetchError> {
    token_request(
        http,
        endpoints,
        &[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", GOG_REDIRECT_URI),
        ],
    )
    .await
}

pub async fn refresh(
    http: &StoreHttp,
    endpoints: &Endpoints,
    refresh_token: &str,
) -> Result<Tokens, FetchError> {
    token_request(
        http,
        endpoints,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
        ],
    )
    .await
}

pub fn launch_link(product_id: &str) -> Option<String> {
    PRODUCT_ID
        .is_match(product_id)
        .then(|| format!("goggalaxy://openGameView/{product_id}"))
}

fn json(body: &[u8]) -> Result<Value, FetchError> {
    serde_json::from_slice(body).map_err(|_| FetchError::Invalid("it is not the expected JSON."))
}

pub fn parse_basic(body: &[u8]) -> Result<String, FetchError> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Basic {
        #[serde(default)]
        is_logged_in: bool,
        #[serde(default)]
        username: Option<String>,
    }
    let basic: Basic = serde_json::from_slice(body)
        .map_err(|_| FetchError::Invalid("it is not the expected JSON."))?;
    if !basic.is_logged_in {
        return Err(FetchError::Rejected);
    }
    basic
        .username
        .filter(|u| USERNAME.is_match(u))
        .ok_or(FetchError::Invalid("the user name is missing or unusual."))
}

pub fn parse_owned(body: &[u8]) -> Result<HashSet<String>, FetchError> {
    let value = json(body)?;
    let list = value
        .get("owned")
        .and_then(Value::as_array)
        .ok_or(FetchError::Invalid("the list of owned games is missing."))?;
    if list.len() > MAX_GAMES {
        return Err(FetchError::Invalid("it lists too many games."));
    }
    Ok(list
        .iter()
        .filter_map(|v| match v {
            Value::Number(n) => n.as_u64().map(|n| n.to_string()),
            Value::String(s) => Some(s.clone()),
            _ => None,
        })
        .filter(|id| PRODUCT_ID.is_match(id))
        .collect())
}

pub fn parse_products(body: &[u8]) -> Result<Vec<(String, String)>, FetchError> {
    let value = json(body)?;
    let list = value.as_array().ok_or(FetchError::Invalid(
        "the product list is not the expected JSON.",
    ))?;
    Ok(list
        .iter()
        .take(TITLE_BATCH)
        .filter(|p| {
            p.get("game_type")
                .and_then(Value::as_str)
                .is_none_or(|t| t == "game")
        })
        .filter_map(|p| {
            let id = match p.get("id") {
                Some(Value::Number(n)) => n.as_u64().map(|n| n.to_string()),
                Some(Value::String(s)) => Some(s.clone()),
                _ => None,
            }
            .filter(|id| PRODUCT_ID.is_match(id))?;
            let title = p
                .get("title")
                .and_then(Value::as_str)
                .and_then(clean_name)?;
            Some((id, title))
        })
        .collect())
}

pub fn parse_time_sum(body: &[u8]) -> Option<i64> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let minutes = value.get("time_sum")?.as_u64()?.min(MAX_MINUTES);
    Some(minutes as i64)
}

pub async fn probe(http: &StoreHttp, endpoints: &Endpoints) -> Result<String, FetchError> {
    parse_basic(&http.get(join(&endpoints.embed, "userData.json")).await?)
}

pub async fn fetch(
    http: &StoreHttp,
    endpoints: &Endpoints,
    user_id: &str,
    ages: &HashMap<String, i64>,
    deadline: std::time::Instant,
) -> Result<FetchOutcome, FetchError> {
    probe(http, endpoints).await?;
    let owned = parse_owned(&http.get(join(&endpoints.embed, "user/data/games")).await?)?;
    let mut ids: Vec<String> = owned.iter().cloned().collect();
    ids.sort();
    let mut titles: HashMap<String, String> = HashMap::new();
    let mut complete = true;
    for (n, batch) in ids.chunks(TITLE_BATCH).enumerate() {
        if n >= MAX_PAGES {
            complete = false;
            break;
        }
        let mut url = join(&endpoints.api, "products");
        url.query_pairs_mut().append_pair("ids", &batch.join(","));
        match http.get(url).await.and_then(|body| parse_products(&body)) {
            Ok(found) => titles.extend(found),
            Err(FetchError::Rejected) => return Err(FetchError::Rejected),
            Err(_) => {
                complete = false;
                break;
            }
        }
    }
    let mut playtime: HashMap<String, i64> = HashMap::new();
    let mut checked: HashSet<String> = HashSet::new();
    if PRODUCT_ID.is_match(user_id) {
        let mut queue: Vec<&String> = titles.keys().collect();
        queue.sort_by_key(|id| (ages.get(*id).copied().unwrap_or(i64::MIN), (*id).clone()));
        for id in queue.into_iter().take(MAX_PLAYTIME_GAMES) {
            if std::time::Instant::now() >= deadline {
                break;
            }
            let url = join(
                &endpoints.gameplay,
                &format!("games/{id}/users/{user_id}/sessions"),
            );
            match http.get(url).await {
                Ok(body) => {
                    if let Some(minutes) = parse_time_sum(&body).filter(|m| *m > 0) {
                        playtime.insert(id.clone(), minutes * 60);
                    }
                    checked.insert(id.clone());
                }
                Err(FetchError::Status(404)) => {
                    checked.insert(id.clone());
                }
                Err(FetchError::Rejected) => return Err(FetchError::Rejected),
                Err(_) => break,
            }
        }
    }
    let mut games: Vec<OwnedGame> = titles
        .into_iter()
        .map(|(id, title)| OwnedGame {
            launch: launch_link(&id),
            playtime_seconds: playtime.get(&id).copied(),
            last_played_ms: None,
            store_id: id,
            title,
        })
        .collect();
    games.sort_by(|a, b| a.store_id.cmp(&b.store_id));
    Ok(FetchOutcome {
        games,
        owned_ids: owned,
        complete,
        playtime_checked: checked,
    })
}

#[cfg(test)]
#[path = "gog.tests.rs"]
mod tests;
