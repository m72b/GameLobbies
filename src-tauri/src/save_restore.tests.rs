use super::*;
use crate::save_backups::tests::{ctl, Fixture};

fn plan_of(f: &Fixture, snapshot: &str, mapping: &str) -> Plan {
    plan(&f.db, &f.store, snapshot, mapping, None, &ctl()).unwrap()
}

fn go(f: &Fixture, snapshot: &str, mapping: &str, plan_id: &str) -> Result<Restored> {
    let data = f.data();
    restore(
        &Place {
            db: &f.db,
            store: &f.store,
            data_dir: &data,
        },
        snapshot,
        mapping,
        &Confirmed {
            plan_id,
            different_route: false,
            folders: None,
        },
        &ctl(),
        &|| Ok(()),
    )
}

fn no_staging(f: &Fixture) -> bool {
    std::fs::read_dir(&f.root).unwrap().flatten().all(|e| {
        !e.file_name()
            .to_string_lossy()
            .starts_with(files::STAGING_PREFIX)
    })
}

#[test]
fn a_restore_brings_back_nested_files_of_several_folders_and_keeps_others() {
    let f = Fixture::new();
    f.write("a/slot1.sav", "old one");
    f.write("a/deep/slot2.sav", "old two");
    f.write("b/world.dat", "old world");
    f.write("b/same.dat", "same");
    let mapping = f.mapping("m1", &["a", "b"]);
    let snapshot = f.back_up(&mapping);
    f.write("a/slot1.sav", "new one");
    std::fs::remove_dir_all(f.root.join("a").join("deep")).unwrap();
    f.write("b/world.dat", "new world");
    f.write("b/unrelated.txt", "mine");
    let plan = plan_of(&f, &snapshot.id, "m1");
    assert_eq!((plan.add, plan.replace, plan.same, plan.kept), (1, 2, 1, 1));
    assert!(!plan.different_route);
    let done = go(&f, &snapshot.id, "m1", &plan.plan_id).unwrap();
    assert_eq!(done.restored, 3);
    assert_eq!(f.read("a/slot1.sav").as_deref(), Some("old one"));
    assert_eq!(f.read("a/deep/slot2.sav").as_deref(), Some("old two"));
    assert_eq!(f.read("b/world.dat").as_deref(), Some("old world"));
    assert_eq!(f.read("b/unrelated.txt").as_deref(), Some("mine"));
    let before = done.pre_restore_id.unwrap();
    assert_eq!(
        backups::snapshot(&f.db.lock(), &before).unwrap().reason,
        "preRestore"
    );
    let back = plan_of(&f, &before, "m1");
    go(&f, &before, "m1", &back.plan_id).unwrap();
    assert_eq!(f.read("a/slot1.sav").as_deref(), Some("new one"));
    assert_eq!(f.read("b/world.dat").as_deref(), Some("new world"));
    assert!(journals(&f.data()).unwrap().is_empty());
    assert!(no_staging(&f));
}

#[test]
fn a_restored_file_keeps_its_saved_time() {
    let f = Fixture::new();
    let path = f.write("a/slot.sav", "old");
    let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(time)
        .unwrap();
    let mapping = f.mapping("m1", &["a"]);
    let snapshot = f.back_up(&mapping);
    f.write("a/slot.sav", "new");
    let plan = plan_of(&f, &snapshot.id, "m1");
    go(&f, &snapshot.id, "m1", &plan.plan_id).unwrap();
    assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), time);
}

#[test]
fn a_missing_folder_is_created_and_needs_no_earlier_backup() {
    let f = Fixture::new();
    f.write("a/x/slot.sav", "old");
    let snapshot = f.back_up(&f.mapping("m1", &["a"]));
    std::fs::remove_dir_all(f.root.join("a")).unwrap();
    let plan = plan_of(&f, &snapshot.id, "m1");
    assert!(!plan.roots[0].exists);
    let done = go(&f, &snapshot.id, "m1", &plan.plan_id).unwrap();
    assert_eq!(done.pre_restore_id, None);
    assert_eq!(f.read("a/x/slot.sav").as_deref(), Some("old"));
}

