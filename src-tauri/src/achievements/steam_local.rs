//! Progress from the Steam client's own files, for games Steam's Web API won't answer for.
//!
//! For a game borrowed through family sharing the Web API says "Profile is not public" even when
//! everything is public. The Steam client on this PC still keeps the progress of every account
//! that ran the game here, in `<steam>\appcache\stats`:
//!
//! - `UserGameStatsSchema_<app>.bin`: which bit of which stat is which achievement;
//! - `UserGameStats_<account>_<app>.bin`: those stats for one account, with unlock times.
//!
//! Both are Valve's binary KeyValues. They are only read, never written, with a size, depth and
//! entry cap; anything unexpected reads as "no data". The user's own account comes first. Only
//! when it never ran the game here is another account's progress used, and the view says so.
//! Account ids stay in this module: they are never logged, returned or stored.

use super::{Origin, Unlock};
use std::collections::{BTreeMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};

const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_DEPTH: usize = 16;
const MAX_NODES: usize = 500_000;
/// `SteamID64 - account id` for individual accounts.
const STEAM_ID_BASE: u64 = 76_561_197_960_265_728;
/// 2000-01-01 in unix seconds.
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
    /// A stat or bit number, spelled the same in both files.
    fn number(&self, key: &str) -> Option<&Node> {
        match self {
            Node::Map(m) => m.get(key),
            _ => None,
        }
    }

    fn get(&self, key: &str) -> Option<&Node> {
        match self {
            // Steam is not consistent about the case of its keys.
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
            // The end of the file closes the outermost map.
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
                // Float, pointer and colour: not needed, but their size is.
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

/// The unlocked achievements in a user stats file, by the api names the schema file gives.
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

/// A regular file (not a link) of at most [`MAX_FILE_BYTES`].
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

/// The account in `UserGameStats_<account>_<app>.bin`.
fn account_of(name: &str, app_id: &str) -> Option<u64> {
    let (account, app) = name
        .strip_prefix("UserGameStats_")?
        .strip_suffix(".bin")?
        .split_once('_')?;
    (app == app_id && account.bytes().all(|b| b.is_ascii_digit()))
        .then(|| account.parse().ok())
        .flatten()
}

/// What the Steam client recorded for `app_id` on this PC: the progress of the account
/// `steam_id`, else (when that account never ran the game here) of the account that ran it last.
/// `stats_dirs` are `appcache\stats` folders. `app_id` is a validated number.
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
    // The newest first: an old Steam folder may have been left behind.
    mine.sort_by(|a, b| b.cmp(a));
    others.sort_by(|a, b| b.cmp(a));
    if let Some((_, path)) = mine.first() {
        // Also when it can't be read: another account never stands in for the own one.
        let list = unlocks(&schema(path)?, &read(path)?, app_id, now_ms)?;
        return Some((Origin::ThisPc, list));
    }
    others.iter().find_map(|(_, path)| {
        let list = unlocks(&schema(path)?, &read(path)?, app_id, now_ms)?;
        (!list.is_empty()).then_some((Origin::OtherAccount, list))
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000_000;
    pub(crate) const STEAM_ID: &str = "76561197960287930";
    pub(crate) const OWN: u64 = 22_202;

    pub(crate) struct TempDir(pub PathBuf);
    impl TempDir {
        pub(crate) fn new() -> Self {
            let dir = std::env::temp_dir()
                .join(format!("game-lobby-steam-stats-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn map(key: &str, inner: &[u8]) -> Vec<u8> {
        [&[0], key.as_bytes(), &[0], inner, &[8]].concat()
    }
    fn text(key: &str, value: &str) -> Vec<u8> {
        [&[1], key.as_bytes(), &[0], value.as_bytes(), &[0]].concat()
    }
    fn int(key: &str, value: i32) -> Vec<u8> {
        [&[2], key.as_bytes(), &[0], &value.to_le_bytes()[..]].concat()
    }

    /// Stat 1 holds A1 to A3 in bits 0 to 2, stat 5 holds B in bit 31.
    pub(crate) fn schema(app: &str) -> Vec<u8> {
        let bit = |i: &str, name: &str| map(i, &text("name", name));
        let one = [bit("0", "A1"), bit("1", "A2"), bit("2", "A3")].concat();
        let stats = [
            map(
                "1",
                &[text("type", "ACHIEVEMENTS"), map("bits", &one)].concat(),
            ),
            map("2", &text("type", "INT")),
            map("5", &map("bits", &bit("31", "B"))),
        ]
        .concat();
        let inner = [text("gamename", "X"), map("stats", &stats)].concat();
        [map(app, &inner), vec![8]].concat()
    }

    pub(crate) fn user(mask: i32, times: &[(&str, i32)]) -> Vec<u8> {
        let times: Vec<u8> = times.iter().flat_map(|(b, t)| int(b, *t)).collect();
        let one = [int("data", mask), map("AchievementTimes", &times)].concat();
        let cache = [
            int("crc", -5),
            map("1", &one),
            map("5", &int("data", i32::MIN)),
        ]
        .concat();
        [map("cache", &cache), vec![8]].concat()
    }

    pub(crate) fn empty_user() -> Vec<u8> {
        [map("cache", &int("crc", 0)), vec![8]].concat()
    }

    fn put(dir: &Path, name: &str, bytes: &[u8]) {
        std::fs::write(dir.join(name), bytes).unwrap();
    }

    fn unlock(id: &str, at: Option<i64>) -> Unlock {
        Unlock { id: id.into(), at }
    }

    #[test]
    fn bits_and_times_become_unlocks() {
        let got = unlocks(
            &schema("620"),
            &user(
                0b101,
                &[("0", 1_700_000_000), ("1", 1_700_000_001), ("2", 5)],
            ),
            "620",
            NOW,
        )
        .unwrap();
        // A2 has a time but its bit is not set; A3 has no believable time; B uses the sign bit.
        assert_eq!(
            got,
            [
                unlock("A1", Some(1_700_000_000_000)),
                unlock("A3", None),
                unlock("B", None)
            ]
        );
        assert_eq!(
            unlocks(&schema("620"), &empty_user(), "620", NOW),
            Some(Vec::new())
        );
        assert_eq!(unlocks(&schema("620"), &empty_user(), "621", NOW), None);
    }

    #[test]
    fn damaged_files_are_no_data() {
        let (good, mine) = (schema("620"), user(1, &[]));
        for cut in 1..good.len() - 2 {
            assert_eq!(unlocks(&good[..cut], &mine, "620", NOW), None, "{cut}");
        }
        assert_eq!(unlocks(&good, b"\x63nonsense", "620", NOW), None);
        assert_eq!(unlocks(b"", b"", "620", NOW), None);
        // Endless nesting stops at the depth cap.
        assert_eq!(parse(&b"\0a\0".repeat(100_000)), None);
    }

    #[test]
    fn the_own_account_comes_first_and_another_one_is_marked() {
        let tmp = TempDir::new();
        let dirs = [tmp.0.join("missing"), tmp.0.clone()];
        let ask = || progress(&dirs, STEAM_ID, "620", NOW);
        assert_eq!(ask(), None);
        put(&tmp.0, "UserGameStatsSchema_620.bin", &schema("620"));
        assert_eq!(ask(), None);
        // Other apps, other files and accounts without anything unlocked don't count.
        put(&tmp.0, "UserGameStats_7_6200.bin", &user(1, &[]));
        put(&tmp.0, "UserGameStats_x_620.bin", &user(1, &[]));
        put(&tmp.0, "UserGameStats_8_620.bin", &empty_user());
        assert_eq!(ask(), None);
        put(&tmp.0, "UserGameStats_9_620.bin", &user(2, &[]));
        let (origin, list) = ask().unwrap();
        assert_eq!((origin, list[0].id.as_str()), (Origin::OtherAccount, "A2"));
        // The own account wins, also with nothing unlocked.
        let own = format!("UserGameStats_{OWN}_620.bin");
        put(&tmp.0, &own, &empty_user());
        assert_eq!(ask(), Some((Origin::ThisPc, Vec::new())));
        put(&tmp.0, &own, &user(1, &[]));
        let (origin, list) = ask().unwrap();
        assert_eq!((origin, list[0].id.as_str()), (Origin::ThisPc, "A1"));
        // A damaged own file is no data, not a reason to show somebody else's.
        put(&tmp.0, &own, b"damaged");
        assert_eq!(ask(), None);
    }

    #[test]
    fn the_own_account_wins_over_others_in_every_steam_folder() {
        let (old, real) = (TempDir::new(), TempDir::new());
        for dir in [&old.0, &real.0] {
            put(dir, "UserGameStatsSchema_620.bin", &schema("620"));
        }
        put(&old.0, "UserGameStats_9_620.bin", &user(2, &[]));
        put(
            &real.0,
            &format!("UserGameStats_{OWN}_620.bin"),
            &user(1, &[]),
        );
        let dirs = [old.0.clone(), real.0.clone()];
        let (origin, list) = progress(&dirs, STEAM_ID, "620", NOW).unwrap();
        assert_eq!((origin, list[0].id.as_str()), (Origin::ThisPc, "A1"));
    }
}
