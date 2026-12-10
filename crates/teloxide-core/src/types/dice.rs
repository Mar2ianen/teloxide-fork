use serde::{Deserialize, Serialize};

use crate::types::DiceEmoji;

/// This object represents an animated emoji that displays a random value.
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Dice {
    /// Emoji on which the dice throw animation is based.
    pub emoji: DiceEmoji,

    /// Value of the dice.
    ///
    /// Value of the dice, 1-6 for 🎲, 🎯 and 🎳 base emoji, 1-5 for 🏀 and ⚽
    /// base emoji, 1-64 for 🎰 base emoji
    pub value: u8,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::DiceEmoji;

    /// Dependent-domain fixtures (#259), provenance: frozen Bot API
    /// 10.5 `docs/bot-api-10.5/api.html.gz`, section "Dice": "Value of
    /// the dice, 1-6 for 🎲, 🎯 and 🎳 base emoji, 1-5 for 🏀 and ⚽
    /// base emoji, 1-64 for 🎰 base emoji".
    ///
    /// Runtime boundary: `Dice` is a server-generated incoming object
    /// so the documented range is semantic, not
    /// structural — decoding stays permissive and tolerates
    /// out-of-range values (forward compatibility; the server is the
    /// authority). The current codegen IR (`schema.ron` params and
    /// `custom_v2.json` type info) does not represent dependent
    /// numeric ranges, so these fixtures record them for the future IR.
    /// These tests do not introduce runtime validation.
    #[test]
    fn dice_value_boundaries_per_emoji() {
        let cases: &[(DiceEmoji, &str, u8)] = &[
            (DiceEmoji::Dice, "🎲", 1),
            (DiceEmoji::Dice, "🎲", 6),
            (DiceEmoji::Darts, "🎯", 1),
            (DiceEmoji::Darts, "🎯", 6),
            (DiceEmoji::Bowling, "🎳", 1),
            (DiceEmoji::Bowling, "🎳", 6),
            (DiceEmoji::Basketball, "🏀", 1),
            (DiceEmoji::Basketball, "🏀", 5),
            (DiceEmoji::Football, "⚽", 1),
            (DiceEmoji::Football, "⚽", 5),
            (DiceEmoji::SlotMachine, "🎰", 1),
            (DiceEmoji::SlotMachine, "🎰", 64),
        ];
        for &(emoji, glyph, value) in cases {
            let json = format!(r#"{{"emoji":"{glyph}","value":{value}}}"#);
            let dice: Dice = serde_json::from_str(&json).unwrap();
            assert_eq!(dice, Dice { emoji, value }, "{json}");
            assert_eq!(serde_json::to_string(&dice).unwrap(), json);
        }
    }

    #[test]
    fn dice_out_of_range_values_decode_structurally() {
        // Tolerance pin: values outside the documented dependent
        // ranges, including zero and u8::MAX, are
        // preserved, not rejected.
        for &(glyph, value) in &[("🎲", 0_u32), ("🎲", 7), ("🏀", 6), ("🎰", 65), ("🎰", 255)]
        {
            let json = format!(r#"{{"emoji":"{glyph}","value":{value}}}"#);
            let dice: Dice = serde_json::from_str(&json).unwrap();
            assert_eq!(dice.value as u32, value, "{json}");
        }
    }
}
