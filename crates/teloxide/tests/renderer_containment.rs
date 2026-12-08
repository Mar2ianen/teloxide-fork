use teloxide::{types::MessageEntity, utils::render::Renderer};

#[test]
fn shared_edges_follow_containment_for_every_input_permutation() {
    // All lengths/offsets are UTF-16, not character or UTF-8 positions.
    let text = "😀abc";
    let nested =
        [MessageEntity::bold(0, 5), MessageEntity::italic(0, 3), MessageEntity::spoiler(2, 1)];
    for indices in [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]] {
        let entities = indices.map(|i| nested[i].clone());
        let renderer = Renderer::new(text, &entities);
        assert_eq!(
            renderer.as_html(),
            "<b><i>😀<tg-spoiler>a</tg-spoiler></i>bc</b>",
            "entity permutation {indices:?}"
        );
        assert_eq!(renderer.as_markdown(), "*_\r😀||a||_\rbc*", "entity permutation {indices:?}");
    }
}

#[test]
fn identical_ranges_use_complementary_source_order_and_adjacent_ranges_stay_separate() {
    let both = [MessageEntity::bold(0, 2), MessageEntity::italic(0, 2)];
    let swapped = [both[1].clone(), both[0].clone()];
    assert_eq!(Renderer::new("😀", &both).as_html(), "<b><i>😀</i></b>");
    assert_eq!(Renderer::new("😀", &swapped).as_html(), "<i><b>😀</b></i>");
    let adjacent = [MessageEntity::italic(2, 1), MessageEntity::bold(0, 2)];
    assert_eq!(Renderer::new("😀x", &adjacent).as_html(), "<b>😀</b><i>x</i>");
}
