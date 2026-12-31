use crate::romhash::fixtures::*;
use crate::romhash::{identify, Unhashable};
use std::cell::Cell;
use std::path::PathBuf;

fn cue_for(bin: &str, mode: &str) -> String {
    format!("FILE \"{bin}\" BINARY\r\n  TRACK 01 {mode}\r\n    INDEX 01 00:00:00\r\n")
}

fn run(dir: &TempDir, system: &str, file: &str) -> Result<String, Unhashable> {
    identify(&dir.path().join(file), system, &never).map(|h| h[0].md5.clone())
}

fn disc(system: &str, name: &str, image: &[u8]) -> Result<String, Unhashable> {
    let dir = TempDir::new("disc");
    dir.write(name, image);
    run(&dir, system, name)
}

fn via_cue(system: &str, image: &[u8]) -> Result<String, Unhashable> {
    let dir = TempDir::new("disc-cue");
    dir.write("game.bin", image);
    dir.write("game.cue", cue_for("game.bin", "MODE1/2048").as_bytes());
    run(&dir, system, "game.cue")
}

#[test]
fn playstation_matches_the_official_vectors() {
    let cases = [
        ("SLUS_007.45", "db433fb038cde4fb15c144e8c7dea6e3"),
        ("\\SLUS_007.45", "db433fb038cde4fb15c144e8c7dea6e3"),
        ("bin\\SCES_012.37", "674018e23a4052113665dfb264e9c2fc"),
    ];
    for (name, expected) in cases {
        let image = psx_bin(name, 0x07D800);
        assert_eq!(via_cue("ps1", &image).unwrap(), expected, "{name}");
        assert_eq!(disc("ps1", "game.iso", &image).unwrap(), expected, "{name}");
        assert_eq!(disc("ps1", "game.bin", &image).unwrap(), expected, "{name}");
    }
}

#[test]
fn playstation_falls_back_to_psx_exe_without_system_cnf() {
    let size: usize = 0x12000;
    let mut iso = Iso::new(size.div_ceil(2048) + 20, "HOMEBREW");
    let exe = iso.add("PSX.EXE", None, size);
    iso.image[exe..exe + 8].copy_from_slice(b"PS-X EXE");
    iso.image[exe + 28..exe + 32].copy_from_slice(&((size - 2048) as u32).to_le_bytes());
    assert_eq!(
        via_cue("ps1", &iso.image).unwrap(),
        "e494c79a7315be0dc3e8571c45df162c"
    );
}

#[test]
fn playstation_exe_size_comes_from_the_ps_x_header_or_else_the_directory() {
    let mut image = psx_bin("SLUS_007.45", 0x07D800);
    let start = image.windows(8).position(|w| w == b"PS-X EXE").unwrap();
    image[start + 28..start + 32].copy_from_slice(&2048u32.to_le_bytes());
    let mut expected = b"SLUS_007.45".to_vec();
    expected.extend_from_slice(&image[start..start + 4096]);
    assert_eq!(via_cue("ps1", &image).unwrap(), md5_hex(&expected));

    image[start..start + 8].copy_from_slice(b"NOT-AN-E");
    let mut expected = b"SLUS_007.45".to_vec();
    expected.extend_from_slice(&image[start..start + 0x07D800]);
    assert_eq!(via_cue("ps1", &image).unwrap(), md5_hex(&expected));
}

#[test]
fn playstation_through_an_m3u_playlist() {
    let image = psx_bin("SLUS_007.45", 0x07D800);
    let dir = TempDir::new("disc-m3u");
    dir.write("discs/game.bin", &image);
    dir.write(
        "discs/game.cue",
        cue_for("game.bin", "MODE1/2048").as_bytes(),
    );
    dir.write(
        "game.m3u",
        b"#EXTM3U\r\n\r\ndiscs/game.cue\r\ndiscs/other.cue\r\n",
    );
    assert_eq!(
        run(&dir, "ps1", "game.m3u").unwrap(),
        "db433fb038cde4fb15c144e8c7dea6e3"
    );
}

