use super::*;

struct Pc {
    root: PathBuf,
    folders: Folders,
    guard: Guard,
}

impl Drop for Pc {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn pc() -> Pc {
    let root = std::env::temp_dir().join(format!("gl-detect-test-{}", uuid::Uuid::new_v4()));
    let folder = |name: &str| {
        let path = root.join(name);
        std::fs::create_dir_all(&path).unwrap();
        Some(path)
    };
    let folders = Folders {
        documents: folder("Moved Documents"),
        saved_games: folder("Saved Games"),
        local: folder("Local"),
        local_low: folder("LocalLow"),
        roaming: folder("Roaming"),
        profile: folder("Profile"),
        public: folder("Public"),
        program_data: folder("ProgramData"),
        steam: vec![folder("Steam").unwrap()],
    };
    let guard = Guard::new(&folders, &root.join("app data"), &[root.join("store")]);
    Pc {
        root,
        folders,
        guard,
    }
}

impl Pc {
    fn dir(&self, relative: &str) -> PathBuf {
        let path = files::join(&self.root, relative);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn detect(&self, routes: Vec<GameRoute>) -> Vec<Candidate> {
        self.detect_titled("Whatever", routes)
    }

    fn detect_titled(&self, title: &str, routes: Vec<GameRoute>) -> Vec<Candidate> {
        let game = Game {
            id: "g".into(),
            title: title.into(),
            routes,
            ..Default::default()
        };
        let list = list_for(std::iter::once(&game));
        detect(&game, &list, &self.folders, &self.guard)
    }
}

fn route(source: &str, app: &str) -> GameRoute {
    GameRoute {
        source_id: source.into(),
        store: source.into(),
        app_id: Some(app.into()),
        launch_target: format!("{source}://{app}"),
        ..Default::default()
    }
}

#[test]
fn the_catalog_is_valid() {
    let raw: Vec<CatalogEntry> = serde_json::from_str(include_str!("save_catalog.json")).unwrap();
    assert!(raw.len() > 40);
    let pc = pc();
    let mut seen = std::collections::HashSet::new();
    for entry in &raw {
        assert!(!entry.title.trim().is_empty());
        assert!(!entry.ids.is_empty(), "{}", entry.title);
        for (store, ids) in &entry.ids {
            assert!(["steam", "gog", "epic"].contains(&store.as_str()));
            for id in ids {
                assert!(seen.insert((store.clone(), id.clone())), "{} twice", id);
            }
        }
        assert!(!entry.roots.is_empty());
        for root in &entry.roots {
            assert!(files::valid_root_id(&root.id), "{}", entry.title);
            let path = pc
                .folders
                .expand(&root.path)
                .unwrap_or_else(|| panic!("{}: {}", entry.title, root.path));
            std::fs::create_dir_all(&path).unwrap();
            pc.guard
                .check(&path)
                .unwrap_or_else(|e| panic!("{}: {e:#}", entry.title));
        }
        files::clean_exclusions(&entry.exclusions).unwrap();
    }
}

#[test]
fn a_known_game_is_found_in_a_moved_documents_folder() {
    let pc = pc();
    let missing = pc.detect(vec![route("steam", "105600")]);
    assert_eq!(missing[0].confidence, Confidence::NotFound);
    pc.dir("Moved Documents/My Games/Terraria/Players");
    let partial = pc.detect(vec![route("steam", "105600")]);
    assert_eq!(partial[0].confidence, Confidence::Exact);
    assert_eq!(partial[0].roots.len(), 1);
    assert!(partial[0].note.is_some());
    pc.dir("Moved Documents/My Games/Terraria/Worlds");
    let both = pc.detect(vec![route("steam", "105600")]);
    assert_eq!(both[0].roots.len(), 2);
    assert!(both[0].roots[1].path.ends_with("Worlds"));
    assert_ne!(both[0].id, partial[0].id);
}

#[test]
fn stores_are_kept_apart() {
    let pc = pc();
    pc.dir("Roaming/StardewValley/Saves");
    let found = pc.detect(vec![
        route("steam", "413150"),
        route("gog-galaxy", "1453375253"),
    ]);
    assert_eq!(found.len(), 2);
    assert_ne!(found[0].route_key, found[1].route_key);
}

#[test]
fn a_game_without_a_known_number_is_matched_by_its_exact_title() {
    let pc = pc();
    let own = || vec![route("local", "x"), route("launcher:1", "y")];
    assert!(pc.detect_titled("Stardew Valley", own()).is_empty());
    pc.dir("Roaming/StardewValley/Saves");
    let found = pc.detect_titled("Stardew Valley", own());
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].confidence, Confidence::Choose);
    assert_eq!(found[0].route_key, "");
    assert!(found[0]
        .note
        .as_ref()
        .unwrap()
        .contains("matched by the game's name"));
    assert_eq!(found, pc.detect_titled("Stardew Valley", own()));
    assert!(pc.detect_titled("Stardew", own()).is_empty());
    let emulated = GameRoute {
        emulator_id: Some("e".into()),
        ..route("local", "x")
    };
    assert!(pc
        .detect_titled("Stardew Valley", vec![route("rom", "x"), emulated])
        .is_empty());
    let epic = pc.detect_titled("Stardew Valley", vec![route("epic", "abc")]);
    assert_eq!(epic.len(), 1);
}

