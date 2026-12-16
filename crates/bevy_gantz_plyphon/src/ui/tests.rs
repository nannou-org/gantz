use super::*;

#[test]
fn format_rate_shows_khz() {
    assert_eq!(format_rate(48_000.0), "48 khz");
    assert_eq!(format_rate(44_100.0), "44.1 khz");
    assert_eq!(format_rate(96_000.0), "96 khz");
}
