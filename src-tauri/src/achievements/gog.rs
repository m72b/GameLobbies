// GOG specific achievements: the one undocumented request (what Playnite's plugins read), its
// parsing and its refresh. Read only, with the account's access token; never ask for a game's own
// client token (it could change achievements). A 401 or 403 is checked against the account's own
// page: still signed in means only this game is unavailable. Own `AchievementsState`, so GOG
// problems never hold back Steam.

use super::{
    load_cache, notices, retro_db, store_definitions, store_percents, store_progress,
    AchievementsState, AppKey, Definition, Mode, Origin, PendingNotices, Percents, Plan, Provider,
    Source, Unlock,
};
use crate::accounts::gog::Endpoints;
use crate::accounts::http::{clean_name, FetchError, StoreHttp};
use crate::db::Db;
use crate::types::Game;
use anyhow::Result;
use serde_json::Value;
use std::collections::HashSet;
use std::future::Future;

const MAX_ENTRIES: usize = 10_000;
const MAX_PAGES: usize = 20;
const MAX_DESCRIPTION_CHARS: usize = 500;
const MAX_URL_CHARS: usize = 512;
const MAX_PAGE_TOKEN: usize = 1024;
const MIN_UNLOCK_MS: i64 = 946_684_800_000;
const MAX_FUTURE_MS: i64 = 86_400_000;

pub fn valid_product_id(id: &str) -> bool {
    (1..=20).contains(&id.len()) && !id.starts_with('0') && id.bytes().all(|b| b.is_ascii_digit())
}

pub fn product_id(game: &Game) -> Option<&str> {
    game.routes
        .iter()
        .filter(|r| crate::stats::playtime_source(&r.source_id) == Some(crate::stats::GOG))
        .filter_map(|r| r.app_id.as_deref())
        .find(|id| valid_product_id(id))
}

pub struct Client {
    pub http: StoreHttp,
    pub user_id: String,
}

#[derive(Debug, Default, PartialEq)]
pub struct Answer {
    pub definitions: Vec<Definition>,
    pub unlocks: Vec<Unlock>,
    pub percents: Percents,
}

fn parse_time(text: &str) -> Option<i64> {
    let (stamp, rest) = (text.get(..19)?, text.get(19..)?);
    if !stamp.is_ascii() || !rest.is_ascii() {
        return None;
    }
    let zone = match rest.strip_prefix('.') {
        Some(fraction) => fraction.trim_start_matches(|c: char| c.is_ascii_digit()),
        None => rest,
    };
    let offset_minutes = match zone {
        "" | "Z" | "z" => 0,
        _ => {
            let sign = match zone.as_bytes()[0] {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            let digits = zone[1..].replace(':', "");
            if digits.len() != 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let (h, m): (i64, i64) = (digits[..2].parse().ok()?, digits[2..].parse().ok()?);
            sign * (h * 60 + m)
        }
    };
    Some(crate::taken::parse_iso_utc(stamp)? - offset_minutes * 60_000)
}

fn clean_icon(raw: &str) -> Option<String> {
    if raw.len() > MAX_URL_CHARS {
        return None;
    }
    let raw = raw.trim();
    let url = match raw.strip_prefix("//") {
        Some(rest) => url::Url::parse(&format!("https://{rest}")),
        None => url::Url::parse(raw),
    }
    .ok()?;
    let host = url.host_str()?;
    let listed = [".gog.com", ".gog-statics.com"]
        .iter()
        .any(|suffix| host.strip_suffix(suffix).is_some_and(|p| !p.is_empty()));
    (url.scheme() == "https"
        && listed
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none())
    .then(|| url.to_string())
}

struct Page {
    answer: Answer,
    listed: usize,
    total: usize,
    next: Option<String>,
}

fn parse_page(body: &[u8], now_ms: i64) -> Result<Page, FetchError> {
    let value: Value = serde_json::from_slice(body)
        .map_err(|_| FetchError::Invalid("it is not the expected JSON."))?;
    let items = value
        .get("items")
        .and_then(Value::as_array)
        .ok_or(FetchError::Invalid("the achievement list is missing."))?;
    if items.len() > MAX_ENTRIES {
        return Err(FetchError::Invalid("it lists too many achievements."));
    }
    let mut answer = Answer::default();
    let mut seen = HashSet::new();
    for item in items {
        let text = |field: &str| item.get(field).and_then(Value::as_str);
        let Some(id) = text("achievement_key")
            .filter(|id| super::steam::valid_api_name(id))
            .or_else(|| text("achievement_id").filter(|id| super::steam::valid_api_name(id)))
        else {
            continue;
        };
        if !seen.insert(id) {
            continue;
        }
        answer.definitions.push(Definition {
            id: id.to_string(),
            name: text("name")
                .and_then(clean_name)
                .unwrap_or_else(|| id.to_string()),
            description: text("description")
                .map(crate::validation::plain_text)
                .map(|d| d.chars().take(MAX_DESCRIPTION_CHARS).collect::<String>())
                .map(|d| d.trim().to_string())
                .filter(|d| !d.is_empty()),
            hidden: item.get("visible").and_then(Value::as_bool) == Some(false),
            icon: text("image_url_unlocked").and_then(clean_icon),
            icon_locked: text("image_url_locked").and_then(clean_icon),
        });
        if let Some(date) = text("date_unlocked").filter(|d| !d.trim().is_empty()) {
            answer.unlocks.push(Unlock {
                id: id.to_string(),
                at: parse_time(date.trim())
                    .filter(|at| (MIN_UNLOCK_MS..=now_ms + MAX_FUTURE_MS).contains(at)),
            });
        }
        if let Some(rarity) = item
            .get("rarity")
            .and_then(Value::as_f64)
            .filter(|r| (0.0..=100.0).contains(r))
        {
            answer.percents.insert(id.to_string(), rarity);
        }
    }
    Ok(Page {
        listed: items.len(),
        total: value
            .get("total_count")
            .and_then(Value::as_u64)
            .map_or(items.len(), |n| n.min(MAX_ENTRIES as u64) as usize),
        next: value
            .get("page_token")
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty() && t.len() <= MAX_PAGE_TOKEN)
            .map(str::to_string),
        answer,
    })
}

