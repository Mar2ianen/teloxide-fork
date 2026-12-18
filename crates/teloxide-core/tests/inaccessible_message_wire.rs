use serde::{de::DeserializeOwned, ser::SerializeMap, Serialize, Serializer};
use serde_json::{json, Value};
use teloxide_core::types::{InaccessibleMessage, MaybeInaccessibleMessage, MessageId};

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(untagged)]
enum Date {
    Integer(i64),
    Float(f64),
    Text(&'static str),
    Null(()),
}

struct Wire<'a>(&'a [Date]);

impl Serialize for Wire<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Chat {
            id: i64,
            first_name: &'static str,
            r#type: &'static str,
        }

        let mut map = serializer.serialize_map(Some(2 + self.0.len()))?;
        map.serialize_entry("chat", &Chat { id: 42, first_name: "A", r#type: "private" })?;
        map.serialize_entry("message_id", &7)?;
        for date in self.0 {
            map.serialize_entry("date", date)?;
        }
        map.end()
    }
}

fn check_contract(
    mut direct: impl FnMut(&[Date]) -> Option<InaccessibleMessage>,
    mut wrapper: impl FnMut(&[Date]) -> Option<MaybeInaccessibleMessage>,
) {
    use Date::*;

    let absent = direct(&[]).expect("old archives omitted the discriminator");
    assert_eq!(absent.message_id, MessageId(7));
    assert_eq!(direct(&[Integer(0)]), Some(absent.clone()));
    assert_eq!(wrapper(&[Integer(0)]), Some(MaybeInaccessibleMessage::Inaccessible(absent)));
    assert!(wrapper(&[]).is_none());
    for dates in [
        &[Null(())][..],
        &[Text("0")],
        &[Float(0.0)],
        &[Integer(0), Integer(0)],
        &[Integer(0), Integer(1_700_000_000)],
    ] {
        assert!(direct(dates).is_none(), "{dates:?}");
        assert!(wrapper(dates).is_none(), "{dates:?}");
    }
    for timestamp in [-1, 1_700_000_000] {
        assert!(direct(&[Integer(timestamp)]).is_none());
        let wrapped = wrapper(&[Integer(timestamp)]).expect("ordinary timestamp");
        assert_eq!(wrapped.regular_message().unwrap().date.timestamp(), timestamp);
    }
}

#[test]
fn json_validates_direct_and_wrapper_dates_and_normalizes_legacy_archives() {
    fn decode<T: DeserializeOwned>(dates: &[Date]) -> Option<T> {
        serde_json::from_slice(&serde_json::to_vec(&Wire(dates)).unwrap()).ok()
    }
    check_contract(decode, decode);
    let old = decode::<InaccessibleMessage>(&[]).unwrap();
    let normalized = serde_json::to_string(&old).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&normalized).unwrap()["date"], json!(0));
    assert_eq!(
        serde_json::from_str::<MaybeInaccessibleMessage>(&normalized).unwrap(),
        MaybeInaccessibleMessage::Inaccessible(old)
    );
}

#[test]
fn cbor_validates_direct_and_wrapper_dates_and_normalizes_legacy_archives() {
    fn decode<T: DeserializeOwned>(dates: &[Date]) -> Option<T> {
        let mut bytes = Vec::new();
        ciborium::into_writer(&Wire(dates), &mut bytes).unwrap();
        ciborium::from_reader(bytes.as_slice()).ok()
    }
    check_contract(decode, decode);
    let old = decode::<InaccessibleMessage>(&[]).unwrap();
    let mut normalized = Vec::new();
    ciborium::into_writer(&old, &mut normalized).unwrap();
    let wire: ciborium::Value = ciborium::from_reader(normalized.as_slice()).unwrap();
    assert!(wire.as_map().unwrap().iter().any(|(key, value)| {
        key.as_text() == Some("date") && value.as_integer() == Some(0.into())
    }));
    assert_eq!(
        ciborium::from_reader::<MaybeInaccessibleMessage, _>(normalized.as_slice()).unwrap(),
        MaybeInaccessibleMessage::Inaccessible(old)
    );
}
