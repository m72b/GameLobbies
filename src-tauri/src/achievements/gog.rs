//! Everything GOG specific about achievements: the one request, its parsing and its refresh.
//!
//! `https://gameplay.gog.com/clients/<product id>/users/<user id>/achievements`, read with the
//! access token of the GOG sign-in ([`crate::accounts::stores::gog_client`]), answers with the
//! list, the player's unlocks and the global percentages together. GOG doesn't document it; it is
//! what Playnite's GOG plugins read. GameLobbies only reads: it never asks for a game's own
//! client token, which could also change achievements.
//!
//! - **Which game.** The GOG product id of the game's GOG route ([`product_id`]).
//! - **Failures.** GOG answers a bad sign-in and a refused game alike (401 or 403). A refusal is
//!   checked against the account's own page: when the sign-in still works, only this game is
//!   unavailable; otherwise the user has to sign in again.
//! - **Bookkeeping** (freshness, pauses, the account generation) is an [`AchievementsState`] of
//!   its own, so a GOG problem never holds back Steam and the other way round.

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
/// 2000-01-01: an earlier unlock time is not an unlock time.
const MIN_UNLOCK_MS: i64 = 946_684_800_000;
/// An unlock time further ahead than this (a day) is not believable.
const MAX_FUTURE_MS: i64 = 86_400_000;

pub fn valid_product_id(id: &str) -> bool {
    (1..=20).contains(&id.len()) && !id.starts_with('0') && id.bytes().all(|b| b.is_ascii_digit())
}

/// The product id of the game's first GOG route (Galaxy's scan or the GOG account).
pub fn product_id(game: &Game) -> Option<&str> {
    game.routes
        .iter()
        .filter(|r| crate::stats::playtime_source(&r.source_id) == Some(crate::stats::GOG))
        .filter_map(|r| r.app_id.as_deref())
        .find(|id| valid_product_id(id))
}

/// A signed-in GOG client. The token is inside `http` and never shown.
pub struct Client {
    pub http: StoreHttp,
    pub user_id: String,
}

/// What one answer holds.
#[derive(Debug, Default, PartialEq)]
pub struct Answer {
    pub definitions: Vec<Definition>,
    pub unlocks: Vec<Unlock>,
    pub percents: Percents,
}

/// `2019-05-12T18:03:22+0000` (also with a fraction, `Z` or `+00:00`) in ms.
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

/// An icon address, or `None`: https, one of GOG's image hosts, no user info and no port.
fn clean_icon(raw: &str) -> Option<String> {
    if raw.len() > MAX_URL_CHARS {
        return None;
    }
    let raw = raw.trim();
    // GOG sometimes leaves the scheme out.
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

/// One page of the list: what it holds (of `listed` entries), how many there are in all, and the
/// next page's token.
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

/// The achievements of one game. An empty list: GOG has none for it.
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
                // The sign-in, or only this game? The account's own page tells.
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

/// What a refresh needs besides the game.
pub struct Ctx<'a> {
    pub db: &'a Db,
    pub state: &'a AchievementsState,
    pub endpoints: &'a Endpoints,
    pub clock: &'a (dyn Fn() -> i64 + Send + Sync),
}

