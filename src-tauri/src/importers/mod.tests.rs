use super::*;
use crate::localscan::tests::TempDir;

#[test]
fn dll_only_folders_have_nothing_launchable() {
    let dir = TempDir::new("launchable");
    dir.file("game/engine.dll");
    dir.file("game/data/pak0.pak");
    dir.file("game/bin/win64/plugin.dll");
    assert!(!has_launchable(&dir.path().join("game")));
    dir.file("game/_CommonRedist/vcredist/vcredist_x64.exe");
    dir.file("game/DirectX/setup.exe");
    dir.file("game/unins000.exe");
    assert!(!has_launchable(&dir.path().join("game")));
    assert!(!has_launchable(&dir.dir("empty")));
    dir.file("game/bin/win64/Game.exe");
    assert!(has_launchable(&dir.path().join("game")));
    assert!(has_launchable(&dir.path().join("gone")));
    dir.file("deep/a/b/c/d/e/f/g/h/Game.exe");
    assert!(has_launchable(&dir.path().join("deep")));
    dir.file("shallow/a/b/c/data.pak");
    assert!(!has_launchable(&dir.path().join("shallow")));
}
