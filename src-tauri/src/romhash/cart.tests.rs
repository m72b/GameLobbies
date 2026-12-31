use crate::romhash::fixtures::*;
use crate::romhash::{identify, RomHash, Unhashable};

fn one(system: &str, name: &str, data: &[u8]) -> Result<String, Unhashable> {
    let dir = TempDir::new("cart");
    let path = dir.write(name, data);
    identify(&path, system, &never).map(|hashes| hashes[0].md5.clone())
}

#[test]
fn whole_file_systems_match_the_official_vectors() {
    let cases: [(&str, &str, usize, &str); 6] = [
        ("gb", "test.gb", 131072, "a0f425b23200568132ba76b2405e3933"),
        (
            "gb",
            "test.gbc",
            2097152,
            "cf86acf519625a25a17b1246975e90ae",
        ),
        (
            "gba",
            "test.gba",
            4194304,
            "a247ec8a8c42e18fcb80702dfadac14b",
        ),
        (
            "genesis",
            "test.md",
            1048576,
            "da9461b3b0f74becc3ccf6c2a094c516",
        ),
        (
            "genesis",
            "test.bin",
            131072,
            "a0f425b23200568132ba76b2405e3933",
        ),
        ("gb", "test.sgb", 32768, "6a2305a2b6675a97ff792709be1ca857"),
    ];
    for (system, name, size, expected) in cases {
        assert_eq!(
            one(system, name, &fill_image(size)).unwrap(),
            expected,
            "{name}"
        );
    }
}

#[test]
fn every_console_id_of_the_system_gets_the_same_hash() {
    let dir = TempDir::new("cart-ids");
    let path = dir.write("test.gb", &fill_image(131072));
    let hashes = identify(&path, "gb", &never).unwrap();
    let md5 = "a0f425b23200568132ba76b2405e3933".to_string();
    assert_eq!(
        hashes,
        vec![
            RomHash {
                console_id: 4,
                md5: md5.clone()
            },
            RomHash { console_id: 6, md5 }
        ]
    );
}

#[test]
fn nes_skips_the_ines_and_fds_headers() {
    assert_eq!(
        one("nes", "a.nes", &nes_file(32, false)).unwrap(),
        "6a2305a2b6675a97ff792709be1ca857"
    );
    assert_eq!(
        one("nes", "a.nes", &nes_file(32, true)).unwrap(),
        "6a2305a2b6675a97ff792709be1ca857"
    );
    assert_eq!(
        one("nes", "a.nes", &nes_file(256, false)).unwrap(),
        "545d527301b8ae148153988d6c4fcb84"
    );
    assert_eq!(
        one("nes", "a.fds", &fds_file(2, false)).unwrap(),
        "fd770d4d34c00760fabda6ad294a8f0b"
    );
    assert_eq!(
        one("nes", "a.fds", &fds_file(2, true)).unwrap(),
        "fd770d4d34c00760fabda6ad294a8f0b"
    );
}

#[test]
fn nes_header_is_only_skipped_when_the_file_is_larger_than_it() {
    let tiny = b"NES\x1a0123456789ab";
    assert_eq!(tiny.len(), 16);
    assert_eq!(one("nes", "a.nes", tiny).unwrap(), md5_hex(tiny));
    let bigger = b"NES\x1a0123456789abc";
    assert_eq!(one("nes", "a.nes", bigger).unwrap(), md5_hex(&bigger[16..]));
}

#[test]
fn snes_skips_a_512_byte_copier_header() {
    assert_eq!(
        one("snes", "a.smc", &fill_image(524288)).unwrap(),
        "68f0f13b598e0b66461bc578375c3888"
    );
    assert_eq!(
        one("snes", "a.smc", &fill_image(524288 + 512)).unwrap(),
        "258c93ebaca1c3f488ab48218e5e8d38"
    );
    let odd = fill_image(1000);
    assert_eq!(one("snes", "a.sfc", &odd).unwrap(), md5_hex(&odd));
    let header_only = vec![7u8; 512];
    assert_eq!(one("snes", "a.sfc", &header_only).unwrap(), md5_hex(&[]));
}

#[test]
fn n64_byte_orders_all_give_the_big_endian_hash() {
    for (name, data) in [("a.z64", N64_Z64), ("a.v64", N64_V64), ("a.n64", N64_N64)] {
        assert_eq!(
            one("n64", name, &data).unwrap(),
            "06096d7ce21cb6bcde38391534c4eb91",
            "{name}"
        );
    }
    assert_eq!(
        one("n64", "a.n64", &N64_Z64).unwrap(),
        "06096d7ce21cb6bcde38391534c4eb91"
    );
    assert_eq!(
        one("n64", "a.z64", &N64_N64).unwrap(),
        "06096d7ce21cb6bcde38391534c4eb91"
    );
}

