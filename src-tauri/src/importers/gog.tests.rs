use super::*;

#[test]
fn reads_titles_from_json_or_plain_text() {
    assert_eq!(
        title_from_value(Some(r#"{"title":" Witcher "}"#.into())),
        "Witcher"
    );
    assert_eq!(title_from_value(Some(r#""Gwent""#.into())), "Gwent");
    assert_eq!(title_from_value(Some("Plain".into())), "Plain");
    assert_eq!(title_from_value(None), "");
}
