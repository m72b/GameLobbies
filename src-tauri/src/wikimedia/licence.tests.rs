use super::*;
use serde_json::json;

#[test]
fn licence_matrix() {
    let ok = |code: &str, name: &str| licence_verdict(code, name, "");
    assert_eq!(ok("pd", "Public domain").unwrap(), "Public domain");
    assert_eq!(ok("cc0", "CC0").unwrap(), "CC0");
    assert_eq!(ok("cc-by-3.0", "CC BY 3.0").unwrap(), "CC BY 3.0");
    assert_eq!(ok("cc-by-sa-4.0", "CC BY-SA 4.0").unwrap(), "CC BY-SA 4.0");
    assert_eq!(
        ok("cc-by-sa-3.0-de", "CC BY-SA 3.0 de").unwrap(),
        "CC BY-SA 3.0 de"
    );
    assert_eq!(ok("cc-by-2.0", "").unwrap(), "CC BY 2.0");
    assert_eq!(ok("", "CC BY-SA 4.0").unwrap(), "CC BY-SA 4.0");
    assert_eq!(ok("", "Public domain").unwrap(), "Public domain");
    for (code, name) in [
        ("cc-by-nc-4.0", "CC BY-NC 4.0"),
        ("cc-by-nc-sa-3.0", "CC BY-NC-SA 3.0"),
        ("cc-by-nd-4.0", "CC BY-ND 4.0"),
        ("", "CC BY-NC-ND 4.0"),
        ("gfdl", "GFDL"),
        ("", "GFDL"),
        ("", "GPL"),
        ("gpl", "GPL"),
        ("", "Fair use"),
        ("fair use", "Non-free media"),
        ("", "Copyrighted"),
        ("", ""),
        ("cc-by", "Attribution"),
        ("cc-by-sa-4.0", "CC BY-SA 4.0 (non-free logo)"),
    ] {
        assert!(ok(code, name).is_err(), "{code} / {name}");
    }
    assert!(licence_verdict("cc-by-sa-4.0", "CC BY-SA 4.0", "true").is_err());
    assert!(licence_verdict("pd", "Public domain", "1").is_err());
    assert!(licence_verdict("pd", "Public domain", "false").is_ok());
}

#[test]
fn display_urls_are_commons_uploads_only() {
    let good = "https://upload.wikimedia.org/wikipedia/commons/thumb/d/d6/Half-Life_2_text_logo.svg/500px-Half-Life_2_text_logo.svg.png";
    assert_eq!(display_url(good).as_deref(), Some(good));
    assert_eq!(
        display_url("https://upload.wikimedia.org/wikipedia/commons/a/a1/X.png?utm_source=commons.wikimedia.org&utm_content=original").as_deref(),
        Some("https://upload.wikimedia.org/wikipedia/commons/a/a1/X.png")
    );
    for bad in [
        "https://upload.wikimedia.org/wikipedia/en/a/a1/Cover.jpg",
        "http://upload.wikimedia.org/wikipedia/commons/a/a1/X.png",
        "https://upload.wikimedia.org:8443/wikipedia/commons/a/a1/X.png",
        "https://user@upload.wikimedia.org/wikipedia/commons/a/a1/X.png",
        "https://upload.wikimedia.org.evil.example/wikipedia/commons/a/a1/X.png",
        "https://evil.example/wikipedia/commons/a/a1/X.png",
        "https://upload.wikimedia.org/wikipedia/commons/a/a1/X.svg",
        "https://upload.wikimedia.org/wikipedia/commons/a/a1/X.gif",
        "https://upload.wikimedia.org/wikipedia/commons/../en/a/X.png",
        "upload.wikimedia.org/wikipedia/commons/a/a1/X.png",
    ] {
        assert_eq!(display_url(bad), None, "{bad}");
    }
    assert!(!valid_image_url(
        "https://upload.wikimedia.org/wikipedia/commons/a/a1/X.png?x=1"
    ));
    assert!(!valid_image_url(
        "https://upload.wikimedia.org/wikipedia/commons/a/a1/X.png#f"
    ));
}

fn page(extra: Value) -> Value {
    let mut base = json!({
        "title": "File:Half-Life 2 text logo.svg",
        "imagerepository": "local",
        "imageinfo": [{
            "width": 699, "height": 52, "mime": "image/svg+xml",
            "thumburl": "https://upload.wikimedia.org/wikipedia/commons/thumb/d/d6/Half-Life_2_text_logo.svg/500px-Half-Life_2_text_logo.svg.png",
            "thumbwidth": 500, "thumbheight": 37,
            "url": "https://upload.wikimedia.org/wikipedia/commons/d/d6/Half-Life_2_text_logo.svg",
            "descriptionurl": "https://commons.wikimedia.org/wiki/File:Half-Life_2_text_logo.svg",
            "extmetadata": {
                "License": {"value": "pd"},
                "LicenseShortName": {"value": "Public domain"},
                "Artist": {"value": "<a href=\"https://en.wikipedia.org/wiki/Valve\">Valve</a> &amp; co"},
                "AttributionRequired": {"value": "false"},
                "Restrictions": {"value": "trademarked|design"}
            }
        }]
    });
    if let (Some(target), Some(extra)) = (base.as_object_mut(), extra.as_object()) {
        for (k, v) in extra {
            target.insert(k.clone(), v.clone());
        }
    }
    base
}

