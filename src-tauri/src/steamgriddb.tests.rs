use super::*;
use crate::types::GameRoute;

fn game(title: &str, routes: Vec<GameRoute>) -> Game {
    Game {
        id: "g".into(),
        title: title.into(),
        store: "GOG".into(),
        routes,
        ..Default::default()
    }
}

fn route(source: &str, app_id: Option<&str>) -> GameRoute {
    GameRoute {
        source_id: source.into(),
        store: "Steam".into(),
        app_id: app_id.map(str::to_owned),
        launch_target: "x".into(),
        ..Default::default()
    }
}

#[test]
fn picker_pages_are_small_bounded_numbers() {
    assert_eq!(validate_page(None).unwrap(), 0);
    assert_eq!(validate_page(Some(0)).unwrap(), 0);
    assert_eq!(validate_page(Some(MAX_PAGE)).unwrap(), MAX_PAGE);
    assert!(validate_page(Some(MAX_PAGE + 1)).is_err());
    assert!(validate_page(Some(u32::MAX)).is_err());
}

#[test]
fn page_queries_carry_limit_and_page_with_the_filters() {
    let p = prefs(&["alternate"], false, false, false);
    assert_eq!(
        Client::page_url(None, 7, &p, 2).as_str(),
        "https://www.steamgriddb.com/api/v2/grids/game/7?dimensions=600x900%2C342x482%2C660x930&styles=alternate&types=static&nsfw=false&humor=false&limit=50&page=2"
    );
    assert_eq!(
        Client::page_url(Some(ArtKind::Hero), 7, &p, 0).as_str(),
        "https://www.steamgriddb.com/api/v2/heroes/game/7?types=static&nsfw=false&humor=false&limit=50&page=0"
    );
    assert_eq!(
        Client::page_url(Some(ArtKind::Logo), 7, &prefs(&[], true, true, true), 1).as_str(),
        "https://www.steamgriddb.com/api/v2/logos/game/7?types=static%2Canimated&nsfw=any&humor=any&limit=50&page=1"
    );
}

fn grid_json(i: u32) -> String {
    format!(
        r#"{{"id":{i},"width":600,"height":900,"url":"https://cdn2.steamgriddb.com/g/{i}.png","thumb":"https://cdn2.steamgriddb.com/t/{i}.png"}}"#
    )
}

