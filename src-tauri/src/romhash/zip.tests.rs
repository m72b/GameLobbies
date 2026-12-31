use crate::romhash::fixtures::*;
use crate::romhash::{identify, Unhashable};
use std::cell::Cell;

fn from_zip(system: &str, zip: &[u8]) -> Result<String, Unhashable> {
    let dir = TempDir::new("zip");
    let path = dir.write("rom.zip", zip);
    identify(&path, system, &never).map(|hashes| hashes[0].md5.clone())
}

fn patch(zip: &mut [u8], at: usize, bytes: &[u8]) {
    zip[at..at + bytes.len()].copy_from_slice(bytes);
}

fn central_start(zip: &[u8]) -> usize {
    let eocd = zip.len() - 22;
    u32::from_le_bytes(zip[eocd + 16..eocd + 20].try_into().unwrap()) as usize
}

#[test]
fn stored_and_deflated_entries_hash_like_the_plain_file() {
    let rom = nes_file(32, true);
    for entry in [
        ZipEntry::stored("Game (USA).nes", &rom),
        ZipEntry::deflated("Game (USA).nes", &rom),
    ] {
        assert_eq!(
            from_zip("nes", &zip_bytes(&[entry])).unwrap(),
            "6a2305a2b6675a97ff792709be1ca857"
        );
    }
}

#[test]
fn n64_and_nds_roms_work_from_a_zip() {
    assert_eq!(
        from_zip("n64", &zip_bytes(&[ZipEntry::deflated("a.v64", &N64_V64)])).unwrap(),
        "06096d7ce21cb6bcde38391534c4eb91"
    );
    let nds = nds_file(2, 1234567, 654321);
    assert_eq!(
        from_zip("nds", &zip_bytes(&[ZipEntry::deflated("a.nds", &nds)])).unwrap(),
        "56b30c276cba4affa886bd38e8e34d7e"
    );
}

#[test]
fn other_files_in_the_archive_are_ignored() {
    let rom = fill_image(131072);
    let zip = zip_bytes(&[
        ZipEntry::stored("readme.txt", b"hello"),
        ZipEntry::stored("folder/", b""),
        ZipEntry::stored("__MACOSX/._game.gb", b"junk"),
        ZipEntry::stored("sub/._other.gb", b"junk"),
        ZipEntry::deflated("sub/game.GB", &rom),
    ]);
    assert_eq!(
        from_zip("gb", &zip).unwrap(),
        "a0f425b23200568132ba76b2405e3933"
    );
}

#[test]
fn several_roms_or_none_are_unsupported() {
    let rom = fill_image(1024);
    assert_eq!(
        from_zip(
            "gb",
            &zip_bytes(&[
                ZipEntry::stored("a.gb", &rom),
                ZipEntry::stored("b.gbc", &rom)
            ])
        ),
        Err(Unhashable::Format)
    );
    assert_eq!(
        from_zip("gb", &zip_bytes(&[ZipEntry::stored("a.txt", &rom)])),
        Err(Unhashable::Format)
    );
    assert_eq!(from_zip("gb", &zip_bytes(&[])), Err(Unhashable::Format));
    assert_eq!(
        from_zip("gb", &zip_bytes(&[ZipEntry::stored("a.nes", &rom)])),
        Err(Unhashable::Format)
    );
}

#[test]
fn junk_and_truncated_archives_are_unsupported() {
    assert_eq!(from_zip("gb", b"not a zip at all"), Err(Unhashable::Format));
    assert_eq!(from_zip("gb", b""), Err(Unhashable::Format));
    let zip = zip_bytes(&[ZipEntry::stored("a.gb", &fill_image(2048))]);
    assert_eq!(
        from_zip("gb", &zip[..zip.len() - 10]),
        Err(Unhashable::Format)
    );
    assert_eq!(from_zip("gb", &zip[..30]), Err(Unhashable::Format));
}

#[test]
fn corrupt_entries_are_damaged() {
    let rom = fill_image(8192);
    let mut stored = zip_bytes(&[ZipEntry::stored("a.gb", &rom)]);
    stored[30 + 4 + 100] ^= 0xFF;
    assert_eq!(from_zip("gb", &stored), Err(Unhashable::Damaged));

    let mut deflated = zip_bytes(&[ZipEntry::deflated("a.gb", &rom)]);
    let mid = 30 + 4 + 40;
    deflated[mid] ^= 0xFF;
    deflated[mid + 1] ^= 0x55;
    assert_eq!(from_zip("gb", &deflated), Err(Unhashable::Damaged));

    let mut bad_offset = zip_bytes(&[ZipEntry::stored("a.gb", &rom)]);
    let start = central_start(&bad_offset);
    patch(&mut bad_offset, start + 42, &1_000_000u32.to_le_bytes());
    assert_eq!(from_zip("gb", &bad_offset), Err(Unhashable::Damaged));

    let mut bad_signature = zip_bytes(&[ZipEntry::stored("a.gb", &rom)]);
    patch(&mut bad_signature, 0, b"XXXX");
    assert_eq!(from_zip("gb", &bad_signature), Err(Unhashable::Damaged));
}

