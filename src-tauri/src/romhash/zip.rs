// Minimal zip reader that pulls the one ROM entry out of an archive, with hard limits.

use super::io::{check, read_exact_at, FileInput, Input, MemInput, CHUNK, MAX_HASH_BYTES};
use super::Unhashable;
use std::cell::Cell;
use std::io::Read;
use std::path::Path;

const EOCD_SIGNATURE: [u8; 4] = [0x50, 0x4b, 0x05, 0x06];
const ZIP64_LOCATOR_SIGNATURE: [u8; 4] = [0x50, 0x4b, 0x06, 0x07];
const CENTRAL_SIGNATURE: [u8; 4] = [0x50, 0x4b, 0x01, 0x02];
const LOCAL_SIGNATURE: [u8; 4] = [0x50, 0x4b, 0x03, 0x04];
const EOCD_LEN: usize = 22;
const MAX_COMMENT: usize = 65_535;
const MAX_DIRECTORY: u64 = 8 * 1024 * 1024;

struct Entry {
    name: String,
    flags: u16,
    method: u16,
    crc: u32,
    compressed: u64,
    size: u64,
    offset: u64,
}

struct Section<'a> {
    input: &'a mut FileInput,
    pos: u64,
    end: u64,
    cancelled: &'a dyn Fn() -> bool,
    stopped: &'a Cell<bool>,
    failed: &'a Cell<bool>,
}

impl Read for Section<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if (self.cancelled)() {
            self.stopped.set(true);
            return Err(std::io::Error::other("cancelled"));
        }
        let want = buf.len().min(CHUNK).min((self.end - self.pos) as usize);
        if want == 0 {
            return Ok(0);
        }
        match self.input.read_at(self.pos, &mut buf[..want]) {
            Ok(n) => {
                self.pos += n as u64;
                Ok(n)
            }
            Err(_) => {
                self.failed.set(true);
                Err(std::io::Error::other("unreadable"))
            }
        }
    }
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn find_eocd(tail: &[u8]) -> Option<usize> {
    if tail.len() < EOCD_LEN {
        return None;
    }
    (0..=tail.len() - EOCD_LEN).rev().find(|&at| {
        tail[at..at + 4] == EOCD_SIGNATURE
            && at + EOCD_LEN + usize::from(u16_at(tail, at + 20)) <= tail.len()
    })
}

fn read_directory(input: &mut FileInput) -> Result<Vec<Entry>, Unhashable> {
    let size = input.size();
    if size < EOCD_LEN as u64 {
        return Err(Unhashable::Format);
    }
    let tail_len = size.min((EOCD_LEN + MAX_COMMENT) as u64) as usize;
    let tail_start = size - tail_len as u64;
    let tail = read_exact_at(input, tail_start, tail_len)?;
    let at = find_eocd(&tail).ok_or(Unhashable::Format)?;
    if at >= 20 && tail[at - 20..at - 16] == ZIP64_LOCATOR_SIGNATURE {
        return Err(Unhashable::Format);
    }
    let disk = u16_at(&tail, at + 4);
    let directory_disk = u16_at(&tail, at + 6);
    let entries_here = u16_at(&tail, at + 8);
    let entries = u16_at(&tail, at + 10);
    let directory_size = u32_at(&tail, at + 12);
    let directory_offset = u32_at(&tail, at + 16);
    if disk != 0 || directory_disk != 0 || entries_here != entries {
        return Err(Unhashable::Format);
    }
    if entries == u16::MAX || directory_size == u32::MAX || directory_offset == u32::MAX {
        return Err(Unhashable::Format);
    }
    if u64::from(directory_size) > MAX_DIRECTORY {
        return Err(Unhashable::TooLarge);
    }
    let directory_end = u64::from(directory_offset) + u64::from(directory_size);
    if directory_end > tail_start + at as u64 {
        return Err(Unhashable::Damaged);
    }
    let directory = read_exact_at(input, u64::from(directory_offset), directory_size as usize)?;
    let mut out = Vec::new();
    let mut cursor = 0usize;
    for _ in 0..entries {
        let head = directory
            .get(cursor..cursor + 46)
            .ok_or(Unhashable::Damaged)?;
        if head[..4] != CENTRAL_SIGNATURE {
            return Err(Unhashable::Damaged);
        }
        let name_len = usize::from(u16_at(head, 28));
        let extra_len = usize::from(u16_at(head, 30));
        let comment_len = usize::from(u16_at(head, 32));
        let name_bytes = directory
            .get(cursor + 46..cursor + 46 + name_len)
            .ok_or(Unhashable::Damaged)?;
        let next = cursor + 46 + name_len + extra_len + comment_len;
        if next > directory.len() {
            return Err(Unhashable::Damaged);
        }
        let compressed = u32_at(head, 20);
        let uncompressed = u32_at(head, 24);
        if u16_at(head, 34) != 0 || compressed == u32::MAX || uncompressed == u32::MAX {
            return Err(Unhashable::Format);
        }
        out.push(Entry {
            name: String::from_utf8_lossy(name_bytes).into_owned(),
            flags: u16_at(head, 8),
            method: u16_at(head, 10),
            crc: u32_at(head, 16),
            compressed: u64::from(compressed),
            size: u64::from(uncompressed),
            offset: u64::from(u32_at(head, 42)),
        });
        cursor = next;
    }
    Ok(out)
}

