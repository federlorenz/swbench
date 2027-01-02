//! A device's calibrations: what each corrects, from when to when, and which
//! one counts on a given day.
//!
//! Days are those of the lab that owns the device. A calibration counts from
//! the start of its first day to the start of the day it ends.
use crate::{device::too_long, FieldError};
use chrono::{Days, Months, NaiveDate};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

/// What a calibration corrects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quantity {
    Pm1,
    #[serde(rename = "pm2_5")]
    Pm25,
    Pm10,
    Co,
    Co2,
    No2,
    Temperature,
    Humidity,
    FlowRate,
}

impl Quantity {
    pub const ALL: [Quantity; 9] = [
        Quantity::Pm1,
        Quantity::Pm25,
        Quantity::Pm10,
        Quantity::Co,
        Quantity::Co2,
        Quantity::No2,
        Quantity::Temperature,
        Quantity::Humidity,
        Quantity::FlowRate,
    ];

    /// The name the quantity is stored under.
    pub fn key(self) -> &'static str {
        match self {
            Quantity::Pm1 => "pm1",
            Quantity::Pm25 => "pm2_5",
            Quantity::Pm10 => "pm10",
            Quantity::Co => "co",
            Quantity::Co2 => "co2",
            Quantity::No2 => "no2",
            Quantity::Temperature => "temperature",
            Quantity::Humidity => "humidity",
            Quantity::FlowRate => "flow_rate",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Quantity::Pm1 => "PM1",
            Quantity::Pm25 => "PM2.5",
            Quantity::Pm10 => "PM10",
            Quantity::Co => "CO",
            Quantity::Co2 => "CO₂",
            Quantity::No2 => "NO₂",
            Quantity::Temperature => "Temperature",
            Quantity::Humidity => "Humidity",
            Quantity::FlowRate => "Flow rate",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|quantity| quantity.key() == key)
    }
}

/// How long a calibration lasts, as the person who adds it says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lasts {
    Days(u16),
    Months(u16),
    UntilNext,
}

impl Lasts {
    /// The longest time that a person can enter: ten years.
    const MOST_DAYS: u16 = 3650;
    const MOST_MONTHS: u16 = 120;

    pub fn label(self) -> String {
        match self {
            Lasts::Days(1) => "1 day".into(),
            Lasts::Days(days) => format!("{days} days"),
            Lasts::Months(1) => "1 month".into(),
            Lasts::Months(months) => format!("{months} months"),
            Lasts::UntilNext => "until the next one".into(),
        }
    }

    fn is_sensible(self) -> bool {
        match self {
            Lasts::Days(days) => (1..=Self::MOST_DAYS).contains(&days),
            Lasts::Months(months) => (1..=Self::MOST_MONTHS).contains(&months),
            Lasts::UntilNext => true,
        }
    }
}

/// One calibration of one device. A corrected reading is the reading times
/// `factor`, plus `offset`, in the unit that the device reports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Calibration {
    pub corrects: Quantity,
    pub factor: Decimal,
    pub offset: Decimal,
    pub valid_from: NaiveDate,
    pub lasts: Lasts,
    /// The day it ended before its time, as when the sensor was swapped.
    pub ended_early: Option<NaiveDate>,
    /// Off for one that was entered by mistake. It is kept, and never counts.
    pub counts: bool,
    /// How it was done, such as "Compared with a reference gas".
    pub method: String,
    pub done_by: String,
}

/// How a calibration stands on a given day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// It counts, until this day if it has an end.
    InForce { ends: Option<NaiveDate>, soon: bool },
    /// Its first day is still to come.
    NotYet,
    /// It ended, and no newer one has started.
    Ended { on: NaiveDate, early: bool },
    /// A newer one took its place on this day.
    Replaced { on: NaiveDate },
    /// It was entered by mistake.
    Mistake,
}

impl Calibration {
    /// The day it ends if nothing else happens.
    pub fn planned_end(&self) -> Option<NaiveDate> {
        match self.lasts {
            Lasts::Days(days) => self.valid_from.checked_add_days(Days::new(days.into())),
            Lasts::Months(months) => self
                .valid_from
                .checked_add_months(Months::new(months.into())),
            Lasts::UntilNext => None,
        }
    }

