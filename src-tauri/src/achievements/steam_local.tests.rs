use super::*;

const NOW: i64 = 1_800_000_000_000;
pub(crate) const STEAM_ID: &str = "76561197960287930";
pub(crate) const OWN: u64 = 22_202;

pub(crate) struct TempDir(pub PathBuf);
impl TempDir {
    pub(crate) fn new() -> Self {
        let dir =
            std::env::temp_dir().join(format!("game-lobby-steam-stats-{}", uuid::Uuid::new_v4()));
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
    put(&tmp.0, "UserGameStats_7_6200.bin", &user(1, &[]));
    put(&tmp.0, "UserGameStats_x_620.bin", &user(1, &[]));
    put(&tmp.0, "UserGameStats_8_620.bin", &empty_user());
    assert_eq!(ask(), None);
    put(&tmp.0, "UserGameStats_9_620.bin", &user(2, &[]));
    let (origin, list) = ask().unwrap();
    assert_eq!((origin, list[0].id.as_str()), (Origin::OtherAccount, "A2"));
    let own = format!("UserGameStats_{OWN}_620.bin");
    put(&tmp.0, &own, &empty_user());
    assert_eq!(ask(), Some((Origin::ThisPc, Vec::new())));
    put(&tmp.0, &own, &user(1, &[]));
    let (origin, list) = ask().unwrap();
    assert_eq!((origin, list[0].id.as_str()), (Origin::ThisPc, "A1"));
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