pub async fn fetch(
    client: &Client,
    endpoints: &Endpoints,
    product_id: &str,
    now_ms: i64,
) -> Result<Answer, FetchError> {
    if !valid_product_id(product_id) || !valid_product_id(&client.user_id) {
        return Err(FetchError::Invalid("the request address is invalid."));
    }
    let base = endpoints
        .gameplay
        .join(&format!(
            "clients/{product_id}/users/{}/achievements",
            client.user_id
        ))
        .map_err(|_| FetchError::Invalid("the request address is invalid."))?;
    let mut all = Answer::default();
    let mut seen: HashSet<String> = HashSet::new();
    let mut token: Option<String> = None;
    let mut listed = 0;
    for _ in 0..MAX_PAGES {
        let mut url = base.clone();
        if let Some(token) = &token {
            url.query_pairs_mut().append_pair("page_token", token);
        }
        let body = match client.http.get(url).await {
            Ok(body) => body,
            Err(FetchError::Status(404)) if token.is_none() => return Ok(all),
            Err(FetchError::Rejected) => {
                crate::accounts::gog::probe(&client.http, endpoints).await?;
                return Err(FetchError::Status(403));
            }
            Err(e) => return Err(e),
        };
        let page = parse_page(&body, now_ms)?;
        let new: HashSet<String> = page
            .answer
            .definitions
            .iter()
            .filter(|d| !seen.contains(&d.id))
            .map(|d| d.id.clone())
            .collect();
        let answer = page.answer;
        all.definitions.extend(
            answer
                .definitions
                .into_iter()
                .filter(|d| new.contains(&d.id)),
        );
        all.unlocks
            .extend(answer.unlocks.into_iter().filter(|u| new.contains(&u.id)));
        all.percents.extend(
            answer
                .percents
                .into_iter()
                .filter(|(id, _)| new.contains(id)),
        );
        let progressed = !new.is_empty();
        seen.extend(new);
        listed += page.listed;
        if listed >= page.total {
            return Ok(all);
        }
        match page.next {
            Some(next) if progressed && token.as_ref() != Some(&next) => token = Some(next),
            _ => break,
        }
    }
    log::warn!("GOG listed fewer achievements for a game than it announced.");
    Ok(all)
}

pub struct Ctx<'a> {
    pub db: &'a Db,
    pub state: &'a AchievementsState,
    pub endpoints: &'a Endpoints,
    pub clock: &'a (dyn Fn() -> i64 + Send + Sync),
}

pub async fn refresh<F, Fut>(ctx: &Ctx<'_>, source: &Source, connect: F, mode: Mode) -> Result<bool>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<Option<Client>, FetchError>>,
{
    let app = AppKey::of(source);
    let ext = source.external_id.as_str();
    let _slot = ctx.state.lock_app(&app).await;
    let epoch = ctx.state.epoch();
    let generation = ctx.state.generation();
    let cache = load_cache(&ctx.db.lock(), source.provider, ext)?;
    let plan = ctx.state.plan(mode, &app, &cache, true, (ctx.clock)());
    if plan == Plan::default() {
        return Ok(false);
    }
    let mut user_id = None;
    let answer = match connect().await {
        Ok(None) => return Ok(false),
        Ok(Some(client)) => {
            user_id = Some(client.user_id.clone());
            fetch(&client, ctx.endpoints, ext, (ctx.clock)()).await
        }
        Err(e) => Err(e),
    };
    let had_list = cache.definitions.as_ref().is_some_and(|d| !d.is_empty());
    let answer = match answer {
        Ok(a) if a.definitions.is_empty() && had_list => {
            Err(FetchError::Invalid("it lists no achievements."))
        }
        other => other,
    };
    match answer {
        Ok(answer) => {
            let now = (ctx.clock)();
            let conn = ctx.db.lock();
            let tx = conn.unchecked_transaction()?;
            let stored = store_progress(
                &tx,
                ctx.state,
                generation,
                source.provider,
                ext,
                (Origin::Account, &answer.unlocks),
                now,
            )?;
            if stored {
                store_definitions(&tx, source.provider, ext, &answer.definitions, now)?;
                store_percents(&tx, source.provider, ext, &answer.percents, now)?;
            }
            tx.commit()?;
            let candidates = notices::steam_candidates(
                cache.progress.as_ref(),
                cache.origin,
                Origin::Account,
                &answer.unlocks,
                &answer.definitions,
            );
            if let (true, false, Some(user_id)) = (stored, candidates.is_empty(), user_id) {
                ctx.state.push_pending(PendingNotices {
                    external_id: ext.to_string(),
                    account: retro_db::account_tag(Provider::Gog, &user_id),
                    candidates,
                });
            }
            ctx.state.record_success(epoch, &app);
        }
        Err(e) => ctx.state.record_failure(epoch, &app, &e, (ctx.clock)()),
    }
    Ok(true)
}

#[cfg(test)]
#[path = "gog.tests.rs"]
mod tests;