    /// The day it ends, early or not.
    pub fn end(&self) -> Option<NaiveDate> {
        match (self.planned_end(), self.ended_early) {
            (Some(planned), Some(early)) => Some(planned.min(early)),
            (planned, early) => planned.or(early),
        }
    }

    /// The day from which people are warned that it ends: 30 days before, or
    /// in the last quarter of one that is short.
    pub fn warning(&self) -> Option<NaiveDate> {
        let end = self.end()?;
        let quarter = (end - self.valid_from).num_days().max(0) / 4;
        end.checked_sub_days(Days::new(quarter.min(30).unsigned_abs()))
    }

    /// A reading with this calibration applied.
    pub fn correct(&self, reading: Decimal) -> Option<Decimal> {
        reading.checked_mul(self.factor)?.checked_add(self.offset)
    }

    /// The correction in short, such as `× 0.90 + 2`.
    pub fn formula(&self) -> String {
        if self.offset.is_zero() {
            format!("× {}", self.factor)
        } else if self.offset.is_sign_negative() {
            format!("× {} − {}", self.factor, self.offset.abs())
        } else {
            format!("× {} + {}", self.factor, self.offset)
        }
    }

    /// What stops this calibration from being saved on the day `today`.
    pub fn problems(&self, today: NaiveDate) -> Vec<FieldError> {
        let mut problems = Vec::new();
        let mut add = |field, message: &str| {
            problems.push(FieldError {
                field,
                message: message.into(),
            });
        };
        if self.factor <= Decimal::ZERO || self.factor > Decimal::from(1000) {
            add("factor", "Enter a number above 0 and up to 1000.");
        }
        if self.offset.abs() > Decimal::from(1_000_000) {
            add("offset", "Enter a number up to a million.");
        }
        // One day of room, as the person may be in a time zone ahead.
        let tomorrow = today.succ_opt().unwrap_or(today);
        if self.valid_from > tomorrow {
            add("valid_from", "This day is in the future.");
        } else if self.valid_from < NaiveDate::from_ymd_opt(1990, 1, 1).unwrap_or(NaiveDate::MIN) {
            add("valid_from", "Check the year.");
        }
        if !self.lasts.is_sensible() {
            add("lasts", "Enter at most 10 years, or leave it empty.");
        }
        if let Some(early) = self.ended_early {
            if early < self.valid_from {
                add("ended_early", "This day is before the calibration starts.");
            } else if early > tomorrow {
                add("ended_early", "This day is in the future.");
            } else if self.planned_end().is_some_and(|planned| early > planned) {
                add(
                    "ended_early",
                    "The calibration had already ended by this day.",
                );
            }
        }
        problems.extend(too_long([
            ("method", &self.method),
            ("done_by", &self.done_by),
        ]));
        problems
    }
}

/// The calibration that counts for a quantity on a day, out of all of one
/// device's. The latest one to start decides: when it has ended, none counts,
/// and not the one before it.
pub fn in_force<'a>(
    all: impl IntoIterator<Item = &'a Calibration>,
    quantity: Quantity,
    day: NaiveDate,
) -> Option<&'a Calibration> {
    latest(all, quantity, day).filter(|found| found.end().is_none_or(|end| day < end))
}

/// The last calibration of a quantity to start by a day, ended or not.
fn latest<'a>(
    all: impl IntoIterator<Item = &'a Calibration>,
    quantity: Quantity,
    day: NaiveDate,
) -> Option<&'a Calibration> {
    all.into_iter()
        .filter(|one| one.counts && one.corrects == quantity && one.valid_from <= day)
        .max_by_key(|one| one.valid_from)
}

