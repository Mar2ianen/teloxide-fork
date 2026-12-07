use teloxide::utils::markdown::{italic, underline};

#[test]
fn nested_italic_and_underline_use_an_empty_bold_separator() {
    let text = "x🦀";
    let documented = "___x🦀_**__";
    assert_eq!(underline(&italic(text)), documented);
    assert_eq!(italic(&underline(text)), documented);
}
