// Store library importers. Each returns normalized games with one or more launch routes.

pub mod clients;
pub mod epic;
pub mod gog;
pub mod registry;
pub mod steam;
pub mod xbox;

use crate::types::{Game, GameRoute};
use std::collections::{BTreeMap, VecDeque};
use std::path::Path;

pub fn single_route_game(
    id: String,
    title: String,
    store: &str,
    cover: Option<String>,
    route: GameRoute,
) -> Game {
    Game {
        id,
        title,
        cover: cover.clone(),
        default_cover: cover,
        store: store.into(),
        routes: vec![route],
        ..Default::default()
    }
}

pub fn states(source: &str, installed: bool) -> Option<BTreeMap<String, bool>> {
    Some([(source.to_string(), installed)].into())
}

const REDIST_DIRS: [&str; 8] = [
    "_commonredist",
    "commonredist",
    "redist",
    "redistributables",
    "directx",
    "dotnet",
    "vcredist",
    "__installer",
];
const MAX_SEARCH_DEPTH: usize = 6;
const MAX_SEARCH_ENTRIES: usize = 4000;

fn is_launchable_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return false;
    };
    if !matches!(ext, "exe" | "bat" | "cmd" | "lnk" | "com") {
        return false;
    }
    !["unins", "vc_redist", "vcredist", "dxsetup", "dotnet", "ndp"]
        .iter()
        .any(|prefix| stem.starts_with(prefix))
}

pub fn has_launchable(dir: &Path) -> bool {
    let mut queue = VecDeque::from([(dir.to_path_buf(), 0usize)]);
    let mut seen = 0usize;
    let mut truncated = false;
    while let Some((current, depth)) = queue.pop_front() {
        let Ok(read) = std::fs::read_dir(&current) else {
            return true;
        };
        for entry in read {
            let Ok(entry) = entry else {
                return true;
            };
            let Ok(kind) = entry.file_type() else {
                return true;
            };
            seen += 1;
            if seen > MAX_SEARCH_ENTRIES {
                return true;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if kind.is_file() {
                if is_launchable_name(&name) {
                    return true;
                }
            } else if kind.is_dir() && !REDIST_DIRS.contains(&name.to_ascii_lowercase().as_str()) {
                if depth < MAX_SEARCH_DEPTH {
                    queue.push_back((entry.path(), depth + 1));
                } else {
                    truncated = true;
                }
            }
        }
    }
    truncated
}

#[cfg(test)]
#[path = "mod.tests.rs"]
mod tests;
