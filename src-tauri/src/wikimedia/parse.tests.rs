use super::*;
use serde_json::json;

const ENTITIES: &str = include_str!("testdata/entities.json");
const LABELS: &str = include_str!("testdata/labels.json");
const SEARCH: &str = include_str!("testdata/search_doom.json");
const SPARQL: &str = include_str!("testdata/sparql.json");
const EXTRACTS: &str = include_str!("testdata/extracts.json");

#[test]
fn entities_parse_with_best_ranks_and_clean_values() {
    let entities = parse_entities(ENTITIES).unwrap();
    let hl2 = &entities["Q193581"];
    assert_eq!(hl2.label.as_deref(), Some("Half-Life 2"));
    assert_eq!(hl2.enwiki.as_deref(), Some("Half-Life 2"));
    assert_eq!(hl2.classes, vec!["Q7889"]);
    assert_eq!(hl2.steam, vec!["220"]);
    assert_eq!(hl2.igdb, vec!["half-life-2"]);
    assert_eq!(hl2.developers, vec!["Q193559"]);
    assert_eq!(hl2.logos, vec!["Half-Life 2 text logo.svg"]);
    assert_eq!(hl2.release.as_ref().unwrap().text(), "2004-11-16");
    assert!(!hl2.platforms.contains(&"Q999999999".to_string()));
    assert!(!hl2.genres.iter().any(|g| g.contains("evil")));
    let doom = &entities["Q189784"];
    assert_eq!(doom.label.as_deref(), Some("Doom"));
    assert_eq!(doom.release.as_ref().unwrap().text(), "1993-12-10");
    assert_eq!(doom.gog, vec!["game/the_ultimate_doom", "game/doom_1993"]);
    let goty = &entities["Q108022844"];
    assert_eq!(goty.classes, vec!["Q60997816"]);
    assert_eq!(goty.edition_of, vec!["Q221164"]);
    assert!(!entities.contains_key("Q4"));
}

#[test]
fn release_dates_prefer_precise_and_early_claims() {
    let claims = |dates: &[(&str, u64, &str)]| {
        json!({ "P577": dates.iter().map(|(t, p, rank)| json!({
            "rank": rank,
            "mainsnak": {"snaktype": "value", "datavalue": {"value": {"time": t, "precision": p}}}
        })).collect::<Vec<_>>() })
    };
    let totk = claims(&[
        ("+2022-00-00T00:00:00Z", 9, "normal"),
        ("+2023-00-00T00:00:00Z", 9, "normal"),
        ("+2023-05-12T00:00:00Z", 11, "normal"),
    ]);
    assert_eq!(best_release(&totk).unwrap().text(), "2023-05-12");
    let cairn = claims(&[
        ("+2026-01-29T00:00:00Z", 11, "normal"),
        ("+2026-01-01T00:00:00Z", 11, "normal"),
        ("+2027-00-00T00:00:00Z", 9, "normal"),
    ]);
    assert_eq!(best_release(&cairn).unwrap().text(), "2026-01-01");
    let ranked = claims(&[
        ("+2001-03-04T00:00:00Z", 11, "normal"),
        ("+2003-05-06T00:00:00Z", 11, "preferred"),
        ("+1999-01-01T00:00:00Z", 11, "deprecated"),
    ]);
    assert_eq!(best_release(&ranked).unwrap().text(), "2003-05-06");
    assert_eq!(
        best_release(&claims(&[("+1985-00-00T00:00:00Z", 9, "normal")]))
            .unwrap()
            .text(),
        "1985"
    );
    assert_eq!(
        best_release(&claims(&[("+2003-11-00T00:00:00Z", 10, "normal")]))
            .unwrap()
            .text(),
        "2003-11"
    );
    for (t, p) in [
        ("+1200-01-01T00:00:00Z", 11),
        ("+1990-00-00T00:00:00Z", 8),
        ("+2020-13-01T00:00:00Z", 11),
        ("-2020-01-01T00:00:00Z", 11),
        ("2020-01-01", 11),
    ] {
        assert_eq!(parse_time(t, p), None, "{t}");
    }
}

