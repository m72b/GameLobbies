use super::*;
use crate::wikimedia::parse::parse_entities;

fn fixture() -> HashMap<String, Entity> {
    parse_entities(include_str!("testdata/entities.json")).unwrap()
}

#[test]
fn titles_normalize_their_variants() {
    let n = norm_title;
    assert_eq!(n("Star Wars: Battlefront II"), n("Star Wars Battlefront 2"));
    assert_eq!(n("Papers, Please"), n("papers please"));
    assert_eq!(n("Half-Life 2"), n("Half Life 2"));
    assert_eq!(
        n("Kingdom Hearts HD 1.5 + 2.5 ReMIX"),
        n("Kingdom Hearts HD 1.5+2.5 Remix")
    );
    assert_eq!(n("Fallout 3: Game of the Year Edition"), n("Fallout 3"));
    assert_eq!(n("The Witcher 3"), n("Witcher 3"));
    assert_eq!(n("Ratchet & Clank"), n("Ratchet and Clank"));
    assert_eq!(n("DOOM™"), n("Doom"));
    assert_ne!(n("Doom II"), n("Doom"));
    assert_ne!(n("Mega Man X"), n("Mega Man 10"));
    assert_eq!(n("The"), "the");
}

#[test]
fn one_id_hit_matches_and_editions_stand_for_their_game() {
    let e = fixture();
    assert_eq!(
        pick_by_ids(&["Q193581".into()], &e),
        Decision::Match("Q193581".into())
    );
    assert_eq!(
        pick_by_ids(&["Q108022844".into(), "Q221164".into()], &e),
        Decision::Match("Q221164".into())
    );
    assert_eq!(
        pick_by_ids(&["Q108022844".into()], &e),
        Decision::Match("Q221164".into())
    );
    assert_eq!(
        pick_by_ids(&["Q189784".into(), "Q20711315".into()], &e),
        Decision::Ambiguous(vec!["Q189784".into(), "Q20711315".into()])
    );
    assert_eq!(
        pick_by_ids(&["Q1241843".into(), "Q193581".into()], &e),
        Decision::Match("Q193581".into())
    );
    assert_eq!(pick_by_ids(&["Q1241843".into()], &e), Decision::None);
    assert_eq!(pick_by_ids(&[], &e), Decision::None);
}

#[test]
fn titles_match_only_exact_game_labels_and_ties_need_facts() {
    let e = fixture();
    let doom = ["Q189784".to_string(), "Q20711315".into(), "Q1241843".into()];
    assert_eq!(
        pick_by_title("DOOM", &doom, &e, Some("Q1406"), None),
        Decision::Ambiguous(vec!["Q189784".into(), "Q20711315".into()])
    );
    assert_eq!(
        pick_by_title("Doom", &doom, &e, Some("Q1406"), Some(2016)),
        Decision::Match("Q20711315".into())
    );
    assert_eq!(
        pick_by_title("Doom", &doom, &e, Some("Q170434"), None),
        Decision::Match("Q189784".into())
    );
    assert_eq!(
        pick_by_title("Doom 1993", &doom, &e, None, None),
        Decision::Match("Q189784".into())
    );
    assert_eq!(
        pick_by_title("Doom Eternal", &doom, &e, None, None),
        Decision::None
    );
    assert_eq!(
        pick_by_title("Papers, Please", &["Q14565978".into()], &e, None, None),
        Decision::Match("Q14565978".into())
    );
    assert_eq!(
        pick_by_title(
            "Fallout 3 Game of the Year Edition",
            &["Q108022844".into(), "Q221164".into()],
            &e,
            None,
            None
        ),
        Decision::Match("Q221164".into())
    );
    assert_eq!(platform_item("pc"), Some("Q1406"));
    assert_eq!(platform_item("unknown"), None);
}
