use super::*;
use crate::localscan::tests::TempDir;

fn touch(root: &Path, relative: &str) {
    let path = files::join(root, relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, "x").unwrap();
}

fn names(root: &Path, found: Vec<PathBuf>) -> Vec<String> {
    found
        .iter()
        .map(|p| {
            p.strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect()
}

#[test]
fn every_bundled_entry_can_be_read_and_names_only_safe_segments() {
    let mut count = 0;
    for line in lines() {
        let entry: Entry = serde_json::from_str(&line).unwrap();
        for path in entry
            .any
            .iter()
            .chain(&entry.only_steam)
            .chain(&entry.only_gog)
        {
            let (_, rest) = path.split_once('/').unwrap();
            for segment in rest.trim_end_matches('/').split('/') {
                files::check_relative(&segment.replace('*', "x"))
                    .unwrap_or_else(|_| panic!("{}: {path}", entry.title));
            }
        }
        count += 1;
    }
    assert!(count > 9_000);
}

#[test]
fn a_game_is_found_by_its_store_number_only() {
    let stardew = find("steam", "413150");
    assert_eq!(stardew[0].title, "Stardew Valley");
    assert_eq!(
        stardew[0].paths("steam").collect::<Vec<_>>(),
        ["<roamingAppData>/StardewValley/Saves"]
    );
    assert_eq!(find("gog", "1453375253")[0].title, "Stardew Valley");
    for (store, id) in [
        ("gog", "413150"),
        ("epic", "413150"),
        ("steam", ""),
        ("steam", "Stardew Valley"),
        ("steam", "\"t\""),
        ("steam", "99999999999"),
    ] {
        assert!(find(store, id).is_empty(), "{store} {id}");
    }
}

#[test]
fn patterns_and_files_mean_the_folder_that_holds_them() {
    let dir = TempDir::new("community");
    let root = dir.path();
    touch(root, "Game/Saves/slot1.sav");
    touch(root, "Game/Saves/slot2.sav");
    touch(root, "Game/111/a.dat");
    touch(root, "Game/222/a.dat");
    touch(root, "Game/other.txt");
    let look = |rest: &str| names(root, resolve(root, rest).0);
    assert_eq!(look("Game/Saves"), ["Game/Saves"]);
    assert_eq!(look("game/saves/SLOT*.sav"), ["Game/Saves".to_lowercase()]);
    assert_eq!(look("Game/Saves/slot1.sav"), ["Game/Saves"]);
    assert_eq!(look("Game/*/a.dat"), ["Game/111", "Game/222"]);
    assert_eq!(look("Game/Saves/none*.sav"), Vec::<String>::new());
    assert_eq!(look("Game/Saves/"), ["Game/Saves"]);
    assert_eq!(look("Game/Saves/slot1.sav/"), Vec::<String>::new());
    assert_eq!(look("Game/other.txt/deeper"), Vec::<String>::new());
    assert_eq!(look("Missing/x"), Vec::<String>::new());
    assert_eq!(look("../x"), Vec::<String>::new());
    assert_eq!(look("Game/../../x"), Vec::<String>::new());
}

#[test]
fn the_expected_folder_is_only_named_when_it_is_certain() {
    let base = Path::new("base");
    let named = |rest: &str| expected(base, rest);
    assert_eq!(named("A/Saves"), Some(files::join(base, "A/Saves")));
    assert_eq!(named("A/save.dat"), Some(files::join(base, "A")));
    assert_eq!(named("save.dat"), None);
    assert_eq!(named("A/*/x"), None);
}

#[cfg(windows)]
#[test]
fn links_are_not_followed() {
    let dir = TempDir::new("community-link");
    touch(dir.path(), "real/Saves/a.sav");
    std::fs::create_dir_all(dir.path().join("Game")).unwrap();
    let link = dir.path().join("Game").join("111");
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&link)
        .arg(dir.path().join("real"))
        .output()
        .unwrap();
    assert!(made.status.success());
    assert!(resolve(dir.path(), "Game/*/Saves").0.is_empty());
    assert!(resolve(dir.path(), "Game/111/Saves").0.is_empty());
    std::fs::remove_dir(&link).unwrap();
}

#[test]
fn more_matches_than_the_limit_are_reported() {
    let dir = TempDir::new("community-many");
    for i in 0..MAX_MATCHES {
        touch(dir.path(), &format!("Game/{i:02}/a.sav"));
    }
    let (found, cut) = resolve(dir.path(), "Game/*");
    assert_eq!((found.len(), cut), (MAX_MATCHES, false));
    touch(dir.path(), "Game/99/a.sav");
    let (found, cut) = resolve(dir.path(), "Game/*");
    assert_eq!((found.len(), cut), (MAX_MATCHES, true));
}