#[test]
fn pages_report_whether_more_results_exist() {
    let full: Vec<String> = (0..50).map(grid_json).collect();
    let body = format!(
        r#"{{"success":true,"page":0,"total":120,"limit":50,"data":[{}]}}"#,
        full.join(",")
    );
    let page = parse_page(&body, &GridPrefs::default(), 0).unwrap();
    assert_eq!((page.covers.len(), page.page, page.has_more), (50, 0, true));
    let body = format!(
        r#"{{"success":true,"page":2,"total":120,"limit":50,"data":[{}]}}"#,
        full[..20].join(",")
    );
    assert!(
        !parse_page(&body, &GridPrefs::default(), 2)
            .unwrap()
            .has_more
    );
    let body = format!(
        r#"{{"success":true,"page":1,"total":100,"limit":50,"data":[{}]}}"#,
        full.join(",")
    );
    assert!(
        !parse_page(&body, &GridPrefs::default(), 1)
            .unwrap()
            .has_more
    );
    let body = format!(r#"{{"success":true,"data":[{}]}}"#, full.join(","));
    assert!(
        parse_page(&body, &GridPrefs::default(), 0)
            .unwrap()
            .has_more
    );
    let body = format!(r#"{{"success":true,"data":[{}]}}"#, full[..3].join(","));
    assert!(
        !parse_page(&body, &GridPrefs::default(), 0)
            .unwrap()
            .has_more
    );
    let empty = parse_page(
        r#"{"success":true,"page":3,"total":150,"limit":50,"data":[]}"#,
        &GridPrefs::default(),
        3,
    )
    .unwrap();
    assert_eq!(
        (empty.covers.len(), empty.page, empty.has_more),
        (0, 3, false)
    );
    let nsfw: Vec<String> = (0..50)
        .map(|i| format!(r#"{{"id":{i},"nsfw":true,"width":600,"height":900,"url":"https://cdn2.steamgriddb.com/g/{i}.png","thumb":"https://cdn2.steamgriddb.com/t/{i}.png"}}"#))
        .collect();
    let body = format!(
        r#"{{"success":true,"page":0,"total":80,"limit":50,"data":[{}]}}"#,
        nsfw.join(",")
    );
    let page = parse_page(&body, &GridPrefs::default(), 0).unwrap();
    assert_eq!((page.covers.len(), page.has_more), (0, true));
    let body = format!(
        r#"{{"success":true,"page":{MAX_PAGE},"total":100000,"limit":50,"data":[{}]}}"#,
        full.join(",")
    );
    assert!(
        !parse_page(&body, &GridPrefs::default(), MAX_PAGE)
            .unwrap()
            .has_more
    );
    assert!(parse_page("<html>", &GridPrefs::default(), 0).is_err());
    assert!(parse_page(r#"{"success":true,"data":{}}"#, &GridPrefs::default(), 0).is_err());
}

#[test]
fn cover_urls_are_limited_to_steamgriddb_https() {
    let ok = "https://cdn2.steamgriddb.com/grid/abc.png";
    assert_eq!(validate_cover_url(ok).unwrap(), ok);
    assert!(validate_cover_url("https://steamgriddb.com/x.png").is_ok());
    assert!(validate_cover_url("https://CDN2.SteamGridDB.com/x.png").is_ok());
    for bad in [
        "http://cdn2.steamgriddb.com/x.png",
        "https://cdn2.steamgriddb.com:8443/x.png",
        "https://user:pw@cdn2.steamgriddb.com/x.png",
        "https://user@cdn2.steamgriddb.com/x.png",
        "https://evilsteamgriddb.com/x.png",
        "https://steamgriddb.com.evil.example/x.png",
        "https://evil.example/#.steamgriddb.com",
        "https://evil.example/?u=cdn2.steamgriddb.com",
        "javascript:alert(1)",
        "data:image/png;base64,AAAA",
        "lobby-cover://x.png",
        "cdn2.steamgriddb.com/x.png",
        "",
    ] {
        assert!(validate_cover_url(bad).is_err(), "{bad} should be rejected");
    }
    let long = format!("https://cdn2.steamgriddb.com/{}", "a".repeat(2100));
    assert!(validate_cover_url(&long).is_err());
}

#[test]
fn lookup_prefers_the_steam_route() {
    let g = game(
        "Portal",
        vec![route("gog-galaxy", None), route("steam", Some("400"))],
    );
    assert_eq!(lookup_for(&g), Some(Lookup::Steam("400".into())));
    let g = game(
        "Portal™ 2",
        vec![
            route("steam", Some("")),
            route("steam", Some("12/../x")),
            route("epic", Some("123")),
        ],
    );
    assert_eq!(lookup_for(&g), Some(Lookup::Title("Portal 2".into())));
    assert_eq!(lookup_for(&game(" ® ", vec![])), None);
}

#[test]
fn titles_are_url_encoded_as_one_path_segment() {
    let url = Client::endpoint(&["search", "autocomplete", "AC/DC: Rock & Roll? #1 100%"]);
    assert_eq!(
        url.as_str(),
        "https://www.steamgriddb.com/api/v2/search/autocomplete/AC%2FDC:%20Rock%20&%20Roll%3F%20%231%20100%25"
    );
    assert_eq!(url.host_str(), Some("www.steamgriddb.com"));
}

#[test]
fn parses_search_results_and_picks_the_best_match() {
    let body = r#"{"success":true,"data":[
            {"id":1,"name":"Hades II","types":["steam"],"verified":true},
            {"id":2,"name":"HADES","types":[],"verified":false},
            {"id":3,"name":"Hades","types":["steam"],"verified":true},
            {"oops":true}
        ]}"#;
    let results = parse_search(body).unwrap();
    assert_eq!(results.len(), 3);
    assert_eq!(best_match("Hades", &results).unwrap().id, 3);
    assert_eq!(best_match("hades!", &results).unwrap().id, 3);
    assert_eq!(best_match("Something else", &results).unwrap().id, 1);
    assert_eq!(best_match("Hades", &[]), None);
    assert!(parse_search(r#"{"success":true,"data":[]}"#)
        .unwrap()
        .is_empty());
}

#[test]
fn parses_a_steam_game_lookup() {
    let body = r#"{"success":true,"data":{"id":5249,"name":"Portal","release_date":1192060800,"types":["steam"],"verified":true}}"#;
    assert_eq!(parse_game(body).unwrap().id, 5249);
}

#[test]
fn parses_grids_and_filters_unsafe_entries() {
    let body = r#"{"success":true,"data":[
            {"id":10,"score":5,"style":"alternate","width":600,"height":900,"nsfw":false,"humor":false,
             "mime":"image/png","language":"en","url":"https://cdn2.steamgriddb.com/grid/a.png",
             "thumb":"https://cdn2.steamgriddb.com/thumb/a.jpg","lock":false,"epilepsy":false,
             "upvotes":7,"downvotes":1,"author":{"name":"artist","steam64":"1","avatar":"x"}},
            {"id":11,"width":600,"height":900,"nsfw":true,
             "url":"https://cdn2.steamgriddb.com/grid/b.png","thumb":"https://cdn2.steamgriddb.com/thumb/b.png"},
            {"id":12,"width":600,"height":900,"epilepsy":true,
             "url":"https://cdn2.steamgriddb.com/grid/c.png","thumb":"https://cdn2.steamgriddb.com/thumb/c.png"},
            {"id":13,"width":600,"height":900,
             "url":"https://evil.example/grid/d.png","thumb":"https://cdn2.steamgriddb.com/thumb/d.png"},
            {"id":14,"width":342,"height":482,
             "url":"https://cdn2.steamgriddb.com/grid/e.png","thumb":"https://cdn2.steamgriddb.com/thumb/e.png"},
            {"id":15,"width":600,"height":900,"mime":"video/webm",
             "url":"https://cdn2.steamgriddb.com/grid/f.webm","thumb":"https://cdn2.steamgriddb.com/thumb/f.png"},
            {"id":16,"width":600,"height":900,
             "url":"https://cdn2.steamgriddb.com/grid/g.WEBM","thumb":"https://cdn2.steamgriddb.com/thumb/g.png"}
        ]}"#;
    let covers = parse_grids(body, &GridPrefs::default()).unwrap();
    assert_eq!(covers.iter().map(|c| c.id).collect::<Vec<_>>(), [10, 14]);
    let first = &covers[0];
    assert_eq!(first.url, "https://cdn2.steamgriddb.com/grid/a.png");
    assert_eq!(first.thumb, "https://cdn2.steamgriddb.com/thumb/a.jpg");
    assert_eq!((first.width, first.height), (600, 900));
    assert_eq!(first.style.as_deref(), Some("alternate"));
    assert_eq!((first.score, first.upvotes), (Some(5), Some(7)));
    assert_eq!(first.author.as_deref(), Some("artist"));
    let json = serde_json::to_value(first).unwrap();
    assert!(json.get("upvotes").is_some() && json.get("nsfw").is_none());

    let many: Vec<String> = (0..50)
        .map(|i| format!(r#"{{"id":{i},"width":600,"height":900,"url":"https://cdn2.steamgriddb.com/g/{i}.png","thumb":"https://cdn2.steamgriddb.com/t/{i}.png"}}"#))
        .collect();
    let body = format!(r#"{{"success":true,"data":[{}]}}"#, many.join(","));
    assert_eq!(
        parse_grids(&body, &GridPrefs::default()).unwrap().len(),
        MAX_CANDIDATES
    );
}

fn prefs(styles: &[&str], animated: bool, nsfw: bool, humor: bool) -> GridPrefs {
    GridPrefs::from_settings(&Settings {
        steam_grid_db_styles: styles.iter().map(|s| s.to_string()).collect(),
        steam_grid_db_animated: animated,
        steam_grid_db_nsfw: nsfw,
        steam_grid_db_humor: humor,
        ..Settings::default()
    })
}

#[test]
fn grid_query_follows_the_settings() {
    let defaults = GridPrefs::from_settings(&Settings::default());
    assert_eq!(defaults, GridPrefs::default());
    assert_eq!(
        defaults.query(),
        [
            ("dimensions", DIMENSIONS.to_string()),
            ("types", "static".into()),
            ("nsfw", "false".into()),
            ("humor", "false".into()),
        ]
    );
    let all = prefs(
        &["no_logo", "alternate", "bogus", "alternate"],
        true,
        true,
        true,
    );
    assert_eq!(all.styles, ["alternate", "no_logo"]);
    assert_eq!(
        all.query(),
        [
            ("dimensions", DIMENSIONS.to_string()),
            ("styles", "alternate,no_logo".into()),
            ("types", "static,animated".into()),
            ("nsfw", "any".into()),
            ("humor", "any".into()),
        ]
    );
    let url = Client::grids_url(42, &prefs(&["white_logo", "material"], false, false, true));
    assert_eq!(
        url.as_str(),
        "https://www.steamgriddb.com/api/v2/grids/game/42?dimensions=600x900%2C342x482%2C660x930&styles=white_logo%2Cmaterial&types=static&nsfw=false&humor=any"
    );
}

#[test]
fn grid_post_filter_respects_the_settings() {
    let grid = |id: u64, extra: &str| {
        format!(
            r#"{{"id":{id},"width":600,"height":900,{extra}"url":"https://cdn2.steamgriddb.com/g/{id}.png","thumb":"https://cdn2.steamgriddb.com/t/{id}.png"}}"#
        )
    };
    let body = format!(
        r#"{{"success":true,"data":[{},{},{},{},{},{}]}}"#,
        grid(1, r#""style":"alternate","#),
        grid(2, r#""nsfw":true,"style":"alternate","#),
        grid(3, r#""humor":true,"style":"material","#),
        grid(4, r#""epilepsy":true,"nsfw":false,"#),
        grid(5, r#""style":"blurred","#),
        grid(6, ""),
    );
    let ids = |p: &GridPrefs| {
        parse_grids(&body, p)
            .unwrap()
            .iter()
            .map(|c| c.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&GridPrefs::default()), [1, 5, 6]);
    assert_eq!(ids(&prefs(&[], true, true, false)), [1, 2, 5, 6]);
    assert_eq!(ids(&prefs(&[], false, false, true)), [1, 3, 5, 6]);
    assert_eq!(ids(&prefs(&[], true, true, true)), [1, 2, 3, 5, 6]);
    assert_eq!(
        ids(&prefs(&["alternate", "material"], false, true, true)),
        [1, 2, 3, 6]
    );
}

#[test]
fn art_requests_follow_the_settings_except_grid_styles() {
    let p = prefs(&["material"], true, false, true);
    assert_eq!(
        Client::art_url(ArtKind::Hero, 7, &p).as_str(),
        "https://www.steamgriddb.com/api/v2/heroes/game/7?types=static%2Canimated&nsfw=false&humor=any"
    );
    assert_eq!(
        Client::art_url(ArtKind::Logo, 7, &GridPrefs::default()).as_str(),
        "https://www.steamgriddb.com/api/v2/logos/game/7?types=static&nsfw=false&humor=false"
    );
    assert_ne!(
        p.art_cache_key(),
        prefs(&["material"], true, true, true).art_cache_key()
    );
    assert_eq!(
        p.art_cache_key(),
        prefs(&[], true, false, true).art_cache_key()
    );

    let body = r#"{"success":true,"data":[
            {"id":1,"style":"alternate","width":1920,"height":620,"url":"https://cdn2.steamgriddb.com/hero/a.png","thumb":"https://cdn2.steamgriddb.com/hero_thumb/a.jpg"},
            {"id":2,"width":1920,"height":620,"nsfw":true,"url":"https://cdn2.steamgriddb.com/hero/b.png","thumb":"https://cdn2.steamgriddb.com/hero_thumb/b.jpg"},
            {"id":3,"width":1920,"height":620,"mime":"video/webm","url":"https://cdn2.steamgriddb.com/hero/c.webm","thumb":"https://cdn2.steamgriddb.com/hero_thumb/c.jpg"},
            {"id":4,"width":1920,"height":620,"url":"https://evil.example/hero/d.png","thumb":"https://cdn2.steamgriddb.com/hero_thumb/d.jpg"},
            {"id":5,"style":"official","width":800,"height":300,"mime":"image/png","url":"https://cdn2.steamgriddb.com/logo/e.png","thumb":"https://cdn2.steamgriddb.com/logo_thumb/e.png"}
        ]}"#;
    assert_eq!(
        parse_art(body, &prefs(&["material"], false, false, false)).unwrap(),
        [
            "https://cdn2.steamgriddb.com/hero/a.png",
            "https://cdn2.steamgriddb.com/logo/e.png"
        ]
    );
    assert_eq!(
        parse_art(body, &prefs(&[], false, true, false))
            .unwrap()
            .len(),
        3
    );
    let many: Vec<String> = (0..20)
        .map(|i| format!(r#"{{"id":{i},"width":1,"height":1,"url":"https://cdn2.steamgriddb.com/h/{i}.png","thumb":"https://cdn2.steamgriddb.com/t/{i}.png"}}"#))
        .collect();
    let body = format!(r#"{{"success":true,"data":[{}]}}"#, many.join(","));
    assert_eq!(
        parse_art(&body, &GridPrefs::default()).unwrap().len(),
        MAX_ART_CANDIDATES
    );
}

#[test]
fn key_test_messages_are_friendly_and_never_contain_the_key() {
    let key = "0123456789abcdef0123456789abcdef";
    assert_eq!(
        key_test_result(Ok(()), key),
        KeyTest {
            ok: true,
            message: KEY_WORKS.into()
        }
    );
    let rejected = key_test_result(Err(ApiError::Unauthorized), key);
    assert!(!rejected.ok);
    assert_eq!(rejected.message, ApiError::Unauthorized.to_string());
    let net = key_test_result(Err(ApiError::Network("timed out".into())), key);
    assert!(!net.ok && net.message.starts_with("Could not reach SteamGridDB"));
    assert_eq!(
        key_test_result(Err(ApiError::NotFound), key).message,
        "SteamGridDB returned HTTP 404."
    );
    let echoed = key_test_result(Err(ApiError::Invalid(format!("bad token {key}"))), key);
    assert!(!echoed.ok && !echoed.message.contains(key));
}

#[test]
fn error_payloads_and_statuses_map_to_friendly_errors() {
    let e = parse_search(r#"{"success":false,"errors":["Game not found"]}"#).unwrap_err();
    assert_eq!(e, ApiError::Invalid("Game not found".into()));
    assert!(matches!(
        parse_grids("<html>", &GridPrefs::default()),
        Err(ApiError::Invalid(_))
    ));
    assert!(matches!(
        parse_grids(r#"{"success":true}"#, &GridPrefs::default()),
        Err(ApiError::Invalid(_))
    ));
    assert!(matches!(
        parse_game(r#"{"success":true,"data":[]}"#),
        Err(ApiError::Invalid(_))
    ));
    assert_eq!(status_error(200), None);
    assert_eq!(status_error(401), Some(ApiError::Unauthorized));
    assert_eq!(status_error(403), Some(ApiError::Forbidden));
    assert_eq!(status_error(404), Some(ApiError::NotFound));
    assert_eq!(status_error(429), Some(ApiError::RateLimited));
    assert_eq!(status_error(302), Some(ApiError::Http(302)));
    assert!(ApiError::Unauthorized
        .to_string()
        .contains("SteamGridDB rejected the API key"));
}

#[test]
fn only_games_without_any_cover_are_bulk_filled() {
    let mut g = game("A", vec![]);
    assert!(missing_cover(&g));
    g.cover = Some(String::new());
    assert!(missing_cover(&g));
    g.default_cover = Some("https://x/y.jpg".into());
    assert!(!missing_cover(&g));
    g.default_cover = None;
    g.cover = Some("lobby-cover://a.png".into());
    assert!(!missing_cover(&g));
}

#[test]
fn parses_hero_and_logo_picker_candidates() {
    let heroes = r#"{"success":true,"data":[
            {"id":101,"score":3,"style":"blurred","width":1920,"height":620,"nsfw":false,"humor":false,"epilepsy":false,
             "mime":"image/png","url":"https://cdn2.steamgriddb.com/hero/a.png","thumb":"https://cdn2.steamgriddb.com/hero_thumb/a.jpg",
             "upvotes":4,"downvotes":0,"author":{"name":"painter"}},
            {"id":102,"width":3840,"height":1240,"mime":"image/jpeg","url":"https://cdn2.steamgriddb.com/hero/b.jpg","thumb":"https://cdn2.steamgriddb.com/hero_thumb/b.jpg"},
            {"id":103,"width":1920,"height":620,"humor":true,"url":"https://cdn2.steamgriddb.com/hero/c.png","thumb":"https://cdn2.steamgriddb.com/hero_thumb/c.jpg"},
            {"id":104,"width":1920,"height":620,"mime":"video/webm","url":"https://cdn2.steamgriddb.com/hero/d.webm","thumb":"https://cdn2.steamgriddb.com/hero_thumb/d.jpg"},
            {"id":105,"width":1920,"height":620,"url":"https://cdn2.steamgriddb.com/hero/e.png","thumb":"https://evil.example/e.jpg"}
        ]}"#;
    let p = prefs(&["material"], false, false, false);
    let covers = parse_art_covers(heroes, &p).unwrap();
    assert_eq!(covers.iter().map(|c| c.id).collect::<Vec<_>>(), [101, 102]);
    assert_eq!(
        covers[0],
        Cover {
            id: 101,
            url: "https://cdn2.steamgriddb.com/hero/a.png".into(),
            thumb: "https://cdn2.steamgriddb.com/hero_thumb/a.jpg".into(),
            width: 1920,
            height: 620,
            style: Some("blurred".into()),
            score: Some(3),
            upvotes: Some(4),
            downvotes: Some(0),
            author: Some("painter".into()),
        }
    );
    assert_eq!(
        parse_art_covers(heroes, &prefs(&[], false, false, true))
            .unwrap()
            .len(),
        3
    );

    let logos = r#"{"success":true,"data":[
            {"id":201,"style":"official","width":1280,"height":427,"mime":"image/png","url":"https://cdn2.steamgriddb.com/logo/a.png","thumb":"https://cdn2.steamgriddb.com/logo_thumb/a.png"},
            {"id":202,"style":"white","width":800,"height":300,"mime":"image/webp","url":"https://cdn2.steamgriddb.com/logo/b.webp","thumb":"https://cdn2.steamgriddb.com/logo_thumb/b.png"},
            {"id":203,"width":800,"height":300,"nsfw":true,"url":"https://cdn2.steamgriddb.com/logo/c.png","thumb":"https://cdn2.steamgriddb.com/logo_thumb/c.png"}
        ]}"#;
    let covers = parse_art_covers(logos, &GridPrefs::default()).unwrap();
    assert_eq!(covers.iter().map(|c| c.id).collect::<Vec<_>>(), [201, 202]);
    assert_eq!(covers[1].style.as_deref(), Some("white"));

    let many: Vec<String> = (0..50)
        .map(|i| format!(r#"{{"id":{i},"width":1,"height":1,"url":"https://cdn2.steamgriddb.com/h/{i}.png","thumb":"https://cdn2.steamgriddb.com/t/{i}.png"}}"#))
        .collect();
    let body = format!(r#"{{"success":true,"data":[{}]}}"#, many.join(","));
    assert_eq!(
        parse_art_covers(&body, &GridPrefs::default())
            .unwrap()
            .len(),
        MAX_CANDIDATES
    );
    assert!(parse_art_covers("<html>", &GridPrefs::default()).is_err());
    assert_eq!(
        Client::art_url(ArtKind::Logo, 9, &prefs(&[], true, true, false)).as_str(),
        "https://www.steamgriddb.com/api/v2/logos/game/9?types=static%2Canimated&nsfw=any&humor=false"
    );
}
