use super::*;
use crate::picks::PickedPaths;

#[test]
fn roots_are_added_only_from_a_recent_pick_of_the_same_kind() {
    let picks = PickedPaths::default();
    assert!(picked_root(&picks, "games", r"C:\Program Files\Vendor").is_err());
    picks.remember(PickKind::GamesFolder, r"D:\Roms");
    assert_eq!(picked_root(&picks, "games", "d:/roms").unwrap(), r"D:\Roms");
    assert!(picked_root(&picks, "games", r"D:\Roms\..\Other").is_err());
    assert!(picked_root(&picks, "emulators", r"D:\Roms").is_err());
    assert!(picked_root(&picks, "other", r"D:\Roms").is_err());
    picks.remember(PickKind::EmulatorExecutable, r"D:\Tools");
    assert!(picked_root(&picks, "emulators", r"D:\Tools").is_err());
}
