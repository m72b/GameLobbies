// File handling for save backups: listing, copying with hashes, path rules and the manifest.
// Links and junctions are never followed (`FileType::is_symlink` covers both; OneDrive placeholders
// are ordinary files). A folder that can't be read fails the whole operation, so a partial listing
// is never taken for a complete one. Paths in a manifest are relative, use `/`, and are checked by
// `check_relative` before they are joined to a folder; `inspect_target` checks the real folders on
// the way to a file again before every write. Copies are written under a new name, flushed and
// hashed while they are written.

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const MAX_FILES: usize = 50_000;
pub const MAX_BYTES: u64 = 20 * 1024 * 1024 * 1024;
pub const MAX_ROOTS: usize = 8;
pub const MAX_EXCLUSIONS: usize = 50;
const MAX_EXCLUSION_CHARS: usize = 200;
const MAX_RELATIVE_CHARS: usize = 1_024;
const MAX_DEPTH: usize = 64;
const SPACE_MARGIN: u64 = 64 * 1024 * 1024;
const BUFFER: usize = 256 * 1024;
pub const STAGING_PREFIX: &str = ".gamelobbies-restore-";
pub const FORMAT: &str = "gamelobbies-save-backup";
pub const VERSION: u32 = 1;

#[derive(Debug)]
pub struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Cancelled.")
    }
}

impl std::error::Error for Cancelled {}

#[derive(Debug)]
pub struct TooLarge(String);

impl std::fmt::Display for TooLarge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for TooLarge {}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Checking,
    Copying,
    Verifying,
    Applying,
}

pub struct Ctl<'a> {
    pub cancel: &'a AtomicBool,
    pub progress: &'a (dyn Fn(Phase, u64, u64) + Sync),
}

impl Ctl<'_> {
    pub fn check(&self) -> Result<()> {
        if self.cancel.load(Ordering::SeqCst) {
            return Err(Cancelled.into());
        }
        Ok(())
    }

    pub fn pause(&self, time: Duration) -> Result<()> {
        let until = std::time::Instant::now() + time;
        while std::time::Instant::now() < until {
            self.check()?;
            std::thread::sleep(Duration::from_millis(50).min(time));
        }
        self.check()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub path: String,
    pub size: u64,
    pub modified: SystemTime,
}

pub fn millis(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}

pub fn fold(path: &str) -> String {
    path.to_lowercase()
}

