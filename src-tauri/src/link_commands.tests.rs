use super::*;

#[test]
fn unlinking_is_refused_while_the_game_is_running() {
    let mut sessions = tracker::Sessions::default();
    assert!(not_running(&sessions, "g").is_ok());
    sessions.launch("g", 1_000);
    let message = not_running(&sessions, "g").unwrap_err();
    assert!(message.contains("running"));
    assert!(not_running(&sessions, "other").is_ok());
}
