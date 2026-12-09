#![cfg(feature = "cbor-serializer")]

use serde_cbor::Value as CborValue;
use teloxide::types::{Argb, BackgroundFill, BackgroundFillSolid, Rgb};

fn solid(color: CborValue) -> CborValue {
    CborValue::Map(
        [
            (CborValue::Text("type".to_owned()), CborValue::Text("solid".to_owned())),
            (CborValue::Text("color".to_owned()), color),
        ]
        .into_iter()
        .collect(),
    )
}

#[test]
fn cbor_accepts_and_round_trips_the_24_bit_rgb_range() {
    for (wire, expected) in [
        (0u32, Rgb { r: 0, g: 0, b: 0 }),
        (0x00FF_FFFF, Rgb { r: 0xFF, g: 0xFF, b: 0xFF }),
        (0x00AA_BBCC, Rgb { r: 0xAA, g: 0xBB, b: 0xCC }),
    ] {
        let encoded = serde_cbor::to_vec(&wire).unwrap();
        let decoded = serde_cbor::from_slice::<Rgb>(&encoded).unwrap();

        assert_eq!(decoded, expected, "{wire}");
        assert_eq!(serde_cbor::to_vec(&decoded).unwrap(), encoded, "{wire}");
    }
}

#[test]
fn cbor_rejects_rgb_values_above_24_bits() {
    for wire in [0x0100_0000u32, u32::MAX] {
        let encoded = serde_cbor::to_vec(&wire).unwrap();
        let error = serde_cbor::from_slice::<Rgb>(&encoded).unwrap_err();

        assert!(error.to_string().contains("24 bits"), "{wire}: {error}");
    }
}

#[test]
fn cbor_background_fill_validates_the_embedded_rgb() {
    let fill =
        BackgroundFill::Solid(BackgroundFillSolid { color: Rgb { r: 0xAA, g: 0xBB, b: 0xCC } });
    let encoded = serde_cbor::to_vec(&fill).unwrap();
    assert_eq!(serde_cbor::from_slice::<BackgroundFill>(&encoded).unwrap(), fill);

    for wire in [0x0100_0000u32, u32::MAX] {
        let encoded = serde_cbor::to_vec(&solid(CborValue::Integer(i128::from(wire)))).unwrap();
        assert!(serde_cbor::from_slice::<BackgroundFill>(&encoded).is_err(), "{wire}");
    }
}

#[test]
fn argb_keeps_the_full_32_bit_range_in_cbor() {
    let argb = Argb { a: 0xFF, r: 0xFF, g: 0xFF, b: 0xFF };
    let encoded = serde_cbor::to_vec(&u32::MAX).unwrap();

    assert_eq!(serde_cbor::from_slice::<Argb>(&encoded).unwrap(), argb);
    assert_eq!(serde_cbor::to_vec(&argb).unwrap(), encoded);
}
