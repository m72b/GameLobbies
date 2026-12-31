use super::*;

#[test]
fn places_never_carry_a_query() {
    assert_eq!(
        place("https://account.battle.net/login/en/?ref=x&code=secret#f"),
        "account.battle.net/login/en/"
    );
    assert_eq!(place("data:text/html,x"), "data:");
    assert_eq!(place("nonsense"), "?");
}

#[test]
fn form_data_never_reaches_the_diagnostic() {
    assert!(!EVENTS.contains(&"Network.requestWillBeSent"));
    assert!(EVENTS
        .iter()
        .all(|e| !e.contains("WillBeSent") && !e.contains("Intercept")));
    let (method, params) = DOMAINS
        .iter()
        .find(|(m, _)| *m == "Network.enable")
        .unwrap();
    assert_eq!(*method, "Network.enable");
    let params: Value = serde_json::from_str(params).unwrap();
    assert_eq!(params["maxPostDataSize"], 0);
    assert_eq!(params["maxTotalBufferSize"], 0);
    assert_eq!(params["maxResourceBufferSize"], 0);
    let mut log = PageLog::default();
    assert_eq!(
        log.line(
            "Network.requestWillBeSent",
            r#"{"requestId":"7","request":{"url":"https://us.battle.net/login","postData":"password=hunter2"}}"#
        ),
        None
    );
    let signin = include_str!("signin.rs");
    assert!(signin.contains("for (method, params) in super::devtools::DOMAINS"));
    assert!(signin.contains("&HSTRING::from(params)"));
}

#[test]
fn page_messages_are_reduced_to_safe_classes() {
    for (raw, want) in [
        ("Uncaught TypeError: Cannot assign to read only property 'toString' of object", "Uncaught TypeError"),
        ("Uncaught (in promise) SyntaxError: Unexpected token < in JSON", "Uncaught (in promise) SyntaxError"),
        ("Failed to load resource: the server responded with a status of 403 ()", "Failed to load resource (HTTP 403)"),
        ("GET https://us.battle.net/login?x=1 net::ERR_BLOCKED_BY_CLIENT", "net::ERR_BLOCKED_BY_CLIENT"),
        ("Refused to load the script 'https://x/y.js' because it violates the following Content Security Policy directive", "Refused to load (Content Security Policy)"),
        ("Invalid email: alice@example.com", "(message hidden)"),
        ("Error: alice@example.com is not registered", "(message hidden)"),
        ("ValidationError for alice@example.com", "ValidationError"),
        ("", "(message hidden)"),
    ] {
        let got = safe_text(raw);
        assert_eq!(got, want, "{raw}");
        assert!(!got.contains("alice"));
    }
}

#[test]
fn events_become_short_lines_without_secrets() {
    let mut log = PageLog::default();
    assert!(!EVENTS
        .iter()
        .chain(DOMAINS.iter().map(|(m, _)| m))
        .any(|e| e.starts_with("Runtime")));
    assert_eq!(
        log.line(
            "Runtime.exceptionThrown",
            r#"{"exceptionDetails":{"text":"x"}}"#
        ),
        None
    );
    let line = log
        .line(
            "Log.entryAdded",
            r#"{"entry":{"source":"javascript","level":"error","text":"Uncaught TypeError: Cannot read properties of undefined (reading 'alice@example.com')","url":"https://account.battle.net/static/app.js?v=1&token=abc"}}"#,
        )
        .unwrap();
    assert_eq!(
        line,
        "console error [javascript]: Uncaught TypeError (account.battle.net/static/app.js)"
    );
    assert!(!line.contains("alice") && !line.contains("token=abc"));
    assert_eq!(
        log.line(
            "Log.entryAdded",
            r#"{"entry":{"source":"other","level":"error","text":"Invalid email: alice@example.com","url":"https://account.battle.net/login"}}"#
        )
        .unwrap(),
        "console error [other]: (message hidden) (account.battle.net/login)"
    );
    assert_eq!(
        log.line(
            "Log.entryAdded",
            r#"{"entry":{"level":"info","text":"hi"}}"#
        ),
        None
    );
    assert_eq!(
        log.line(
            "Network.loadingFailed",
            r#"{"requestId":"7","errorText":"net::ERR_BLOCKED_BY_CLIENT","blockedReason":"inspector","type":"XHR"}"#
        )
        .unwrap(),
        "request failed: net::ERR_BLOCKED_BY_CLIENT for XHR, blocked: inspector"
    );
    assert_eq!(
        log.line(
            "Network.responseReceived",
            r#"{"type":"Document","response":{"status":403,"url":"https://account.battle.net/login?x=1"}}"#
        )
        .unwrap(),
        "HTTP 403 for Document (account.battle.net/login)"
    );
    assert_eq!(
        log.line(
            "Network.responseReceived",
            r#"{"response":{"status":200,"url":"https://a.b/"}}"#
        ),
        None
    );
    assert_eq!(log.line("Other.event", "{}"), None);
    assert_eq!(log.line("Log.entryAdded", "not json"), None);
}

#[test]
fn a_flood_is_capped() {
    let mut log = PageLog::default();
    let n = (0..1000)
        .filter_map(|_| {
            log.line(
                "Log.entryAdded",
                r#"{"entry":{"level":"error","text":"x"}}"#,
            )
        })
        .count();
    assert_eq!(n, MAX_LINES);
}
