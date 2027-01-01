use super::*;
use crate::db::{self, Db};
use crate::local::{self, WatchScan};
use crate::localscan::tests::TempDir;
use crate::roots::RootGuard;
use crate::types::Game;
use std::fs::OpenOptions;
use std::sync::mpsc as std_mpsc;
use std::time::SystemTime;

const T: Timing = Timing::DEFAULT;
const WALL0: i64 = 1_800_000_000_000;

fn key(name: &str) -> String {
    format!(r"c:\roms\gba\{}", name.to_lowercase())
}

fn added(name: &str) -> Change {
    Change::Added {
        key: key(name),
        path: PathBuf::from(key(name)),
    }
}

/// Simulated files: a copy runs from `start` to `end` (ms). The size is reserved up front and the
/// modified time only moves when the copy ends, the hardest case for "is it finished?".
#[derive(Default)]
struct Files(BTreeMap<String, (u64, u64)>);

impl Files {
    fn copy(&mut self, name: &str, start: u64, end: u64) {
        self.0.insert(key(name), (start, end));
    }

    fn sample(&self, key: &str, now: u64) -> Option<Sample> {
        let (start, end) = *self.0.get(key)?;
        (now >= start).then(|| Sample {
            size: 1_000,
            modified: WALL0 + if now < end { start } else { end } as i64,
            writing: now < end,
            taken: WALL0 + now as i64,
        })
    }

    fn copying(&self, key: &str, now: u64) -> bool {
        self.0.get(key).is_some_and(|(s, e)| *s <= now && now < *e)
    }
}

struct Run {
    scans: Vec<(u64, ScanPlan)>,
    waits_for_game: usize,
    wakeups: usize,
}

/// Drives a `Folder` the way the app does: only at its deadlines and when a change arrives.
fn simulate(
    folder: &mut Folder,
    files: &Files,
    mut events: Vec<(u64, Change)>,
    until: u64,
    game: impl Fn(u64) -> bool,
) -> Run {
    events.sort_by_key(|(t, _)| *t);
    let mut run = Run {
        scans: Vec::new(),
        waits_for_game: 0,
        wakeups: 0,
    };
    let mut next_event = 0;
    let mut now = 0;
    loop {
        while next_event < events.len() && events[next_event].0 <= now {
            folder.change(events[next_event].1.clone(), events[next_event].0);
            next_event += 1;
        }
        let mut guard = 0;
        loop {
            guard += 1;
            assert!(guard < 100, "the state machine did not settle at {now}");
            match folder.next(now, game(now)) {
                Step::Sample(list) => {
                    let results = list
                        .into_iter()
                        .map(|(k, _)| {
                            let s = files.sample(&k, now);
                            (k, s)
                        })
                        .collect();
                    folder.sampled(results, now);
                }
                Step::Scan => {
                    let plan = folder.scan_started(now);
                    run.scans.push((now, plan));
                    folder.scan_finished(ScanEnd::Applied { discovered: vec![] }, now);
                }
                Step::WaitForGame => {
                    run.waits_for_game += 1;
                    break;
                }
                Step::Idle => break,
            }
        }
        let upcoming = [events.get(next_event).map(|(t, _)| *t), folder.deadline()]
            .into_iter()
            .flatten()
            .min();
        match upcoming {
            Some(at) if at <= until => {
                assert!(at >= now, "a deadline in the past at {now}");
                now = at.max(now + 1);
                run.wakeups += 1;
            }
            _ => return run,
        }
    }
}

#[test]
fn finished_needs_no_writer_and_five_quiet_seconds() {
    let s = |size, modified, writing, taken| Sample {
        size,
        modified,
        writing,
        taken,
    };
    assert!(!finished(None, &s(10, 0, true, 60_000), T.stable));
    assert!(!finished(None, &s(10, 58_000, false, 60_000), T.stable));
    assert!(finished(None, &s(10, 55_000, false, 60_000), T.stable));
    let earlier = s(10, 90_000, false, 50_000);
    assert!(
        finished(Some(&earlier), &s(10, 90_000, false, 55_000), T.stable),
        "a time in the future still counts when nothing changed between two samples"
    );
    assert!(!finished(
        Some(&earlier),
        &s(11, 90_000, false, 56_000),
        T.stable
    ));
    assert!(!finished(
        Some(&s(10, 0, true, 0)),
        &s(10, 0, true, 60_000),
        T.stable
    ));
}

#[test]
fn only_game_files_and_folders_count() {
    assert_eq!(relevance(r"GBA\Zelda.gba", None), Relevance::File);
    assert_eq!(relevance(r"PS2\Okami.iso", Some(false)), Relevance::File);
    assert_eq!(relevance(r"PC\Celeste\Celeste.exe", None), Relevance::File);
    assert_eq!(relevance(r"PS1\Game (Track 1).bin", None), Relevance::File);
    assert_eq!(relevance(r"PS2\New Game", Some(true)), Relevance::Folder);
    for ignored in [
        r"GBA\Zelda.srm",
        r"GBA\Zelda.sav",
        r"GBA\Zelda.state",
        r"GBA\emulator.log",
        r"GBA\cover.png",
        r"GBA\boxart.jpg",
        r"PS2\Okami.iso.part",
        r"PS2\Okami.iso.crdownload",
        r"PS2\~$note.docx",
        r"$RECYCLE.BIN\S-1-5\x.iso",
        r".git\index",
        r"GBA\desktop.ini",
        r"PC\Game\engine.dll",
    ] {
        assert_eq!(relevance(ignored, None), Relevance::Ignore, "{ignored}");
        assert_eq!(
            relevance(ignored, Some(false)),
            Relevance::Ignore,
            "{ignored}"
        );
    }
    assert_eq!(
        relevance(r"PC\Game\data.pak", Some(false)),
        Relevance::Activity
    );
    assert_eq!(relevance(r"PC\Game v1.2", None), Relevance::Unknown);
}

#[test]
fn one_copied_rom_gives_one_scan_after_it_is_finished() {
    let mut files = Files::default();
    files.copy("zelda.gba", 0, 2_000);
    let events = (0..=20).map(|i| (i * 100, added("Zelda.gba"))).collect();
    let mut folder = Folder::new(T);
    let run = simulate(&mut folder, &files, events, 3_600_000, |_| false);
    assert_eq!(run.scans.len(), 1);
    let (at, plan) = &run.scans[0];
    assert!(*at >= 2_000 + T.add_quiet && *at <= 2_000 + 20_000, "{at}");
    assert!(plan.finished.contains(&key("zelda.gba")));
    assert!(plan.unfinished.is_empty());
    assert_eq!(folder.deadline(), None, "no timer once everything is done");
    assert_eq!(folder.activity(), Activity::Idle);
}

#[test]
fn a_copy_that_reserved_its_size_is_not_added_until_it_is_closed() {
    let mut files = Files::default();
    files.copy("okami.iso", 0, 600_000);
    let mut folder = Folder::new(T);
    let events = vec![(0, added("Okami.iso"))];
    let run = simulate(&mut folder, &files, events.clone(), 590_000, |_| false);
    assert!(
        run.scans.is_empty(),
        "nothing to add while the copy is open"
    );
    assert_eq!(folder.activity(), Activity::Copying);
    assert!(
        run.wakeups < 20,
        "rechecks back off: {} wakeups",
        run.wakeups
    );
    let mut folder = Folder::new(T);
    let run = simulate(&mut folder, &files, events, 3_000_000, |_| false);
    assert_eq!(run.scans.len(), 1);
    let (at, plan) = &run.scans[0];
    assert!(*at >= 600_000 + T.stable as u64, "{at}");
    assert!(*at <= 600_000 + T.recheck_max + T.stable as u64 * 2, "{at}");
    assert!(plan.finished.contains(&key("okami.iso")));
    assert_eq!(folder.deadline(), None);
}