#[test]
fn files_changed_after_the_preview_stop_the_restore() {
    let f = Fixture::new();
    f.write("a/slot.sav", "old");
    let snapshot = f.back_up(&f.mapping("m1", &["a"]));
    f.write("a/slot.sav", "new");
    let plan = plan_of(&f, &snapshot.id, "m1");
    f.write("a/slot.sav", "even newer");
    let error = go(&f, &snapshot.id, "m1", &plan.plan_id).unwrap_err();
    assert_eq!(error.to_string(), CHANGED);
    assert_eq!(f.read("a/slot.sav").as_deref(), Some("even newer"));
    assert!(go(&f, &snapshot.id, "m1", "").is_err());
}

#[cfg(windows)]
#[test]
fn a_failed_pre_restore_backup_stops_the_restore() {
    use std::os::windows::fs::OpenOptionsExt;
    let f = Fixture::new();
    f.write("a/slot.sav", "old");
    let snapshot = f.back_up(&f.mapping("m1", &["a"]));
    f.write("a/slot.sav", "new");
    let other = f.write("a/other.sav", "locked");
    let plan = plan_of(&f, &snapshot.id, "m1");
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(other)
        .unwrap();
    let error = format!(
        "{:#}",
        go(&f, &snapshot.id, "m1", &plan.plan_id).unwrap_err()
    );
    drop(held);
    assert!(error.contains("nothing was restored"), "{error}");
    assert_eq!(f.read("a/slot.sav").as_deref(), Some("new"));
    assert!(no_staging(&f));
    assert!(journals(&f.data()).unwrap().is_empty());
}

#[cfg(windows)]
#[test]
fn a_locked_file_puts_every_replaced_file_back() {
    use std::os::windows::fs::OpenOptionsExt;
    let f = Fixture::new();
    f.write("a/1.sav", "old 1");
    f.write("a/2.sav", "old 2");
    f.write("a/3.sav", "old 3");
    let snapshot = f.back_up(&f.mapping("m1", &["a"]));
    f.write("a/1.sav", "new 1");
    let locked = f.write("a/2.sav", "new 2");
    std::fs::remove_file(f.root.join("a").join("3.sav")).unwrap();
    let plan = plan_of(&f, &snapshot.id, "m1");
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(locked)
        .unwrap();
    let error = format!(
        "{:#}",
        go(&f, &snapshot.id, "m1", &plan.plan_id).unwrap_err()
    );
    drop(held);
    assert!(error.contains("as they were before"), "{error}");
    assert_eq!(f.read("a/1.sav").as_deref(), Some("new 1"));
    assert_eq!(f.read("a/2.sav").as_deref(), Some("new 2"));
    assert_eq!(f.read("a/3.sav"), None);
    assert!(journals(&f.data()).unwrap().is_empty());
    assert!(no_staging(&f));
    assert!(f.store.has(&snapshot.id));
}

fn cut_off(f: &Fixture, snapshot: &str, applied: usize) -> String {
    let data = f.data();
    let plan = plan_of(f, snapshot, "m1");
    let place = Place {
        db: &f.db,
        store: &f.store,
        data_dir: &data,
    };
    let confirmed = Confirmed {
        plan_id: &plan.plan_id,
        different_route: false,
        folders: None,
    };
    let (staged, _) = prepare(&place, snapshot, "m1", &confirmed, &ctl()).unwrap();
    files::write_json(&journal_file(&data, &staged.journal.id), &staged.journal).unwrap();
    assert_eq!(apply(&staged.journal, applied, &ctl()).unwrap(), applied);
    let id = staged.journal.id.clone();
    std::mem::forget(staged.dirs);
    id
}