#[test]
fn labels_search_and_sparql_parse() {
    let labels = parse_labels(LABELS).unwrap();
    assert_eq!(labels["Q193559"], "Valve Corporation");
    assert_eq!(labels["Q19610114"], "Nintendo Switch");
    assert!(!labels.contains_key("Q0"));
    let hits = parse_search(SEARCH).unwrap();
    assert_eq!(hits[0].qid, "Q189784");
    assert_eq!(hits[0].description.as_deref(), Some("1993 video game"));
    assert!(hits.iter().all(|h| valid_qid(&h.qid)));
    let rows = parse_sparql(SPARQL).unwrap();
    assert!(rows.contains(&(IdKind::Steam, "220".into(), "Q193581".into())));
    assert_eq!(
        rows.iter()
            .filter(|(k, id, _)| *k == IdKind::Steam && id == "22370")
            .count(),
        2
    );
    assert!(rows.contains(&(IdKind::Igdb, "doom".into(), "Q189784".into())));
    assert!(!rows.iter().any(|(_, id, _)| id.contains(' ')));
    assert!(parse_sparql("<html>").is_err());
    assert!(matches!(
        parse_entities(r#"{"error":{"code":"maxlag","info":"x"}}"#),
        Err(WikiError::Api(code)) if code == "maxlag"
    ));
}

#[test]
fn sparql_queries_take_only_valid_ids() {
    let q = sparql_query(
        &["220".into(), "22\" } DROP".into(), "0".into()],
        &["half-life-2".into(), "x\"y".into(), "a b".into()],
    )
    .unwrap();
    assert_eq!(
        q,
        "SELECT ?i ?steam ?igdb WHERE { { VALUES ?steam { \"220\" } ?i wdt:P1733 ?steam . } UNION { VALUES ?igdb { \"half-life-2\" } ?i wdt:P5794 ?igdb . } } LIMIT 2000"
    );
    assert_eq!(sparql_query(&["abc".into()], &[]), None);
}

#[test]
fn extracts_follow_redirects_and_keep_the_first_paragraph() {
    let extracts = parse_extracts(EXTRACTS).unwrap();
    let doom = &extracts["Doom (1993 video game)"];
    assert_eq!(doom.title, "Doom (1993 video game)");
    assert!(doom.text.starts_with("Doom is a 1993 first-person shooter"));
    assert!(!doom.text.contains('\n'));
    assert_eq!(extracts["Half-life 2"].title, "Half-Life 2");
    assert_eq!(extracts["HL2"].title, "Half-Life 2");
    assert!(!extracts.contains_key("Doom"));
    assert!(!extracts.contains_key("No such game"));
    assert_eq!(first_paragraph("\n\nShort.\nMore"), None);
    let long = format!("{} End.", "A sentence here. ".repeat(200));
    let cut = first_paragraph(&long).unwrap();
    assert!(cut.len() <= MAX_EXTRACT_BYTES && cut.ends_with('.'));
    assert_eq!(
        article_url("Doom (1993 video game)"),
        "https://en.wikipedia.org/wiki/Doom_(1993_video_game)"
    );
    assert_eq!(
        article_url("Papers, Please?"),
        "https://en.wikipedia.org/wiki/Papers,_Please%3F"
    );
    assert_eq!(
        item_url("Q42").as_deref(),
        Some("https://www.wikidata.org/wiki/Q42")
    );
    assert_eq!(item_url("Q42/../x"), None);
}

#[test]
fn ids_are_strict() {
    assert!(valid_qid("Q7889") && !valid_qid("Q0") && !valid_qid("q7889") && !valid_qid("Q1 "));
    assert!(valid_steam_id("1778820") && !valid_steam_id("01") && !valid_steam_id("1e3"));
    assert!(valid_slug("game/papers_please") && valid_slug("cairn--3"));
    assert!(!valid_slug("a b") && !valid_slug("../x") && !valid_slug("A") && !valid_slug(""));
}
