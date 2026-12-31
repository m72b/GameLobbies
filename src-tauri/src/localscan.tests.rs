use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

#[test]
fn shortcut_text_with_line_breaks_or_bidi_controls_is_flagged() {
    for bad in ["a\nb", "a\r", "x\u{202e}y", "\u{200e}", "a\tb"] {
        assert!(has_odd_chars(bad), "{bad:?}");
    }
    assert!(!has_odd_chars(
        "C:\\Games\\Cairn\\cairn.exe --windowed \u{200d}"
    ));
}

pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(name: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let dir = crate::platform::long_path(&std::env::temp_dir()).join(format!(
            "gamelobbies-test-{name}-{}-{}",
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

    pub fn file(&self, rel: &str) -> PathBuf {
        self.write(rel, b"x")
    }

    pub fn write(&self, rel: &str, content: &[u8]) -> PathBuf {
        let path = self.0.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, content).unwrap();
        path
    }

    pub fn dir(&self, rel: &str) -> PathBuf {
        let path = self.0.join(rel);
        std::fs::create_dir_all(&path).unwrap();
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scan(dir: &TempDir) -> GameScan {
    scan_games(dir.path(), &ScanInputs::default(), &mut |_, _| {}).unwrap()
}

fn rom_names(scan: &GameScan) -> Vec<String> {
    let mut names: Vec<String> = scan
        .roms
        .iter()
        .map(|g| {
            format!(
                "{}:{}",
                g.system,
                g.path.file_name().unwrap().to_string_lossy()
            )
        })
        .collect();
    names.sort();
    names
}

fn sfo(title: &str) -> Vec<u8> {
    let key = b"TITLE\0\0\0";
    let value = format!("{title}\0");
    let mut data = Vec::new();
    data.extend(b"\0PSF");
    data.extend(1u32.to_le_bytes());
    let keys = 20 + 16;
    let values = keys + key.len();
    data.extend((keys as u32).to_le_bytes());
    data.extend((values as u32).to_le_bytes());
    data.extend(1u32.to_le_bytes());
    data.extend(0u16.to_le_bytes());
    data.extend(0x0204u16.to_le_bytes());
    data.extend((value.len() as u32).to_le_bytes());
    data.extend((value.len() as u32).to_le_bytes());
    data.extend(0u32.to_le_bytes());
    data.extend(key);
    data.extend(value.as_bytes());
    data
}

#[test]
fn index_formats_win_over_the_files_they_list() {
    let dir = TempDir::new("scan-index");
    dir.write(
        "PS1/Crash (USA).cue",
        b"FILE \"Crash (USA) (Track 1).bin\" BINARY\r\n  TRACK 01 MODE2/2352\r\nFILE \"Crash (USA) (Track 2).bin\" BINARY\r\n",
    );
    dir.file("PS1/Crash (USA) (Track 1).bin");
    dir.file("PS1/Crash (USA) (Track 2).bin");
    dir.file("PS1/Lone.bin");
    dir.write(
        "PS1/FF7.m3u",
        b"#EXTM3U\nFF7 (Disc 1).cue\nFF7 (Disc 2).cue\n",
    );
    dir.write(
        "PS1/FF7 (Disc 1).cue",
        b"FILE \"FF7 (Disc 1).bin\" BINARY\n",
    );
    dir.write(
        "PS1/FF7 (Disc 2).cue",
        b"FILE \"FF7 (Disc 2).bin\" BINARY\n",
    );
    dir.file("PS1/FF7 (Disc 1).bin");
    dir.file("PS1/FF7 (Disc 2).bin");
    dir.file("PS2/Xenosaga (USA) (Disc 2).iso");
    dir.file("PS2/Xenosaga (USA) (Disc 1).iso");
    dir.file("PS2/readme.txt");
    dir.write(
        "Dreamcast/Shenmue/disc.gdi",
        b"3\n1 0 4 2352 track01.bin 0\n2 600 0 2352 \"track 02.raw\" 0\n3 45000 4 2352 track03.bin 0\n",
    );
    for t in ["track01.bin", "track 02.raw", "track03.bin"] {
        dir.file(&format!("Dreamcast/Shenmue/{t}"));
    }
    dir.write("Saturn/Panzer.ccd", b"[CloneCD]");
    dir.file("Saturn/Panzer.img");
    dir.file("Saturn/Panzer.sub");
    let result = scan(&dir);
    assert_eq!(
        rom_names(&result),
        [
            "dreamcast:disc.gdi",
            "ps1:Crash (USA).cue",
            "ps1:FF7.m3u",
            "ps1:Lone.bin",
            "ps2:Xenosaga (USA) (Disc 1).iso",
            "saturn:Panzer.ccd",
        ]
    );
    let xeno = result.roms.iter().find(|g| g.system == "ps2").unwrap();
    assert_eq!(xeno.title, "Xenosaga");
    assert_eq!(xeno.other_discs.len(), 1);
    assert_eq!(result.skipped, 0, "{:?}", result.samples);
}

#[test]
fn folder_games_switch_extras_and_unknown_folders() {
    let dir = TempDir::new("scan-folders");
    dir.write("Sony 3/BLUS30443/PS3_GAME/PARAM.SFO", &sfo("Demon's Souls"));
    for i in 0..50 {
        dir.file(&format!("Sony 3/BLUS30443/PS3_GAME/USRDIR/data{i}.bin"));
    }
    dir.file("Sony 3/BLUS30443/PS3_GAME/USRDIR/EBOOT.BIN");
    dir.file("Sony 3/NPUB31154/USRDIR/EBOOT.BIN");
    dir.file("Nintendo Switch/Zelda [01007EF00011E000][v0].nsp");
    dir.file("Nintendo Switch/Zelda [01007EF00011E800][v65536].nsp");
    dir.file("Nintendo Switch/Zelda DLC [01007EF00011F001][v0].nsp");
    dir.file("Wii U/Mario Kart 8/code/Turbo.rpx");
    dir.file("Wii U/Mario Kart 8/meta/meta.xml");
    dir.file("Wii U/Mario Kart 8/code/app.xml");
    dir.file("Stuff/random.bin");
    dir.file("Stuff/Deep/x.iso");
    dir.file("loose.iso");
    let result = scan(&dir);
    assert_eq!(
        rom_names(&result),
        [
            "ps3:EBOOT.BIN",
            "ps3:EBOOT.BIN",
            "switch:Zelda [01007EF00011E000][v0].nsp",
            "wiiu:Turbo.rpx"
        ]
    );
    let titles: HashSet<&str> = result.roms.iter().map(|g| g.title.as_str()).collect();
    assert!(titles.contains("Demon's Souls"), "{titles:?}");
    assert!(titles.contains("NPUB31154"));
    assert!(titles.contains("Mario Kart 8"));
    assert!(result
        .roms
        .iter()
        .all(|g| g.system != "ps3" || g.format == "folder"));
    assert_eq!(result.skipped, 5, "{:?}", result.samples);
    let unsupported: Vec<&str> = result.unsupported.iter().map(|u| u.path.as_str()).collect();
    assert_eq!(unsupported.len(), 1);
    assert!(unsupported[0].ends_with("Stuff"));
}

#[test]
fn pc_folders_pick_executables_or_report_ambiguity() {
    let dir = TempDir::new("scan-pc");
    dir.file("PC/Hollow Knight/Hollow Knight.exe");
    dir.file("PC/Hollow Knight/UnityCrashHandler64.exe");
    dir.file("PC/Hollow Knight/unins000.exe");
    dir.file("PC/Celeste/Celeste.exe");
    dir.file("PC/Mystery/alpha.exe");
    dir.file("PC/Mystery/beta.exe");
    dir.file("PC/Empty/readme.txt");
    dir.write(
        "PC/Doom.url",
        b"[InternetShortcut]\r\nURL=steam://rungameid/2280\r\n",
    );
    dir.write(
        "PC/Phish.url",
        b"[InternetShortcut]\nURL=https://evil.example/x.exe\n",
    );
    dir.write(
        "PC/Local.url",
        b"[InternetShortcut]\nURL=file:///C:/Windows/System32/calc.exe\n",
    );
    dir.file("PC/setup.exe");
    let inputs = ScanInputs::default();
    let result = scan_games(dir.path(), &inputs, &mut |_, _| {}).unwrap();
    let mut pcs: Vec<String> = result
        .pcs
        .iter()
        .map(|g| format!("{}={}", g.title, g.target))
        .collect();
    pcs.sort();
    let folder = |rel: &str| {
        dir.path()
            .join(rel.replace('/', "\\"))
            .to_string_lossy()
            .into_owned()
    };
    assert_eq!(
        pcs,
        [
            format!("Celeste={}", folder("PC/Celeste/Celeste.exe")),
            "Doom=steam://rungameid/2280".to_string(),
            format!(
                "Hollow Knight={}",
                folder("PC/Hollow Knight/Hollow Knight.exe")
            ),
        ]
    );
    let doom = result.pcs.iter().find(|g| g.title == "Doom").unwrap();
    assert!(doom.source.ends_with("Doom.url") && doom.folder.is_none());
    assert_eq!(result.ambiguous.len(), 1);
    assert_eq!(result.ambiguous[0].title, "Mystery");
    assert_eq!(result.ambiguous[0].candidates.len(), 2);
    let mut unsupported: Vec<&str> = result.unsupported.iter().map(|u| u.path.as_str()).collect();
    unsupported.sort();
    assert_eq!(
        unsupported.len(),
        3,
        "Empty, Local.url and Phish.url: {unsupported:?}"
    );
    assert!(unsupported.iter().any(|p| p.ends_with("Phish.url")));
    assert!(unsupported.iter().any(|p| p.ends_with("Local.url")));
    let mut inputs = ScanInputs::default();
    inputs.exe_choices.insert(
        key_of(&dir.path().join("PC/Mystery")),
        folder("PC/Mystery/beta.exe"),
    );
    inputs
        .ignored
        .insert(key_of(&dir.path().join("PC/Celeste")));
    let result = scan_games(dir.path(), &inputs, &mut |_, _| {}).unwrap();
    assert!(result.ambiguous.is_empty());
    assert!(result.pcs.iter().any(|g| g.target.ends_with("beta.exe")));
    assert!(!result.pcs.iter().any(|g| g.title == "Celeste"));
    assert_eq!(
        pick_executable(&dir.path().join("PC/Gone"), "Gone"),
        Pick::Unreadable
    );
}

#[cfg(windows)]
#[test]
fn lnk_shortcuts_are_resolved_and_never_auto_added_with_arguments() {
    use crate::platform::create_shortcut;
    let dir = TempDir::new("scan-lnk");
    let tool = dir.file("Bin/tool.exe");
    let tool_text = tool.to_string_lossy().into_owned();
    dir.dir("PC/Plain");
    create_shortcut(&dir.path().join("PC/Plain/Play.lnk"), &tool_text, "").unwrap();
    dir.dir("PC/Args");
    let args_lnk = dir.path().join("PC/Args/Play.lnk");
    create_shortcut(&args_lnk, &tool_text, "-connect evil.example").unwrap();
    let script = dir.path().join("PC/Script.lnk");
    create_shortcut(&script, r"C:\Windows\System32\cmd.exe", "/c calc").unwrap();
    let missing = dir.path().join("PC/Missing.lnk");
    create_shortcut(&missing, &dir.path().join("nope.exe").to_string_lossy(), "").unwrap();

    let result = scan_games(dir.path(), &ScanInputs::default(), &mut |_, _| {}).unwrap();
    assert_eq!(result.pcs.len(), 1, "{:?}", result.pcs);
    let plain = &result.pcs[0];
    assert_eq!(plain.title, "Plain");
    assert_eq!(key_of(Path::new(&plain.target)), key_of(&tool));
    assert!(plain.source.ends_with("Plain"));
    let mut pending: Vec<(String, String)> = result
        .shortcuts
        .iter()
        .map(|s| (s.title.clone(), s.arguments.clone()))
        .collect();
    pending.sort();
    assert_eq!(
        pending,
        [
            ("Args".to_string(), "-connect evil.example".to_string()),
            ("Missing".to_string(), String::new()),
            ("Script".to_string(), "/c calc".to_string()),
        ]
    );
    let args_item = result.shortcuts.iter().find(|s| s.title == "Args").unwrap();
    assert_eq!(key_of(Path::new(&args_item.target)), key_of(&tool));
    assert!(args_item.folder.is_some());

    let mut inputs = ScanInputs::default();
    inputs.shortcut_ok.insert(
        key_of(&args_lnk),
        (args_item.target.clone(), args_item.arguments.clone()),
    );
    let result = scan_games(dir.path(), &inputs, &mut |_, _| {}).unwrap();
    let args_game = result.pcs.iter().find(|g| g.title == "Args").unwrap();
    assert_eq!(key_of(Path::new(&args_game.target)), key_of(&args_lnk));
    create_shortcut(&args_lnk, &tool_text, "-connect other.example").unwrap();
    assert!(matches!(
        classify_shortcut(&args_lnk, &inputs.shortcut_ok),
        ShortcutKind::NeedsConfirmation { .. }
    ));
    assert_eq!(
        classify_shortcut(&dir.path().join("PC/gone.lnk"), &inputs.shortcut_ok),
        ShortcutKind::Unreadable
    );
}

#[test]
fn index_references_stay_inside_their_folder() {
    let dir = TempDir::new("scan-index-escape");
    let abs = dir.file("PS1/Abs.cue");
    dir.write(
        "PS1/List.m3u",
        format!(
            "../Saturn/Escape.cue\n{}\nSub/Disc.cue\nC:Drive.cue\n",
            abs.display()
        )
        .as_bytes(),
    );
    dir.file("PS1/Sub/Disc.cue");
    dir.file("PS1/Drive.cue");
    dir.file("Saturn/Escape.cue");
    let result = scan(&dir);
    assert_eq!(
        rom_names(&result),
        [
            "ps1:Abs.cue",
            "ps1:Drive.cue",
            "ps1:List.m3u",
            "saturn:Escape.cue"
        ]
    );
    let d = Path::new(r"D:\Roms");
    assert_eq!(local_reference(d, "a.bin"), Some(d.join("a.bin")));
    assert_eq!(local_reference(d, "sub/a.bin"), Some(d.join("sub/a.bin")));
    for bad in [
        "../a.bin",
        r"..\a.bin",
        r"C:\a.bin",
        "C:a.bin",
        r"\a.bin",
        "/a.bin",
        "./a.bin",
        "a.bin:stream",
        "",
    ] {
        assert_eq!(local_reference(d, bad), None, "{bad}");
    }
}

#[cfg(windows)]
#[test]
fn folders_that_cant_be_listed_are_unreadable() {
    let dir = TempDir::new("scan-denied");
    dir.file("GBA/Open.gba");
    let locked = dir.dir("GBA/Locked");
    dir.file("GBA/Locked/Hidden.gba");
    let user = "*S-1-1-0".to_string();
    let deny = std::process::Command::new("icacls")
        .arg(&locked)
        .args(["/deny", &format!("{user}:(RD)")])
        .output()
        .unwrap();
    assert!(deny.status.success());
    let result = scan(&dir);
    let _ = std::process::Command::new("icacls")
        .arg(&locked)
        .args(["/remove:d", &user])
        .output();
    assert_eq!(rom_names(&result), ["gba:Open.gba"]);
    assert_eq!(result.unreadable.len(), 1);
    assert!(result.unreadable[0].ends_with("Locked"));
}

#[test]
fn walks_are_bounded_and_skip_dot_and_metadata_entries() {
    let dir = TempDir::new("scan-bounds");
    dir.file("GBA/.hidden/secret.gba");
    dir.file("GBA/a/b/c/d/e/f/g/h/i/deep.gba");
    dir.file("GBA/Pokemon (USA).gba");
    dir.file("GBA/desktop.ini");
    dir.file("GBA/Thumbs.db");
    dir.file("$RECYCLE.BIN/GBA/x.gba");
    let result = scan(&dir);
    assert_eq!(rom_names(&result), ["gba:Pokemon (USA).gba"]);
    assert_eq!(result.skipped, 0, "{:?}", result.samples);
    let sub = scan_games(
        &dir.path().join("GBA"),
        &ScanInputs::default(),
        &mut |_, _| {},
    )
    .unwrap();
    assert_eq!(rom_names(&sub), ["gba:Pokemon (USA).gba"]);
    assert!(scan_games(
        &dir.path().join("missing"),
        &ScanInputs::default(),
        &mut |_, _| {}
    )
    .is_err());
    let full = ScanInputs {
        limits: ScanLimits::GAMES_FULL,
        ..Default::default()
    };
    let deep = scan_games(dir.path(), &full, &mut |_, _| {}).unwrap();
    assert_eq!(rom_names(&deep).len(), 2);
    let tiny = ScanInputs {
        limits: ScanLimits {
            max_depth: 10,
            max_entries: 3,
        },
        ..Default::default()
    };
    let cut = scan_games(dir.path(), &tiny, &mut |_, _| {}).unwrap();
    assert!(cut.truncated);
    assert!(cut.visited > 3);
}

#[cfg(windows)]
pub(crate) fn hide(path: &Path) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM,
    };
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let ok =
        unsafe { SetFileAttributesW(wide.as_ptr(), FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) };
    assert_ne!(ok, 0, "SetFileAttributesW failed for {}", path.display());
}

#[cfg(windows)]
pub(crate) fn sample_library(dir: &TempDir) -> PathBuf {
    let base = "Game Library";
    let f = |rel: &str| dir.file(&format!("{base}/{rel}"));
    let d = |rel: &str| dir.dir(&format!("{base}/{rel}"));
    f("Sony Playstation/Castlevania Symphony of the Night/Castlevania Symphony of the Night.chd");
    f("Sony Playstation/Castlevania Symphony of the Night/Castlevania Symphony of the Night (Japanese VA).chd");
    f("Sony Playstation 2/Sly 3 Honor Among Thieves.iso");
    dir.write(
        &format!("{base}/Sony Playstation 3/Sly Cooper Thieves in Time/PS3_GAME/PARAM.SFO"),
        &sfo("Sly Cooper: Thieves in Time"),
    );
    f("Sony Playstation 3/Sly Cooper Thieves in Time/PS3_GAME/USRDIR/EBOOT.BIN");
    f("Sony Playstation 3/Sly Cooper Thieves in Time/PS3_DISC.SFB");
    d("Sony Playstation 4");
    f("Sony Playstation Portable/Patapon.cso");
    f("Nintendo Switch/Celeste [01002B30028F6000][v0].nsp");
    f("PC Game/00356/Cairn.exe");
    f("PC Game/00356/RegroupLogs.exe");
    d("PC Game/00356/Cairn_Data/Managed");
    f("PC Game/00356/GameAssembly.dll");
    f("PC Game/00356/baselib.dll");
    d("PC Game/00356/D3D12");
    f("PC Game/01003/ObraDinn.exe");
    d("PC Game/01003/ObraDinn_Data");
    f("PC Game/01003/UnityPlayer.dll");
    for i in 0..40 {
        f(&format!("PC Game/00766/assets/file{i:02}.png"));
    }
    f("PC Game/00766/boot.xml");
    f("PC Game/00766/lime.ndll");
    f("PC Game/00766/Rogue Legacy.exe");
    f("Comic Books/00390/Volume 01.cbz");
    let root = dir.path().join(base);
    for folder in [
        "Sony Playstation",
        "Sony Playstation 2",
        "Sony Playstation 3",
        "Sony Playstation 4",
        "Sony Playstation Portable",
        "Nintendo Switch",
        "PC Game",
        "Comic Books",
        "Sony Playstation/Castlevania Symphony of the Night",
        "Sony Playstation 3/Sly Cooper Thieves in Time",
        "Sony Playstation 3/Sly Cooper Thieves in Time/PS3_GAME",
        "PC Game/00356",
        "PC Game/01003",
        "PC Game/00766",
        "PC Game/00356/Cairn.exe",
        "PC Game/00356/RegroupLogs.exe",
        "PC Game/01003/ObraDinn.exe",
        "Sony Playstation 2/Sly 3 Honor Among Thieves.iso",
    ] {
        hide(&root.join(folder));
    }
    root
}

#[cfg(windows)]
#[test]
fn hidden_system_library_scans_from_the_parent_and_from_a_system_folder() {
    let dir = TempDir::new("scan-library");
    let root = sample_library(&dir);
    let result = scan_games(&root, &ScanInputs::default(), &mut |_, _| {}).unwrap();
    assert_eq!(
        rom_names(&result),
        [
            "ps1:Castlevania Symphony of the Night (Japanese VA).chd",
            "ps1:Castlevania Symphony of the Night.chd",
            "ps2:Sly 3 Honor Among Thieves.iso",
            "ps3:EBOOT.BIN",
            "psp:Patapon.cso",
            "switch:Celeste [01002B30028F6000][v0].nsp",
        ]
    );
    let ps3 = result.roms.iter().find(|g| g.system == "ps3").unwrap();
    assert_eq!(ps3.title, "Sly Cooper: Thieves in Time");
    assert_eq!(ps3.format, "folder");
    assert!(ps3.path.ends_with("PS3_GAME/USRDIR/EBOOT.BIN"));
    let mut pcs: Vec<(String, String)> = result
        .pcs
        .iter()
        .map(|g| {
            (
                g.title.clone(),
                Path::new(&g.target)
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
            )
        })
        .collect();
    pcs.sort();
    assert_eq!(
        pcs,
        [
            ("Cairn".to_string(), "Cairn.exe".to_string()),
            ("ObraDinn".to_string(), "ObraDinn.exe".to_string()),
            ("Rogue Legacy".to_string(), "Rogue Legacy.exe".to_string()),
        ]
    );
    assert!(result.ambiguous.is_empty(), "{:?}", result.ambiguous);
    assert!(result.unreadable.is_empty());
    assert!(result
        .unsupported
        .iter()
        .any(|u| u.path.ends_with("Comic Books")));

    let ps1 = scan_games(
        &root.join("Sony Playstation"),
        &ScanInputs::default(),
        &mut |_, _| {},
    )
    .unwrap();
    assert_eq!(rom_names(&ps1).len(), 2);
    assert!(ps1.unsupported.is_empty());
    let ps2 = scan_games(
        &root.join("Sony Playstation 2"),
        &ScanInputs::default(),
        &mut |_, _| {},
    )
    .unwrap();
    assert_eq!(rom_names(&ps2), ["ps2:Sly 3 Honor Among Thieves.iso"]);
    let ps3 = scan_games(
        &root.join("Sony Playstation 3"),
        &ScanInputs::default(),
        &mut |_, _| {},
    )
    .unwrap();
    assert_eq!(ps3.roms[0].title, "Sly Cooper: Thieves in Time");
    let pc = scan_games(
        &root.join("PC Game"),
        &ScanInputs::default(),
        &mut |_, _| {},
    )
    .unwrap();
    assert_eq!(pc.pcs.len(), 3);
    assert_eq!(
        pick_executable(&root.join("PC Game/00356"), "00356"),
        Pick::One(root.join("PC Game/00356/Cairn.exe"))
    );
}

#[test]
fn pc_titles_come_from_the_executable_when_the_folder_is_a_number() {
    let exe = Path::new(r"D:\Games\PC\00356\Cairn.exe");
    assert_eq!(pc_title("00356", Some(exe)), "Cairn");
    assert_eq!(pc_title("Hollow Knight", Some(exe)), "Hollow Knight");
    assert_eq!(
        pc_title("01003 (v1.2)", Some(Path::new(r"D:\x\ObraDinn.exe"))),
        "ObraDinn"
    );
    assert_eq!(
        pc_title("00356", Some(Path::new(r"D:\x\play.lnk"))),
        "00356"
    );
    assert_eq!(pc_title("00356", None), "00356");
}

#[cfg(windows)]
#[test]
fn junctions_are_not_followed() {
    let dir = TempDir::new("scan-junction");
    let outside = TempDir::new("scan-junction-outside");
    outside.file("GBA/outside.gba");
    dir.file("GBA/inside.gba");
    let link = dir.path().join("GBA").join("link");
    let status = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&link)
        .arg(outside.path().join("GBA"))
        .output()
        .unwrap();
    assert!(status.status.success(), "mklink failed");
    let result = scan(&dir);
    assert_eq!(rom_names(&result), ["gba:inside.gba"]);
    std::fs::remove_dir(&link).unwrap();
}

