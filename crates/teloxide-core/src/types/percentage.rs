use std::ops::Deref;

use serde::{Deserialize, Serialize};

mod percentage_policy;

/// Percentage from 0 to 100
#[derive(Clone, Copy)]
#[derive(PartialEq, Eq, PartialOrd, Ord, Hash)]
#[derive(Debug, derive_more::Display)]
#[display("{_0}%")]
#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct Percentage(u8);

impl<'de> Deserialize<'de> for Percentage {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = u8::deserialize(deserializer)?;
        Self::try_from(value).map_err(serde::de::Error::custom)
    }
}

impl Percentage {
    /// Creates a new [Percentage] with a given number.
    ///
    /// ## Panics
    ///
    /// If `percentage` is greater than 100.
    pub const fn from_u8(percentage: u8) -> Self {
        assert!(percentage_policy::is_valid(percentage));

        Self(percentage)
    }

    /// Returns the percentage
    pub const fn value(self) -> u8 {
        self.0
    }
}

impl TryFrom<u8> for Percentage {
    type Error = &'static str;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match percentage_policy::checked_value(value) {
            Some(value) => Ok(Self(value)),
            None => Err("Percentage only accepts values less than or equal to 100!"),
        }
    }
}

impl Deref for Percentage {
    type Target = u8;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use serde::{Deserialize, Serialize};

    use super::*;

    #[derive(Serialize, Deserialize)]
    struct S {
        intensity: Percentage,
    }

    #[test]
    fn deserialization() {
        let expected = Percentage::from_u8(69);
        let S { intensity: actual } = serde_json::from_str(r#"{"intensity":69}"#).unwrap();

        assert_eq!(expected, actual);
        assert_eq!(actual.value(), 69);
    }

    #[test]
    fn serialization() {
        let expected = r#"{"intensity":69}"#;
        let actual = serde_json::to_string(&S { intensity: Percentage::from_u8(69) }).unwrap();

        assert_eq!(expected, actual);
    }

    #[test]
    fn deserialization_accepts_the_documented_range() {
        for value in 0..=100u8 {
            let json = format!(r#"{{"intensity":{value}}}"#);
            let S { intensity } = serde_json::from_str(&json).unwrap();

            assert_eq!(intensity.value(), value);
            assert_eq!(serde_json::to_string(&S { intensity }).unwrap(), json);
        }
    }

    #[test]
    fn deserialization_rejects_out_of_range_values() {
        for value in 101..=u8::MAX {
            let json = format!(r#"{{"intensity":{value}}}"#);

            assert!(
                serde_json::from_str::<S>(&json).is_err(),
                "accepted out-of-range percentage {value}"
            );
        }
    }

    #[test]
    fn deserialization_rejects_non_u8_wire_values() {
        let cases = [
            r#"{"intensity":-1}"#,
            r#"{"intensity":256}"#,
            r#"{"intensity":1.5}"#,
            r#"{"intensity":"50"}"#,
            r#"{"intensity":null}"#,
        ];

        for json in cases {
            assert!(serde_json::from_str::<S>(json).is_err(), "accepted {json}");
        }
    }

    #[test]
    #[should_panic]
    fn above_limit() {
        Percentage::from_u8(101);
    }
}
