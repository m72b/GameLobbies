use super::*;
use crate::romhash::fixtures::*;
use crate::romhash::{identify, Unhashable};

const PS1_HASH: &str = "db433fb038cde4fb15c144e8c7dea6e3";

fn psx() -> Vec<u8> {
    psx_bin("SLUS_007.45", 0x07D800)
}

fn mode2_form1(input: &[u8], first_sector: u32) -> Vec<u8> {
    let mut out = convert_to_2352(input, first_sector);
    for sector in out.as_chunks_mut::<2352>().0.iter_mut() {
        let data: Vec<u8> = sector[16..16 + 2048].to_vec();
        sector[16..24].fill(0);
        sector[24..24 + 2048].copy_from_slice(&data);
    }
    out
}

fn cooked_2336(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for sector in input.chunks(2048) {
        out.extend_from_slice(&[0; 8]);
        out.extend_from_slice(sector);
        out.resize(out.len() + (2048 - sector.len()) + 280, 0);
    }
    out
}

fn run(dir: &TempDir, system: &str, file: &str) -> Result<String, Unhashable> {
    identify(&dir.path().join(file), system, &never).map(|h| h[0].md5.clone())
}

fn bare(name: &str, data: &[u8]) -> Result<String, Unhashable> {
    let dir = TempDir::new("track-bare");
    dir.write(name, data);
    run(&dir, "ps1", name)
}

fn cue_track(dir: &TempDir, select: Select) -> Result<Option<Track>, Unhashable> {
    Source {
        path: dir.path().join("game.cue"),
        kind: Kind::Cue,
    }
    .open(select)
}

#[test]
fn bare_images_in_every_sector_layout_hash_the_same() {
    let image = psx();
    assert_eq!(bare("game.bin", &image).unwrap(), PS1_HASH);
    assert_eq!(
        bare("game.bin", &convert_to_2352(&image, 0)).unwrap(),
        PS1_HASH
    );
    assert_eq!(bare("game.bin", &mode2_form1(&image, 0)).unwrap(), PS1_HASH);
    assert_eq!(bare("game.img", &cooked_2336(&image)).unwrap(), PS1_HASH);
    assert_eq!(bare("game.iso", &image).unwrap(), PS1_HASH);
}

#[test]
fn raw_images_that_start_later_use_the_msf_address() {
    let dir = TempDir::new("track-msf");
    dir.write("game.bin", &mode2_form1(&psx(), 4350));
    let mut track = Source {
        path: dir.path().join("game.bin"),
        kind: Kind::Bare,
    }
    .open(Select::Number(1))
    .unwrap()
    .unwrap();
    assert_eq!(track.start(), 4350);
    assert_eq!(track.read(4350 + 16, 6).unwrap(), b"\x01CD001");
    assert!(track.read(4349, 10).unwrap().is_empty());
    assert_eq!(
        crate::romhash::iso::find_file(&mut track, b"SYSTEM.CNF", &never).unwrap(),
        None
    );
}

#[test]
fn bare_files_without_a_recognisable_layout_are_unsupported() {
    assert_eq!(bare("game.bin", &[7u8; 1000]), Err(Unhashable::Format));
    assert_eq!(bare("game.bin", &[7u8; 5000]), Err(Unhashable::Format));
}

#[test]
fn only_the_first_track_is_available_without_a_cue_sheet() {
    let dir = TempDir::new("track-secondary");
    dir.write("game.iso", &psx());
    let source = Source {
        path: dir.path().join("game.iso"),
        kind: Kind::Bare,
    };
    for select in [
        Select::Number(2),
        Select::Number(3),
        Select::FirstData,
        Select::Last,
    ] {
        assert!(source.open(select).unwrap().is_none());
    }
    assert!(source.open(Select::Number(1)).unwrap().is_some());
}

