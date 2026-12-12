#![cfg(feature = "cbor-serializer")]

use chrono::{DateTime, TimeZone, Utc};
use serde_cbor::{from_slice, to_vec, Value as CborValue};
use teloxide::types::UntilDate;

fn date(timestamp: i64) -> UntilDate {
    UntilDate::Date(Utc.timestamp_opt(timestamp, 0).unwrap())
}

#[test]
fn cbor_decodes_zero_as_forever_and_round_trips_dates() {
    let wire = serde_cbor::to_vec(&0u64).unwrap();
    assert_eq!(serde_cbor::from_slice::<UntilDate>(&wire).unwrap(), UntilDate::Forever);

    let until = date(1_620_000_000);
    let wire = serde_cbor::to_vec(&until).unwrap();
    assert_eq!(
        serde_cbor::from_slice::<CborValue>(&wire).unwrap(),
        CborValue::Integer(1_620_000_000)
    );
    assert_eq!(serde_cbor::from_slice::<UntilDate>(&wire).unwrap(), until);
}

#[test]
fn cbor_accepts_unsigned_timestamps_that_fit_i64() {
    for timestamp in [1u64, u64::from(u32::MAX), i64::MAX as u64] {
        let wire = serde_cbor::to_vec(&timestamp).unwrap();
        let decoded = serde_cbor::from_slice::<UntilDate>(&wire);

        if timestamp == i64::MAX as u64 {
            assert!(decoded.is_err(), "out-of-chrono-range timestamp must be rejected");
        } else {
            assert_eq!(decoded.unwrap(), date(timestamp as i64));
        }
    }
}

#[test]
fn cbor_never_wraps_unsigned_timestamps_above_i64_max() {
    for timestamp in [i64::MAX as u64 + 1, u64::MAX] {
        let wire = serde_cbor::to_vec(&timestamp).unwrap();
        let decoded = serde_cbor::from_slice::<UntilDate>(&wire);

        match decoded {
            Ok(decoded) => panic!("{timestamp} decoded as {decoded:?}"),
            Err(error) => assert!(
                error.to_string().contains("does not fit")
                    || error.to_string().contains("number out of range"),
                "{timestamp}: {error}"
            ),
        }
    }
}

#[test]
fn until_date_cbor_preserves_whole_seconds_and_zero_sentinel() {
    for seconds in
        [DateTime::<Utc>::MIN_UTC.timestamp(), -1, 0, 1, DateTime::<Utc>::MAX_UTC.timestamp()]
    {
        let wire = to_vec(&seconds).unwrap();
        let value = if seconds == 0 {
            UntilDate::Forever
        } else {
            UntilDate::Date(DateTime::from_timestamp(seconds, 0).unwrap())
        };
        assert_eq!(to_vec(&value).unwrap(), wire);
        assert_eq!(from_slice::<UntilDate>(&wire).unwrap(), value);
    }
}

#[test]
fn until_date_cbor_normalizes_epoch_and_subseconds() {
    for (seconds, nanos, expected) in
        [(0, 0, 0_i64), (0, 500_000_000, 0), (1, 500_000_000, 1), (-1, 500_000_000, -1)]
    {
        let date = UntilDate::Date(DateTime::from_timestamp(seconds, nanos).unwrap());
        let wire = to_vec(&expected).unwrap();
        assert_eq!(to_vec(&date).unwrap(), wire);
        let normalized = if expected == 0 {
            UntilDate::Forever
        } else {
            UntilDate::Date(DateTime::from_timestamp(expected, 0).unwrap())
        };
        assert_eq!(from_slice::<UntilDate>(&wire).unwrap(), normalized);
    }
}

#[test]
fn until_date_cbor_rejects_out_of_range_integers() {
    for seconds in [
        DateTime::<Utc>::MIN_UTC.timestamp() - 1,
        DateTime::<Utc>::MAX_UTC.timestamp() + 1,
        i64::MIN,
        i64::MAX,
    ] {
        assert!(from_slice::<UntilDate>(&to_vec(&seconds).unwrap()).is_err());
    }
}
