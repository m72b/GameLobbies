use super::cover_file;
use std::collections::BTreeSet;
use std::path::Path;

fn handler_commands() -> Vec<String> {
    let source = include_str!("lib.rs");
    let start = source.find("generate_handler![").unwrap() + "generate_handler![".len();
    let end = start + source[start..].find(']').unwrap();
    source[start..end]
        .split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(|entry| entry.rsplit("::").next().unwrap().to_string())
        .collect()
}

fn capabilities() -> Vec<(String, serde_json::Value)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities");
    let mut found = Vec::new();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        let value = serde_json::from_str(&text)
            .unwrap_or_else(|e| panic!("{} is not JSON: {e}", path.display()));
        found.push((path.display().to_string(), value));
    }
    assert!(!found.is_empty());
    found
}

#[test]
fn every_registered_command_is_in_the_app_manifest() {
    let handler = handler_commands();
    let listed: Vec<String> = super::command_list::COMMANDS
        .iter()
        .map(|c| c.to_string())
        .collect();
    assert!(handler.len() > 100, "the handler list was not parsed");
    let unique: BTreeSet<&String> = handler.iter().collect();
    assert_eq!(unique.len(), handler.len(), "a command is registered twice");
    assert_eq!(
        handler.iter().collect::<BTreeSet<_>>(),
        listed.iter().collect::<BTreeSet<_>>(),
        "command_list.rs and generate_handler! differ"
    );
}

#[test]
fn capabilities_cover_only_the_main_window() {
    let mut granted = BTreeSet::new();
    for (path, capability) in capabilities() {
        let object = capability.as_object().unwrap();
        assert!(!object.contains_key("remote"), "{path} allows remote URLs");
        assert!(!object.contains_key("webviews"), "{path} names webviews");
        assert!(
            !object.contains_key("platforms") || object["platforms"].is_array(),
            "{path}"
        );
        let windows = object["windows"].as_array().unwrap();
        assert!(!windows.is_empty(), "{path}");
        for window in windows {
            assert_eq!(window, "main", "{path} grants a window other than main");
        }
        for permission in object["permissions"].as_array().unwrap() {
            let id = permission
                .as_str()
                .unwrap_or_else(|| panic!("{path}: scoped permissions are not used"));
            assert!(!id.contains('*'), "{path}: {id}");
            if let Some(command) = id.strip_prefix("allow-") {
                assert!(granted.insert(command.replace('-', "_")), "{id} twice");
            } else {
                assert!(
                    [
                        "core:event:allow-listen",
                        "core:event:allow-unlisten",
                        "core:window:allow-start-dragging",
                        "core:window:allow-internal-toggle-maximize",
                    ]
                    .contains(&id),
                    "{path}: unexpected permission {id}"
                );
            }
        }
    }
    let listed: BTreeSet<String> = super::command_list::COMMANDS
        .iter()
        .map(|c| c.to_string())
        .collect();
    assert_eq!(granted, listed, "capabilities and command_list.rs differ");
}

fn rust_sources(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn no_ipc_channels_are_used() {
    let needle = ["ipc", "::", "Channel"].concat();
    let mut files = Vec::new();
    rust_sources(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut files,
    );
    assert!(files.len() > 20);
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(!text.contains(&needle), "{} uses {needle}", file.display());
    }
}

#[test]
fn the_build_script_uses_the_shared_command_list() {
    let build = include_str!("../build.rs");
    assert!(build.contains(r#"include!("command_list.rs")"#));
    assert!(build.contains(".commands(COMMANDS)"));
    assert!(build.contains("cargo:rerun-if-changed=command_list.rs"));
}

#[test]
fn commands_and_local_protocols_are_for_the_main_window_only() {
    let source = include_str!("lib.rs");
    assert!(source.contains(".invoke_handler(main_window_only(tauri::generate_handler!["));
    let cover = &source[source.find("fn cover_protocol").unwrap()..];
    let guard = cover.find("is_main_label(ctx.webview_label())").unwrap();
    assert!(guard < cover.find("try_state").unwrap());
    let shots = include_str!("screenshots.rs");
    let protocol = &shots[shots.find("pub fn protocol").unwrap()..];
    let guard = protocol.find("is_main_label(ctx.webview_label())").unwrap();
    assert!(guard < protocol.find("try_state").unwrap());
    assert!(guard < protocol.find("std::fs::read").unwrap());
}

#[test]
fn cover_requests_resolve_to_a_bare_name_in_the_covers_folder() {
    let dir = Path::new("covers");
    let file = |uri: &str| cover_file(dir, &uri.parse().unwrap());
    let name = "cache-0123456789abcdef-0123456789ab.png";
    let expected = Some(dir.join(name));
    assert_eq!(
        file(&format!("http://lobby-cover.localhost/{name}")),
        expected
    );
    assert_eq!(
        file(&format!("http://lobby-cover.localhost/{name}?v=abc123")),
        expected
    );
    assert_eq!(
        file(&format!(
            "http://lobby-cover.localhost/{name}?v=1&x=../../a"
        )),
        expected
    );
    assert_eq!(
        file(&format!("lobby-cover://localhost/{name}?v=2")),
        Some(dir.join(name))
    );
    assert_eq!(
        file("http://lobby-cover.localhost/..%2F..%2Flibrary.sqlite"),
        Some(dir.join("library.sqlite"))
    );
    assert_eq!(
        file("http://lobby-cover.localhost/a/b/c.png"),
        Some(dir.join("c.png"))
    );
    assert_eq!(file("http://lobby-cover.localhost/.."), None);
    assert_eq!(file("http://lobby-cover.localhost/"), None);
}

#[test]
fn single_instance_is_registered_first_and_before_the_library_is_opened() {
    let source = include_str!("lib.rs");
    let run = &source[source.find("pub fn run()").unwrap()..];
    let at = |needle: &str| run.find(needle).unwrap_or_else(|| panic!("{needle}"));
    assert!(at("with_single_instance(tauri::Builder::default())") < at(".plugin("));
    assert!(at(".plugin(") < at(".setup("));
    assert!(at(".setup(") < at("applog::init("));
    assert!(at("applog::init(") < at("Db::open_checked("));
    assert!(!run[..at(".setup(")].contains("open_checked"));
    let helper = &source
        [source.find("fn with_single_instance").unwrap()..source.find("pub fn run()").unwrap()];
    assert!(helper.contains("tauri_plugin_single_instance::init"));
    assert!(helper.contains("windows::focus_main"));
}
