use chrono::{DateTime, Utc};
use serde::{de::Visitor, Deserialize, Serialize};

use crate::types::serde_timestamp;

/// A range of time, before some date (for example a time before a restrictions
/// will be lifted from a member of a chat).
///
/// The wire representation is whole Unix seconds with `0` as the
/// [`Forever`](UntilDate::Forever) sentinel. Representable domain and
/// normalization, separately for public construction and wire decoding:
///
/// - `Forever` <-> `0` round-trips exactly; the established wire representation
///   of the sentinel is not changed by this contract.
/// - `Date(dt)` with `dt` at a whole second whose timestamp is nonzero (and
///   inside Chrono's representable `DateTime` range) round-trips exactly.
/// - `Date` at the Unix epoch serializes to `0` and therefore decodes back as
///   `Forever`: epoch is *canonicalized*, not round-tripped. Public
///   construction of `Date(epoch)` is possible but does not survive a wire
///   round trip as `Date`.
/// - Subsecond parts are truncated to whole seconds (`DateTime::timestamp`,
///   i.e. floored) on serialization, on both sides of the epoch.
/// - Decoding rejects timestamps outside the representable `DateTime` range
///   (including `i64` extremes) and unsigned values above `i64::MAX`.
#[derive(Copy, Clone, Debug, Eq, Hash, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(with = "i64"))]
pub enum UntilDate {
    /// The range is bound by a given date and time. See the enum-level
    /// contract for epoch/subsecond normalization on the wire.
    Date(DateTime<Utc>),
    /// There is no end date, the range is unbounded. Wire value `0`.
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
    fn representable_values_round_trip_exactly() {
        for value in [
            UntilDate::Forever,
            UntilDate::Date(Utc.timestamp_opt(-62_167_219_200, 0).unwrap()),
            UntilDate::Date(Utc.timestamp_opt(-1, 0).unwrap()),
            UntilDate::Date(Utc.timestamp_opt(1, 0).unwrap()),
            UntilDate::Date(Utc.timestamp_opt(253_402_300_799, 0).unwrap()),
        ] {
            let encoded = serde_json::to_string(&value).unwrap();
            assert_eq!(serde_json::from_str::<UntilDate>(&encoded).unwrap(), value, "{encoded}");
            let bytes = serde_cbor::to_vec(&value).unwrap();
            assert_eq!(serde_cbor::from_slice::<UntilDate>(&bytes).unwrap(), value, "{encoded}");
        }
    }

    #[test]
    fn epoch_date_canonicalizes_to_forever_on_the_wire() {
        // Negative control for the sentinel policy: `Date(epoch)` cannot
        // be distinguished from `Forever` on the wire, so it canonicalizes
        // to `Forever` — documented normalization, not exact round-trip.
        let epoch = UntilDate::Date(Utc.timestamp_opt(0, 0).unwrap());
        assert_eq!(serde_json::to_string(&epoch).unwrap(), "0");
        assert_eq!(serde_json::from_str::<UntilDate>("0").unwrap(), UntilDate::Forever);

        let bytes = serde_cbor::to_vec(&epoch).unwrap();
        assert_eq!(serde_cbor::from_slice::<UntilDate>(&bytes).unwrap(), UntilDate::Forever);
        assert_eq!(
            serde_cbor::from_slice::<UntilDate>(&serde_cbor::to_vec(&0_i64).unwrap()).unwrap(),
            UntilDate::Forever
        );
    }

    #[test]
    fn subsecond_parts_truncate_to_whole_seconds_on_both_sides_of_zero() {
        // Positive: +1.5s encodes as 1.
        let after = UntilDate::Date(Utc.timestamp_opt(1, 500_000_000).unwrap());
        assert_eq!(serde_json::to_string(&after).unwrap(), "1");
        assert_eq!(
            serde_json::from_str::<UntilDate>("1").unwrap(),
            UntilDate::Date(Utc.timestamp_opt(1, 0).unwrap())
        );

        // Negative: -0.5s (1969-12-31T23:59:59.5Z) floors to -1.
        let before = UntilDate::Date(Utc.timestamp_opt(-1, 500_000_000).unwrap());
        assert_eq!(serde_json::to_string(&before).unwrap(), "-1");
        assert_eq!(
            serde_json::from_str::<UntilDate>("-1").unwrap(),
            UntilDate::Date(Utc.timestamp_opt(-1, 0).unwrap())
        );

        let bytes = serde_cbor::to_vec(&before).unwrap();
        assert_eq!(
            serde_cbor::from_slice::<UntilDate>(&bytes).unwrap(),
            UntilDate::Date(Utc.timestamp_opt(-1, 0).unwrap())
        );
    }

    #[test]
    fn out_of_chrono_range_timestamps_are_rejected() {
        for wire in ["9223372036854775807", "-9223372036854775808"] {
            assert!(serde_json::from_str::<UntilDate>(wire).is_err(), "{wire}");
        }
    }
}
