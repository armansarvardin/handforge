//! Time handling: the clock port and weekly release slots.
//!
//! Slots are wall-clock times in an IANA time zone, converted to instants with
//! jiff's compatible disambiguation, so daylight-saving changes never move a
//! release away from its local hour.

use std::fmt;

use jiff::civil::{Date, DateTime, Time};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

/// The first slot is the earliest one at least this long after init.
pub const FIRST_SLOT_MIN_DELAY: SignedDuration = SignedDuration::from_hours(5 * 24);

/// One week.
pub const WEEK: SignedDuration = SignedDuration::from_hours(7 * 24);

/// One day.
pub const DAY: SignedDuration = SignedDuration::from_hours(24);

/// The clock port. The CLI's implementation honors `HANDFORGE_NOW`.
pub trait Clock {
    fn now(&self) -> Timestamp;
}

/// A clock that always returns the same instant (tests, `HANDFORGE_NOW`).
#[derive(Debug, Clone, Copy)]
pub struct FixedClock(pub Timestamp);

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        self.0
    }
}

/// Parses the `HANDFORGE_NOW` override (RFC 3339). `None` and empty mean "no override".
pub fn parse_now_override(value: Option<&str>) -> Result<Option<Timestamp>, String> {
    match value.map(str::trim) {
        None | Some("") => Ok(None),
        Some(v) => v.parse::<Timestamp>().map(Some).map_err(|e| {
            format!("HANDFORGE_NOW must be an RFC 3339 timestamp like 2027-01-02T10:00:00Z ({e})")
        }),
    }
}

/// A day of the week, spelled `mon` … `sun` in configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Weekday {
    Mon,
    Tue,
    Wed,
    Thu,
    Fri,
    Sat,
    Sun,
}