#[test]
fn commons_pages_are_checked() {
    let image = check_page(&page(json!({}))).unwrap();
    assert_eq!(image.file, "Half-Life 2 text logo.svg");
    assert!(image.src.ends_with("500px-Half-Life_2_text_logo.svg.png"));
    assert_eq!((image.width, image.height), (500, 37));
    assert_eq!(image.artist.as_deref(), Some("Valve & co"));
    assert_eq!(image.licence, "Public domain");
    assert_eq!(image.restrictions.as_deref(), Some("trademarked, design"));
    assert_eq!(
        image.source_page,
        "https://commons.wikimedia.org/wiki/File:Half-Life_2_text_logo.svg"
    );
    assert!(!image.attribution_required);
    assert!(check_page(
        &json!({"title": "File:Doom cover art.jpg", "missing": true, "imagerepository": ""})
    )
    .is_err());
    assert!(check_page(&page(json!({"imagerepository": "shared"}))).is_err());
    assert!(check_page(&page(json!({"imagerepository": ""}))).is_err());
    let mut wrong = page(json!({}));
    wrong["imageinfo"][0]["thumburl"] =
        json!("https://upload.wikimedia.org/wikipedia/en/thumb/x.png");
    assert!(check_page(&wrong).is_err());
    let mut svg = page(json!({}));
    svg["imageinfo"][0]
        .as_object_mut()
        .unwrap()
        .remove("thumburl");
    assert!(check_page(&svg).is_err());
    let mut gif = page(json!({}));
    gif["imageinfo"][0]["mime"] = json!("image/gif");
    assert!(check_page(&gif).is_err());
    let mut non_free = page(json!({}));
    non_free["imageinfo"][0]["extmetadata"]["NonFree"] = json!({"value": "true"});
    assert!(check_page(&non_free).is_err());
    let mut nc = page(json!({}));
    nc["imageinfo"][0]["extmetadata"]["License"] = json!({"value": "cc-by-nc-4.0"});
    nc["imageinfo"][0]["extmetadata"]["LicenseShortName"] = json!({"value": "CC BY-NC 4.0"});
    assert!(check_page(&nc).is_err());
    let mut gpl = page(json!({}));
    gpl["imageinfo"][0]["extmetadata"]["License"] = json!({"value": ""});
    gpl["imageinfo"][0]["extmetadata"]["LicenseShortName"] = json!({"value": "GPL"});
    assert!(check_page(&gpl).is_err());
    let mut png = page(json!({"title": "File:Black-mesa-logo.png"}));
    let info = png["imageinfo"][0].as_object_mut().unwrap();
    info.remove("thumburl");
    info.insert("mime".into(), json!("image/png"));
    info.insert(
        "url".into(),
        json!(
            "https://upload.wikimedia.org/wikipedia/commons/a/ab/Black-mesa-logo.png?utm_source=x"
        ),
    );
    let image = check_page(&png).unwrap();
    assert_eq!(
        image.src,
        "https://upload.wikimedia.org/wikipedia/commons/a/ab/Black-mesa-logo.png"
    );
    assert_eq!((image.width, image.height), (699, 52));
}

#[test]
fn credits_are_plain_text_and_links_are_checked() {
    assert_eq!(
        plain_text("<bdi><a href=\"x\">Nintendo</a></bdi>\u{202e} &lt;3").as_deref(),
        Some("Nintendo <3")
    );
    assert_eq!(plain_text("<p> </p>"), None);
    assert_eq!(plain_text(&"a".repeat(500)).unwrap().chars().count(), 200);
    assert_eq!(
        licence_link("https://creativecommons.org/licenses/by-sa/4.0").as_deref(),
        Some("https://creativecommons.org/licenses/by-sa/4.0")
    );
    assert_eq!(
        licence_link("//creativecommons.org/licenses/by/3.0/").as_deref(),
        Some("https://creativecommons.org/licenses/by/3.0/")
    );
    assert_eq!(licence_link("https://evil.example/licenses/by/3.0/"), None);
    assert_eq!(
        file_key("File:half-Life_2  logo.svg"),
        "Half-Life 2 logo.svg"
    );
    assert_eq!(
        description_page("https://evil.example/wiki/File:X.png", "My logo.png"),
        "https://commons.wikimedia.org/wiki/File:My_logo.png"
    );
}
