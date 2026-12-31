use super::*;
use crate::types::{Game, GamePatch, GameRoute};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

pub struct Fixture {
    pub root: PathBuf,
    pub db: Db,
    pub store: Store,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

pub static NEVER: AtomicBool = AtomicBool::new(false);

pub fn ctl() -> Ctl<'static> {
    Ctl {
        cancel: &NEVER,
        progress: &|_, _, _| {},
    }
}

impl Fixture {
    pub fn new() -> Self {
        let root = std::env::temp_dir().join(format!("gl-saves-test-{}", uuid::Uuid::new_v4()));
        let data = root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let db = Db::memory().unwrap();
        crate::db::save_game(&db.lock(), &GamePatch::from(&game("g1", "Test Game"))).unwrap();
        let store = Store::create(&default_dir(&data)).unwrap();
        Self { root, db, store }
    }

    pub fn data(&self) -> PathBuf {
        self.root.join("data")
    }

    pub fn write(&self, relative: &str, text: &str) -> PathBuf {
        let path = files::join(&self.root, relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    pub fn read(&self, relative: &str) -> Option<String> {
        std::fs::read_to_string(files::join(&self.root, relative)).ok()
    }

    pub fn mapping(&self, id: &str, folders: &[&str]) -> Mapping {
        self.mapping_for("g1", id, None, folders)
    }

    pub fn mapping_for(
        &self,
        game_id: &str,
        id: &str,
        route: Option<&str>,
        folders: &[&str],
    ) -> Mapping {
        let mapping = Mapping {
            id: id.into(),
            game_id: game_id.into(),
            route_key: route.map(Into::into),
            label: "Saves".into(),
            source: "user".into(),
            roots: folders
                .iter()
                .enumerate()
                .map(|(i, f)| StoredRoot {
                    id: format!("folder-{}", i + 1),
                    path: files::join(&self.root, f).to_string_lossy().into_owned(),
                })
                .collect(),
            enabled: true,
            exclusions: Vec::new(),
        };
        put_mapping(&self.db.lock(), &mapping).unwrap();
        mapping
    }

    pub fn capture(&self, mapping: &Mapping, reason: Reason) -> Result<Captured> {
        capture(&self.db, &self.store, mapping, reason, &request(), &ctl())
    }

    pub fn back_up(&self, mapping: &Mapping) -> Snapshot {
        match self.capture(mapping, Reason::Manual).unwrap() {
            Captured::Stored { snapshot, .. } => *snapshot,
            other => panic!("nothing was stored: {other:?}"),
        }
    }

    pub fn tmp_is_empty(&self) -> bool {
        std::fs::read_dir(self.store.tmp())
            .unwrap()
            .next()
            .is_none()
    }
}

pub fn request() -> Request {
    Request {
        title: "Test Game".into(),
        ..Default::default()
    }
}

pub fn game(id: &str, title: &str) -> Game {
    Game {
        id: id.into(),
        title: title.into(),
        store: "Steam".into(),
        routes: vec![route("steam", id)],
        ..Default::default()
    }
}

pub fn route(source: &str, app: &str) -> GameRoute {
    GameRoute {
        source_id: source.into(),
        store: "Steam".into(),
        app_id: Some(app.into()),
        launch_target: format!("steam://run/{app}"),
        installed: Some(true),
        ..Default::default()
    }
}

#[test]
fn a_backup_keeps_nested_files_of_several_folders_exactly() {
    let f = Fixture::new();
    f.write("a/slot1.sav", "one");
    f.write("a/deep/er/slot 2.sav", "two");
    f.write("b/Ünïcode ☃.dat", "three");
    let mapping = f.mapping("m1", &["a", "b"]);
    let snapshot = f.back_up(&mapping);
    assert_eq!((snapshot.files, snapshot.bytes), (3, 11));
    assert_eq!(snapshot.reason, "manual");
    let manifest = f.store.manifest(&snapshot.id).unwrap();
    verify(&f.store.snapshot_dir(&snapshot.id), &manifest, &ctl()).unwrap();
    let paths: Vec<(&str, &str)> = manifest
        .files
        .iter()
        .map(|x| (x.root.as_str(), x.path.as_str()))
        .collect();
    assert_eq!(
        paths,
        [
            ("folder-1", "deep/er/slot 2.sav"),
            ("folder-1", "slot1.sav"),
            ("folder-2", "Ünïcode ☃.dat"),
        ]
    );
    assert!(f.tmp_is_empty());
    assert_eq!(f.read("a/slot1.sav").as_deref(), Some("one"));
    let text = std::fs::read_to_string(f.store.snapshot_dir(&snapshot.id).join(MANIFEST)).unwrap();
    assert!(
        !text.contains("gl-saves-test"),
        "the manifest names a machine path"
    );
}

#[test]
fn unchanged_saves_make_no_new_backup_and_changed_ones_do() {
    let f = Fixture::new();
    f.write("a/slot.sav", "one");
    let mapping = f.mapping("m1", &["a"]);
    f.back_up(&mapping);
    for reason in [Reason::Manual, Reason::GameClosed] {
        assert_eq!(f.capture(&mapping, reason).unwrap(), Captured::Unchanged);
    }
    f.write("a/slot.sav", "two");
    assert!(matches!(
        f.capture(&mapping, Reason::GameClosed).unwrap(),
        Captured::Stored { .. }
    ));
    assert_eq!(snapshots(&f.db.lock(), Some("g1")).unwrap().len(), 2);
}

#[test]
fn an_unchanged_save_is_stored_again_when_the_last_backup_lost_its_files() {
    let f = Fixture::new();
    f.write("a/slot.sav", "one");
    let mapping = f.mapping("m1", &["a"]);
    let first = f.back_up(&mapping);
    std::fs::remove_dir_all(f.store.snapshot_dir(&first.id)).unwrap();
    assert!(matches!(
        f.capture(&mapping, Reason::GameClosed).unwrap(),
        Captured::Stored { .. }
    ));
}

#[test]
fn missing_and_empty_folders_store_nothing() {
    let f = Fixture::new();
    let missing = f.mapping("m1", &["nowhere"]);
    let error = f.capture(&missing, Reason::Manual).unwrap_err().to_string();
    assert!(error.contains("is missing"), "{error}");
    std::fs::create_dir_all(f.root.join("empty/inside")).unwrap();
    let empty = f.mapping("m2", &["empty"]);
    assert_eq!(f.capture(&empty, Reason::Manual).unwrap(), Captured::Empty);
    f.write("ok/a.sav", "x");
    let half = f.mapping("m3", &["ok", "nowhere"]);
    assert!(f.capture(&half, Reason::GameClosed).is_err());
    assert!(snapshots(&f.db.lock(), None).unwrap().is_empty());
    assert!(f.tmp_is_empty());
}

#[test]
fn exclusions_leave_files_out() {
    let f = Fixture::new();
    f.write("a/slot.sav", "one");
    f.write("a/debug.log", "noise");
    f.write("a/cache/x.bin", "noise");
    let mut mapping = f.mapping("m1", &["a"]);
    mapping.exclusions = vec!["*.LOG".into(), "cache".into()];
    let snapshot = f.back_up(&mapping);
    let manifest = f.store.manifest(&snapshot.id).unwrap();
    assert_eq!(manifest.files.len(), 1);
    assert_eq!(manifest.files[0].path, "slot.sav");
}

#[test]
fn a_file_changing_during_the_copy_is_copied_again() {
    let f = Fixture::new();
    f.write("a/slot.sav", "first");
    let target = f.root.join("a").join("slot.sav");
    let mapping = f.mapping("m1", &["a"]);
    let copies = AtomicUsize::new(0);
    let progress = |phase: Phase, _: u64, _: u64| {
        if phase == Phase::Copying && copies.fetch_add(1, Ordering::SeqCst) == 0 {
            std::fs::write(&target, "second version").unwrap();
        }
    };
    let ctl = Ctl {
        cancel: &NEVER,
        progress: &progress,
    };
    let Captured::Stored { snapshot, .. } =
        capture(&f.db, &f.store, &mapping, Reason::Manual, &request(), &ctl).unwrap()
    else {
        panic!("nothing stored")
    };
    let manifest = f.store.manifest(&snapshot.id).unwrap();
    let copy = std::fs::read_to_string(f.store.file(&snapshot.id, &manifest.files[0])).unwrap();
    assert_eq!(copy, "second version");
}

#[test]
fn files_that_never_settle_are_reported_and_leave_nothing_behind() {
    let f = Fixture::new();
    f.write("a/slot.sav", "x");
    let target = f.root.join("a").join("slot.sav");
    let mapping = f.mapping("m1", &["a"]);
    let count = AtomicUsize::new(1);
    let progress = |phase: Phase, _: u64, _: u64| {
        if phase == Phase::Copying {
            let n = count.fetch_add(1, Ordering::SeqCst);
            std::fs::write(&target, "y".repeat(n + 1)).unwrap();
        }
    };
    let ctl = Ctl {
        cancel: &NEVER,
        progress: &progress,
    };
    let error = capture(&f.db, &f.store, &mapping, Reason::Manual, &request(), &ctl)
        .unwrap_err()
        .to_string();
    assert!(error.contains("kept changing"), "{error}");
    assert!(snapshots(&f.db.lock(), None).unwrap().is_empty());
    assert!(f.tmp_is_empty());
}

#[cfg(windows)]
#[test]
fn a_locked_save_fails_the_backup_and_keeps_earlier_ones() {
    use std::os::windows::fs::OpenOptionsExt;
    let f = Fixture::new();
    let path = f.write("a/slot.sav", "one");
    let mapping = f.mapping("m1", &["a"]);
    let first = f.back_up(&mapping);
    f.write("a/slot.sav", "two!");
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    assert!(f.capture(&mapping, Reason::Manual).is_err());
    drop(held);
    assert!(f.store.has(&first.id));
    assert_eq!(snapshots(&f.db.lock(), None).unwrap().len(), 1);
    assert!(f.tmp_is_empty());
}

#[test]
fn cancelling_leaves_nothing_behind() {
    let f = Fixture::new();
    f.write("a/slot.sav", "one");
    let mapping = f.mapping("m1", &["a"]);
    let cancel = AtomicBool::new(false);
    let progress = |phase: Phase, _: u64, _: u64| {
        if phase == Phase::Copying {
            cancel.store(true, Ordering::SeqCst);
        }
    };
    let ctl = Ctl {
        cancel: &cancel,
        progress: &progress,
    };
    let error = capture(&f.db, &f.store, &mapping, Reason::Manual, &request(), &ctl).unwrap_err();
    assert!(error.is::<files::Cancelled>(), "{error:#}");
    assert!(snapshots(&f.db.lock(), None).unwrap().is_empty());
    assert!(f.tmp_is_empty());
}

fn snap(id: &str, mapping: &str, at: i64, bytes: u64, pinned: bool) -> Snapshot {
    Snapshot {
        id: id.into(),
        game_id: "g1".into(),
        mapping_id: Some(mapping.into()),
        route_key: None,
        route_label: None,
        created_at: at,
        reason: "manual".into(),
        label: None,
        pinned,
        bytes,
        files: 1,
        missing: false,
        game_title: "Test Game".into(),
        fingerprint: String::new(),
    }
}

#[test]
fn cleanup_keeps_pinned_and_the_newest_usable_backup() {
    let none = HashSet::new();
    let all = [
        snap("a5", "a", 5, 10, false),
        snap("a4", "a", 4, 10, false),
        snap("a3", "a", 3, 10, true),
        snap("a2", "a", 2, 10, false),
        snap("a1", "a", 1, 10, false),
        snap("b1", "b", 1, 10, false),
    ];
    assert_eq!(plan_cleanup(&all, 2, None, &none).delete, ["a2", "a1"]);
    let tight = plan_cleanup(&all, 200, Some(1), &none);
    assert_eq!(tight.delete, ["a1", "a2", "a4"]);
    assert!(tight.over_budget);
    let roomy = plan_cleanup(&all, 200, Some(50), &none);
    assert_eq!(roomy.delete, ["a1"]);
    assert!(!roomy.over_budget);
    let needed: HashSet<String> = ["a1".to_string()].into();
    assert_eq!(plan_cleanup(&all, 1, Some(1), &needed).delete, ["a4", "a2"]);
}

#[test]
fn a_newest_backup_without_files_does_not_count_as_the_usable_one() {
    let mut all = [
        snap("new", "a", 9, 10, false),
        snap("old", "a", 1, 10, false),
    ];
    all[0].missing = true;
    let plan = plan_cleanup(&all, 1, Some(1), &HashSet::new());
    assert!(plan.delete.is_empty());
}

#[test]
fn retention_removes_files_and_rows_of_old_backups_only() {
    let f = Fixture::new();
    let mapping = f.mapping("m1", &["a"]);
    let mut made = Vec::new();
    for n in 0..4 {
        f.write("a/slot.sav", &format!("version {n}"));
        made.push(f.back_up(&mapping).id);
        std::thread::sleep(Duration::from_millis(5));
    }
    update_snapshot(&f.db.lock(), &made[0], Some(" Before the boss "), true).unwrap();
    let prefs = Prefs {
        keep: 2,
        ..Default::default()
    };
    assert!(!apply_retention(&f.db, &f.store, &prefs, &HashSet::new()).unwrap());
    let left: Vec<String> = snapshots(&f.db.lock(), None)
        .unwrap()
        .into_iter()
        .map(|s| s.id)
        .collect();
    assert_eq!(left, [made[3].clone(), made[2].clone(), made[0].clone()]);
    assert!(!f.store.snapshot_dir(&made[1]).exists());
    let pinned = snapshot(&f.db.lock(), &made[0]).unwrap();
    assert_eq!(pinned.label.as_deref(), Some("Before the boss"));
}

#[test]
fn start_up_removes_leftovers_finishes_deletes_and_adopts_lost_backups() {
    let f = Fixture::new();
    f.write("a/slot.sav", "one");
    let mapping = f.mapping("m1", &["a"]);
    let lost = f.back_up(&mapping);
    f.write("a/slot.sav", "two");
    let deleting = f.back_up(&mapping);
    f.db.lock()
        .execute("DELETE FROM save_snapshots WHERE id=?", [&lost.id])
        .unwrap();
    std::fs::rename(
        f.store.snapshot_dir(&deleting.id),
        f.store.tmp().join(format!("deleted-{}", deleting.id)),
    )
    .unwrap();
    let leftover = f.store.tmp().join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(leftover.join("files")).unwrap();
    let foreign = f.store.tmp().join("notes");
    std::fs::create_dir_all(&foreign).unwrap();
    clean_up(&f.db, &f.store).unwrap();
    assert!(!leftover.exists());
    assert!(
        foreign.exists(),
        "only the app's own folders may be removed"
    );
    let rows = snapshots(&f.db.lock(), None).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, lost.id);
    assert!(rows[0].pinned);
    assert_eq!(rows[0].mapping_id.as_deref(), Some("m1"));
}

#[test]
fn an_unfinished_job_is_marked_after_a_crash() {
    let f = Fixture::new();
    let conn = f.db.lock();
    start_job(&conn, "j1", "g1", "backup").unwrap();
    assert_eq!(last_job(&conn, "g1").unwrap(), None);
    assert_eq!(interrupt_jobs(&conn).unwrap(), 1);
    assert_eq!(last_job(&conn, "g1").unwrap().unwrap().state, "interrupted");
}

#[test]
fn linked_games_keep_folders_apart_and_get_them_back() {
    let f = Fixture::new();
    crate::db::save_game(&f.db.lock(), &GamePatch::from(&game("g2", "Other"))).unwrap();
    f.write("a/slot.sav", "one");
    f.write("b/slot.sav", "two");
    let first = f.mapping_for("g1", "m1", Some("steam:g1"), &["a"]);
    let second = f.mapping_for("g2", "m2", Some("steam:g2"), &["b"]);
    let one = f.back_up(&first);
    let two = f.back_up(&second);
    set_override(&f.db.lock(), "g2", Some(true)).unwrap();
    let mut conn = f.db.lock();
    crate::links::link(&mut conn, &["g1".into(), "g2".into()], None).unwrap();
    assert_eq!(mappings(&conn, "g1").unwrap().len(), 2);
    assert_eq!(snapshots(&conn, Some("g1")).unwrap().len(), 2);
    assert_eq!(game_override(&conn, "g1").unwrap(), Some(true));
    let route = crate::links::RouteRef {
        index: 1,
        source_id: "steam".into(),
        launch_target: "steam://run/g2".into(),
    };
    assert_eq!(crate::links::unlink(&mut conn, "g1", &route).unwrap(), "g2");
    let ids = |game: &str| -> Vec<String> {
        snapshots(&conn, Some(game))
            .unwrap()
            .into_iter()
            .map(|s| s.id)
            .collect()
    };
    assert_eq!(ids("g1"), [one.id]);
    assert_eq!(ids("g2"), [two.id]);
    assert_eq!(mappings(&conn, "g2").unwrap()[0].id, "m2");
}

#[test]
fn removing_a_game_keeps_its_backups() {
    let f = Fixture::new();
    f.write("a/slot.sav", "one");
    let snapshot = f.back_up(&f.mapping("m1", &["a"]));
    crate::db::remove_game(&f.db.lock(), "g1").unwrap();
    assert!(f.store.has(&snapshot.id));
    assert_eq!(snapshots(&f.db.lock(), Some("g1")).unwrap().len(), 1);
}

#[test]
fn a_disconnected_backup_drive_is_an_error_not_an_empty_store() {
    let f = Fixture::new();
    let gone = f.root.join("unplugged");
    let prefs = Prefs {
        location: Some(gone.to_string_lossy().into_owned()),
        ..Default::default()
    };
    assert!(Store::open(&f.data(), &prefs).is_err());
    assert!(Store::peek(&f.data(), &prefs).is_none());
    assert!(!gone.exists());
}

#[test]
fn moving_the_store_copies_and_checks_before_anything_is_removed() {
    let f = Fixture::new();
    f.write("a/slot.sav", "one");
    let mapping = f.mapping("m1", &["a"]);
    let snapshot = f.back_up(&mapping);
    let next = copy_store(&f.store, &f.root.join("new place"), &ctl()).unwrap();
    assert!(f.store.has(&snapshot.id));
    verify(
        &next.snapshot_dir(&snapshot.id),
        &next.manifest(&snapshot.id).unwrap(),
        &ctl(),
    )
    .unwrap();
    f.write("data/save-backups/my own file.txt", "keep");
    remove_old_store(&f.db, &f.store.dir, &next, &ctl()).unwrap();
    assert!(!f.store.has(&snapshot.id));
    assert!(next.has(&snapshot.id));
    assert!(f.read("data/save-backups/my own file.txt").is_some());
}

#[test]
fn a_damaged_backup_stops_the_move_and_the_old_store_is_not_removed_early() {
    let f = Fixture::new();
    f.write("a/slot.sav", "one");
    let snapshot = f.back_up(&f.mapping("m1", &["a"]));
    let empty = Store::create(&f.root.join("other")).unwrap();
    assert!(remove_old_store(&f.db, &f.store.dir, &empty, &ctl()).is_err());
    assert!(f.store.has(&snapshot.id));
    let manifest = f.store.manifest(&snapshot.id).unwrap();
    std::fs::write(f.store.file(&snapshot.id, &manifest.files[0]), "bad").unwrap();
    let error = copy_store(&f.store, &f.root.join("new"), &ctl()).unwrap_err();
    assert!(error.to_string().contains("damaged"), "{error:#}");
}

#[test]
fn settings_are_checked_and_kept() {
    let f = Fixture::new();
    let conn = f.db.lock();
    assert!(
        !prefs(&conn).unwrap().automatic,
        "automatic backups are opt-in"
    );
    for bad in [0, MAX_KEEP + 1] {
        assert!(put_prefs(
            &conn,
            &Prefs {
                keep: bad,
                ..Default::default()
            }
        )
        .is_err());
    }
    let wanted = Prefs {
        automatic: true,
        keep: 3,
        ..Default::default()
    };
    put_prefs(&conn, &wanted).unwrap();
    assert_eq!(prefs(&conn).unwrap(), wanted);
}

#[test]
fn the_new_tables_are_added_to_an_existing_library_without_touching_it() {
    let dir = std::env::temp_dir().join(format!("gl-saves-db-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("library.sqlite");
    {
        let db = Db::open(&file).unwrap();
        let conn = db.lock();
        crate::db::save_game(&conn, &GamePatch::from(&game("g1", "Kept"))).unwrap();
        for table in [
            "save_mappings",
            "save_snapshots",
            "save_game_prefs",
            "save_jobs",
        ] {
            conn.execute_batch(&format!("DROP TABLE {table}")).unwrap();
        }
    }
    {
        let db = Db::open(&file).unwrap();
        let conn = db.lock();
        assert_eq!(
            crate::db::get_game(&conn, "g1").unwrap().unwrap().title,
            "Kept"
        );
        assert!(snapshots(&conn, None).unwrap().is_empty());
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[cfg(windows)]
#[test]
fn the_same_folder_under_another_name_is_never_taken_for_an_old_copy() {
    let f = Fixture::new();
    f.write("a/slot.sav", "one");
    let snapshot = f.back_up(&f.mapping("m1", &["a"]));
    let alias = f.root.join("alias");
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&alias)
        .arg(&f.store.dir)
        .output()
        .unwrap();
    assert!(made.status.success());
    assert!(copy_store(&f.store, &alias, &ctl()).is_err());
    let current = Store { dir: alias.clone() };
    assert!(remove_old_store(&f.db, &f.store.dir, &current, &ctl()).is_err());
    assert!(remove_old_store(&f.db, &alias, &f.store, &ctl()).is_err());
    assert!(f.store.has(&snapshot.id));
    assert!(Store::is_store(&f.store.dir));
    let left = std::fs::read_dir(f.store.snapshots()).unwrap().count();
    assert_eq!(left, 1, "a probe file was left behind");
    std::fs::remove_dir(&alias).unwrap();
}

#[cfg(windows)]
#[test]
fn an_old_copy_the_new_location_links_into_is_kept() {
    let f = Fixture::new();
    f.write("a/slot.sav", "one");
    let snapshot = f.back_up(&f.mapping("m1", &["a"]));
    let next = Store::create(&f.root.join("next")).unwrap();
    let link = next.snapshot_dir(&snapshot.id);
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&link)
        .arg(f.store.snapshot_dir(&snapshot.id))
        .output()
        .unwrap();
    assert!(made.status.success());
    let error = remove_old_store(&f.db, &f.store.dir, &next, &ctl()).unwrap_err();
    assert!(
        error.to_string().contains("nothing was deleted"),
        "{error:#}"
    );
    assert!(f.store.has(&snapshot.id));
    std::fs::remove_dir(&link).unwrap();
}

#[test]
fn deleting_an_old_copy_keeps_backups_that_exist_only_there() {
    let f = Fixture::new();
    f.write("a/slot.sav", "one");
    let mapping = f.mapping("m1", &["a"]);
    let copied = f.back_up(&mapping);
    let next = copy_store(&f.store, &f.root.join("next"), &ctl()).unwrap();
    f.write("a/slot.sav", "made by another PC");
    let foreign = f.back_up(&mapping);
    f.db.lock()
        .execute("DELETE FROM save_snapshots WHERE id=?", [&foreign.id])
        .unwrap();
    let kept = remove_old_store(&f.db, &f.store.dir, &next, &ctl()).unwrap();
    assert_eq!(kept, OldCopy::Kept(1));
    assert!(f.store.has(&foreign.id) && !f.store.has(&copied.id));
    assert!(next.has(&copied.id) && Store::is_store(&f.store.dir));
}

#[test]
fn an_old_copy_stays_when_the_current_one_is_damaged() {
    let f = Fixture::new();
    f.write("a/slot.sav", "one");
    let snapshot = f.back_up(&f.mapping("m1", &["a"]));
    let next = copy_store(&f.store, &f.root.join("next"), &ctl()).unwrap();
    let manifest = next.manifest(&snapshot.id).unwrap();
    std::fs::write(next.file(&snapshot.id, &manifest.files[0]), "bad").unwrap();
    let error = remove_old_store(&f.db, &f.store.dir, &next, &ctl()).unwrap_err();
    assert!(error.to_string().contains("was kept"), "{error:#}");
    let old = f.store.manifest(&snapshot.id).unwrap();
    verify(&f.store.snapshot_dir(&snapshot.id), &old, &ctl()).unwrap();
}

#[test]
fn an_old_copy_the_user_already_deleted_is_forgotten() {
    let f = Fixture::new();
    let gone = f.root.join("gone");
    let forgotten = remove_old_store(&f.db, &gone, &f.store, &ctl()).unwrap();
    assert_eq!(forgotten, OldCopy::Gone);
    let unplugged = gone.join("GameLobbies save backups");
    assert!(remove_old_store(&f.db, &unplugged, &f.store, &ctl()).is_err());
}

#[test]
fn a_folder_with_other_backups_is_only_taken_over_by_an_empty_library() {
    let f = Fixture::new();
    f.write("a/slot.sav", "one");
    let mapping = f.mapping("m1", &["a"]);
    f.back_up(&mapping);
    let next = copy_store(&f.store, &f.root.join("next"), &ctl()).unwrap();
    check_target(&f.db, &next.dir).unwrap();
    check_target(&f.db, &f.root.join("not there")).unwrap();
    f.write("a/slot.sav", "two");
    let second = f.back_up(&mapping);
    f.db.lock()
        .execute("DELETE FROM save_snapshots WHERE id=?", [&second.id])
        .unwrap();
    let error = check_target(&f.db, &f.store.dir).unwrap_err();
    assert!(error.to_string().contains("already holds"), "{error:#}");
    f.db.lock()
        .execute("DELETE FROM save_snapshots", [])
        .unwrap();
    check_target(&f.db, &f.store.dir).unwrap();
}