/// How one of a device's calibrations stands on a day, next to all of them.
pub fn standing<'a>(
    one: &Calibration,
    all: impl IntoIterator<Item = &'a Calibration>,
    day: NaiveDate,
) -> Standing {
    if !one.counts {
        return Standing::Mistake;
    }
    if one.valid_from > day {
        return Standing::NotYet;
    }
    let next = all
        .into_iter()
        .filter(|other| other.counts && other.corrects == one.corrects)
        .map(|other| other.valid_from)
        .filter(|from| *from > one.valid_from && *from <= day)
        .min();
    if let Some(on) = next {
        return Standing::Replaced { on };
    }
    match one.end() {
        Some(on) if on <= day => Standing::Ended {
            on,
            early: one.ended_early == Some(on) && one.planned_end() != Some(on),
        },
        ends => Standing::InForce {
            ends,
            soon: one.warning().is_some_and(|warning| warning <= day),
        },
    }
}

/// A number as people type it, with a point or a comma for the decimals.
pub fn number(text: &str) -> Option<Decimal> {
    let text = text.trim().replace('−', "-");
    let text = if text.contains('.') {
        text
    } else {
        text.replacen(',', ".", 1)
    };
    let plain = text
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+'));
    if !plain || text.len() > 20 {
        return None;
    }
    text.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    fn calibration(from: &str, factor: &str, lasts: Lasts) -> Calibration {
        Calibration {
            corrects: Quantity::Pm25,
            factor: number(factor).unwrap(),
            offset: Decimal::ZERO,
            valid_from: day(from),
            lasts,
            ended_early: None,
            counts: true,
            method: String::new(),
            done_by: String::new(),
        }
    }

    /// Logger 014 of the document "Workbench shared records".
    #[test]
    fn a_reading_gets_the_calibration_of_its_own_day() {
        let all = [
            calibration("2027-03-29", "0.90", Lasts::Months(12)),
            calibration("2027-03-03", "0.82", Lasts::Months(12)),
        ];
        let corrected = |on: &str| {
            let found = in_force(&all, Quantity::Pm25, day(on))?;
            Some(
                found
                    .correct(Decimal::from(100))
                    .unwrap()
                    .normalize()
                    .to_string(),
            )
        };
        assert_eq!(corrected("2027-03-02"), None);
        assert_eq!(corrected("2027-03-03").as_deref(), Some("82"));
        assert_eq!(corrected("2027-03-12").as_deref(), Some("82"));
        assert_eq!(corrected("2027-03-28").as_deref(), Some("82"));
        assert_eq!(corrected("2027-03-29").as_deref(), Some("90"));
        assert_eq!(corrected("2027-04-05").as_deref(), Some("90"));
        assert!(in_force(&all, Quantity::Co, day("2027-04-05")).is_none());
    }

    #[test]
    fn an_ended_calibration_does_not_give_way_to_an_older_one() {
        let all = [
            calibration("2027-01-01", "0.82", Lasts::UntilNext),
            calibration("2027-03-01", "0.90", Lasts::Days(10)),
        ];
        assert!(in_force(&all, Quantity::Pm25, day("2027-03-10")).is_some());
        assert!(in_force(&all, Quantity::Pm25, day("2027-03-11")).is_none());
        let first = standing(&all[0], &all, day("2027-06-01"));
        assert_eq!(
            first,
            Standing::Replaced {
                on: day("2027-03-01")
            }
        );
        let second = standing(&all[1], &all, day("2027-06-01"));
        assert_eq!(
            second,
            Standing::Ended {
                on: day("2027-03-11"),
                early: false
            }
        );
    }

    #[test]
    fn a_swapped_sensor_ends_it_until_the_next_one() {
        let mut first = calibration("2027-01-01", "0.82", Lasts::Months(12));
        first.ended_early = Some(day("2027-04-06"));
        let mut all = vec![first];
        assert!(in_force(&all, Quantity::Pm25, day("2027-04-05")).is_some());
        assert!(in_force(&all, Quantity::Pm25, day("2027-04-06")).is_none());
        let ended = standing(&all[0], &all, day("2027-04-06"));
        assert_eq!(
            ended,
            Standing::Ended {
                on: day("2027-04-06"),
                early: true
            }
        );
        all.push(calibration("2027-04-10", "1.1", Lasts::Months(12)));
        assert!(in_force(&all, Quantity::Pm25, day("2027-04-09")).is_none());
        assert!(in_force(&all, Quantity::Pm25, day("2027-04-10")).is_some());
    }

    #[test]
    fn a_mistake_never_counts() {
        let mut wrong = calibration("2027-03-01", "9", Lasts::UntilNext);
        wrong.counts = false;
        let all = [calibration("2027-01-01", "0.82", Lasts::UntilNext), wrong];
        let found = in_force(&all, Quantity::Pm25, day("2027-06-01")).unwrap();
        assert_eq!(found.factor, number("0.82").unwrap());
        assert_eq!(
            standing(&all[1], &all, day("2027-06-01")),
            Standing::Mistake
        );
        let first = standing(&all[0], &all, day("2027-06-01"));
        assert_eq!(
            first,
            Standing::InForce {
                ends: None,
                soon: false
            }
        );
    }

    #[test]
    fn the_end_of_a_month_stays_in_its_month() {
        let one = calibration("2027-08-31", "1", Lasts::Months(6));
        assert_eq!(one.planned_end(), Some(day("2028-02-29")));
    }

    #[test]
    fn the_warning_comes_a_month_before_or_in_the_last_quarter() {
        let year = calibration("2027-04-09", "1", Lasts::Months(12));
        assert_eq!(year.warning(), Some(day("2028-03-10")));
        let soon = |on: &str| {
            matches!(
                standing(&year, [&year], day(on)),
                Standing::InForce { soon: true, .. }
            )
        };
        assert!(!soon("2028-03-09") && soon("2028-03-10"));
        let week = calibration("2027-04-09", "1", Lasts::Days(8));
        assert_eq!(week.warning(), Some(day("2027-04-15")));
        assert_eq!(
            calibration("2027-04-09", "1", Lasts::UntilNext).warning(),
            None
        );
    }

    #[test]
    fn numbers_are_read_with_a_point_or_a_comma() {
        for (typed, read) in [
            ("0.90", "0.90"),
            (" 0,985 ", "0.985"),
            ("-2", "-2"),
            ("−2.5", "-2.5"),
        ] {
            assert_eq!(number(typed).unwrap().to_string(), read);
        }
        for typed in [
            "",
            "x",
            "1.2.3",
            "1,234.5",
            "1e5",
            "0,9,1",
            "123456789012345678901",
        ] {
            assert_eq!(number(typed), None, "{typed}");
        }
    }

    #[test]
    fn what_cannot_be_right_is_refused() {
        let today = day("2027-04-09");
        let fields = |one: &Calibration| -> Vec<_> {
            one.problems(today)
                .iter()
                .map(|problem| problem.field)
                .collect()
        };
        let good = calibration("2027-04-10", "0.9", Lasts::Months(12));
        assert!(fields(&good).is_empty());
        for (from, factor, lasts, field) in [
            ("2027-04-11", "1", Lasts::UntilNext, "valid_from"),
            ("0027-04-09", "1", Lasts::UntilNext, "valid_from"),
            ("2027-04-09", "0", Lasts::UntilNext, "factor"),
            ("2027-04-09", "-1", Lasts::UntilNext, "factor"),
            ("2027-04-09", "1", Lasts::Months(0), "lasts"),
            ("2027-04-09", "1", Lasts::Days(4000), "lasts"),
        ] {
            assert_eq!(fields(&calibration(from, factor, lasts)), [field]);
        }
        let mut early = calibration("2027-02-01", "1", Lasts::Months(1));
        for on in ["2027-01-31", "2027-03-02", "2027-04-11"] {
            early.ended_early = Some(day(on));
            assert_eq!(fields(&early), ["ended_early"], "{on}");
        }
    }

    #[test]
    fn a_formula_shows_what_was_typed() {
        let mut one = calibration("2027-04-09", "0.90", Lasts::UntilNext);
        assert_eq!(one.formula(), "× 0.90");
        one.offset = number("-2.5").unwrap();
        assert_eq!(one.formula(), "× 0.90 − 2.5");
        one.offset = number("3").unwrap();
        assert_eq!(one.formula(), "× 0.90 + 3");
    }
}
