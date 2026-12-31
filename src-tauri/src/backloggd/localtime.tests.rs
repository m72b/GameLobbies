use super::*;

#[test]
fn a_local_day_is_a_real_day_near_the_utc_one() {
    let noon = 1_782_907_200_000;
    assert_eq!(plan::day_at_offset(noon, 0), "2026-07-01");
    let day = local_day(noon).unwrap();
    assert!(plan::parse_day(&day).is_some());
    assert!(["2026-06-30", "2026-07-01", "2026-07-02"].contains(&day.as_str()));
}
