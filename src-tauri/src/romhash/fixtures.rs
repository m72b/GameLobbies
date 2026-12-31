// Test fixtures that build ROM, disc and zip images the same way the rcheevos test data does.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(name: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "gamelobbies-romhash-{name}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn write(&self, rel: &str, content: &[u8]) -> PathBuf {
        let path = self.0.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, content).unwrap();
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn never() -> bool {
    false
}

pub fn md5_hex(data: &[u8]) -> String {
    super::io::hash_bytes(&[data])
}

pub fn fill_image(size: usize) -> Vec<u8> {
    let mut image = Vec::with_capacity(size);
    let mut remaining = size;
    let mut seed = (size ^ (size >> 8) ^ size.wrapping_sub(1).wrapping_mul(25387)) as u32 as i32;
    while remaining > 0 {
        let (mut count, value): (i32, u8) = match seed & 0xFF {
            0 => {
                let count = (((seed >> 8) & 0x3F) as usize & !(remaining & 0x0F)) as i32;
                (count.max(1), 0)
            }
            1 => (((seed >> 8) & 0x07) + 1, ((seed >> 16) & 0xFF) as u8),
            2 => (
                ((seed >> 8) & 0x03) + 1,
                (((seed >> 16) & 0xFF) ^ 0xFF) as u8,
            ),
            3 => (
                ((seed >> 8) & 0x03) + 1,
                (((seed >> 16) & 0xFF) ^ 0xA5) as u8,
            ),
            4 => (
                ((seed >> 8) & 0x03) + 1,
                (((seed >> 16) & 0xFF) ^ 0xC3) as u8,
            ),
            5 => (
                ((seed >> 8) & 0x03) + 1,
                (((seed >> 16) & 0xFF) ^ 0x96) as u8,
            ),
            6 | 7 => (
                ((seed >> 8) & 0x03) + 1,
                (((seed >> 16) & 0xFF) ^ 0x78) as u8,
            ),
            _ => (1, (((seed >> 8) ^ (seed >> 16)) & 0xFF) as u8),
        };
        loop {
            image.push(value);
            remaining -= 1;
            if remaining == 0 {
                break;
            }
            count -= 1;
            if count == 0 {
                break;
            }
        }
        seed = seed.wrapping_mul(0x41C6_4E6D).wrapping_add(12345) & 0x7FFF_FFFF;
    }
    image
}

pub fn nes_file(kb: usize, with_header: bool) -> Vec<u8> {
    let size = kb * 1024 + if with_header { 16 } else { 0 };
    if !with_header {
        return fill_image(size);
    }
    let mut image = vec![0u8; size];
    image[..4].copy_from_slice(b"NES\x1a");
    image[4] = (kb / 16) as u8;
    image[16..].copy_from_slice(&fill_image(size - 16));
    image
}

pub fn fds_file(sides: usize, with_header: bool) -> Vec<u8> {
    let body = sides * 65500;
    if !with_header {
        return fill_image(body);
    }
    let mut image = vec![0u8; body + 16];
    image[..4].copy_from_slice(b"FDS\x1a");
    image[16..].copy_from_slice(&fill_image(body));
    image
}