pub fn is_link(meta: &std::fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

#[derive(Debug, Default)]
pub struct Listing {
    pub files: Vec<Found>,
    pub links: usize,
}

pub fn list_files(root: &Path, ctl: &Ctl) -> Result<Listing> {
    let meta = std::fs::symlink_metadata(root)
        .with_context(|| format!("The folder {} could not be read", root.display()))?;
    if is_link(&meta) {
        bail!(
            "{} is a link to another folder. Choose the real folder instead.",
            root.display()
        );
    }
    if !meta.is_dir() {
        bail!("{} is not a folder.", root.display());
    }
    let mut stack: Vec<(PathBuf, String, usize)> = vec![(root.to_path_buf(), String::new(), 0)];
    let mut found = Vec::new();
    let mut links = 0;
    let mut bytes = 0u64;
    while let Some((dir, prefix, depth)) = stack.pop() {
        ctl.check()?;
        if depth > MAX_DEPTH {
            bail!("{} has too many nested folders.", root.display());
        }
        let entries = std::fs::read_dir(&dir)
            .with_context(|| format!("The folder {} could not be read", dir.display()))?;
        for entry in entries {
            let entry =
                entry.with_context(|| format!("The folder {} could not be read", dir.display()))?;
            let path = entry.path();
            let name = entry.file_name();
            let name = name
                .to_str()
                .ok_or_else(|| anyhow!("{} has a name that can't be stored.", path.display()))?;
            if name.starts_with(STAGING_PREFIX) {
                continue;
            }
            let meta = std::fs::symlink_metadata(&path)
                .with_context(|| format!("{} could not be read", path.display()))?;
            if is_link(&meta) {
                links += 1;
                continue;
            }
            let relative = format!("{prefix}{name}");
            if meta.is_dir() {
                stack.push((path, format!("{relative}/"), depth + 1));
                continue;
            }
            bytes = bytes.saturating_add(meta.len());
            found.push(Found {
                path: relative,
                size: meta.len(),
                modified: meta.modified().unwrap_or(UNIX_EPOCH),
            });
            if found.len() > MAX_FILES || bytes > MAX_BYTES {
                return Err(TooLarge(format!(
                    "{} is too large for a save folder (more than {MAX_FILES} files or {} GB). Choose the folder that holds only the saves.",
                    root.display(),
                    MAX_BYTES / (1024 * 1024 * 1024)
                ))
                .into());
            }
        }
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(Listing {
        files: found,
        links,
    })
}

fn reserved(segment: &str) -> bool {
    let stem = segment
        .split('.')
        .next()
        .unwrap_or_default()
        .trim()
        .to_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }
    let mut chars = stem.chars();
    let device: String = chars.by_ref().take(3).collect();
    let rest: Vec<char> = chars.collect();
    (device == "COM" || device == "LPT")
        && rest.len() == 1
        && (rest[0].is_ascii_digit() || matches!(rest[0], '¹' | '²' | '³'))
}

pub fn check_relative(path: &str) -> Result<()> {
    let bad = || anyhow!("The backup contains a file path that isn't allowed.");
    if path.is_empty() || path.chars().count() > MAX_RELATIVE_CHARS {
        return Err(bad());
    }
    let mut segments = 0;
    for segment in path.split('/') {
        segments += 1;
        if segment.is_empty()
            || segments > MAX_DEPTH + 1
            || segment.ends_with(['.', ' '])
            || segment.chars().any(|c| {
                c.is_control() || matches!(c, '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
            })
            || reserved(segment)
        {
            return Err(bad());
        }
    }
    Ok(())
}

pub fn join(root: &Path, relative: &str) -> PathBuf {
    let mut path = root.to_path_buf();
    for segment in relative.split('/') {
        path.push(segment);
    }
    path
}

pub fn inspect_target(root: &Path, relative: &str) -> Result<Option<std::fs::Metadata>> {
    check_relative(relative)?;
    let segments: Vec<&str> = relative.split('/').collect();
    let mut path = root.to_path_buf();
    for (i, segment) in std::iter::once(None)
        .chain(segments.iter().map(Some))
        .enumerate()
    {
        if let Some(segment) = segment {
            path.push(segment);
        }
        let last = i == segments.len();
        let meta = match std::fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => {
                return Err(e).with_context(|| format!("{} could not be read", path.display()))
            }
        };
        if is_link(&meta) {
            bail!(
                "{} is a link. GameLobbies doesn't restore through links.",
                path.display()
            );
        }
        if last {
            if !meta.is_file() {
                bail!("A folder named {} is where a file belongs.", path.display());
            }
            return Ok(Some(meta));
        }
        if !meta.is_dir() {
            bail!("A file named {} is where a folder belongs.", path.display());
        }
    }
    Ok(None)
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn pump(
    mut source: impl Read,
    mut sink: Option<&mut std::fs::File>,
    ctl: &Ctl,
    step: &mut dyn FnMut(u64),
    max: u64,
) -> Result<(u64, String)> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; BUFFER];
    let mut total = 0u64;
    loop {
        ctl.check()?;
        let read = match source.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        };
        total += read as u64;
        if total > max {
            bail!("The file is larger than expected.");
        }
        hasher.update(&buffer[..read]);
        if let Some(file) = sink.as_deref_mut() {
            file.write_all(&buffer[..read])?;
        }
        step(read as u64);
    }
    Ok((total, hex(&hasher.finalize())))
}

fn open_bounded(path: &Path) -> Result<std::io::Take<std::fs::File>> {
    let file = std::fs::File::open(path)
        .with_context(|| format!("{} could not be opened", path.display()))?;
    let size = file
        .metadata()
        .with_context(|| format!("{} could not be read", path.display()))?
        .len();
    Ok(file.take(size.saturating_add(1)))
}

pub fn hash_file(path: &Path, ctl: &Ctl) -> Result<(u64, String)> {
    let file = open_bounded(path)?;
    pump(file, None, ctl, &mut |_| {}, u64::MAX)
        .with_context(|| format!("{} could not be read", path.display()))
}

pub fn write_stream(
    source: impl Read,
    target: &Path,
    modified: Option<SystemTime>,
    max: u64,
    ctl: &Ctl,
    step: &mut dyn FnMut(u64),
) -> Result<(u64, String)> {
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("The folder {} could not be created", parent.display()))?;
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(target)
        .with_context(|| format!("{} could not be written", target.display()))?;
    let copied = pump(source, Some(&mut file), ctl, step, max)?;
    if let Some(modified) = modified {
        let _ = file.set_modified(modified);
    }
    file.sync_all()
        .with_context(|| format!("{} could not be written", target.display()))?;
    Ok(copied)
}