#[test]
fn a_restore_cut_off_half_way_can_be_undone() {
    let f = Fixture::new();
    f.write("a/1.sav", "old 1");
    f.write("a/2.sav", "old 2");
    f.write("a/3.sav", "old 3");
    let snapshot = f.back_up(&f.mapping("m1", &["a"]));
    std::fs::remove_file(f.root.join("a").join("1.sav")).unwrap();
    f.write("a/2.sav", "new 2");
    f.write("a/3.sav", "new 3");
    let id = cut_off(&f, &snapshot.id, 2);
    assert_eq!(f.read("a/1.sav").as_deref(), Some("old 1"));
    assert_eq!(f.read("a/2.sav").as_deref(), Some("old 2"));
    let open = journals(&f.data()).unwrap();
    assert_eq!((open.len(), open[0].added(), open[0].replaced()), (1, 1, 2));
    let needed = needed(&f.data()).unwrap();
    let before = open[0].pre_restore_id.clone().unwrap();
    assert!(needed.contains(&before));
    assert!(backups::delete_snapshot(&f.db, &f.store, &before, &needed).is_err());
    let plan = plan_of(&f, &snapshot.id, "m1");
    let error = go(&f, &snapshot.id, "m1", &plan.plan_id).unwrap_err();
    assert!(error.to_string().contains("didn't finish"), "{error:#}");
    let undone = recover(&f.data(), &f.store, &id, &ctl()).unwrap();
    assert_eq!(
        undone,
        Undone {
            undone: 2,
            left: vec![]
        }
    );
    assert_eq!(f.read("a/1.sav"), None);
    assert_eq!(f.read("a/2.sav").as_deref(), Some("new 2"));
    assert_eq!(f.read("a/3.sav").as_deref(), Some("new 3"));
    assert!(journals(&f.data()).unwrap().is_empty());
    assert!(no_staging(&f));
}

#[test]
fn undo_leaves_files_alone_that_the_game_wrote_since() {
    let f = Fixture::new();
    f.write("a/1.sav", "old 1");
    f.write("a/2.sav", "old 2");
    let snapshot = f.back_up(&f.mapping("m1", &["a"]));
    f.write("a/1.sav", "new 1");
    f.write("a/2.sav", "new 2");
    let id = cut_off(&f, &snapshot.id, 2);
    f.write("a/1.sav", "played on");
    let undone = recover(&f.data(), &f.store, &id, &ctl()).unwrap();
    assert_eq!(undone.left, ["1.sav"]);
    assert_eq!(f.read("a/1.sav").as_deref(), Some("played on"));
    assert_eq!(f.read("a/2.sav").as_deref(), Some("new 2"));
}

#[test]
fn keeping_a_cut_off_restore_only_removes_its_temporary_files() {
    let f = Fixture::new();
    f.write("a/1.sav", "old");
    let snapshot = f.back_up(&f.mapping("m1", &["a"]));
    f.write("a/1.sav", "new");
    let id = cut_off(&f, &snapshot.id, 1);
    keep(&f.data(), &id).unwrap();
    assert_eq!(f.read("a/1.sav").as_deref(), Some("old"));
    assert!(journals(&f.data()).unwrap().is_empty());
    assert!(no_staging(&f));
}

#[test]
fn a_tampered_restore_record_is_refused() {
    let f = Fixture::new();
    f.write("a/1.sav", "old");
    f.write("victim/file.txt", "keep");
    let snapshot = f.back_up(&f.mapping("m1", &["a"]));
    f.write("a/1.sav", "new");
    let id = cut_off(&f, &snapshot.id, 0);
    let file = journal_file(&f.data(), &id);
    let victim = f
        .root
        .join("victim")
        .to_string_lossy()
        .replace('\\', "\\\\");
    let mut value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    value["roots"][0]["staging"] = serde_json::json!(victim);
    std::fs::write(&file, value.to_string()).unwrap();
    assert!(recover(&f.data(), &f.store, &id, &ctl()).is_err());
    assert!(keep(&f.data(), &id).is_err());
    assert!(f.read("victim/file.txt").is_some());
    assert!(recover(&f.data(), &f.store, "../x", &ctl()).is_err());
}

