use super::*;

const HEX_KEY: &str = "0123456789abcdef0123456789abcdef";
const TOKEN: &str = "abcdefghij0123456789abcdefghij";

fn clean(text: &str) -> String {
    redact_with(text, Some(r"C:\Users\Alice"))
}

#[test]
fn named_credentials_lose_their_values() {
    for line in [
        format!("api_key={HEX_KEY}"),
        format!("steamgriddb-api-key-dpapi: {TOKEN}"),
        format!(r#"{{"client_secret":"{TOKEN}","x":1}}"#),
        format!(
            "https://id.twitch.tv/oauth2/token?client_id=a1&client_secret={TOKEN}&grant_type=x"
        ),
        format!("Authorization: Bearer {TOKEN}"),
        format!("access_token = {TOKEN}"),
        "password=hunter2".to_string(),
    ] {
        let out = clean(&line);
        assert!(!out.contains(HEX_KEY), "{out}");
        assert!(!out.contains(TOKEN), "{out}");
        assert!(!out.contains("hunter2"), "{out}");
        assert!(out.contains(REDACTED), "{out}");
    }
    assert_eq!(
        clean("a=1 token=abc&b=2"),
        format!("a=1 token={REDACTED}&b=2")
    );
}

#[test]
fn steam_web_api_urls_lose_the_key_and_the_steam_id() {
    let steam_id = "76561197960287930";
    let odd_key = "notakey_but_secret";
    for line in [
        format!("GET https://api.steampowered.com/IPlayerService/GetOwnedGames/v1/?key={HEX_KEY}&steamid={steam_id}&include_appinfo=1&format=json"),
        format!("error sending request for url (https://api.steampowered.com/x?steamid={steam_id}&key={odd_key})"),
        format!("https://api.steampowered.com/x?KEY={odd_key}"),
        format!("Steam account {steam_id} has 3 games"),
        format!(r#"{{"steamid":"{steam_id}"}}"#),
    ] {
        let out = clean(&line);
        for secret in [HEX_KEY, steam_id, odd_key] {
            assert!(!out.contains(secret), "{out}");
        }
        assert!(out.contains(REDACTED), "{out}");
    }
    assert_eq!(
        clean(&format!(
            "https://a.example/?key={odd_key}&include_appinfo=1"
        )),
        format!("https://a.example/?key={REDACTED}&include_appinfo=1")
    );
    for text in [
        "Steam app 570 and 12345678901234567",
        "press any key=continue",
        "monkey=1",
    ] {
        assert_eq!(clean(text), text);
    }
}

#[test]
fn steam_openid_responses_lose_every_openid_field() {
    let steam_id = "76561197960287930";
    let url = format!(
        "http://localhost/gamelobby/steam-return?n=0123&openid.ns=http%3A%2F%2Fspecs.openid.net%2Fauth%2F2.0&openid.mode=id_res&openid.claimed_id=https%3A%2F%2Fsteamcommunity.com%2Fopenid%2Fid%2F{steam_id}&openid.response_nonce=2026-11-19T10%3A00%3A00Zabc&openid.assoc_handle=1234567890&openid.signed=signed%2Cop_endpoint&openid.sig=W0nderfulSig%2Bvalue%3D"
    );
    let out = clean(&url);
    for secret in [steam_id, "W0nderfulSig", "1234567890", "Zabc", "id_res"] {
        assert!(!out.contains(secret), "{out}");
    }
    assert!(out.contains(&format!("openid.sig={REDACTED}")), "{out}");
    assert!(out.starts_with("http://localhost/gamelobby/steam-return?"));
}

#[test]
fn oauth_codes_cookies_and_jwts_are_removed() {
    let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJhYmMifQ.c2lnbmF0dXJl";
    for (line, secret) in [
        (
            "https://login.live.com/oauth20_desktop.srf?code=M.C105_BAY.2.abc&state=x",
            "M.C105_BAY.2.abc",
        ),
        (
            "redirect ?authorization_code=plainCODEvalue then",
            "plainCODEvalue",
        ),
        (
            "GET /api/v1/orders?all_tpkds=true&gamekeys=abcDEF&gamekeys=ghiJKL",
            "abcDEF",
        ),
        (
            "Cookie: sessionid=abc; steamLoginSecure=secretvalue",
            "secretvalue",
        ),
        (
            "set-cookie: gog-al=tokenvalue; Path=/; Secure",
            "tokenvalue",
        ),
        (
            "token eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJhYmMifQ.c2lnbmF0dXJl end",
            jwt,
        ),
        ("{\"authorizationCode\":\"onetimecode\"}", "onetimecode"),
    ] {
        let out = clean(line);
        assert!(!out.contains(secret), "{out}");
        assert!(out.contains(REDACTED), "{out}");
    }
    assert_eq!(
        clean("a\nCookie: x=y\nnext line"),
        format!("a\nCookie: {REDACTED}\nnext line")
    );
    for text in [
        "exit code=3",
        "zip code is unknown",
        "barcode=12",
        "the cookie jar",
    ] {
        assert_eq!(clean(text), text);
    }
}

#[test]
fn bare_keys_and_blobs_are_caught_by_shape() {
    let blob = "AQAAANCMnd8BFdERjHoAwE+Cl+sBAAAA0123456789abcdefghijklmnop==";
    for secret in [HEX_KEY, TOKEN, "Zm9vYmFyMDEyMzQ1Njc4OWFiY2RlZmdoaWo=", blob] {
        let out = clean(&format!("failed with {secret} here"));
        assert!(!out.contains(secret), "{out}");
    }
    assert!(clean(&format!("Bearer {TOKEN}")).contains(&format!("Bearer {REDACTED}")));
}

#[test]
fn ordinary_text_is_left_alone() {
    for text in [
        "Scanned Steam: 42 games found.",
        "Could not scan Epic: The system cannot find the file specified. (os error 2)",
        "Using the development data folder D:\\lobby-dev",
        "version 0.3.0 on Windows 11 Pro (build 26200)",
        "a_very_long_identifier_without_digits_in_it",
    ] {
        assert_eq!(clean(text), text);
    }
}

#[test]
fn the_user_profile_path_is_replaced() {
    assert_eq!(
        clean(r"opened C:\Users\Alice\AppData\Roaming\app.gamelobby.desktop\library.sqlite"),
        r"opened %USERPROFILE%\AppData\Roaming\app.gamelobby.desktop\library.sqlite"
    );
    assert_eq!(
        clean("c:/users/alice/Documents/x"),
        "%USERPROFILE%/Documents/x"
    );
    assert_eq!(clean(r"D:\Users\Bob\Games"), r"%USERPROFILE%\Games");
    assert_eq!(clean(r"D:\Games\Steam"), r"D:\Games\Steam");
    assert_eq!(
        redact_with(r"x C:\USERS\carol\a", Some("c:/Users/Carol/")),
        r"x %USERPROFILE%\a"
    );
}

#[test]
fn retroachievements_keys_in_the_y_parameter_are_removed() {
    for line in [
        "GET https://retroachievements.org/API/API_GetUserProfile.php?u=Player1&y=shortKey1"
            .to_string(),
        "https://retroachievements.org/API/API_GetGameList.php?i=1&h=1&f=1&y=abc&next=1"
            .to_string(),
        format!("?y={TOKEN}"),
    ] {
        let out = clean(&line);
        assert!(
            !out.contains("shortKey1") && !out.contains("y=abc") && !out.contains(TOKEN),
            "{out}"
        );
        assert!(out.contains("y=[redacted]"), "{out}");
    }
    assert_eq!(clean("way=home"), "way=home");
}
