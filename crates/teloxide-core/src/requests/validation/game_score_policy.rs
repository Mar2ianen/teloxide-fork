/// A Bot API game score must be non-negative and fit the server's signed i32.
pub(crate) fn admissible_game_score(score: i32) -> bool {
    0 <= score
}
