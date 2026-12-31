// Restoring a save backup: preview, staged replacement and undo.
// Order: rebuild the plan and compare it with the one the user confirmed, back up the live files
// (a failure stops everything), copy the backup's files next to the destination and check their
// hashes, write a journal, then replace the live files one rename at a time. Files the backup
// doesn't contain are never touched. A failure while replacing puts the earlier files back from the
// pre-restore backup; whatever can't be put back stays in the journal, as does a restore that was
// cut off, until the user undoes it or keeps the files. Undo only touches files that still have the
// content the restore wrote, so later saves are never overwritten by it.
// When a backup with several folders goes into another save location, the folders are paired only by
// the user's choice (`folders_unsure`). `sweep` removes staging folders a crash left behind.
// Journals live in the app's data folder, so they are found even when the backup drive is missing.

use crate::db::Db;
use crate::save_backups::{self as backups, Captured, Mapping, Reason, Request, Snapshot, Store};
use crate::save_files::{self as files, Ctl, ManifestFile, Phase};
use crate::types::now_ms;
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

const MAX_JOURNAL_BYTES: u64 = 64 * 1024 * 1024;
const LEFTOVER_AGE: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);
pub const CHANGED: &str =
    "The files changed since the preview, so nothing was restored. Check the new preview.";

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    Add,
    Replace,
    Same,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlanRoot {
    pub id: String,
    pub path: String,
    pub exists: bool,
    #[serde(rename = "folderId")]
    pub mapping_root: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlanFile {
    pub root_id: String,
    pub path: String,
    pub action: Action,
    pub bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live_bytes: Option<u64>,
    #[serde(skip)]
    pub live_hash: Option<String>,
    #[serde(skip)]
    pub source: ManifestFile,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub plan_id: String,
    pub snapshot: Snapshot,
    pub mapping_id: String,
    pub roots: Vec<PlanRoot>,
    pub files: Vec<PlanFile>,
    pub add: usize,
    pub replace: usize,
    pub same: usize,
    pub kept: usize,
    pub bytes: u64,
    pub different_route: bool,
    pub folders_unsure: bool,
}

pub type Folders = BTreeMap<String, String>;

fn picked_roots<'a>(
    manifest: &files::Manifest,
    mapping: &'a Mapping,
    folders: &Folders,
) -> Result<Vec<&'a backups::StoredRoot>> {
    let mut used = HashSet::new();
    manifest
        .roots
        .iter()
        .map(|root| {
            folders
                .get(&root.id)
                .and_then(|id| mapping.roots.iter().find(|m| m.id == *id))
                .filter(|m| used.insert(m.id.as_str()))
                .ok_or_else(|| anyhow!("Choose a different folder for each part of the backup."))
        })
        .collect()
}

fn match_roots(
    manifest: &files::Manifest,
    snapshot: &Snapshot,
    mapping: &Mapping,
    folders: Option<&Folders>,
) -> Result<(Vec<PlanRoot>, bool)> {
    let shown = |targets: Vec<&backups::StoredRoot>| {
        manifest
            .roots
            .iter()
            .zip(targets)
            .map(|(root, target)| PlanRoot {
                id: root.id.clone(),
                path: target.path.clone(),
                exists: Path::new(&target.path).is_dir(),
                mapping_root: target.id.clone(),
            })
            .collect::<Vec<_>>()
    };
    let own = snapshot.mapping_id.as_deref() == Some(mapping.id.as_str())
        && manifest
            .roots
            .iter()
            .all(|r| mapping.roots.iter().any(|m| m.id == r.id));
    if let Some(folders) = folders.filter(|_| !own) {
        return Ok((shown(picked_roots(manifest, mapping, folders)?), false));
    }
    let mut free: Vec<&backups::StoredRoot> = mapping.roots.iter().collect();
    let mut chosen: Vec<Option<&backups::StoredRoot>> = manifest
        .roots
        .iter()
        .map(|root| {
            free.iter()
                .position(|m| m.id == root.id)
                .map(|i| free.remove(i))
        })
        .collect();
    let named = chosen.iter().flatten().count() == manifest.roots.len()
        && manifest
            .roots
            .iter()
            .all(|r| !r.id.starts_with("folder-") && r.id != "main");
    let unsure = !own && !named && mapping.roots.len() > 1;
    let missing = chosen.iter().filter(|c| c.is_none()).count();
    if missing > 0 {
        if free.len() < missing {
            bail!(
                "This backup has {} folders, and the chosen save folders don't match them. Set up the same folders first.",
                manifest.roots.len()
            );
        }
        for slot in chosen.iter_mut().filter(|c| c.is_none()) {
            *slot = Some(free.remove(0));
        }
    }
    Ok((shown(chosen.into_iter().flatten().collect()), unsure))
}

