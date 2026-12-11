//! Independent chat statistics core for Telegram and community bots.
//!
//! Pure computation by default: reaction sentiment, engagement math,
//! retention cohorts, formatting helpers, and versioned reputation heads.
//! SQL queries, Telegram API calls, and rendering into bot messages belong
//! to the consuming application. The opt-in `storage` feature adds
//! backend-neutral persistence over `teloxide-storage` V2 contracts
//! (scoped keys, CAS, leases) without imposing a schema; see `storage`.

#[cfg(feature = "engagement")]
pub mod engagement;
#[cfg(feature = "render")]
pub mod format;
#[cfg(feature = "reputation")]
pub mod reputation;
#[cfg(feature = "sentiment")]
pub mod sentiment;
#[cfg(feature = "storage")]
pub mod storage;
