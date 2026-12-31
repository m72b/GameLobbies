// Disc image tracks (bin, iso, cue, gdi and m3u sources) read as 2048 byte sectors.

use super::io::{read_exact_at, read_up_to, FileInput, Input};
use super::Unhashable;
use std::path::{Component, Path, PathBuf};

const MAX_INDEX_BYTES: u64 = 1024 * 1024;
const MAX_CUE_TRACKS: usize = 200;
const SYNC: [u8; 12] = [
    0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00,
];

pub(super) struct Track {
    input: FileInput,
    first_sector: i64,
    pregap: i64,
    sector_size: u64,
    header_size: u64,
    file_offset: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Select {
    Number(u32),
    FirstData,
    Last,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Bare,
    Cue,
    Gdi,
}

pub(super) struct Source {
    pub(super) path: PathBuf,
    pub(super) kind: Kind,
}

#[derive(Clone, Copy)]
struct Layout {
    sector_size: u64,
    header_size: u64,
    first: Option<i64>,
}

struct CueTrack {
    id: u32,
    data: bool,
    sector_size: u64,
    file: usize,
    first: Option<u64>,
    index1: Option<u64>,
    mode: String,
}

struct Cue {
    files: Vec<String>,
    tracks: Vec<CueTrack>,
}

struct GdiEntry {
    id: u32,
    lba: i64,
    kind: u32,
    sector_size: u64,
    file: String,
}

impl Track {
    pub(super) fn start(&self) -> i64 {
        self.first_sector.saturating_add(self.pregap)
    }

    pub(super) fn read(&mut self, lba: i64, len: usize) -> Result<Vec<u8>, Unhashable> {
        if lba < self.first_sector {
            return Ok(Vec::new());
        }
        let index = u64::try_from(lba.saturating_sub(self.first_sector))
            .map_err(|_| Unhashable::Damaged)?;
        let Some(offset) = index
            .checked_mul(self.sector_size)
            .and_then(|o| o.checked_add(self.header_size + self.file_offset))
        else {
            return Ok(Vec::new());
        };
        read_up_to(&mut self.input, offset, len.min(2048))
    }
}

pub(super) fn local_reference(dir: &Path, name: &str) -> Option<PathBuf> {
    let name = name.trim().replace('\\', "/");
    if name.is_empty() || name.contains('\0') || name.contains(':') {
        return None;
    }
    let relative = Path::new(&name);
    if !relative
        .components()
        .all(|c| matches!(c, Component::Normal(_)))
    {
        return None;
    }
    let mut current = dir.to_path_buf();
    let count = relative.components().count();
    for (i, part) in relative.components().enumerate() {
        current.push(part);
        if i + 1 < count {
            let meta = std::fs::symlink_metadata(&current).ok()?;
            if !meta.file_type().is_dir() {
                return None;
            }
        }
    }
    Some(current)
}

fn read_text(path: &Path) -> Result<String, Unhashable> {
    let mut input = FileInput::open(path)?;
    if input.size() > MAX_INDEX_BYTES {
        return Err(Unhashable::TooLarge);
    }
    let len = input.size() as usize;
    let bytes = read_exact_at(&mut input, 0, len)?;
    Ok(String::from_utf8_lossy(&bytes)
        .trim_start_matches('\u{feff}')
        .to_string())
}

impl Source {
    pub(super) fn resolve(path: &Path, ext: &str, allowed: &[&str]) -> Result<Source, Unhashable> {
        let dir = path.parent().unwrap_or(Path::new(""));
        let (path, ext) = if ext == ".m3u" {
            let text = read_text(path)?;
            let first = text
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty() && !l.starts_with('#'))
                .ok_or(Unhashable::Damaged)?;
            let target = local_reference(dir, first).ok_or(Unhashable::Damaged)?;
            let name = target
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let ext = crate::catalog::extension_of(&name).ok_or(Unhashable::Format)?;
            (target, ext)
        } else {
            (path.to_path_buf(), ext.to_string())
        };
        if ext == ".m3u" || !allowed.iter().any(|a| *a == ext) {
            return Err(Unhashable::Format);
        }
        let kind = match ext.as_str() {
            ".cue" => Kind::Cue,
            ".gdi" => Kind::Gdi,
            _ => Kind::Bare,
        };
        Ok(Source { path, kind })
    }

