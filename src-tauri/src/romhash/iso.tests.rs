use super::*;
use crate::romhash::fixtures::{fill_image, md5_hex, never, Iso, TempDir};
use crate::romhash::io::finish;
use crate::romhash::track::{Kind, Select, Source};
use std::cell::Cell;

fn open(dir: &TempDir, image: &[u8]) -> Track {
    let path = dir.write("disc.iso", image);
    Source {
        path,
        kind: Kind::Bare,
    }
    .open(Select::Number(1))
    .unwrap()
    .unwrap()
}

fn lookup(iso: &Iso, name: &[u8]) -> Option<Found> {
    let dir = TempDir::new("iso");
    let mut track = open(&dir, &iso.image);
    find_file(&mut track, name, &never).unwrap()
}

#[test]
fn finds_files_in_the_root_and_in_folders_ignoring_case_and_version() {
    let mut iso = Iso::new(40, "TEST");
    iso.add("SYSTEM.CNF", Some(b"BOOT=x".as_slice()), 6);
    iso.add("DIR\\SUB\\FILE.BIN", Some(b"hello".as_slice()), 5);
    let root = lookup(&iso, b"SYSTEM.CNF").unwrap();
    assert_eq!(root.size, 6);
    assert_eq!(lookup(&iso, b"system.cnf"), Some(root));
    assert_eq!(lookup(&iso, b"\\SYSTEM.CNF"), Some(root));
    let nested = lookup(&iso, b"DIR\\SUB\\FILE.BIN").unwrap();
    assert_eq!(nested.size, 5);
    assert_eq!(lookup(&iso, b"dir\\sub\\file.bin"), Some(nested));
    assert_eq!(lookup(&iso, b"DIR\\FILE.BIN"), None);
    assert_eq!(lookup(&iso, b"DIR\\SUB\\MISSING.BIN"), None);
    assert_eq!(lookup(&iso, b"NOPE"), None);
}

#[test]
fn a_name_must_match_whole_or_up_to_the_version_separator() {
    let mut iso = Iso::new(40, "TEST");
    iso.add("FOOBAR.BIN", Some(b"x".as_slice()), 1);
    assert_eq!(lookup(&iso, b"FOO"), None);
    assert_eq!(lookup(&iso, b"FOOBAR"), None);
    assert!(lookup(&iso, b"FOOBAR.BIN").is_some());
}

#[test]
fn a_file_name_is_not_a_folder_and_deep_paths_are_cut_off() {
    let mut iso = Iso::new(40, "TEST");
    iso.add("A.BIN", Some(b"x".as_slice()), 1);
    assert_eq!(lookup(&iso, b"A.BIN\\B.BIN"), None);
    let deep = vec!["A"; 200].join("\\");
    assert_eq!(lookup(&iso, deep.as_bytes()), None);
}

#[test]
fn a_directory_that_points_to_itself_cannot_loop() {
    let mut iso = Iso::new(40, "TEST");
    iso.add("LOOP\\X.BIN", Some(b"x".as_slice()), 1);
    let sector = usize::from(iso.image[17 * 2048 + 2]);
    let at = sector * 2048 + 53;
    iso.image[at] = 37;
    iso.image[at + 2] = sector as u8;
    iso.image[at + 25] = 2;
    iso.image[at + 32] = 4;
    iso.image[at + 33..at + 37].copy_from_slice(b"LOOP");
    assert!(lookup(&iso, b"LOOP\\LOOP\\LOOP\\X.BIN").is_some());
    let path = ["LOOP"; 16].join("\\") + "\\X.BIN";
    assert_eq!(lookup(&iso, path.as_bytes()), None);
    let endless = ["LOOP"; 100_000].join("\\");
    assert_eq!(lookup(&iso, endless.as_bytes()), None);
}

#[test]
fn zero_length_and_oversized_records_end_the_scan() {
    let mut iso = Iso::new(40, "TEST");
    iso.add("A.BIN", Some(b"x".as_slice()), 1);
    iso.add("B.BIN", Some(b"y".as_slice()), 1);
    let first = 17 * 2048;
    iso.image[first] = 0;
    assert_eq!(lookup(&iso, b"B.BIN"), None);
    let mut iso = Iso::new(40, "TEST");
    iso.add("A.BIN", Some(b"x".as_slice()), 1);
    iso.image[17 * 2048] = 255;
    for _ in 0..3 {
        assert_eq!(lookup(&iso, b"B.BIN"), None);
    }
}

