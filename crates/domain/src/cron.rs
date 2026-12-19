const FIELDS: usize = 5;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cron {
    minutes: Field,
    hours: Field,
    days: Field,
    months: Field,
    weekdays: Field,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Field {
    values: u64,
    any: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CronError {
    #[error("a cron expression has five fields: minute hour day month weekday")]
    FieldCount,
    #[error("the {field} field is empty")]
    Empty { field: &'static str },
    #[error("the {field} step must be at least 1")]
    ZeroStep { field: &'static str },
    #[error("the {field} field needs a number from {low} to {high}")]
    NotANumber {
        field: &'static str,
        low: u8,
        high: u8,
    },
    #[error("the {field} field is from {low} to {high}")]
    OutOfRange {
        field: &'static str,
        low: u8,
        high: u8,
    },
    #[error("the {field} range starts after it ends")]
    ReversedRange { field: &'static str },
}

impl Field {
    fn parse(text: &str, low: u8, high: u8, name: &'static str) -> Result<Self, CronError> {
        let mut values = 0_u64;
        let mut any = false;
        for part in text.split(',') {
            let part = part.trim();
            if part.is_empty() {
                return Err(CronError::Empty { field: name });
            }
            if part == "*" {
                any = true;
                values |= range_bits(low, high);
                continue;
            }
            let (body, step) = match part.split_once('/') {
                Some((body, step)) => {
                    let step = number(step, name, low, high)?;
                    if step == 0 {
                        return Err(CronError::ZeroStep { field: name });
                    }
                    (body, step)
                }
                None => (part, 1),
            };
            if body.is_empty() {
                return Err(CronError::Empty { field: name });
            }
            let (first, last) = if body == "*" {
                (low, high)
            } else if let Some((first, last)) = body.split_once('-') {
                (
                    number(first, name, low, high)?,
                    number(last, name, low, high)?,
                )
            } else {
                let value = number(body, name, low, high)?;
                (value, if step == 1 { value } else { high })
            };
            if !(low..=high).contains(&first) || !(low..=high).contains(&last) {
                return Err(CronError::OutOfRange {
                    field: name,
                    low,
                    high,
                });
            }
            if first > last {
                return Err(CronError::ReversedRange { field: name });
            }
            let mut value = first;
            loop {
                values |= 1_u64 << value;
                match value.checked_add(step) {
                    Some(next) if next <= last => value = next,
                    _ => break,
                }
            }
        }
        Ok(Self { values, any })
    }

    // Both 0 and 7 name Sunday, so a week set with one also holds the other.
    fn with_sunday_alias(mut self) -> Self {
        if self.matches(0) {
            self.values |= 1_u64 << 7;
        }
        if self.matches(7) {
            self.values |= 1_u64 << 0;
        }
        self
    }

    fn matches(self, value: u8) -> bool {
        1_u64
            .checked_shl(u32::from(value))
            .is_some_and(|bit| self.values & bit != 0)
    }
}

fn number(text: &str, name: &'static str, low: u8, high: u8) -> Result<u8, CronError> {
    text.parse::<u8>().map_err(|_| CronError::NotANumber {
        field: name,
        low,
        high,
    })
}

fn range_bits(low: u8, high: u8) -> u64 {
    (low..=high).fold(0, |bits, value| bits | 1_u64 << value)
}

impl Cron {
    /// # Errors
    ///
    /// The expression does not have five fields, or a field names something out of its range.
    pub fn parse(expression: &str) -> Result<Self, CronError> {
        let fields: Vec<&str> = expression.split_whitespace().collect();
        if fields.len() != FIELDS {
            return Err(CronError::FieldCount);
        }
        Ok(Self {
            minutes: Field::parse(fields[0], 0, 59, "minute")?,
            hours: Field::parse(fields[1], 0, 23, "hour")?,
            days: Field::parse(fields[2], 1, 31, "day")?,
            months: Field::parse(fields[3], 1, 12, "month")?,
            weekdays: Field::parse(fields[4], 0, 7, "weekday")?.with_sunday_alias(),
        })
    }

    /// Whether the expression names this minute. Weekdays are 0 for Sunday to 6 for Saturday. When
    /// both a day of month and a weekday are named, either one matches, as cron expects.
    #[must_use]
    pub fn matches(&self, minute: u8, hour: u8, day: u8, month: u8, weekday: u8) -> bool {
        let weekday = if weekday == 0 { 7 } else { weekday };
        self.minutes.matches(minute)
            && self.hours.matches(hour)
            && self.months.matches(month)
            && match (self.days.any, self.weekdays.any) {
                (true, true) => true,
                (true, false) => self.weekdays.matches(weekday),
                (false, true) => self.days.matches(day),
                (false, false) => self.days.matches(day) || self.weekdays.matches(weekday),
            }
    }
}

impl std::str::FromStr for Cron {
    type Err = CronError;

    fn from_str(expression: &str) -> Result<Self, Self::Err> {
        Self::parse(expression)
    }
}

#[cfg(test)]
mod tests {
    use super::Cron;

    fn at(cron: &str, minute: u8, hour: u8, day: u8, month: u8, weekday: u8) -> bool {
        Cron::parse(cron)
            .unwrap()
            .matches(minute, hour, day, month, weekday)
    }

    #[test]
    fn a_field_takes_numbers_lists_ranges_and_steps() {
        assert!(at("0 9 * * *", 0, 9, 3, 6, 3));
        assert!(!at("0 9 * * *", 1, 9, 3, 6, 3));
        assert!(at("5,10,15 * * * *", 10, 0, 1, 1, 4));
        assert!(!at("5,10,15 * * * *", 11, 0, 1, 1, 4));
        assert!(at("*/15 * * * *", 45, 0, 1, 1, 4));
        assert!(!at("*/15 * * * *", 46, 0, 1, 1, 4));
        assert!(at("0 8-10 * * *", 0, 9, 1, 1, 4));
        assert!(!at("0 8-10 * * *", 0, 11, 1, 1, 4));
        assert!(at("0 0 1-15/2 * *", 0, 0, 3, 1, 4));
        assert!(!at("0 0 1-15/2 * *", 0, 0, 4, 1, 4));
    }

    #[test]
    fn a_weekday_of_seven_is_sunday() {
        assert!(at("0 9 * * 7", 0, 9, 1, 1, 0));
        assert!(at("0 9 * * 0", 0, 9, 1, 1, 0));
        assert!(!at("0 9 * * 1", 0, 9, 1, 1, 0));
    }

    #[test]
    fn values_past_the_bit_field_do_not_panic_or_wrap() {
        let daily = Cron::parse("0 9 * * *").unwrap();
        assert!(!daily.matches(64, 9, 1, 1, 0));
        assert!(!daily.matches(0, 64, 1, 1, 0));
        assert!(!daily.matches(0, 9, 1, 64, 0));
        assert!(!Cron::parse("0 9 1 * *").unwrap().matches(0, 9, 64, 1, 0));
        assert!(!Cron::parse("0 9 * * 1").unwrap().matches(0, 9, 1, 1, 64));
    }

    #[test]
    fn a_named_day_or_weekday_matches_alone_and_either_matches_together() {
        assert!(at("0 9 13 * *", 0, 9, 13, 6, 2));
        assert!(at("0 9 * * 5", 0, 9, 1, 6, 5));
        assert!(at("0 9 13 * 5", 0, 9, 13, 6, 5));
        assert!(at("0 9 13 * 5", 0, 9, 13, 6, 6));
        assert!(!at("0 9 13 * 5", 0, 9, 14, 6, 6));
    }

    #[test]
    fn a_bad_expression_says_which_field_is_wrong() {
        for (expression, field) in [
            ("0 9 * *", "five fields"),
            ("60 9 * * *", "minute"),
            ("0 24 * * *", "hour"),
            ("0 9 0 * *", "day"),
            ("0 9 * 13 *", "month"),
            ("0 9 * * 8", "weekday"),
            ("0 9 * * */0", "step"),
            ("0 9 * * 5-1", "range"),
        ] {
            let error = Cron::parse(expression).unwrap_err();
            assert!(error.to_string().contains(field), "{expression:?}: {error}");
        }
        assert_eq!(
            Cron::parse("0 999 * * *").unwrap_err().to_string(),
            "the hour field needs a number from 0 to 23"
        );
        assert_eq!("*/15 * * * *".parse::<Cron>(), Cron::parse("*/15 * * * *"));
    }
}