pub fn copy_file(
    source: &Path,
    target: &Path,
    modified: Option<SystemTime>,
    ctl: &Ctl,
    step: &mut dyn FnMut(u64),
) -> Result<(u64, String)> {
    let file = open_bounded(source)?;
    write_stream(file, target, modified, u64::MAX, ctl, step)
        .with_context(|| format!("{} could not be copied", source.display()))
}

pub fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut tries = 0;
    loop {
        match std::fs::rename(from, to) {
            Err(e) if tries < 5 && e.kind() != std::io::ErrorKind::NotFound => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(100 * tries));
            }
            done => return done,
        }
    }
}

pub fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let parent = path.parent().ok_or_else(|| anyhow!("Invalid path."))?;
    std::fs::create_dir_all(parent)?;
    let temp = parent.join(format!("{}.tmp", uuid::Uuid::new_v4()));
    let written = std::fs::File::create_new(&temp).and_then(|mut f| {
        f.write_all(&serde_json::to_vec(value)?)?;
        f.sync_all()
    });
    if let Err(e) = written.and_then(|()| rename(&temp, path)) {
        let _ = std::fs::remove_file(&temp);
        return Err(e).with_context(|| format!("{} could not be written", path.display()));
    }
    Ok(())
}

pub fn read_limited(path: &Path, max: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(max + 1).read_to_end(&mut bytes))
        .with_context(|| format!("{} could not be read", path.display()))?;
    if bytes.len() as u64 > max {
        bail!("{} is too large.", path.display());
    }
    Ok(bytes)
}

#[cfg(windows)]
pub fn free_space(path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let existing = path.ancestors().find(|p| p.is_dir())?;
    let mut wide: Vec<u16> = existing.as_os_str().encode_wide().collect();
    if wide.last() != Some(&(b'\\' as u16)) {
        wide.push(b'\\' as u16);
    }
    wide.push(0);
    let mut free = 0u64;
    // SAFETY: a null-terminated path and one valid out pointer; the other two may be null.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(free)
}

#[cfg(not(windows))]
pub fn free_space(_path: &Path) -> Option<u64> {
    None
}

pub fn enough_space(free: Option<u64>, needed: u64, place: &Path) -> Result<()> {
    let needed = needed.saturating_add(SPACE_MARGIN);
    match free {
        Some(free) if free < needed => bail!(
            "Not enough free space on the drive of {}: {} MB are needed and {} MB are free.",
            place.display(),
            needed.div_ceil(1024 * 1024),
            free / (1024 * 1024)
        ),
        _ => Ok(()),
    }
}

fn wildcard(pattern: &[char], text: &[char]) -> bool {
    let (mut p, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, t));
            p += 1;
        } else if p < pattern.len() && pattern[p] == text[t] {
            p += 1;
            t += 1;
        } else if let Some((sp, st)) = star {
            p = sp + 1;
            t = st + 1;
            star = Some((sp, st + 1));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

pub fn name_matches(pattern: &str, name: &str) -> bool {
    let chars = |text: &str| fold(text).chars().collect::<Vec<_>>();
    wildcard(&chars(pattern), &chars(name))
}

pub fn clean_exclusions(raw: &[String]) -> Result<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for rule in raw {
        let rule = rule.trim().replace('\\', "/");
        let rule = rule.trim_matches('/').to_string();
        if rule.is_empty() || out.contains(&rule) {
            continue;
        }
        if rule.chars().count() > MAX_EXCLUSION_CHARS || rule.chars().any(char::is_control) {
            bail!("An exclusion is too long or contains invalid characters.");
        }
        if rule.chars().all(|c| matches!(c, '*' | '/' | '.')) {
            bail!("The exclusion \"{rule}\" would leave out everything.");
        }
        out.push(rule);
    }
    if out.len() > MAX_EXCLUSIONS {
        bail!("At most {MAX_EXCLUSIONS} exclusions can be set.");
    }
    Ok(out)
}

