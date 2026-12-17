use telorite::types::{DirectMessagesTopic, TopicId};

#[test]
fn wide_topic_id_round_trips_through_cbor() {
    // BC-021-L01 (#360): the widened TopicId must survive CBOR at the top
    // of the 52-bit domain, not just JSON/RON. `serde_cbor` is already a
    // dev-dependency of this crate (see bc_021_stars_cbor.rs).
    let wide = (1_i64 << 52) - 1;
    let topic = DirectMessagesTopic { topic_id: TopicId(wide), user: None };
    let wire = serde_cbor::to_vec(&topic).unwrap();
    let back: DirectMessagesTopic = serde_cbor::from_slice(&wire).unwrap();
    assert_eq!(back.topic_id, TopicId(wide));
}
