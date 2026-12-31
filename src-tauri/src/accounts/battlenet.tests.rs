use super::*;

#[test]
fn games_get_a_known_code_or_no_link() {
    let accounts = parse_games_and_subs(
        br#"{"gameAccounts":[
                {"titleId":5730135,"localizedGameName":"World of Warcraft","gameAccountStatus":"Good"},
                {"localizedGameName":"DIABLO III"},
                {"localizedGameName":"Overwatch 2"},
                {"localizedGameName":"Some New Game!"},
                {"localizedGameName":"   "},
                {"localizedGameName":42},
                {"titleId":1}
            ]}"#,
    )
    .unwrap();
    let classic =
        parse_classic(br#"{"classicGames":[{"localizedGameName":"Warcraft III: Reforged"}]}"#)
            .unwrap();
    let out = outcome(&accounts, Some(&classic));
    assert!(out.complete);
    let by_id: HashMap<&str, &OwnedGame> =
        out.games.iter().map(|g| (g.store_id.as_str(), g)).collect();
    assert_eq!(by_id["WoW"].launch.as_deref(), Some("battlenet://WoW"));
    assert_eq!(by_id["Pro"].title, "Overwatch 2");
    assert!(by_id.contains_key("W3"));
    let new = by_id["title-some-new-game"];
    assert_eq!(
        new.launch.as_deref(),
        Some("owned-only:battlenet:title-some-new-game")
    );
    assert_eq!(out.games.len(), 5, "{:?}", by_id.keys());
    for game in &out.games {
        let link = game.launch.as_deref().unwrap();
        if link.starts_with("battlenet://") {
            assert_eq!(crate::launch::validate_launch_uri(link).unwrap(), link);
            assert!(crate::validation::renderer_link_ok(link), "{link}");
        } else {
            assert!(crate::launch::is_owned_only(link));
            assert!(crate::launch::validate_launch_uri(link).is_err());
        }
    }
    assert!(!outcome(&accounts, None).complete);
}

#[test]
fn the_battletag_is_shown_when_present_and_plain() {
    assert_eq!(
        parse_battletag(br#"{"battleTag":"Hero#1234","gameAccounts":[]}"#),
        Some("Hero#1234".into())
    );
    assert_eq!(parse_battletag(br#"{"gameAccounts":[]}"#), None);
    assert_eq!(parse_battletag(br#"{"battleTag":"<script>"}"#), None);
    assert_eq!(parse_battletag(b"nope"), None);
}

#[test]
fn hostile_or_signed_out_answers_are_errors() {
    assert_eq!(
        parse_games_and_subs(br#"{"error":"unauthorized"}"#),
        Err(FetchError::Rejected)
    );
    assert!(matches!(
        parse_games_and_subs(b"<html>login</html>"),
        Err(FetchError::Invalid(_))
    ));
    assert!(parse_classic(b"{}").unwrap().is_empty());
    let page = |u: &str| signed_in_page(&Url::parse(u).unwrap());
    assert!(page("https://account.battle.net/overview"));
    assert!(!page("https://account.battle.net/login/en/"));
    assert!(!page("https://eu.battle.net/overview"));
    for (_, code) in CODES {
        let link = format!("battlenet://{code}");
        assert!(crate::validation::renderer_link_ok(&link), "{link}");
    }
}
