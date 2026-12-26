use jiff::tz::{TimeZone, offset};

use super::limit::{Elapsed, elapsed, limit_words, reset_text};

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
    assert_eq!(limit_words("month"), "Month");
    assert_eq!(limit_words("7d · Fable"), "Week · Fable");
    assert_eq!(limit_words("5h · Gemini"), "5 hours · Gemini");
    assert_eq!(limit_words("7d · Claude/GPT"), "Week · Claude/GPT");
    // A window kagan cannot read is neither invented nor cut: it stays as the provider wrote it.
    assert_eq!(limit_words("Limit"), "Limit");
    assert_eq!(limit_words("3d"), "3d");
}

// B2: the header says how long ago it read, in words a person reads.
#[test]
fn a_readings_age_reads_just_now_then_minutes_then_hours() {
    assert_eq!(elapsed(0), Elapsed::JustNow);
    assert_eq!(elapsed(59), Elapsed::JustNow);
    assert_eq!(elapsed(60), Elapsed::Minutes(1));
    assert_eq!(elapsed(59 * 60 + 59), Elapsed::Minutes(59));
    assert_eq!(elapsed(3_600), Elapsed::Hours(1));
    assert_eq!(elapsed(60), elapsed(119));
    assert_eq!(elapsed(1).ago(), "just now");
    assert_eq!(elapsed(60).ago(), "1 min ago");
    assert_eq!(elapsed(5 * 60).ago(), "5 min ago");
    assert_eq!(elapsed(3_600).ago(), "1 h ago");
    assert_eq!(elapsed(59).old(), "under a minute old");
    assert_eq!(elapsed(5 * 60).old(), "5 min old");
    assert_eq!(elapsed(3_600).old(), "1 h old");
}
