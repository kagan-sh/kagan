use jiff::Span;
use jiff::civil::{Date, Weekday};
use jiff::tz::TimeZone;
use kg_domain::{AutomationTime, Clock, INTERVAL_MAX, TimeFlags, Timestamp};

use crate::cron::Cron;

const MINUTE_MS: i64 = 60_000;

/// The one time the flags name, counted from now.
///
/// # Errors
///
/// No time flag, more than one, an interval outside 1 to 1440, or a cron expression that does not
/// parse.
pub(crate) fn time_flags(when: &TimeFlags, now: Timestamp) -> Result<AutomationTime, String> {
    let interval = |minutes: u16, flag: &str| {
        if (1..=INTERVAL_MAX).contains(&minutes) {
            Ok(minutes)
        } else {
            Err(format!(
                "{flag} must be whole minutes from 1 to {INTERVAL_MAX}"
            ))
        }
    };
    match (
        when.every,
        when.daily,
        when.weekdays,
        when.cron.as_deref(),
        when.in_minutes,
    ) {
        (Some(minutes), None, None, None, None) => Ok(AutomationTime::Every {
            minutes: interval(minutes, "--every")?,
        }),
        (None, Some(Clock { hour, minute }), None, None, None) => {
            Ok(AutomationTime::Daily { hour, minute })
        }
        (None, None, Some(Clock { hour, minute }), None, None) => {
            Ok(AutomationTime::Weekdays { hour, minute })
        }
        (None, None, None, Some(expression), None) => {
            Cron::parse(expression).map_err(|error| error.to_string())?;
            Ok(AutomationTime::Cron {
                expression: expression.trim().to_owned(),
            })
        }
        (None, None, None, None, Some(minutes)) => Ok(AutomationTime::Once {
            at: Timestamp(
                now.0
                    .saturating_add(i64::from(interval(minutes, "--in")?).saturating_mul(60_000)),
            ),
        }),
        _ => {
            Err("an automation needs a time: --every, --daily, --weekdays, --cron, or --in".into())
        }
    }
}

// A cron expression that names no minute in a year names none ever: the calendar repeats.
const SEARCH_DAYS: i64 = 366;

/// The first run after `after`, or `None` for a time that never comes again: a one-time run that
/// has passed, or a cron expression the calendar never reaches.
pub(crate) fn next_run(
    time: &AutomationTime,
    after: Timestamp,
    zone: &TimeZone,
) -> Option<Timestamp> {
    match time {
        AutomationTime::Every { minutes } => {
            Some(Timestamp(after.0.saturating_add(
                i64::from(*minutes).saturating_mul(MINUTE_MS),
            )))
        }
        AutomationTime::Once { at } => (at.0 > after.0).then_some(*at),
        AutomationTime::Daily { hour, minute } => clock_run(after, zone, *hour, *minute, |_| true),
        AutomationTime::Weekdays { hour, minute } => {
            clock_run(after, zone, *hour, *minute, |date| {
                !matches!(date.weekday(), Weekday::Saturday | Weekday::Sunday)
            })
        }
        AutomationTime::Cron { expression } => {
            let cron = Cron::parse(expression).ok()?;
            cron_run(&cron, after, zone)
        }
    }
}

fn clock_run(
    after: Timestamp,
    zone: &TimeZone,
    hour: u8,
    minute: u8,
    day_allowed: impl Fn(Date) -> bool,
) -> Option<Timestamp> {
    let start = local(after, zone)?;
    let today = start.date();
    for days in 0..=SEARCH_DAYS {
        let date = today.checked_add(Span::new().days(days)).ok()?;
        if !day_allowed(date) {
            continue;
        }
        let at = zone
            .to_zoned_datetime(date.at(i8::try_from(hour).ok()?, i8::try_from(minute).ok()?, 0, 0))
            .ok()?;
        let at = Timestamp(at.timestamp().as_millisecond());
        if at.0 > after.0 {
            return Some(at);
        }
    }
    None
}

fn cron_run(cron: &Cron, after: Timestamp, zone: &TimeZone) -> Option<Timestamp> {
    let start = local(after, zone)?;
    let today = start.date();
    let last = today.checked_add(Span::new().days(SEARCH_DAYS)).ok()?;
    let mut at = start
        .datetime()
        .with()
        .second(0)
        .nanosecond(0)
        .build()
        .ok()?;
    let one = Span::new().minutes(1);
    loop {
        at = at.checked_add(one).ok()?;
        if at.date() > last {
            return None;
        }
        if !cron.matches(
            u8::try_from(at.minute()).ok()?,
            u8::try_from(at.hour()).ok()?,
            u8::try_from(at.day()).ok()?,
            u8::try_from(at.month()).ok()?,
            weekday(at.date().weekday()),
        ) {
            continue;
        }
        let instant = Timestamp(
            zone.to_zoned_datetime(at)
                .ok()?
                .timestamp()
                .as_millisecond(),
        );
        if instant.0 > after.0 {
            return Some(instant);
        }
    }
}

fn local(after: Timestamp, zone: &TimeZone) -> Option<jiff::ZonedDateTime> {
    jiff::Timestamp::from_millisecond(after.0)
        .ok()
        .map(|at| at.to_zoned_datetime(zone.clone()))
}

