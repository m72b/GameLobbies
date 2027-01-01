// Automatic watching of game folders. Windows reports a change (`os`), a per-folder state machine
// (`Folder`, no clocks or files: times are passed in) decides when to run the existing quick scan
// for that one folder, and `scan::scan_local_watch` runs it. The watcher never edits the library
// itself, so every rule of the normal scan still applies.
// Rules to keep:
// - A file that may still be copying is never added: a new file counts as finished only when no
//   program has it open for writing and its size and time have not changed for `stable`. Until
//   then the scan leaves it out (`Holder`), and it is checked again later. Anything already
//   installed in the library is never left out, so it can't look missing.
// - Removals wait `delete_quiet`; lost events and watcher errors lead to a catch-up scan after the
//   same wait. A scan that sees a removal or move while it reads the folder is thrown away.
// - Nothing is scanned while a tracked game runs. With nothing changing there is no timer and no
//   disk access; drives are checked by letter, and removable drives are only scanned at start and
//   when they come back, never watched live (an open handle would stop them being ejected).
// - Emulator folders and folders never scanned by hand are not watched.

mod os;

use crate::catalog;
use crate::localscan::{key_of, listed_key, Hold};
use crate::roots::LibraryRoot;
use crate::state::AppState;
use crate::tracker::{is_within, normalize_path};
use serde::Serialize;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::mpsc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    pub add_quiet: u64,
    pub delete_quiet: u64,
    pub stable: i64,
    pub max_wait: u64,
    pub max_removal_wait: u64,
    pub start_delay: u64,
    pub reconnect_delay: u64,
    pub game_recheck: u64,
    pub recheck_first: u64,
    pub recheck_max: u64,
    pub give_up: u64,
    pub retry_first: u64,
    pub retry_max: u64,
}

impl Timing {
    pub const DEFAULT: Timing = Timing {
        add_quiet: 10_000,
        delete_quiet: 60_000,
        stable: 5_000,
        max_wait: 180_000,
        max_removal_wait: 600_000,
        start_delay: 30_000,
        reconnect_delay: 10_000,
        game_recheck: 30_000,
        recheck_first: 15_000,
        recheck_max: 300_000,
        give_up: 3_600_000,
        retry_first: 60_000,
        retry_max: 1_800_000,
    };
}

impl Default for Timing {
    fn default() -> Self {
        Self::DEFAULT
    }
}

pub const MAX_CANDIDATES: usize = 10_000;
pub const MAX_ACTIVE: usize = 10_000;

const PARTIAL_EXTENSIONS: &[&str] = &[
    ".tmp",
    ".temp",
    ".part",
    ".partial",
    ".crdownload",
    ".download",
    ".opdownload",
    ".filepart",
    ".aria2",
    ".!qb",
    ".!ut",
    ".swp",
];

const COMPANION_EXTENSIONS: &[&str] = &[".bin", ".img", ".sub", ".mdf", ".iso"];

