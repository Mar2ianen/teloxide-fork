use teloxide::utils::markdown::{italic, underline};

#[test]
fn nested_italic_and_underline_use_an_empty_bold_separator() {
    let text = "x🦀";
    assert_eq!(underline(&italic(text)), "___x🦀_**__");
    assert_eq!(italic(&underline(text)), "_**__x🦀___");
}

#[test]
fn nested_styles_can_share_only_one_edge() {
    assert_eq!(italic(&format!("{}b", underline("a"))), "_**__a__b_");
    assert_eq!(underline(&format!("a{}", italic("b"))), "__a_b_**__");
    assert_eq!(italic(&format!("a{}", underline("b"))), "_a__b___");
    assert_eq!(underline(&format!("{}b", italic("a"))), "___a_b__");
}

#[test]
fn escaped_literal_underscores_do_not_need_a_separator() {
    assert_eq!(italic(r"\_\_"), r"_\_\__");
    assert_eq!(underline(r"x\_"), r"__x\___");
    assert_eq!(underline(&format!("a{}", italic(r"b\_"))), r"__a_b\__**__");
}

#[test]
fn only_the_maximal_final_backslash_run_controls_underline_separation() {
    assert_eq!(underline(""), "____");
    assert_eq!(underline(r"x\\"), r"__x\\__");
    for prefix in ["", "🦀", r"\🦀", "🦀_"] {
        for run in 0..=32 {
            let input = format!("{prefix}{}_", "\\".repeat(run));
            let separator = if run % 2 == 0 { "**" } else { "" };
            assert_eq!(underline(&input), format!("__{input}{separator}__"));
        }
    }
}
