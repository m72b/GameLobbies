use super::*;
use crate::platform::ProcessInfo;
use crate::tracker::WatchedProcess;
use crate::types::GameRoute;

const T0: i64 = 1_700_000_000_000;

fn n(path: &str) -> String {
    normalize_path(path).unwrap()
}

fn rom(id: &str, title: &str, system: &str, target: &str) -> Game {
    Game {
        id: id.into(),
        title: title.into(),
        store: "Emulator".into(),
        routes: vec![GameRoute {
            source_id: crate::local::ROM_SOURCE.into(),
            store: "Emulator".into(),
            launch_target: target.into(),
            install_path: target.rsplit_once('\\').map(|(dir, _)| dir.to_string()),
            installed: Some(true),
            system: Some(system.into()),
            ..Default::default()
        }],
        ..Default::default()
    }
}

/// An index whose sheets (`.cue`, `.m3u`, ...) are given as (path, text).
fn index_with(games: &[Game], sheets: &[(&str, &str)]) -> RomIndex {
    let sheets: Vec<(String, String)> = sheets
        .iter()
        .map(|(path, text)| (n(path), text.to_string()))
        .collect();
    RomIndex::build(games, &[], normalize_path, |path| {
        sheets
            .iter()
            .find(|(p, _)| p == path)
            .map(|(_, text)| text.clone())
    })
}

fn one(id: &str) -> Match {
    Match::One(id.into())
}

fn paths<'a>(list: &'a [&'a str]) -> Vec<String> {
    list.iter().map(|p| n(p)).collect()
}

fn matched(index: &RomIndex, open: &[&str]) -> Match {
    let open = paths(open);
    index.match_paths(open.iter().map(String::as_str), false)
}

// ---------------------------------------------------------------------------
// The index

#[test]
fn plain_rom_files_match_their_game() {
    let index = index_with(
        &[
            rom(
                "mario",
                "Super Mario World",
                "snes",
                r"D:\Roms\SNES\Super Mario World (USA).sfc",
            ),
            rom("zelda", "Zelda", "gba", r"D:\Roms\GBA\Zelda.zip"),
        ],
        &[],
    );
    assert!(!index.is_empty());
    assert_eq!(
        matched(&index, &[r"D:\Roms\SNES\Super Mario World (USA).sfc"]),
        one("mario")
    );
    // Long-form paths from a handle carry `\\?\` and any case.
    assert_eq!(
        matched(
            &index,
            &[r"\\?\D:\ROMS\gba\zelda.ZIP", r"C:\Emu\config.ini"]
        ),
        one("zelda")
    );
    assert_eq!(matched(&index, &[r"D:\Roms\SNES\other.sfc"]), Match::None);
    // A folder holding the file is not the game (only folder formats are matched by folder).
    assert_eq!(matched(&index, &[r"D:\Roms\SNES"]), Match::None);
    // Uninstalled routes and PC routes are not indexed.
    let mut gone = rom("gone", "Gone", "snes", r"D:\Roms\SNES\gone.sfc");
    gone.routes[0].installed = Some(false);
    let mut pc = rom("pc", "PC", "pc", r"D:\Games\pc.exe");
    pc.routes[0].source_id = "local".into();
    assert!(index_with(&[gone, pc], &[]).is_empty());
}

#[test]
fn a_cue_sheet_matches_the_tracks_it_lists() {
    let cue = "FILE \"Game (Track 1).bin\" BINARY\r\n  TRACK 01 MODE2/2352\r\n    INDEX 01 00:00:00\r\nFILE \"Game (Track 2).bin\" BINARY\r\n  TRACK 02 AUDIO\r\n";
    let index = index_with(
        &[rom("game", "Game", "ps1", r"D:\Roms\PS1\Game\Game.cue")],
        &[(r"D:\Roms\PS1\Game\Game.cue", cue)],
    );
    assert_eq!(
        matched(&index, &[r"D:\Roms\PS1\Game\Game (Track 1).bin"]),
        one("game")
    );
    assert_eq!(
        matched(&index, &[r"D:\Roms\PS1\Game\Game (Track 2).bin"]),
        one("game")
    );
    assert_eq!(
        matched(&index, &[r"D:\Roms\PS1\Game\Game.cue"]),
        one("game")
    );
    // Unquoted names, an absolute name, and a missing sheet.
    assert_eq!(
        sheet_entries(
            ".cue",
            "FILE track01.bin BINARY\nfile \"C:\\x\\a b.bin\" BINARY\nREM x"
        ),
        ["track01.bin", r"C:\x\a b.bin"]
    );
    let missing = index_with(&[rom("g", "G", "ps1", r"D:\Roms\G.cue")], &[]);
    assert_eq!(matched(&missing, &[r"D:\Roms\G.cue"]), one("g"));
    assert_eq!(matched(&missing, &[r"D:\Roms\G.bin"]), Match::None);
}

