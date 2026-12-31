use super::*;
use crate::types::now_ms;

fn entry(kind: Kind) -> UnknownGame {
    UnknownGame {
        id: "a".into(),
        title: "Foo".into(),
        exe: r"D:\Foo\foo.exe".into(),
        kind,
        running: true,
        started_at: now_ms(),
        seconds: 120,
    }
}

#[test]
fn unknown_and_store_programs_are_refused() {
    assert_eq!(addable(None).unwrap_err(), GONE);
    let refused = addable(Some(entry(Kind::Store))).unwrap_err();
    assert!(refused.contains("Scan your library"), "{refused}");
    assert_eq!(addable(Some(entry(Kind::Program))).unwrap().id, "a");
}

#[test]
fn dialog_text_has_no_line_breaks_or_hidden_characters() {
    assert_eq!(plain("Foo\nBar\u{202e}x"), "Foo Bar x");
    assert_eq!(plain("Plain Name"), "Plain Name");
}

#[test]
fn dialog_titles_are_collapsed_and_bounded_so_the_path_shows() {
    assert_eq!(dialog_title("  Foo \t\n  Bar  "), "Foo Bar");
    let long = format!("{}{}", "A".repeat(150), " ".repeat(5000));
    let shown = dialog_title(&long);
    assert_eq!(shown.chars().count(), DIALOG_TITLE_CHARS);
    assert!(shown.ends_with('…'));
    let wide = "界".repeat(300);
    assert_eq!(dialog_title(&wide).chars().count(), DIALOG_TITLE_CHARS);
    assert_eq!(dialog_title(&"x".repeat(100)), "x".repeat(100));
}