fn is_candidate(entry: &Entry, extensions: &[&str]) -> bool {
    let name = entry.name.replace('\\', "/");
    if name.ends_with('/') || name.starts_with("__MACOSX/") {
        return false;
    }
    let file = name.rsplit('/').next().unwrap_or("");
    if file.starts_with("._") {
        return false;
    }
    crate::catalog::extension_of(file)
        .is_some_and(|ext| ext != ".zip" && ext != ".7z" && extensions.iter().any(|e| *e == ext))
}

pub(super) fn extract(
    path: &Path,
    system: &str,
    cancelled: &dyn Fn() -> bool,
) -> Result<MemInput, Unhashable> {
    let extensions = crate::catalog::system(system)
        .map(|s| s.extensions)
        .ok_or(Unhashable::System)?;
    let mut input = FileInput::open(path)?;
    let entries = read_directory(&mut input)?;
    check(cancelled)?;
    let mut matches = entries.iter().filter(|e| is_candidate(e, extensions));
    let entry = matches.next().ok_or(Unhashable::Format)?;
    if matches.next().is_some() {
        return Err(Unhashable::Format);
    }
    if entry.flags & 0x41 != 0 || !matches!(entry.method, 0 | 8) {
        return Err(Unhashable::Format);
    }
    let head = read_exact_at(&mut input, entry.offset, 30)?;
    if head[..4] != LOCAL_SIGNATURE {
        return Err(Unhashable::Damaged);
    }
    let data_start =
        entry.offset + 30 + u64::from(u16_at(&head, 26)) + u64::from(u16_at(&head, 28));
    let data_end = data_start
        .checked_add(entry.compressed)
        .ok_or(Unhashable::Damaged)?;
    if data_end > input.size() {
        return Err(Unhashable::Damaged);
    }
    let want = entry.size.min(MAX_HASH_BYTES);
    let complete = want == entry.size;
    let mut crc = flate2::Crc::new();
    let mut out: Vec<u8> = Vec::new();
    let mut buf = vec![0u8; CHUNK];

    if entry.method == 0 {
        if entry.compressed != entry.size {
            return Err(Unhashable::Damaged);
        }
        while (out.len() as u64) < want {
            check(cancelled)?;
            let take = (want - out.len() as u64).min(CHUNK as u64) as usize;
            let n = input.read_at(data_start + out.len() as u64, &mut buf[..take])?;
            if n < take {
                return Err(Unhashable::Unreadable);
            }
            crc.update(&buf[..take]);
            out.extend_from_slice(&buf[..take]);
        }
    } else {
        let stopped = Cell::new(false);
        let failed = Cell::new(false);
        let section = Section {
            input: &mut input,
            pos: data_start,
            end: data_end,
            cancelled,
            stopped: &stopped,
            failed: &failed,
        };
        let mut decoder = flate2::read::DeflateDecoder::new(section);
        let fail = |stopped: &Cell<bool>, failed: &Cell<bool>| {
            if stopped.get() {
                Unhashable::Cancelled
            } else if failed.get() {
                Unhashable::Unreadable
            } else {
                Unhashable::Damaged
            }
        };
        while (out.len() as u64) < want {
            check(cancelled)?;
            let take = (want - out.len() as u64).min(CHUNK as u64) as usize;
            match decoder.read(&mut buf[..take]) {
                Ok(0) => return Err(Unhashable::Damaged),
                Ok(n) => {
                    crc.update(&buf[..n]);
                    out.extend_from_slice(&buf[..n]);
                }
                Err(_) => return Err(fail(&stopped, &failed)),
            }
        }
        if complete {
            let mut extra = [0u8; 1];
            match decoder.read(&mut extra) {
                Ok(0) => {}
                Ok(_) => return Err(Unhashable::Damaged),
                Err(_) => return Err(fail(&stopped, &failed)),
            }
        }
    }
    if complete && crc.sum() != entry.crc {
        return Err(Unhashable::Damaged);
    }
    Ok(MemInput::new(out))
}

#[cfg(test)]
#[path = "zip.tests.rs"]
mod tests;
