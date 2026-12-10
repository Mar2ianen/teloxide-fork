use serde::{Deserialize, Serialize};

use crate::types::Rgb;

/// This object describes the way a background is filled based on the selected
/// colors.
#[derive(Clone, Debug)]
#[derive(PartialEq, Eq, PartialOrd, Ord, Hash)]
#[derive(Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[serde(tag = "type")]
pub enum BackgroundFill {
    Solid(BackgroundFillSolid),
    Gradient(BackgroundFillGradient),
    FreeformGradient(BackgroundFillFreeformGradient),
}

/// The background is filled using the selected color.
#[derive(Clone, Debug)]
#[derive(PartialEq, Eq, PartialOrd, Ord, Hash)]
#[derive(Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct BackgroundFillSolid {
    /// The color of the background fill in the RGB24 format
    pub color: Rgb,
}

/// The background is a gradient fill.
#[derive(Clone, Debug)]
#[derive(PartialEq, Eq, PartialOrd, Ord, Hash)]
#[derive(Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct BackgroundFillGradient {
    /// Top color of the gradient in the RGB24 format
    pub top_color: Rgb,

    /// Bottom color of the gradient in the RGB24 format
    pub bottom_color: Rgb,

    /// Clockwise rotation angle of the background fill in degrees; 0-359
    // FIXME: use/add a specialized rotation type?
    pub rotation_angle: u16,
}

/// The background is a freeform gradient that rotates after every message in
/// the chat.
#[derive(Clone, Debug)]
#[derive(PartialEq, Eq, PartialOrd, Ord, Hash)]
#[derive(Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct BackgroundFillFreeformGradient {
    /// A list of the 3 or 4 base colors that are used to generate the freeform
    /// gradient in the RGB24 format
    pub colors: Vec<Rgb>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dependent-domain fixtures (#259), provenance: frozen Bot API
    /// 10.5 `docs/bot-api-10.5/api.html.gz`, sections
    /// "BackgroundFillGradient" (`rotation_angle`: "Clockwise rotation
    /// angle of the background fill in degrees; 0-359") and
    /// "BackgroundFillFreeformGradient" (`colors`: "A list of the 3 or
    /// 4 base colors ... in the RGB24 format").
    ///
    /// Runtime boundary: background fills arrive in incoming updates;
    /// no payload constructs them. Ranges are semantic — structural
    /// decoding tolerates out-of-range values (pinned below) instead
    /// of rejecting forward-compatible updates. The current codegen
    /// IR does not represent numeric ranges or collection-length
    /// constraints, so these fixtures are the manual record for
    /// future IR/validation tooling.
    #[test]
    fn gradient_rotation_angle_boundaries() {
        for angle in [0_u32, 1, 180, 359] {
            let json = format!(
                r#"{{"type":"gradient","top_color":16711680,"bottom_color":255,"rotation_angle":{angle}}}"#
            );
            let fill: BackgroundFill = serde_json::from_str(&json).unwrap();
            match fill {
                BackgroundFill::Gradient(gradient) => {
                    assert_eq!(gradient.rotation_angle as u32, angle, "{json}");
                }
                other => panic!("expected gradient, got {other:?}"),
            }
        }
    }

    #[test]
    fn gradient_out_of_range_rotation_decodes_structurally() {
        for angle in [360_u32, 65_535] {
            let json = format!(
                r#"{{"type":"gradient","top_color":0,"bottom_color":0,"rotation_angle":{angle}}}"#
            );
            let fill: BackgroundFill = serde_json::from_str(&json).unwrap();
            match fill {
                BackgroundFill::Gradient(gradient) => {
                    assert_eq!(gradient.rotation_angle as u32, angle, "{json}");
                }
                other => panic!("expected gradient, got {other:?}"),
            }
        }
    }

    #[test]
    fn freeform_gradient_color_count_boundaries() {
        for count in [3_usize, 4] {
            let colors: Vec<u32> = (0..count as u32).map(|i| i * 1000).collect();
            let json = format!(
                r#"{{"type":"freeform_gradient","colors":{}}}"#,
                serde_json::to_string(&colors).unwrap()
            );
            let fill: BackgroundFill = serde_json::from_str(&json).unwrap();
            match fill {
                BackgroundFill::FreeformGradient(gradient) => {
                    assert_eq!(gradient.colors.len(), count, "{json}");
                }
                other => panic!("expected freeform gradient, got {other:?}"),
            }
        }
    }

    #[test]
    fn freeform_gradient_out_of_range_counts_decode_structurally() {
        for count in [0_usize, 1, 2, 5] {
            let colors: Vec<u32> = (0..count as u32).map(|i| i * 1000).collect();
            let json = format!(
                r#"{{"type":"freeform_gradient","colors":{}}}"#,
                serde_json::to_string(&colors).unwrap()
            );
            let fill: BackgroundFill = serde_json::from_str(&json).unwrap();
            match fill {
                BackgroundFill::FreeformGradient(gradient) => {
                    assert_eq!(gradient.colors.len(), count, "{json}");
                }
                other => panic!("expected freeform gradient, got {other:?}"),
            }
        }
    }
}