#[test]
fn a_known_number_wins_over_the_title() {
    let pc = pc();
    pc.dir("Roaming/StardewValley/Saves");
    let found = pc.detect_titled("Stardew Valley", vec![route("steam", "22120")]);
    assert_eq!(found.len(), 1);
    assert!(found[0].label.starts_with("Penumbra"));
}

#[test]
fn steam_cloud_folders_are_only_offered_as_a_choice() {
    let pc = pc();
    pc.dir("Steam/userdata/111/500/remote");
    assert!(pc.detect(vec![route("steam", "500")]).is_empty());
    for account in ["111", "222", "not an account"] {
        let dir = pc.dir(&format!("Steam/userdata/{account}/500/remote"));
        std::fs::write(dir.join("save"), "x").unwrap();
    }
    let found = pc.detect(vec![route("steam", "500")]);
    assert_eq!(found.len(), 2);
    assert!(found.iter().all(|c| c.confidence == Confidence::Choose));
    assert!(pc.detect(vec![route("steam", "../500")]).is_empty());
}

#[test]
fn broad_and_system_folders_are_refused() {
    let pc = pc();
    let refuse = |path: &Path| {
        assert!(pc.guard.check(path).is_err(), "{}", path.display());
    };
    for name in [
        "Moved Documents",
        "Saved Games",
        "Local",
        "LocalLow",
        "Roaming",
        "Profile",
        "Steam",
    ] {
        refuse(&pc.root.join(name));
    }
    refuse(&pc.dir("Moved Documents/My Games"));
    refuse(&pc.dir("Steam/userdata"));
    refuse(&pc.dir("Steam/steamapps/common"));
    refuse(&pc.dir("Profile/Desktop"));
    refuse(&pc.dir("app data/save-backups"));
    refuse(&pc.dir("store/snapshots"));
    refuse(&pc.root);
    refuse(Path::new("C:\\"));
    refuse(Path::new("C:\\Windows\\Temp"));
    refuse(Path::new(r"\\server\share\saves"));
    refuse(Path::new("relative"));
    refuse(&pc.root.join("does not exist"));
    let file = pc.root.join("file.txt");
    std::fs::write(&file, "x").unwrap();
    refuse(&file);
    let good = pc.dir("Moved Documents/My Games/Some Game");
    assert!(pc.guard.check(&good).is_ok());
}

#[cfg(windows)]
#[test]
fn a_link_to_a_broad_folder_is_seen_through() {
    let pc = pc();
    let link = pc.root.join("Moved Documents").join("harmless");
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&link)
        .arg(pc.root.join("Roaming"))
        .output()
        .unwrap();
    assert!(made.status.success());
    assert!(pc.guard.check(&link).is_err());
    std::fs::remove_dir(&link).unwrap();
}

#[cfg(windows)]
#[test]
fn windows_names_the_real_user_folders() {
    let folders = Folders::from_windows();
    for path in [&folders.documents, &folders.local_low, &folders.profile] {
        assert!(path.as_ref().unwrap().is_absolute());
    }
}