#[test]
fn local_references_stay_inside_the_folder() {
    let dir = TempDir::new("track-local");
    dir.write("sub/a.bin", b"x");
    let base = dir.path();
    assert_eq!(
        local_reference(base, "game.bin"),
        Some(base.join("game.bin"))
    );
    assert_eq!(
        local_reference(base, " sub/a.bin "),
        Some(base.join("sub").join("a.bin"))
    );
    assert_eq!(
        local_reference(base, "sub\\a.bin"),
        Some(base.join("sub").join("a.bin"))
    );
    for bad in [
        "",
        "   ",
        "../x.bin",
        "..\\x.bin",
        "sub/../../x.bin",
        "sub/../x.bin",
        "./x.bin",
        "/etc/passwd",
        "\\\\server\\share\\x.bin",
        "C:\\x.bin",
        "C:x.bin",
        "x\0.bin",
        "missing/x.bin",
    ] {
        assert_eq!(local_reference(base, bad), None, "{bad:?}");
    }
}

#[cfg(unix)]
#[test]
fn folders_that_are_links_are_not_followed() {
    let dir = TempDir::new("track-link");
    let outside = TempDir::new("track-outside");
    outside.write("x.bin", b"x");
    std::os::unix::fs::symlink(outside.path(), dir.path().join("sub")).unwrap();
    assert_eq!(local_reference(dir.path(), "sub/x.bin"), None);
}

#[test]
fn cue_files_that_point_outside_the_folder_are_not_read() {
    let image = psx();
    let dir = TempDir::new("track-escape");
    dir.write("outside/secret.bin", &image);
    dir.write(
        "inside/game.cue",
        b"FILE \"../outside/secret.bin\" BINARY\n  TRACK 01 MODE1/2048\n    INDEX 01 00:00:00\n",
    );
    assert_eq!(
        run(&dir, "ps1", "inside/game.cue"),
        Err(Unhashable::Damaged)
    );
    let absolute = format!(
        "FILE \"{}\" BINARY\n  TRACK 01 MODE1/2048\n    INDEX 01 00:00:00\n",
        dir.path().join("outside/secret.bin").display()
    );
    dir.write("inside/abs.cue", absolute.as_bytes());
    assert_eq!(run(&dir, "ps1", "inside/abs.cue"), Err(Unhashable::Damaged));
}

#[test]
fn cue_files_in_subfolders_below_the_cue_are_allowed() {
    let dir = TempDir::new("track-below");
    dir.write("data/game.bin", &psx());
    dir.write(
        "game.cue",
        b"FILE \"data\\game.bin\" BINARY\r\n  TRACK 01 MODE1/2048\r\n    INDEX 01 00:00:00\r\n",
    );
    assert_eq!(run(&dir, "ps1", "game.cue").unwrap(), PS1_HASH);
}

#[test]
fn cue_parsing_handles_several_files_unquoted_names_and_case() {
    let cue = parse_cue(
        "\u{feff}REM GENRE x\r\nFILE game1.bin BINARY\r\n  track 01 mode2/2352\r\n    index 01 00:00:00\r\n\
         FILE \"my game 2.bin\" BINARY\r\n  TRACK 02 AUDIO\r\n    INDEX 00 00:00:00\r\n    INDEX 01 00:02:00\r\n\
         FILE game3.bin BINARY\r\n  TRACK 03 MODE1/2048\r\n    INDEX 01 00:00:00\r\n",
    );
    assert_eq!(cue.files, vec!["game1.bin", "my game 2.bin", "game3.bin"]);
    assert_eq!(cue.tracks.len(), 3);
    assert_eq!(cue.tracks[0].id, 1);
    assert!(cue.tracks[0].data);
    assert_eq!(cue.tracks[0].sector_size, 2352);
    assert_eq!(cue.tracks[1].file, 1);
    assert!(!cue.tracks[1].data);
    assert_eq!(cue.tracks[1].first, Some(0));
    assert_eq!(cue.tracks[1].index1, Some(150));
    assert_eq!(cue.tracks[2].sector_size, 2048);
    assert_eq!(cue.tracks[2].file, 2);
}