#[test]
fn five_hundred_roms_give_a_few_scans_and_none_is_added_early() {
    let mut files = Files::default();
    let mut events = Vec::new();
    for i in 0..500u64 {
        let name = format!("game {i}.gba");
        files.copy(&name, i * 1_000, i * 1_000 + 900);
        for step in 0..5 {
            events.push((i * 1_000 + step * 200, added(&name)));
        }
    }
    let mut folder = Folder::new(T);
    let run = simulate(&mut folder, &files, events, 7_200_000, |_| false);
    assert!(
        (1..=5).contains(&run.scans.len()),
        "{} scans",
        run.scans.len()
    );
    let mut added = BTreeSet::new();
    for (at, plan) in &run.scans {
        for k in &plan.finished {
            assert!(!files.copying(k, *at), "{k} was still copying at {at}");
            assert!(added.insert(k.clone()), "{k} added twice");
        }
        for k in files.0.keys().filter(|k| files.copying(k, *at)) {
            assert!(
                plan.unfinished.contains(k) || plan.active.contains(k),
                "{k} copying at {at} is not held back"
            );
        }
    }
    assert_eq!(added.len(), 500);
    assert_eq!(folder.deadline(), None);
}

#[test]
fn one_long_download_does_not_hold_back_the_rest() {
    let mut files = Files::default();
    files.copy("big.iso", 0, 3_000_000);
    files.copy("small.gba", 1_000, 2_000);
    let mut events: Vec<(u64, Change)> =
        (0..1_000).map(|i| (i * 1_000, added("big.iso"))).collect();
    events.push((1_000, added("small.gba")));
    let mut folder = Folder::new(T);
    let run = simulate(&mut folder, &files, events, 400_000, |_| false);
    let (at, plan) = run.scans.first().expect("the small file is added");
    assert!(*at <= T.max_wait + 10_000, "{at}");
    assert!(plan.finished.contains(&key("small.gba")));
    assert!(plan.unfinished.contains(&key("big.iso")) || plan.active.contains(&key("big.iso")));
    assert!(run
        .scans
        .iter()
        .all(|(_, p)| !p.finished.contains(&key("big.iso"))));
}

#[test]
fn a_deleted_rom_waits_sixty_seconds() {
    let files = Files::default();
    let mut folder = Folder::new(T);
    let events = vec![(
        0,
        Change::Removed {
            key: key("zelda.gba"),
        },
    )];
    let run = simulate(&mut folder, &files, events, 600_000, |_| false);
    assert_eq!(run.scans.len(), 1);
    assert_eq!(run.scans[0].0, T.delete_quiet);

    let mut files = Files::default();
    files.copy("new.gba", 30_000, 30_100);
    let mut folder = Folder::new(T);
    let events = vec![
        (
            0,
            Change::Removed {
                key: key("old.gba"),
            },
        ),
        (30_000, added("new.gba")),
    ];
    let run = simulate(&mut folder, &files, events, 600_000, |_| false);
    assert_eq!(run.scans.len(), 1);
    assert!(
        run.scans[0].0 >= T.delete_quiet,
        "a scan would mark it missing early"
    );
}

#[test]
fn lost_events_lead_to_one_catch_up_scan_after_the_removal_wait() {
    let files = Files::default();
    let mut folder = Folder::new(T);
    let events = vec![(0, Change::Lost), (5_000, Change::Lost)];
    let run = simulate(&mut folder, &files, events, 600_000, |_| false);
    assert_eq!(run.scans.len(), 1);
    assert!(run.scans[0].0 >= 5_000 + T.delete_quiet);
}

#[test]
fn catch_up_at_start_runs_once() {
    let files = Files::default();
    let mut folder = Folder::new(T);
    let events = vec![(
        0,
        Change::CatchUp {
            delay: T.start_delay,
        },
    )];
    let run = simulate(&mut folder, &files, events, 3_600_000, |_| false);
    assert_eq!(run.scans.len(), 1);
    assert_eq!(run.scans[0].0, T.start_delay);
    assert_eq!(folder.deadline(), None);
}

#[test]
fn nothing_is_scanned_while_a_game_runs() {
    let mut files = Files::default();
    files.copy("zelda.gba", 0, 1_000);
    let mut folder = Folder::new(T);
    let events = vec![
        (0, added("Zelda.gba")),
        (
            500,
            Change::Removed {
                key: key("old.gba"),
            },
        ),
    ];
    let game_ends = 1_800_000;
    let run = simulate(&mut folder, &files, events, 3_600_000, |now| {
        now < game_ends
    });
    assert!(run.waits_for_game > 0);
    assert_eq!(run.scans.len(), 1);
    assert!(run.scans[0].0 >= game_ends);
    assert!(run.scans[0].0 <= game_ends + T.game_recheck);
}

#[test]
fn the_game_wait_is_shown() {
    let mut folder = Folder::new(T);
    folder.change(Change::Removed { key: key("a.gba") }, 0);
    assert_eq!(folder.next(T.delete_quiet, true), Step::WaitForGame);
    assert_eq!(folder.activity(), Activity::WaitingForGame);
    assert_eq!(
        folder.deadline(),
        Some(T.delete_quiet + T.game_recheck),
        "checks again later, not in a loop"
    );
    assert_eq!(
        folder.next(T.delete_quiet + T.game_recheck, false),
        Step::Scan
    );
}

#[test]
fn a_scan_that_saw_a_removal_is_thrown_away_and_repeated() {
    let mut folder = Folder::new(T);
    folder.change(Change::Removed { key: key("a.gba") }, 0);
    assert_eq!(folder.next(T.delete_quiet, false), Step::Scan);
    folder.scan_started(T.delete_quiet);
    assert_eq!(folder.deadline(), None, "one scan at a time");
    folder.change(Change::Removed { key: key("b.gba") }, T.delete_quiet + 100);
    folder.scan_finished(ScanEnd::Discarded, T.delete_quiet + 200);
    assert_eq!(
        folder.deadline(),
        Some(T.delete_quiet + 200 + T.delete_quiet)
    );
    assert_eq!(folder.next(T.delete_quiet + 150, false), Step::Idle);
}

#[test]
fn a_failed_scan_is_retried_later_and_later() {
    let mut folder = Folder::new(T);
    folder.change(Change::Removed { key: key("a.gba") }, 0);
    let mut now = T.delete_quiet;
    let mut gaps = Vec::new();
    for _ in 0..4 {
        assert_eq!(folder.next(now, false), Step::Scan);
        folder.scan_started(now);
        folder.scan_finished(ScanEnd::Failed, now);
        let next = folder.deadline().unwrap();
        gaps.push(next - now);
        now = next;
    }
    assert!(gaps.windows(2).all(|w| w[1] >= w[0]), "{gaps:?}");
    assert!(gaps[0] >= T.retry_first);
}

#[test]
fn changes_during_a_scan_lead_to_another_scan() {
    let mut files = Files::default();
    files.copy("a.gba", 0, 100);
    files.copy("b.gba", 11_000, 11_100);
    let mut folder = Folder::new(T);
    folder.change(added("a.gba"), 0);
    let now = T.add_quiet;
    let Step::Sample(list) = folder.next(now, false) else {
        panic!("samples first")
    };
    folder.sampled(
        list.into_iter()
            .map(|(k, _)| {
                let s = files.sample(&k, now);
                (k, s)
            })
            .collect(),
        now,
    );
    assert_eq!(folder.next(now, false), Step::Scan);
    let plan = folder.scan_started(now);
    assert!(plan.finished.contains(&key("a.gba")));
    folder.change(added("b.gba"), 11_000);
    folder.scan_finished(ScanEnd::Applied { discovered: vec![] }, 12_000);
    assert_eq!(folder.deadline(), Some(11_000 + T.add_quiet));
}

#[test]
fn files_found_unfinished_by_a_scan_are_checked_again_and_then_given_up() {
    let mut folder = Folder::new(T);
    folder.change(Change::CatchUp { delay: 0 }, 0);
    assert_eq!(folder.next(0, false), Step::Scan);
    folder.scan_started(0);
    let writing = Sample {
        size: 5,
        modified: WALL0,
        writing: true,
        taken: WALL0,
    };
    folder.scan_finished(
        ScanEnd::Applied {
            discovered: vec![(key("open.iso"), PathBuf::from(key("open.iso")), writing)],
        },
        0,
    );
    assert_eq!(folder.activity(), Activity::Copying);
    assert_eq!(folder.deadline(), Some(T.recheck_first));
    let mut files = Files::default();
    files.copy("open.iso", 0, u64::MAX);
    let run = simulate(&mut folder, &files, vec![], 10 * 3_600_000, |_| false);
    assert!(run.scans.is_empty());
    assert!(run.wakeups < 30, "{} wakeups", run.wakeups);
    assert_eq!(
        folder.deadline(),
        None,
        "no timer for a file left open for hours"
    );
    assert_eq!(folder.activity(), Activity::Idle);
}

