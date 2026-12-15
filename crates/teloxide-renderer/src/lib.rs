//! Rich-text rendering for Telegram message entities: render a message
//! text plus its entities to HTML or MarkdownV2.
//!
//! This crate was extracted mechanically from `teloxide::utils`; the
//! `teloxide` facade re-exports these modules, so existing paths such
//! as `teloxide::utils::render::Renderer` keep working unchanged. It
//! depends only on `teloxide-core` wire types — no dispatcher, storage
//! or transport runtime is required to render text.

pub mod html;
pub mod markdown;
pub mod render;

#[cfg(feature = "rich-text-projection")]
pub mod rich_text_projection;
