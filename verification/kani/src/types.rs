//! Shim mirroring the production `crate::types` paths that
//! `chat_id.rs`/`user_id.rs` import, so the symlinked production
//! sources compile unchanged in this isolated crate.

#[path = "chat_id.rs"]
pub mod chat_id;
#[path = "user_id.rs"]
pub mod user_id;
pub use chat_id::ChatId;
pub(crate) use chat_id::{MAX_USER_ID, MIN_USER_ID};
pub use user_id::UserId;