#[test]
fn an_idle_folder_needs_no_timer() {
    let mut folder = Folder::new(T);
    assert_eq!(folder.deadline(), None);
    assert_eq!(folder.next(1_000_000, false), Step::Idle);
    folder.change(Change::Activity { key: key("x.pak") }, 0);
    let run = simulate(&mut folder, &Files::default(), vec![], 600_000, |_| false);
    assert!(run.scans.is_empty(), "unknown file types alone never scan");
    assert_eq!(folder.deadline(), None);
}

#[test]
fn a_removed_folder_drops_its_copies() {
    let mut folder = Folder::new(T);
    folder.change(added("sub/a.gba"), 0);
    folder.change(
        Change::Removed {
            key: r"c:\roms\gba".into(),
        },
        100,
    );
    let run = simulate(&mut folder, &Files::default(), vec![], 600_000, |_| false);
    assert_eq!(run.scans.len(), 1);
    assert!(run.scans[0].1.unfinished.is_empty());
}

fn holder_sample(writing: bool, modified: i64) -> impl Fn(&Path) -> Option<Sample> {
    move |_| {
        Some(Sample {
            size: 1,
            modified,
            writing,
            taken: crate::types::now_ms(),
        })
    }
}

#[test]
fn the_holder_never_holds_back_a_known_file_or_folder() {
    let known: HashSet<String> = [r"d:\roms\gba\zelda.gba", r"d:\roms\pc\celeste"]
        .into_iter()
        .map(String::from)
        .collect();
    let plan = ScanPlan {
        unfinished: [r"d:\roms\gba\zelda.gba", r"d:\roms\pc\celeste\update.exe"]
            .into_iter()
            .map(String::from)
            .collect(),
        ..Default::default()
    };
    let sample = holder_sample(true, 0);
    let holder = Holder::new(&known, &plan, &sample, T.stable);
    assert!(!holder.file(Path::new(r"D:\Roms\GBA\Zelda.gba")));
    assert!(!holder.folder(Path::new(r"D:\Roms\PC\Celeste"), None));
    assert!(
        !holder.folder(
            Path::new(r"D:\Roms\PC\Celeste"),
            Some(Path::new(r"D:\Roms\PC\Celeste\update.exe"))
        ),
        "a folder holding a known game is scanned even if a new main file is copying"
    );
    assert!(!holder.folder(Path::new(r"D:\Roms\GBA"), None));
    assert!(!holder.index(Path::new(r"D:\Roms\GBA\Zelda.gba")));
    assert!(holder.file(Path::new(r"D:\Roms\GBA\Other.gba")));
    assert!(holder.folder(
        Path::new(r"D:\Roms\PC\New Game"),
        Some(Path::new(r"D:\Roms\PC\New Game\game.exe"))
    ));
    assert_eq!(
        holder.discovered().len(),
        2,
        "the new file and the new folder's main file"
    );
}

#[test]
fn the_holder_holds_back_new_files_that_are_busy() {
    let known = HashSet::new();
    let plan = ScanPlan {
        unfinished: [r"d:\roms\ps1\game (track 1).bin"]
            .into_iter()
            .map(String::from)
            .collect(),
        finished: [r"d:\roms\gba\done.gba"]
            .into_iter()
            .map(String::from)
            .collect(),
        active: [r"d:\roms\pc\new\data.pak"]
            .into_iter()
            .map(String::from)
            .collect(),
    };
    let old = crate::types::now_ms() - 60_000;
    let sample = holder_sample(false, old);
    let holder = Holder::new(&known, &plan, &sample, T.stable);
    assert!(holder.file(Path::new(r"D:\Roms\PS1\Game (Track 1).bin")));
    assert!(
        holder.index(Path::new(r"D:\Roms\PS1\Game.cue")),
        "its track is still copying"
    );
    assert!(!holder.index(Path::new(r"D:\Roms\PS2\Other.cue")));
    assert!(!holder.file(Path::new(r"D:\Roms\GBA\Done.gba")));
    assert!(
        !holder.file(Path::new(r"D:\Roms\GBA\Old.gba")),
        "finished long ago"
    );
    assert!(holder.folder(Path::new(r"D:\Roms\PC\New"), None));
    assert!(!holder.folder(Path::new(r"D:\Roms\PC\Quiet"), None));
    let recent = holder_sample(false, crate::types::now_ms());
    let holder = Holder::new(&known, &plan, &recent, T.stable);
    assert!(holder.file(Path::new(r"D:\Roms\GBA\Just written.gba")));
    let gone = |_: &Path| None;
    let holder = Holder::new(&known, &plan, &gone, T.stable);
    assert!(holder.file(Path::new(r"D:\Roms\GBA\Vanished.gba")));
}

// ---------------------------------------------------------------------------------------------
// Real files.

fn set_old(path: &Path) {
    let file = OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(120))
        .unwrap();
}

#[test]
fn a_file_open_for_writing_is_seen_even_with_its_size_reserved() {
    let dir = TempDir::new("rom-watch-open");
    let path = dir.path().join("copy.iso");
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&path)
        .unwrap();
    file.set_len(4 * 1024 * 1024).unwrap();
    assert_eq!(os::open_for_writing(&path), Some(true));
    let sample = sample_file(&path).unwrap();
    assert!(sample.writing);
    assert_eq!(sample.size, 4 * 1024 * 1024);
    drop(file);
    assert_eq!(os::open_for_writing(&path), Some(false));
    let reader = std::fs::File::open(&path).unwrap();
    assert_eq!(os::open_for_writing(&path), Some(false), "a reader is fine");
    drop(reader);
    set_old(&path);
    let sample = sample_file(&path).unwrap();
    assert!(finished(None, &sample, T.stable));
    assert_eq!(os::open_for_writing(&dir.path().join("none.iso")), None);
    assert!(sample_file(&dir.path().join("none.iso")).is_none());
}

#[test]
fn the_temp_drive_is_a_fixed_drive_with_a_letter() {
    let dir = TempDir::new("rom-watch-drive");
    let bit = os::letter_bit(dir.path()).unwrap();
    assert_ne!(os::drive_letters() & bit, 0);
    assert_eq!(os::drive_kind(dir.path()), os::DriveKind::Fixed);
    assert_eq!(os::letter_bit(Path::new(r"\\server\share")), None);
}

