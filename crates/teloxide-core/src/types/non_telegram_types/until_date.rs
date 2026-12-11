use chrono::{DateTime, Utc};
use serde::{de::Visitor, Deserialize, Serialize};

use crate::types::serde_timestamp;

/// A range of time, before some date (for example a time before a restrictions
/// will be lifted from a member of a chat).
///
/// The wire representation is whole Unix seconds, with `0` reserved for
/// [`Forever`](UntilDate::Forever). Rust code can construct a
/// [`Date`](UntilDate::Date) at the epoch, but it serializes to `0` and decodes
/// as `Forever`.
///
/// Serialization drops fractions of a second by using [`DateTime::timestamp`],
/// including before the epoch (e.g. −0.5 seconds encodes as `-1`). A date
/// within the first second after the epoch also encodes as `0`. Dates at
/// whole, nonzero seconds round-trip exactly when representable in Chrono.
/// Decoding rejects integers outside Chrono's range, including unsigned
/// integers above `i64::MAX`.
#[derive(Copy, Clone, Debug, Eq, Hash, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(with = "i64"))]
pub enum UntilDate {
    /// The range is bound by a given date and time.
    Date(DateTime<Utc>),
    /// There is no end date, the range is unbounded.
    Forever,
}

impl<'de> Deserialize<'de> for UntilDate {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct UntilDateVisitor;

        impl Visitor<'_> for UntilDateVisitor {
            type Value = UntilDate;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("an integer representing a UNIX timestamp or a 0")
            }

            fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                match v {
                    0 => Ok(UntilDate::Forever),
                    timestamp => serde_timestamp(timestamp).map(UntilDate::Date),
                }
            }

            fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                let timestamp = i64::try_from(v).map_err(|_| {
                    E::custom("timestamp does not fit into a signed 64-bit integer")
                })?;
                self.visit_i64(timestamp)
            }
        }

        deserializer.deserialize_i64(UntilDateVisitor)
    }
}

impl Serialize for UntilDate {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_i64(match self {
            UntilDate::Date(dt) => dt.timestamp(),
            UntilDate::Forever => 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    fn decode_u64(value: u64) -> Result<UntilDate, serde::de::value::Error> {
        let deserializer = serde::de::value::U64Deserializer::<serde::de::value::Error>::new(value);
        UntilDate::deserialize(deserializer)
    }

    #[test]
    fn unsigned_visitor_keeps_zero_forever_and_valid_timestamps() {
        assert_eq!(decode_u64(0).unwrap(), UntilDate::Forever);
        assert_eq!(
            decode_u64(1_620_000_000).unwrap(),
            UntilDate::Date(Utc.timestamp_opt(1_620_000_000, 0).unwrap())
        );
        assert_eq!(decode_u64(i64::MAX as u64).unwrap_err().to_string(), "invalid timestump");
    }

    #[test]
    fn unsigned_visitor_rejects_values_above_i64_max_without_wrapping() {
        for value in [i64::MAX as u64 + 1, u64::MAX] {
            let error = decode_u64(value).unwrap_err();
            assert_eq!(
                error.to_string(),
                "timestamp does not fit into a signed 64-bit integer",
                "{value}"
            );
        }
    }

    #[test]
    fn json_keeps_zero_and_valid_timestamps_and_rejects_overflow() {
        assert_eq!(serde_json::from_str::<UntilDate>("0").unwrap(), UntilDate::Forever);
        assert_eq!(
            serde_json::from_str::<UntilDate>("1620000000").unwrap(),
            UntilDate::Date(Utc.timestamp_opt(1_620_000_000, 0).unwrap())
        );
        assert!(serde_json::from_str::<UntilDate>("18446744073709551615").is_err());
        assert!(serde_json::from_str::<UntilDate>("-1").is_ok());
    }

    #[test]
    fn serialization_keeps_the_wire_representation() {
        assert_eq!(serde_json::to_string(&UntilDate::Forever).unwrap(), "0");
        assert_eq!(
            serde_json::to_string(&UntilDate::Date(Utc.timestamp_opt(1_620_000_000, 0).unwrap()))
                .unwrap(),
            "1620000000"
        );
    }

    #[test]
    fn wire_round_trips_the_representable_whole_seconds() {
        for seconds in [
            DateTime::<Utc>::MIN_UTC.timestamp(),
            -62_167_219_200,
            -1,
            1,
            253_402_300_799,
            DateTime::<Utc>::MAX_UTC.timestamp(),
        ] {
            let date = UntilDate::Date(Utc.timestamp_opt(seconds, 0).unwrap());
            let wire = seconds.to_string();
            assert_eq!(serde_json::to_string(&date).unwrap(), wire);
            assert_eq!(serde_json::from_str::<UntilDate>(&wire).unwrap(), date);
        }
    }

    #[test]
    fn epoch_and_fractional_dates_have_explicit_wire_normalization() {
        for (seconds, nanos, expected) in
            [(0, 0, 0), (0, 500_000_000, 0), (1, 500_000_000, 1), (-1, 500_000_000, -1)]
        {
            let date = UntilDate::Date(Utc.timestamp_opt(seconds, nanos).unwrap());
            let wire = expected.to_string();
            assert_eq!(serde_json::to_string(&date).unwrap(), wire);
            let normalized = if expected == 0 {
                UntilDate::Forever
            } else {
                UntilDate::Date(Utc.timestamp_opt(expected, 0).unwrap())
            };
            assert_eq!(serde_json::from_str::<UntilDate>(&wire).unwrap(), normalized);
        }
    }

    #[test]
    fn wire_rejects_seconds_just_outside_chrono_range() {
        for seconds in [
            DateTime::<Utc>::MIN_UTC.timestamp() - 1,
            DateTime::<Utc>::MAX_UTC.timestamp() + 1,
            i64::MIN,
            i64::MAX,
        ] {
            assert!(serde_json::from_str::<UntilDate>(&seconds.to_string()).is_err());
        }
    }
}