#[test]
fn playstation_two_matches_the_official_vector_and_rejects_playstation_discs() {
    let ps2 = ps2_bin("SLUS_200.64", 0x07D800);
    assert_eq!(
        disc("ps2", "game.iso", &ps2).unwrap(),
        "01a517e4ad72c6c2654d1b839be7579d"
    );
    assert_eq!(
        via_cue("ps2", &ps2).unwrap(),
        "01a517e4ad72c6c2654d1b839be7579d"
    );
    let ps1 = psx_bin("SLUS_007.45", 0x07D800);
    assert_eq!(disc("ps2", "game.iso", &ps1), Err(Unhashable::Damaged));
    assert_eq!(disc("ps1", "game.iso", &ps2), Err(Unhashable::Damaged));
}

#[test]
fn boot_names_longer_than_63_bytes_are_cut() {
    let long = "A".repeat(70);
    let image = psx_bin(&long, 4096);
    assert_eq!(disc("ps1", "game.iso", &image), Err(Unhashable::Damaged));
}

#[test]
fn psp_matches_the_official_vector() {
    let sfo = fill_image(690);
    let eboot = fill_image(273470);
    let mut iso = Iso::new(160, "TEST");
    iso.add("PSP_GAME\\PARAM.SFO", Some(sfo.as_slice()), sfo.len());
    iso.add(
        "PSP_GAME\\SYSDIR\\EBOOT.BIN",
        Some(eboot.as_slice()),
        eboot.len(),
    );
    assert_eq!(
        disc("psp", "game.iso", &iso.image).unwrap(),
        "27ec2f9b7238b2ef29af31ddd254f201"
    );
    let mut expected = sfo.clone();
    expected.extend_from_slice(&eboot);
    assert_eq!(md5_hex(&expected), "27ec2f9b7238b2ef29af31ddd254f201");
}

#[test]
fn psp_video_discs_and_missing_executables_are_damaged() {
    let sfo = fill_image(690);
    let eboot = fill_image(273470);
    let mut video = Iso::new(160, "TEST");
    video.add(
        "PSP_GAME\\SYSDIR\\UPDATE\\EBOOT.BIN",
        Some(eboot.as_slice()),
        eboot.len(),
    );
    video.add("UMD_VIDEO\\PARAM.SFO", Some(sfo.as_slice()), sfo.len());
    assert_eq!(
        disc("psp", "game.iso", &video.image),
        Err(Unhashable::Damaged)
    );
    let mut no_boot = Iso::new(160, "TEST");
    no_boot.add("PSP_GAME\\PARAM.SFO", Some(sfo.as_slice()), sfo.len());
    assert_eq!(
        disc("psp", "game.iso", &no_boot.image),
        Err(Unhashable::Damaged)
    );
}

#[test]
fn psp_pbp_files_are_hashed_whole() {
    assert_eq!(
        disc("psp", "eboot.pbp", &fill_image(3532124)).unwrap(),
        "fcde8760893b09e508e5f4fe642eb132"
    );
}

#[test]
fn saturn_hashes_the_first_512_bytes_of_sector_zero() {
    let mut sector = vec![0u8; 2048];
    sector[..512].copy_from_slice(&fill_image(512));
    sector[..16].copy_from_slice(b"SEGA SEGASATURN ");
    sector[600] = 9;
    assert_eq!(
        disc("saturn", "game.iso", &sector).unwrap(),
        "4cd9c8e41cd8d137be15bbe6a93ae1d8"
    );
    assert_eq!(
        via_cue("saturn", &sector).unwrap(),
        "4cd9c8e41cd8d137be15bbe6a93ae1d8"
    );
    let mut wrong = sector.clone();
    wrong[0] = b'X';
    assert_eq!(disc("saturn", "game.iso", &wrong), Err(Unhashable::Damaged));
    let mut sega_cd = sector.clone();
    sega_cd[..16].copy_from_slice(b"SEGADISCSYSTEM  ");
    assert_eq!(
        disc("saturn", "game.iso", &sega_cd),
        Err(Unhashable::Damaged)
    );
}

