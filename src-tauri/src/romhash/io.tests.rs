use super::*;
use crate::romhash::fixtures::{fill_image, md5_hex, never, TempDir};
use std::cell::Cell;

#[test]
fn fill_image_matches_the_rcheevos_generic_vector() {
    assert_eq!(
        md5_hex(&fill_image(131072)),
        "a0f425b23200568132ba76b2405e3933"
    );
    assert_eq!(
        md5_hex(&fill_image(32768)),
        "6a2305a2b6675a97ff792709be1ca857"
    );
}

#[test]
fn feed_swaps_and_reverses_whole_units_only() {
    let mut input = MemInput::new(vec![1, 2, 3, 4, 5, 6, 7]);
    let mut md5 = Md5::new();
    feed(&mut md5, &mut input, 0, 7, Order::Swap16, &never).unwrap();
    assert_eq!(finish(md5), md5_hex(&[2, 1, 4, 3, 6, 5, 7]));
    let mut md5 = Md5::new();
    feed(&mut md5, &mut input, 0, 7, Order::Reverse32, &never).unwrap();
    assert_eq!(finish(md5), md5_hex(&[4, 3, 2, 1, 5, 6, 7]));
}

#[test]
fn feed_rejects_ranges_beyond_the_input_and_overflow() {
    let mut input = MemInput::new(vec![0; 10]);
    let mut md5 = Md5::new();
    assert_eq!(
        feed(&mut md5, &mut input, 4, 7, Order::Plain, &never),
        Err(Unhashable::Damaged)
    );
    assert_eq!(
        feed(&mut md5, &mut input, u64::MAX, 2, Order::Plain, &never),
        Err(Unhashable::Damaged)
    );
}

#[test]
fn feed_checks_cancellation_at_least_every_chunk() {
    let mut input = MemInput::new(vec![0; 4 * CHUNK]);
    let calls = Cell::new(0);
    let cancel = || {
        calls.set(calls.get() + 1);
        calls.get() > 2
    };
    let mut md5 = Md5::new();
    assert_eq!(
        feed(
            &mut md5,
            &mut input,
            0,
            4 * CHUNK as u64,
            Order::Plain,
            &cancel
        ),
        Err(Unhashable::Cancelled)
    );
    assert_eq!(calls.get(), 3);
}

#[test]
fn files_are_read_in_place_and_short_reads_are_reported() {
    let dir = TempDir::new("io");
    let path = dir.write("a.bin", &[9; 100]);
    let mut input = FileInput::open(&path).unwrap();
    assert_eq!(input.size(), 100);
    assert_eq!(read_up_to(&mut input, 90, 50).unwrap().len(), 10);
    assert_eq!(read_up_to(&mut input, 100, 4).unwrap().len(), 0);
    assert_eq!(read_exact_at(&mut input, 90, 50), Err(Unhashable::Damaged));
}

#[test]
fn only_regular_files_open() {
    let dir = TempDir::new("io-kinds");
    assert_eq!(
        FileInput::open(&dir.path().join("missing.bin")).err(),
        Some(Unhashable::Unreadable)
    );
    assert_eq!(FileInput::open(dir.path()).err(), Some(Unhashable::Format));
    assert_eq!(require_regular(dir.path()), Err(Unhashable::Format));
}

#[cfg(unix)]
#[test]
fn symlinks_are_refused() {
    let dir = TempDir::new("io-link");
    let target = dir.write("real.bin", b"abc");
    let link = dir.path().join("link.bin");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    assert_eq!(FileInput::open(&link).err(), Some(Unhashable::Format));
}

#[test]
fn little_and_big_endian_helpers() {
    assert_eq!(le16(&[1, 2]), 0x0201);
    assert_eq!(le24(&[1, 2, 3]), 0x030201);
    assert_eq!(le32(&[1, 2, 3, 4]), 0x04030201);
    assert_eq!(be32(&[1, 2, 3, 4]), 0x01020304);
}
