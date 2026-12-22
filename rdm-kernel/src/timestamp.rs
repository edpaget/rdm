//! A point in time, read and written in the one text form rdm's files and
//! JSON use.

use std::fmt;
use std::ops::{Add, Sub};
use std::str::FromStr;

use jiff::SignedDuration;
use jiff::civil::DateTime;
use jiff::tz::Offset;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A point in time, to the nanosecond.
///
/// A thin wrapper over [`jiff::Timestamp`] that keeps rdm's text form, which
/// is not jiff's own. A time is written as RFC 3339 in UTC, ending in `Z`,
/// with 0, 3, 6 or 9 fractional digits: the fewest that lose nothing, so
/// 120 ms is `.120` and never `.12`. [`Display`](fmt::Display) and
/// [`Serialize`] both write that form; an explicit precision (`{at:.3}`)
/// overrides the digit count, cutting what does not fit.
///
/// [`FromStr`] and [`Deserialize`] read it back, and are lenient about what a
/// person may have typed into a file: see
/// [`from_str`](Timestamp::from_str).
///
/// # Examples
///
/// ```
/// use rdm_kernel::Timestamp;
///
/// let at: Timestamp = "2026-7-1 16:30:05.12 +02:00".parse()?;
/// assert_eq!(at.to_string(), "2026-07-01T14:30:05.120Z");
/// assert_eq!(format!("{at:.0}"), "2026-07-01T14:30:05Z");
/// # Ok::<(), rdm_kernel::ParseTimestampError>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(jiff::Timestamp);

impl Timestamp {
    /// The current time.
    ///
    /// # Panics
    ///
    /// When the system clock is set outside the range of [`jiff::Timestamp`].
    #[must_use]
    pub fn now() -> Timestamp {
        Timestamp(jiff::Timestamp::now())
    }

    /// The same instant as jiff's type, for what this one does not offer.
    #[must_use]
    pub fn as_jiff(self) -> jiff::Timestamp {
        self.0
    }

    /// The [`Display`](fmt::Display) form with the offset written `+00:00`
    /// instead of `Z`, for the few places whose format has always used it.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::Timestamp;
    ///
    /// let at: Timestamp = "2026-07-01T14:30:05.120Z".parse()?;
    /// assert_eq!(at.to_numeric_offset_string(), "2026-07-01T14:30:05.120+00:00");
    /// # Ok::<(), rdm_kernel::ParseTimestampError>(())
    /// ```
    #[must_use]
    pub fn to_numeric_offset_string(self) -> String {
        let text = self.to_string();
        format!("{}+00:00", text.trim_end_matches('Z'))
    }
}

impl From<jiff::Timestamp> for Timestamp {
    fn from(at: jiff::Timestamp) -> Timestamp {
        Timestamp(at)
    }
}

impl From<Timestamp> for jiff::Timestamp {
    fn from(at: Timestamp) -> jiff::Timestamp {
        at.0
    }
}

/// The time `duration` after this one.
///
/// # Panics
///
/// When the result is outside the range of [`jiff::Timestamp`], whose latest
/// instant is `9999-12-30T22:00:00.999999999Z`.
impl Add<SignedDuration> for Timestamp {
    type Output = Timestamp;

    fn add(self, duration: SignedDuration) -> Timestamp {
        Timestamp(self.0 + duration)
    }
}

/// The time `duration` before this one.
///
/// # Panics
///
/// When the result is outside the range of [`jiff::Timestamp`].
impl Sub<SignedDuration> for Timestamp {
    type Output = Timestamp;

    fn sub(self, duration: SignedDuration) -> Timestamp {
        Timestamp(self.0 - duration)
    }
}

/// The time from `earlier` to this one, negative when this one comes first.
impl Sub for Timestamp {
    type Output = SignedDuration;

    fn sub(self, earlier: Timestamp) -> SignedDuration {
        self.0 - earlier.0
    }
}