#[test]
fn a_damaged_backup_is_never_restored() {
    let f = Fixture::new();
    f.write("a/1.sav", "old");
    let snapshot = f.back_up(&f.mapping("m1", &["a"]));
    f.write("a/1.sav", "new");
    let manifest = f.store.manifest(&snapshot.id).unwrap();
    std::fs::write(f.store.file(&snapshot.id, &manifest.files[0]), "bad").unwrap();
    let plan = plan_of(&f, &snapshot.id, "m1");
    let error = go(&f, &snapshot.id, "m1", &plan.plan_id).unwrap_err();
    assert!(error.to_string().contains("damaged"), "{error:#}");
    assert_eq!(f.read("a/1.sav").as_deref(), Some("new"));
    assert!(no_staging(&f));
}

#[test]
fn an_excluded_file_that_would_be_replaced_is_still_backed_up_first() {
    let f = Fixture::new();
    f.write("a/1.sav", "old");
    f.write("a/settings.ini", "old settings");
    let mut mapping = f.mapping("m1", &["a"]);
    let snapshot = f.back_up(&mapping);
    f.write("a/settings.ini", "new settings");
    mapping.exclusions = vec!["*.ini".into()];
    backups::put_mapping(&f.db.lock(), &mapping).unwrap();
    let plan = plan_of(&f, &snapshot.id, "m1");
    let done = go(&f, &snapshot.id, "m1", &plan.plan_id).unwrap();
    let saved = f.store.manifest(&done.pre_restore_id.unwrap()).unwrap();
    assert!(saved.files.iter().any(|x| x.path == "settings.ini"));
}

#[test]
fn another_version_needs_an_explicit_choice_and_other_games_are_refused() {
    let f = Fixture::new();
    f.write("a/1.sav", "steam save");
    f.write("b/1.sav", "gog save");
    let steam = f.mapping_for("g1", "m1", Some("steam:1"), &["a"]);
    f.mapping_for("g1", "m2", Some("gog-galaxy:2"), &["b"]);
    let snapshot = f.back_up(&steam);
    let plan = plan_of(&f, &snapshot.id, "m2");
    assert!(plan.different_route);
    let error = go(&f, &snapshot.id, "m2", &plan.plan_id).unwrap_err();
    assert!(error.to_string().contains("another version"), "{error:#}");
    assert_eq!(f.read("b/1.sav").as_deref(), Some("gog save"));
    f.mapping_for("g9", "m9", None, &["b"]);
    assert!(super::plan(&f.db, &f.store, &snapshot.id, "m9", None, &ctl()).is_err());
}

#[test]
fn a_running_game_found_right_before_the_replacement_stops_it() {
    let f = Fixture::new();
    f.write("a/1.sav", "old");
    let snapshot = f.back_up(&f.mapping("m1", &["a"]));
    f.write("a/1.sav", "new");
    let plan = plan_of(&f, &snapshot.id, "m1");
    let data = f.data();
    let result = restore(
        &Place {
            db: &f.db,
            store: &f.store,
            data_dir: &data,
        },
        &snapshot.id,
        "m1",
        &Confirmed {
            plan_id: &plan.plan_id,
            different_route: false,
            folders: None,
        },
        &ctl(),
        &|| bail!("Close the game first."),
    );
    assert!(result.is_err());
    assert_eq!(f.read("a/1.sav").as_deref(), Some("new"));
    assert!(no_staging(&f));
    assert!(journals(&data).unwrap().is_empty());
}

