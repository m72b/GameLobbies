// Export and import of one save backup as a .zip: `manifest.json` plus `files/<folder id>/<path>`.
// An archive carries no machine paths. An import is untrusted input: the manifest is checked first
// (format, version, every path), the archive must hold exactly the listed files, each is read up to
// its listed size only and must match its hash, and everything lands in the store's `tmp` before it
// becomes a backup. Imported backups are pinned, get a new id, and touch no save folder.

use crate::db::Db;
use crate::save_backups::{self as backups, Meta, Reason, Snapshot, Store, TempDir};
use crate::save_files::{self as files, Ctl, Manifest, Phase};
use anyhow::{anyhow, bail, Context, Result};
use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::Path;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const MANIFEST: &str = "manifest.json";
const MAX_MANIFEST_BYTES: u64 = 64 * 1024 * 1024;

fn entry_name(root: &str, path: &str) -> String {
    format!("files/{root}/{path}")
}

struct Hashing<'a, 'b, R> {
    source: R,
    ctl: &'a Ctl<'b>,
    hasher: sha2::Sha256,
}

impl<R: Read> Read for Hashing<'_, '_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        use sha2::Digest;
        self.ctl
            .check()
            .map_err(|_| std::io::Error::other(files::Cancelled))?;
        let read = self.source.read(buffer)?;
        self.hasher.update(&buffer[..read]);
        Ok(read)
    }
}

pub fn export(store: &Store, id: &str, target: &Path, ctl: &Ctl) -> Result<()> {
    use sha2::Digest;
    let manifest = store.manifest(id)?;
    let total: u64 = manifest.files.iter().map(|f| f.size).sum();
    let parent = target
        .parent()
        .ok_or_else(|| anyhow!("Choose a file name for the export."))?;
    files::enough_space(files::free_space(parent), total, parent)?;
    let temp = parent.join(format!(".gamelobbies-export-{}.tmp", uuid::Uuid::new_v4()));
    let write = || -> Result<()> {
        let file = std::fs::File::create_new(&temp)
            .with_context(|| format!("{} could not be written", parent.display()))?;
        let mut zip = ZipWriter::new(file);
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .large_file(true);
        zip.start_file(MANIFEST, options)?;
        zip.write_all(&serde_json::to_vec_pretty(&manifest)?)?;
        let mut done = 0u64;
        for file in &manifest.files {
            (ctl.progress)(Phase::Copying, done, total);
            zip.start_file(entry_name(&file.root, &file.path), options)?;
            let source = std::fs::File::open(store.file(id, file))
                .with_context(|| format!("The backup's copy of {} is missing", file.path))?;
            let mut source = Hashing {
                source,
                ctl,
                hasher: sha2::Sha256::new(),
            };
            let size = match std::io::copy(&mut source, &mut zip) {
                Ok(size) => size,
                Err(e) => {
                    ctl.check()?;
                    return Err(e.into());
                }
            };
            if size != file.size || files::hex(&source.hasher.finalize()) != file.sha256 {
                bail!("The backup's copy of {} is damaged.", file.path);
            }
            done += size;
        }
        zip.finish()?.sync_all()?;
        files::rename(&temp, target)
            .with_context(|| format!("{} could not be written", target.display()))
    };
    let result = write();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

pub struct Imported {
    pub snapshot: Snapshot,
    pub origin: files::ManifestGame,
}

pub fn import(
    db: &Db,
    store: &Store,
    archive: &Path,
    game_id: &str,
    title: &str,
    ctl: &Ctl,
) -> Result<Imported> {
    (ctl.progress)(Phase::Checking, 0, 0);
    let file = std::fs::File::open(archive)
        .with_context(|| format!("{} could not be opened", archive.display()))?;
    let mut zip =
        ZipArchive::new(file).map_err(|_| anyhow!("This is not a readable .zip file."))?;
    if zip.len() > files::MAX_FILES + 1 {
        bail!("The archive has too many files.");
    }
    let manifest: Manifest = {
        let entry = zip
            .by_name(MANIFEST)
            .map_err(|_| anyhow!("This is not a GameLobbies save backup."))?;
        let mut bytes = Vec::new();
        entry
            .take(MAX_MANIFEST_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| anyhow!("The backup's file list is damaged."))?;
        if bytes.len() as u64 > MAX_MANIFEST_BYTES {
            bail!("The backup's file list is too large.");
        }
        files::parse_manifest(&bytes)?
    };
    let expected: HashSet<String> = manifest
        .files
        .iter()
        .map(|f| entry_name(&f.root, &f.path))
        .chain([MANIFEST.to_string()])
        .collect();
    let names: HashSet<String> = zip
        .file_names()
        .map(|name| name.map(|n| n.into_owned()))
        .collect::<std::result::Result<_, _>>()
        .map_err(|_| anyhow!("The archive has a file name that can't be read."))?;
    if zip.len() != expected.len() || !expected.iter().all(|n| names.contains(n)) {
        bail!("The archive's files don't match its list, so it was not imported.");
    }
    let total: u64 = manifest.files.iter().map(|f| f.size).sum();
    files::enough_space(files::free_space(&store.dir), total, &store.dir)?;
    let temp = TempDir::new(store)?;
    let mut done = 0u64;
    for file in &manifest.files {
        let entry = zip
            .by_name(&entry_name(&file.root, &file.path))
            .map_err(|_| anyhow!("{} could not be read from the archive.", file.path))?;
        if !entry.is_file() {
            bail!("The archive's files don't match its list, so it was not imported.");
        }
        let (size, hash) = files::write_stream(
            entry,
            &backups::data_file(&temp.0, &file.root, &file.path),
            file.time(),
            file.size,
            ctl,
            &mut |n| {
                done += n;
                (ctl.progress)(Phase::Copying, done.min(total), total);
            },
        )?;
        if size != file.size || hash != file.sha256 {
            bail!(
                "{} is damaged in the archive, so it was not imported.",
                file.path
            );
        }
    }
    let origin = manifest.game.clone();
    let manifest = Manifest {
        snapshot_id: uuid::Uuid::new_v4().to_string(),
        reason: Reason::Import.as_str().into(),
        ..manifest
    };
    backups::verify(&temp.0, &manifest, ctl)?;
    let snapshot = backups::keep(
        db,
        store,
        &temp,
        &manifest,
        Meta {
            game_id,
            title,
            mapping_id: None,
            route_key: None,
            route_label: None,
            reason: Reason::Import,
            pinned: true,
        },
    )?;
    Ok(Imported { snapshot, origin })
}

#[cfg(test)]
#[path = "save_archive.tests.rs"]
mod tests;