#[test]
fn the_drive_monitor_calls_back_and_stops() {
    let (tx, rx) = std_mpsc::channel();
    let monitor = os::DriveMonitor::start(move || {
        let _ = tx.send(());
    })
    .unwrap();
    monitor.poke();
    assert!(rx.recv_timeout(Duration::from_secs(20)).is_ok());
    let started = Instant::now();
    drop(monitor);
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[test]
fn notifications_parse_and_stop_at_the_end() {
    let mut data = Vec::new();
    for (i, (action, name)) in [(1u32, "a.gba"), (4, "old"), (5, "new")].iter().enumerate() {
        let units: Vec<u8> = name.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        let len = 12 + units.len();
        let padded = len.div_ceil(4) * 4;
        let next = if i == 2 { 0 } else { padded as u32 };
        data.extend(next.to_le_bytes());
        data.extend(action.to_le_bytes());
        data.extend((units.len() as u32).to_le_bytes());
        data.extend(&units);
        data.resize(data.len() + padded - len, 0);
    }
    let parsed = os::parse_notifications(&data);
    assert_eq!(
        parsed,
        vec![
            (os::Action::Added, "a.gba".to_string()),
            (os::Action::RenamedFrom, "old".to_string()),
            (os::Action::RenamedTo, "new".to_string()),
        ]
    );
    assert!(os::parse_notifications(&data[..20]).is_empty());
}

struct Watched {
    _watch: os::DirWatch,
    rx: std_mpsc::Receiver<os::Batch>,
}

fn watch(dir: &Path, buffer: usize) -> Watched {
    let (tx, rx) = std_mpsc::channel();
    let watch = os::DirWatch::start(dir, buffer, move |b| {
        let _ = tx.send(b);
    })
    .unwrap();
    Watched { _watch: watch, rx }
}

impl Watched {
    /// Collects batches until `done` says so, for at most `limit`.
    fn until(&self, limit: Duration, mut done: impl FnMut(&[os::Batch]) -> bool) -> Vec<os::Batch> {
        let started = Instant::now();
        let mut seen = Vec::new();
        while started.elapsed() < limit && !done(&seen) {
            if let Ok(b) = self.rx.recv_timeout(Duration::from_millis(200)) {
                seen.push(b);
            }
        }
        seen
    }
}

fn has(batches: &[os::Batch], action: os::Action, tail: &str) -> bool {
    batches.iter().any(|b| match b {
        os::Batch::Changes(list) => list
            .iter()
            .any(|(a, n)| *a == action && n.to_lowercase().ends_with(&tail.to_lowercase())),
        _ => false,
    })
}

const LIMIT: Duration = Duration::from_secs(30);

#[test]
fn the_watcher_reports_create_rename_delete_and_folder_moves() {
    let dir = TempDir::new("rom-watch-events");
    dir.dir("GBA");
    let outside = TempDir::new("rom-watch-outside");
    let w = watch(dir.path(), os::BUFFER_BYTES);
    std::thread::sleep(Duration::from_millis(200));
    let rom = dir.write("GBA/Zelda.gba", b"rom");
    let seen = w.until(LIMIT, |b| has(b, os::Action::Added, r"GBA\Zelda.gba"));
    assert!(has(&seen, os::Action::Added, r"GBA\Zelda.gba"), "{seen:?}");
    std::fs::rename(&rom, dir.path().join("GBA/Link.gba")).unwrap();
    let seen = w.until(LIMIT, |b| has(b, os::Action::RenamedTo, r"GBA\Link.gba"));
    assert!(
        has(&seen, os::Action::RenamedFrom, r"GBA\Zelda.gba"),
        "{seen:?}"
    );
    std::fs::remove_file(dir.path().join("GBA/Link.gba")).unwrap();
    let seen = w.until(LIMIT, |b| has(b, os::Action::Removed, r"GBA\Link.gba"));
    assert!(has(&seen, os::Action::Removed, r"GBA\Link.gba"), "{seen:?}");
    outside.write("PS2/Okami.iso", b"iso");
    std::fs::rename(outside.path().join("PS2"), dir.path().join("PS2")).unwrap();
    let seen = w.until(LIMIT, |b| {
        has(b, os::Action::Added, "PS2") || has(b, os::Action::RenamedTo, "PS2")
    });
    assert!(
        has(&seen, os::Action::Added, "PS2") || has(&seen, os::Action::RenamedTo, "PS2"),
        "{seen:?}"
    );
    std::fs::rename(dir.path().join("PS2"), outside.path().join("PS2 back")).unwrap();
    let seen = w.until(LIMIT, |b| {
        has(b, os::Action::Removed, "PS2") || has(b, os::Action::RenamedFrom, "PS2")
    });
    assert!(
        has(&seen, os::Action::Removed, "PS2") || has(&seen, os::Action::RenamedFrom, "PS2"),
        "{seen:?}"
    );
}

#[test]
fn thousands_of_changes_arrive_or_are_reported_lost() {
    let dir = TempDir::new("rom-watch-many");
    dir.dir("GBA");
    let w = watch(dir.path(), os::BUFFER_BYTES);
    std::thread::sleep(Duration::from_millis(200));
    for i in 0..3_000 {
        std::fs::write(dir.path().join(format!("GBA/game {i:04}.gba")), b"x").unwrap();
    }
    let mut names = HashSet::new();
    let mut lost = false;
    let started = Instant::now();
    while started.elapsed() < LIMIT && !lost && names.len() < 3_000 {
        match w.rx.recv_timeout(Duration::from_millis(500)) {
            Ok(os::Batch::Changes(list)) => {
                for (action, name) in list {
                    if action == os::Action::Added {
                        names.insert(name.to_lowercase());
                    }
                }
            }
            Ok(os::Batch::Lost) => lost = true,
            Ok(os::Batch::Failed(code)) => panic!("watch failed: {code}"),
            Err(_) => {}
        }
    }
    assert!(
        lost || names.len() == 3_000,
        "{} of 3000, none lost",
        names.len()
    );
}

#[test]
fn an_overflowing_buffer_is_reported_as_lost() {
    let dir = TempDir::new("rom-watch-overflow");
    let (tx, rx) = std_mpsc::channel();
    let slow = std::sync::atomic::AtomicBool::new(true);
    let watch = os::DirWatch::start(dir.path(), 1024, move |b| {
        if slow.swap(false, Ordering::SeqCst) {
            std::thread::sleep(Duration::from_secs(2));
        }
        let _ = tx.send(b);
    })
    .unwrap();
    std::thread::sleep(Duration::from_millis(200));
    std::fs::write(dir.path().join("first.gba"), b"x").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    for i in 0..500 {
        std::fs::write(
            dir.path()
                .join(format!("a rather long file name {i:04}.gba")),
            b"x",
        )
        .unwrap();
    }
    let started = Instant::now();
    let mut lost = false;
    while started.elapsed() < LIMIT && !lost {
        if let Ok(os::Batch::Lost) = rx.recv_timeout(Duration::from_millis(500)) {
            lost = true;
        }
    }
    assert!(lost, "a full buffer must be noticed");
    drop(watch);
}

#[test]
fn removing_or_renaming_the_watched_folder_ends_or_keeps_the_watch_safely() {
    let parent = TempDir::new("rom-watch-root");
    let root = parent.dir("Roms");
    parent.write("Roms/GBA/a.gba", b"x");
    let w = watch(&root, os::BUFFER_BYTES);
    std::thread::sleep(Duration::from_millis(200));
    std::fs::remove_dir_all(&root).unwrap();
    let seen = w.until(LIMIT, |b| {
        b.iter().any(|x| matches!(x, os::Batch::Failed(_)))
    });
    assert!(
        seen.iter().any(|x| matches!(x, os::Batch::Failed(_))),
        "the watch must end: {seen:?}"
    );
    let started = Instant::now();
    drop(w);
    assert!(started.elapsed() < Duration::from_secs(10));

    let root = parent.dir("Roms2");
    let w = watch(&root, os::BUFFER_BYTES);
    std::thread::sleep(Duration::from_millis(200));
    std::fs::rename(&root, parent.path().join("Renamed")).unwrap();
    std::fs::write(parent.path().join("Renamed/b.gba"), b"x").unwrap();
    let _ = w.until(Duration::from_secs(2), |_| false);
    let started = Instant::now();
    drop(w);
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "stopping never hangs"
    );
}

#[test]
fn a_quiet_watch_reports_nothing() {
    let dir = TempDir::new("rom-watch-quiet");
    dir.write("GBA/a.gba", b"x");
    std::thread::sleep(Duration::from_millis(300));
    let w = watch(dir.path(), os::BUFFER_BYTES);
    let seen = w.until(Duration::from_secs(3), |_| false);
    assert!(seen.is_empty(), "{seen:?}");
}

#[test]
fn classify_tells_folders_files_and_noise_apart() {
    let dir = TempDir::new("rom-watch-classify");
    dir.dir("PS2/New Game");
    dir.write("PC/Game/data.pak", b"x");
    dir.write("GBA/a.gba", b"x");
    let changes = classify(
        dir.path(),
        &[],
        vec![
            (os::Action::Added, r"PS2\New Game".into()),
            (os::Action::Modified, r"PS2".into()),
            (os::Action::Added, r"PC\Game\data.pak".into()),
            (os::Action::Modified, r"GBA\a.gba".into()),
            (os::Action::Added, r"GBA\a.srm".into()),
            (os::Action::Removed, r"GBA\gone.gba".into()),
            (os::Action::Removed, r"GBA\gone.sav".into()),
            (os::Action::RenamedFrom, r"Old Folder".into()),
        ],
    );
    let k = |rel: &str| normalize_path(&dir.path().join(rel).to_string_lossy()).unwrap();
    assert_eq!(
        changes,
        vec![
            Change::FolderAdded {
                key: k(r"PS2\New Game")
            },
            Change::Activity {
                key: k(r"PC\Game\data.pak")
            },
            Change::Added {
                key: k(r"GBA\a.gba"),
                path: dir.path().join(r"GBA\a.gba"),
            },
            Change::Removed {
                key: k(r"GBA\gone.gba")
            },
            Change::Removed {
                key: k("Old Folder")
            },
        ]
    );
}

