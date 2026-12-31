use super::*;

#[test]
fn only_the_latest_pick_of_the_same_kind_matches() {
    let picks = PickedPaths::default();
    let exe = r"D:\Emulators\mGBA\mGBA.exe";
    assert_eq!(picks.find(PickKind::EmulatorExecutable, exe), None);
    picks.remember(PickKind::EmulatorExecutable, exe);
    assert_eq!(
        picks.find(PickKind::EmulatorExecutable, "d:/emulators/mgba/MGBA.EXE"),
        Some(exe.to_string())
    );
    assert_eq!(picks.find(PickKind::GamesFolder, exe), None);
    assert_eq!(
        picks.find(PickKind::EmulatorExecutable, r"C:\Windows\System32\cmd.exe"),
        None
    );
    assert_eq!(
        picks.find(
            PickKind::EmulatorExecutable,
            r"D:\Emulators\mGBA\mGBA.exe\..\..\..\Windows\cmd.exe"
        ),
        None
    );
    let other = r"D:\Emulators\Dolphin\Dolphin.exe";
    picks.remember(PickKind::EmulatorExecutable, other);
    assert_eq!(picks.find(PickKind::EmulatorExecutable, exe), None);
    assert!(picks.find(PickKind::EmulatorExecutable, other).is_some());
    picks.forget(PickKind::EmulatorExecutable, other);
    assert_eq!(picks.find(PickKind::EmulatorExecutable, other), None);
}

#[test]
fn folder_picks_are_bound_to_their_root_kind() {
    let picks = PickedPaths::default();
    assert_eq!(PickKind::for_root("games"), Some(PickKind::GamesFolder));
    assert_eq!(
        PickKind::for_root("emulators"),
        Some(PickKind::EmulatorsFolder)
    );
    assert_eq!(PickKind::for_root("other"), None);
    picks.remember(PickKind::GamesFolder, r"D:\Roms");
    assert!(picks.find(PickKind::GamesFolder, r"D:\Roms").is_some());
    assert!(picks.find(PickKind::EmulatorsFolder, r"D:\Roms").is_none());
    picks.remember(PickKind::EmulatorsFolder, r"D:\Emulators");
    assert!(picks.find(PickKind::GamesFolder, r"D:\Roms").is_some());
}

#[test]
fn the_latest_pick_is_per_kind_and_expires() {
    let picks = PickedPaths::default();
    let start = Instant::now();
    assert_eq!(picks.latest(PickKind::LauncherExecutable), None);
    picks.remember_at(PickKind::LauncherExecutable, r"D:\Heroic\Heroic.exe", start);
    picks.remember_at(PickKind::EmulatorExecutable, r"D:\Emu\mGBA.exe", start);
    assert_eq!(
        picks
            .latest_at(PickKind::LauncherExecutable, start)
            .as_deref(),
        Some(r"D:\Heroic\Heroic.exe")
    );
    assert_eq!(picks.latest_at(PickKind::LauncherFolder, start), None);
    assert!(picks
        .latest_at(PickKind::LauncherExecutable, start + PICK_LIFETIME)
        .is_none());
    picks.remember(PickKind::LauncherFolder, r"D:\Mods");
    picks.forget(PickKind::LauncherFolder, r"D:\Mods");
    assert_eq!(picks.latest(PickKind::LauncherFolder), None);
}

#[test]
fn launcher_games_folder_picks_are_their_own_kind() {
    let picks = PickedPaths::default();
    picks.remember_for(PickKind::LauncherGamesFolder, r"D:\Arcade", "arcade");
    assert!(picks
        .find_for(PickKind::LauncherGamesFolder, r"d:\arcade", "arcade")
        .is_some());
    assert!(picks
        .find_for(PickKind::LauncherGamesFolder, r"D:\Arcade", "other")
        .is_none());
    assert!(picks
        .find(PickKind::LauncherGamesFolder, r"D:\Arcade")
        .is_none());
    assert!(picks.latest(PickKind::LauncherGamesFolder).is_none());
    picks.remember(PickKind::LauncherGamesFolder, r"D:\Arcade");
    assert!(picks
        .find_for(PickKind::LauncherGamesFolder, r"D:\Arcade", "arcade")
        .is_none());
    picks.remember_for(PickKind::LauncherGamesFolder, r"D:\Arcade", "arcade");
    for other in [
        PickKind::GamesFolder,
        PickKind::EmulatorsFolder,
        PickKind::LauncherFolder,
        PickKind::LauncherExecutable,
        PickKind::EmulatorExecutable,
    ] {
        assert!(picks.find(other, r"D:\Arcade").is_none(), "{other:?}");
    }
    picks.remember(PickKind::LauncherFolder, r"D:\Mods");
    assert!(picks
        .find(PickKind::LauncherGamesFolder, r"D:\Mods")
        .is_none());
}

#[test]
fn picks_expire() {
    let picks = PickedPaths::default();
    let start = Instant::now();
    picks.remember_at(PickKind::GamesFolder, r"D:\Roms", start);
    assert!(picks
        .find_at(PickKind::GamesFolder, r"D:\Roms", start + PICK_LIFETIME / 2)
        .is_some());
    assert!(picks
        .find_at(PickKind::GamesFolder, r"D:\Roms", start + PICK_LIFETIME)
        .is_none());
    picks.remember(PickKind::GamesFolder, r"D:\Games");
    picks.remember(PickKind::GamesFolder, "relative");
    assert!(picks.find(PickKind::GamesFolder, "relative").is_none());
    assert!(picks.find(PickKind::GamesFolder, r"D:\Games").is_none());
}