pub fn plan(
    db: &Db,
    store: &Store,
    snapshot_id: &str,
    mapping_id: &str,
    folders: Option<&Folders>,
    ctl: &Ctl,
) -> Result<Plan> {
    let (snapshot, mapping) = {
        let conn = db.lock();
        (
            backups::snapshot(&conn, snapshot_id)?,
            backups::mapping(&conn, mapping_id)?,
        )
    };
    if snapshot.game_id != mapping.game_id {
        bail!("Choose a save folder of the same game.");
    }
    let manifest = store.manifest(snapshot_id)?;
    let (roots, folders_unsure) = match_roots(&manifest, &snapshot, &mapping, folders)?;
    let mut live: HashMap<(String, String), u64> = HashMap::new();
    for root in &roots {
        let path = Path::new(&root.path);
        match std::fs::symlink_metadata(path) {
            Ok(_) => {
                for file in files::list_files(path, ctl)?.files {
                    live.insert((root.id.clone(), files::fold(&file.path)), file.size);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if !crate::health::volume_root(path).is_some_and(|v| v.exists()) {
                    bail!("The drive of {} isn't connected.", root.path);
                }
            }
            Err(e) => {
                return Err(e)
                    .with_context(|| format!("The folder {} could not be read", root.path))
            }
        }
    }
    let folder: HashMap<&str, &Path> = roots
        .iter()
        .map(|r| (r.id.as_str(), Path::new(&r.path)))
        .collect();
    let total: u64 = manifest.files.iter().map(|f| f.size).sum();
    let mut done = 0;
    let mut list = Vec::with_capacity(manifest.files.len());
    for file in &manifest.files {
        (ctl.progress)(Phase::Checking, done, total);
        done += file.size;
        let root = folder[file.root.as_str()];
        let meta = files::inspect_target(root, &file.path)?;
        let (action, live_hash) = match &meta {
            None => (Action::Add, None),
            Some(_) => {
                let (_, hash) = files::hash_file(&files::join(root, &file.path), ctl)?;
                let action = if hash == file.sha256 {
                    Action::Same
                } else {
                    Action::Replace
                };
                (action, Some(hash))
            }
        };
        live.remove(&file.key());
        list.push(PlanFile {
            root_id: file.root.clone(),
            path: file.path.clone(),
            action,
            bytes: file.size,
            live_bytes: meta.map(|m| m.len()),
            live_hash,
            source: file.clone(),
        });
    }
    let count = |action: Action| list.iter().filter(|f| f.action == action).count();
    let mut hasher = Sha256::new();
    for part in [snapshot_id, mapping_id, &manifest.fingerprint] {
        hasher.update(part.as_bytes());
        hasher.update([0]);
    }
    for root in &roots {
        hasher.update(format!(
            "{}\0{}\0{}\n",
            root.id, root.path, root.mapping_root
        ));
    }
    for file in &list {
        hasher.update(format!(
            "{}\0{}\0{:?}\0{:?}\n",
            file.root_id, file.path, file.action, file.live_hash
        ));
    }
    Ok(Plan {
        plan_id: files::hex(&hasher.finalize()),
        different_route: snapshot.route_key != mapping.route_key
            && snapshot.mapping_id.as_deref() != Some(mapping_id),
        folders_unsure,
        mapping_id: mapping_id.into(),
        add: count(Action::Add),
        replace: count(Action::Replace),
        same: count(Action::Same),
        kept: live.len(),
        bytes: list
            .iter()
            .filter(|f| f.action != Action::Same)
            .map(|f| f.bytes)
            .sum(),
        roots,
        files: list,
        snapshot,
    })
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
struct JournalFile {
    root: String,
    path: String,
    action: Action,
    written: String,
    #[serde(default)]
    before: Option<ManifestFile>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
struct JournalRoot {
    id: String,
    path: String,
    staging: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Journal {
    pub id: String,
    pub game_id: String,
    pub mapping_id: String,
    pub snapshot_id: String,
    pub pre_restore_id: Option<String>,
    pub started_at: i64,
    roots: Vec<JournalRoot>,
    files: Vec<JournalFile>,
}

impl Journal {
    pub fn replaced(&self) -> usize {
        self.count(Action::Replace)
    }

    pub fn added(&self) -> usize {
        self.count(Action::Add)
    }

    fn count(&self, action: Action) -> usize {
        self.files.iter().filter(|f| f.action == action).count()
    }

    fn root(&self, id: &str) -> Result<&JournalRoot> {
        self.roots
            .iter()
            .find(|r| r.id == id)
            .ok_or_else(|| anyhow!("The restore record is damaged."))
    }
}

pub fn journals_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("save-restores")
}

fn journal_file(data_dir: &Path, id: &str) -> PathBuf {
    journals_dir(data_dir).join(format!("{id}.json"))
}

pub fn journals(data_dir: &Path) -> Result<Vec<Journal>> {
    let ids = record_ids(data_dir)?;
    Ok(ids
        .iter()
        .filter_map(|id| match read_journal(data_dir, id) {
            Ok(journal) => Some(journal),
            Err(e) => {
                log::error!("A restore record could not be read: {e:#}");
                None
            }
        })
        .collect())
}
fn read_journal(data_dir: &Path, id: &str) -> Result<Journal> {
    if !files::valid_id(id) {
        bail!("That restore no longer needs attention.");
    }
    let file = journal_file(data_dir, id);
    if !file.is_file() {
        bail!("That restore no longer needs attention.");
    }
    let journal: Journal = serde_json::from_slice(&files::read_limited(&file, MAX_JOURNAL_BYTES)?)
        .map_err(|_| anyhow!("The restore record is damaged."))?;
    for file in &journal.files {
        files::check_relative(&file.path)?;
        journal.root(&file.root)?;
    }
    for root in &journal.roots {
        if Path::new(&root.staging) != staging_dir(Path::new(&root.path), &journal.id, &root.id)? {
            bail!("The restore record is damaged.");
        }
    }
    if journal.id != id {
        bail!("The restore record is damaged.");
    }
    Ok(journal)
}

pub fn needed(data_dir: &Path) -> Result<HashSet<String>> {
    Ok(journals(data_dir)?
        .into_iter()
        .flat_map(|j| j.pre_restore_id.into_iter().chain([j.snapshot_id]))
        .collect())
}

fn record_ids(data_dir: &Path) -> Result<Vec<String>> {
    let failed = "The records of unfinished restores could not be read";
    let entries = match std::fs::read_dir(journals_dir(data_dir)) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).context(failed),
    };
    let mut ids = Vec::new();
    for entry in entries {
        let name = entry.context(failed)?.file_name();
        let name = name.to_string_lossy();
        if let Some(id) = name.strip_suffix(".json").filter(|id| files::valid_id(id)) {
            ids.push(id.to_string());
        }
    }
    Ok(ids)
}
pub fn has_unreadable(data_dir: &Path) -> bool {
    record_ids(data_dir).map_or(true, |ids| {
        ids.iter().any(|id| read_journal(data_dir, id).is_err())
    })
}

pub fn sweep(data_dir: &Path, mappings: &[Mapping]) {
    let open = match record_ids(data_dir) {
        Ok(open) => open,
        Err(e) => return log::warn!("Leftovers of restores were not looked for: {e:#}"),
    };
    let mut parents: Vec<&Path> = mappings
        .iter()
        .flat_map(|m| m.roots.iter().filter_map(|r| Path::new(&r.path).parent()))
        .collect();
    parents.sort_unstable();
    parents.dedup();
    for parent in parents {
        let Ok(entries) = std::fs::read_dir(parent) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let ours = name
                .strip_prefix(files::STAGING_PREFIX)
                .and_then(|rest| Some((rest.get(..36)?, rest.get(36..)?.strip_prefix('-')?)))
                .filter(|(id, root)| files::valid_id(id) && files::valid_root_id(root));
            let Some((id, _)) = ours else { continue };
            let old = entry
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|t| t.elapsed().is_ok_and(|e| e >= LEFTOVER_AGE));
            if !old || open.iter().any(|o| o == id) || !entry.file_type().is_ok_and(|t| t.is_dir())
            {
                continue;
            }
            if let Err(e) = std::fs::remove_dir_all(entry.path()) {
                log::warn!("Could not remove leftover restore files: {e}");
            }
        }
    }
}

