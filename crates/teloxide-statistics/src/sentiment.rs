//! Reaction sentiment: positive, negative, or undefined.
//!
//! The three-way split is inspired by ChatKeeper's public reaction
//! classification, but the tables below are our own and may differ from
//! theirs. Unlisted emoji (including custom reactions) are [`Unknown`],
//! never silently forced into a sentiment.

use serde::{Deserialize, Serialize};

/// Sentiment of one reaction emoji.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ReactionSentiment {
    Positive,
    Negative,
    Undefined,
    Unknown,
}

/// Aggregate counts for a batch of reactions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SentimentCounts {
    pub positive: u64,
    pub negative: u64,
    pub undefined: u64,
    pub unknown: u64,
}

impl SentimentCounts {
    /// Counts one reaction in its category, saturating that counter at
    /// `u64::MAX`.
    pub fn add(&mut self, emoji: &str) {
        let count = match classify(emoji) {
            ReactionSentiment::Positive => &mut self.positive,
            ReactionSentiment::Negative => &mut self.negative,
            ReactionSentiment::Undefined => &mut self.undefined,
            ReactionSentiment::Unknown => &mut self.unknown,
        };
        *count = count.saturating_add(1);
    }

    /// Sums the category counts, saturating at `u64::MAX`.
    pub fn total(&self) -> u64 {
        self.positive
            .saturating_add(self.negative)
            .saturating_add(self.undefined)
            .saturating_add(self.unknown)
    }

    /// Share of positive reactions among decisive (positive + negative) ones.
    /// Uses the full sum of the two stored counts, not a saturated total.
    /// `None` when there are no decisive reactions.
    pub fn positivity(&self) -> Option<f64> {
        let decisive = u128::from(self.positive) + u128::from(self.negative);
        if decisive == 0 {
            return None;
        }
        Some(self.positive as f64 / decisive as f64)
    }
}

/// Strip the emoji variation selector so `❤️` and `❤` classify identically.
fn skeleton(emoji: &str) -> String {
    emoji.chars().filter(|&ch| ch != '\u{fe0f}').collect()
}

/// Classify one reaction emoji. Empty strings (custom reactions without a
/// fallback glyph) are [`Unknown`].
pub fn classify(emoji: &str) -> ReactionSentiment {
    let base = skeleton(emoji);
    if base.is_empty() {
        return ReactionSentiment::Unknown;
    }
    if POSITIVE.contains(&base.as_str()) {
        ReactionSentiment::Positive
    } else if NEGATIVE.contains(&base.as_str()) {
        ReactionSentiment::Negative
    } else if UNDEFINED.contains(&base.as_str()) {
        ReactionSentiment::Undefined
    } else {
        ReactionSentiment::Unknown
    }
}

const POSITIVE: &[&str] = &[
    "👍",
    "❤",
    "🤝",
    "🔥",
    "🥰",
    "👏",
    "😁",
    "🎉",
    "🤩",
    "🙏",
    "👌",
    "🕊",
    "😍",
    "❤‍🔥",
    "💯",
    "🤣",
    "🏆",
    "🍓",
    "💋",
    "😇",
    "🤗",
    "🆒",
    "💘",
    "🦄",
    "😘",
    "😎",
    "🎄",
];

const NEGATIVE: &[&str] =
    &["👎", "😱", "🤬", "😢", "🤮", "💩", "🤡", "🥱", "💔", "🖕", "😭", "😨", "😡"];

const UNDEFINED: &[&str] = &[
    "🤔",
    "🤯",
    "🥴",
    "🐳",
    "🌚",
    "🌭",
    "⚡",
    "🍌",
    "🤨",
    "😐",
    "🍾",
    "😈",
    "😴",
    "🤓",
    "👻",
    "👨‍💻",
    "👀",
    "🎃",
    "🙈",
    "✍",
    "🫡",
    "🎅",
    "☃",
    "💅",
    "🤪",
    "🗿",
    "🙉",
    "💊",
    "🙊",
    "👾",
    "🤷‍♂",
    "🤷",
    "🤷‍♀",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn observed_top_emoji_classify() {
        for emoji in ["👍", "😁", "💯", "🤣", "🔥", "👏", "🥰", "🤝", "🤩", "🎉", "👌"]
        {
            assert_eq!(classify(emoji), ReactionSentiment::Positive, "{emoji}");
        }
        for emoji in ["🤡", "😢", "👎", "💩", "😱"] {
            assert_eq!(classify(emoji), ReactionSentiment::Negative, "{emoji}");
        }
        for emoji in ["🤔", "🤯", "⚡"] {
            assert_eq!(classify(emoji), ReactionSentiment::Undefined, "{emoji}");
        }
    }

    #[test]
    fn variation_selector_and_custom_emoji() {
        assert_eq!(classify("❤️"), ReactionSentiment::Positive);
        assert_eq!(classify("❤"), ReactionSentiment::Positive);
        assert_eq!(classify(""), ReactionSentiment::Unknown);
        assert_eq!(classify("🦄"), ReactionSentiment::Positive);
    }

    #[test]
    fn counts_and_positivity() {
        let mut counts = SentimentCounts::default();
        for emoji in ["👍", "👍", "👎", "🤔", ""] {
            counts.add(emoji);
        }
        assert_eq!(counts.total(), 5);
        assert_eq!(counts.positivity(), Some(2.0 / 3.0));
        assert_eq!(SentimentCounts::default().positivity(), None);
    }

    #[test]
    fn adding_each_reaction_category_keeps_persisted_counts_representable() {
        let almost_full = u64::MAX - 1;
        let mut counts: SentimentCounts = serde_json::from_value(serde_json::json!({
            "positive": almost_full,
            "negative": almost_full,
            "undefined": almost_full,
            "unknown": almost_full,
        }))
        .unwrap();

        for emoji in ["👍", "👎", "🤔", "unlisted"] {
            counts.add(emoji);
            counts.add(emoji);
        }

        assert_eq!(
            counts,
            SentimentCounts {
                positive: u64::MAX,
                negative: u64::MAX,
                undefined: u64::MAX,
                unknown: u64::MAX,
            },
        );
    }

    #[test]
    fn reaction_total_never_wraps_at_the_output_bound() {
        let counts = SentimentCounts { positive: u64::MAX, unknown: 1, ..Default::default() };
        assert_eq!(counts.total(), u64::MAX);
    }

    #[test]
    fn positivity_uses_the_unsaturated_sum_of_decisive_counts() {
        let counts = SentimentCounts {
            positive: u64::MAX,
            negative: u64::MAX,
            unknown: u64::MAX,
            ..Default::default()
        };
        assert_eq!(counts.positivity(), Some(0.5));
        assert_eq!(SentimentCounts { unknown: u64::MAX, ..Default::default() }.positivity(), None,);
    }
}