#[test]
fn cue_tracks_in_separate_files_start_after_the_files_before_them() {
    let image = psx();
    let sectors = image.len() / 2048;
    let dir = TempDir::new("track-multi");
    dir.write("a.bin", &vec![0u8; 2048 * 10]);
    dir.write("b.bin", &vec![1u8; 2352 * 7]);
    dir.write("c.bin", &image);
    dir.write(
        "game.cue",
        b"FILE \"a.bin\" BINARY\n TRACK 01 MODE1/2048\n  INDEX 01 00:00:00\n\
          FILE \"b.bin\" BINARY\n TRACK 02 AUDIO\n  INDEX 01 00:00:00\n\
          FILE \"c.bin\" BINARY\n TRACK 03 MODE1/2048\n  INDEX 01 00:00:00\n",
    );
    let mut track = cue_track(&dir, Select::Number(3)).unwrap().unwrap();
    assert_eq!(track.start(), 17);
    assert_eq!(track.read(17 + 16, 6).unwrap(), b"\x01CD001");
    assert!(track.read(16, 6).unwrap().is_empty());
    assert_eq!(
        track.read(17 + sectors as i64 - 1, 2048).unwrap().len(),
        2048
    );
    assert!(track.read(17 + sectors as i64, 2048).unwrap().is_empty());
    assert!(cue_track(&dir, Select::Number(9)).unwrap().is_none());
    assert!(cue_track(&dir, Select::Number(2)).unwrap().is_none());
    assert_eq!(cue_track(&dir, Select::Last).unwrap().unwrap().start(), 17);
    assert_eq!(
        cue_track(&dir, Select::FirstData).unwrap().unwrap().start(),
        0
    );
}

#[test]
fn cue_tracks_sharing_one_file_use_a_byte_offset() {
    let image = psx();
    let mut file = vec![0u8; 2352 * 150];
    file.extend_from_slice(&mode2_form1(&image, 150));
    let dir = TempDir::new("track-shared");
    dir.write("game.bin", &file);
    dir.write(
        "game.cue",
        b"FILE \"game.bin\" BINARY\n TRACK 01 AUDIO\n  INDEX 01 00:00:00\n\
          TRACK 02 MODE2/2352\n  INDEX 00 00:01:65\n  INDEX 01 00:02:00\n",
    );
    let mut track = cue_track(&dir, Select::Number(2)).unwrap().unwrap();
    assert_eq!(track.start(), 150);
    assert_eq!(track.read(150 + 16, 6).unwrap(), b"\x01CD001");
    assert_eq!(
        cue_track(&dir, Select::FirstData).unwrap().unwrap().start(),
        150
    );
}

#[test]
fn cue_without_sync_data_falls_back_to_the_declared_mode() {
    let image = psx();
    let dir = TempDir::new("track-mode");
    dir.write("game.bin", &cooked_2336(&image));
    dir.write(
        "game.cue",
        b"FILE \"game.bin\" BINARY\n TRACK 01 MODE2/2336\n  INDEX 01 00:00:00\n",
    );
    let mut track = cue_track(&dir, Select::Number(1)).unwrap().unwrap();
    assert_eq!(track.read(16, 6).unwrap(), b"\x01CD001");
    dir.write(
        "audio.cue",
        b"FILE \"game.bin\" BINARY\n TRACK 01 AUDIO\n  INDEX 01 00:00:00\n",
    );
    let audio = Source {
        path: dir.path().join("audio.cue"),
        kind: Kind::Cue,
    };
    assert!(audio.open(Select::Number(1)).unwrap().is_none());
}

#[test]
fn broken_cue_sheets_are_handled() {
    let dir = TempDir::new("track-broken");
    dir.write("game.bin", &psx());
    for text in [
        "",
        "garbage\n\n\n",
        "TRACK 01 MODE1/2048\n INDEX 01 00:00:00\n",
        "FILE \"game.bin\" BINARY\n TRACK 01 MODE1/2048\n",
        "FILE \"game.bin\" BINARY\n TRACK 01 MODE1/2048\n INDEX 01 xx:yy\n",
        "FILE \"game.bin\" BINARY\n TRACK 01 MODE1/2048\n INDEX 00 00:05:00\n INDEX 01 00:01:00\n",
        "FILE \"\n TRACK 01",
        "FILE \"nothere.bin\" BINARY\n TRACK 01 MODE1/2048\n INDEX 01 00:00:00\n",
    ] {
        dir.write("game.cue", text.as_bytes());
        let result = run(&dir, "ps1", "game.cue");
        assert!(
            matches!(result, Err(Unhashable::Damaged | Unhashable::Unreadable)),
            "{text:?} gave {result:?}"
        );
    }
}