#[test]
fn mixed_folder_classification_counts_toward_the_entry_cap() {
    let dir = TempDir::new("mixed-cap");
    for i in 0..40 {
        for f in ["game.exe", "a.dll", "b.dll", "c.pak", "d.pak"] {
            dir.file(&format!("Game {i:02}/{f}"));
        }
    }
    let mut inputs = ScanInputs {
        mixed: true,
        limits: ScanLimits {
            max_depth: 8,
            max_entries: 100,
        },
        ..Default::default()
    };
    let capped = scan_games(dir.path(), &inputs, &mut |_, _| {}).unwrap();
    assert!(capped.truncated, "the cap holds");
    assert!(
        capped.visited <= 100 + 10,
        "stopped near the cap: {}",
        capped.visited
    );
    assert!(capped.pcs.len() < 40, "{}", capped.pcs.len());
    inputs.limits.max_entries = 10_000;
    let full = scan_games(dir.path(), &inputs, &mut |_, _| {}).unwrap();
    assert!(!full.truncated);
    assert_eq!(full.pcs.len(), 40);
    assert!(
        full.visited >= 40 + 40 * 5,
        "classification is counted: {}",
        full.visited
    );
}

#[test]
fn index_file_parsers() {
    assert_eq!(
        cue_file("FILE \"a b.bin\" BINARY").as_deref(),
        Some("a b.bin")
    );
    assert_eq!(cue_file("FILE a.bin BINARY").as_deref(), Some("a.bin"));
    assert_eq!(cue_file("TRACK 01 AUDIO"), None);
    assert_eq!(gdi_file("3"), None);
    assert_eq!(
        gdi_file("1 0 4 2352 track01.bin 0").as_deref(),
        Some("track01.bin")
    );
    assert_eq!(
        gdi_file("2 1 0 2352 \"t 2.raw\" 0").as_deref(),
        Some("t 2.raw")
    );
    assert_eq!(
        parse_sfo_title(&sfo("Title  X")).as_deref(),
        Some("Title X")
    );
    assert_eq!(parse_sfo_title(b"\0PSF"), None);
    assert_eq!(parse_sfo_title(b"junk"), None);
}
#[cfg(windows)]
#[test]
fn shortcut_confirmations_match_short_and_long_forms() {
    use crate::platform::{create_shortcut, short_path};
    let dir = TempDir::new("scan-short-lnk");
    let tool = dir.file("Long Tools Folder/tool.exe");
    dir.dir("Long Shortcut Folder");
    let lnk = dir.path().join("Long Shortcut Folder/Server Join.lnk");
    create_shortcut(&lnk, &tool.to_string_lossy(), "-connect x").unwrap();
    let ShortcutKind::NeedsConfirmation { target, arguments } =
        classify_shortcut(&lnk, &HashMap::new())
    else {
        panic!("needs confirmation")
    };
    let short = short_path(&lnk);
    assert_eq!(key_of(&short), key_of(&lnk));
    let by_short: HashMap<String, (String, String)> =
        [(key_of(&short), (target.clone(), arguments.clone()))].into();
    assert_eq!(classify_shortcut(&lnk, &by_short), ShortcutKind::Confirmed);
    let by_long: HashMap<String, (String, String)> = [(key_of(&lnk), (target, arguments))].into();
    assert_eq!(classify_shortcut(&short, &by_long), ShortcutKind::Confirmed);
    assert_eq!(
        path_key(r"D:\Nope~1\Game.iso").as_deref(),
        Some(r"d:\nope~1\game.iso")
    );
    let gone = dir.path().join("Long Tools Folder/deleted.exe");
    let short_gone = short_path(&dir.path().join("Long Tools Folder")).join("deleted.exe");
    assert_eq!(key_of(&short_gone), key_of(&gone));
}