#[test]
fn an_m3u_playlist_matches_every_disc_and_the_tracks_of_its_sheets() {
    let m3u = "#EXTM3U\nDisc 1.cue\nDisc 2.chd\n\n";
    let cue = "FILE \"Disc 1.bin\" BINARY\n";
    let index = index_with(
        &[rom("ff", "Final Fantasy", "ps1", r"D:\Roms\PS1\FF\FF.m3u")],
        &[
            (r"D:\Roms\PS1\FF\FF.m3u", m3u),
            (r"D:\Roms\PS1\FF\Disc 1.cue", cue),
        ],
    );
    for open in [
        r"D:\Roms\PS1\FF\Disc 1.bin",
        r"D:\Roms\PS1\FF\Disc 1.cue",
        r"D:\Roms\PS1\FF\Disc 2.chd",
    ] {
        assert_eq!(matched(&index, &[open]), one("ff"), "{open}");
    }
    // A .gdi lists its tracks in the fifth field, quoted or not.
    assert_eq!(
        sheet_entries(
            ".gdi",
            "3\n1 0 4 2352 track01.bin 0\n2  600   0 2352 \"track 02.raw\" 0\n"
        ),
        ["track01.bin", "track 02.raw"]
    );
    // Sheets are bounded in the number of entries.
    let long: String = (0..200).map(|i| format!("disc{i}.chd\n")).collect();
    assert_eq!(sheet_entries(".m3u", &long).len(), MAX_SHEET_ENTRIES);
}

#[test]
fn folder_format_games_match_files_inside_their_folder() {
    let index = index_with(
        &[
            rom(
                "ps3",
                "Demon's Souls",
                "ps3",
                r"D:\Roms\PS3\Demons Souls\PS3_GAME\USRDIR\EBOOT.BIN",
            ),
            rom(
                "wiiu",
                "Zelda",
                "wiiu",
                r"D:\Roms\WiiU\Zelda BotW\code\U-King.rpx",
            ),
        ],
        &[],
    );
    assert_eq!(
        matched(
            &index,
            &[r"D:\Roms\PS3\Demons Souls\PS3_GAME\USRDIR\data\level1.dat"]
        ),
        one("ps3")
    );
    assert_eq!(
        matched(&index, &[r"D:\Roms\WiiU\Zelda BotW\content\Terrain\a.pack"]),
        one("wiiu")
    );
    // The folder itself counts only as a named path (a command-line argument).
    let root = n(r"D:\Roms\PS3\Demons Souls");
    assert_eq!(index.match_paths([root.as_str()], false), Match::None);
    assert_eq!(index.match_paths([root.as_str()], true), one("ps3"));
    assert_eq!(
        matched(&index, &[r"D:\Roms\PS3\Demons Souls2\x.dat"]),
        Match::None
    );
    assert_eq!(
        folder_root(&n(r"D:\x\default.xex"), Some("xbox360")).as_deref(),
        Some(r"d:\x")
    );
    assert_eq!(
        folder_root(&n(r"D:\default.xex"), None),
        None,
        "never a drive"
    );
    assert_eq!(folder_root(&n(r"D:\x\game.iso"), None), None);
}

#[test]
fn ambiguous_matches_are_no_match() {
    // Two library games share one file (a duplicate entry): nobody can tell which one runs.
    let index = index_with(
        &[
            rom("a", "Game", "snes", r"D:\Roms\game.sfc"),
            rom("b", "Game (copy)", "snes", r"D:\Roms\game.sfc"),
            rom("c", "Other", "snes", r"D:\Roms\other.sfc"),
        ],
        &[],
    );
    assert!(matches!(
        matched(&index, &[r"D:\Roms\game.sfc"]),
        Match::Many(_)
    ));
    // An emulator reading a game list has several games open at once.
    assert!(matches!(
        matched(&index, &[r"D:\Roms\other.sfc", r"D:\Roms\game.sfc"]),
        Match::Many(_)
    ));
    assert_eq!(matched(&index, &[r"D:\Roms\other.sfc"]), one("c"));
}

// ---------------------------------------------------------------------------
// Titles

fn titles(list: &[&str]) -> Vec<String> {
    list.iter().map(|t| t.to_string()).collect()
}