// Cron numbers Sunday zero, as the expression does.
fn weekday(day: Weekday) -> u8 {
    match day {
        Weekday::Sunday => 0,
        Weekday::Monday => 1,
        Weekday::Tuesday => 2,
        Weekday::Wednesday => 3,
        Weekday::Thursday => 4,
        Weekday::Friday => 5,
        Weekday::Saturday => 6,
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;
    use jiff::tz::TimeZone;
    use kg_domain::{AutomationTime, Timestamp};

    use super::next_run;

    fn new_york() -> TimeZone {
        TimeZone::get("America/New_York").unwrap()
    }

    fn at(year: i16, month: i8, day: i8, hour: i8, minute: i8) -> Timestamp {
        let zone = new_york();
        let at = date(year, month, day).at(hour, minute, 0, 0);
        Timestamp(
            zone.to_zoned_datetime(at)
                .unwrap()
                .timestamp()
                .as_millisecond(),
        )
    }

    fn clock(time: Timestamp) -> String {
        jiff::Timestamp::from_millisecond(time.0)
            .unwrap()
            .to_zoned_datetime(new_york())
            .strftime("%Y-%m-%d %H:%M %Z")
            .to_string()
    }

    #[test]
    fn an_interval_is_that_many_minutes_later() {
        let after = Timestamp(1_000);
        assert_eq!(
            next_run(&AutomationTime::Every { minutes: 30 }, after, &new_york()),
            Some(Timestamp(1_000 + 30 * 60_000))
        );
    }

    #[test]
    fn a_daily_time_is_today_before_it_and_tomorrow_after_it() {
        let nine = AutomationTime::Daily { hour: 9, minute: 0 };
        assert_eq!(
            clock(next_run(&nine, at(2026, 6, 1, 8, 0), &new_york()).unwrap()),
            "2026-06-01 09:00 EDT"
        );
        assert_eq!(
            clock(next_run(&nine, at(2026, 6, 1, 9, 0), &new_york()).unwrap()),
            "2026-06-02 09:00 EDT"
        );
    }

    #[test]
    fn a_weekday_time_skips_the_weekend() {
        // 2026-06-06 is a Saturday.
        let nine = AutomationTime::Weekdays { hour: 9, minute: 0 };
        assert_eq!(
            clock(next_run(&nine, at(2026, 6, 6, 10, 0), &new_york()).unwrap()),
            "2026-06-08 09:00 EDT"
        );
    }

    #[test]
    fn a_daily_time_in_the_spring_gap_runs_when_the_clock_lands() {
        // New York jumps from 02:00 to 03:00 on 2026-03-08, so 02:30 becomes 03:30.
        let half_past_two = AutomationTime::Daily {
            hour: 2,
            minute: 30,
        };
        assert_eq!(
            clock(next_run(&half_past_two, at(2026, 3, 7, 12, 0), &new_york()).unwrap()),
            "2026-03-08 03:30 EDT"
        );
        assert_eq!(
            clock(next_run(&half_past_two, at(2026, 3, 8, 12, 0), &new_york()).unwrap()),
            "2026-03-09 02:30 EDT"
        );
    }

    #[test]
    fn a_daily_time_in_the_fall_repeat_runs_once() {
        // New York repeats 01:00 to 02:00 on 2026-11-01.
        let half_past_one = AutomationTime::Daily {
            hour: 1,
            minute: 30,
        };
        let first = next_run(&half_past_one, at(2026, 10, 31, 12, 0), &new_york()).unwrap();
        assert_eq!(clock(first), "2026-11-01 01:30 EDT");
        assert_eq!(
            clock(next_run(&half_past_one, first, &new_york()).unwrap()),
            "2026-11-02 01:30 EST"
        );
    }

    #[test]
    fn a_cron_expression_finds_its_next_minute() {
        let morning = AutomationTime::Cron {
            expression: "0 9 * * 1-5".into(),
        };
        // 2026-06-05 is a Friday.
        assert_eq!(
            clock(next_run(&morning, at(2026, 6, 5, 10, 0), &new_york()).unwrap()),
            "2026-06-08 09:00 EDT"
        );
        let every_fifteen = AutomationTime::Cron {
            expression: "*/15 * * * *".into(),
        };
        assert_eq!(
            clock(next_run(&every_fifteen, at(2026, 6, 5, 10, 7), &new_york()).unwrap()),
            "2026-06-05 10:15 EDT"
        );
    }

    #[test]
    fn a_time_that_never_comes_again_has_no_next_run() {
        let once = AutomationTime::Once { at: Timestamp(5) };
        assert_eq!(next_run(&once, Timestamp(5), &new_york()), None);
        let never = AutomationTime::Cron {
            expression: "0 0 30 2 *".into(),
        };
        assert_eq!(next_run(&never, Timestamp(0), &new_york()), None);
    }

    #[test]
    fn a_minute_is_read_in_the_persons_own_zone() {
        let zone = new_york();
        let instant = Timestamp(
            date(2026, 6, 1)
                .at(13, 0, 0, 0)
                .to_zoned_datetime(TimeZone::get("UTC").unwrap())
                .unwrap()
                .timestamp()
                .as_millisecond(),
        );
        let nine = AutomationTime::Daily { hour: 9, minute: 0 };
        assert_eq!(
            clock(next_run(&nine, instant, &zone).unwrap()),
            "2026-06-02 09:00 EDT"
        );
    }
}