// ---------------------------------------------------------------------------------------------
// Watch scans on a real folder and a library in memory.

struct Library {
    db: Db,
    dir: TempDir,
    root: LibraryRoot,
}

impl Library {
    fn new(name: &str) -> Self {
        let dir = TempDir::new(name);
        let root_path = dir.dir("Roms");
        let db = Db::memory().unwrap();
        let root = crate::roots::add(
            &db.lock(),
            "games",
            &root_path.to_string_lossy(),
            &RootGuard::default(),
        )
        .unwrap();
        Self { db, dir, root }
    }

    fn full_scan(&self) {
        local::scan_roots(
            &self.db,
            std::slice::from_ref(&self.root),
            false,
            &mut |_| {},
        )
        .unwrap();
    }

    fn watch_scan(&self, plan: &ScanPlan, current: bool) -> (local::ScanSummary, usize) {
        let known = local::installed_file_keys(&self.db.lock()).unwrap();
        let sample = sample_file;
        let holder = Holder::new(&known, plan, &sample, T.stable);
        let now = || current;
        let watch = WatchScan {
            hold: &holder,
            current: &now,
            settle: Duration::ZERO,
        };
        let summary =
            local::scan_root_watched(&self.db, &self.root, &RootGuard::default(), &watch).unwrap();
        (summary, holder.discovered().len())
    }

    fn games(&self) -> Vec<Game> {
        db::all_games(&self.db.lock()).unwrap()
    }

    fn installed(&self, title: &str) -> Option<bool> {
        self.games()
            .into_iter()
            .find(|g| g.title == title)
            .and_then(|g| g.routes[0].installed)
    }
}

fn open_writer(path: &Path, size: u64) -> std::fs::File {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .unwrap();
    file.set_len(size).unwrap();
    file
}

#[test]
fn a_watch_scan_never_adds_a_copy_in_progress() {
    let lib = Library::new("rom-watch-scan-copy");
    lib.dir.write("Roms/GBA/Known.gba", b"x");
    lib.full_scan();
    let copy = lib.dir.path().join("Roms/GBA/Copying.gba");
    let writer = open_writer(&copy, 1024 * 1024);
    set_old(&copy);
    let pc = lib.dir.path().join("Roms/PC/New Game/New Game.exe");
    let pc_writer = open_writer(&pc, 1024);
    let bin = lib.dir.path().join("Roms/PS1/Disc (Track 1).bin");
    let bin_writer = open_writer(&bin, 1024);
    lib.dir
        .write("Roms/PS1/Disc.cue", b"FILE \"Disc (Track 1).bin\" BINARY\n");
    set_old(&lib.dir.path().join("Roms/PS1/Disc.cue"));
    let (summary, discovered) = lib.watch_scan(&ScanPlan::default(), true);
    assert_eq!(summary.games.added, 0, "{summary:?}");
    assert!(discovered >= 3, "{discovered}");
    assert_eq!(lib.installed("Copying"), None);
    assert_eq!(lib.installed("Known"), Some(true));
    drop((writer, pc_writer, bin_writer));
    set_old(&copy);
    set_old(&pc);
    set_old(&bin);
    let (summary, discovered) = lib.watch_scan(&ScanPlan::default(), true);
    assert_eq!(discovered, 0);
    assert_eq!(summary.games.added, 3, "{summary:?}");
    assert_eq!(lib.installed("Copying"), Some(true));
    assert_eq!(lib.installed("New Game"), Some(true));
    assert_eq!(lib.installed("Disc"), Some(true));
}

#[test]
fn a_watch_scan_never_leaves_out_a_known_file() {
    let lib = Library::new("rom-watch-scan-known");
    lib.dir.write("Roms/GBA/Zelda.gba", b"x");
    lib.dir.write("Roms/PC/Celeste/Celeste.exe", b"x");
    lib.full_scan();
    let rom = lib.dir.path().join("Roms/GBA/Zelda.gba");
    let exe = lib.dir.path().join("Roms/PC/Celeste/Celeste.exe");
    let _rom_writer = open_writer(&rom, 2048);
    let _exe_writer = open_writer(&exe, 2048);
    let plan = ScanPlan {
        unfinished: [listed_key(&rom), listed_key(&exe)].into_iter().collect(),
        active: [listed_key(&rom)].into_iter().collect(),
        ..Default::default()
    };
    let (summary, _) = lib.watch_scan(&plan, true);
    assert_eq!(summary.games.removed_or_uninstalled, 0, "{summary:?}");
    assert_eq!(lib.installed("Zelda"), Some(true));
    assert_eq!(lib.installed("Celeste"), Some(true));
}

#[test]
fn a_watch_scan_that_saw_a_move_changes_nothing() {
    let lib = Library::new("rom-watch-scan-moved");
    lib.dir.write("Roms/GBA/Zelda.gba", b"x");
    lib.full_scan();
    std::fs::remove_file(lib.dir.path().join("Roms/GBA/Zelda.gba")).unwrap();
    let new = lib.dir.write("Roms/GBA/Link.gba", b"x");
    set_old(&new);
    let (summary, _) = lib.watch_scan(&ScanPlan::default(), false);
    assert!(summary.roots[0].discarded);
    assert_eq!(lib.installed("Zelda"), Some(true));
    assert_eq!(lib.installed("Link"), None);
}

#[test]
fn a_missing_or_renamed_watched_folder_marks_nothing_missing() {
    let lib = Library::new("rom-watch-scan-gone");
    lib.dir.write("Roms/GBA/Zelda.gba", b"x");
    lib.full_scan();
    std::fs::rename(lib.dir.path().join("Roms"), lib.dir.path().join("Moved")).unwrap();
    let (summary, _) = lib.watch_scan(&ScanPlan::default(), true);
    assert!(!summary.roots[0].ok);
    assert_eq!(lib.installed("Zelda"), Some(true));
    std::fs::create_dir_all(lib.dir.path().join("Roms")).unwrap();
    let (summary, _) = lib.watch_scan(&ScanPlan::default(), true);
    assert_eq!(summary.games.removed_or_uninstalled, 0);
    assert_eq!(
        lib.installed("Zelda"),
        Some(true),
        "an empty folder is treated as a fault"
    );
}

#[test]
fn a_watch_scan_of_a_folder_that_turned_unreadable_marks_nothing_missing() {
    let lib = Library::new("rom-watch-scan-unreadable");
    lib.dir.write("Roms/GBA/Zelda.gba", b"x");
    lib.dir.write("Roms/GBA/Link.gba", b"x");
    lib.full_scan();
    std::fs::remove_dir_all(lib.dir.path().join("Roms/GBA")).unwrap();
    std::fs::write(lib.dir.path().join("Roms/GBA"), b"not a folder any more").unwrap();
    let (summary, _) = lib.watch_scan(&ScanPlan::default(), true);
    assert_eq!(summary.games.removed_or_uninstalled, 0, "{summary:?}");
    assert_eq!(lib.installed("Zelda"), Some(true));
}

/// The real watcher, the state machine and real watch scans together, with shorter waits.
struct EndToEnd {
    lib: Library,
    folder: Folder,
    timing: Timing,
    rx: std_mpsc::Receiver<os::Batch>,
    _watch: os::DirWatch,
    removals: Arc<AtomicU64>,
    clock: Instant,
    scans: Vec<local::ScanSummary>,
}

impl EndToEnd {
    fn new(name: &str) -> Self {
        let lib = Library::new(name);
        lib.dir.write("Roms/GBA/Known.gba", b"x");
        lib.full_scan();
        let (tx, rx) = std_mpsc::channel();
        let watch = os::DirWatch::start(Path::new(&lib.root.path), os::BUFFER_BYTES, move |b| {
            let _ = tx.send(b);
        })
        .unwrap();
        let timing = Timing {
            add_quiet: 2_500,
            delete_quiet: 4_000,
            stable: 1_000,
            ..Timing::DEFAULT
        };
        Self {
            folder: Folder::new(timing),
            lib,
            timing,
            rx,
            _watch: watch,
            removals: Arc::new(AtomicU64::new(0)),
            clock: Instant::now(),
            scans: Vec::new(),
        }
    }