impl Weekday {
    pub const ALLOWED: &'static [&'static str] = &["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

    pub fn parse(s: &str) -> Option<Weekday> {
        Some(match s.to_ascii_lowercase().as_str() {
            "mon" | "monday" => Weekday::Mon,
            "tue" | "tuesday" => Weekday::Tue,
            "wed" | "wednesday" => Weekday::Wed,
            "thu" | "thursday" => Weekday::Thu,
            "fri" | "friday" => Weekday::Fri,
            "sat" | "saturday" => Weekday::Sat,
            "sun" | "sunday" => Weekday::Sun,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        Self::ALLOWED[self.monday_zero() as usize]
    }

    fn monday_zero(self) -> i8 {
        match self {
            Weekday::Mon => 0,
            Weekday::Tue => 1,
            Weekday::Wed => 2,
            Weekday::Thu => 3,
            Weekday::Fri => 4,
            Weekday::Sat => 5,
            Weekday::Sun => 6,
        }
    }

    fn to_jiff(self) -> jiff::civil::Weekday {
        jiff::civil::Weekday::from_monday_zero_offset(self.monday_zero()).expect("0..=6")
    }
}

impl fmt::Display for Weekday {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A weekly release schedule in a time zone.
#[derive(Debug, Clone)]
pub struct Schedule {
    pub tz: TimeZone,
    pub weekday: Weekday,
    pub time: Time,
}

impl Schedule {
    pub fn new(tz: TimeZone, weekday: Weekday, time: Time) -> Schedule {
        Schedule { tz, weekday, time }
    }

    /// Looks up an IANA zone name.
    pub fn in_zone(zone: &str, weekday: Weekday, time: Time) -> Result<Schedule, String> {
        let tz = TimeZone::get(zone).map_err(|e| format!("unknown time zone `{zone}`: {e}"))?;
        Ok(Schedule::new(tz, weekday, time))
    }

    fn slot_on(&self, date: Date) -> Timestamp {
        let dt = DateTime::from_parts(date, self.time);
        self.tz
            .to_timestamp(dt)
            .expect("slot datetime within the supported range")
    }

    /// The local date of an instant in this schedule's zone.
    pub fn local_date(&self, t: Timestamp) -> Date {
        self.tz.to_datetime(t).date()
    }

    /// The earliest slot at or after `t`.
    pub fn slot_at_or_after(&self, t: Timestamp) -> Timestamp {
        let date = self.local_date(t);
        let target = self.weekday.to_jiff();
        let mut d = date;
        // At most 8 iterations: walk forward to the weekday, then maybe one more week.
        for _ in 0..15 {
            if d.weekday() == target {
                let slot = self.slot_on(d);
                if slot >= t {
                    return slot;
                }
            }
            d = d.tomorrow().expect("date in range");
        }
        unreachable!("a weekday occurs within 15 days")
    }

    /// The first slot strictly after `t`.
    pub fn slot_after(&self, t: Timestamp) -> Timestamp {
        let s = self.slot_at_or_after(t);
        if s > t {
            s
        } else {
            self.slot_at_or_after(
                t.checked_add(SignedDuration::from_secs(1))
                    .expect("in range"),
            )
        }
    }

    /// The first slot used for a workspace initialized at `init`.
    pub fn first_slot(&self, init: Timestamp) -> Timestamp {
        self.slot_at_or_after(init.checked_add(FIRST_SLOT_MIN_DELAY).expect("in range"))
    }

    /// Every slot from the first slot after `init`, strictly after `after` (if any),
    /// up to and including `until`.
    pub fn slots(
        &self,
        init: Timestamp,
        after: Option<Timestamp>,
        until: Timestamp,
    ) -> Vec<Timestamp> {
        let first = self.first_slot(init);
        let mut cur = match after {
            Some(a) if a >= first => self.slot_after(a),
            _ => first,
        };
        let mut out = Vec::new();
        while cur <= until {
            out.push(cur);
            cur = self.slot_after(cur);
        }
        out
    }

    /// The next `n` slots strictly after `t`, never before the first slot.
    pub fn upcoming(&self, init: Timestamp, t: Timestamp, n: usize) -> Vec<Timestamp> {
        let first = self.first_slot(init);
        let mut cur = if t < first { first } else { self.slot_after(t) };
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            out.push(cur);
            cur = self.slot_after(cur);
        }
        out
    }

    /// Formats an instant in this zone as `Mon 2027-01-11 09:00`.
    pub fn format_local(&self, t: Timestamp) -> String {
        let dt = self.tz.to_datetime(t);
        let wd = Weekday::ALLOWED[dt.weekday().to_monday_zero_offset() as usize];
        let mut wd = wd.to_string();
        if let Some(f) = wd.get_mut(0..1) {
            f.make_ascii_uppercase();
        }
        format!(
            "{wd} {:04}-{:02}-{:02} {:02}:{:02}",
            dt.year(),
            dt.month(),
            dt.day(),
            dt.hour(),
            dt.minute()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ts(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    fn utc_monday_nine() -> Schedule {
        Schedule::in_zone("UTC", Weekday::Mon, Time::constant(9, 0, 0, 0)).unwrap()
    }

    #[test]
    fn init_on_saturday() {
        // Scenario: Init on a Saturday — first slot Monday 2027-01-11 09:00, then weekly.
        let s = utc_monday_nine();
        let init = ts("2027-01-02T10:00:00Z");
        assert_eq!(s.first_slot(init), ts("2027-01-11T09:00:00Z"));
        let slots = s.slots(init, None, ts("2027-01-25T09:00:00Z"));
        assert_eq!(
            slots,
            vec![
                ts("2027-01-11T09:00:00Z"),
                ts("2027-01-18T09:00:00Z"),
                ts("2027-01-25T09:00:00Z")
            ]
        );
    }

    #[test]
    fn init_on_tuesday() {
        // Scenario: Init on a Tuesday — first slot Monday 2027-01-11 09:00.
        let s = utc_monday_nine();
        assert_eq!(
            s.first_slot(ts("2027-01-05T10:00:00Z")),
            ts("2027-01-11T09:00:00Z")
        );
    }

    #[test]
    fn init_exactly_five_days_before_a_slot() {
        let s = utc_monday_nine();
        // Wednesday 09:00 + 5 days = Monday 09:00, which counts ("at least five days").
        assert_eq!(
            s.first_slot(ts("2027-01-06T09:00:00Z")),
            ts("2027-01-11T09:00:00Z")
        );
        assert_eq!(
            s.first_slot(ts("2027-01-06T09:00:01Z")),
            ts("2027-01-18T09:00:00Z")
        );
    }

    #[test]
    fn berlin_dst() {
        // Scenario: Release across a DST change (summer time starts 2027-03-28).
        let s =
            Schedule::in_zone("Europe/Berlin", Weekday::Mon, Time::constant(9, 0, 0, 0)).unwrap();
        let init = ts("2027-03-01T10:00:00Z");
        let slots = s.slots(
            init,
            Some(ts("2027-03-21T00:00:00Z")),
            ts("2027-03-30T00:00:00Z"),
        );
        assert_eq!(
            slots,
            vec![ts("2027-03-22T08:00:00Z"), ts("2027-03-29T07:00:00Z")]
        );
        assert_eq!(s.format_local(slots[1]), "Mon 2027-03-29 09:00");
    }

    #[test]
    fn slots_after_last_processed() {
        let s = utc_monday_nine();
        let init = ts("2027-01-02T10:00:00Z");
        let slots = s.slots(
            init,
            Some(ts("2027-01-11T09:00:00Z")),
            ts("2027-01-18T09:00:00Z"),
        );
        assert_eq!(slots, vec![ts("2027-01-18T09:00:00Z")]);
        assert!(s.slots(init, None, ts("2027-01-11T08:59:59Z")).is_empty());
    }

    #[test]
    fn upcoming_slots() {
        let s = utc_monday_nine();
        let init = ts("2027-01-02T10:00:00Z");
        assert_eq!(
            s.upcoming(init, ts("2027-01-03T00:00:00Z"), 2)[0],
            ts("2027-01-11T09:00:00Z")
        );
        assert_eq!(
            s.upcoming(init, ts("2027-01-14T00:00:00Z"), 1)[0],
            ts("2027-01-18T09:00:00Z")
        );
    }

    #[test]
    fn now_override() {
        assert_eq!(parse_now_override(None).unwrap(), None);
        assert_eq!(parse_now_override(Some("")).unwrap(), None);
        assert_eq!(
            parse_now_override(Some("2027-01-02T10:00:00Z")).unwrap(),
            Some(ts("2027-01-02T10:00:00Z"))
        );
        assert!(parse_now_override(Some("tomorrow")).is_err());
        assert_eq!(
            FixedClock(ts("2027-01-02T10:00:00Z")).now(),
            ts("2027-01-02T10:00:00Z")
        );
    }

    #[test]
    fn weekday_parse() {
        assert_eq!(Weekday::parse("sat"), Some(Weekday::Sat));
        assert_eq!(Weekday::parse("Monday"), Some(Weekday::Mon));
        assert_eq!(Weekday::parse("funday"), None);
        assert_eq!(Weekday::Sun.as_str(), "sun");
    }
}
