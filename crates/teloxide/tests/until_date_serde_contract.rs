#![cfg(feature = "cbor-serializer")]

use chrono::{TimeZone, Utc};
use serde_cbor::Value as CborValue;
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
