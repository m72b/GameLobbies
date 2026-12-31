use crate::romhash::fixtures::*;
use crate::romhash::{identify, Unhashable};

fn gc(name: &str, image: &[u8]) -> Result<String, Unhashable> {
    let dir = TempDir::new("gc");
    let path = dir.write(name, image);
    identify(&path, "gc", &never).map(|h| h[0].md5.clone())
}

fn small_disc() -> Vec<u8> {
    let mut image = vec![0u8; 0x10000];
    image[0x1C..0x20].copy_from_slice(&[0xC2, 0x33, 0x9F, 0x3D]);
    image[0x420..0x424].copy_from_slice(&0x3000u32.to_be_bytes());
    image[0x3000..0x3004].copy_from_slice(&0x4000u32.to_be_bytes());
    image[0x3090..0x3094].copy_from_slice(&100u32.to_be_bytes());
    image[0x3004..0x3008].copy_from_slice(&0x5000u32.to_be_bytes());
    image[0x3094..0x3098].copy_from_slice(&0u32.to_be_bytes());
    image[0x3000 + 17 * 4..0x3000 + 17 * 4 + 4].copy_from_slice(&0x6000u32.to_be_bytes());
    image[0x3090 + 17 * 4..0x3090 + 17 * 4 + 4].copy_from_slice(&50u32.to_be_bytes());
    for (i, b) in image.iter_mut().enumerate().skip(0x4000) {
        *b = (i % 251) as u8;
    }
    image
}

#[test]
fn matches_the_official_32_mib_vector() {
    assert_eq!(
        gc("game.iso", &gamecube_iso(32)).unwrap(),
        "c7803b704fa43d22d8f6e55f4789cb45"
    );
    assert_eq!(gc("game.gcm", &gamecube_iso(2)).unwrap().len(), 32);
}

#[test]
fn hashes_the_header_then_each_non_empty_dol_segment_in_order() {
    let image = small_disc();
    let mut expected = image[..0x2460].to_vec();
    expected.extend_from_slice(&image[0x4000..0x4064]);
    expected.extend_from_slice(&image[0x6000..0x6032]);
    assert_eq!(gc("game.iso", &image).unwrap(), md5_hex(&expected));
}

#[test]
fn the_header_grows_with_the_apploader_up_to_one_mib() {
    let mut image = small_disc();
    image[0x2454..0x2458].copy_from_slice(&0x100u32.to_be_bytes());
    image[0x2458..0x245C].copy_from_slice(&0x20u32.to_be_bytes());
    let mut expected = image[..0x2460 + 0x120].to_vec();
    expected.extend_from_slice(&image[0x4000..0x4064]);
    expected.extend_from_slice(&image[0x6000..0x6032]);
    assert_eq!(gc("game.iso", &image).unwrap(), md5_hex(&expected));
}

#[test]
fn bad_magic_and_truncated_discs_are_damaged() {
    let mut image = small_disc();
    image[0x1C] = 0;
    assert_eq!(gc("game.iso", &image), Err(Unhashable::Damaged));
    assert_eq!(gc("game.iso", &[1; 10]), Err(Unhashable::Damaged));
    let image = small_disc();
    assert_eq!(gc("game.iso", &image[..0x4010]), Err(Unhashable::Damaged));
    assert_eq!(gc("game.iso", &image[..0x2000]), Err(Unhashable::Damaged));
}

#[test]
fn dol_segments_outside_the_disc_are_damaged_and_huge_ones_too_large() {
    let mut image = small_disc();
    image[0x3090..0x3094].copy_from_slice(&0x100000u32.to_be_bytes());
    assert_eq!(gc("game.iso", &image), Err(Unhashable::Damaged));
    let mut image = small_disc();
    for ix in 0..18 {
        image[0x3090 + ix * 4..0x3094 + ix * 4].copy_from_slice(&0x1000_0000u32.to_be_bytes());
    }
    assert_eq!(gc("game.iso", &image), Err(Unhashable::TooLarge));
    let mut image = small_disc();
    image[0x420..0x424].copy_from_slice(&0xFFFF_FF00u32.to_be_bytes());
    assert_eq!(gc("game.iso", &image), Err(Unhashable::Damaged));
}

#[test]
fn compressed_and_executable_formats_are_unsupported() {
    for name in ["a.rvz", "a.gcz", "a.ciso", "a.wia", "a.dol", "a.elf"] {
        assert_eq!(gc(name, &small_disc()), Err(Unhashable::Format), "{name}");
    }
}
