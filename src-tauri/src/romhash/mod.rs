// Identifies ROM files by the hashes RetroAchievements uses.

use std::path::Path;

mod cart;
mod disc;
mod gc;
mod io;
mod iso;
mod track;
mod zip;

#[cfg(test)]
mod fixtures;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RomHash {
    pub console_id: u32,
    pub md5: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unhashable {
    System,
    Format,
    Unreadable,
    TooLarge,
    Damaged,
    Cancelled,
}

pub fn console_ids(system: &str) -> &'static [u32] {
    match system {
        "nes" => &[7, 81],
        "snes" => &[3],
        "n64" => &[2],
        "gb" => &[4, 6],
        "gba" => &[5],
        "nds" => &[18, 78],
        "genesis" => &[1, 10],
        "ps1" => &[12],
        "ps2" => &[21],
        "psp" => &[41],
        "gc" => &[16],
        "dreamcast" => &[40],
        "saturn" => &[39],
        "arcade" => &[27],
        _ => &[],
    }
}

pub fn identify(
    path: &Path,
    system: &str,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<RomHash>, Unhashable> {
    let ids = console_ids(system);
    if ids.is_empty() {
        return Err(Unhashable::System);
    }
    io::check(cancelled)?;
    let ext = path
        .file_name()
        .and_then(|n| crate::catalog::extension_of(&n.to_string_lossy()))
        .ok_or(Unhashable::Format)?;
    let md5 = match system {
        "ps1" | "ps2" | "psp" | "saturn" | "dreamcast" => {
            disc::hash(path, system, &ext, cancelled)?
        }
        "gc" => gc::hash(path, &ext, cancelled)?,
        _ => cart::hash(path, system, &ext, cancelled)?,
    };
    Ok(ids
        .iter()
        .map(|&console_id| RomHash {
            console_id,
            md5: md5.clone(),
        })
        .collect())
}

#[cfg(test)]
#[path = "mod.tests.rs"]
mod tests;