fn game_extensions() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| {
        let mut set: HashSet<&'static str> = [".exe", ".lnk", ".url"].into_iter().collect();
        set.extend(COMPANION_EXTENSIONS.iter().copied());
        set.extend(catalog::INDEX_FORMATS.iter().copied());
        for system in catalog::SYSTEMS {
            set.extend(system.extensions.iter().copied());
        }
        set
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relevance {
    Ignore,
    File,
    Folder,
    Activity,
    Unknown,
}

/// What a change to `rel` (a path inside a watched folder) means. `is_dir` is `None` when the path
/// can no longer be looked at. Saves, logs, artwork and partial downloads are ignored; other file
/// types the scanner doesn't know only count as activity (a copy still going on).
pub fn relevance(rel: &str, is_dir: Option<bool>) -> Relevance {
    let parts: Vec<&str> = rel.split(['\\', '/']).filter(|p| !p.is_empty()).collect();
    let Some(name) = parts.last() else {
        return Relevance::Ignore;
    };
    let hidden = parts.iter().any(|p| {
        let lower = p.to_lowercase();
        p.starts_with('.') || lower == "$recycle.bin" || lower == "system volume information"
    });
    let lower = name.to_lowercase();
    if hidden || lower.starts_with("~$") || catalog::SKIPPED_FILE_NAMES.contains(&lower.as_str()) {
        return Relevance::Ignore;
    }
    if is_dir == Some(true) {
        return Relevance::Folder;
    }
    let ext = catalog::extension_of(name).unwrap_or_default();
    if game_extensions().contains(ext.as_str()) {
        return Relevance::File;
    }
    if PARTIAL_EXTENSIONS.contains(&ext.as_str())
        || catalog::IGNORED_EXTENSIONS.contains(&ext.as_str())
    {
        return Relevance::Ignore;
    }
    match is_dir {
        Some(_) => Relevance::Activity,
        None => Relevance::Unknown,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sample {
    pub size: u64,
    pub modified: i64,
    pub writing: bool,
    pub taken: i64,
}

/// A new file is finished when nobody has it open for writing and neither its size nor its time
/// changed for `stable` ms: judged from its modified time, or from an earlier sample.
pub fn finished(prev: Option<&Sample>, now: &Sample, stable: i64) -> bool {
    if now.writing {
        return false;
    }
    let by_time = now.taken - now.modified;
    let quiet = match prev {
        Some(p) if (p.size, p.modified) == (now.size, now.modified) => {
            by_time.max(now.taken - p.taken)
        }
        Some(p) => by_time.min(now.taken - p.taken),
        None => by_time,
    };
    quiet >= stable
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Added { key: String, path: PathBuf },
    FolderAdded { key: String },
    Activity { key: String },
    Removed { key: String },
    Lost,
    CatchUp { delay: u64 },
}

impl Change {
    pub fn removal(&self) -> bool {
        matches!(self, Change::Removed { .. } | Change::Lost)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Idle,
    Sample(Vec<(String, PathBuf)>),
    WaitForGame,
    Scan,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanPlan {
    pub unfinished: BTreeSet<String>,
    pub finished: BTreeSet<String>,
    pub active: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScanEnd {
    Applied {
        discovered: Vec<(String, PathBuf, Sample)>,
    },
    Discarded,
    Deferred,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activity {
    Idle,
    Copying,
    WaitingForGame,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Pending {
    adds: Option<(u64, u64)>,
    folder_added: bool,
    removed: Option<(u64, u64)>,
    catch_up_at: Option<u64>,
}

impl Pending {
    fn merge(&mut self, old: Pending) {
        self.adds = match (self.adds, old.adds) {
            (Some((a, b)), Some((c, d))) => Some((a.min(c), b.max(d))),
            (a, b) => a.or(b),
        };
        self.folder_added |= old.folder_added;
        self.removed = match (self.removed, old.removed) {
            (Some((a, b)), Some((c, d))) => Some((a.min(c), b.max(d))),
            (a, b) => a.or(b),
        };
        self.catch_up_at = match (self.catch_up_at, old.catch_up_at) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
    }
}

#[derive(Debug, Clone)]
struct Candidate {
    path: PathBuf,
    sample: Option<Sample>,
    finished: bool,
    changed_at: u64,
    since: u64,
    gave_up: bool,
}

#[derive(Debug, Clone)]
struct InScan {
    pending: Pending,
    finished: BTreeSet<String>,
    started: u64,
}

/// One watched folder's timing decisions. Call `change` for what Windows reported, `next` when
/// `deadline` has passed (or after a change), and report samples and scan results back.
#[derive(Debug, Clone, Default)]
pub struct Folder {
    timing: Timing,
    pending: Pending,
    candidates: BTreeMap<String, Candidate>,
    active: BTreeMap<String, u64>,
    sampled: bool,
    recheck_at: Option<u64>,
    recheck_step: u32,
    game_wait: Option<u64>,
    scanning: Option<InScan>,
    retry_step: u32,
    discards: u32,
}

fn backoff(first: u64, step: u32, max: u64) -> u64 {
    first.saturating_mul(1u64 << step.min(20)).min(max)
}

impl Folder {
    pub fn new(timing: Timing) -> Self {
        Self {
            timing,
            ..Default::default()
        }
    }

    fn note_removal(&mut self, now: u64) {
        self.pending.removed = Some(match self.pending.removed {
            Some((first, _)) => (first, now),
            None => (now, now),
        });
    }

    fn note_add(&mut self, key: String, now: u64) {
        self.pending.adds = Some(match self.pending.adds {
            Some((first, _)) => (first, now),
            None => (now, now),
        });
        if self.active.len() >= MAX_ACTIVE && !self.active.contains_key(&key) {
            let oldest = self
                .active
                .iter()
                .min_by_key(|(_, t)| **t)
                .map(|(k, _)| k.clone());
            if let Some(oldest) = oldest {
                self.active.remove(&oldest);
            }
        }
        self.active.insert(key, now);
    }

    pub fn change(&mut self, change: Change, now: u64) {
        self.sampled = false;
        match change {
            Change::Added { key, path } => {
                self.note_add(key.clone(), now);
                self.recheck_step = 0;
                if let Some(c) = self.candidates.get_mut(&key) {
                    c.sample = None;
                    c.finished = false;
                    c.gave_up = false;
                    c.changed_at = now;
                } else if self.candidates.len() < MAX_CANDIDATES {
                    self.candidates.insert(
                        key,
                        Candidate {
                            path,
                            sample: None,
                            finished: false,
                            changed_at: now,
                            since: now,
                            gave_up: false,
                        },
                    );
                } else {
                    self.pending.folder_added = true;
                }
            }
            Change::FolderAdded { key } => {
                self.note_add(key, now);
                self.pending.folder_added = true;
            }
            Change::Activity { key } => self.note_add(key, now),
            Change::Removed { key } => {
                self.note_removal(now);
                self.candidates.retain(|k, _| !is_within(&key, k));
            }
            Change::Lost => {
                self.note_removal(now);
                self.pending.catch_up_at = Some(now);
            }
            Change::CatchUp { delay } => {
                let at = now + delay;
                self.pending.catch_up_at = Some(self.pending.catch_up_at.map_or(at, |c| c.min(at)));
            }
        }
    }

    fn due(&self) -> Option<u64> {
        let t = &self.timing;
        let p = &self.pending;
        let mut due: Option<u64> = None;
        let mut later = |at: u64| due = Some(due.map_or(at, |d| d.max(at)));
        if let Some((first, last)) = p.adds {
            later((last + t.add_quiet).min(first + t.max_wait));
        }
        if let Some((first, last)) = p.removed {
            later((last + t.delete_quiet).min(first + t.max_removal_wait));
        }
        if let Some(catch_up) = p.catch_up_at {
            later(catch_up);
        }
        let due = due.or(self.recheck_at)?;
        Some(self.game_wait.map_or(due, |g| due.max(g)))
    }

    /// When `next` has something to do; `None` means nothing is pending (no timer is needed).
    pub fn deadline(&self) -> Option<u64> {
        if self.scanning.is_some() {
            return None;
        }
        self.due()
    }

    pub fn next(&mut self, now: u64, game_running: bool) -> Step {
        if self.scanning.is_some() {
            return Step::Idle;
        }
        match self.due() {
            Some(due) if due <= now => {}
            _ => return Step::Idle,
        }
        if game_running {
            self.game_wait = Some(now + self.timing.game_recheck);
            return Step::WaitForGame;
        }
        self.game_wait = None;
        if !self.sampled {
            let due: Vec<(String, PathBuf)> = self
                .candidates
                .iter()
                .filter(|(_, c)| !c.gave_up)
                .map(|(k, c)| (k.clone(), c.path.clone()))
                .collect();
            if !due.is_empty() {
                return Step::Sample(due);
            }
            self.sampled = true;
        }
        let p = &self.pending;
        let worth = p.removed.is_some()
            || p.catch_up_at.is_some()
            || p.folder_added
            || self.candidates.values().any(|c| c.finished);
        if worth {
            return Step::Scan;
        }
        self.pending.adds = None;
        self.sampled = false;
        self.schedule_recheck(now);
        Step::Idle
    }

    fn schedule_recheck(&mut self, now: u64) {
        if !self.candidates.values().any(|c| !c.finished && !c.gave_up) {
            self.recheck_at = None;
            self.recheck_step = 0;
            return;
        }
        let t = &self.timing;
        self.recheck_at = Some(now + backoff(t.recheck_first, self.recheck_step, t.recheck_max));
        self.recheck_step += 1;
    }

    pub fn sampled(&mut self, results: Vec<(String, Option<Sample>)>, now: u64) {
        for (key, sample) in results {
            let Some(sample) = sample else {
                self.candidates.remove(&key);
                continue;
            };
            if let Some(c) = self.candidates.get_mut(&key) {
                c.finished = finished(c.sample.as_ref(), &sample, self.timing.stable);
                c.sample = Some(sample);
                if !c.finished && now.saturating_sub(c.since) >= self.timing.give_up {
                    c.gave_up = true;
                }
            }
        }
        self.sampled = true;
    }

    pub fn scan_started(&mut self, now: u64) -> ScanPlan {
        let pending = std::mem::take(&mut self.pending);
        let hot_after = now.saturating_sub(self.timing.add_quiet);
        self.active.retain(|_, at| *at >= hot_after);
        let finished: BTreeSet<String> = self
            .candidates
            .iter()
            .filter(|(_, c)| c.finished)
            .map(|(k, _)| k.clone())
            .collect();
        let plan = ScanPlan {
            unfinished: self
                .candidates
                .iter()
                .filter(|(_, c)| !c.finished)
                .map(|(k, _)| k.clone())
                .collect(),
            finished: finished.clone(),
            active: self.active.keys().cloned().collect(),
        };
        self.scanning = Some(InScan {
            pending,
            finished,
            started: now,
        });
        self.recheck_at = None;
        self.sampled = false;
        self.game_wait = None;
        plan
    }

    pub fn scan_finished(&mut self, end: ScanEnd, now: u64) {
        let Some(scan) = self.scanning.take() else {
            return;
        };
        match end {
            ScanEnd::Applied { discovered } => {
                self.candidates
                    .retain(|k, c| !scan.finished.contains(k) || c.changed_at > scan.started);
                for (key, path, sample) in discovered {
                    if self.candidates.len() >= MAX_CANDIDATES {
                        break;
                    }
                    self.candidates.entry(key).or_insert(Candidate {
                        path,
                        sample: Some(sample),
                        finished: false,
                        changed_at: now,
                        since: now,
                        gave_up: false,
                    });
                }
                self.retry_step = 0;
                self.discards = 0;
            }
            ScanEnd::Discarded => {
                self.pending.merge(scan.pending);
                let t = &self.timing;
                let again = now + backoff(t.delete_quiet, self.discards, t.retry_max);
                self.pending.catch_up_at = Some(again);
                self.discards += 1;
            }
            ScanEnd::Deferred => {
                self.pending.merge(scan.pending);
                self.game_wait = Some(now + self.timing.game_recheck);
            }
            ScanEnd::Failed => {
                self.pending.merge(scan.pending);
                let t = &self.timing;
                let retry = now + backoff(t.retry_first, self.retry_step, t.retry_max);
                self.pending.catch_up_at = Some(retry);
                self.retry_step += 1;
            }
        }
        self.schedule_recheck(now);
    }

    pub fn activity(&self) -> Activity {
        if self.game_wait.is_some() {
            Activity::WaitingForGame
        } else if self.pending.adds.is_some()
            || self.pending.folder_added
            || self.candidates.values().any(|c| !c.finished && !c.gave_up)
        {
            Activity::Copying
        } else {
            Activity::Idle
        }
    }
}

/// Decides, during a watch scan, which new files and game folders to leave out for now. Files it
/// samples and finds unfinished are collected in `discovered`, to be checked again later.
pub struct Holder<'a> {
    known: BTreeSet<String>,
    plan: &'a ScanPlan,
    sample: &'a dyn Fn(&Path) -> Option<Sample>,
    stable: i64,
    discovered: RefCell<Vec<(String, PathBuf, Sample)>>,
}

impl<'a> Holder<'a> {
    pub fn new(
        known: &'a HashSet<String>,
        plan: &'a ScanPlan,
        sample: &'a dyn Fn(&Path) -> Option<Sample>,
        stable: i64,
    ) -> Self {
        Self {
            known: known.iter().cloned().collect(),
            plan,
            sample,
            stable,
            discovered: RefCell::new(Vec::new()),
        }
    }

    pub fn discovered(self) -> Vec<(String, PathBuf, Sample)> {
        self.discovered.into_inner()
    }

    fn known(&self, key: &str, path: &Path) -> bool {
        self.known.contains(key) || self.known.contains(&key_of(path))
    }

    fn holds_known(&self, folder: &str) -> bool {
        let start = format!("{folder}\\");
        let end = format!("{folder}]");
        self.known.range(start..end).next().is_some()
    }

    fn busy_within(&self, folder: &str) -> bool {
        self.busy_besides(folder, "")
    }

    fn busy_besides(&self, folder: &str, own: &str) -> bool {
        self.plan
            .unfinished
            .iter()
            .chain(self.plan.active.iter())
            .chain(self.discovered.borrow().iter().map(|(k, _, _)| k))
            .any(|k| k != own && is_within(folder, k))
    }

    fn part_in_busy_folder(&self, key: &str, path: &Path) -> bool {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy())
            .unwrap_or_default();
        let parent = path.parent().map(listed_key).unwrap_or_default();
        part_of_a_set(&name)
            && (self.plan.active.contains(key)
                || !parent.is_empty() && self.busy_besides(&parent, key))
    }

    /// Holds a file back and remembers it, so it is checked again and added later.
    fn hold_for_later(&self, key: String, path: &Path) -> bool {
        if let Some(s) = (self.sample)(path) {
            self.discovered
                .borrow_mut()
                .push((key, path.to_path_buf(), s));
        }
        true
    }
}

/// A file that is usually one part of a bigger game: a track or image listed by a .cue, .ccd or
/// .mds, or a numbered disc listed by an .m3u.
pub fn part_of_a_set(name: &str) -> bool {
    let lower = name.to_lowercase();
    let ext = catalog::extension_of(&lower).unwrap_or_default();
    if SET_PART_EXTENSIONS.contains(&ext.as_str()) {
        return true;
    }
    let stem = &lower[..lower.len() - ext.len()];
    ["track", "disc", "disk", "cd"].iter().any(|word| {
        stem.match_indices(word).any(|(at, _)| {
            let before = stem[..at].chars().next_back();
            let after = stem[at + word.len()..].trim_start_matches([' ', '_', '-', '.']);
            !before.is_some_and(|c| c.is_alphanumeric())
                && after.chars().next().is_some_and(|c| c.is_ascii_digit())
        })
    })
}

const SET_PART_EXTENSIONS: &[&str] = &[".bin", ".img", ".sub", ".mdf"];

impl Hold for Holder<'_> {
    fn file(&self, path: &Path) -> bool {
        let key = listed_key(path);
        if self.known(&key, path) {
            return false;
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy())
            .unwrap_or_default();
        if relevance(&name, Some(false)) != Relevance::File {
            return false;
        }
        if self.plan.unfinished.contains(&key) {
            return true;
        }
        if self.part_in_busy_folder(&key, path) {
            return self.hold_for_later(key, path);
        }
        if self.plan.finished.contains(&key) {
            return false;
        }
        if self.plan.active.contains(&key) {
            return true;
        }
        match (self.sample)(path) {
            Some(s) if finished(None, &s, self.stable) => false,
            Some(s) => {
                self.discovered
                    .borrow_mut()
                    .push((key, path.to_path_buf(), s));
                true
            }
            None => true,
        }
    }

    fn folder(&self, folder: &Path, main: Option<&Path>) -> bool {
        let key = listed_key(folder);
        if self.known(&key, folder)
            || self.holds_known(&key)
            || main.is_some_and(|m| self.known(&listed_key(m), m))
        {
            return false;
        }
        self.busy_within(&key) || main.is_some_and(|m| self.file(m))
    }

    fn recheck(&self, path: &Path) -> bool {
        let key = listed_key(path);
        if self.known(&key, path) || self.plan.unfinished.contains(&key) {
            return false;
        }
        self.part_in_busy_folder(&key, path) && self.hold_for_later(key, path)
    }

    fn index(&self, path: &Path) -> bool {
        let key = listed_key(path);
        if self.known(&key, path) {
            return false;
        }
        let parent = path.parent().map(listed_key).unwrap_or_default();
        !parent.is_empty() && self.busy_within(&parent)
    }
}

fn wall_ms() -> i64 {
    crate::types::now_ms()
}

pub fn sample_file(path: &Path) -> Option<Sample> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as i64);
    let writing = os::open_for_writing(path) != Some(false);
    Some(Sample {
        size: meta.len(),
        modified,
        writing,
        taken: wall_ms(),
    })
}

/// Whether a name that is gone could have been a folder: it has no ending that looks like a file
/// type (`Game v1.2` could be a folder, `shader.cache` is a file).
fn may_be_folder(rel: &str) -> bool {
    let name = rel.rsplit(['\\', '/']).next().unwrap_or(rel);
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => {
            !((1..=5).contains(&ext.len())
                && ext.chars().all(|c| c.is_ascii_alphanumeric())
                && ext.chars().any(|c| c.is_ascii_alphabetic()))
        }
        _ => true,
    }
}

/// Turns what Windows reported for the folder `root` into changes, leaving out anything inside
/// `skip` (other library folders, which its scans skip too). Only added paths are looked at on
/// disk (to tell folders from files); nothing is read.
pub fn classify(root: &Path, skip: &[String], list: Vec<(os::Action, String)>) -> Vec<Change> {
    let mut out = Vec::new();
    for (action, rel) in list {
        let path = root.join(&rel);
        let Some(key) = normalize_path(&path.to_string_lossy()) else {
            continue;
        };
        if skip.iter().any(|s| is_within(s, &key)) {
            continue;
        }
        let change = match action {
            os::Action::Removed | os::Action::RenamedFrom => match relevance(&rel, None) {
                Relevance::File => Some(Change::Removed { key }),
                Relevance::Unknown if may_be_folder(&rel) => Some(Change::Removed { key }),
                _ => None,
            },
            os::Action::Added | os::Action::RenamedTo | os::Action::Modified => {
                let modified = action == os::Action::Modified;
                let mut kind = relevance(&rel, None);
                if kind != Relevance::Ignore && (kind != Relevance::File || !modified) {
                    let is_dir = std::fs::metadata(&path).ok().map(|m| m.is_dir());
                    kind = relevance(&rel, is_dir);
                }
                match kind {
                    Relevance::File => Some(Change::Added { key, path }),
                    Relevance::Folder if !modified => Some(Change::FolderAdded { key }),
                    Relevance::Activity | Relevance::Unknown => Some(Change::Activity { key }),
                    Relevance::Folder | Relevance::Ignore => None,
                }
            }
        };
        out.extend(change);
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Running it in the app.

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WatchStatus {
    pub enabled: bool,
    pub folders: Vec<FolderWatch>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FolderWatch {
    pub root_id: String,
    pub state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Off {
    Disabled,
    NeverScanned,
    Missing,
    Network,
    Unsupported,
    Failed(u32),
}

impl Off {
    fn reason(&self) -> String {
        match self {
            Off::Disabled => "This folder is turned off.".into(),
            Off::NeverScanned => "Scan this folder once with Rescan to start watching it.".into(),
            Off::Missing => "The folder can't be found. Is the drive connected? It is checked again when a drive is connected.".into(),
            Off::Network => "Folders on network drives can't be watched.".into(),
            Off::Unsupported => "Folders on this kind of drive can't be watched.".into(),
            Off::Failed(code) => format!("Windows stopped reporting changes in this folder (error {code}). GameLobbies tries again soon."),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Mode {
    Live,
    Removable,
    Off(Off),
}

const REMOVABLE_REASON: &str = "This folder is on a USB or other removable drive, so it isn't watched all the time (that would stop Windows from ejecting the drive). It is checked when GameLobbies starts and when the drive is connected.";

enum Incoming {
    Changes(Vec<Change>),
    Lost,
    Failed(u32),
}

enum Msg {
    Sync,
    Batch {
        root_id: String,
        serial: u64,
        incoming: Incoming,
    },
    Drives,
    ScanDone {
        root_id: String,
        end: ScanEnd,
    },
}

pub struct RomWatch {
    tx: mpsc::UnboundedSender<Msg>,
    status: Mutex<WatchStatus>,
    scans: AtomicUsize,
}

/// Marks a watch scan waiting for or holding the folder scan lock, so a Rescan waits for it
/// instead of failing with "already running".
pub struct ScanMark<'a>(Option<&'a RomWatch>);

impl<'a> ScanMark<'a> {
    pub fn new(app: &'a AppHandle) -> Self {
        let watch = app.try_state::<RomWatch>().map(|s| s.inner());
        if let Some(w) = watch {
            w.scans.fetch_add(1, Ordering::SeqCst);
        }
        Self(watch)
    }
}

impl Drop for ScanMark<'_> {
    fn drop(&mut self) {
        if let Some(w) = self.0 {
            w.scans.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

pub fn is_scanning(app: &AppHandle) -> bool {
    app.try_state::<RomWatch>()
        .is_some_and(|w| w.scans.load(Ordering::SeqCst) > 0)
}

/// Re-reads the folder list and the switch. Cheap, and safe to call after any change to them.
pub fn sync(app: &AppHandle) {
    if let Some(w) = app.try_state::<RomWatch>() {
        let _ = w.tx.send(Msg::Sync);
    }
}

pub fn status(app: &AppHandle) -> WatchStatus {
    app.try_state::<RomWatch>()
        .map(|w| w.status.lock().unwrap_or_else(|p| p.into_inner()).clone())
        .unwrap_or_default()
}

#[tauri::command]
pub async fn roots_watch_status(app: AppHandle) -> Result<WatchStatus, String> {
    Ok(status(&app))
}

pub fn start(app: &AppHandle) {
    let (tx, rx) = mpsc::unbounded_channel();
    app.manage(RomWatch {
        tx: tx.clone(),
        status: Mutex::new(WatchStatus::default()),
        scans: AtomicUsize::new(0),
    });
    let mut actor = Actor {
        app: app.clone(),
        tx,
        entries: BTreeMap::new(),
        enabled: false,
        letters: 0,
        kinds: HashMap::new(),
        monitor: None,
        busy: None,
        clock: Instant::now(),
        serial: 0,
        first: true,
        published: None,
    };
    tauri::async_runtime::spawn(async move { actor.run(rx).await });
}

struct Entry {
    root: LibraryRoot,
    folder: Folder,
    live: Option<os::DirWatch>,
    serial: u64,
    removals: Arc<AtomicU64>,
    mode: Mode,
    retry_at: Option<u64>,
    retry_step: u32,
    skip: Vec<String>,
}

impl Entry {
    fn active(&self) -> bool {
        matches!(
            self.mode,
            Mode::Live | Mode::Removable | Mode::Off(Off::Failed(_))
        )
    }
}

struct Actor {
    app: AppHandle,
    tx: mpsc::UnboundedSender<Msg>,
    entries: BTreeMap<String, Entry>,
    enabled: bool,
    letters: u32,
    kinds: HashMap<u32, os::DriveKind>,
    monitor: Option<os::DriveMonitor>,
    busy: Option<String>,
    clock: Instant,
    serial: u64,
    first: bool,
    published: Option<WatchStatus>,
}

impl Actor {
    fn now(&self) -> u64 {
        self.clock.elapsed().as_millis() as u64
    }

    async fn run(&mut self, mut rx: mpsc::UnboundedReceiver<Msg>) {
        self.reload();
        loop {
            self.drive().await;
            self.publish();
            let now = self.now();
            let msg = match self.deadline(now) {
                Some(at) => {
                    let wait = Duration::from_millis(at.saturating_sub(now).max(50));
                    match tokio::time::timeout(wait, rx.recv()).await {
                        Ok(Some(msg)) => Some(msg),
                        Ok(None) => return,
                        Err(_) => None,
                    }
                }
                None => match rx.recv().await {
                    Some(msg) => Some(msg),
                    None => return,
                },
            };
            if let Some(msg) = msg {
                self.handle(msg);
            }
        }
    }

    fn deadline(&self, now: u64) -> Option<u64> {
        let deadlines = self.entries.values().flat_map(|e| {
            [
                e.active().then(|| e.folder.deadline()).flatten(),
                e.retry_at,
            ]
            .into_iter()
            .flatten()
        });
        wake_at(deadlines, self.busy.is_some(), now)
    }

    fn handle(&mut self, msg: Msg) {
        let now = self.now();
        match msg {
            Msg::Sync => self.reload(),
            Msg::Drives => {
                let letters = os::drive_letters();
                if letters != self.letters {
                    let changed = letters ^ self.letters;
                    self.kinds.retain(|bit, _| changed & bit == 0);
                    self.letters = letters;
                    self.reload();
                }
            }
            Msg::Batch {
                root_id,
                serial,
                incoming,
            } => {
                let Some(entry) = self.entries.get_mut(&root_id) else {
                    return;
                };
                if entry.serial != serial {
                    return;
                }
                match incoming {
                    Incoming::Changes(changes) => {
                        for change in changes {
                            entry.folder.change(change, now);
                        }
                    }
                    Incoming::Lost => {
                        log::info!(
                            "Folder watch: Windows dropped changes in {}; the folder is scanned again.",
                            entry.root.path
                        );
                        entry.folder.change(Change::Lost, now);
                    }
                    Incoming::Failed(code) => {
                        entry.live = None;
                        log::warn!(
                            "Folder watch: watching {} stopped (error {code}).",
                            entry.root.path
                        );
                        if Path::new(&entry.root.path).is_dir() {
                            entry.folder.change(Change::Lost, now);
                            entry.mode = Mode::Off(Off::Failed(code));
                            entry.retry_at =
                                Some(now + backoff(60_000, entry.retry_step, 1_800_000));
                            entry.retry_step += 1;
                        } else {
                            entry.mode = Mode::Off(Off::Missing);
                            entry.folder = Folder::new(Timing::DEFAULT);
                        }
                    }
                }
            }
            Msg::ScanDone { root_id, end } => {
                if self.busy.as_deref() == Some(root_id.as_str()) {
                    self.busy = None;
                }
                let Some(entry) = self.entries.get_mut(&root_id) else {
                    return;
                };
                let failed = end == ScanEnd::Failed;
                entry.folder.scan_finished(end, now);
                if failed && !Path::new(&entry.root.path).is_dir() {
                    entry.live = None;
                    entry.mode = Mode::Off(Off::Missing);
                    entry.folder = Folder::new(Timing::DEFAULT);
                }
            }
        }
    }

    fn desired(&mut self, root: &LibraryRoot, current: &Mode) -> Mode {
        let path = Path::new(&root.path);
        let kinds = &mut self.kinds;
        let mut kind = |bit: u32| {
            if let Some(kind) = kinds.get(&bit) {
                return *kind;
            }
            let kind = os::drive_kind(path);
            if kind != os::DriveKind::Missing {
                kinds.insert(bit, kind);
            }
            kind
        };
        plan_mode(root, current, self.letters, &mut kind, &|| path.is_dir())
    }

    fn reload(&mut self) {
        let loaded = {
            let state = self.app.state::<AppState>();
            let conn = state.db.lock();
            crate::db::get_settings(&conn)
                .map(|s| s.watch_folders)
                .and_then(|on| crate::roots::list(&conn).map(|roots| (on, roots)))
        };
        let (on, roots) = match loaded {
            Ok(found) => found,
            Err(e) => {
                log::warn!("Folder watch could not read the library folders: {e:#}");
                return;
            }
        };
        self.enabled = on;
        let wanted: Vec<LibraryRoot> = if on {
            roots
                .iter()
                .filter(|r| r.kind == "games")
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        self.entries
            .retain(|id, _| wanted.iter().any(|r| &r.id == id));
        if wanted.is_empty() {
            self.monitor = None;
            self.first = false;
            return;
        }
        if self.monitor.is_none() {
            let tx = self.tx.clone();
            match os::DriveMonitor::start(move || {
                let _ = tx.send(Msg::Drives);
            }) {
                Ok(monitor) => self.monitor = Some(monitor),
                Err(e) => log::warn!("Folder watch can't hear about drives being connected: {e}"),
            }
            self.letters = os::drive_letters();
        }
        let now = self.now();
        let startup = std::mem::take(&mut self.first);
        for root in wanted {
            let is_new = !self.entries.contains_key(&root.id);
            let current = self
                .entries
                .get(&root.id)
                .map_or(Mode::Off(Off::Missing), |e| e.mode.clone());
            let desired = self.desired(&root, &current);
            let skip = nested_roots(&roots, &root);
            let entry = self
                .entries
                .entry(root.id.clone())
                .or_insert_with(|| Entry {
                    root: root.clone(),
                    folder: Folder::new(Timing::DEFAULT),
                    live: None,
                    serial: 0,
                    removals: Arc::new(AtomicU64::new(0)),
                    mode: Mode::Off(Off::Missing),
                    retry_at: None,
                    retry_step: 0,
                    skip: skip.clone(),
                });
            entry.root = root;
            if entry.skip != skip {
                entry.skip = skip;
                if entry.mode == Mode::Live {
                    entry.mode = Mode::Off(Off::Missing);
                }
            }
            if desired == entry.mode {
                if !matches!(entry.mode, Mode::Off(Off::Failed(_))) {
                    entry.retry_at = None;
                }
                continue;
            }
            let old = entry.mode.clone();
            entry.live = None;
            entry.retry_at = None;
            let mut mode = desired;
            if mode == Mode::Live {
                self.serial += 1;
                entry.serial = self.serial;
                match start_live(&self.tx, entry) {
                    Ok(live) => {
                        entry.live = Some(live);
                        entry.retry_step = 0;
                    }
                    Err(e) => {
                        log::warn!("Folder watch can't watch {}: {e}", entry.root.path);
                        let code = e.raw_os_error().unwrap_or(0) as u32;
                        mode = Mode::Off(Off::Failed(code));
                        entry.retry_at = Some(now + backoff(60_000, entry.retry_step, 1_800_000));
                        entry.retry_step += 1;
                    }
                }
            }
            let watched = matches!(mode, Mode::Live | Mode::Removable);
            if !watched && !matches!(mode, Mode::Off(Off::Failed(_))) {
                entry.folder = Folder::new(Timing::DEFAULT);
            }
            if let Some(delay) = catch_up_delay(is_new, startup, &old, &mode) {
                entry.folder.change(Change::CatchUp { delay }, now);
            }
            entry.mode = mode;
        }
    }

    async fn drive(&mut self) {
        let now = self.now();
        let mut retry = false;
        for entry in self.entries.values_mut() {
            if entry.retry_at.is_some_and(|at| at <= now) {
                entry.retry_at = Some(now + Timing::DEFAULT.retry_first);
                entry.mode = Mode::Off(Off::Missing);
                retry = true;
            }
        }
        if retry {
            self.reload();
        }
        let running = !self.app.state::<AppState>().tracker.sessions().is_empty();
        let ids: Vec<String> = self.entries.keys().cloned().collect();
        for id in ids {
            loop {
                let now = self.now();
                let Some(entry) = self.entries.get_mut(&id).filter(|e| e.active()) else {
                    break;
                };
                match entry.folder.next(now, running) {
                    Step::Sample(list) => {
                        let results = tauri::async_runtime::spawn_blocking(move || {
                            list.into_iter()
                                .map(|(key, path)| (key, sample_file(&path)))
                                .collect::<Vec<_>>()
                        })
                        .await
                        .unwrap_or_default();
                        let now = self.now();
                        if let Some(entry) = self.entries.get_mut(&id) {
                            entry.folder.sampled(results, now);
                        }
                    }
                    Step::Scan if self.busy.is_none() => {
                        let plan = entry.folder.scan_started(now);
                        self.busy = Some(id.clone());
                        let app = self.app.clone();
                        let tx = self.tx.clone();
                        let removals = entry.removals.clone();
                        let root_id = id.clone();
                        tauri::async_runtime::spawn(async move {
                            let end =
                                crate::scan::scan_local_watch(&app, &root_id, plan, removals).await;
                            let _ = tx.send(Msg::ScanDone { root_id, end });
                        });
                        break;
                    }
                    _ => break,
                }
            }
        }
    }

    fn publish(&mut self) {
        let folders = self
            .entries
            .values()
            .map(|e| {
                let (state, reason) = match (&e.mode, e.folder.activity()) {
                    (Mode::Live | Mode::Removable, Activity::WaitingForGame) => ("game", None),
                    (Mode::Live, Activity::Copying) => ("copying", None),
                    (Mode::Live, Activity::Idle) => ("watching", None),
                    (Mode::Removable, _) => ("off", Some(REMOVABLE_REASON.to_string())),
                    (Mode::Off(off), _) => ("off", Some(off.reason())),
                };
                FolderWatch {
                    root_id: e.root.id.clone(),
                    state,
                    reason,
                }
            })
            .collect();
        let next = WatchStatus {
            enabled: self.enabled,
            folders,
        };
        if self.published.as_ref() == Some(&next) {
            return;
        }
        if let Some(w) = self.app.try_state::<RomWatch>() {
            *w.status.lock().unwrap_or_else(|p| p.into_inner()) = next.clone();
        }
        let _ = self.app.emit("rom-watch:changed", &next);
        self.published = Some(next);
    }
}

/// What runs on the watch thread for each report from Windows. It counts removals before passing
/// anything on, so a scan that is reading the folder at that moment sees the count change.
fn watch_sink(
    root_path: PathBuf,
    skip: Vec<String>,
    removals: Arc<AtomicU64>,
    send: impl Fn(Incoming) + Send + 'static,
) -> impl FnMut(os::Batch) + Send + 'static {
    move |batch| {
        let incoming = match batch {
            os::Batch::Changes(list) => {
                let changes = classify(&root_path, &skip, list);
                if changes.iter().any(Change::removal) {
                    removals.fetch_add(1, Ordering::SeqCst);
                }
                if changes.is_empty() {
                    return;
                }
                Incoming::Changes(changes)
            }
            os::Batch::Lost => {
                removals.fetch_add(1, Ordering::SeqCst);
                Incoming::Lost
            }
            os::Batch::Failed(code) => {
                removals.fetch_add(1, Ordering::SeqCst);
                Incoming::Failed(code)
            }
        };
        send(incoming);
    }
}

fn start_live(tx: &mpsc::UnboundedSender<Msg>, entry: &Entry) -> std::io::Result<os::DirWatch> {
    let root_path = crate::platform::long_path(Path::new(&entry.root.path));
    let tx = tx.clone();
    let root_id = entry.root.id.clone();
    let serial = entry.serial;
    let sink = watch_sink(
        root_path.clone(),
        entry.skip.clone(),
        entry.removals.clone(),
        move |incoming| {
            let _ = tx.send(Msg::Batch {
                root_id: root_id.clone(),
                serial,
                incoming,
            });
        },
    );
    os::DirWatch::start(&root_path, os::BUFFER_BYTES, sink)
}

/// Keys of the other library folders inside `root`, whose changes its watch ignores.
fn nested_roots(all: &[LibraryRoot], root: &LibraryRoot) -> Vec<String> {
    let Some(own) = normalize_path(&root.path) else {
        return Vec::new();
    };
    all.iter()
        .filter(|r| r.id != root.id)
        .filter_map(|r| normalize_path(&r.path))
        .filter(|key| *key != own && is_within(&own, key))
        .collect()
}

/// What a folder's watch should be. It only looks at the disk for a folder that is not watched
/// yet: a watched folder, and any folder on a removable drive, is judged by its drive letter.
fn plan_mode(
    root: &LibraryRoot,
    current: &Mode,
    letters: u32,
    kind: &mut dyn FnMut(u32) -> os::DriveKind,
    is_dir: &dyn Fn() -> bool,
) -> Mode {
    if !root.enabled {
        return Mode::Off(Off::Disabled);
    }
    if root.last_scan_at.is_none() {
        return Mode::Off(Off::NeverScanned);
    }
    let Some(bit) = os::letter_bit(Path::new(&root.path)) else {
        return Mode::Off(Off::Unsupported);
    };
    if letters & bit == 0 {
        return Mode::Off(Off::Missing);
    }
    if matches!(current, Mode::Live | Mode::Removable) {
        return current.clone();
    }
    match kind(bit) {
        os::DriveKind::Missing => Mode::Off(Off::Missing),
        os::DriveKind::Network => Mode::Off(Off::Network),
        os::DriveKind::Other => Mode::Off(Off::Unsupported),
        os::DriveKind::Removable => Mode::Removable,
        os::DriveKind::Fixed if is_dir() => Mode::Live,
        os::DriveKind::Fixed => Mode::Off(Off::Missing),
    }
}

/// The catch-up scan a folder gets when it starts being watched: after start, after its drive
/// comes back, never right after its first manual scan (that scan just ran).
fn catch_up_delay(is_new: bool, startup: bool, old: &Mode, new: &Mode) -> Option<u64> {
    let watched = matches!(new, Mode::Live | Mode::Removable);
    let was_off = matches!(old, Mode::Off(_));
    if !watched || !(is_new || was_off) || *old == Mode::Off(Off::NeverScanned) {
        return None;
    }
    Some(if startup || is_new {
        Timing::DEFAULT.start_delay
    } else {
        Timing::DEFAULT.reconnect_delay
    })
}

/// When the actor must wake up next. While a scan runs, deadlines already due wait for it to end
/// (only one scan runs at a time), so they don't wake the actor in a loop.
fn wake_at(deadlines: impl Iterator<Item = u64>, busy: bool, now: u64) -> Option<u64> {
    deadlines.filter(|at| !busy || *at > now).min()
}

#[cfg(test)]
#[path = "rom_watch.tests.rs"]
mod tests;