fn systems(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn titles_are_cleaned_into_keys_without_emulator_names() {
    let keys = title_keys("Dolphin 2412 | JIT64 DC | OpenGL | HLE | Super Mario Sunshine (GMSE01)");
    assert!(keys.contains(&"supermariosunshine".to_string()), "{keys:?}");
    assert!(!keys.contains(&"dolphin".to_string()));
    // Runs of pieces cover names that contain a separator themselves.
    let keys = title_keys("DuckStation - Castlevania - Symphony of the Night");
    assert!(keys.contains(&"castlevaniasymphonyofthenight".to_string()));
    assert!(!keys.contains(&"duckstation".to_string()));
    // Short pieces match too much.
    assert!(!title_keys("Go | x").contains(&"go".to_string()));
    // The signature ignores numbers (FPS, speed) but not words.
    assert_eq!(
        title_signature(&titles(&["mGBA - Game | FPS: 60 | 100%"])),
        title_signature(&titles(&["mGBA - Game | FPS: 59 | 98%"]))
    );
    assert_ne!(
        title_signature(&titles(&["mGBA - Game"])),
        title_signature(&titles(&["mGBA"]))
    );
}

#[test]
fn titles_match_one_game_of_the_emulators_systems() {
    let index = index_with(
        &[
            rom(
                "sunshine",
                "Super Mario Sunshine",
                "gc",
                r"D:\Roms\GC\sms.iso",
            ),
            rom(
                "emerald",
                "Pokemon Emerald",
                "gba",
                r"D:\Roms\GBA\Pokemon - Emerald Version (USA).gba",
            ),
            rom("twin1", "Same Name", "snes", r"D:\Roms\SNES\a.sfc"),
            rom("twin2", "Same Name", "snes", r"D:\Roms\SNES\b.sfc"),
        ],
        &[],
    );
    assert_eq!(
        index.match_titles(
            &titles(&["Dolphin 2412 | JIT64 DC | Super Mario Sunshine (GMSE01)"]),
            &systems(&["gc", "wii"])
        ),
        one("sunshine")
    );
    // The file stem counts too.
    assert_eq!(
        index.match_titles(
            &titles(&["mGBA - Pokemon - Emerald Version (0.10.3)"]),
            &systems(&["gba", "gb"])
        ),
        one("emerald")
    );
    // Not one of the emulator's systems, no systems known, or two games: no match.
    assert_eq!(
        index.match_titles(&titles(&["Super Mario Sunshine"]), &systems(&["snes"])),
        Match::None
    );
    assert_eq!(
        index.match_titles(&titles(&["Super Mario Sunshine"]), &[]),
        Match::None
    );
    assert!(matches!(
        index.match_titles(&titles(&["Snes9x - Same Name"]), &systems(&["snes"])),
        Match::Many(_)
    ));
    // A title that only contains a game's name inside a longer piece is not that game.
    assert_eq!(
        index.match_titles(
            &titles(&["Super Mario Sunshine Randomizer Edition"]),
            &systems(&["gc"])
        ),
        Match::None
    );
    // Systems come from the profile, else from the catalog.
    assert_eq!(
        index.emulator_systems(&n(r"C:\Emu\mGBA.exe")),
        systems(&["gba", "gb"])
    );
    assert!(index.emulator_systems(&n(r"C:\Emu\unknown.exe")).is_empty());
}

// ---------------------------------------------------------------------------
// Command line and history

#[test]
fn command_lines_split_like_windows_and_offer_absolute_paths() {
    assert_eq!(
        split_command_line(
            r#""C:\Emu Dir\duckstation.exe" -batch -- "D:\Roms\PS1\Game (USA).cue""#
        ),
        [
            r"C:\Emu Dir\duckstation.exe",
            "-batch",
            "--",
            r"D:\Roms\PS1\Game (USA).cue"
        ]
    );
    assert_eq!(
        split_command_line(r#"emu.exe a\\\"b "c d"e "x""y" back\\"#),
        ["emu.exe", r#"a\"b"#, "c de", r#"x"y"#, r"back\\"]
    );
    assert_eq!(
        command_line_paths(
            r#""C:\RetroArch\retroarch.exe" -L cores\snes9x_libretro.dll "D:\Roms\SNES\Mario.sfc" --rom=E:\x.iso"#
        ),
        [n(r"D:\Roms\SNES\Mario.sfc"), n(r"E:\x.iso")]
    );
    assert!(command_line_paths("emu.exe -fullscreen").is_empty());
}

#[test]
fn history_gives_the_content_loaded_last() {
    let json = r#"{
      "version": "1.5",
      "items": [
        { "path": "D:\\Roms\\SNES\\Mario.zip#Mario.sfc", "label": "Mario", "core_path": "x" },
        { "path": "D:\\Roms\\GBA\\Zelda.gba", "label": "Zelda" }
      ]
    }"#;
    assert_eq!(
        history_first_path(json).as_deref(),
        Some(r"d:\roms\snes\mario.zip")
    );
    // The old format: six lines per item, the path first.
    assert_eq!(
        history_first_path("D:\\Roms\\GBA\\Zelda.gba\nZelda\nDETECT\nDETECT\n0|crc\nx.lpl\n")
            .as_deref(),
        Some(r"d:\roms\gba\zelda.gba")
    );
    assert_eq!(history_first_path(r#"{"items": []}"#), None);
    assert_eq!(history_first_path("not json {"), None);
    let cfg =
        "playlist_directory = \":\\playlists\"\ncontent_history_path = \"E:\\RA\\hist.lpl\"\n";
    let found = history_candidates(&n(r"C:\RetroArch"), Some(cfg));
    assert_eq!(found[0], n(r"E:\RA\hist.lpl"));
    assert!(found.contains(&n(r"C:\RetroArch\playlists\builtin\content_history.lpl")));
    assert!(found.contains(&n(r"C:\RetroArch\content_history.lpl")));
    let defaults = history_candidates(&n(r"C:\RetroArch"), None);
    assert_eq!(defaults.len(), 3);
}

// ---------------------------------------------------------------------------
// The per-process state machine

fn library() -> RomIndex {
    index_with(
        &[
            rom(
                "mario",
                "Super Mario World",
                "snes",
                r"D:\Roms\SNES\Mario.sfc",
            ),
            rom(
                "zelda",
                "Zelda A Link to the Past",
                "snes",
                r"D:\Roms\SNES\Zelda.sfc",
            ),
            rom(
                "metroid",
                "Super Metroid",
                "snes",
                r"D:\Roms\SNES\Metroid.sfc",
            ),
        ],
        &[],
    )
}

const SNES9X: &str = r"C:\Emu\snes9x-x64.exe";
const RETROARCH: &str = r"C:\RetroArch\retroarch.exe";

fn emu(pid: u32, exe: &str, launched: Option<&str>) -> EmuProcess {
    EmuProcess {
        pid,
        exe: n(exe),
        path: exe.into(),
        launched: launched.map(String::from),
        window: true,
    }
}

fn open(list: &[&str]) -> Inspection {
    Inspection {
        created: Some(T0),
        open_files: Some(paths(list)),
        ..Default::default()
    }
}

/// One poll: every process inspected as given (missing = read nothing), with window titles.
fn poll(
    watcher: &mut Watcher,
    processes: &[EmuProcess],
    found: &[(u32, Inspection)],
    window: &[(u32, &str)],
) -> Output {
    let requested = watcher.requests(processes, &library());
    let mut inspected: HashMap<u32, Inspection> = found.iter().cloned().collect();
    for r in requested {
        inspected.entry(r.pid).or_insert_with(|| Inspection {
            created: Some(T0),
            open_files: Some(Vec::new()),
            ..Default::default()
        });
    }
    let titles: HashMap<u32, Vec<String>> = window
        .iter()
        .map(|(pid, t)| (*pid, vec![t.to_string()]))
        .collect();
    watcher.observe(processes, Some(&inspected), &titles, &library())
}

fn games(out: &Output) -> Vec<&str> {
    let mut ids: Vec<&str> = out.seen.keys().map(String::as_str).collect();
    ids.sort_unstable();
    ids
}

const MARIO: &str = r"D:\Roms\SNES\Mario.sfc";
const ZELDA: &str = r"D:\Roms\SNES\Zelda.sfc";

#[test]
fn a_game_counts_after_the_same_answer_in_two_polls() {
    let mut w = Watcher::default();
    let p = [emu(10, SNES9X, None)];
    let first = poll(&mut w, &p, &[(10, open(&[MARIO]))], &[(10, "Snes9x")]);
    assert!(first.seen.is_empty(), "one poll is not enough");
    let second = poll(&mut w, &p, &[(10, open(&[MARIO]))], &[(10, "Snes9x")]);
    assert_eq!(games(&second), ["mario"]);
    assert_eq!(second.seen["mario"], SNES9X);
    // Not launched: nothing to override.
    assert!(second.overridden.is_empty());
}

#[test]
fn a_game_list_being_read_is_no_answer() {
    let mut w = Watcher::default();
    let p = [emu(10, SNES9X, None)];
    // Mario, then two at once (the list), then Mario again: never twice in a row.
    poll(&mut w, &p, &[(10, open(&[MARIO]))], &[]);
    poll(&mut w, &p, &[(10, open(&[MARIO, ZELDA]))], &[]);
    let out = poll(&mut w, &p, &[(10, open(&[MARIO]))], &[]);
    assert!(out.seen.is_empty());
    // A different single game each poll is not confirmed either.
    poll(&mut w, &p, &[(10, open(&[ZELDA]))], &[]);
    let out = poll(&mut w, &p, &[(10, open(&[MARIO]))], &[]);
    assert!(out.seen.is_empty());
    assert_eq!(
        games(&poll(&mut w, &p, &[(10, open(&[MARIO]))], &[])),
        ["mario"]
    );
}

#[test]
fn switching_games_moves_the_session_after_two_polls() {
    let mut w = Watcher::default();
    let p = [emu(10, SNES9X, None)];
    for _ in 0..2 {
        poll(
            &mut w,
            &p,
            &[(10, open(&[MARIO]))],
            &[(10, "Snes9x - Mario")],
        );
    }
    // One poll of Zelda: Mario still counts.
    let out = poll(
        &mut w,
        &p,
        &[(10, open(&[ZELDA]))],
        &[(10, "Snes9x - Zelda")],
    );
    assert_eq!(games(&out), ["mario"]);
    let out = poll(
        &mut w,
        &p,
        &[(10, open(&[ZELDA]))],
        &[(10, "Snes9x - Zelda")],
    );
    assert_eq!(games(&out), ["zelda"]);
}

#[test]
fn a_rom_read_into_memory_stays_until_the_title_changes() {
    let mut w = Watcher::default();
    let p = [emu(10, SNES9X, None)];
    for _ in 0..2 {
        poll(
            &mut w,
            &p,
            &[(10, open(&[MARIO]))],
            &[(10, "Snes9x 1.62 - FPS 60")],
        );
    }
    // The file was closed after loading; the title is the same (numbers aside): still Mario.
    for fps in ["59", "60", "58"] {
        let title = format!("Snes9x 1.62 - FPS {fps}");
        let out = poll(&mut w, &p, &[(10, open(&[]))], &[(10, title.as_str())]);
        assert_eq!(games(&out), ["mario"]);
    }
    // A poll without a play window (the window is being recreated) changes nothing.
    let out = poll(&mut w, &p, &[(10, open(&[]))], &[]);
    assert_eq!(games(&out), ["mario"]);
    // The content is closed: the title changes and nothing names a game.
    let out = poll(&mut w, &p, &[(10, open(&[]))], &[(10, "Snes9x 1.62")]);
    assert!(out.seen.is_empty());
}

#[test]
fn the_title_alone_identifies_a_game() {
    let mut w = Watcher::default();
    let p = [emu(10, SNES9X, None)];
    poll(&mut w, &p, &[], &[(10, "Snes9x - Super Metroid")]);
    let out = poll(&mut w, &p, &[], &[(10, "Snes9x - Super Metroid")]);
    assert_eq!(games(&out), ["metroid"]);
    // Back to the emulator's own title: ended.
    let out = poll(&mut w, &p, &[], &[(10, "Snes9x")]);
    assert!(out.seen.is_empty());
}

#[test]
fn exited_and_reused_processes_start_over() {
    let mut w = Watcher::default();
    let p = [emu(10, SNES9X, None)];
    for _ in 0..2 {
        poll(&mut w, &p, &[(10, open(&[MARIO]))], &[]);
    }
    // The process exits: forgotten.
    assert!(poll(&mut w, &[], &[], &[]).seen.is_empty());
    assert!(w.states.is_empty());
    // Its id is reused by another emulator: a new process, nothing carried over.
    let other = [emu(10, r"C:\Emu\bsnes.exe", None)];
    let out = poll(&mut w, &other, &[(10, open(&[]))], &[]);
    assert!(out.seen.is_empty());
    // The same program started again under the same id (another creation time): reset too.
    for _ in 0..2 {
        poll(&mut w, &p, &[(10, open(&[MARIO]))], &[]);
    }
    let restarted = Inspection {
        created: Some(T0 + 60_000),
        open_files: Some(Vec::new()),
        ..Default::default()
    };
    let out = poll(&mut w, &p, &[(10, restarted)], &[(10, "Snes9x")]);
    assert!(out.seen.is_empty(), "the old game is not carried over");
}

#[test]
fn a_launched_emulator_keeps_its_game_until_something_is_identified() {
    let mut w = Watcher::default();
    let p = [emu(10, SNES9X, Some("mario"))];
    // Nothing identified: the launched attribution stays as it is (not overridden).
    for _ in 0..3 {
        let out = poll(&mut w, &p, &[(10, open(&[]))], &[(10, "Snes9x")]);
        assert!(out.seen.is_empty() && out.overridden.is_empty());
    }
    // A game is identified: the identification replaces the launched attribution.
    for _ in 0..2 {
        poll(&mut w, &p, &[(10, open(&[ZELDA]))], &[]);
    }
    let out = poll(&mut w, &p, &[(10, open(&[ZELDA]))], &[]);
    assert_eq!(games(&out), ["zelda"]);
    assert_eq!(out.overridden, HashSet::from([10]));
    // A launched process is looked at without a play window too.
    let hidden = [EmuProcess {
        window: false,
        ..emu(10, SNES9X, Some("mario"))
    }];
    assert_eq!(games(&poll(&mut w, &hidden, &[], &[])), ["zelda"]);
}

#[test]
fn the_command_line_names_the_first_game_until_a_switch() {
    let mut w = Watcher::default();
    let p = [emu(10, SNES9X, Some("mario"))];
    let start = Inspection {
        created: Some(T0),
        command_line: Some(format!(r#""{SNES9X}" "{MARIO}""#)),
        open_files: Some(Vec::new()),
        ..Default::default()
    };
    poll(&mut w, &p, &[(10, start)], &[(10, "Snes9x")]);
    let out = poll(&mut w, &p, &[(10, open(&[]))], &[(10, "Snes9x")]);
    assert_eq!(games(&out), ["mario"]);
    // The command line is a claim: it holds while nothing contradicts it.
    let out = poll(
        &mut w,
        &p,
        &[(10, open(&[]))],
        &[(10, "Snes9x - other text")],
    );
    assert_eq!(games(&out), ["mario"]);
    // The user loads Zelda from the menu: once confirmed, the command line is stale...
    for _ in 0..2 {
        poll(
            &mut w,
            &p,
            &[(10, open(&[ZELDA]))],
            &[(10, "Snes9x - Zelda")],
        );
    }
    // ...so after Zelda's file is closed and the title changes, nothing is left.
    let out = poll(&mut w, &p, &[(10, open(&[]))], &[(10, "Snes9x")]);
    assert!(out.seen.is_empty());
    assert_eq!(out.overridden, HashSet::from([10]));
}

#[test]
fn history_counts_only_when_written_after_the_start() {
    let history = |written: i64, path: &str| Inspection {
        created: Some(T0),
        open_files: Some(Vec::new()),
        history: Some(HistoryRead {
            candidates: vec![n(r"C:\RetroArch\content_history.lpl")],
            written: Some(written),
            path: normalize_path(path),
        }),
        ..Default::default()
    };
    let p = [emu(20, RETROARCH, None)];
    // Written before this RetroArch started: an old session's game, not this one's.
    let mut w = Watcher::default();
    for _ in 0..3 {
        let out = poll(&mut w, &p, &[(20, history(T0 - 1_000, MARIO))], &[]);
        assert!(out.seen.is_empty());
    }
    // Written after: the game loaded last.
    let mut w = Watcher::default();
    poll(&mut w, &p, &[(20, history(T0 + 5_000, MARIO))], &[]);
    let out = poll(&mut w, &p, &[(20, history(T0 + 5_000, MARIO))], &[]);
    assert_eq!(games(&out), ["mario"]);
    // A newer write names another game: the switch follows it.
    poll(&mut w, &p, &[(20, history(T0 + 90_000, ZELDA))], &[]);
    let out = poll(&mut w, &p, &[(20, history(T0 + 90_000, ZELDA))], &[]);
    assert_eq!(games(&out), ["zelda"]);
    // The history files found are remembered and asked for again.
    let requests = w.requests(&p, &library());
    assert_eq!(
        requests[0].history,
        Some(vec![n(r"C:\RetroArch\content_history.lpl")])
    );
    // Other emulators have no history to read.
    assert_eq!(
        Watcher::default().requests(&[emu(1, SNES9X, None)], &library())[0].history,
        None
    );
}

#[test]
fn an_inspection_that_did_not_finish_changes_nothing() {
    let mut w = Watcher::default();
    let p = [emu(10, SNES9X, None)];
    for _ in 0..2 {
        poll(
            &mut w,
            &p,
            &[(10, open(&[MARIO]))],
            &[(10, "Snes9x - Mario")],
        );
    }
    w.requests(&p, &library());
    let titles = HashMap::from([(10, vec!["Snes9x".to_string()])]);
    let out = w.observe(&p, None, &titles, &library());
    assert_eq!(games(&out), ["mario"], "kept, not ended by the title");
}

#[test]
fn two_emulators_play_two_games_at_once() {
    let mut w = Watcher::default();
    let p = [emu(10, SNES9X, None), emu(11, r"C:\Emu\bsnes.exe", None)];
    let found = [(10, open(&[MARIO])), (11, open(&[ZELDA]))];
    poll(&mut w, &p, &found, &[]);
    let out = poll(&mut w, &p, &found, &[]);
    assert_eq!(games(&out), ["mario", "zelda"]);
    assert_eq!(out.seen["zelda"], r"C:\Emu\bsnes.exe");
}

#[test]
fn which_processes_are_emulators() {
    let index = RomIndex::build(
        &[rom("mario", "Mario", "snes", MARIO)],
        &[
            serde_json::from_value::<EmulatorProfile>(serde_json::json!({
                "id": "custom",
                "name": "Custom",
                "executable": r"E:\Tools\MyEmu\run.exe",
                "args": "{rom}",
                "systems": ["snes"],
            }))
            .unwrap(),
        ],
        normalize_path,
        |_| None,
    );
    let processes: Vec<ProcessInfo> = [
        r"C:\Emu\snes9x-x64.exe",
        r"E:\Tools\MyEmu\run.exe",
        r"C:\Emu\launched.exe",
        r"C:\Games\Celeste\Celeste.exe",
        r"C:\Emu\duckstation-qt-x64-ReleaseLTCG.exe",
    ]
    .iter()
    .enumerate()
    .map(|(i, p)| ProcessInfo {
        path: p.to_string(),
        pid: 100 + i as u32,
    })
    .collect();
    let watched = |pid: u32, exe: &str, rom: bool| WatchedProcess {
        pid,
        exe: n(exe),
        rom,
    };
    // A ROM launch, and a PC game started through a custom launcher (never looked at).
    let launched: HashMap<String, WatchedProcess> = [
        (
            "mario".to_string(),
            watched(102, r"C:\Emu\launched.exe", true),
        ),
        (
            "celeste".to_string(),
            watched(103, r"C:\Games\Celeste\Celeste.exe", false),
        ),
    ]
    .into();
    let guard = PathGuard::default();
    let pids = |list: &[EmuProcess]| list.iter().map(|e| e.pid).collect::<Vec<_>>();
    let on = emulator_processes(&processes, &index, &launched, true, &guard);
    assert_eq!(pids(&on), [100, 101, 102, 104]);
    assert_eq!(on[2].launched.as_deref(), Some("mario"));
    assert_eq!(
        index.emulator_systems(&n(r"E:\Tools\MyEmu\run.exe")),
        ["snes"]
    );
    // External detection off: only what GameLobbies launched is looked at.
    let off = emulator_processes(&processes, &index, &launched, false, &guard);
    assert_eq!(pids(&off), [102]);
    // A reused process id (another program) is not the launched emulator.
    let reused: HashMap<String, WatchedProcess> = [(
        "mario".to_string(),
        watched(103, r"C:\Emu\launched.exe", true),
    )]
    .into();
    assert!(emulator_processes(&processes, &index, &reused, false, &guard).is_empty());
    // Only play windows count for the others; titles are kept per process.
    let mut on = on;
    set_windows(&mut on, &HashSet::from([100]));
    assert!(on[0].window && !on[1].window);
    let windows = [crate::platform::WindowEntry {
        info: crate::platform::WindowInfo {
            pid: 100,
            visible: true,
            width: 640,
            height: 480,
            ..Default::default()
        },
        class: "Snes9X".into(),
        title: " Snes9x - Mario ".into(),
    }];
    let titles = window_titles(&windows, &HashSet::from([100]));
    assert_eq!(titles[&100], ["Snes9x - Mario"]);
    assert!(window_titles(&windows, &HashSet::new()).is_empty());
}

#[test]
fn only_emulators_and_rom_launches_are_ever_inspected() {
    // A PC game started through a custom launcher or a launch type is watched too, but its
    // process (maybe under anti-cheat) must never be looked at: not taken as an emulator
    // process with detection on or off.
    let index = library();
    let processes = [ProcessInfo {
        path: r"C:\Games\Shooter\shooter.exe".into(),
        pid: 50,
    }];
    let launched: HashMap<String, WatchedProcess> = [(
        "shooter".to_string(),
        WatchedProcess {
            pid: 50,
            exe: n(r"C:\Games\Shooter\shooter.exe"),
            rom: false,
        },
    )]
    .into();
    let guard = PathGuard::default();
    for detect in [true, false] {
        assert!(emulator_processes(&processes, &index, &launched, detect, &guard).is_empty());
    }
    // And the watcher never asks to read a process that is neither, however it got there.
    let stray = EmuProcess {
        pid: 51,
        exe: n(r"C:\Windows\System32\cmd.exe"),
        path: r"C:\Windows\System32\cmd.exe".into(),
        launched: None,
        window: true,
    };
    let mut w = Watcher::default();
    assert!(w.requests(&[stray], &index).is_empty());
    assert!(w.states.is_empty());
    // A ROM launch of a program not known as an emulator is looked at (it was started for a
    // ROM route); a known emulator is too.
    assert_eq!(
        w.requests(
            &[
                emu(52, r"C:\Emu\custom.exe", Some("mario")),
                emu(53, SNES9X, None)
            ],
            &index
        )
        .len(),
        2
    );
}

#[test]
fn ambiguous_emulator_names_count_only_in_emulator_roots_or_profiles() {
    let index = RomIndex::build_with(
        &[rom("mario", "Mario", "snes", MARIO)],
        &[],
        &[n(r"E:\Emulators")],
        normalize_path,
        |_| None,
        |_| None,
    );
    assert!(!index.is_emulator_program(&n(r"D:\Games\Eden\eden.exe")));
    assert!(!index.is_emulator_program(&n(r"C:\Tools\fusion.exe")));
    assert!(index.is_emulator_program(&n(r"E:\Emulators\Eden\eden.exe")));
    assert!(index.is_emulator_program(&n(r"D:\Anywhere\snes9x-x64.exe")));
    let processes = [ProcessInfo {
        path: r"D:\Games\Eden\Eden.exe".into(),
        pid: 7,
    }];
    assert!(emulator_processes(
        &processes,
        &index,
        &HashMap::new(),
        true,
        &PathGuard::default()
    )
    .is_empty());
}

#[test]
fn mapped_subst_and_junction_folders_match_their_resolved_form() {
    // Windows names an open file by where it really is: a mapped drive as its share, a subst
    // drive or a junction as its target. The library keeps the path the user chose.
    let resolved = |dir: &str| -> Option<String> {
        match dir {
            r"z:\roms\snes" => Some(n(r"\\nas\share\roms\snes")),
            r"s:\ps3\demons souls" => Some(n(r"D:\Real\PS3\Demons Souls")),
            _ => None,
        }
    };
    let index = RomIndex::build_with(
        &[
            rom("mario", "Mario", "snes", r"Z:\Roms\SNES\Mario.sfc"),
            rom(
                "ps3",
                "Demon's Souls",
                "ps3",
                r"S:\PS3\Demons Souls\PS3_GAME\USRDIR\EBOOT.BIN",
            ),
        ],
        &[],
        &[],
        normalize_path,
        |_| None,
        resolved,
    );
    assert_eq!(
        matched(&index, &[r"\\?\UNC\nas\share\Roms\SNES\Mario.sfc"]),
        one("mario")
    );
    assert_eq!(matched(&index, &[r"Z:\Roms\SNES\Mario.sfc"]), one("mario"));
    assert_eq!(
        matched(&index, &[r"D:\Real\PS3\Demons Souls\PS3_GAME\USRDIR\a.dat"]),
        one("ps3")
    );
}

#[test]
fn the_index_is_rebuilt_only_when_its_sources_change_and_sheets_are_cached() {
    let games = [rom("mario", "Mario", "snes", MARIO)];
    let base = fingerprint(&games, &[], &[]);
    // A PC game edit leaves the ROM index as it is.
    let mut pc = rom("pc", "PC", "pc", r"D:\Games\pc.exe");
    pc.routes[0].source_id = "local".into();
    assert_eq!(fingerprint(&[games[0].clone(), pc], &[], &[]), base);
    // A ROM route, a title, a profile or a root does not.
    let mut moved = games[0].clone();
    moved.routes[0].launch_target = r"D:\Roms\SNES\Mario2.sfc".into();
    assert_ne!(fingerprint(&[moved], &[], &[]), base);
    let mut renamed = games[0].clone();
    renamed.title = "Mario 2".into();
    assert_ne!(fingerprint(&[renamed], &[], &[]), base);
    assert_ne!(fingerprint(&games, &[], &[n(r"E:\Emulators")]), base);
    // Sheets are read again only when their size or write time changed.
    let dir = std::env::temp_dir().join(format!("gl-sheets-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let cue = dir.join("Game.cue");
    std::fs::write(&cue, "FILE \"a.bin\" BINARY\n").unwrap();
    let key = n(&cue.to_string_lossy());
    let mut cache = SheetCache::default();
    let mut used = HashSet::new();
    assert!(cache.read(&key, &mut used).unwrap().contains("a.bin"));
    assert!(cache.sheets.contains_key(&key));
    std::fs::write(&cue, "FILE \"bb.bin\" BINARY\n").unwrap();
    assert!(cache.read(&key, &mut used).unwrap().contains("bb.bin"));
    cache.keep(&HashSet::new());
    assert!(
        cache.sheets.is_empty(),
        "sheets no route uses are forgotten"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn archive_members_are_cut_on_the_original_text() {
    // `to_lowercase` changes the length of some characters (İ): the cut must not move.
    let json = r#"{"items": [{"path": "D:\\İstanbul İİ\\Game.ZIP#game.sfc"}]}"#;
    let path = history_first_path(json).unwrap();
    assert!(path.ends_with(r"\game.zip"), "{path}");
    assert_eq!(strip_archive_member("İİİ.zip#x"), "İİİ.zip");
    assert_eq!(strip_archive_member(r"D:\x.7Z#y.bin"), r"D:\x.7Z");
}

fn command_line_start(exe: &str, rom_path: &str) -> Inspection {
    Inspection {
        created: Some(T0),
        command_line: Some(format!(
            r#""{exe}" -L cores\snes9x_libretro.dll "{rom_path}""#
        )),
        open_files: Some(Vec::new()),
        ..Default::default()
    }
}

#[test]
fn a_claim_alone_ends_when_the_title_changes_in_an_emulator_the_user_opened() {
    let mut w = Watcher::default();
    let p = [emu(20, RETROARCH, None)];
    poll(
        &mut w,
        &p,
        &[(20, command_line_start(RETROARCH, MARIO))],
        &[(20, "RetroArch")],
    );
    let out = poll(&mut w, &p, &[], &[(20, "RetroArch")]);
    assert_eq!(games(&out), ["mario"]);
    // The title changes once while the game loads: still played.
    let out = poll(&mut w, &p, &[], &[(20, "RetroArch Snes9x 1.62 FPS 60")]);
    assert_eq!(games(&out), ["mario"]);
    let out = poll(&mut w, &p, &[], &[(20, "RetroArch Snes9x 1.62 FPS 59")]);
    assert_eq!(games(&out), ["mario"]);
    // Back in the menu: nothing in the present names the game, the title changed again.
    let out = poll(&mut w, &p, &[], &[(20, "RetroArch")]);
    assert!(out.seen.is_empty());
    // The command line does not start it again.
    for _ in 0..3 {
        assert!(poll(&mut w, &p, &[], &[(20, "RetroArch")]).seen.is_empty());
    }

    // A launched emulator keeps its game while the claim stands, as before.
    let mut w = Watcher::default();
    let p = [emu(21, RETROARCH, Some("mario"))];
    poll(
        &mut w,
        &p,
        &[(21, command_line_start(RETROARCH, MARIO))],
        &[(21, "RetroArch")],
    );
    for title in [
        "RetroArch",
        "RetroArch Snes9x",
        "RetroArch",
        "RetroArch Menu",
    ] {
        assert_eq!(games(&poll(&mut w, &p, &[], &[(21, title)])), ["mario"]);
    }
}

#[test]
fn a_game_known_only_from_its_files_is_not_reported_while_files_cannot_be_read() {
    let confirm = |w: &mut Watcher, p: &[EmuProcess], found: Inspection, title: &str| {
        for _ in 0..2 {
            poll(w, p, &[(p[0].pid, found.clone())], &[(p[0].pid, title)]);
        }
    };
    let unfinished = |w: &mut Watcher, p: &[EmuProcess], title: &str| {
        w.requests(p, &library());
        let titles = HashMap::from([(p[0].pid, vec![title.to_string()])]);
        w.observe(p, None, &titles, &library())
    };
    // Opened by the user, known from its open file only.
    let mut w = Watcher::default();
    let p = [emu(10, SNES9X, None)];
    confirm(&mut w, &p, open(&[MARIO]), "Snes9x");
    for _ in 1..MAX_FAILED_INSPECTIONS {
        assert_eq!(games(&unfinished(&mut w, &p, "Snes9x")), ["mario"]);
    }
    assert!(unfinished(&mut w, &p, "Snes9x").seen.is_empty());
    // It counts again once an inspection finishes.
    assert_eq!(
        games(&poll(
            &mut w,
            &p,
            &[(10, open(&[MARIO]))],
            &[(10, "Snes9x")]
        )),
        ["mario"]
    );
    // A launched one keeps counting, and so does a game named in the window title.
    let mut w = Watcher::default();
    let p = [emu(11, SNES9X, Some("mario"))];
    confirm(&mut w, &p, open(&[MARIO]), "Snes9x");
    for _ in 0..MAX_FAILED_INSPECTIONS + 2 {
        assert_eq!(games(&unfinished(&mut w, &p, "Snes9x")), ["mario"]);
    }
    let mut w = Watcher::default();
    let p = [emu(12, SNES9X, None)];
    confirm(&mut w, &p, open(&[]), "Snes9x - Super Metroid");
    for _ in 0..MAX_FAILED_INSPECTIONS + 2 {
        let out = unfinished(&mut w, &p, "Snes9x - Super Metroid");
        assert_eq!(games(&out), ["metroid"]);
    }
}

// ---------------------------------------------------------------------------
// Windows: the handle path on a real process

#[cfg(windows)]
#[test]
fn a_file_this_process_holds_open_is_found_through_its_handles() {
    let dir = std::env::temp_dir().join(format!("gl-emuwatch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Held Open (USA).sfc");
    std::fs::write(&path, b"rom").unwrap();
    // Held open for reading, as an emulator reads a ROM.
    let file = std::fs::File::open(&path).unwrap();
    let deadline = std::time::Instant::now() + INSPECT_TIMEOUT;
    let found = win::open_files(std::process::id(), deadline).expect("handles readable");
    // The handle gives the long form even when TEMP is an 8.3 path.
    let key = crate::localscan::path_key(&path.to_string_lossy()).unwrap();
    assert!(
        found.contains(&key),
        "{key} not in {} open files",
        found.len()
    );
    // Folders are never listed as open files (every process holds its working folder open).
    let cwd = std::env::current_dir().unwrap();
    let cwd_key = crate::localscan::path_key(&cwd.to_string_lossy()).unwrap();
    assert!(!found.contains(&cwd_key));
    // Matched like any ROM through the index.
    let index = RomIndex::from_library(
        &[rom("held", "Held Open", "snes", &path.to_string_lossy())],
        &[],
        &[],
        &mut SheetCache::default(),
    );
    assert_eq!(
        index.match_paths(found.iter().map(String::as_str), false),
        one("held")
    );
    drop(file);
    let after = win::open_files(std::process::id(), deadline).unwrap();
    assert!(!after.contains(&key), "closed handles are gone");
    // The other facts of a process are readable with limited rights.
    let created = win::created_ms(std::process::id()).unwrap();
    assert!(created > T0 && created <= crate::types::now_ms());
    let line = win::command_line(std::process::id()).unwrap();
    assert!(!split_command_line(&line)[0].is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}
