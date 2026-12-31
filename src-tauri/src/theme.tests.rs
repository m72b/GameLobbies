use super::*;
use serde_json::json;

#[test]
fn json_themes_merge_over_defaults_and_drop_unsafe_values() {
    let theme = theme_from_value(
        json!({ "name": "Remote", "accent": "#abcdef", "bg": "red", "font": "Bad;font" }),
    )
    .unwrap();
    assert_eq!(theme.name, "Remote");
    assert_eq!(theme.accent, "#abcdef");
    assert_eq!(theme.bg, ThemeTokens::default().bg);
    assert_eq!(theme.font, ThemeTokens::default().font);
    assert!(theme_from_value(json!({ "script": "x" })).is_err());
    assert!(theme_from_value(json!({ "hover": "spin" })).is_err());
}

#[test]
fn css_themes_read_root_tokens() {
    let css = include_str!("../../themes/example.css");
    let theme = parse_theme("/example.css", css).unwrap();
    assert_eq!(theme.surface2, "#23352a");
    assert_eq!(theme.hover, "glow");
    assert_eq!(theme.radius, "12px");
    let json = include_str!("../../themes/example.json");
    assert_eq!(
        parse_theme("/example.json", json).unwrap().name,
        "Forest Night"
    );
    assert!(parse_theme("/x.css", "body{}").is_err());
}

#[tokio::test]
async fn refuses_non_https_urls() {
    let err = load_remote("http://themes.example/theme.json")
        .await
        .unwrap_err();
    assert!(err.to_string().contains("HTTPS"));
    assert!(load_remote("https://user:pw@themes.example/t.json")
        .await
        .is_err());
}
