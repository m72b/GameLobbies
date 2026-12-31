// GameCube disc hashing: partition header plus the segments of the boot DOL.

use super::io::{be32, feed, finish, read_exact_at, FileInput, Order};
use super::Unhashable;
use md5::{Digest, Md5};
use std::path::Path;

const MAGIC: u32 = 0xC233_9F3D;
const BASE_HEADER: u32 = 0x2440;
const MAX_HEADER: u32 = 0x10_0000;
const MAX_SEGMENT_BYTES: u64 = 128 * 1024 * 1024;

pub(super) fn hash(
    path: &Path,
    ext: &str,
    cancelled: &dyn Fn() -> bool,
) -> Result<String, Unhashable> {
    if ext != ".iso" && ext != ".gcm" {
        return Err(Unhashable::Format);
    }
    let mut input = FileInput::open(path)?;
    if be32(&read_exact_at(&mut input, 0x1C, 4)?) != MAGIC {
        return Err(Unhashable::Damaged);
    }
    let sizes = read_exact_at(&mut input, u64::from(BASE_HEADER) + 0x14, 8)?;
    let header = BASE_HEADER
        .wrapping_add(0x20)
        .wrapping_add(be32(&sizes))
        .wrapping_add(be32(&sizes[4..]))
        .min(MAX_HEADER);
    if header < 0x424 {
        return Err(Unhashable::Damaged);
    }
    let mut md5 = Md5::new();
    feed(
        &mut md5,
        &mut input,
        0,
        u64::from(header),
        Order::Plain,
        cancelled,
    )?;
    let dol = u64::from(be32(&read_exact_at(&mut input, 0x420, 4)?));
    let table = read_exact_at(&mut input, dol, 0xD8)?;
    let mut total = 0u64;
    for ix in 0..18 {
        let offset = u64::from(be32(&table[ix * 4..]));
        let size = u64::from(be32(&table[0x90 + ix * 4..]));
        if size == 0 {
            continue;
        }
        total += size;
        if total > MAX_SEGMENT_BYTES {
            return Err(Unhashable::TooLarge);
        }
        feed(&mut md5, &mut input, offset, size, Order::Plain, cancelled)?;
    }
    Ok(finish(md5))
}

#[cfg(test)]
#[path = "gc.tests.rs"]
mod tests;