    pub(super) fn open(&self, select: Select) -> Result<Option<Track>, Unhashable> {
        match self.kind {
            Kind::Bare => open_bare(&self.path, select),
            Kind::Cue => open_cue(&self.path, select),
            Kind::Gdi => open_gdi(&self.path, select),
        }
    }
}

fn msf_sector(header: &[u8]) -> i64 {
    let bcd = |b: u8| i64::from(b >> 4) * 10 + i64::from(b & 0x0F);
    ((bcd(header[12]) * 60) + bcd(header[13])) * 75 + bcd(header[14]) - 150
}

fn probe(
    input: &mut FileInput,
    pregap: i64,
    file_offset: u64,
) -> Result<Option<Layout>, Unhashable> {
    let toc = 16 + pregap;
    let Ok(toc_index) = u64::try_from(toc) else {
        return Ok(None);
    };
    let at = |size: u64| {
        toc_index
            .checked_mul(size)
            .and_then(|o| o.checked_add(file_offset))
    };
    let read32 = |input: &mut FileInput, offset: Option<u64>| -> Result<Vec<u8>, Unhashable> {
        let mut bytes = match offset {
            Some(o) => read_up_to(input, o, 32)?,
            None => Vec::new(),
        };
        bytes.resize(32, 0);
        Ok(bytes)
    };
    let short = match at(2352) {
        Some(o) => read_up_to(input, o, 32)?.len() < 32,
        None => true,
    };
    if short {
        return Ok(None);
    }
    for size in [2352u64, 2336] {
        let header = read32(input, at(size))?;
        if header[..12] == SYNC {
            return Ok(Some(Layout {
                sector_size: size,
                header_size: if &header[25..30] == b"CD001" { 24 } else { 16 },
                first: Some(msf_sector(&header) - toc),
            }));
        }
    }
    let header = read32(input, at(2048))?;
    if &header[1..6] == b"CD001" {
        return Ok(Some(Layout {
            sector_size: 2048,
            header_size: 0,
            first: None,
        }));
    }
    Ok(None)
}

fn layout_from_mode(mode: &str) -> Option<Layout> {
    let upper = mode.to_ascii_uppercase();
    let (sector_size, header_size) = if upper.starts_with("MODE2/2352") {
        (2352, 24)
    } else if upper.starts_with("MODE1/2048") {
        (2048, 0)
    } else if upper.starts_with("MODE2/2336") {
        (2336, 8)
    } else if upper.starts_with("MODE1/2352") {
        (2352, 16)
    } else {
        return None;
    };
    Some(Layout {
        sector_size,
        header_size,
        first: None,
    })
}

fn build(
    mut input: FileInput,
    first_sector: i64,
    pregap: i64,
    file_offset: u64,
    mode: &str,
) -> Result<Option<Track>, Unhashable> {
    let layout = match probe(&mut input, pregap, file_offset)? {
        Some(layout) => layout,
        None => match layout_from_mode(mode) {
            Some(layout) => layout,
            None => return Ok(None),
        },
    };
    Ok(Some(Track {
        input,
        first_sector: layout.first.unwrap_or(first_sector),
        pregap,
        sector_size: layout.sector_size,
        header_size: layout.header_size,
        file_offset,
    }))
}