    fn now(&self) -> u64 {
        self.clock.elapsed().as_millis() as u64
    }

    fn run_for(&mut self, time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            let now = self.now();
            let wait = self
                .folder
                .deadline()
                .map_or(200, |d| d.saturating_sub(now).clamp(1, 200));
            if let Ok(batch) = self.rx.recv_timeout(Duration::from_millis(wait)) {
                let now = self.now();
                match batch {
                    os::Batch::Changes(list) => {
                        for change in classify(Path::new(&self.lib.root.path), &[], list) {
                            if change.removal() {
                                self.removals.fetch_add(1, Ordering::SeqCst);
                            }
                            self.folder.change(change, now);
                        }
                    }
                    os::Batch::Lost => self.folder.change(Change::Lost, now),
                    os::Batch::Failed(code) => panic!("watch failed: {code}"),
                }
            }
            loop {
                let now = self.now();
                match self.folder.next(now, false) {
                    Step::Sample(list) => {
                        let results = list
                            .into_iter()
                            .map(|(k, p)| (k, sample_file(&p)))
                            .collect();
                        self.folder.sampled(results, self.now());
                    }
                    Step::Scan => {
                        let plan = self.folder.scan_started(now);
                        let known = local::installed_file_keys(&self.lib.db.lock()).unwrap();
                        let start = self.removals.load(Ordering::SeqCst);
                        let removals = self.removals.clone();
                        let current = move || removals.load(Ordering::SeqCst) == start;
                        let sample = sample_file;
                        let holder = Holder::new(&known, &plan, &sample, self.timing.stable);
                        let watch = WatchScan {
                            hold: &holder,
                            current: &current,
                            settle: Duration::ZERO,
                        };
                        let summary = local::scan_root_watched(
                            &self.lib.db,
                            &self.lib.root,
                            &RootGuard::default(),
                            &watch,
                        )
                        .unwrap();
                        let discovered = holder.discovered();
                        let end = if summary.roots[0].discarded {
                            ScanEnd::Discarded
                        } else {
                            ScanEnd::Applied { discovered }
                        };
                        self.scans.push(summary);
                        self.folder.scan_finished(end, self.now());
                    }
                    _ => break,
                }
            }
        }
    }

    fn added(&self) -> usize {
        self.scans.iter().map(|s| s.games.added).sum()
    }
}

#[test]
fn end_to_end_one_copied_rom_gives_one_scan_and_one_game() {
    let mut e = EndToEnd::new("rom-watch-e2e-one");
    e.run_for(Duration::from_millis(500));
    std::fs::copy(
        e.lib.dir.path().join("Roms/GBA/Known.gba"),
        e.lib.dir.path().join("Roms/GBA/Copied.gba"),
    )
    .unwrap();
    let started = Instant::now();
    while e.scans.is_empty() && started.elapsed() < Duration::from_secs(60) {
        e.run_for(Duration::from_millis(500));
    }
    e.run_for(Duration::from_secs(4));
    assert_eq!(e.scans.len(), 1, "{:?}", e.scans);
    assert_eq!(e.added(), 1);
    assert_eq!(e.lib.installed("Copied"), Some(true));
    assert_eq!(e.folder.deadline(), None);
}

#[test]
fn end_to_end_a_copy_held_open_is_added_only_after_it_closes() {
    let mut e = EndToEnd::new("rom-watch-e2e-open");
    e.run_for(Duration::from_millis(500));
    let path = e.lib.dir.path().join("Roms/GBA/Big.gba");
    let writer = open_writer(&path, 8 * 1024 * 1024);
    e.run_for(Duration::from_secs(8));
    assert_eq!(e.added(), 0);
    assert_eq!(e.lib.installed("Big"), None);
    assert_eq!(e.folder.activity(), Activity::Copying);
    drop(writer);
    let started = Instant::now();
    while e.lib.installed("Big").is_none() && started.elapsed() < Duration::from_secs(60) {
        e.run_for(Duration::from_millis(500));
    }
    assert_eq!(e.lib.installed("Big"), Some(true));
    assert_eq!(e.added(), 1);
}

#[test]
fn end_to_end_five_hundred_roms_give_a_few_scans() {
    let mut e = EndToEnd::new("rom-watch-e2e-many");
    e.run_for(Duration::from_millis(500));
    let source = e.lib.dir.path().join("Roms/GBA/Known.gba");
    for i in 0..500 {
        std::fs::copy(
            &source,
            e.lib.dir.path().join(format!("Roms/GBA/Game {i:03}.gba")),
        )
        .unwrap();
        if i % 50 == 0 {
            e.run_for(Duration::from_millis(50));
        }
    }
    let started = Instant::now();
    while e.added() < 500 && started.elapsed() < Duration::from_secs(120) {
        e.run_for(Duration::from_millis(500));
    }
    assert_eq!(e.added(), 500);
    assert!(e.scans.len() <= 5, "{} scans", e.scans.len());
}

#[test]
fn end_to_end_a_deleted_rom_is_marked_missing_only_after_the_wait() {
    let mut e = EndToEnd::new("rom-watch-e2e-delete");
    e.lib.dir.write("Roms/GBA/Other.gba", b"x");
    e.lib.full_scan();
    e.run_for(Duration::from_millis(500));
    std::fs::remove_file(e.lib.dir.path().join("Roms/GBA/Other.gba")).unwrap();
    let removed = Instant::now();
    while e.lib.installed("Other") == Some(true) && removed.elapsed() < Duration::from_secs(60) {
        e.run_for(Duration::from_millis(200));
    }
    assert!(
        removed.elapsed() >= Duration::from_millis(e.timing.delete_quiet),
        "marked missing before the wait"
    );
    assert_eq!(
        e.lib.installed("Other"),
        None,
        "a plain game without your own data is removed"
    );
    assert_eq!(e.lib.installed("Known"), Some(true));
}

#[test]
fn settings_have_watching_on_by_default_and_accept_the_switch() {
    let db = Db::memory().unwrap();
    assert!(db::get_settings(&db.lock()).unwrap().watch_folders);
    let mut json = serde_json::to_value(crate::types::Settings::default()).unwrap();
    json.as_object_mut().unwrap().remove("watchFolders");
    let old: crate::types::Settings = serde_json::from_value(json).unwrap();
    assert!(
        old.watch_folders,
        "libraries from before this version start watching"
    );
    let patch =
        crate::validation::settings_patch(&serde_json::json!({ "watchFolders": false })).unwrap();
    let saved = db::put_settings(&db.lock(), patch).unwrap();
    assert!(!saved.watch_folders);
    assert!(
        crate::validation::settings_patch(&serde_json::json!({ "watchFolders": "yes" })).is_err()
    );
}

// ---------------------------------------------------------------------------------------------
// Review fixes.

#[test]
fn a_noisy_folder_is_scanned_less_and_less() {
    let mut folder = Folder::new(T);
    let mut now = 0;
    let mut scans = Vec::new();
    while now < 6 * 3_600_000 {
        folder.change(Change::Removed { key: key("cache") }, now);
        if folder.deadline().is_some_and(|d| d <= now) {
            if let Step::Scan = folder.next(now, false) {
                folder.scan_started(now);
                scans.push(now);
                folder.scan_finished(ScanEnd::Discarded, now + 1_000);
            }
        }
        now += 5_000;
    }
    assert!(
        !scans.is_empty(),
        "steady removals can't put a scan off for ever"
    );
    assert!(scans[0] <= T.max_removal_wait + 5_000, "{}", scans[0]);
    assert!(scans.len() <= 20, "{} scans in 6 hours", scans.len());
    let gaps: Vec<u64> = scans.windows(2).map(|w| w[1] - w[0]).collect();
    assert!(gaps.windows(2).all(|w| w[1] + 5_000 >= w[0]), "{gaps:?}");
    assert!(gaps.iter().all(|g| *g <= T.retry_max + 10_000), "{gaps:?}");
}

