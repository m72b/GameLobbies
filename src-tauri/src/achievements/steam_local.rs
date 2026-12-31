// Achievement progress from the Steam client's own files (`appcache\stats`), for games the Web API
// refuses (family sharing). Valve's binary KeyValues are only read, with size, depth and entry
// caps; anything unexpected reads as "no data". Account ids stay in this module: never logged,
// returned or stored.

use super::{Origin, Unlock};
use std::collections::{BTreeMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};

const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_DEPTH: usize = 16;
const MAX_NODES: usize = 500_000;
const STEAM_ID_BASE: u64 = 76_561_197_960_265_728;
const MIN_UNLOCK_SECONDS: i64 = 946_684_800;
const MAX_FUTURE_MS: i64 = 86_400_000;

#[derive(Debug, Clone, PartialEq)]
enum Node {
    Map(BTreeMap<String, Node>),
    Text(String),
    Int(i64),
    Other,
}

impl Node {
    fn number(&self, key: &str) -> Option<&Node> {
        match self {
            Node::Map(m) => m.get(key),
            _ => None,
        }
    }

    fn get(&self, key: &str) -> Option<&Node> {
        match self {
            Node::Map(m) => m.get(key).or_else(|| {
                m.iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(key))
                    .map(|(_, v)| v)
            }),
            _ => None,
        }
    }

    fn entries(&self) -> impl Iterator<Item = (&String, &Node)> {
        match self {
            Node::Map(m) => Some(m.iter()),
            _ => None,
        }
        .into_iter()
        .flatten()
    }

    fn int(&self) -> Option<i64> {
        match self {
            Node::Int(n) => Some(*n),
            Node::Text(s) => s.trim().parse().ok(),
            _ => None,
        }
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    nodes: usize,
}

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let end = self.at.checked_add(N)?;
        let out = self.bytes.get(self.at..end)?.try_into().ok()?;
        self.at = end;
        Some(out)
    }

    fn text(&mut self) -> Option<String> {
        let rest = self.bytes.get(self.at..)?;
        let len = rest.iter().position(|b| *b == 0)?;
        self.at += len + 1;
        Some(String::from_utf8_lossy(&rest[..len]).into_owned())
    }

    fn map(&mut self, depth: usize) -> Option<Node> {
        if depth > MAX_DEPTH {
            return None;
        }
        let mut out = BTreeMap::new();
        loop {
            if depth == 0 && self.at == self.bytes.len() {
                return Some(Node::Map(out));
            }
            let [kind] = self.take::<1>()?;
            if matches!(kind, 8 | 11) {
                return Some(Node::Map(out));
            }
            self.nodes += 1;
            if self.nodes > MAX_NODES {
                return None;
            }
            let key = self.text()?;
            let value = match kind {
                0 => self.map(depth + 1)?,
                1 => Node::Text(self.text()?),
                2 => Node::Int(i32::from_le_bytes(self.take()?).into()),
                3 | 4 | 6 => {
                    self.take::<4>()?;
                    Node::Other
                }
                7 | 10 => Node::Int(i64::from_le_bytes(self.take()?)),
                _ => return None,
            };
            out.insert(key, value);
        }
    }
}

fn parse(bytes: &[u8]) -> Option<Node> {
    Reader {
        bytes,
        at: 0,
        nodes: 0,
    }
    .map(0)
}

fn unlocks(schema: &[u8], user: &[u8], app_id: &str, now_ms: i64) -> Option<Vec<Unlock>> {
    let schema = parse(schema)?;
    let user = parse(user)?;
    let stats = schema.get(app_id)?.get("stats")?;
    let cache = user.get("cache")?;
    let mut out: Vec<Unlock> = Vec::new();
    let mut seen = HashSet::new();
    for (stat, definition) in stats.entries() {
        let Some(bits) = definition.get("bits") else {
            continue;
        };
        let Some(recorded) = cache.number(stat) else {
            continue;
        };
        let mask = recorded.get("data").and_then(Node::int).unwrap_or(0);
        for (bit, achievement) in bits.entries() {
            let Some(index) = bit.parse::<u32>().ok().filter(|b| *b < 32) else {
                continue;
            };
            let Some(Node::Text(id)) = achievement.get("name") else {
                continue;
            };
            if (mask >> index) & 1 == 0 || !super::steam::valid_api_name(id) || !seen.insert(id) {
                continue;
            }
            if out.len() >= super::steam::MAX_ENTRIES {
                return None;
            }
            let at = recorded
                .get("AchievementTimes")
                .and_then(|t| t.number(bit))
                .and_then(Node::int)
                .filter(|s| *s >= MIN_UNLOCK_SECONDS)
                .and_then(|s| s.checked_mul(1000))
                .filter(|ms| *ms <= now_ms.saturating_add(MAX_FUTURE_MS));
            out.push(Unlock { id: id.clone(), at });
        }
    }
    Some(out)
}

fn read(path: &Path) -> Option<Vec<u8>> {
    if !std::fs::symlink_metadata(path).ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= MAX_FILE_BYTES).then_some(bytes)
}

fn account_of(name: &str, app_id: &str) -> Option<u64> {
    let (account, app) = name
        .strip_prefix("UserGameStats_")?
        .strip_suffix(".bin")?
        .split_once('_')?;
    (app == app_id && account.bytes().all(|b| b.is_ascii_digit()))
        .then(|| account.parse().ok())
        .flatten()
}

pub fn progress(
    stats_dirs: &[PathBuf],
    steam_id: &str,
    app_id: &str,
    now_ms: i64,
) -> Option<(Origin, Vec<Unlock>)> {
    let own = steam_id.parse::<u64>().ok()?.checked_sub(STEAM_ID_BASE)?;
    let schema =
        |file: &Path| read(&file.with_file_name(format!("UserGameStatsSchema_{app_id}.bin")));
    let mut mine = Vec::new();
    let mut others = Vec::new();
    for entry in stats_dirs
        .iter()
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .flat_map(|entries| entries.flatten())
    {
        let Some(account) = account_of(&entry.file_name().to_string_lossy(), app_id) else {
            continue;
        };
        let modified = entry.metadata().ok().and_then(|m| m.modified().ok());
        let list = if account == own {
            &mut mine
        } else {
            &mut others
        };
        list.push((modified, entry.path()));
    }
    mine.sort_by(|a, b| b.cmp(a));
    others.sort_by(|a, b| b.cmp(a));
    if let Some((_, path)) = mine.first() {
        let list = unlocks(&schema(path)?, &read(path)?, app_id, now_ms)?;
        return Some((Origin::ThisPc, list));
    }
    others.iter().find_map(|(_, path)| {
        let list = unlocks(&schema(path)?, &read(path)?, app_id, now_ms)?;
        (!list.is_empty()).then_some((Origin::OtherAccount, list))
    })
}

#[cfg(test)]
#[path = "steam_local.tests.rs"]
pub(crate) mod tests;
