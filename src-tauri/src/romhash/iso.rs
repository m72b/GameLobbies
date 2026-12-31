// ISO9660 lookups and file hashing on a disc track, following the lookup rules of rc_hash.

use super::io::{check, le16, le24, le32, MAX_HASH_BYTES};
use super::track::Track;
use super::Unhashable;
use md5::{Digest, Md5};

const SECTOR: usize = 2048;
const MAX_DIRECTORY_SECTORS: u32 = 1024;
const MAX_DEPTH: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Found {
    pub(super) lba: u32,
    pub(super) size: u32,
}

fn read_sector(track: &mut Track, lba: i64) -> Result<Option<Vec<u8>>, Unhashable> {
    let mut sector = track.read(lba, SECTOR)?;
    if sector.is_empty() {
        return Ok(None);
    }
    sector.resize(SECTOR, 0);
    Ok(Some(sector))
}

fn record_matches(sector: &[u8], at: usize, name: &[u8]) -> bool {
    let end = at + 33 + name.len();
    if end > SECTOR {
        return false;
    }
    let by_length = usize::from(sector[at + 32]) == name.len();
    (by_length || sector.get(end) == Some(&b';')) && sector[at + 33..end].eq_ignore_ascii_case(name)
}

fn scan(
    track: &mut Track,
    mut lba: i64,
    mut sectors: u32,
    name: &[u8],
    cancelled: &dyn Fn() -> bool,
) -> Result<Option<Found>, Unhashable> {
    let Some(mut sector) = read_sector(track, lba)? else {
        return Ok(None);
    };
    loop {
        let mut at = 0usize;
        while at < SECTOR && sector[at] != 0 {
            if record_matches(&sector, at, name) {
                return Ok(Some(Found {
                    lba: le24(&sector[at + 2..]),
                    size: le32(&sector[at + 10..]),
                }));
            }
            at += usize::from(sector[at]);
        }
        if sectors <= 1 {
            return Ok(None);
        }
        sectors -= 1;
        lba += 1;
        check(cancelled)?;
        match read_sector(track, lba)? {
            Some(next) => sector = next,
            None => return Ok(None),
        }
    }
}

pub(super) fn find_file(
    track: &mut Track,
    path: &[u8],
    cancelled: &dyn Fn() -> bool,
) -> Result<Option<Found>, Unhashable> {
    let path = path.strip_prefix(b"\\").unwrap_or(path);
    let parts: Vec<&[u8]> = path.split(|b| *b == b'\\').collect();
    if parts.len() > MAX_DEPTH {
        return Ok(None);
    }
    let volume = track.read(track.start() + 16, 256)?;
    if volume.len() < 256 {
        return Ok(None);
    }
    let block = le16(&volume[128..]);
    let sectors = le32(&volume[156 + 10..])
        .checked_div(block)
        .map_or(1, |n| n.min(MAX_DIRECTORY_SECTORS));
    let mut lba = i64::from(le24(&volume[156 + 2..]));
    let mut sectors = sectors;
    let mut found = None;
    for part in parts {
        check(cancelled)?;
        let Some(entry) = scan(track, lba, sectors, part, cancelled)? else {
            return Ok(None);
        };
        lba = i64::from(entry.lba);
        sectors = 0;
        found = Some(entry);
    }
    Ok(found)
}

pub(super) fn hash_file(
    md5: &mut Md5,
    track: &mut Track,
    found: Found,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), Unhashable> {
    let mut remaining = u64::from(found.size).min(MAX_HASH_BYTES);
    let mut lba = i64::from(found.lba);
    let first = track.read(lba, SECTOR)?;
    if first.len() < SECTOR {
        return Err(Unhashable::Damaged);
    }
    let take = remaining.min(SECTOR as u64) as usize;
    md5.update(&first[..take]);
    remaining -= take as u64;
    while remaining > 0 {
        check(cancelled)?;
        lba += 1;
        let want = remaining.min(SECTOR as u64) as usize;
        let data = track.read(lba, want)?;
        if data.len() < want {
            return Err(Unhashable::Damaged);
        }
        md5.update(&data);
        remaining -= want as u64;
    }
    Ok(())
}

#[cfg(test)]
#[path = "iso.tests.rs"]
mod tests;
