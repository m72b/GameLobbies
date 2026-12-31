// The community list of save locations: `save_community.jsonl.gz`, built by
// .github/scripts/save-list.mjs from the Ludusavi manifest (MIT; its licence is the file's first
// line, together with BloodShed's extra manifest (MIT)). It is bundled, never downloaded, and unpacked only for the moment of a lookup.
// A game is found by its store number. Paths are templates: a known base, then plain segments, where
// `*` stands for an account number or a changing name. A pattern or a single file means the folder
// that holds it, because a save location is always a folder; a path ending in `/` only counts when it
// is a folder itself. Links are never followed. Everything
// found here is only a suggestion: `save_detection` checks each folder with its guard and the user
// confirms it.

use crate::save_files as files;
use serde::Deserialize;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

static LIST: &[u8] = include_bytes!("save_community.jsonl.gz");
const MAX_ENTRIES: usize = 100_000;
const MAX_BRANCHES: usize = 256;
const MAX_MATCHES: usize = 16;

#[derive(Deserialize, Debug, Clone, Default)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    #[serde(rename = "t")]
    pub title: String,
    #[serde(rename = "s", default)]
    steam: Vec<String>,
    #[serde(rename = "g", default)]
    gog: Vec<String>,
    #[serde(rename = "p", default)]
    any: Vec<String>,
    #[serde(rename = "ps", default)]
    only_steam: Vec<String>,
    #[serde(rename = "pg", default)]
    only_gog: Vec<String>,
    #[serde(rename = "r", default)]
    pub registry: bool,
    #[serde(rename = "x", default)]
    pub second_list: bool,
    #[serde(rename = "o", default)]
    pub shared: bool,
}

impl Entry {
    fn ids(&self, store: &str) -> &[String] {
        match store {
            "steam" => &self.steam,
            "gog" => &self.gog,
            _ => &[],
        }
    }

    pub fn paths(&self, store: &str) -> impl Iterator<Item = &str> {
        let own = match store {
            "steam" => &self.only_steam[..],
            "gog" => &self.only_gog[..],
            _ => &[],
        };
        self.any.iter().chain(own).map(String::as_str)
    }
}

fn lines() -> impl Iterator<Item = String> {
    BufReader::new(flate2::read::GzDecoder::new(LIST))
        .lines()
        .map_while(Result::ok)
        .skip(1)
}

pub fn find(store: &str, app_id: &str) -> Vec<Entry> {
    if app_id.is_empty() || app_id.len() > 20 || !app_id.bytes().all(|b| b.is_ascii_digit()) {
        return Vec::new();
    }
    let quoted = format!("\"{app_id}\"");
    lines()
        .filter(|line| line.contains(&quoted))
        .filter_map(|line| serde_json::from_str::<Entry>(&line).ok())
        .filter(|entry| entry.ids(store).iter().any(|id| id == app_id))
        .collect()
}

fn plain_kind(path: &Path) -> Option<bool> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    (!files::is_link(&meta)).then_some(meta.is_dir())
}

fn children(dir: &Path, pattern: &str) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = entries
        .take(MAX_ENTRIES)
        .flatten()
        .filter(|e| files::name_matches(pattern, &e.file_name().to_string_lossy()))
        .map(|e| e.path())
        .collect();
    found.sort();
    found
}

pub fn resolve(base: &Path, rest: &str) -> (Vec<PathBuf>, bool) {
    let (rest, folder_only) = match rest.strip_suffix('/') {
        Some(rest) => (rest, true),
        None => (rest, false),
    };
    let segments: Vec<&str> = rest.split('/').collect();
    let mut current = vec![base.to_path_buf()];
    let mut cut = false;
    for (i, segment) in segments.iter().enumerate() {
        let last = i + 1 == segments.len();
        let most = if last { MAX_MATCHES } else { MAX_BRANCHES };
        if files::check_relative(&segment.replace('*', "x")).is_err() {
            return (Vec::new(), false);
        }
        let mut next: Vec<PathBuf> = Vec::new();
        for dir in &current {
            let paths = if segment.contains('*') {
                children(dir, segment)
            } else {
                vec![dir.join(segment)]
            };
            for path in paths {
                let folder = match plain_kind(&path) {
                    Some(true) => path,
                    Some(false) if last && !folder_only => dir.clone(),
                    _ => continue,
                };
                if next.contains(&folder) {
                    continue;
                }
                if next.len() >= most {
                    cut = true;
                    break;
                }
                next.push(folder);
            }
        }
        current = next;
    }
    (current, cut)
}

pub fn expected(base: &Path, rest: &str) -> Option<PathBuf> {
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    if rest.contains('*') || files::check_relative(rest).is_err() {
        return None;
    }
    let (parent, last) = rest.rsplit_once('/').unwrap_or(("", rest));
    match (Path::new(last).extension(), parent) {
        (None, _) => Some(files::join(base, rest)),
        (Some(_), "") => None,
        (Some(_), parent) => Some(files::join(base, parent)),
    }
}

#[cfg(test)]
#[path = "save_community.tests.rs"]
mod tests;
