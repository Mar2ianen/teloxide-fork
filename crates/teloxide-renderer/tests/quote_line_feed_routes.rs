use teloxide_core::types as fixture_message;
use teloxide_renderer::{
    html as fixture_html, markdown as fixture_markdown, render as fixture_render,
};

#[path = "fixtures/quote_line_feed_routes.rs"]
mod fixture;

#[test]
fn message_text_and_caption_helpers_preserve_owned_quote_line_feeds() {
    fixture::quote_line_feed_routes().unwrap();
}