fn open_bare(path: &Path, select: Select) -> Result<Option<Track>, Unhashable> {
    if select != Select::Number(1) {
        return Ok(None);
    }
    let mut input = FileInput::open(path)?;
    let layout = match probe(&mut input, 0, 0)? {
        Some(layout) => layout,
        None => {
            let size = input.size();
            let (sector_size, header_size) = if size % 2352 == 0 {
                (2352, 24)
            } else if size % 2048 == 0 {
                (2048, 0)
            } else if size % 2336 == 0 {
                (2336, 8)
            } else {
                return Err(Unhashable::Format);
            };
            Layout {
                sector_size,
                header_size,
                first: None,
            }
        }
    };
    Ok(Some(Track {
        input,
        first_sector: layout.first.unwrap_or(0),
        pregap: 0,
        sector_size: layout.sector_size,
        header_size: layout.header_size,
        file_offset: 0,
    }))
}

fn digits(text: &str) -> u64 {
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    text[..end].parse().unwrap_or(0)
}

fn parse_msf(text: &str) -> Option<u64> {
    let mut parts = text.split(':').map(|p| p.trim().parse::<u64>().ok());
    let (m, s, f) = (parts.next()??, parts.next()??, parts.next()??);
    m.checked_mul(60)?
        .checked_add(s)?
        .checked_mul(75)?
        .checked_add(f)
}

fn parse_cue(text: &str) -> Cue {
    let mut cue = Cue {
        files: Vec::new(),
        tracks: Vec::new(),
    };
    for line in text.lines().take(20_000) {
        let line = line.trim();
        let upper = line
            .get(..6)
            .map(str::to_ascii_uppercase)
            .unwrap_or_default();
        if upper.starts_with("FILE ") {
            let rest = line[5..].trim_start();
            let name = if let Some(quoted) = rest.strip_prefix('"') {
                quoted.split('"').next().unwrap_or("")
            } else {
                rest.split_whitespace().next().unwrap_or("")
            };
            cue.files.push(name.to_string());
        } else if upper == "TRACK " {
            if cue.files.is_empty() {
                continue;
            }
            let rest = line[6..].trim_start();
            let mut words = rest.split_whitespace();
            let id = digits(words.next().unwrap_or("")) as u32;
            let mode = words.next().unwrap_or("").to_string();
            let data = mode.to_ascii_uppercase().starts_with("MODE");
            let sector_size = if data {
                mode.get(6..).map_or(0, digits)
            } else {
                2352
            };
            cue.tracks.push(CueTrack {
                id,
                data,
                sector_size,
                file: cue.files.len() - 1,
                first: None,
                index1: None,
                mode,
            });
        } else if upper == "INDEX " {
            let Some(track) = cue.tracks.last_mut() else {
                continue;
            };
            let mut words = line[6..].split_whitespace();
            let number = digits(words.next().unwrap_or(""));
            let Some(at) = words.next().and_then(parse_msf) else {
                continue;
            };
            if track.first.is_none() {
                track.first = Some(at);
            }
            if number == 1 {
                track.index1 = Some(at);
            }
        }
    }
    cue
}

fn file_sectors(dir: &Path, cue: &Cue, file: usize) -> u64 {
    let Some(last) = cue.tracks.iter().rev().find(|t| t.file == file) else {
        return 0;
    };
    if last.sector_size == 0 {
        return 0;
    }
    local_reference(dir, &cue.files[file])
        .and_then(|p| FileInput::open(&p).ok())
        .map_or(0, |f| f.size() / last.sector_size)
}

