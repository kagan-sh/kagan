use jiff::tz::{TimeZone, offset};

use super::view::{limit_words, reset_text};

#[test]
fn a_reset_is_written_in_the_local_zone_not_utc() {
    let ten_hours_east = TimeZone::fixed(offset(10));
    let five_hours_west = TimeZone::fixed(offset(-5));
    assert_eq!(reset_text(0, ten_hours_east), "Jan 1, 10:00 AM");
    assert_eq!(reset_text(0, five_hours_west), "Dec 31, 7:00 PM");
}

// C38: a limit's length is said in words, never as the provider's raw hours.
#[test]
fn a_limit_reads_in_words_and_never_as_raw_hours() {
    assert_eq!(limit_words("5h"), "5 hours");
    assert_eq!(limit_words("1h"), "1 hour");
    assert_eq!(limit_words("7d"), "Week");
    assert_eq!(limit_words("1d"), "Day");
    assert_eq!(limit_words("720h"), "Month");
    assert_eq!(limit_words("30d"), "Month");
    assert_eq!(limit_words("7d · Fable"), "Week · Fable");
    // A window kagan cannot read is neither invented nor cut: it stays as the provider wrote it.
    assert_eq!(limit_words("Limit"), "Limit");
    assert_eq!(limit_words("3d"), "3d");
}