impl fmt::Display for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let digits = f.precision().unwrap_or(match self.0.subsec_nanosecond() {
            0 => 0,
            n if n % 1_000_000 == 0 => 3,
            n if n % 1_000 == 0 => 6,
            _ => 9,
        });
        write!(f, "{:.digits$}", self.0)
    }
}

impl Serialize for Timestamp {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Timestamp {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Timestamp, D::Error> {
        let raw = String::deserialize(deserializer)?;
        raw.parse().map_err(serde::de::Error::custom)
    }
}

impl FromStr for Timestamp {
    type Err = ParseTimestampError;

    /// Reads an RFC 3339 time, and the hand-written variations on it that
    /// rdm has always read.
    ///
    /// Beyond RFC 3339, a number may lack its leading zeros or have spaces
    /// around it, the separator may be a space, the offset may be ` UTC`, have
    /// a space before it or lack its colon, and a fraction may have any number
    /// of digits, of which nine are kept. A leap second (`:60`) is read as
    /// `:59`. The date, the time with its seconds, and the offset are all
    /// required.
    ///
    /// # Errors
    ///
    /// [`ParseTimestampError`] when the text is anything else, or names a time
    /// that does not exist or is out of range.
    fn from_str(raw: &str) -> Result<Timestamp, ParseTimestampError> {
        read(raw).map(Timestamp).ok_or_else(|| ParseTimestampError {
            value: raw.to_string(),
        })
    }
}

/// Text that is not a time [`Timestamp`] reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseTimestampError {
    value: String,
}

impl fmt::Display for ParseTimestampError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "invalid timestamp '{}': expected an RFC 3339 time such as 2026-07-01T14:30:05Z",
            self.value
        )
    }
}

impl std::error::Error for ParseTimestampError {}

/// Reads `raw` whole, or not at all.
fn read(raw: &str) -> Option<jiff::Timestamp> {
    let mut text = Reader(raw);
    let year = text.number(4)?;
    text.separator('-')?;
    let month = text.number(2)?;
    text.separator('-')?;
    let day = text.number(2)?;
    text.0 = text.0.strip_prefix(['T', 't', ' '])?;
    let hour = text.number(2)?;
    text.separator(':')?;
    let minute = text.number(2)?;
    text.separator(':')?;
    let second = match text.number(2)? {
        // jiff has no leap seconds.
        60 => 59,
        second => second,
    };
    let nanosecond = text.fraction()?;
    let offset = text.offset()?;
    if !text.0.trim_start().is_empty() {
        return None;
    }
    let local = DateTime::new(year, month, day, hour, minute, second, nanosecond).ok()?;
    offset.to_timestamp(local).ok()
}

/// The part of a time's text still to be read.
struct Reader<'a>(&'a str);