#[test]
fn entries_larger_than_declared_are_rejected_as_bombs() {
    let zeros = vec![0u8; 10 * 1024 * 1024];
    let mut zip = zip_bytes(&[ZipEntry::deflated("a.gb", &zeros)]);
    let start = central_start(&zip);
    patch(&mut zip, 22, &100u32.to_le_bytes());
    patch(&mut zip, start + 24, &100u32.to_le_bytes());
    assert_eq!(from_zip("gb", &zip), Err(Unhashable::Damaged));
}

#[test]
fn entries_shorter_than_declared_are_damaged() {
    let mut zip = zip_bytes(&[ZipEntry::deflated("a.gb", &fill_image(4096))]);
    let start = central_start(&zip);
    patch(&mut zip, 22, &9000u32.to_le_bytes());
    patch(&mut zip, start + 24, &9000u32.to_le_bytes());
    assert_eq!(from_zip("gb", &zip), Err(Unhashable::Damaged));
}

#[test]
fn inflated_data_is_capped_at_64_mib() {
    let cap = 64 * 1024 * 1024;
    let mut rom = vec![0u8; cap + 5000];
    rom[cap..].fill(0x77);
    let zip = zip_bytes(&[ZipEntry::deflated("big.gba", &rom)]);
    assert_eq!(from_zip("gba", &zip).unwrap(), md5_hex(&rom[..cap]));
}

#[test]
fn encrypted_unsupported_method_zip64_and_multi_disk_are_unsupported() {
    let rom = fill_image(2048);
    let base = zip_bytes(&[ZipEntry::stored("a.gb", &rom)]);
    let start = central_start(&base);

    let mut encrypted = base.clone();
    patch(&mut encrypted, start + 8, &1u16.to_le_bytes());
    assert_eq!(from_zip("gb", &encrypted), Err(Unhashable::Format));

    let mut method = base.clone();
    patch(&mut method, start + 10, &12u16.to_le_bytes());
    assert_eq!(from_zip("gb", &method), Err(Unhashable::Format));

    let mut zip64 = base.clone();
    let eocd = zip64.len() - 22;
    patch(&mut zip64, eocd + 16, &u32::MAX.to_le_bytes());
    assert_eq!(from_zip("gb", &zip64), Err(Unhashable::Format));

    let mut big_entry = base.clone();
    patch(&mut big_entry, start + 24, &u32::MAX.to_le_bytes());
    assert_eq!(from_zip("gb", &big_entry), Err(Unhashable::Format));

    let mut disks = base.clone();
    let eocd = disks.len() - 22;
    patch(&mut disks, eocd + 4, &1u16.to_le_bytes());
    assert_eq!(from_zip("gb", &disks), Err(Unhashable::Format));

    let mut entry_disk = base.clone();
    patch(&mut entry_disk, start + 34, &1u16.to_le_bytes());
    assert_eq!(from_zip("gb", &entry_disk), Err(Unhashable::Format));

    let mut locator = base.clone();
    let at = locator.len() - 22;
    let tail = locator.split_off(at);
    locator.extend_from_slice(&[0x50, 0x4b, 0x06, 0x07]);
    locator.extend_from_slice(&[0; 16]);
    locator.extend_from_slice(&tail);
    assert_eq!(from_zip("gb", &locator), Err(Unhashable::Format));
}

#[test]
fn oversized_central_directory_is_too_large() {
    let mut zip = zip_bytes(&[ZipEntry::stored("a.gb", &fill_image(100))]);
    let eocd = zip.len() - 22;
    patch(&mut zip, eocd + 12, &(9u32 * 1024 * 1024).to_le_bytes());
    assert_eq!(from_zip("gb", &zip), Err(Unhashable::TooLarge));
}

#[test]
fn a_directory_pointing_past_the_end_is_damaged() {
    let mut zip = zip_bytes(&[ZipEntry::stored("a.gb", &fill_image(100))]);
    let eocd = zip.len() - 22;
    patch(&mut zip, eocd + 16, &5_000_000u32.to_le_bytes());
    assert_eq!(from_zip("gb", &zip), Err(Unhashable::Damaged));
}

#[test]
fn cancelling_stops_inflation() {
    let zip = zip_bytes(&[ZipEntry::deflated("a.gb", &vec![0u8; 8 * 1024 * 1024])]);
    let dir = TempDir::new("zip-cancel");
    let path = dir.write("rom.zip", &zip);
    let calls = Cell::new(0);
    let cancel = || {
        calls.set(calls.get() + 1);
        calls.get() > 5
    };
    assert_eq!(identify(&path, "gb", &cancel), Err(Unhashable::Cancelled));
}

#[test]
fn zip_files_for_arcade_are_never_opened() {
    let dir = TempDir::new("zip-arcade");
    let path = dir.write("game.zip", b"junk");
    assert_eq!(
        identify(&path, "arcade", &never).unwrap()[0].md5,
        md5_hex(b"game")
    );
}
