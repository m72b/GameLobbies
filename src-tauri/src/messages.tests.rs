use super::*;

fn es(text: &str) -> String {
    translate_in(Language::Es, text)
}

#[test]
fn a_setting_is_a_language() {
    assert_eq!(resolve("es"), Language::Es);
    assert_eq!(resolve("fr"), Language::Fr);
    assert_eq!(resolve("ar"), Language::Ar);
    assert_eq!(resolve("en"), Language::En);
    assert_eq!(resolve("de"), Language::En);
    assert_eq!(resolve(""), Language::En);
    assert_eq!(from_tag("es-MX"), Some(Language::Es));
    assert_eq!(from_tag("ar_SA"), Some(Language::Ar));
    assert_eq!(from_tag("pt-BR"), None);
}

#[test]
fn english_is_the_template_with_its_values() {
    assert_eq!(
        tr_in(
            Language::En,
            "Open {1} so you can uninstall {2}?",
            &["Steam", "Doom"]
        ),
        "Open Steam so you can uninstall Doom?"
    );
    assert_eq!(tr_in(Language::En, "Cancel", &[]), "Cancel");
}

#[test]
fn a_template_is_translated_and_its_values_are_kept() {
    assert_eq!(
        tr_in(
            Language::Es,
            "Open {1} so you can uninstall {2}?",
            &["Steam", "Doom"]
        ),
        "¿Abrir Steam para que puedas desinstalar Doom?"
    );
    assert_eq!(tr_in(Language::Es, "Quit", &[]), "Salir");
}

#[test]
fn a_template_without_a_translation_stays_english() {
    assert_eq!(
        tr_in(Language::Fr, "No translation for {1} exists.", &["this"]),
        "No translation for this exists."
    );
    assert_eq!(tr_in(Language::Es, "", &[]), "");
}

#[test]
fn escaped_braces_are_single_braces_and_values_are_never_read_as_marks() {
    assert_eq!(
        tr_in(Language::En, "{{rom}} is {1}", &["{2}"]),
        "{rom} is {2}"
    );
    assert_eq!(
        tr_in(Language::En, "A {1} and {2}", &["{2}", "x"]),
        "A {2} and x"
    );
}

#[test]
fn arabic_values_are_isolated_so_they_keep_their_order() {
    let text = tr_in(
        Language::Ar,
        "Open {1} so you can uninstall {2}?",
        &["Steam", "Doom"],
    );
    assert!(text.contains("\u{2068}Steam\u{2069}") && text.contains("\u{2068}Doom\u{2069}"));
    // an empty value gets no marks
    assert_eq!(
        tr_in(Language::Ar, "{1} is running.", &[""])
            .matches('\u{2068}')
            .count(),
        0
    );
}

#[test]
fn a_finished_text_is_matched_as_a_whole() {
    assert_eq!(es("Quit"), "Salir");
    assert_eq!(es("Cancelled."), "Cancelado.");
    assert_eq!(
        es("Could not reach IGDB: timed out"),
        "No se pudo conectar con IGDB: timed out"
    );
    assert_eq!(
        es("Nobody translated this text."),
        "Nobody translated this text."
    );
}

#[test]
fn joined_messages_are_translated_piece_by_piece() {
    assert_eq!(es("Cancelled.\nCancelled."), "Cancelado.\nCancelado.");
    assert_eq!(
        es("Cancelled. Something else."),
        "Cancelado. Something else."
    );
    assert_eq!(es("Something else.\nMore."), "Something else.\nMore.");
}

#[test]
fn values_with_odd_characters_stay_as_they_are() {
    let value = "C:\\Games\\(x86)\\a.b*+?[^]$|{1}{2}";
    assert_eq!(
        es(&format!("Could not reach IGDB: {value}")),
        format!("No se pudo conectar con IGDB: {value}")
    );
    assert_eq!(
        es("Could not reach IGDB: لعبة {x}\nline"),
        "No se pudo conectar con IGDB: لعبة {x}\nline"
    );
}

#[test]
fn hostile_and_very_long_text_is_returned_as_it_is() {
    let long = "a".repeat(MAX_TEXT + 1);
    assert_eq!(es(&long), long);
    let tricky = format!("{}{}x", "{1}".repeat(2000), " ".repeat(3000));
    assert_eq!(es(&tricky), tricky);
    let sentences = "A. ".repeat(2000);
    assert_eq!(es(&sentences), sentences);
    assert_eq!(es(""), "");
}

#[test]
fn every_table_reads_and_has_the_same_messages() {
    let es = table(Language::Es).unwrap();
    for language in [Language::Fr, Language::Ar] {
        let other = table(language).unwrap();
        assert_eq!(other.all.len(), es.all.len());
        assert!(es.all.keys().all(|key| other.all.contains_key(key)));
    }
    assert!(es.all.len() > 1000);
}

#[test]
fn no_translation_drops_or_adds_a_value() {
    let marks = |text: &str| {
        let mut found: Vec<String> = Vec::new();
        let mut rest = text;
        while let Some(start) = rest.find('{') {
            match rest[start..].find('}') {
                Some(close)
                    if rest[start + 1..start + close]
                        .bytes()
                        .all(|b| b.is_ascii_digit())
                        && close > 1 =>
                {
                    found.push(rest[start..=start + close].to_string());
                    rest = &rest[start + close + 1..];
                }
                _ => rest = &rest[start + 1..],
            }
        }
        found.sort();
        found
    };
    for language in [Language::Es, Language::Fr, Language::Ar] {
        for (key, value) in &table(language).unwrap().all {
            // the plural ending of a count is left out where the other language has no use for it
            if key.contains("game{3} removed") {
                continue;
            }
            assert_eq!(marks(key), marks(value), "{language:?}: {key}");
        }
    }
}