fn dreamcast_dir(track3: &[u8], extra: &[(&str, &[u8])], gdi: &str) -> TempDir {
    let dir = TempDir::new("dc");
    dir.write("track03.bin", track3);
    for (name, data) in extra {
        dir.write(name, data);
    }
    dir.write("game.gdi", gdi.as_bytes());
    dir
}

#[test]
fn dreamcast_gdi_with_the_boot_file_in_track_three() {
    let image = dreamcast_bin(45000, 1458208);
    let dir = dreamcast_dir(
        &image,
        &[],
        "3\r\n1 0 4 2352 track01.bin 0\r\n2 450 0 2352 track02.raw 0\r\n3 45000 4 2048 track03.bin 0\r\n",
    );
    assert_eq!(
        run(&dir, "dreamcast", "game.gdi").unwrap(),
        "2a550500caee9f06e5d061fe10a46f6e"
    );
}

#[test]
fn dreamcast_gdi_with_the_boot_file_in_the_last_track() {
    let image = dreamcast_bin(548106, 1830912);
    let dir = dreamcast_dir(
        &image,
        &[("track26.bin", &image)],
        "26\n3 45000 4 2048 track03.bin 0\n26 548106 4 2048 track26.bin 0\n",
    );
    assert_eq!(
        run(&dir, "dreamcast", "game.gdi").unwrap(),
        "771e56aff169230ede4505013a4bcf9f"
    );
}

#[test]
fn dreamcast_gdi_with_quoted_names_and_raw_sectors() {
    let image = dreamcast_bin(45000, 1458208);
    let raw = convert_to_2352(&image, 45000);
    let dir = dreamcast_dir(
        &raw,
        &[],
        "3\n1 0 4 2352 \"track 01.bin\" 0\n3 45000 4 2352 \"track03.bin\" 0\n",
    );
    assert_eq!(
        run(&dir, "dreamcast", "game.gdi").unwrap(),
        "2a550500caee9f06e5d061fe10a46f6e"
    );
}

#[test]
fn dreamcast_cue_with_five_files_uses_the_sector_header_for_the_start_lba() {
    let image = convert_to_2352(&dreamcast_bin(45000, 1697028), 45000);
    let cue = concat!(
        "FILE \"track01.bin\" BINARY\n  TRACK 01 MODE1/2352\n    INDEX 01 00:00:00\n",
        "FILE \"track02.bin\" BINARY\n  TRACK 02 AUDIO\n    INDEX 00 00:00:00\n    INDEX 01 00:02:00\n",
        "FILE \"track03.bin\" BINARY\n  TRACK 03 MODE1/2352\n    INDEX 01 00:00:00\n",
        "FILE \"track04.bin\" BINARY\n  TRACK 04 AUDIO\n    INDEX 00 00:00:00\n    INDEX 01 00:02:00\n",
        "FILE \"track05.bin\" BINARY\n  TRACK 05 MODE1/2352\n    INDEX 00 00:00:00\n    INDEX 01 00:03:00\n",
    );
    let dir = TempDir::new("dc-cue");
    dir.write("game.cue", cue.as_bytes());
    dir.write("track01.bin", &image[..1425312]);
    dir.write("track02.bin", &image[..1589952]);
    dir.write("track03.bin", &image);
    dir.write("track04.bin", &image[..1237152]);
    dir.write("track05.bin", &image);
    assert_eq!(
        run(&dir, "dreamcast", "game.cue").unwrap(),
        "c952864c3364591d2a8793ce2cfbf3a0"
    );
}

