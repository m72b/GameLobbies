// Disc based systems: PlayStation, PlayStation 2, PSP, Saturn and Dreamcast.

use super::io::{check, finish, hash_bytes, le32};
use super::iso::{find_file, hash_file, Found};
use super::track::{Kind, Select, Source, Track};
use super::{cart, Unhashable};
use md5::{Digest, Md5};
use std::path::Path;

const BOOT_NAME_LIMIT: usize = 63;

fn supported(system: &str) -> &'static [&'static str] {
    match system {
        "ps1" | "saturn" => &[".cue", ".bin", ".img", ".iso", ".m3u"],
        "ps2" => &[".iso", ".cue", ".bin", ".img", ".m3u"],
        "psp" => &[".iso", ".pbp"],
        "dreamcast" => &[".gdi", ".cue", ".m3u"],
        _ => &[],
    }
}

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | 0x0B | 0x0C | b'\r')
}

pub(super) fn hash(
    path: &Path,
    system: &str,
    ext: &str,
    cancelled: &dyn Fn() -> bool,
) -> Result<String, Unhashable> {
    let list = supported(system);
    if !list.contains(&ext) {
        return Err(Unhashable::Format);
    }
    if ext == ".pbp" {
        return cart::whole_file(path, cancelled);
    }
    let allowed: Vec<&str> = list.iter().copied().filter(|e| *e != ".m3u").collect();
    let source = Source::resolve(path, ext, &allowed)?;
    match system {
        "ps1" => playstation(&source, false, cancelled),
        "ps2" => playstation(&source, true, cancelled),
        "psp" => psp(&source, cancelled),
        "saturn" => saturn(&source),
        _ => dreamcast(&source, cancelled),
    }
}

fn open(source: &Source, select: Select) -> Result<Track, Unhashable> {
    match source.open(select)? {
        Some(track) => Ok(track),
        None if source.kind == Kind::Bare => Err(Unhashable::Format),
        None => Err(Unhashable::Damaged),
    }
}

fn boot_name(
    track: &mut Track,
    key: &[u8],
    prefix: &[u8],
    cancelled: &dyn Fn() -> bool,
) -> Result<Option<(Vec<u8>, Found)>, Unhashable> {
    let Some(cnf) = find_file(track, b"SYSTEM.CNF", cancelled)? else {
        return Ok(None);
    };
    let mut text = track.read(i64::from(cnf.lba), 2047)?;
    if let Some(end) = text.iter().position(|b| *b == 0) {
        text.truncate(end);
    }
    let len = text.len();
    let mut i = 0;
    while i < len {
        if text[i..].starts_with(key) {
            let mut j = i + key.len();
            while j < len && is_space(text[j]) {
                j += 1;
            }
            if j < len && text[j] == b'=' {
                j += 1;
                while j < len && is_space(text[j]) {
                    j += 1;
                }
                if text[j..].starts_with(prefix) {
                    j += prefix.len();
                }
                while j < len && text[j] == b'\\' {
                    j += 1;
                }
                let start = j;
                while j < len && !is_space(text[j]) && text[j] != b';' {
                    j += 1;
                }
                let name = text[start..j.min(start + BOOT_NAME_LIMIT)].to_vec();
                let found = find_file(track, &name, cancelled)?;
                return Ok(found.map(|f| (name, f)));
            }
            i = j;
        }
        while i < len && text[i] != b'\n' {
            i += 1;
        }
        i += 1;
    }
    Ok(None)
}

fn playstation(
    source: &Source,
    two: bool,
    cancelled: &dyn Fn() -> bool,
) -> Result<String, Unhashable> {
    let mut track = open(source, Select::Number(1))?;
    let boot = if two {
        boot_name(&mut track, b"BOOT2", b"cdrom0:", cancelled)?
    } else {
        boot_name(&mut track, b"BOOT", b"cdrom:", cancelled)?
    };
    let boot = match boot {
        Some(boot) => Some(boot),
        None if !two => {
            find_file(&mut track, b"PSX.EXE", cancelled)?.map(|found| (b"PSX.EXE".to_vec(), found))
        }
        None => None,
    };
    let Some((name, mut found)) = boot else {
        return Err(Unhashable::Damaged);
    };
    let need = if two { 4 } else { 32 };
    let head = track.read(i64::from(found.lba), need)?;
    if head.len() < need {
        return Err(Unhashable::Damaged);
    }
    if !two && head[..7] == b"PS-X EXE"[..7] {
        found.size = le32(&head[28..]).wrapping_add(2048);
    }
    let mut md5 = Md5::new();
    md5.update(&name);
    hash_file(&mut md5, &mut track, found, cancelled)?;
    Ok(finish(md5))
}

fn psp(source: &Source, cancelled: &dyn Fn() -> bool) -> Result<String, Unhashable> {
    let mut track = open(source, Select::Number(1))?;
    let Some(param) = find_file(&mut track, b"PSP_GAME\\PARAM.SFO", cancelled)? else {
        return Err(Unhashable::Damaged);
    };
    let mut md5 = Md5::new();
    hash_file(&mut md5, &mut track, param, cancelled)?;
    let Some(eboot) = find_file(&mut track, b"PSP_GAME\\SYSDIR\\EBOOT.BIN", cancelled)? else {
        return Err(Unhashable::Damaged);
    };
    hash_file(&mut md5, &mut track, eboot, cancelled)?;
    Ok(finish(md5))
}

fn saturn(source: &Source) -> Result<String, Unhashable> {
    let mut track = open(source, Select::Number(1))?;
    let head = track.read(0, 512)?;
    if head.len() < 512 || !head.starts_with(b"SEGA SEGASATURN ") {
        return Err(Unhashable::Damaged);
    }
    Ok(hash_bytes(&[&head]))
}

fn dreamcast(source: &Source, cancelled: &dyn Fn() -> bool) -> Result<String, Unhashable> {
    const MARKER: &[u8] = b"SEGA SEGAKATANA ";
    let mut track = source.open(Select::Number(3))?;
    let mut head = match track.as_mut() {
        Some(t) => {
            let start = t.start();
            t.read(start, 256)?
        }
        None => Vec::new(),
    };
    if !head.starts_with(MARKER) {
        track = source.open(Select::FirstData)?;
        let Some(t) = track.as_mut() else {
            return Err(if source.kind == Kind::Bare {
                Unhashable::Format
            } else {
                Unhashable::Damaged
            });
        };
        let start = t.start();
        head = t.read(start, 256)?;
        if !head.starts_with(MARKER) {
            return Err(Unhashable::Damaged);
        }
    }
    if head.len() < 256 {
        return Err(Unhashable::Damaged);
    }
    let Some(mut track) = track else {
        return Err(Unhashable::Damaged);
    };
    let name: Vec<u8> = head[96..112]
        .iter()
        .copied()
        .take_while(|b| !is_space(*b))
        .collect();
    if name.is_empty() {
        return Err(Unhashable::Damaged);
    }
    let Some(found) = find_file(&mut track, &name, cancelled)? else {
        return Err(Unhashable::Damaged);
    };
    check(cancelled)?;
    let mut md5 = Md5::new();
    md5.update(&head);
    if track.read(i64::from(found.lba), 1)?.is_empty() {
        let mut last = open(source, Select::Last)?;
        hash_file(&mut md5, &mut last, found, cancelled)?;
    } else {
        hash_file(&mut md5, &mut track, found, cancelled)?;
    }
    Ok(finish(md5))
}

#[cfg(test)]
#[path = "disc.tests.rs"]
mod tests;