fn staging_dir(root: &Path, id: &str, root_id: &str) -> Result<PathBuf> {
    let parent = root
        .parent()
        .ok_or_else(|| anyhow!("{} can't be a save folder.", root.display()))?;
    Ok(parent.join(format!("{}{id}-{root_id}", files::STAGING_PREFIX)))
}

struct Staged {
    journal: Journal,
    dirs: StagingDirs,
}

struct StagingDirs(Vec<PathBuf>);

impl Drop for StagingDirs {
    fn drop(&mut self) {
        for dir in &self.0 {
            if dir.exists() {
                if let Err(e) = std::fs::remove_dir_all(dir) {
                    log::warn!("Could not remove temporary restore files: {e}");
                }
            }
        }
    }
}

pub struct Confirmed<'a> {
    pub plan_id: &'a str,
    pub different_route: bool,
    pub folders: Option<&'a Folders>,
}

#[derive(Debug, PartialEq)]
pub struct Restored {
    pub restored: usize,
    pub pre_restore_id: Option<String>,
}

pub struct Place<'a> {
    pub db: &'a Db,
    pub store: &'a Store,
    pub data_dir: &'a Path,
}

fn prepare(
    place: &Place,
    snapshot_id: &str,
    mapping_id: &str,
    confirmed: &Confirmed,
    ctl: &Ctl,
) -> Result<(Staged, Option<String>)> {
    let plan = plan(
        place.db,
        place.store,
        snapshot_id,
        mapping_id,
        confirmed.folders,
        ctl,
    )?;
    if plan.plan_id != confirmed.plan_id {
        bail!(CHANGED);
    }
    if plan.different_route && !confirmed.different_route {
        bail!("This backup comes from another version of the game. Confirm the destination first.");
    }
    if plan.folders_unsure {
        bail!("Choose which folder each part of the backup belongs to first.");
    }
    if plan.add + plan.replace == 0 {
        bail!("The save folder already matches this backup.");
    }
    let mapping = backups::mapping(&place.db.lock(), mapping_id)?;
    if journals(place.data_dir)?
        .iter()
        .any(|j| j.game_id == mapping.game_id || j.mapping_id == mapping.id)
    {
        bail!("An earlier restore of this game didn't finish. Resolve that first.");
    }
    for root in &plan.roots {
        let path = Path::new(&root.path);
        std::fs::create_dir_all(path)
            .with_context(|| format!("The folder {} could not be created", root.path))?;
        let needed: u64 = plan
            .files
            .iter()
            .filter(|f| f.action != Action::Same)
            .map(|f| f.bytes)
            .sum();
        files::enough_space(files::free_space(path), needed, path)?;
    }
    let target_root: HashMap<&str, &PlanRoot> =
        plan.roots.iter().map(|r| (r.id.as_str(), r)).collect();
    let request = Request {
        title: plan.snapshot.game_title.clone(),
        route_label: plan.snapshot.route_label.clone(),
        must_include: plan
            .files
            .iter()
            .map(|f| {
                (
                    target_root[f.root_id.as_str()].mapping_root.clone(),
                    files::fold(&f.path),
                )
            })
            .collect(),
        ..Default::default()
    };
    let before = match backups::capture(
        place.db,
        place.store,
        &mapping,
        Reason::PreRestore,
        &request,
        ctl,
    )
    .context("The current files could not be backed up first, so nothing was restored")?
    {
        Captured::Stored { snapshot, .. } => Some(snapshot.id),
        _ => None,
    };
    let before_manifest = before
        .as_deref()
        .map(|id| place.store.manifest(id))
        .transpose()?;
    let before_files = before_manifest
        .as_ref()
        .map(|m| files::by_key(&m.files))
        .unwrap_or_default();
    let id = uuid::Uuid::new_v4().to_string();
    let mut journal = Journal {
        id: id.clone(),
        game_id: mapping.game_id.clone(),
        mapping_id: mapping.id.clone(),
        snapshot_id: snapshot_id.into(),
        pre_restore_id: before.clone(),
        started_at: now_ms(),
        roots: plan
            .roots
            .iter()
            .map(|r| {
                Ok(JournalRoot {
                    id: r.id.clone(),
                    path: r.path.clone(),
                    staging: staging_dir(Path::new(&r.path), &id, &r.id)?
                        .to_string_lossy()
                        .into_owned(),
                })
            })
            .collect::<Result<_>>()?,
        files: Vec::new(),
    };
    for file in &plan.files {
        let key = (
            target_root[file.root_id.as_str()].mapping_root.clone(),
            files::fold(&file.path),
        );
        let saved = before_files.get(&key).copied();
        if saved.map(|f| f.sha256.as_str()) != file.live_hash.as_deref() {
            bail!(CHANGED);
        }
        if file.action != Action::Same {
            journal.files.push(JournalFile {
                root: file.root_id.clone(),
                path: file.path.clone(),
                action: file.action,
                written: file.source.sha256.clone(),
                before: saved.cloned(),
            });
        }
    }
    let dirs = StagingDirs(
        journal
            .roots
            .iter()
            .map(|r| PathBuf::from(&r.staging))
            .collect(),
    );
    for dir in &dirs.0 {
        std::fs::create_dir(dir).with_context(|| {
            format!(
                "The temporary folder {} could not be created",
                dir.display()
            )
        })?;
    }
    let mut done = 0u64;
    for file in plan.files.iter().filter(|f| f.action != Action::Same) {
        let staged = files::join(Path::new(&journal.root(&file.root_id)?.staging), &file.path);
        let (size, hash) = files::copy_file(
            &place.store.file(snapshot_id, &file.source),
            &staged,
            file.source.time(),
            ctl,
            &mut |n| {
                done += n;
                (ctl.progress)(Phase::Copying, done.min(plan.bytes), plan.bytes);
            },
        )?;
        let (_, reread) = files::hash_file(&staged, ctl)?;
        if size != file.source.size || hash != file.source.sha256 || reread != hash {
            bail!(
                "The backup's copy of {} is damaged, so nothing was restored.",
                file.path
            );
        }
    }
    Ok((Staged { journal, dirs }, before))
}