#[test]
fn n64_disk_drive_images_are_hashed_unchanged() {
    assert_eq!(
        one("n64", "a.z64", &N64_NDD).unwrap(),
        "a698b32a52970d8a52a5a52c83acc2a9"
    );
}

#[test]
fn n64_with_an_unknown_first_byte_or_no_data_is_damaged() {
    let mut bad = N64_Z64;
    bad[0] = 0x11;
    assert_eq!(one("n64", "a.z64", &bad), Err(Unhashable::Damaged));
    assert_eq!(one("n64", "a.z64", &[]), Err(Unhashable::Damaged));
}

#[test]
fn n64_odd_length_leaves_the_trailing_byte_alone() {
    let mut odd = N64_V64.to_vec();
    odd.push(0x55);
    let mut expected = N64_Z64.to_vec();
    expected.push(0x55);
    assert_eq!(one("n64", "a.v64", &odd).unwrap(), md5_hex(&expected));
}

#[test]
fn nds_matches_the_official_vector_with_and_without_a_supercard_header() {
    let image = nds_file(2, 1234567, 654321);
    assert_eq!(
        one("nds", "a.nds", &image).unwrap(),
        "56b30c276cba4affa886bd38e8e34d7e"
    );
    let mut padded = vec![0u8; 512];
    padded[0..4].copy_from_slice(&[0x2E, 0x00, 0x00, 0xEA]);
    padded[0xB0..0xB4].copy_from_slice(&[0x44, 0x46, 0x96, 0x00]);
    padded.extend_from_slice(&image);
    assert_eq!(
        one("nds", "a.nds", &padded).unwrap(),
        "56b30c276cba4affa886bd38e8e34d7e"
    );
    assert_eq!(
        one("nds", "a.dsi", &image).unwrap(),
        "56b30c276cba4affa886bd38e8e34d7e"
    );
    let ids: Vec<u32> = {
        let dir = TempDir::new("nds-ids");
        let path = dir.write("a.nds", &image);
        identify(&path, "nds", &never)
            .unwrap()
            .iter()
            .map(|h| h.console_id)
            .collect()
    };
    assert_eq!(ids, vec![18, 78]);
}

#[test]
fn nds_zero_pads_a_short_icon_block() {
    let mut image = nds_file(1, 1000, 1000);
    let icon_at = 65536 + 2000;
    image.truncate(icon_at + 100);
    let mut md5_input = Vec::new();
    md5_input.extend_from_slice(&image[..0x160]);
    md5_input.extend_from_slice(&image[65536..65536 + 1000]);
    md5_input.extend_from_slice(&image[65536 + 1000..65536 + 2000]);
    md5_input.extend_from_slice(&image[icon_at..]);
    md5_input.resize(0x160 + 2000 + 0xA00, 0);
    assert_eq!(one("nds", "a.nds", &image).unwrap(), md5_hex(&md5_input));
}

#[test]
fn nds_with_oversized_code_blocks_or_a_truncated_file_is_damaged() {
    let huge = nds_file(1, 9 * 1024 * 1024, 8 * 1024 * 1024 + 1);
    assert_eq!(one("nds", "a.nds", &huge), Err(Unhashable::Damaged));
    let mut cut = nds_file(2, 1234567, 654321);
    cut.truncate(70000);
    assert_eq!(one("nds", "a.nds", &cut), Err(Unhashable::Damaged));
    assert_eq!(one("nds", "a.nds", &[0u8; 100]), Err(Unhashable::Damaged));
}

#[test]
fn only_the_first_64_mib_of_a_rom_is_hashed() {
    let cap = 64 * 1024 * 1024;
    let mut data = vec![0x5Au8; cap + 4096];
    data[cap..].fill(0xA5);
    assert_eq!(one("gba", "big.gba", &data).unwrap(), md5_hex(&data[..cap]));
}

#[test]
fn neo_files_hash_the_payload_after_the_4096_byte_header() {
    let payload = fill_image(131072);
    let expected = md5_hex(&payload);
    assert_eq!(
        one(
            "arcade",
            "game.neo",
            &neo_file(131072, "Test Game", "TestCorp")
        )
        .unwrap(),
        expected
    );
    assert_eq!(
        one(
            "arcade",
            "game.neo",
            &neo_file(131072, "test game (alt name)", "OtherTool")
        )
        .unwrap(),
        expected
    );
    assert_eq!(expected, "a0f425b23200568132ba76b2405e3933");
}

#[test]
fn bad_or_empty_neo_files_are_damaged() {
    let mut bad = neo_file(131072, "x", "y");
    bad[0] = b'X';
    assert_eq!(one("arcade", "game.neo", &bad), Err(Unhashable::Damaged));
    assert_eq!(
        one("arcade", "game.neo", &neo_file(0, "x", "y")),
        Err(Unhashable::Damaged)
    );
}

