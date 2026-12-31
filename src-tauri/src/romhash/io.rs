// Bounded, cancellable reads of untrusted ROM files and the md5 helpers on top of them.

use super::Unhashable;
use md5::{Digest, Md5};
use std::fs::File;
use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::path::Path;

pub(super) const MAX_HASH_BYTES: u64 = 64 * 1024 * 1024;
pub(super) const CHUNK: usize = 64 * 1024;

pub(super) trait Input {
    fn size(&self) -> u64;
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<usize, Unhashable>;
}

pub(super) struct FileInput {
    file: File,
    size: u64,
}

pub(super) struct MemInput {
    data: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Order {
    Plain,
    Swap16,
    Reverse32,
}

pub(super) fn check(cancelled: &dyn Fn() -> bool) -> Result<(), Unhashable> {
    if cancelled() {
        Err(Unhashable::Cancelled)
    } else {
        Ok(())
    }
}

pub(super) fn require_regular(path: &Path) -> Result<(), Unhashable> {
    let meta = std::fs::symlink_metadata(path).map_err(|_| Unhashable::Unreadable)?;
    if meta.file_type().is_file() {
        Ok(())
    } else {
        Err(Unhashable::Format)
    }
}

impl FileInput {
    pub(super) fn open(path: &Path) -> Result<Self, Unhashable> {
        require_regular(path)?;
        let file = File::open(path).map_err(|_| Unhashable::Unreadable)?;
        let meta = file.metadata().map_err(|_| Unhashable::Unreadable)?;
        if !meta.is_file() {
            return Err(Unhashable::Format);
        }
        Ok(Self {
            file,
            size: meta.len(),
        })
    }
}

impl Input for FileInput {
    fn size(&self) -> u64 {
        self.size
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<usize, Unhashable> {
        if offset >= self.size || buf.is_empty() {
            return Ok(0);
        }
        self.file
            .seek(SeekFrom::Start(offset))
            .map_err(|_| Unhashable::Unreadable)?;
        let mut done = 0;
        while done < buf.len() {
            match self.file.read(&mut buf[done..]) {
                Ok(0) => break,
                Ok(n) => done += n,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(_) => return Err(Unhashable::Unreadable),
            }
        }
        Ok(done)
    }
}

impl MemInput {
    pub(super) fn new(data: Vec<u8>) -> Self {
        Self { data }
    }
}

impl Input for MemInput {
    fn size(&self) -> u64 {
        self.data.len() as u64
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<usize, Unhashable> {
        let Ok(start) = usize::try_from(offset) else {
            return Ok(0);
        };
        if start >= self.data.len() {
            return Ok(0);
        }
        let n = buf.len().min(self.data.len() - start);
        buf[..n].copy_from_slice(&self.data[start..start + n]);
        Ok(n)
    }
}

pub(super) fn read_up_to(
    input: &mut dyn Input,
    offset: u64,
    len: usize,
) -> Result<Vec<u8>, Unhashable> {
    let mut buf = vec![0u8; len];
    let n = input.read_at(offset, &mut buf)?;
    buf.truncate(n);
    Ok(buf)
}

pub(super) fn read_exact_at(
    input: &mut dyn Input,
    offset: u64,
    len: usize,
) -> Result<Vec<u8>, Unhashable> {
    let buf = read_up_to(input, offset, len)?;
    if buf.len() == len {
        Ok(buf)
    } else {
        Err(Unhashable::Damaged)
    }
}

pub(super) fn feed(
    md5: &mut Md5,
    input: &mut dyn Input,
    start: u64,
    len: u64,
    order: Order,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), Unhashable> {
    let end = start.checked_add(len).ok_or(Unhashable::Damaged)?;
    if end > input.size() {
        return Err(Unhashable::Damaged);
    }
    let mut buf = vec![0u8; CHUNK.min(len as usize).max(1)];
    let mut done = 0u64;
    while done < len {
        check(cancelled)?;
        let want = (len - done).min(buf.len() as u64) as usize;
        let n = input.read_at(start + done, &mut buf[..want])?;
        if n < want {
            return Err(Unhashable::Unreadable);
        }
        match order {
            Order::Plain => {}
            Order::Swap16 => buf[..want]
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .for_each(|pair| pair.swap(0, 1)),
            Order::Reverse32 => buf[..want]
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .for_each(|word| word.reverse()),
        }
        md5.update(&buf[..want]);
        done += want as u64;
    }
    Ok(())
}

pub(super) fn finish(md5: Md5) -> String {
    md5.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

pub(super) fn hash_bytes(parts: &[&[u8]]) -> String {
    let mut md5 = Md5::new();
    for part in parts {
        md5.update(part);
    }
    finish(md5)
}

pub(super) fn le16(bytes: &[u8]) -> u32 {
    u32::from(u16::from_le_bytes([bytes[0], bytes[1]]))
}

pub(super) fn le24(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], 0])
}

pub(super) fn le32(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

pub(super) fn be32(bytes: &[u8]) -> u32 {
    u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

#[cfg(test)]
#[path = "io.tests.rs"]
mod tests;