fn live_hash(root: &JournalRoot, file: &JournalFile, ctl: &Ctl) -> Result<Option<String>> {
    match files::inspect_target(Path::new(&root.path), &file.path)? {
        None => Ok(None),
        Some(_) => Ok(Some(
            files::hash_file(&files::join(Path::new(&root.path), &file.path), ctl)?.1,
        )),
    }
}

fn put_in_place(staged: &Path, target: &Path) -> Result<()> {
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("The folder {} could not be created", parent.display()))?;
    }
    let locked = std::fs::symlink_metadata(target)
        .map(|meta| meta.permissions())
        .ok()
        .filter(|p| p.readonly());
    if let Some(mut open) = locked.clone() {
        #[allow(clippy::permissions_set_readonly_false)]
        open.set_readonly(false);
        std::fs::set_permissions(target, open)?;
    }
    let moved = files::rename(staged, target);
    if let Some(locked) = locked.filter(|_| moved.is_err()) {
        let _ = std::fs::set_permissions(target, locked);
    }
    moved.with_context(|| {
        format!(
            "{} could not be replaced. It may be open in another program",
            target.display()
        )
    })
}

fn apply(journal: &Journal, limit: usize, ctl: &Ctl) -> Result<usize> {
    let total = journal.files.len() as u64;
    for (i, file) in journal.files.iter().enumerate().take(limit) {
        (ctl.progress)(Phase::Applying, i as u64, total);
        let root = journal.root(&file.root)?;
        if live_hash(root, file, ctl)? != file.before.as_ref().map(|b| b.sha256.clone()) {
            bail!("{} changed while the backup was being restored.", file.path);
        }
        put_in_place(
            &files::join(Path::new(&root.staging), &file.path),
            &files::join(Path::new(&root.path), &file.path),
        )?;
    }
    (ctl.progress)(Phase::Applying, total, total);
    Ok(journal.files.len().min(limit))
}