#[test]
fn arcade_hashes_the_name_without_reading_the_file() {
    let expected = "c8d46d341bea4fd5bff866a65ff8aea9";
    assert_eq!(expected, md5_hex(b"game"));
    assert_eq!(
        one("arcade", "game.zip", b"not even a zip").unwrap(),
        expected
    );
    assert_eq!(one("arcade", "game.7z", b"").unwrap(), expected);
    assert_eq!(one("arcade", "GAME.zip", b"").unwrap(), md5_hex(b"GAME"));
    assert_eq!(
        one("arcade", "my.game.zip", b"").unwrap(),
        md5_hex(b"my.game")
    );
}

#[test]
fn arcade_includes_the_console_folder_like_rc_hash() {
    let vectors = [
        ("nes", "9b7aad36b365712fc93728088de4c209"),
        ("NES", "9b7aad36b365712fc93728088de4c209"),
        ("snes", "c8d46d341bea4fd5bff866a65ff8aea9"),
        ("nes2", "c8d46d341bea4fd5bff866a65ff8aea9"),
        ("chf", "6ef57f16562ea0c7f49d93853b313e32"),
        ("channelf", "7b6506637a0cc79bd1d24a43a34fa3b9"),
        ("coleco", "c546f63ae7de98add4b9f221a4749260"),
        ("colecovision", "47279207b94dbf2a45cb13efa56d685e"),
        ("msx", "59ab85f6b56324fd81b4e324b804c29f"),
        ("msx1", "33328d832dcb0854383cdd4a4565c459"),
        ("pce", "c414a783f3983bbe2e9e01d9d5320c7e"),
        ("pcengine", "49370c3cbe98bdcdce545c68379487db"),
        ("sgx", "db545ab29694bfda1010317d4bac83b8"),
        ("supergrafx", "5665c9ef4c2f6609d8e420c4d86ba692"),
        ("tg16", "8b6c5c2e54915be2cdba63973862e143"),
        ("fds", "c0c135a97e8c577cfdf9204823ff211f"),
        ("gamegear", "f6f471e952b8103032b723f57bdbe767"),
        ("mastersystem", "f4805afe0ff5647140a26bd0a1057373"),
        ("sms", "43f35f575dead94dd2f42f9caf69fe5a"),
        ("megadriv", "f99d0aaf12ba3eb6ced9878c76692c63"),
        ("megadrive", "73eb5d7034b382093b1d36414d9e84e4"),
        ("genesis", "b62f810c63e1cba7f5b7569643bec236"),
        ("sg1000", "e8f6c711c4371f09537b4f2a7a304d6c"),
        ("spectrum", "a5f62157b2617bd728c4b1bc885c29e9"),
        ("ngp", "d4133b74c4e57274ca514e27a370dcb6"),
    ];
    for (folder, expected) in vectors {
        assert_eq!(
            one("arcade", &format!("roms/{folder}/game.zip"), b"").unwrap(),
            expected,
            "{folder}"
        );
    }
    assert_eq!(
        one("arcade", "nes_game.zip", b"").unwrap(),
        "9b7aad36b365712fc93728088de4c209"
    );
}

#[test]
fn arcade_with_a_very_long_name_falls_back_to_the_plain_name() {
    let stem = "x".repeat(124);
    assert_eq!(
        one("arcade", &format!("nes/{stem}.zip"), b"").unwrap(),
        md5_hex(stem.as_bytes())
    );
    let stem = "x".repeat(123);
    assert_eq!(
        one("arcade", &format!("nes/{stem}.zip"), b"").unwrap(),
        md5_hex(format!("nes_{stem}").as_bytes())
    );
}

#[test]
fn arcade_rejects_other_extensions_and_directories() {
    assert_eq!(one("arcade", "game.rom", b"x"), Err(Unhashable::Format));
    let dir = TempDir::new("arcade-dir");
    std::fs::create_dir_all(dir.path().join("game.zip")).unwrap();
    assert_eq!(
        identify(&dir.path().join("game.zip"), "arcade", &never),
        Err(Unhashable::Format)
    );
    assert_eq!(
        identify(&dir.path().join("missing.zip"), "arcade", &never),
        Err(Unhashable::Unreadable)
    );
}

#[test]
fn seven_zip_and_unknown_extensions_are_unsupported() {
    assert_eq!(one("snes", "a.7z", b"x"), Err(Unhashable::Format));
    assert_eq!(one("snes", "a.exe", b"x"), Err(Unhashable::Format));
    assert_eq!(one("nes", "noextension", b"x"), Err(Unhashable::Format));
}
