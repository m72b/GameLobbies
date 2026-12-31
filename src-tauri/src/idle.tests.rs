use super::*;

#[test]
fn only_real_changes_count_and_waking_outdates_a_pending_suspend() {
    let state = AtomicU64::new(0);
    assert_eq!(change(&state, false), None);
    let first = change(&state, true).unwrap();
    assert_eq!(change(&state, true), None);
    assert_eq!(state.load(Ordering::SeqCst), first);
    change(&state, false).unwrap();
    assert_eq!(change(&state, false), None);
    let second = change(&state, true).unwrap();
    assert_ne!(first, second);
}

#[test]
fn every_place_that_shows_the_main_window_wakes_the_page_first() {
    let source = include_str!("windows.rs");
    let code = source.split("#[cfg(test)]").next().unwrap();
    let shows: Vec<_> = code.match_indices("window.show()").collect();
    assert_eq!(shows.len(), 2);
    for (at, _) in shows {
        let function = &code[code[..at].rfind("pub fn ").unwrap()..at];
        assert!(function.contains("idle::wake(app)"));
    }
}