#[test]
fn root_directories_may_span_several_sectors_but_folders_do_not() {
    let mut iso = Iso::new(60, "TEST");
    let pvd = 16 * 2048;
    iso.image[pvd + 156 + 10..pvd + 156 + 14].copy_from_slice(&(2u32 * 2048).to_le_bytes());
    let second = 18 * 2048;
    let name = b"LATE.BIN";
    iso.image[second] = 33 + name.len() as u8 + 2;
    iso.image[second + 2] = 30;
    iso.image[second + 10] = 7;
    iso.image[second + 32] = name.len() as u8 + 2;
    iso.image[second + 33..second + 33 + name.len()].copy_from_slice(name);
    iso.image[second + 33 + name.len()] = b';';
    iso.image[second + 34 + name.len()] = b'1';
    assert_eq!(lookup(&iso, b"LATE.BIN"), Some(Found { lba: 30, size: 7 }));
    iso.image[pvd + 156 + 10..pvd + 156 + 14].copy_from_slice(&2048u32.to_le_bytes());
    assert_eq!(lookup(&iso, b"LATE.BIN"), None);
}

#[test]
fn huge_directory_sizes_are_capped_and_images_may_end_early() {
    let mut iso = Iso::new(40, "TEST");
    let pvd = 16 * 2048;
    iso.image[pvd + 156 + 10..pvd + 156 + 14].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(lookup(&iso, b"NOPE.BIN"), None);
    let dir = TempDir::new("iso-short");
    let mut track = open(&dir, &iso.image[..19 * 2048]);
    assert_eq!(find_file(&mut track, b"NOPE.BIN", &never).unwrap(), None);
    let path = dir.write("tiny.iso", &iso.image[..16 * 2048 + 100]);
    let source = Source {
        path,
        kind: Kind::Bare,
    };
    assert_eq!(
        source.open(Select::Number(1)).err(),
        Some(Unhashable::Format)
    );
}

#[test]
fn directory_scans_are_cancellable() {
    let mut iso = Iso::new(40, "TEST");
    let pvd = 16 * 2048;
    iso.image[pvd + 156 + 10..pvd + 156 + 14].copy_from_slice(&(30u32 * 2048).to_le_bytes());
    let dir = TempDir::new("iso-cancel");
    let mut track = open(&dir, &iso.image);
    let calls = Cell::new(0);
    let cancel = || {
        calls.set(calls.get() + 1);
        calls.get() > 3
    };
    assert_eq!(
        find_file(&mut track, b"NOPE.BIN", &cancel),
        Err(Unhashable::Cancelled)
    );
}

#[test]
fn hash_file_covers_the_exact_size_across_sectors() {
    let data = fill_image(5000);
    let mut iso = Iso::new(40, "TEST");
    iso.add("DATA.BIN", Some(data.as_slice()), data.len());
    let dir = TempDir::new("iso-hash");
    let mut track = open(&dir, &iso.image);
    let found = find_file(&mut track, b"DATA.BIN", &never).unwrap().unwrap();
    let mut md5 = Md5::new();
    hash_file(&mut md5, &mut track, found, &never).unwrap();
    assert_eq!(finish(md5), md5_hex(&data));
}

#[test]
fn hash_file_with_size_zero_hashes_nothing_and_a_truncated_file_is_damaged() {
    let mut iso = Iso::new(40, "TEST");
    iso.add("EMPTY.BIN", Some(b"".as_slice()), 0);
    iso.add("BIG.BIN", Some(vec![1u8; 3000].as_slice()), 3000);
    let dir = TempDir::new("iso-hash2");
    let mut track = open(&dir, &iso.image);
    let empty = find_file(&mut track, b"EMPTY.BIN", &never)
        .unwrap()
        .unwrap();
    let mut md5 = Md5::new();
    hash_file(&mut md5, &mut track, empty, &never).unwrap();
    assert_eq!(finish(md5), md5_hex(&[]));
    let big = find_file(&mut track, b"BIG.BIN", &never).unwrap().unwrap();
    let lied = Found {
        size: 100 * 2048,
        ..big
    };
    let mut md5 = Md5::new();
    assert_eq!(
        hash_file(&mut md5, &mut track, lied, &never),
        Err(Unhashable::Damaged)
    );
    let outside = Found {
        lba: 4000,
        size: 10,
    };
    assert_eq!(
        hash_file(&mut Md5::new(), &mut track, outside, &never),
        Err(Unhashable::Damaged)
    );
}

#[test]
fn a_record_that_ends_at_the_sector_boundary_is_read_without_overrunning() {
    let mut sector = vec![0u8; SECTOR];
    let at = 2005;
    sector[at] = 43;
    sector[at + 33..at + 43].copy_from_slice(b"ABCDEFGHIJ");
    sector[at + 32] = 12;
    assert!(!record_matches(&sector, at, b"ABCDEFGHIJ"));
    sector[at + 32] = 10;
    assert!(record_matches(&sector, at, b"ABCDEFGHIJ"));
    assert!(record_matches(&sector, at, b"abcdefghij"));
    assert!(!record_matches(&sector, at, b"ABCDEFGHIJK"));
}
