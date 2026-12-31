// Cartridge and arcade ROM hashing.

use super::io::{
    check, feed, finish, hash_bytes, le32, read_exact_at, read_up_to, require_regular, FileInput,
    Input, Order, MAX_HASH_BYTES,
};
use super::{zip, Unhashable};
use md5::{Digest, Md5};
use std::path::Path;

const ARCADE_FOLDERS: &[&str] = &[
    "nes",
    "fds",
    "sms",
    "msx",
    "ngp",
    "pce",
    "chf",
    "sgx",
    "tg16",
    "msx1",
    "neocd",
    "coleco",
    "sg1000",
    "genesis",
    "gamegear",
    "megadriv",
    "pcengine",
    "channelf",
    "spectrum",
    "megadrive",
    "supergrafx",
    "zxspectrum",
    "mastersystem",
    "colecovision",
];
const NEO_HEADER: u64 = 4096;
const ARCADE_NAME_LIMIT: usize = 128;
const NDS_CODE_LIMIT: u64 = 16 * 1024 * 1024;
const NDS_ICON_LEN: usize = 0xA00;

pub(super) fn hash(
    path: &Path,
    system: &str,
    ext: &str,
    cancelled: &dyn Fn() -> bool,
) -> Result<String, Unhashable> {
    if system == "arcade" {
        return arcade(path, ext, cancelled);
    }
    let supported = crate::catalog::system(system).is_some_and(|s| s.extensions.contains(&ext));
    if !supported || ext == ".7z" {
        return Err(Unhashable::Format);
    }
    if ext == ".zip" {
        let mut input = zip::extract(path, system, cancelled)?;
        return hash_input(system, &mut input, cancelled);
    }
    let mut input = FileInput::open(path)?;
    hash_input(system, &mut input, cancelled)
}

pub(super) fn whole_file(path: &Path, cancelled: &dyn Fn() -> bool) -> Result<String, Unhashable> {
    let mut input = FileInput::open(path)?;
    hash_input("", &mut input, cancelled)
}

pub(super) fn hash_input(
    system: &str,
    input: &mut dyn Input,
    cancelled: &dyn Fn() -> bool,
) -> Result<String, Unhashable> {
    let mut md5 = Md5::new();
    let total = input.size().min(MAX_HASH_BYTES);
    match system {
        "nes" => {
            let head = read_up_to(input, 0, 4)?;
            let skip = if total > 16 && (head == b"NES\x1a" || head == b"FDS\x1a") {
                16
            } else {
                0
            };
            feed(&mut md5, input, skip, total - skip, Order::Plain, cancelled)?;
        }
        "snes" => {
            let skip = if total - (total / 0x2000) * 0x2000 == 512 {
                512
            } else {
                0
            };
            feed(&mut md5, input, skip, total - skip, Order::Plain, cancelled)?;
        }
        "n64" => {
            let order = match read_up_to(input, 0, 1)?.first() {
                Some(0x80 | 0xE8 | 0x22) => Order::Plain,
                Some(0x37) => Order::Swap16,
                Some(0x40) => Order::Reverse32,
                _ => return Err(Unhashable::Damaged),
            };
            feed(&mut md5, input, 0, total, order, cancelled)?;
        }
        "nds" => nds(&mut md5, input, cancelled)?,
        _ => feed(&mut md5, input, 0, total, Order::Plain, cancelled)?,
    }
    Ok(finish(md5))
}

fn nds(
    md5: &mut Md5,
    input: &mut dyn Input,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), Unhashable> {
    let mut base = 0u64;
    let mut header = read_exact_at(input, 0, 512)?;
    if header[..4] == [0x2E, 0x00, 0x00, 0xEA] && header[0xB0..0xB4] == [0x44, 0x46, 0x96, 0x00] {
        base = 512;
        header = read_exact_at(input, base, 512)?;
    }
    let arm9_offset = u64::from(le32(&header[0x20..]));
    let arm9_size = u64::from(le32(&header[0x2C..]));
    let arm7_offset = u64::from(le32(&header[0x30..]));
    let arm7_size = u64::from(le32(&header[0x3C..]));
    let icon_offset = u64::from(le32(&header[0x68..]));
    if arm9_size + arm7_size > NDS_CODE_LIMIT {
        return Err(Unhashable::Damaged);
    }
    md5.update(&header[..0x160]);
    feed(
        md5,
        input,
        base + arm9_offset,
        arm9_size,
        Order::Plain,
        cancelled,
    )?;
    feed(
        md5,
        input,
        base + arm7_offset,
        arm7_size,
        Order::Plain,
        cancelled,
    )?;
    let mut icon = read_up_to(input, base + icon_offset, NDS_ICON_LEN)?;
    icon.resize(NDS_ICON_LEN, 0);
    md5.update(&icon);
    Ok(())
}

fn arcade(path: &Path, ext: &str, cancelled: &dyn Fn() -> bool) -> Result<String, Unhashable> {
    match ext {
        ".neo" => neo(path, cancelled),
        ".zip" | ".7z" => {
            require_regular(path)?;
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .ok_or(Unhashable::Format)?;
            let stem = name
                .rsplit_once('.')
                .map_or(name.as_str(), |(stem, _)| stem);
            let folder = path
                .parent()
                .and_then(Path::file_name)
                .map(|n| n.to_string_lossy().to_ascii_lowercase());
            let text = match folder {
                Some(folder)
                    if ARCADE_FOLDERS.contains(&folder.as_str())
                        && folder.len() + stem.len() + 1 < ARCADE_NAME_LIMIT =>
                {
                    format!("{folder}_{stem}")
                }
                _ => stem.to_string(),
            };
            Ok(hash_bytes(&[text.as_bytes()]))
        }
        _ => Err(Unhashable::Format),
    }
}

fn neo(path: &Path, cancelled: &dyn Fn() -> bool) -> Result<String, Unhashable> {
    let mut input = FileInput::open(path)?;
    let size = input.size();
    if size <= NEO_HEADER || read_up_to(&mut input, 0, 4)? != b"NEO\x01" {
        return Err(Unhashable::Damaged);
    }
    let mut md5 = Md5::new();
    let len = (size - NEO_HEADER).min(MAX_HASH_BYTES);
    feed(
        &mut md5,
        &mut input,
        NEO_HEADER,
        len,
        Order::Plain,
        cancelled,
    )?;
    check(cancelled)?;
    Ok(finish(md5))
}

#[cfg(test)]
#[path = "cart.tests.rs"]
mod tests;
