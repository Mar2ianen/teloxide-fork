use teloxide_core::types::UserRating;

#[test]
fn pinned_rating_shape_distinguishes_zero_next_threshold_from_max_level() {
    // TDLib StarRating clamps each field to +/- 2^51 and marks a max
    // level only when the normalized next threshold is zero and level > 0.
    // Bot API omits next_level_rating for that max-level flag.
    let limit = 1_i64 << 51;
    let zero = serde_json::json!({
        "level": -1, "rating": -limit, "current_level_rating": limit,
        "next_level_rating": 0
    });
    let max = serde_json::json!({
        "level": 1, "rating": limit, "current_level_rating": -limit
    });
    for (rating, next) in [(zero, Some(0)), (max, None)] {
        let value: UserRating = serde_json::from_value(rating.clone()).unwrap();
        assert_eq!(value.next_level_rating, next);
        assert_eq!(serde_json::to_value(value).unwrap(), rating);
    }
}