/// [`super::refresh`] for GOG: one request brings everything, stored together. `connect` gives
/// the signed-in client (`None`: no usable sign-in); it is only called when a request is due.
/// Returns whether a request was tried. GOG problems are remembered for the view.
pub async fn refresh<F, Fut>(ctx: &Ctx<'_>, source: &Source, connect: F, mode: Mode) -> Result<bool>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<Option<Client>, FetchError>>,
{
    let app = AppKey::of(source);
    let ext = source.external_id.as_str();
    let _slot = ctx.state.lock_app(&app).await;
    // Before the sign-in is read: an account change in between drops what this fetch learns.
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
            // Unlocks that are new since the last answer for this account (none on the first).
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
mod tests {
    use super::super::{account_changed, build_view, resolve_source, Cache, ProblemKind, Provider};
    use super::*;
    use crate::accounts::http::tests::{ok, store_server};
    use crate::types::GameRoute;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const T0: i64 = 1_800_000_000_000;
    const PATH: &str = "/gameplay/clients/1207658924/users/42/achievements";
    const LIST: &str = r#"{"total_count":3,"limit":1000,"page_token":"x","achievements_mode":"all_visible","items":[
        {"achievement_id":"1","achievement_key":"FIRST","name":"First","description":"Do it.","image_url_unlocked":"https://images.gog.com/a.jpg","image_url_locked":"https://evil.example/b.jpg","visible":true,"date_unlocked":"2019-05-12T18:03:22+0000","rarity":50.5},
        {"achievement_id":"2","achievement_key":"SECRET","name":"Secret","description":"","visible":false,"date_unlocked":null,"rarity":1.2},
        {"achievement_id":"3","achievement_key":"FIRST","name":"Again","visible":true,"date_unlocked":null,"rarity":2}]}"#;

    fn source() -> Source {
        Source {
            provider: Provider::Gog,
            external_id: "1207658924".into(),
            manual: false,
        }
    }

    fn client() -> Client {
        Client {
            http: StoreHttp::local(Default::default()).with_bearer("ACCESSaccess0123456789"),
            user_id: "42".into(),
        }
    }

    fn route(source: &str, id: &str) -> GameRoute {
        GameRoute {
            source_id: source.into(),
            store: "GOG".into(),
            app_id: Some(id.into()),
            launch_target: "x".into(),
            ..Default::default()
        }
    }

    fn reply(code: u16) -> String {
        format!("HTTP/1.1 {code} X\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}")
    }

    async fn run(db: &Db, state: &AchievementsState, base: &str, mode: Mode, now: i64) -> bool {
        let endpoints = Endpoints::local(base);
        let ctx = Ctx {
            db,
            state,
            endpoints: &endpoints,
            clock: &move || now,
        };
        refresh(&ctx, &source(), || async { Ok(Some(client())) }, mode)
            .await
            .unwrap()
    }

    fn cache(db: &Db) -> Cache {
        load_cache(&db.lock(), Provider::Gog, "1207658924").unwrap()
    }

    #[test]
    fn unlock_times_are_read_in_every_usual_form() {
        let at = 1_557_684_202_000;
        for text in [
            "2019-05-12T18:03:22+0000",
            "2019-05-12T18:03:22Z",
            "2019-05-12T18:03:22",
            "2019-05-12T18:03:22.123+00:00",
            "2019-05-12T20:03:22+02:00",
            "2019-05-12T13:03:22-0500",
        ] {
            assert_eq!(parse_time(text), Some(at), "{text}");
        }
        for bad in [
            "",
            "yesterday",
            "2019-02-30T00:00:00Z",
            "2019-05-12T18:03:22+1",
            "2019-05-12T18:03:22 é",
            "2019-05-12T18:03:2é",
        ] {
            assert_eq!(parse_time(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_list_is_parsed_and_cleaned() {
        let a = parse_page(LIST.as_bytes(), T0).unwrap().answer;
        assert_eq!(a.definitions.len(), 2, "a repeated key counts once");
        assert_eq!(
            a.definitions[0].icon.as_deref(),
            Some("https://images.gog.com/a.jpg")
        );
        assert_eq!(a.definitions[0].icon_locked, None, "only GOG's image hosts");
        assert!(!a.definitions[0].hidden && a.definitions[1].hidden);
        assert_eq!(a.definitions[1].description, None);
        assert_eq!(
            a.unlocks,
            [Unlock {
                id: "FIRST".into(),
                at: Some(1_557_684_202_000)
            }]
        );
        assert_eq!(a.percents["FIRST"], 50.5);
        // An unlock with a date nobody can read is still an unlock.
        let odd = br#"{"items":[{"achievement_key":"A","date_unlocked":"soon"}]}"#;
        assert_eq!(
            parse_page(odd, T0).unwrap().answer.unlocks,
            [Unlock {
                id: "A".into(),
                at: None
            }]
        );
        for bad in [&b"<html>"[..], b"{}", br#"{"items":{}}"#] {
            assert!(parse_page(bad, T0).is_err());
        }
    }

    #[test]
    fn the_product_id_comes_from_a_gog_route() {
        let game = |routes| Game {
            routes,
            ..Default::default()
        };
        assert_eq!(
            product_id(&game(vec![
                route("local", "7"),
                route("gog-galaxy", "1207658924")
            ])),
            Some("1207658924")
        );
        assert_eq!(
            product_id(&game(vec![route("gog-account", "5")])),
            Some("5")
        );
        for (source, id) in [("steam", "5"), ("gog-galaxy", "../5"), ("gog-galaxy", "")] {
            assert_eq!(product_id(&game(vec![route(source, id)])), None);
        }
    }

    #[test]
    fn steam_comes_first_then_gog() {
        let db = Db::memory().unwrap();
        let conn = db.lock();
        let gog = Game {
            id: "gog:5".into(),
            routes: vec![route("gog-galaxy", "5")],
            ..Default::default()
        };
        let found = resolve_source(&conn, &gog).unwrap().unwrap();
        assert_eq!(
            (found.provider, found.external_id.as_str(), found.manual),
            (Provider::Gog, "5", false)
        );
        let both = Game {
            routes: vec![route("gog-galaxy", "5"), route("steam", "570")],
            ..gog
        };
        let found = resolve_source(&conn, &both).unwrap().unwrap();
        assert_eq!(found.provider, Provider::Steam);
    }

    #[tokio::test]
    async fn one_request_brings_everything_and_is_cached() {
        let db = Db::memory().unwrap();
        let state = AchievementsState::default();
        let (base, seen) = store_server(vec![(PATH, ok(LIST, ""))]).await;
        assert!(run(&db, &state, &base, Mode::Auto, T0).await);
        assert!(!run(&db, &state, &base, Mode::Auto, T0 + 60_000).await);
        let c = cache(&db);
        assert_eq!(c.definitions.unwrap().len(), 2);
        assert_eq!(c.progress.unwrap().len(), 1);
        assert_eq!(c.origin, Some(Origin::Account));
        // All three announced entries came (one twice): no further page is asked for.
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert!(seen[0].contains("authorization: bearer"));
        assert!(seen.iter().all(|h| h.starts_with("get ")), "read only");
    }

    #[tokio::test]
    async fn further_pages_are_followed_once() {
        let first = r#"{"total_count":2,"page_token":"p2","items":[{"achievement_key":"A"}]}"#;
        let second = r#"{"total_count":2,"page_token":"p3","items":[{"achievement_key":"A"},{"achievement_key":"B","date_unlocked":"2019-05-12T18:03:22+0000"}]}"#;
        let (base, seen) = store_server(vec![
            (PATH, ok(first, "")),
            (
                "/gameplay/clients/1207658924/users/42/achievements?page_token=p2",
                ok(second, ""),
            ),
        ])
        .await;
        let a = fetch(&client(), &Endpoints::local(&base), "1207658924", T0)
            .await
            .unwrap();
        let ids: Vec<&str> = a.definitions.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, ["A", "B"]);
        assert_eq!(a.unlocks.len(), 1);
        assert_eq!(seen.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn a_refused_game_is_not_mistaken_for_a_bad_sign_in() {
        let key = AppKey::of(&source());
        for (login, expected) in [
            (
                r#"{"isLoggedIn":true,"username":"gamer"}"#,
                ProblemKind::Unavailable,
            ),
            (r#"{"isLoggedIn":false}"#, ProblemKind::Rejected),
        ] {
            let db = Db::memory().unwrap();
            let state = AchievementsState::default();
            let (base, _) = store_server(vec![
                (PATH, reply(403)),
                ("/embed/userData.json", ok(login, "")),
            ])
            .await;
            assert!(run(&db, &state, &base, Mode::Auto, T0).await);
            assert_eq!(state.problem_for(&key, T0), Some(expected));
            assert_eq!(cache(&db), Cache::default());
        }
    }

    #[tokio::test]
    async fn a_game_gog_does_not_know_has_no_achievements() {
        let db = Db::memory().unwrap();
        let state = AchievementsState::default();
        let (base, _) = store_server(vec![(PATH, reply(404))]).await;
        assert!(run(&db, &state, &base, Mode::Auto, T0).await);
        assert_eq!(cache(&db).definitions, Some(Vec::new()));
        // A list that is known never turns empty.
        store_definitions(
            &db.lock(),
            Provider::Gog,
            "1207658924",
            &parse_page(LIST.as_bytes(), T0).unwrap().answer.definitions,
            T0,
        )
        .unwrap();
        assert!(run(&db, &state, &base, Mode::Session, T0 + 1).await);
        assert_eq!(cache(&db).definitions.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn an_account_change_during_a_fetch_drops_its_answer() {
        let db = Db::memory().unwrap();
        let state = AchievementsState::default();
        let (base, _) = store_server(vec![(PATH, ok(LIST, ""))]).await;
        let endpoints = Endpoints::local(&base);
        let ctx = Ctx {
            db: &db,
            state: &state,
            endpoints: &endpoints,
            clock: &|| T0,
        };
        let connect = || async {
            account_changed(&state, &db.lock(), Provider::Gog).unwrap();
            Ok(Some(client()))
        };
        assert!(refresh(&ctx, &source(), connect, Mode::Auto).await.unwrap());
        assert_eq!(cache(&db), Cache::default());
    }

    #[tokio::test]
    async fn without_a_sign_in_nothing_is_requested_and_the_view_says_why() {
        let db = Db::memory().unwrap();
        let state = AchievementsState::default();
        let endpoints = Endpoints::local("http://127.0.0.1:9");
        let ctx = Ctx {
            db: &db,
            state: &state,
            endpoints: &endpoints,
            clock: &|| T0,
        };
        let calls = AtomicUsize::new(0);
        let connect = || async {
            calls.fetch_add(1, Ordering::SeqCst);
            Ok(None)
        };
        assert!(!refresh(&ctx, &source(), connect, Mode::Auto).await.unwrap());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        let conn = db.lock();
        let game = Game {
            id: "gog:1207658924".into(),
            title: "The Witcher".into(),
            store: "GOG".into(),
            routes: vec![route("gog-galaxy", "1207658924")],
            ..Default::default()
        };
        crate::db::save_game(&conn, &crate::types::GamePatch::from(&game)).unwrap();
        let view = build_view(&conn, &state, &game.id, false, false, T0).unwrap();
        let problem = view.problem.unwrap();
        assert_eq!(problem.kind, ProblemKind::MissingSignIn);
        assert!(problem.message.contains("GOG") && !problem.message.contains("Steam"));
    }

    fn put(conn: &rusqlite::Connection, id: &str, routes: Vec<GameRoute>) -> Game {
        let game = Game {
            id: id.into(),
            title: "The Witcher".into(),
            store: "GOG".into(),
            routes,
            ..Default::default()
        };
        crate::db::save_game(conn, &crate::types::GamePatch::from(&game)).unwrap();
        game
    }

    #[tokio::test]
    async fn new_gog_unlocks_are_announced_but_not_the_first_load_or_after_an_account_change() {
        let db = Db::memory().unwrap();
        let state = AchievementsState::default();
        let ext = "1207658924";
        let (first, _) = store_server(vec![(PATH, ok(LIST, ""))]).await;
        assert!(run(&db, &state, &first, Mode::Auto, T0).await);
        assert!(
            state.take_pending(ext).is_empty(),
            "the first load is silent"
        );
        let more = LIST.replace(
            r#""date_unlocked":null,"rarity":1.2"#,
            r#""date_unlocked":"2027-01-15T07:00:00+0000","rarity":1.2"#,
        );
        assert_ne!(more, LIST);
        let (second, _) = store_server(vec![(PATH, ok(&more, ""))]).await;
        assert!(run(&db, &state, &second, Mode::Manual, T0 + 60_000).await);
        let pending = state.take_pending(ext);
        assert_eq!(pending.len(), 1);
        let ids: Vec<&str> = pending[0]
            .candidates
            .iter()
            .map(|c| c.id.as_str())
            .collect();
        assert_eq!(ids, ["SECRET"]);
        assert_eq!(
            pending[0].account,
            retro_db::account_tag(Provider::Gog, "42")
        );
        let game = put(&db.lock(), "gog:1207658924", vec![route("gog-galaxy", ext)]);
        state.lock_pending_for_test(pending);
        let notices =
            super::super::flush_notices(&db.lock(), &state, Provider::Gog, &game, ext, T0 + 60_000)
                .unwrap();
        assert_eq!(notices.len(), 1);
        assert_eq!(
            (notices[0].provider, notices[0].game_id.as_deref()),
            (Provider::Gog, Some("gog:1207658924"))
        );
        // Announced once: the same unlock found again is not announced again.
        state.lock_pending_for_test(Vec::new());
        account_changed(&state, &db.lock(), Provider::Gog).unwrap();
        let (third, _) = store_server(vec![(PATH, ok(&more, ""))]).await;
        assert!(run(&db, &state, &third, Mode::Manual, T0 + 120_000).await);
        assert!(
            state.take_pending(ext).is_empty(),
            "nothing after an account change"
        );
    }

    #[test]
    fn a_game_with_steam_and_gog_offers_both_and_each_view_shows_its_own() {
        use super::super::{build_store_view, providers_for, set_source, source_for};
        let db = Db::memory().unwrap();
        let state = AchievementsState::default();
        let conn = db.lock();
        let gog = put(&conn, "gog:5", vec![route("gog-galaxy", "5")]);
        assert_eq!(providers_for(&conn, &gog).unwrap(), [Provider::Gog]);
        assert!(source_for(&conn, &gog, Provider::Steam).unwrap().is_none());
        // A Steam app chosen for a GOG game comes first; GOG stays on offer.
        set_source(&conn, "gog:5", "570").unwrap();
        assert_eq!(
            providers_for(&conn, &gog).unwrap(),
            [Provider::Steam, Provider::Gog]
        );
        let both = put(
            &conn,
            "both",
            vec![route("gog-galaxy", "5"), route("steam", "570")],
        );
        assert_eq!(
            providers_for(&conn, &both).unwrap(),
            [Provider::Steam, Provider::Gog]
        );
        let view = build_store_view(&conn, &state, &both, Provider::Gog, true, true, T0).unwrap();
        assert_eq!(view.provider, Provider::Gog);
        let source = view.source.unwrap();
        assert_eq!(
            (source.provider, source.external_id.as_str()),
            (Provider::Gog, "5")
        );
        assert_eq!(view.providers, [Provider::Steam, Provider::Gog]);
        let view = build_store_view(&conn, &state, &both, Provider::Steam, true, true, T0).unwrap();
        assert_eq!(view.source.unwrap().external_id, "570");
    }

    #[test]
    fn the_overview_lists_gog_games_with_their_progress_and_last_unlock() {
        use super::super::{dashboard, RetroFlags};
        let db = Db::memory().unwrap();
        let state = AchievementsState::default();
        let conn = db.lock();
        let empty =
            dashboard::build(&conn, &state, (true, true), RetroFlags::default(), T0).unwrap();
        assert!(
            empty.providers.iter().all(|p| p.provider != Provider::Gog),
            "no GOG note without GOG"
        );
        put(&conn, "gog:5", vec![route("gog-galaxy", "5")]);
        let answer = parse_page(LIST.as_bytes(), T0).unwrap().answer;
        store_definitions(&conn, Provider::Gog, "5", &answer.definitions, T0).unwrap();
        store_progress(
            &conn,
            &state,
            0,
            Provider::Gog,
            "5",
            (Origin::Account, &answer.unlocks),
            T0,
        )
        .unwrap();
        let board =
            dashboard::build(&conn, &state, (true, true), RetroFlags::default(), T0).unwrap();
        let game = board
            .games
            .iter()
            .find(|g| g.provider == Provider::Gog)
            .expect("the GOG game is listed");
        assert_eq!(
            (game.external_id.as_str(), game.game_id.as_deref()),
            ("5", Some("gog:5"))
        );
        assert_eq!((game.unlocked, game.total, game.percent), (1, 2, 50));
        assert_eq!(game.last_unlock_at, Some(1_557_684_202_000));
        assert_eq!(game.state, dashboard::GameState::InProgress);
        let gog = board
            .providers
            .iter()
            .find(|p| p.provider == Provider::Gog)
            .unwrap();
        assert_eq!(gog.updated_at, Some(T0));
        assert!(!gog.ready, "no GOG sign-in in this library");
        assert_eq!(
            gog.problem.as_ref().map(|p| p.kind),
            Some(ProblemKind::MissingSignIn)
        );
        assert_eq!(board.providers[1].provider, Provider::RetroAchievements);
    }

    #[test]
    fn an_account_change_only_forgets_that_stores_progress() {
        let db = Db::memory().unwrap();
        let state = AchievementsState::default();
        let conn = db.lock();
        let unlock = [Unlock {
            id: "A".into(),
            at: None,
        }];
        for provider in [Provider::Steam, Provider::Gog] {
            store_progress(
                &conn,
                &state,
                0,
                provider,
                "5",
                (Origin::Account, &unlock),
                T0,
            )
            .unwrap();
        }
        account_changed(&state, &conn, Provider::Gog).unwrap();
        let progress = |p| load_cache(&conn, p, "5").unwrap().progress;
        assert_eq!(progress(Provider::Gog), None);
        assert_eq!(progress(Provider::Steam), Some(unlock.to_vec()));
    }
}
