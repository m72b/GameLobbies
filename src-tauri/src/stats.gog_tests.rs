use super::*;
use crate::types::GameRoute;

#[test]
fn gog_playtime_counts_like_steam_and_names_its_source() {
    let database = crate::db::Db::memory().unwrap();
    let mut conn = database.lock();
    let game = Game {
        id: "gog:1207658924".into(),
        title: "Witcher".into(),
        store: "GOG".into(),
        playtime_seconds: Some(3600),
        routes: vec![GameRoute {
            source_id: "gog-account".into(),
            store: "GOG".into(),
            app_id: Some("1207658924".into()),
            launch_target: "goggalaxy://openGameView/1207658924".into(),
            owned: Some(true),
            installed: Some(false),
            ..Default::default()
        }],
        ..Default::default()
    };
    crate::db::upsert_imported_games(&mut conn, &[game]).unwrap();
    let seconds = HashMap::from([("1207658924".to_string(), 7200)]);
    let last = HashMap::from([("1207658924".to_string(), 1_700_000_000_000)]);
    replace_store_playtime(&mut conn, GOG, &seconds, &last, 5).unwrap();
    let times = store_times(&conn).unwrap();
    let t = &times["gog:1207658924"];
    assert_eq!(
        (t.source.as_str(), t.effective_seconds, t.added_seconds),
        ("gog", 7200, 3600)
    );
    let added = additions(&conn, None).unwrap();
    assert_eq!(added[0].source, "gog");
    let summary = summarize(&conn, false).unwrap();
    assert_eq!(summary.store_sources, ["GOG"]);
    assert_eq!(summary.top[0].store_source.as_deref(), Some("GOG"));
    assert_eq!(playtime_source("gog-galaxy"), Some(GOG));
    assert_eq!(playtime_source("humble-account"), None);
}