#[test]
fn folders_of_one_set_may_not_overlap() {
    let list = |paths: &[&str]| paths.iter().map(|p| p.to_string()).collect::<Vec<_>>();
    assert!(check_roots(&list(&[r"D:\a", r"D:\ab"])).is_ok());
    assert!(check_roots(&list(&[r"D:\a", r"d:\A\"])).is_err());
    assert!(check_roots(&list(&[r"D:\a\b", r"D:\a"])).is_err());
    assert!(check_roots(&[]).is_err());
}

#[cfg(windows)]
#[test]
fn a_moved_documents_folder_is_still_refused_as_a_whole() {
    let mut pc = pc();
    let real = pc.dir("Other drive/Docs");
    let link = pc.root.join("Linked Documents");
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&link)
        .arg(&real)
        .output()
        .unwrap();
    assert!(made.status.success());
    pc.folders.documents = Some(link.clone());
    let guard = Guard::new(
        &pc.folders,
        &pc.root.join("app data"),
        &[link.join("store")],
    );
    assert!(guard.check(&link).is_err());
    assert!(guard.check(&real).is_err());
    let game = pc.dir("Other drive/Docs/Some Game");
    assert!(guard.check(&game).is_ok());
    std::fs::remove_dir(&link).unwrap();
}

#[test]
fn a_whole_steam_account_is_refused_but_one_game_is_not() {
    let pc = pc();
    let game = pc.dir("Steam/userdata/111/500");
    assert!(pc.guard.check(game.parent().unwrap()).is_err());
    assert!(pc.guard.check(&game).is_ok());
}

fn installed(app: &str, path: &Path) -> GameRoute {
    GameRoute {
        install_path: Some(path.to_string_lossy().into_owned()),
        ..route("steam", app)
    }
}

#[test]
fn a_listed_game_is_only_suggested_and_never_set_up_by_itself() {
    let pc = pc();
    let missing = pc.detect(vec![route("steam", "22120")]);
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].confidence, Confidence::NotFound);
    pc.dir("Moved Documents/Penumbra/Black Plague");
    pc.dir("Moved Documents/Penumbra/Requiem");
    let found = pc.detect(vec![route("steam", "22120")]);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].confidence, Confidence::Choose);
    assert_eq!(found[0].label, "Penumbra: Black Plague");
    assert!(found[0].note.as_ref().unwrap().contains("Ludusavi"));
    let ends: Vec<&str> = found[0]
        .roots
        .iter()
        .map(|r| r.path.rsplit('\\').next().unwrap())
        .collect();
    assert_eq!(ends, ["Black Plague", "Requiem"]);
}

#[test]
fn each_account_folder_is_its_own_choice() {
    let pc = pc();
    pc.dir("Roaming/SOSAWL/111");
    let one = pc.detect(vec![route("steam", "2111170")]);
    assert_eq!((one.len(), one[0].roots.len()), (1, 1));
    pc.dir("Roaming/SOSAWL/222");
    let two = pc.detect(vec![route("steam", "2111170")]);
    assert_eq!(two.len(), 2);
    assert!(two.iter().all(|c| c.roots.len() == 1));
    assert!(two[1].label.ends_with("(222)"), "{}", two[1].label);
    assert_ne!(two[0].id, two[1].id);
}

#[test]
fn saves_in_the_install_folder_are_found_but_never_the_whole_game() {
    let pc = pc();
    let game = pc.dir("Steam/steamapps/common/Hard Life");
    assert!(pc.detect(vec![installed("306290", &game)]).is_empty());
    pc.dir("Steam/steamapps/common/Hard Life/Saves");
    let found = pc.detect(vec![installed("306290", &game)]);
    assert!(found[0].roots[0].path.ends_with(r"Hard Life\Saves"));
    assert!(pc.detect(vec![route("steam", "306290")]).is_empty());
    std::fs::remove_dir(game.join("Saves")).unwrap();
    std::fs::write(game.join("Saves"), "a file").unwrap();
    assert!(pc.detect(vec![installed("306290", &game)]).is_empty());
}

#[test]
fn nested_folders_are_offered_once() {
    let mut paths = [r"D:\a\b", r"D:\a", r"d:\A", r"D:\ab"]
        .map(String::from)
        .to_vec();
    drop_nested(&mut paths);
    assert_eq!(paths, [r"D:\a", r"D:\ab"]);
}

#[test]
fn a_game_of_the_second_list_names_its_own_source() {
    let pc = pc();
    pc.dir("Local/MISERY/Saved/SaveGames");
    std::fs::write(pc.dir("Local/MISERY/Saved/SaveGames").join("a.sav"), "save").unwrap();
    let found = pc.detect(vec![route("steam", "2119830")]);
    assert_eq!(found[0].confidence, Confidence::Choose);
    let note = found[0].note.as_ref().unwrap();
    assert!(note.contains("BloodShed") && !note.contains("PCGamingWiki"));
}

#[test]
fn a_cloud_folder_inside_an_offered_folder_is_not_offered_again() {
    let pc = pc();
    let own = pc.dir("Steam/userdata/111/108710/remote");
    std::fs::write(own.join("save"), "x").unwrap();
    let alone = pc.detect(vec![route("steam", "108710")]);
    assert_eq!(alone.len(), 1, "{alone:?}");
    assert!(alone[0].roots[0].path.ends_with(r"111\108710"));
}
