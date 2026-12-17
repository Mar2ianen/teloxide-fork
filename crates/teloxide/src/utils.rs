//! Some useful utilities.

pub mod command;
// Rendering lives in the `teloxide-renderer` crate; re-exported here
// so `telorite::utils::{html, markdown, render}` paths are unchanged.
#[cfg(feature = "rich-text-projection")]
pub use teloxide_renderer::rich_text_projection;
pub use teloxide_renderer::{html, markdown, render};
#[cfg(feature = "rich-text")]
pub mod rich_text;
pub(crate) mod shutdown_token;
#[cfg(any(feature = "time-rendering", feature = "rich-text"))]
pub mod time;

pub use teloxide_core::net::client_from_env;
