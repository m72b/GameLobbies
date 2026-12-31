use super::*;

#[test]
fn state_flags_include_the_fully_installed_bit() {
    assert!(state_flags_indicate_installed(r#""StateFlags" "4""#).unwrap());
    assert!(state_flags_indicate_installed(r#""StateFlags" "6""#).unwrap());
    assert!(!state_flags_indicate_installed(r#""StateFlags" "2""#).unwrap());
    let err = state_flags_indicate_installed(r#""appid" "570""#).unwrap_err();
    assert!(err.to_string().contains("state flags"));
}

#[test]
fn parses_manifests_with_escaped_quotes() {
    let text = "\"AppState\"\n{\n\t\"appid\"\t\t\"570\"\n\t\"name\"\t\t\"Dota \\\"2\\\"\"\n\t\"StateFlags\"\t\t\"4\"\n\t\"installdir\"\t\t\"dota 2 beta\"\n}";
    let game = parse_manifest(text, Path::new(r"C:\Steam\steamapps"))
        .unwrap()
        .unwrap();
    assert_eq!(game.title, "Dota \"2\"");
    assert_eq!(game.id, "steam:570");
    assert_eq!(
        game.routes[0].install_path.as_deref(),
        Some(r"C:\Steam\steamapps\common\dota 2 beta")
    );
}

#[test]
fn manifests_of_folders_without_an_executable_are_not_installed() {
    use crate::localscan::tests::TempDir;
    let dir = TempDir::new("steam-dll");
    let manifest = |name: &str| {
        format!("\"appid\" \"7\"\n\"name\" \"T\"\n\"StateFlags\" \"4\"\n\"installdir\" \"{name}\"")
    };
    let steamapps = dir.dir("steamapps");
    dir.file("steamapps/common/dlls/engine.dll");
    assert!(parse_manifest(&manifest("dlls"), &steamapps)
        .unwrap()
        .is_none());
    dir.file("steamapps/common/deep/bin/win64/game.exe");
    assert!(parse_manifest(&manifest("deep"), &steamapps)
        .unwrap()
        .is_some());
}

#[test]
fn reads_library_folders() {
    let vdf = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\SteamLibrary\"\n\t}\n}";
    let paths: Vec<String> = LIBRARY_PATH
        .captures_iter(vdf)
        .map(|c| c[1].replace(r"\\", r"\"))
        .collect();
    assert_eq!(paths, [r"D:\SteamLibrary"]);
}