#[derive(Debug, Default, PartialEq)]
pub struct Undone {
    pub undone: usize,
    pub left: Vec<String>,
}

fn undo_file(
    store: &Store,
    journal: &Journal,
    file: &JournalFile,
    ctl: &Ctl,
) -> Result<Option<bool>> {
    let root = journal.root(&file.root)?;
    let live = live_hash(root, file, ctl)?;
    let target = files::join(Path::new(&root.path), &file.path);
    let Some(before) = &file.before else {
        return match live {
            None => Ok(Some(false)),
            Some(hash) if hash == file.written => {
                std::fs::remove_file(&target)
                    .with_context(|| format!("{} could not be removed", target.display()))?;
                Ok(Some(true))
            }
            Some(_) => Ok(None),
        };
    };
    match live {
        Some(hash) if hash == before.sha256 => return Ok(Some(false)),
        Some(hash) if hash != file.written => return Ok(None),
        _ => {}
    }
    let saved = journal
        .pre_restore_id
        .as_deref()
        .ok_or_else(|| anyhow!("The restore record is damaged."))?;
    let staged = Path::new(&root.staging).join(format!("undo-{}", uuid::Uuid::new_v4()));
    let (_, hash) = files::copy_file(
        &store.file(saved, before),
        &staged,
        before.time(),
        ctl,
        &mut |_| {},
    )?;
    if hash != before.sha256 {
        bail!("The saved copy of {} is damaged.", file.path);
    }
    put_in_place(&staged, &target)?;
    Ok(Some(true))
}

