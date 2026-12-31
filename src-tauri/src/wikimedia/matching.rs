// Choosing the Wikidata item for a library game (pure): external ids first, an edition stands for
// its game, then an exact normalized title search; anything ambiguous is offered to the user.
// Nothing is guessed.

use super::parse::Entity;
use std::collections::HashMap;

pub const GAME_CLASSES: [&str; 5] = ["Q7889", "Q865493", "Q61456428", "Q16070115", EDITION];
pub const EDITION: &str = "Q60997816";

pub fn platform_item(system: &str) -> Option<&'static str> {
    Some(match system {
        "pc" => "Q1406",
        "ps3" => "Q10683",
        "psvita" => "Q188808",
        "psp" => "Q170325",
        "n3ds" => "Q203597",
        "nds" => "Q170323",
        "wiiu" => "Q56942",
        "wii" => "Q8079",
        "gc" => "Q182172",
        "snes" => "Q183259",
        "nes" => "Q172742",
        "gb" => "Q186437",
        "gbc" => "Q203992",
        "n64" => "Q184839",
        _ => return None,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    Match(String),
    Ambiguous(Vec<String>),
    None,
}

pub fn is_game(entity: &Entity) -> bool {
    entity
        .classes
        .iter()
        .any(|c| GAME_CLASSES.contains(&c.as_str()))
}

pub fn edition_base(entity: &Entity) -> Option<&str> {
    (entity.classes.iter().any(|c| c == EDITION) && entity.edition_of.len() == 1)
        .then(|| entity.edition_of[0].as_str())
}

pub fn resolve<'a>(qid: &'a str, entities: &'a HashMap<String, Entity>) -> &'a str {
    entities
        .get(qid)
        .and_then(edition_base)
        .filter(|base| entities.get(*base).is_some_and(is_game))
        .unwrap_or(qid)
}

fn dedup(list: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for q in list {
        if !out.contains(&q) {
            out.push(q);
        }
    }
    out
}

pub fn pick_by_ids(hits: &[String], entities: &HashMap<String, Entity>) -> Decision {
    let games: Vec<&String> = hits
        .iter()
        .filter(|q| entities.get(*q).is_none_or(is_game))
        .collect();
    let resolved = dedup(
        games
            .iter()
            .map(|q| resolve(q, entities).to_string())
            .collect(),
    );
    match resolved.len() {
        0 => Decision::None,
        1 => Decision::Match(resolved[0].clone()),
        _ => Decision::Ambiguous(resolved),
    }
}

const ROMAN: [(&str, &str); 8] = [
    ("ii", "2"),
    ("iii", "3"),
    ("iv", "4"),
    ("v", "5"),
    ("vi", "6"),
    ("vii", "7"),
    ("viii", "8"),
    ("ix", "9"),
];

pub fn norm_title(title: &str) -> String {
    let cleaned = crate::igdb::clean_title(title).unwrap_or_else(|| title.to_string());
    let lower = cleaned.to_lowercase().replace('&', " and ");
    let words: Vec<String> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| {
            ROMAN
                .iter()
                .find(|(r, _)| *r == w)
                .map_or(w.to_string(), |(_, d)| d.to_string())
        })
        .collect();
    let words = match words.first().map(String::as_str) {
        Some("the") if words.len() > 1 => &words[1..],
        _ => &words[..],
    };
    words.concat()
}

fn names(entity: &Entity) -> impl Iterator<Item = &String> {
    entity.label.iter().chain(entity.aliases.iter())
}

pub fn pick_by_title(
    title: &str,
    hits: &[String],
    entities: &HashMap<String, Entity>,
    platform: Option<&str>,
    year: Option<i32>,
) -> Decision {
    let wanted = norm_title(title);
    if wanted.is_empty() {
        return Decision::None;
    }
    let exact = dedup(
        hits.iter()
            .filter_map(|q| entities.get(q))
            .filter(|e| is_game(e))
            .filter(|e| names(e).any(|n| norm_title(n) == wanted))
            .map(|e| resolve(&e.qid, entities).to_string())
            .collect(),
    );
    narrow(exact, entities, platform, year)
}

fn narrow(
    candidates: Vec<String>,
    entities: &HashMap<String, Entity>,
    platform: Option<&str>,
    year: Option<i32>,
) -> Decision {
    match candidates.len() {
        0 => return Decision::None,
        1 => return Decision::Match(candidates[0].clone()),
        _ => {}
    }
    let mut left = candidates.clone();
    if let Some(p) = platform {
        let on: Vec<String> = left
            .iter()
            .filter(|q| {
                entities
                    .get(*q)
                    .is_some_and(|e| e.platforms.iter().any(|x| x == p))
            })
            .cloned()
            .collect();
        if !on.is_empty() {
            left = on;
        }
    }
    if left.len() > 1 {
        if let Some(y) = year {
            let same: Vec<String> = left
                .iter()
                .filter(|q| {
                    entities
                        .get(*q)
                        .and_then(|e| e.release.as_ref())
                        .is_some_and(|r| r.year == y)
                })
                .cloned()
                .collect();
            if !same.is_empty() {
                left = same;
            }
        }
    }
    if left.len() == 1 {
        Decision::Match(left[0].clone())
    } else {
        Decision::Ambiguous(candidates)
    }
}

#[cfg(test)]
#[path = "matching.tests.rs"]
mod tests;