#[test]
fn cue_sheets_with_absurd_track_counts_are_not_followed() {
    let dir = TempDir::new("track-many");
    dir.write("game.bin", &psx());
    let mut text = String::new();
    for i in 0..500 {
        text.push_str(&format!(
            "FILE \"game.bin\" BINARY\n TRACK {i:02} MODE1/2048\n  INDEX 01 00:00:00\n"
        ));
    }
    dir.write("game.cue", text.as_bytes());
    assert_eq!(run(&dir, "ps1", "game.cue"), Err(Unhashable::Damaged));
}

#[test]
fn index_files_that_are_too_large_are_refused() {
    let dir = TempDir::new("track-huge");
    dir.write("game.cue", &vec![b' '; 2 * 1024 * 1024]);
    assert_eq!(run(&dir, "ps1", "game.cue"), Err(Unhashable::TooLarge));
    dir.write("list.m3u", &vec![b' '; 2 * 1024 * 1024]);
    assert_eq!(run(&dir, "ps1", "list.m3u"), Err(Unhashable::TooLarge));
}

#[test]
fn gdi_tracks_are_selected_by_number_data_flag_or_last() {
    let dir = TempDir::new("track-gdi");
    dir.write("track01.bin", &psx());
    dir.write("my track.bin", &psx());
    dir.write(
        "disc.gdi",
        b"3\r\n1 0 4 2048 track01.bin 0\r\n2 600 0 2352 track02.raw 0\r\n3 45000 4 2048 \"my track.bin\" 0\r\n",
    );
    let source = Source {
        path: dir.path().join("disc.gdi"),
        kind: Kind::Gdi,
    };
    assert_eq!(source.open(Select::Number(1)).unwrap().unwrap().start(), 0);
    assert_eq!(
        source.open(Select::Number(3)).unwrap().unwrap().start(),
        45000
    );
    assert_eq!(source.open(Select::FirstData).unwrap().unwrap().start(), 0);
    assert_eq!(source.open(Select::Last).unwrap().unwrap().start(), 45000);
    assert!(source.open(Select::Number(7)).unwrap().is_none());
    assert_eq!(
        source.open(Select::Number(2)).err(),
        Some(Unhashable::Unreadable)
    );
}

#[test]
fn gdi_references_cannot_leave_the_folder() {
    let dir = TempDir::new("track-gdi-escape");
    dir.write("outside/t.bin", &psx());
    dir.write("in/disc.gdi", b"1\n1 0 4 2048 ../outside/t.bin 0\n");
    let source = Source {
        path: dir.path().join("in/disc.gdi"),
        kind: Kind::Gdi,
    };
    assert_eq!(
        source.open(Select::Number(1)).err(),
        Some(Unhashable::Damaged)
    );
}

#[test]
fn m3u_uses_the_first_real_line_one_level_deep() {
    let dir = TempDir::new("track-m3u");
    dir.write("game.bin", &psx());
    dir.write(
        "game.cue",
        b"FILE \"game.bin\" BINARY\n TRACK 01 MODE1/2048\n  INDEX 01 00:00:00\n",
    );
    dir.write(
        "one.m3u",
        b"\xEF\xBB\xBF#EXTM3U\n#comment\n\n  game.cue  \nother.cue\n",
    );
    assert_eq!(run(&dir, "ps1", "one.m3u").unwrap(), PS1_HASH);
    dir.write("loop.m3u", b"loop.m3u\n");
    assert_eq!(run(&dir, "ps1", "loop.m3u"), Err(Unhashable::Format));
    dir.write("text.m3u", b"readme.txt\n");
    assert_eq!(run(&dir, "ps1", "text.m3u"), Err(Unhashable::Format));
    dir.write("empty.m3u", b"#EXTM3U\n\n");
    assert_eq!(run(&dir, "ps1", "empty.m3u"), Err(Unhashable::Damaged));
    dir.write("escape.m3u", b"../game.cue\n");
    assert_eq!(run(&dir, "ps1", "escape.m3u"), Err(Unhashable::Damaged));
    dir.write("absolute.m3u", b"C:\\game.cue\n");
    assert_eq!(run(&dir, "ps1", "absolute.m3u"), Err(Unhashable::Damaged));
    dir.write("missing.m3u", b"nothere.cue\n");
    assert_eq!(run(&dir, "ps1", "missing.m3u"), Err(Unhashable::Unreadable));
}