fn undo(store: &Store, journal: &Journal, ctl: &Ctl) -> (Undone, Option<anyhow::Error>) {
    let mut result = Undone::default();
    let mut failed = None;
    let total = journal.files.len() as u64;
    for (i, file) in journal.files.iter().rev().enumerate() {
        (ctl.progress)(Phase::Applying, i as u64, total);
        match undo_file(store, journal, file, ctl) {
            Ok(Some(true)) => result.undone += 1,
            Ok(Some(false)) => {}
            Ok(None) => result.left.push(file.path.clone()),
            Err(e) => {
                result.left.push(file.path.clone());
                failed.get_or_insert(e);
            }
        }
    }
    (result, failed)
}

pub fn restore(
    place: &Place,
    snapshot_id: &str,
    mapping_id: &str,
    confirmed: &Confirmed,
    ctl: &Ctl,
    may_apply: &dyn Fn() -> Result<()>,
) -> Result<Restored> {
    let (staged, before) = prepare(place, snapshot_id, mapping_id, confirmed, ctl)?;
    ctl.check()?;
    may_apply()?;
    let record = journal_file(place.data_dir, &staged.journal.id);
    files::write_json(&record, &staged.journal)?;
    let never = std::sync::atomic::AtomicBool::new(false);
    let ctl = Ctl {
        cancel: &never,
        progress: ctl.progress,
    };
    let count = match apply(&staged.journal, usize::MAX, &ctl) {
        Ok(count) => count,
        Err(e) => {
            let (undone, failed) = undo(place.store, &staged.journal, &ctl);
            if let Some(failed) = failed {
                log::error!("A failed restore could not be undone completely: {failed:#}");
                bail!(
                    "{e:#}. {} files could not be put back yet. Close programs that use them, then choose Undo the restore.",
                    undone.left.len()
                );
            }
            remove_journal(&record)?;
            if undone.left.is_empty() {
                bail!("{e:#}. The files are as they were before.");
            }
            bail!(
                "{e:#}. Files changed by another program in the meantime were left alone: {}",
                undone.left.join(", ")
            );
        }
    };
    remove_journal(&record)?;
    drop(staged.dirs);
    Ok(Restored {
        restored: count,
        pre_restore_id: before,
    })
}

fn remove_journal(record: &Path) -> Result<()> {
    std::fs::remove_file(record).context("The restore record could not be removed")
}

pub fn recover(data_dir: &Path, store: &Store, id: &str, ctl: &Ctl) -> Result<Undone> {
    let journal = read_journal(data_dir, id)?;
    let never = std::sync::atomic::AtomicBool::new(false);
    let ctl = &Ctl {
        cancel: &never,
        progress: ctl.progress,
    };
    let dirs = StagingDirs(
        journal
            .roots
            .iter()
            .map(|r| PathBuf::from(&r.staging))
            .collect(),
    );
    let (undone, failed) = undo(store, &journal, ctl);
    if let Some(e) = failed {
        return Err(e.context("The restore could not be undone completely. Nothing else was changed; try again when the files aren't in use"));
    }
    remove_journal(&journal_file(data_dir, id))?;
    drop(dirs);
    Ok(undone)
}

pub fn keep(data_dir: &Path, id: &str) -> Result<()> {
    let journal = read_journal(data_dir, id)?;
    remove_journal(&journal_file(data_dir, id))?;
    drop(StagingDirs(
        journal
            .roots
            .iter()
            .map(|r| PathBuf::from(&r.staging))
            .collect(),
    ));
    Ok(())
}

#[cfg(test)]
#[path = "save_restore.tests.rs"]
mod tests;