pub fn nds_file(mb: usize, arm9_size: u32, arm7_size: u32) -> Vec<u8> {
    let mut image = fill_image(mb * 1024 * 1024);
    let arm9_addr = 65536u32;
    let arm7_addr = arm9_addr + arm9_size;
    let icon_addr = arm7_addr + arm7_size;
    for (at, value) in [
        (0x20, arm9_addr),
        (0x2C, arm9_size),
        (0x30, arm7_addr),
        (0x3C, arm7_size),
        (0x68, icon_addr),
    ] {
        image[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    image
}

pub fn neo_file(payload: usize, name: &str, manufacturer: &str) -> Vec<u8> {
    let mut image = vec![0u8; 4096 + payload];
    image[..4].copy_from_slice(b"NEO\x01");
    image[4..8].copy_from_slice(&(payload as u32).to_le_bytes());
    image[44..44 + name.len()].copy_from_slice(name.as_bytes());
    image[77..77 + manufacturer.len()].copy_from_slice(manufacturer.as_bytes());
    image[4096..].copy_from_slice(&fill_image(payload));
    image
}

pub const N64_Z64: [u8; 64] = [
    0x80, 0x37, 0x12, 0x40, 0x00, 0x00, 0x00, 0x0F, 0x80, 0x24, 0x60, 0x00, 0x00, 0x00, 0x14, 0x44,
    0x63, 0x5A, 0x2B, 0xFF, 0x8B, 0x02, 0x23, 0x26, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x53, 0x55, 0x50, 0x45, 0x52, 0x20, 0x4D, 0x41, 0x52, 0x49, 0x4F, 0x20, 0x36, 0x34, 0x20, 0x20,
    0x20, 0x20, 0x20, 0x20, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x4E, 0x53, 0x4D, 0x45, 0x00,
];

pub const N64_V64: [u8; 64] = [
    0x37, 0x80, 0x40, 0x12, 0x00, 0x00, 0x0F, 0x00, 0x24, 0x80, 0x00, 0x60, 0x00, 0x00, 0x44, 0x14,
    0x5A, 0x63, 0xFF, 0x2B, 0x02, 0x8B, 0x26, 0x23, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x55, 0x53, 0x45, 0x50, 0x20, 0x52, 0x41, 0x4D, 0x49, 0x52, 0x20, 0x4F, 0x34, 0x36, 0x20, 0x20,
    0x20, 0x20, 0x20, 0x20, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x4E, 0x00, 0x4D, 0x53, 0x00, 0x45,
];

pub const N64_N64: [u8; 64] = [
    0x40, 0x12, 0x37, 0x80, 0x0F, 0x00, 0x00, 0x00, 0x00, 0x60, 0x24, 0x80, 0x44, 0x14, 0x00, 0x00,
    0xFF, 0x2B, 0x5A, 0x63, 0x26, 0x23, 0x02, 0x8B, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x45, 0x50, 0x55, 0x53, 0x41, 0x4D, 0x20, 0x52, 0x20, 0x4F, 0x49, 0x52, 0x20, 0x20, 0x34, 0x36,
    0x20, 0x20, 0x20, 0x20, 0x00, 0x00, 0x00, 0x00, 0x4E, 0x00, 0x00, 0x00, 0x00, 0x45, 0x4D, 0x53,
];

pub const N64_NDD: [u8; 64] = [
    0xE8, 0x48, 0xD3, 0x16, 0x10, 0x13, 0x00, 0x45, 0x0C, 0x18, 0x24, 0x30, 0x3C, 0x48, 0x54, 0x60,
    0x6C, 0x78, 0x84, 0x90, 0x9C, 0xA8, 0xB4, 0xC0, 0xFF, 0xFF, 0xFF, 0xFF, 0x80, 0x02, 0x5C, 0x00,
    0x10, 0x16, 0x1C, 0x22, 0x28, 0x2A, 0x31, 0x32, 0x3A, 0x40, 0x46, 0x4C, 0x04, 0x0C, 0x14, 0x1C,
    0x24, 0x2C, 0x34, 0x3C, 0x44, 0x4C, 0x54, 0x5C, 0x04, 0x0C, 0x14, 0x1C, 0x24, 0x2C, 0x34, 0x3C,
];

pub fn gamecube_iso(mb: usize) -> Vec<u8> {
    let mut image = fill_image(mb * 1024 * 1024);
    image[0x1C..0x20].copy_from_slice(&[0xC2, 0x33, 0x9F, 0x3D]);
    for ix in 0..8 {
        image[0x2440 + 0x14 + ix] = if ix % 4 == 3 { 0xFF } else { 0 };
    }
    for ix in 0..4 {
        image[0x420 + ix] = if ix == 2 { 0x30 } else { 0 };
    }
    for ix in 0..72 {
        image[0x3000 + ix] = if ix % 4 == 2 {
            (0x30 + 1 + ix / 4) as u8
        } else {
            0
        };
        image[0x3000 + 0x90 + ix] = if ix % 8 == 3 { 0xFF } else { 0 };
    }
    image
}

pub struct Iso {
    pub image: Vec<u8>,
}

impl Iso {
    pub fn new(sectors: usize, label: &str) -> Self {
        let mut image = vec![0u8; sectors * 2048];
        let vd = 16 * 2048;
        image[vd..vd + 8].copy_from_slice(&[0x01, b'C', b'D', b'0', b'0', b'1', 0x01, 0x00]);
        image[vd + 40..vd + 40 + label.len()].copy_from_slice(label.as_bytes());
        let count = sectors as u32;
        image[vd + 80] = (count & 0xFF) as u8;
        image[87] = (count & 0xFF) as u8;
        image[vd + 81] = ((count >> 8) & 0xFF) as u8;
        image[86] = ((count >> 8) & 0xFF) as u8;
        image[vd + 82] = ((count >> 16) & 0xFF) as u8;
        image[85] = ((count >> 16) & 0xFF) as u8;
        image[vd + 83] = ((count >> 24) & 0xFF) as u8;
        image[84] = ((count >> 24) & 0xFF) as u8;
        image[vd + 128] = 0;
        image[vd + 129] = 8;
        image[vd + 158] = 17;
        image[17 * 2048 - 4] = 18;
        Self { image }
    }

    pub fn add(&mut self, filename: &str, contents: Option<&[u8]>, size: usize) -> usize {
        let image = &mut self.image;
        let root = 17 * 2048;
        let mut entry = root;
        let mut next_free = usize::from(image[root - 4])
            | (usize::from(image[root - 3]) << 8)
            | (usize::from(image[root - 2]) << 16);
        let mut name = filename.strip_prefix('\\').unwrap_or(filename);
        while let Some(sep) = name.find('\\') {
            let part = &name.as_bytes()[..sep];
            let mut found = false;
            while image[entry] != 0 {
                if image[entry + 25] != 0
                    && image[entry + 33 + part.len()] == 0
                    && &image[entry + 33..entry + 33 + part.len()] == part
                {
                    entry = usize::from(image[entry + 2]) * 2048;
                    found = true;
                    break;
                }
                entry += usize::from(image[entry]);
            }
            if !found {
                image[entry] = (part.len() & 0xFF) as u8 + 48;
                image[entry + 2] = (next_free & 0xFF) as u8;
                image[entry + 3] = ((next_free >> 8) & 0xFF) as u8;
                image[entry + 25] = 1;
                image[entry + 32] = (part.len() & 0xFF) as u8;
                image[entry + 33..entry + 33 + part.len()].copy_from_slice(part);
                image[entry + 33 + part.len()] = 0;
                entry = next_free * 2048;
                next_free += 1;
            }
            name = &name[sep + 1..];
        }
        while image[entry] != 0 {
            entry += usize::from(image[entry]);
        }
        let part = name.as_bytes();
        image[entry] = (part.len() & 0xFF) as u8 + 48;
        image[entry + 2] = (next_free & 0xFF) as u8;
        image[entry + 3] = ((next_free >> 8) & 0xFF) as u8;
        image[entry + 10] = (size & 0xFF) as u8;
        image[entry + 11] = ((size >> 8) & 0xFF) as u8;
        image[entry + 12] = ((size >> 16) & 0xFF) as u8;
        image[entry + 32] = ((part.len() + 2) & 0xFF) as u8;
        image[entry + 33..entry + 33 + part.len()].copy_from_slice(part);
        image[entry + 33 + part.len()] = b';';
        image[entry + 34 + part.len()] = b'1';
        let start = next_free * 2048;
        match contents {
            Some(data) => image[start..start + data.len()].copy_from_slice(data),
            None => image[start..start + size].copy_from_slice(&fill_image(size)),
        }
        next_free += size.div_ceil(2048);
        image[root - 4] = (next_free & 0xFF) as u8;
        image[root - 3] = ((next_free >> 8) & 0xFF) as u8;
        image[root - 2] = ((next_free >> 16) & 0xFF) as u8;
        start
    }
}

pub fn psx_bin(name: &str, size: usize) -> Vec<u8> {
    let sectors = size.div_ceil(2048) + 20;
    let mut iso = Iso::new(sectors, "TEST");
    let cnf = format!("BOOT=cdrom:\\{name};1\nTCB=4\nEVENT=10\nSTACK=801FFFF0\n");
    iso.add("SYSTEM.CNF", Some(cnf.as_bytes()), cnf.len());
    let exe = iso.add(name, None, size);
    iso.image[exe..exe + 8].copy_from_slice(b"PS-X EXE");
    iso.image[exe + 28..exe + 32].copy_from_slice(&((size - 2048) as u32).to_le_bytes());
    iso.image
}

pub fn ps2_bin(name: &str, size: usize) -> Vec<u8> {
    let sectors = size.div_ceil(2048) + 20;
    let mut iso = Iso::new(sectors, "TEST");
    let cnf = format!("BOOT2 = cdrom0:\\{name};1\nVER = 1.0\nVMODE = NTSC\n");
    iso.add("SYSTEM.CNF", Some(cnf.as_bytes()), cnf.len());
    let exe = iso.add(name, None, size);
    iso.image[exe..exe + 4].copy_from_slice(b"\x7fELF");
    iso.image
}

pub fn dreamcast_bin(track_first_sector: u32, size: usize) -> Vec<u8> {
    let header = concat!(
        "SEGA SEGAKATANA ",
        "SEGA ENTERPRISES",
        "5966 GD-ROM1/1  ",
        " U      918FA01 ",
        "X-1234N   V1.001",
        "20200910        ",
        "1ST_READ.BIN    ",
        "RETROACHIEVEMENT",
        "UNIT TEST       ",
        "                ",
        "                ",
        "                ",
        "                ",
        "                ",
        "                ",
        "                ",
    );
    let record: Vec<u8> = {
        let mut r = vec![
            0x30, 0x00, 0xD9, 0xAF, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x0E,
        ];
        r.extend_from_slice(b"1ST_READ.BIN;1");
        r
    };
    let sectors = size.div_ceil(2048);
    let mut image = vec![0u8; (sectors + 18) * 2048];
    image[..header.len()].copy_from_slice(header.as_bytes());
    image[2048 * 16..2048 * 16 + 6].copy_from_slice(b"1CD001");
    let root = 45017u32.to_le_bytes();
    image[2048 * 16 + 158..2048 * 16 + 161].copy_from_slice(&root[..3]);
    image[2048 * 17..2048 * 17 + record.len()].copy_from_slice(&record);
    let first = (track_first_sector + 18).to_le_bytes();
    image[2048 * 17 + 2..2048 * 17 + 5].copy_from_slice(&first[..3]);
    image[2048 * 17 + 10..2048 * 17 + 14].copy_from_slice(&(size as u32).to_le_bytes());
    image[2048 * 18..].copy_from_slice(&fill_image(sectors * 2048));
    image
}

pub fn convert_to_2352(input: &[u8], first_sector: u32) -> Vec<u8> {
    let sectors = input.len().div_ceil(2048);
    let mut output = vec![0u8; sectors * 2352];
    let mut at = first_sector + 150;
    let mut frames = at % 75;
    at /= 75;
    let mut seconds = at % 60;
    let mut minutes = at / 60;
    for i in 0..sectors {
        let out = &mut output[i * 2352..(i + 1) * 2352];
        out[..12].copy_from_slice(&[
            0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0,
        ]);
        out[12] = (((minutes / 10) << 4) | (minutes % 10)) as u8;
        out[13] = (((seconds / 10) << 4) | (seconds % 10)) as u8;
        out[14] = (((frames / 10) << 4) | (frames % 10)) as u8;
        out[15] = 2;
        let start = i * 2048;
        let end = (start + 2048).min(input.len());
        out[16..16 + end - start].copy_from_slice(&input[start..end]);
        frames += 1;
        if frames == 75 {
            frames = 0;
            seconds += 1;
            if seconds == 60 {
                seconds = 0;
                minutes += 1;
            }
        }
    }
    output
}

pub struct ZipEntry<'a> {
    pub name: &'a str,
    pub data: &'a [u8],
    pub deflate: bool,
    pub flags: u16,
}

impl<'a> ZipEntry<'a> {
    pub fn stored(name: &'a str, data: &'a [u8]) -> Self {
        Self {
            name,
            data,
            deflate: false,
            flags: 0,
        }
    }

    pub fn deflated(name: &'a str, data: &'a [u8]) -> Self {
        Self {
            name,
            data,
            deflate: true,
            flags: 0,
        }
    }
}

pub fn zip_bytes(entries: &[ZipEntry]) -> Vec<u8> {
    use std::io::Write;
    let mut out = Vec::new();
    let mut central = Vec::new();
    for entry in entries {
        let mut crc = flate2::Crc::new();
        crc.update(entry.data);
        let payload = if entry.deflate {
            let mut enc =
                flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
            enc.write_all(entry.data).unwrap();
            enc.finish().unwrap()
        } else {
            entry.data.to_vec()
        };
        let method: u16 = if entry.deflate { 8 } else { 0 };
        let offset = out.len() as u32;
        let mut local = Vec::new();
        local.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04]);
        local.extend_from_slice(&20u16.to_le_bytes());
        local.extend_from_slice(&entry.flags.to_le_bytes());
        local.extend_from_slice(&method.to_le_bytes());
        local.extend_from_slice(&[0; 4]);
        local.extend_from_slice(&crc.sum().to_le_bytes());
        local.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        local.extend_from_slice(&(entry.data.len() as u32).to_le_bytes());
        local.extend_from_slice(&(entry.name.len() as u16).to_le_bytes());
        local.extend_from_slice(&0u16.to_le_bytes());
        local.extend_from_slice(entry.name.as_bytes());
        out.extend_from_slice(&local);
        out.extend_from_slice(&payload);
        central.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02]);
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&entry.flags.to_le_bytes());
        central.extend_from_slice(&method.to_le_bytes());
        central.extend_from_slice(&[0; 4]);
        central.extend_from_slice(&crc.sum().to_le_bytes());
        central.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        central.extend_from_slice(&(entry.data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(entry.name.len() as u16).to_le_bytes());
        central.extend_from_slice(&[0; 12]);
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(entry.name.as_bytes());
    }
    let directory_offset = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06, 0, 0, 0, 0]);
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&directory_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}
