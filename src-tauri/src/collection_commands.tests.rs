use super::*;

#[test]
fn ids_from_the_renderer_are_checked() {
    assert_eq!(
        id_arg("collection:abc", "collection").unwrap(),
        "collection:abc"
    );
    for bad in ["", "a\nb", "nul\0", &"x".repeat(513)] {
        let error = id_arg(bad, "game").unwrap_err();
        assert!(error.contains("game id"), "{error}");
    }
}
