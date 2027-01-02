// The heavier half of the Statistics page (`stats_details`, read-only): the games the user played,
// rated or finished ("your games") with their rating, genres, studios, release year and platform,
// the recorded sessions, and the counts and averages built from them. Genres, studios and release
// dates come from the stored IGDB details, else from the stored Wikidata details; series and the
// developers' countries only from IGDB. Nothing is fetched.
// Linked games are one row in `games`, so they count once. Anything stored that can't be read is
// treated as missing. Grouping by month, day and year happens in the renderer, in local time.

use crate::state::AppState;
use crate::types::{Game, GameRoute};
use crate::{catalog, db, launchers, notes, stats};
use anyhow::Result;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use tauri::State;

const PC: &str = "PC";
const PLAYSTATION: &str = "PlayStation";
const MIN_YEAR: i32 = 1950;
const MAX_YEAR: i32 = 2100;
const MAX_NAMES: usize = 12;
const MIN_SERIES: usize = 2;

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct StatsGame {
    pub id: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover: Option<String>,
    pub seconds: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rating: Option<f64>,
    pub genres: Vec<String>,
    pub developers: Vec<String>,
    pub publishers: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub year: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
    pub finished: u32,
    pub series: Vec<String>,
    /// ISO 3166-1 numeric codes of the developers' countries.
    pub countries: Vec<u16>,
}

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Ratings {
    /// Games per rating, from 0.5 stars (index 0) to 5 stars (index 9).
    pub counts: Vec<usize>,
    pub rated: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub average: Option<f64>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GroupStat {
    pub name: String,
    pub games: usize,
    pub rated: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub average: Option<f64>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CountryStat {
    pub code: u16,
    pub games: usize,
    pub rated: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub average: Option<f64>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DecadeStat {
    pub decade: i32,
    pub games: usize,
    pub rated: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub average: Option<f64>,
}

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct StatsDetails {
    pub include_hidden: bool,
    pub games: Vec<StatsGame>,
    /// `[index into games, startedAt ms, seconds]`, oldest first; sessions with time only.
    pub sessions: Vec<[i64; 3]>,
    pub ratings: Ratings,
    pub genres: Vec<GroupStat>,
    pub developers: Vec<GroupStat>,
    pub publishers: Vec<GroupStat>,
    pub platforms: Vec<GroupStat>,
    pub platform_unknown: usize,
    pub decades: Vec<DecadeStat>,
    /// Your games with at least one genre, developer, publisher or release year known.
    pub with_genres: usize,
    pub with_developers: usize,
    pub with_publishers: usize,
    pub with_year: usize,
    /// Series with at least `MIN_SERIES` of your games, and the countries of the developers.
    pub series: Vec<GroupStat>,
    pub countries: Vec<CountryStat>,
    pub with_series: usize,
    pub with_countries: usize,
    /// Your games with IGDB details stored before series and countries were asked for.
    pub older_details: usize,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct IgdbPart {
    genres: Vec<serde_json::Value>,
    developers: Vec<serde_json::Value>,
    publishers: Vec<serde_json::Value>,
    release_date: Option<serde_json::Value>,
    series: Vec<serde_json::Value>,
    developer_countries: Vec<serde_json::Value>,
    shape: Option<serde_json::Value>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct WikiPart {
    genres: Vec<serde_json::Value>,
    developers: Vec<serde_json::Value>,
    publishers: Vec<serde_json::Value>,
    release: Option<serde_json::Value>,
}

#[derive(Default)]
struct Facts {
    genres: Vec<String>,
    developers: Vec<String>,
    publishers: Vec<String>,
    year: Option<i32>,
    series: Vec<String>,
    countries: Vec<u16>,
    older: bool,
}

/// Genre names that clearly mean the same genre, merged into IGDB's name (lower case in, as shown out).
const SAME_GENRE: &[(&str, &str)] = &[
    ("adventure game", "Adventure"),
    ("adventure video game", "Adventure"),
    ("adventure", "Adventure"),
    ("role-playing video game", "Role-playing (RPG)"),
    ("role-playing game", "Role-playing (RPG)"),
    ("role-playing", "Role-playing (RPG)"),
    ("rpg", "Role-playing (RPG)"),
    ("role-playing (rpg)", "Role-playing (RPG)"),
    ("platform game", "Platform"),
    ("platformer", "Platform"),
    ("platform", "Platform"),
    ("puzzle video game", "Puzzle"),
    ("puzzle game", "Puzzle"),
    ("puzzle", "Puzzle"),
    ("racing video game", "Racing"),
    ("racing game", "Racing"),
    ("racing", "Racing"),
    ("simulation video game", "Simulator"),
    ("simulation game", "Simulator"),
    ("simulator", "Simulator"),
    ("sports video game", "Sport"),
    ("sports game", "Sport"),
    ("sport", "Sport"),
    ("strategy video game", "Strategy"),
    ("strategy game", "Strategy"),
    ("strategy", "Strategy"),
    ("real-time strategy", "Real Time Strategy (RTS)"),
    ("real-time strategy game", "Real Time Strategy (RTS)"),
    ("real time strategy (rts)", "Real Time Strategy (RTS)"),
    ("turn-based strategy", "Turn-based strategy (TBS)"),
    ("turn-based strategy game", "Turn-based strategy (TBS)"),
    (
        "turn-based strategy video game",
        "Turn-based strategy (TBS)",
    ),
    ("turn-based strategy (tbs)", "Turn-based strategy (TBS)"),
    ("fighting game", "Fighting"),
    ("fighting video game", "Fighting"),
    ("fighting", "Fighting"),
    ("shooter game", "Shooter"),
    ("shooter video game", "Shooter"),
    ("shooter", "Shooter"),
    ("music video game", "Music"),
    ("music game", "Music"),
    ("rhythm game", "Music"),
    ("music", "Music"),
    ("visual novel", "Visual Novel"),
    ("point-and-click adventure game", "Point-and-click"),
    ("point-and-click", "Point-and-click"),
    ("hack and slash", "Hack and slash/Beat 'em up"),
    ("beat 'em up", "Hack and slash/Beat 'em up"),
    ("hack and slash/beat 'em up", "Hack and slash/Beat 'em up"),
    ("indie game", "Indie"),
    ("independent video game", "Indie"),
    ("indie", "Indie"),
    ("arcade game", "Arcade"),
    ("arcade video game", "Arcade"),
    ("arcade", "Arcade"),
    ("multiplayer online battle arena", "MOBA"),
    ("moba", "MOBA"),
    ("quiz", "Quiz/Trivia"),
    ("trivia game", "Quiz/Trivia"),
    ("quiz/trivia", "Quiz/Trivia"),
    ("card game", "Card & Board Game"),
    ("board game", "Card & Board Game"),
    ("digital card game", "Card & Board Game"),
    ("card & board game", "Card & Board Game"),
    ("pinball video game", "Pinball"),
    ("pinball", "Pinball"),
    ("tactical", "Tactical"),
];

pub fn genre_name(raw: &str) -> String {
    let lower = raw.to_lowercase();
    SAME_GENRE
        .iter()
        .find(|(from, _)| *from == lower)
        .map_or_else(|| raw.to_string(), |(_, to)| (*to).to_string())
}

/// Cleaned, merged and without repeats (ignoring case); at most `MAX_NAMES`.
fn names(items: &[serde_json::Value], merge: bool) -> Vec<String> {
    let mut seen = HashSet::new();
    items
        .iter()
        .filter_map(|v| v.as_str())
        .filter_map(crate::igdb::clean_name)
        .map(|n| if merge { genre_name(&n) } else { n })
        .filter(|n| seen.insert(n.to_lowercase()))
        .take(MAX_NAMES)
        .collect()
}

fn sane_year(year: i64) -> Option<i32> {
    i32::try_from(year)
        .ok()
        .filter(|y| (MIN_YEAR..=MAX_YEAR).contains(y))
}

/// The UTC year of a time in milliseconds.
pub fn year_of_ms(ms: i64) -> Option<i32> {
    let days = ms.div_euclid(86_400_000);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    sane_year(yoe + era * 400 + i64::from(month <= 2))
}

fn year_of_text(text: &str) -> Option<i32> {
    let digits = text.get(..4)?;
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    sane_year(digits.parse().ok()?)
}

fn igdb_facts(json: &str) -> Facts {
    let Ok(part) = serde_json::from_str::<IgdbPart>(json) else {
        return Facts::default();
    };
    Facts {
        genres: names(&part.genres, true),
        developers: names(&part.developers, false),
        publishers: names(&part.publishers, false),
        year: part
            .release_date
            .and_then(|v| v.as_i64())
            .and_then(year_of_ms),
        series: names(&part.series, false),
        countries: countries(&part.developer_countries),
        older: part
            .shape
            .and_then(|v| v.as_u64())
            .is_none_or(|s| s < u64::from(crate::igdb::CACHE_SHAPE)),
    }
}

/// ISO 3166-1 numeric codes (1 to 999), without repeats; at most `MAX_NAMES`.
fn countries(items: &[serde_json::Value]) -> Vec<u16> {
    let mut seen = HashSet::new();
    items
        .iter()
        .filter_map(|v| v.as_u64())
        .filter(|c| (1..=999).contains(c))
        .map(|c| c as u16)
        .filter(|c| seen.insert(*c))
        .take(MAX_NAMES)
        .collect()
}

fn wiki_facts(json: &str) -> Facts {
    let Ok(part) = serde_json::from_str::<WikiPart>(json) else {
        return Facts::default();
    };
    Facts {
        genres: names(&part.genres, true),
        developers: names(&part.developers, false),
        publishers: names(&part.publishers, false),
        year: part
            .release
            .as_ref()
            .and_then(|v| v.as_str())
            .and_then(year_of_text),
        ..Default::default()
    }
}

/// IGDB first, field by field; Wikidata fills what IGDB leaves empty.
fn combine(igdb: Facts, wiki: Facts) -> Facts {
    let pick = |a: Vec<String>, b: Vec<String>| if a.is_empty() { b } else { a };
    Facts {
        genres: pick(igdb.genres, wiki.genres),
        developers: pick(igdb.developers, wiki.developers),
        publishers: pick(igdb.publishers, wiki.publishers),
        year: igdb.year.or(wiki.year),
        series: igdb.series,
        countries: igdb.countries,
        older: igdb.older,
    }
}

enum RoutePlatform {
    Known(String),
    Unknown,
}

fn route_platform(route: &GameRoute) -> RoutePlatform {
    if let Some(system) = route.system.as_deref().filter(|s| !s.is_empty()) {
        return match catalog::system(system) {
            Some(s) => RoutePlatform::Known(s.name.to_string()),
            None if system == catalog::PC => RoutePlatform::Known(PC.into()),
            None => RoutePlatform::Unknown,
        };
    }
    match route.source_id.as_str() {
        "playstation-account" => RoutePlatform::Known(PLAYSTATION.into()),
        crate::local::ROM_SOURCE => RoutePlatform::Unknown,
        // A launcher of the user's own may be an emulator; without a system it is not known.
        _ if launchers::route_launcher(route).is_some() => RoutePlatform::Unknown,
        _ => RoutePlatform::Known(PC.into()),
    }
}

/// The platform of a game when every way to play it is on the same one; otherwise unknown.
pub fn game_platform(game: &Game) -> Option<String> {
    let mut found: Option<String> = None;
    for route in &game.routes {
        match route_platform(route) {
            RoutePlatform::Unknown => return None,
            RoutePlatform::Known(name) => match &found {
                Some(seen) if *seen != name => return None,
                _ => found = Some(name),
            },
        }
    }
    found
}

fn rating_index(rating: f64) -> Option<usize> {
    notes::valid_rating(rating)
        .ok()
        .map(|r| (r * 2.0) as usize - 1)
}

fn average(sum: f64, count: usize) -> Option<f64> {
    (count > 0).then(|| (sum / count as f64 * 100.0).round() / 100.0)
}

#[derive(Default)]
struct Tally {
    name: String,
    games: usize,
    rated: usize,
    sum: f64,
}

impl Tally {
    fn add(&mut self, rating: Option<f64>) {
        self.games += 1;
        if let Some(r) = rating {
            self.rated += 1;
            self.sum += r;
        }
    }
}

fn group<'a>(
    games: &'a [StatsGame],
    names_of: impl Fn(&'a StatsGame) -> &'a [String],
) -> Vec<GroupStat> {
    let mut by_key: HashMap<String, Tally> = HashMap::new();
    for game in games {
        for name in names_of(game) {
            by_key
                .entry(name.to_lowercase())
                .or_insert_with(|| Tally {
                    name: name.clone(),
                    ..Default::default()
                })
                .add(game.rating);
        }
    }
    let mut out: Vec<GroupStat> = by_key
        .into_values()
        .map(|t| GroupStat {
            average: average(t.sum, t.rated),
            name: t.name,
            games: t.games,
            rated: t.rated,
        })
        .collect();
    out.sort_by(|a, b| {
        b.games
            .cmp(&a.games)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    out
}

/// A collection and a franchise often hold the same games under two names; the name that comes first
/// in the games' own list stays.
fn drop_same_series(series: &mut Vec<GroupStat>, games: &[StatsGame]) {
    let mut members: HashMap<String, (usize, Vec<usize>)> = HashMap::new();
    for (i, game) in games.iter().enumerate() {
        for (place, name) in game.series.iter().enumerate() {
            let entry = members
                .entry(name.to_lowercase())
                .or_insert((place, vec![]));
            entry.1.push(i);
        }
    }
    let mut best: HashMap<&[usize], usize> = HashMap::new();
    for (place, list) in members.values() {
        let seen = best.entry(list).or_insert(*place);
        *seen = (*seen).min(*place);
    }
    series.retain(|s| {
        let (place, list) = &members[&s.name.to_lowercase()];
        best[list.as_slice()] == *place
    });
}

fn string_rows(conn: &Connection, sql: &str) -> Result<HashMap<String, String>> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .filter_map(|row| row.ok())
        .collect();
    Ok(rows)
}

pub fn details(conn: &Connection, include_hidden: bool) -> Result<StatsDetails> {
    let all = db::all_games(conn)?;
    let store = stats::app_playtime(conn)?;
    let ratings: HashMap<String, f64> = conn
        .prepare("SELECT gameId,rating FROM game_notes WHERE rating IS NOT NULL")?
        .query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Option<f64>>(1)?))
        })?
        .filter_map(|row| row.ok())
        .filter_map(|(id, r)| r.filter(|r| rating_index(*r).is_some()).map(|r| (id, r)))
        .collect();
    let mut finished: HashMap<String, u32> = HashMap::new();
    for id in conn
        .prepare("SELECT gameId FROM game_completions WHERE outcome='completed'")?
        .query_map([], |r| r.get::<_, String>(0))?
        .filter_map(|row| row.ok())
    {
        *finished.entry(id).or_default() += 1;
    }
    let completed_status: HashSet<String> = conn
        .prepare("SELECT gameId FROM game_status WHERE status='completed'")?
        .query_map([], |r| r.get::<_, String>(0))?
        .filter_map(|row| row.ok())
        .collect();
    let mut raw_sessions: Vec<(String, i64, i64)> = conn
        .prepare("SELECT gameId,startedAt,seconds FROM play_sessions ORDER BY startedAt,id")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .filter_map(|row| row.ok())
        .collect();
    let with_sessions: HashSet<&str> = raw_sessions.iter().map(|s| s.0.as_str()).collect();
    let igdb = string_rows(
        conn,
        "SELECT gameId,json FROM game_metadata WHERE json IS NOT NULL",
    )?;
    let wiki = string_rows(
        conn,
        "SELECT gameId,json FROM wikimedia_match WHERE status='matched' AND json IS NOT NULL",
    )?;

    let mut out = StatsDetails {
        include_hidden,
        ..Default::default()
    };
    for game in all.iter().filter(|g| include_hidden || !g.hidden) {
        let tracked = stats::tracked_seconds(game);
        let seconds = tracked.max(stats::store_time(game, &store).map_or(0, |(s, _)| s));
        let rating = ratings.get(&game.id).copied();
        let done = finished.get(&game.id).copied().unwrap_or(0);
        let played =
            seconds > 0 || game.last_played.is_some() || with_sessions.contains(game.id.as_str());
        if !(played || rating.is_some() || done > 0 || completed_status.contains(&game.id)) {
            continue;
        }
        let facts = combine(
            igdb.get(&game.id)
                .map(|j| igdb_facts(j))
                .unwrap_or_default(),
            wiki.get(&game.id)
                .map(|j| wiki_facts(j))
                .unwrap_or_default(),
        );
        out.games.push(StatsGame {
            id: game.id.clone(),
            title: game.title.clone(),
            cover: game.cover.clone(),
            seconds,
            rating,
            genres: facts.genres,
            developers: facts.developers,
            publishers: facts.publishers,
            year: facts.year,
            platform: game_platform(game),
            finished: done,
            series: facts.series,
            countries: facts.countries,
        });
        out.older_details += usize::from(facts.older);
    }

    let index: HashMap<&str, i64> = out
        .games
        .iter()
        .enumerate()
        .map(|(i, g)| (g.id.as_str(), i as i64))
        .collect();
    out.sessions = raw_sessions
        .drain(..)
        .filter(|(_, started, seconds)| *started > 0 && *seconds > 0)
        .filter_map(|(id, started, seconds)| index.get(id.as_str()).map(|i| [*i, started, seconds]))
        .collect();

    let mut counts = vec![0usize; 10];
    let mut sum = 0.0;
    for rating in out.games.iter().filter_map(|g| g.rating) {
        if let Some(i) = rating_index(rating) {
            counts[i] += 1;
            sum += rating;
        }
    }
    let rated = counts.iter().sum();
    out.ratings = Ratings {
        counts,
        rated,
        average: average(sum, rated),
    };

    out.genres = group(&out.games, |g| &g.genres);
    out.developers = group(&out.games, |g| &g.developers);
    out.publishers = group(&out.games, |g| &g.publishers);
    out.platforms = group(&out.games, |g| g.platform.as_slice());
    out.platform_unknown = out.games.iter().filter(|g| g.platform.is_none()).count();
    out.with_genres = out.games.iter().filter(|g| !g.genres.is_empty()).count();
    out.with_developers = out
        .games
        .iter()
        .filter(|g| !g.developers.is_empty())
        .count();
    out.with_publishers = out
        .games
        .iter()
        .filter(|g| !g.publishers.is_empty())
        .count();
    out.with_year = out.games.iter().filter(|g| g.year.is_some()).count();
    out.series = group(&out.games, |g| &g.series);
    out.series.retain(|s| s.games >= MIN_SERIES);
    drop_same_series(&mut out.series, &out.games);
    out.with_series = out.games.iter().filter(|g| !g.series.is_empty()).count();
    out.with_countries = out.games.iter().filter(|g| !g.countries.is_empty()).count();
    let mut by_country: HashMap<u16, Tally> = HashMap::new();
    for game in &out.games {
        for code in &game.countries {
            by_country.entry(*code).or_default().add(game.rating);
        }
    }
    out.countries = by_country
        .into_iter()
        .map(|(code, t)| CountryStat {
            code,
            games: t.games,
            rated: t.rated,
            average: average(t.sum, t.rated),
        })
        .collect();
    out.countries
        .sort_by(|a, b| b.games.cmp(&a.games).then(a.code.cmp(&b.code)));

    let mut decades: HashMap<i32, Tally> = HashMap::new();
    for game in &out.games {
        if let Some(year) = game.year {
            decades
                .entry(year - year.rem_euclid(10))
                .or_default()
                .add(game.rating);
        }
    }
    out.decades = decades
        .into_iter()
        .map(|(decade, t)| DecadeStat {
            decade,
            games: t.games,
            rated: t.rated,
            average: average(t.sum, t.rated),
        })
        .collect();
    out.decades.sort_by_key(|d| std::cmp::Reverse(d.decade));
    Ok(out)
}

#[tauri::command]
pub async fn stats_details(
    state: State<'_, AppState>,
    include_hidden: bool,
) -> Result<StatsDetails, String> {
    details(&state.db.lock(), include_hidden).map_err(|e| format!("{e:#}"))
}

#[cfg(test)]
#[path = "stats_details.tests.rs"]
mod tests;