#[test]
fn dreamcast_without_a_gd_rom_marker_or_boot_file_is_damaged() {
    let mut image = dreamcast_bin(45000, 4096);
    let mut no_marker = image.clone();
    no_marker[0] = b'X';
    let dir = dreamcast_dir(&no_marker, &[], "3\n3 45000 4 2048 track03.bin 0\n");
    assert_eq!(run(&dir, "dreamcast", "game.gdi"), Err(Unhashable::Damaged));
    image[96..112].fill(b' ');
    let dir = dreamcast_dir(&image, &[], "3\n3 45000 4 2048 track03.bin 0\n");
    assert_eq!(run(&dir, "dreamcast", "game.gdi"), Err(Unhashable::Damaged));
    let mut missing = dreamcast_bin(45000, 4096);
    missing[96..104].copy_from_slice(b"NOPE.BIN");
    let dir = dreamcast_dir(&missing, &[], "3\n3 45000 4 2048 track03.bin 0\n");
    assert_eq!(run(&dir, "dreamcast", "game.gdi"), Err(Unhashable::Damaged));
}

#[test]
fn dreamcast_needs_an_index_file() {
    assert_eq!(
        disc("dreamcast", "game.iso", &dreamcast_bin(0, 4096)),
        Err(Unhashable::Format)
    );
    assert_eq!(
        disc("dreamcast", "game.bin", &dreamcast_bin(0, 4096)),
        Err(Unhashable::Format)
    );
}

#[test]
fn unsupported_disc_formats_return_without_touching_the_file() {
    let missing = PathBuf::from("Z:\\definitely\\not\\here");
    for (system, name) in [
        ("ps1", "a.chd"),
        ("ps1", "a.ccd"),
        ("ps1", "a.mds"),
        ("ps1", "a.pbp"),
        ("ps1", "a.ecm"),
        ("ps2", "a.chd"),
        ("ps2", "a.cso"),
        ("ps2", "a.zso"),
        ("ps2", "a.gz"),
        ("psp", "a.cso"),
        ("psp", "a.chd"),
        ("saturn", "a.chd"),
        ("saturn", "a.mds"),
        ("dreamcast", "a.cdi"),
        ("dreamcast", "a.chd"),
        ("gc", "a.rvz"),
        ("gc", "a.gcz"),
        ("gc", "a.ciso"),
        ("gc", "a.wia"),
        ("gc", "a.dol"),
        ("snes", "a.7z"),
    ] {
        assert_eq!(
            identify(&missing.join(name), system, &never),
            Err(Unhashable::Format),
            "{system} {name}"
        );
    }
}

#[test]
fn truncated_images_are_damaged() {
    let image = psx_bin("SLUS_007.45", 0x07D800);
    let cut = &image[..image.len() - 100 * 2048];
    assert_eq!(disc("ps1", "game.iso", cut), Err(Unhashable::Damaged));
    assert_eq!(
        disc("ps1", "game.iso", &image[..2048 * 16 + 1000]),
        Err(Unhashable::Format)
    );
    assert_eq!(disc("ps1", "game.iso", &[]), Err(Unhashable::Damaged));
}

#[test]
fn cancelling_stops_a_large_executable_hash() {
    let image = psx_bin("SLUS_007.45", 0x07D800);
    let dir = TempDir::new("disc-cancel");
    let path = dir.write("game.iso", &image);
    let calls = Cell::new(0);
    let cancel = || {
        calls.set(calls.get() + 1);
        calls.get() > 40
    };
    assert_eq!(identify(&path, "ps1", &cancel), Err(Unhashable::Cancelled));
}

#[test]
fn a_missing_file_is_unreadable() {
    let dir = TempDir::new("disc-missing");
    assert_eq!(run(&dir, "ps1", "game.cue"), Err(Unhashable::Unreadable));
    assert_eq!(run(&dir, "ps1", "game.iso"), Err(Unhashable::Unreadable));
}