fn open_cue(path: &Path, select: Select) -> Result<Option<Track>, Unhashable> {
    let dir = path.parent().unwrap_or(Path::new(""));
    let cue = parse_cue(&read_text(path)?);
    if cue.tracks.len() > MAX_CUE_TRACKS || cue.files.len() > MAX_CUE_TRACKS {
        return Ok(None);
    }
    let found = match select {
        Select::Number(n) => cue
            .tracks
            .iter()
            .position(|t| t.id == n && t.index1.is_some()),
        Select::FirstData => cue.tracks.iter().position(|t| t.data && t.index1.is_some()),
        Select::Last => cue.tracks.len().checked_sub(1),
    };
    let Some(index) = found else {
        return Ok(None);
    };
    let track = &cue.tracks[index];
    let (Some(first), Some(index1)) = (track.first, track.index1) else {
        return Ok(None);
    };
    let Some(pregap) = index1.checked_sub(first) else {
        return Ok(None);
    };
    let mut offset = 0u64;
    let mut previous: Option<&CueTrack> = None;
    for t in cue.tracks[..index].iter().filter(|t| t.file == track.file) {
        if let Some(p) = previous {
            let gap = t
                .first
                .and_then(|f| f.checked_sub(p.first.unwrap_or(0)))
                .ok_or(Unhashable::Damaged)?;
            offset = gap
                .checked_mul(p.sector_size)
                .and_then(|o| o.checked_add(offset))
                .ok_or(Unhashable::Damaged)?;
        }
        previous = Some(t);
    }
    if let Some(p) = previous {
        let gap = first
            .checked_sub(p.first.unwrap_or(0))
            .ok_or(Unhashable::Damaged)?;
        offset = gap
            .checked_mul(p.sector_size)
            .and_then(|o| o.checked_add(offset))
            .ok_or(Unhashable::Damaged)?;
    }
    let base: u64 = (0..track.file)
        .map(|f| file_sectors(dir, &cue, f))
        .fold(0u64, u64::saturating_add);
    let first_sector =
        i64::try_from(base.saturating_add(first)).map_err(|_| Unhashable::Damaged)?;
    let file = local_reference(dir, &cue.files[track.file]).ok_or(Unhashable::Damaged)?;
    let input = FileInput::open(&file)?;
    build(
        input,
        first_sector,
        i64::try_from(pregap).map_err(|_| Unhashable::Damaged)?,
        offset,
        &track.mode,
    )
}

fn parse_gdi(text: &str) -> (u32, Vec<GdiEntry>) {
    let mut lines = text.lines().take(10_000);
    let count = digits(lines.next().unwrap_or("").trim()) as u32;
    let mut entries = Vec::new();
    for line in lines {
        let mut rest = line.trim();
        let mut fields = [0u64; 4];
        let mut ok = true;
        for field in &mut fields {
            rest = rest.trim_start();
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            match rest[..end].parse::<u64>() {
                Ok(v) => *field = v,
                Err(_) => {
                    ok = false;
                    break;
                }
            }
            rest = &rest[end..];
        }
        if !ok {
            continue;
        }
        rest = rest.trim_start();
        let file = if let Some(quoted) = rest.strip_prefix('"') {
            quoted.split('"').next().unwrap_or("")
        } else {
            rest.split_whitespace().next().unwrap_or("")
        };
        if file.is_empty() {
            continue;
        }
        entries.push(GdiEntry {
            id: fields[0] as u32,
            lba: i64::try_from(fields[1]).unwrap_or(0),
            kind: fields[2] as u32,
            sector_size: fields[3],
            file: file.to_string(),
        });
    }
    (count, entries)
}

fn open_gdi(path: &Path, select: Select) -> Result<Option<Track>, Unhashable> {
    let dir = path.parent().unwrap_or(Path::new(""));
    let (count, entries) = parse_gdi(&read_text(path)?);
    let entry = match select {
        Select::Number(n) => entries.iter().find(|e| e.id == n),
        Select::FirstData => entries.iter().find(|e| e.kind == 4),
        Select::Last => entries
            .iter()
            .find(|e| e.id == count)
            .or_else(|| entries.last()),
    };
    let Some(entry) = entry else {
        return Ok(None);
    };
    let file = local_reference(dir, &entry.file).ok_or(Unhashable::Damaged)?;
    let input = FileInput::open(&file)?;
    build(
        input,
        entry.lba,
        0,
        0,
        &format!("MODE1/{}", entry.sector_size),
    )
}

#[cfg(test)]
#[path = "track.tests.rs"]
mod tests;