impl Reader<'_> {
    /// A number of at most `max_digits` digits, after any whitespace.
    fn number<N: FromStr>(&mut self, max_digits: usize) -> Option<N> {
        self.0 = self.0.trim_start();
        let digits = self
            .0
            .bytes()
            .take(max_digits)
            .take_while(u8::is_ascii_digit)
            .count();
        let (number, rest) = self.0.split_at(digits);
        self.0 = rest;
        number.parse().ok()
    }

    /// The character `separator`, after any whitespace.
    fn separator(&mut self, separator: char) -> Option<()> {
        self.0 = self.0.trim_start().strip_prefix(separator)?;
        Some(())
    }

    /// The nanoseconds of an optional `.` fraction, cut to nine digits.
    fn fraction(&mut self) -> Option<i32> {
        let Some(rest) = self.0.strip_prefix('.') else {
            return Some(0);
        };
        self.0 = rest.trim_start_matches(|c: char| c.is_ascii_digit());
        let digits = &rest[..rest.len() - self.0.len()];
        if digits.is_empty() {
            return None;
        }
        format!("{digits:0<9}")[..9].parse().ok()
    }

    /// `Z`, `UTC`, or a signed offset of at most 23:59, after any
    /// whitespace.
    fn offset(&mut self) -> Option<Offset> {
        self.0 = self.0.trim_start();
        if let Some(rest) = self.0.strip_prefix(['Z', 'z']) {
            self.0 = rest;
            return Some(Offset::UTC);
        }
        if let Some((zone, rest)) = self.0.split_at_checked(3)
            && zone.eq_ignore_ascii_case("UTC")
        {
            self.0 = rest;
            return Some(Offset::UTC);
        }
        let sign = if self.0.starts_with('+') { 1 } else { -1 };
        self.0 = self.0.strip_prefix(['+', '-', '\u{2212}'])?;
        let hours = self.two_digits()?;
        self.0 = self
            .0
            .trim_start_matches(|c: char| c == ':' || c.is_whitespace());
        let minutes = self.two_digits()?;
        if hours > 23 || minutes > 59 {
            return None;
        }
        Offset::from_seconds(sign * (hours * 60 + minutes) * 60).ok()
    }

    /// A number of exactly two digits.
    fn two_digits(&mut self) -> Option<i32> {
        let (number, rest) = self.0.split_at_checked(2)?;
        self.0 = rest;
        let digits = number.bytes().all(|byte| byte.is_ascii_digit());
        digits.then(|| number.parse().ok()).flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(raw: &str) -> Timestamp {
        raw.parse().unwrap_or_else(|err| panic!("{err}"))
    }

    /// The time 2026-07-01T14:30:05Z plus `nanos`.
    fn with_nanos(nanos: i64) -> Timestamp {
        at("2026-07-01T14:30:05Z") + SignedDuration::from_nanos(nanos)
    }

    #[test]
    fn a_time_is_written_with_the_fewest_of_0_3_6_or_9_digits() {
        for (nanos, text) in [
            (0, "2026-07-01T14:30:05Z"),
            (100_000_000, "2026-07-01T14:30:05.100Z"),
            (120_000_000, "2026-07-01T14:30:05.120Z"),
            (1_000_000, "2026-07-01T14:30:05.001Z"),
            (123_400_000, "2026-07-01T14:30:05.123400Z"),
            (1_000, "2026-07-01T14:30:05.000001Z"),
            (123_456_700, "2026-07-01T14:30:05.123456700Z"),
            (1, "2026-07-01T14:30:05.000000001Z"),
        ] {
            let time = with_nanos(nanos);
            assert_eq!(time.to_string(), text);
            assert_eq!(at(text), time);
            assert_eq!(time.to_numeric_offset_string(), text.replace('Z', "+00:00"));
            let json = serde_json::to_string(&time).unwrap();
            assert_eq!(json, format!("\"{text}\""));
            assert_eq!(serde_json::from_str::<Timestamp>(&json).unwrap(), time);
        }
    }

    #[test]
    fn an_explicit_precision_pads_or_cuts_the_fraction() {
        let time = with_nanos(999_999_999);
        assert_eq!(format!("{time:.0}"), "2026-07-01T14:30:05Z");
        assert_eq!(format!("{time:.3}"), "2026-07-01T14:30:05.999Z");
        assert_eq!(format!("{:.3}", with_nanos(0)), "2026-07-01T14:30:05.000Z");
    }

    #[test]
    fn a_time_before_1970_is_written_and_cut_like_any_other() {
        let time = at("1969-12-31T23:59:58.120Z");
        assert!(time < Timestamp::default());
        assert_eq!(time.to_string(), "1969-12-31T23:59:58.120Z");
        assert_eq!(format!("{time:.0}"), "1969-12-31T23:59:58Z");
        assert_eq!(Timestamp::default().to_string(), "1970-01-01T00:00:00Z");
    }

    #[test]
    fn hand_written_forms_are_read() {
        for (raw, text) in [
            // RFC 3339.
            ("2026-07-01t14:30:05z", "2026-07-01T14:30:05Z"),
            ("2026-07-01 14:30:05Z", "2026-07-01T14:30:05Z"),
            ("2026-07-01T14:30:05+02:00", "2026-07-01T12:30:05Z"),
            ("2026-07-01T14:30:05-00:00", "2026-07-01T14:30:05Z"),
            ("2026-07-01T14:30:05-23:59", "2026-07-02T14:29:05Z"),
            // An offset without its colon, or apart from the time.
            ("2026-07-01T14:30:05+0200", "2026-07-01T12:30:05Z"),
            ("2026-07-01T14:30:05 +02:00", "2026-07-01T12:30:05Z"),
            ("2026-07-01T14:30:05+02 00", "2026-07-01T12:30:05Z"),
            ("2026-07-01T14:30:05 UTC", "2026-07-01T14:30:05Z"),
            ("2026-07-01T14:30:05utc", "2026-07-01T14:30:05Z"),
            // A Unicode minus.
            ("2026-07-01T14:30:05\u{2212}02:00", "2026-07-01T16:30:05Z"),
            // Numbers without their leading zeros, and spaces around parts.
            ("2026-7-1T4:3:5Z", "2026-07-01T04:03:05Z"),
            (" 2026 - 07 - 01  14 : 30 : 05 Z ", "2026-07-01T14:30:05Z"),
            // More digits than a nanosecond has.
            (
                "2026-07-01T14:30:05.1234567899Z",
                "2026-07-01T14:30:05.123456789Z",
            ),
            // A leap second, which jiff does not have.
            ("2026-06-30T23:59:60Z", "2026-06-30T23:59:59Z"),
        ] {
            assert_eq!(at(raw).to_string(), text, "{raw:?}");
        }
    }

    #[test]
    fn anything_else_is_refused() {
        for raw in [
            "",
            "yesterday",
            // A part missing.
            "2026-07-01",
            "2026-07-01T14:30Z",
            "2026-07-01T14:30:05",
            "2026-07-01T14:30:05.Z",
            "2026-07-01T14:30:05+02",
            // Out of range.
            "2026-02-30T14:30:05Z",
            "2026-07-01T24:00:00Z",
            "2026-07-01T14:30:61Z",
            "2026-07-01T14:30:05+24:00",
            "2026-07-01T14:30:05+02:60",
            "9999-12-31T00:00:00Z",
            // ISO 8601, but not RFC 3339.
            "20260701T143005Z",
            "2026-07-01T14:30:05,12Z",
            "2026-07-01T14:30:05Z[UTC]",
            // Signed and five-digit years.
            "+2026-07-01T14:30:05Z",
            "-2026-07-01T14:30:05Z",
            "+002026-07-01T14:30:05Z",
            "12026-07-01T14:30:05Z",
            // Text after the time, or that is not ASCII.
            "2026-07-01T14:30:05Z tomorrow",
            "2026-07-01T14:30:05 é",
        ] {
            assert!(raw.parse::<Timestamp>().is_err(), "{raw:?}");
        }
    }

    #[test]
    fn a_refusal_names_the_value_and_the_expected_form() {
        let message =
            "invalid timestamp 'yesterday': expected an RFC 3339 time such as 2026-07-01T14:30:05Z";
        assert_eq!(
            "yesterday".parse::<Timestamp>().unwrap_err().to_string(),
            message
        );
        let err = serde_json::from_str::<Timestamp>("\"yesterday\"").unwrap_err();
        assert!(err.to_string().starts_with(message), "{err}");
    }

    #[test]
    fn arithmetic_is_in_signed_durations() {
        let (start, end) = (with_nanos(0), with_nanos(1_999_900_000));
        assert_eq!((end - start).as_millis(), 1_999);
        assert_eq!((start - end).as_millis(), -1_999);
        assert_eq!(end - (end - start), start);
        assert_eq!(start + (end - start), end);
        assert!(start < end);
    }
}