#[test]
fn an_applied_scan_resets_the_discard_wait() {
    let mut folder = Folder::new(T);
    folder.change(Change::Removed { key: key("a.gba") }, 0);
    for _ in 0..3 {
        let due = folder.deadline().unwrap();
        assert_eq!(folder.next(due, false), Step::Scan);
        folder.scan_started(due);
        folder.scan_finished(ScanEnd::Discarded, due);
    }
    let due = folder.deadline().unwrap();
    assert_eq!(folder.next(due, false), Step::Scan);
    folder.scan_started(due);
    folder.scan_finished(ScanEnd::Applied { discovered: vec![] }, due);
    assert_eq!(folder.deadline(), None);
    folder.change(Change::Removed { key: key("b.gba") }, due);
    assert_eq!(folder.deadline(), Some(due + T.delete_quiet));
}

#[test]
fn removals_of_other_files_and_nested_folders_are_ignored() {
    let root = Path::new(r"C:\Games");
    let skip = vec![r"c:\games\emulators".to_string()];
    let changes = classify(
        root,
        &skip,
        vec![
            (os::Action::Removed, r"PC\Game\shader.cache".into()),
            (os::Action::Removed, r"PC\Game\data.pak".into()),
            (os::Action::Removed, r"GBA\Zelda.srm".into()),
            (
                os::Action::Removed,
                r"Emulators\RetroArch\roms\x.gba".into(),
            ),
            (os::Action::Added, r"Emulators\RetroArch\new.gba".into()),
            (os::Action::Removed, r"PS2\Okami".into()),
            (os::Action::RenamedFrom, r"PC\Game v1.2".into()),
            (os::Action::Removed, r"GBA\Gone.gba".into()),
        ],
    );
    let removed: Vec<String> = changes
        .iter()
        .map(|c| match c {
            Change::Removed { key } => key.clone(),
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    assert_eq!(
        removed,
        [
            r"c:\games\ps2\okami",
            r"c:\games\pc\game v1.2",
            r"c:\games\gba\gone.gba"
        ]
    );
}

fn test_root(id: &str, path: &str, scanned: bool) -> LibraryRoot {
    LibraryRoot {
        id: id.into(),
        kind: "games".into(),
        path: path.into(),
        enabled: true,
        added_at: 0,
        last_scan_at: scanned.then_some(1),
        last_result: None,
        online: true,
        launcher_id: None,
    }
}

#[test]
fn nested_library_folders_are_left_out_of_a_watch() {
    let games = test_root("g", r"D:\Games", true);
    let emulators = LibraryRoot {
        kind: "emulators".into(),
        ..test_root("e", r"D:\Games\Emulators", true)
    };
    let other = test_root("o", r"D:\Other", true);
    let same = test_root("s", r"D:\Games", true);
    let all = vec![games.clone(), emulators, other, same];
    assert_eq!(nested_roots(&all, &games), [r"d:\games\emulators"]);
}

const D_BIT: u32 = 1 << 3;

fn plan(
    root: &LibraryRoot,
    current: &Mode,
    letters: u32,
    kind: os::DriveKind,
    dir: bool,
) -> (Mode, usize, usize) {
    let kinds = std::cell::Cell::new(0);
    let dirs = std::cell::Cell::new(0);
    let mode = plan_mode(
        root,
        current,
        letters,
        &mut |_| {
            kinds.set(kinds.get() + 1);
            kind
        },
        &|| {
            dirs.set(dirs.get() + 1);
            dir
        },
    );
    (mode, kinds.get(), dirs.get())
}

#[test]
fn a_watched_or_removable_folder_is_judged_by_its_drive_letter_only() {
    let root = test_root("g", r"D:\Games", true);
    use os::DriveKind::*;
    assert_eq!(
        plan(&root, &Mode::Live, D_BIT, Fixed, true),
        (Mode::Live, 0, 0)
    );
    assert_eq!(
        plan(&root, &Mode::Removable, D_BIT, Removable, false),
        (Mode::Removable, 0, 0),
        "a sleeping USB disk is never touched by a sync"
    );
    assert_eq!(
        plan(&root, &Mode::Off(Off::Missing), D_BIT, Removable, false),
        (Mode::Removable, 1, 0)
    );
    assert_eq!(
        plan(&root, &Mode::Removable, 0, Removable, true),
        (Mode::Off(Off::Missing), 0, 0),
        "unplugged"
    );
    assert_eq!(
        plan(&root, &Mode::Live, 0, Fixed, true),
        (Mode::Off(Off::Missing), 0, 0)
    );
    assert_eq!(
        plan(&root, &Mode::Off(Off::Missing), D_BIT, Fixed, true),
        (Mode::Live, 1, 1)
    );
    assert_eq!(
        plan(&root, &Mode::Off(Off::Missing), D_BIT, Fixed, false),
        (Mode::Off(Off::Missing), 1, 1)
    );
    assert_eq!(
        plan(&root, &Mode::Off(Off::Missing), D_BIT, Network, true).0,
        Mode::Off(Off::Network)
    );
    let off = LibraryRoot {
        enabled: false,
        ..root.clone()
    };
    assert_eq!(
        plan(&off, &Mode::Live, D_BIT, Fixed, true),
        (Mode::Off(Off::Disabled), 0, 0)
    );
    let new = test_root("n", r"D:\New", false);
    assert_eq!(
        plan(&new, &Mode::Off(Off::Missing), D_BIT, Fixed, true),
        (Mode::Off(Off::NeverScanned), 0, 0)
    );
    let unc = test_root("u", r"\\server\share\Games", true);
    assert_eq!(
        plan(&unc, &Mode::Off(Off::Missing), D_BIT, Fixed, true).0,
        Mode::Off(Off::Unsupported)
    );
}

#[test]
fn catch_up_scans_come_at_start_and_on_reconnect_only() {
    let missing = Mode::Off(Off::Missing);
    assert_eq!(
        catch_up_delay(true, true, &missing, &Mode::Live),
        Some(T.start_delay)
    );
    assert_eq!(
        catch_up_delay(true, false, &missing, &Mode::Removable),
        Some(T.start_delay)
    );
    assert_eq!(
        catch_up_delay(false, false, &missing, &Mode::Removable),
        Some(T.reconnect_delay)
    );
    assert_eq!(
        catch_up_delay(false, false, &Mode::Off(Off::Failed(5)), &Mode::Live),
        Some(T.reconnect_delay)
    );
    assert_eq!(
        catch_up_delay(false, false, &Mode::Off(Off::NeverScanned), &Mode::Live),
        None,
        "its first scan just ran"
    );
    assert_eq!(catch_up_delay(false, false, &Mode::Live, &Mode::Live), None);
    assert_eq!(catch_up_delay(true, true, &missing, &missing), None);
}

#[test]
fn a_running_scan_holds_back_deadlines_that_are_due() {
    assert_eq!(wake_at([100, 500].into_iter(), false, 200), Some(100));
    assert_eq!(wake_at([100, 500].into_iter(), true, 200), Some(500));
    assert_eq!(
        wake_at([100].into_iter(), true, 200),
        None,
        "no wake-up loop while a scan runs"
    );
    assert_eq!(wake_at(std::iter::empty(), false, 0), None);
}

#[test]
fn parts_of_a_set_are_recognised() {
    for name in [
        "Game (Track 1).bin",
        "Game (Disc 2).chd",
        "Game (Disk 1 of 2).iso",
        "Game CD1.iso",
        "game_disc_2.cue",
        "Game.img",
        "Game.sub",
    ] {
        assert!(part_of_a_set(name), "{name}");
    }
    for name in [
        "Zelda.gba",
        "Okami.iso",
        "Discworld.iso",
        "Tracker.nds",
        "ABCD3.iso",
    ] {
        assert!(!part_of_a_set(name), "{name}");
    }
}

#[test]
fn saves_and_other_files_are_never_opened_by_a_watch_scan() {
    let known = HashSet::new();
    let plan = ScanPlan::default();
    let calls = std::cell::Cell::new(0);
    let sample = |_: &Path| {
        calls.set(calls.get() + 1);
        None
    };
    let holder = Holder::new(&known, &plan, &sample, T.stable);
    for name in [
        "Zelda.srm",
        "Zelda.sav",
        "notes.txt",
        "cover.png",
        "Zelda.state1",
    ] {
        assert!(
            !holder.file(&Path::new(r"D:\Roms\GBA").join(name)),
            "{name}"
        );
    }
    assert_eq!(calls.get(), 0);
    assert!(holder.discovered().is_empty());
}

#[test]
fn a_save_file_written_again_and_again_causes_no_scan() {
    let mut e = EndToEnd::new("rom-watch-e2e-saves");
    e.run_for(Duration::from_millis(500));
    let save = e.lib.dir.path().join("Roms/GBA/Known.srm");
    let started = Instant::now();
    let mut n = 0u32;
    while started.elapsed() < Duration::from_secs(8) {
        std::fs::write(&save, n.to_le_bytes()).unwrap();
        n += 1;
        e.run_for(Duration::from_millis(100));
    }
    e.run_for(Duration::from_secs(4));
    assert!(e.scans.is_empty(), "{} scans", e.scans.len());
    assert_eq!(e.folder.deadline(), None);
}

impl Library {
    fn ps1_games(&self) -> Vec<Game> {
        self.games()
            .into_iter()
            .filter(|g| g.title != "Known")
            .collect()
    }
}

#[test]
fn a_half_copied_cue_set_is_added_once_whole_when_the_cue_comes_last() {
    let lib = Library::new("rom-watch-set-cue-last");
    lib.dir.write("Roms/GBA/Known.gba", b"x");
    lib.full_scan();
    let track = lib.dir.write("Roms/PS1/Disc (Track 1).bin", b"track");
    set_old(&track);
    let cue = lib.dir.path().join("Roms/PS1/Disc.cue");
    let writer = open_writer(&cue, 64);
    let (summary, _) = lib.watch_scan(&ScanPlan::default(), true);
    assert_eq!(summary.games.added, 0, "{summary:?}");
    assert!(lib.ps1_games().is_empty());
    drop(writer);
    std::fs::write(&cue, b"FILE \"Disc (Track 1).bin\" BINARY\n").unwrap();
    set_old(&cue);
    lib.watch_scan(&ScanPlan::default(), true);
    let games = lib.ps1_games();
    assert_eq!(
        games.len(),
        1,
        "{:?}",
        games.iter().map(|g| &g.title).collect::<Vec<_>>()
    );
    assert_eq!(games[0].title, "Disc");
}

#[test]
fn a_half_copied_cue_set_is_added_once_whole_when_the_cue_comes_first() {
    let lib = Library::new("rom-watch-set-cue-first");
    lib.dir.write("Roms/GBA/Known.gba", b"x");
    lib.full_scan();
    let cue = lib.dir.write(
        "Roms/PS1/Disc.cue",
        b"FILE \"Disc (Track 1).bin\" BINARY\nFILE \"Disc (Track 2).bin\" BINARY\n",
    );
    set_old(&cue);
    let one = lib.dir.write("Roms/PS1/Disc (Track 1).bin", b"one");
    set_old(&one);
    let two = lib.dir.path().join("Roms/PS1/Disc (Track 2).bin");
    let writer = open_writer(&two, 1024);
    let (summary, _) = lib.watch_scan(&ScanPlan::default(), true);
    assert_eq!(summary.games.added, 0, "{summary:?}");
    assert!(lib.ps1_games().is_empty());
    drop(writer);
    set_old(&two);
    lib.watch_scan(&ScanPlan::default(), true);
    let games = lib.ps1_games();
    assert_eq!(
        games.len(),
        1,
        "{:?}",
        games.iter().map(|g| &g.title).collect::<Vec<_>>()
    );
    assert_eq!(games[0].title, "Disc");
}

#[test]
fn a_track_copied_just_before_its_cue_waits_for_it() {
    let lib = Library::new("rom-watch-set-track-first");
    lib.dir.write("Roms/GBA/Known.gba", b"x");
    lib.full_scan();
    let track = lib.dir.write("Roms/PS1/Disc (Track 1).bin", b"track");
    set_old(&track);
    let plan = ScanPlan {
        finished: [listed_key(&track)].into_iter().collect(),
        active: [listed_key(&track)].into_iter().collect(),
        ..Default::default()
    };
    let (summary, discovered) = lib.watch_scan(&plan, true);
    assert_eq!(summary.games.added, 0, "{summary:?}");
    assert_eq!(discovered, 1, "checked again later");
    let cue = lib
        .dir
        .write("Roms/PS1/Disc.cue", b"FILE \"Disc (Track 1).bin\" BINARY\n");
    set_old(&cue);
    lib.watch_scan(&ScanPlan::default(), true);
    let games = lib.ps1_games();
    assert_eq!(
        games.len(),
        1,
        "{:?}",
        games.iter().map(|g| &g.title).collect::<Vec<_>>()
    );
    assert_eq!(games[0].title, "Disc");
}

#[test]
fn a_track_whose_cue_comes_much_later_still_ends_as_one_game() {
    let lib = Library::new("rom-watch-set-cue-late");
    lib.dir.write("Roms/GBA/Known.gba", b"x");
    lib.full_scan();
    let track = lib.dir.write("Roms/PS1/Disc (Track 1).bin", b"track");
    set_old(&track);
    lib.watch_scan(&ScanPlan::default(), true);
    assert_eq!(lib.ps1_games().len(), 1);
    let cue = lib
        .dir
        .write("Roms/PS1/Disc.cue", b"FILE \"Disc (Track 1).bin\" BINARY\n");
    set_old(&cue);
    lib.watch_scan(&ScanPlan::default(), true);
    let games = lib.ps1_games();
    assert_eq!(
        games.len(),
        1,
        "{:?}",
        games.iter().map(|g| &g.title).collect::<Vec<_>>()
    );
}

#[test]
fn a_watch_scan_keeps_the_last_manual_result() {
    let lib = Library::new("rom-watch-keeps-result");
    lib.dir.write("Roms/GBA/Known.gba", b"x");
    lib.full_scan();
    let before = crate::roots::list(&lib.db.lock()).unwrap()[0].clone();
    assert!(
        before.last_scan_at.is_some(),
        "a manual scan marks the folder as scanned"
    );
    let new = lib.dir.write("Roms/GBA/New.gba", b"x");
    set_old(&new);
    let (summary, _) = lib.watch_scan(&ScanPlan::default(), true);
    assert_eq!(summary.games.added, 1);
    let after = crate::roots::list(&lib.db.lock()).unwrap()[0].clone();
    assert_eq!(after.last_scan_at, before.last_scan_at);
    assert_eq!(after.last_result, before.last_result);
}

#[test]
fn a_real_move_during_a_watch_scan_throws_the_scan_away() {
    let lib = Library::new("rom-watch-real-move");
    lib.dir.write("Roms/GBA/Known.gba", b"x");
    lib.dir.write("Roms/GBA/Zelda.gba", b"x");
    lib.full_scan();
    let removals = Arc::new(AtomicU64::new(0));
    let root = crate::platform::long_path(Path::new(&lib.root.path));
    let sink = watch_sink(root.clone(), Vec::new(), removals.clone(), |_| {});
    let _watch = os::DirWatch::start(&root, os::BUFFER_BYTES, sink).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let start = removals.load(Ordering::SeqCst);
    lib.dir.dir("Roms/GBA/Moved");
    std::fs::rename(
        lib.dir.path().join("Roms/GBA/Zelda.gba"),
        lib.dir.path().join("Roms/GBA/Moved/Zelda.gba"),
    )
    .unwrap();
    let waited = Instant::now();
    while removals.load(Ordering::SeqCst) == start && waited.elapsed() < LIMIT {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_ne!(
        removals.load(Ordering::SeqCst),
        start,
        "the move raised the counter"
    );
    let known = local::installed_file_keys(&lib.db.lock()).unwrap();
    let plan = ScanPlan::default();
    let sample = sample_file;
    let holder = Holder::new(&known, &plan, &sample, T.stable);
    let current = || removals.load(Ordering::SeqCst) == start;
    let watch = WatchScan {
        hold: &holder,
        current: &current,
        settle: Duration::ZERO,
    };
    let summary =
        local::scan_root_watched(&lib.db, &lib.root, &RootGuard::default(), &watch).unwrap();
    assert!(summary.roots[0].discarded);
    assert_eq!(lib.installed("Zelda"), Some(true));
    assert_eq!(lib.games().len(), 2, "nothing was added or removed");
}