#[cfg(windows)]
#[test]
fn a_junction_inside_the_save_folder_is_never_written_through() {
    let f = Fixture::new();
    f.write("a/sub/1.sav", "old");
    f.write("elsewhere/1.sav", "keep");
    let snapshot = f.back_up(&f.mapping("m1", &["a"]));
    std::fs::remove_dir_all(f.root.join("a").join("sub")).unwrap();
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(f.root.join("a").join("sub"))
        .arg(f.root.join("elsewhere"))
        .output()
        .unwrap();
    assert!(made.status.success());
    let error = super::plan(&f.db, &f.store, &snapshot.id, "m1", None, &ctl()).unwrap_err();
    assert!(error.to_string().contains("link"), "{error:#}");
    let listing = files::list_files(&f.root.join("a"), &ctl()).unwrap();
    assert_eq!((listing.files.len(), listing.links), (0, 1));
    assert_eq!(f.read("elsewhere/1.sav").as_deref(), Some("keep"));
    std::fs::remove_dir(f.root.join("a").join("sub")).unwrap();
}

#[test]
fn a_read_only_save_can_be_restored() {
    let f = Fixture::new();
    f.write("a/1.sav", "old");
    let snapshot = f.back_up(&f.mapping("m1", &["a"]));
    let path = f.write("a/1.sav", "new");
    let mut permissions = std::fs::metadata(&path).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&path, permissions).unwrap();
    let plan = plan_of(&f, &snapshot.id, "m1");
    go(&f, &snapshot.id, "m1", &plan.plan_id).unwrap();
    assert_eq!(f.read("a/1.sav").as_deref(), Some("old"));
}

#[test]
fn folders_of_another_save_location_are_paired_only_by_choice() {
    let f = Fixture::new();
    f.write("players/a.plr", "player");
    f.write("worlds/a.wld", "world");
    let snapshot = f.back_up(&f.mapping("m1", &["players", "worlds"]));
    f.mapping("m2", &["new worlds", "new players"]);
    let guess = plan_of(&f, &snapshot.id, "m2");
    assert!(guess.folders_unsure);
    assert!(go(&f, &snapshot.id, "m2", &guess.plan_id).is_err());
    let pairs = |list: [(&str, &str); 2]| -> Folders {
        list.map(|(a, b)| (a.to_string(), b.to_string())).into()
    };
    let twice = pairs([("folder-1", "folder-2"), ("folder-2", "folder-2")]);
    let with =
        |folders: &Folders| super::plan(&f.db, &f.store, &snapshot.id, "m2", Some(folders), &ctl());
    assert!(with(&twice).is_err());
    let right = pairs([("folder-1", "folder-2"), ("folder-2", "folder-1")]);
    let plan = with(&right).unwrap();
    assert!(!plan.folders_unsure);
    let data = f.data();
    restore(
        &Place {
            db: &f.db,
            store: &f.store,
            data_dir: &data,
        },
        &snapshot.id,
        "m2",
        &Confirmed {
            plan_id: &plan.plan_id,
            different_route: false,
            folders: Some(&right),
        },
        &ctl(),
        &|| Ok(()),
    )
    .unwrap();
    assert_eq!(f.read("new players/a.plr").as_deref(), Some("player"));
    assert_eq!(f.read("new worlds/a.wld").as_deref(), Some("world"));
}

#[test]
fn cancelling_never_stops_an_undo_half_way() {
    let f = Fixture::new();
    f.write("a/1.sav", "old 1");
    f.write("a/2.sav", "old 2");
    let snapshot = f.back_up(&f.mapping("m1", &["a"]));
    f.write("a/1.sav", "new 1");
    f.write("a/2.sav", "new 2");
    let id = cut_off(&f, &snapshot.id, 2);
    let cancelled = std::sync::atomic::AtomicBool::new(true);
    let ctl = Ctl {
        cancel: &cancelled,
        progress: &|_, _, _| {},
    };
    assert_eq!(recover(&f.data(), &f.store, &id, &ctl).unwrap().undone, 2);
    assert_eq!(f.read("a/1.sav").as_deref(), Some("new 1"));
}

