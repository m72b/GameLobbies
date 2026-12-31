use super::*;

#[test]
fn add_game_accepts_only_store_links() {
    let game = custom_link_game("  Dota 2 ", " steam://run/570 ").unwrap();
    assert_eq!(game.title, "Dota 2");
    assert_eq!(game.routes[0].launch_target, "steam://run/570");
    assert!(game.routes[0].launch_args.is_none());
    for bad in [
        r"C:\Windows\System32\calc.exe",
        r"C:\Games\game.lnk",
        r"\\server\share\game.exe",
        "file:///C:/Windows/System32/calc.exe",
        "https://evil.example/x.exe",
        r"shell:AppsFolder\Evil!App",
        "steam://run/570//-console +exec evil",
        "steam://run/570/-novid",
        "steam://uninstall/570",
        r"xbox:x\..\..\Windows\System32\calc.exe",
        r"xbox:\..\x.exe",
        "uplay:launch/1",
        "steam:run/1",
        "",
    ] {
        assert!(custom_link_game("Game", bad).is_err(), "{bad}");
    }
    assert!(custom_link_game(" ", "steam://run/570").is_err());
}