pub fn excluded(rules: &[String], relative: &str) -> bool {
    let path = fold(relative);
    let segments: Vec<&str> = path.split('/').collect();
    rules.iter().any(|rule| {
        let rule: Vec<char> = fold(rule).chars().collect();
        if rule.contains(&'/') {
            (1..=segments.len()).any(|n| {
                let part: Vec<char> = segments[..n].join("/").chars().collect();
                wildcard(&rule, &part)
            })
        } else {
            segments
                .iter()
                .any(|s| wildcard(&rule, &s.chars().collect::<Vec<_>>()))
        }
    })
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ManifestFile {
    pub root: String,
    pub path: String,
    pub size: u64,
    pub sha256: String,
    pub modified: i64,
}

impl ManifestFile {
    pub fn key(&self) -> (String, String) {
        (self.root.clone(), fold(&self.path))
    }

    pub fn time(&self) -> Option<SystemTime> {
        u64::try_from(self.modified)
            .ok()
            .filter(|ms| *ms > 0)
            .and_then(|ms| UNIX_EPOCH.checked_add(Duration::from_millis(ms)))
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ManifestRoot {
    pub id: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ManifestGame {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_id: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub format: String,
    pub version: u32,
    pub snapshot_id: String,
    pub created_at: i64,
    pub reason: String,
    pub game: ManifestGame,
    pub roots: Vec<ManifestRoot>,
    pub files: Vec<ManifestFile>,
    pub fingerprint: String,
}

pub fn fingerprint(files: &[ManifestFile]) -> String {
    let mut lines: Vec<String> = files
        .iter()
        .map(|f| format!("{}\0{}\0{}\0{}\n", f.root, f.path, f.size, f.sha256))
        .collect();
    lines.sort();
    let mut hasher = Sha256::new();
    for line in lines {
        hasher.update(line.as_bytes());
    }
    hex(&hasher.finalize())
}

pub fn valid_root_id(id: &str) -> bool {
    (1..=32).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !id.starts_with('-')
        && !reserved(id)
}

pub fn valid_id(id: &str) -> bool {
    id.len() == 36 && uuid::Uuid::parse_str(id).is_ok_and(|u| u.hyphenated().to_string() == id)
}

pub fn parse_manifest(bytes: &[u8]) -> Result<Manifest> {
    #[derive(Deserialize)]
    struct Head {
        format: Option<String>,
        version: Option<u64>,
    }
    let head: Head =
        serde_json::from_slice(bytes).map_err(|_| anyhow!("The backup's file list is damaged."))?;
    if head.format.as_deref() != Some(FORMAT) {
        bail!("This is not a GameLobbies save backup.");
    }
    match head.version {
        Some(v) if v == u64::from(VERSION) => {}
        Some(v) if v > u64::from(VERSION) => {
            bail!("This backup was made by a newer version of GameLobbies. Update first.")
        }
        _ => bail!("This backup's version isn't supported."),
    }
    let manifest: Manifest =
        serde_json::from_slice(bytes).map_err(|_| anyhow!("The backup's file list is damaged."))?;
    check_manifest(&manifest)?;
    Ok(manifest)
}

pub fn check_manifest(manifest: &Manifest) -> Result<()> {
    if !valid_id(&manifest.snapshot_id) {
        bail!("The backup's file list is damaged.");
    }
    let roots: HashSet<&str> = manifest.roots.iter().map(|r| r.id.as_str()).collect();
    if roots.is_empty()
        || roots.len() != manifest.roots.len()
        || roots.len() > MAX_ROOTS
        || !roots.iter().all(|id| valid_root_id(id))
    {
        bail!("The backup's folder list is invalid.");
    }
    if manifest.files.is_empty() || manifest.files.len() > MAX_FILES {
        bail!("The backup has no files or too many files.");
    }
    let mut seen: HashSet<(String, String)> = HashSet::new();
    let mut bytes = 0u64;
    for file in &manifest.files {
        check_relative(&file.path)?;
        bytes = bytes.saturating_add(file.size);
        if !roots.contains(file.root.as_str())
            || file.sha256.len() != 64
            || !file
                .sha256
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            bail!("The backup's file list is damaged.");
        }
        if !seen.insert(file.key()) {
            bail!("The backup lists the same file twice.");
        }
    }
    if bytes > MAX_BYTES {
        bail!("The backup is too large.");
    }
    for (root, path) in &seen {
        for (i, _) in path.match_indices('/') {
            if seen.contains(&(root.clone(), path[..i].to_string())) {
                bail!("The backup lists a file and a folder with the same name.");
            }
        }
    }
    if fingerprint(&manifest.files) != manifest.fingerprint {
        bail!("The backup's file list is damaged.");
    }
    Ok(())
}

pub fn by_key(files: &[ManifestFile]) -> HashMap<(String, String), &ManifestFile> {
    files.iter().map(|f| (f.key(), f)).collect()
}

#[cfg(test)]
#[path = "save_files.tests.rs"]
mod tests;