#[test]
fn only_old_leftovers_without_a_record_are_swept() {
    let f = Fixture::new();
    f.write("a/1.sav", "old");
    let mapping = f.mapping("m1", &["a"]);
    let snapshot = f.back_up(&mapping);
    f.write("a/1.sav", "new");
    let open = cut_off(&f, &snapshot.id, 0);
    let name = |id: &str| format!("{}{id}-folder-1", files::STAGING_PREFIX);
    let lost = name(&uuid::Uuid::new_v4().to_string());
    let fresh = name(&uuid::Uuid::new_v4().to_string());
    let foreign = format!("{}notes", files::STAGING_PREFIX);
    for dir in [&lost, &fresh, &foreign] {
        f.write(&format!("{dir}/x.sav"), "x");
    }
    let past = std::time::SystemTime::now() - LEFTOVER_AGE * 2;
    for dir in [&lost, &foreign, &name(&open)] {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(0x0200_0000)
            .open(f.root.join(dir))
            .unwrap()
            .set_modified(past)
            .unwrap();
    }
    sweep(&f.data(), &[mapping]);
    assert!(!f.root.join(&lost).exists());
    for kept in [&fresh, &foreign, &name(&open)] {
        assert!(f.root.join(kept).exists(), "{kept}");
    }
    assert!(!has_unreadable(&f.data()));
    std::fs::write(journal_file(&f.data(), &open), "broken").unwrap();
    assert!(has_unreadable(&f.data()));
}

#[test]
fn a_full_round_of_backup_change_restore_and_going_back_loses_nothing() {
    let f = Fixture::new();
    f.write("a/changed.sav", "first");
    f.write("a/deleted.sav", "deleted later");
    f.write("a/same.sav", "same");
    let mapping = f.mapping("m1", &["a"]);
    let first = f.back_up(&mapping);
    f.write("a/changed.sav", "second");
    std::fs::remove_file(f.root.join("a").join("deleted.sav")).unwrap();
    f.write("a/new.sav", "made later");

    let there = plan_of(&f, &first.id, "m1");
    assert_eq!(
        (there.add, there.replace, there.same, there.kept),
        (1, 1, 1, 1)
    );
    let done = go(&f, &first.id, "m1", &there.plan_id).unwrap();
    let now = |name: &str| f.read(&format!("a/{name}.sav"));
    assert_eq!(now("changed").as_deref(), Some("first"));
    assert_eq!(now("deleted").as_deref(), Some("deleted later"));
    assert_eq!(now("new").as_deref(), Some("made later"));

    let before = done.pre_restore_id.unwrap();
    let back = plan_of(&f, &before, "m1");
    assert_eq!((back.add, back.replace, back.same, back.kept), (0, 1, 2, 1));
    go(&f, &before, "m1", &back.plan_id).unwrap();
    assert_eq!(now("changed").as_deref(), Some("second"));
    assert_eq!(now("new").as_deref(), Some("made later"));
    assert_eq!(now("same").as_deref(), Some("same"));
    assert_eq!(now("deleted").as_deref(), Some("deleted later"));

    let again = plan_of(&f, &first.id, "m1");
    go(&f, &first.id, "m1", &again.plan_id).unwrap();
    assert_eq!(now("changed").as_deref(), Some("first"));
    assert!(journals(&f.data()).unwrap().is_empty());
    assert!(no_staging(&f));
}

#[test]
fn unlistable_restore_records_block_clean_up_instead_of_counting_as_none() {
    let f = Fixture::new();
    assert!(!has_unreadable(&f.data()));
    std::fs::write(journals_dir(&f.data()), "not a folder").unwrap();
    assert!(has_unreadable(&f.data()));
    assert!(journals(&f.data()).is_err());
    assert!(needed(&f.data()).is_err());
}
