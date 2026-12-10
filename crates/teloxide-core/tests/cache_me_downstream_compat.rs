//! Downstream compatibility fixtures for the `CacheMe` adaptor.
//!
//! Released contract, restored and guarded: `CacheMe<B>` implements
//! [`Requester`] for *every* `B: Requester`, regardless of `B::Err` —
//! building, sending and awaiting requests, self-mutating ones included,
//! compiles for a custom error type with no trait implementation and no
//! extra bounds. The invalidation policy is decided without inspecting the
//! user error type (every error outcome invalidates), so no per-type
//! classification is ever required downstream.
//!
//! The generic functions below are never called: their bodies are
//! type-checked at definition time against the generic bounds, which is
//! exactly the compile-time contract under test. No network and no concrete
//! bot with a custom error type is required.
//!
//! [`Requester`]: teloxide_core::requests::Requester

#![cfg(feature = "cache_me")]

use std::future::{Future, IntoFuture};

use teloxide_core::{adaptors::CacheMe, prelude::*, requests::Request, RequestError};

/// A downstream error type wrapping `RequestError`, as composed adaptors and
/// user crates commonly define. Deliberately implements no adaptor traits.
#[derive(Debug)]
struct CustomError(RequestError);

impl std::fmt::Display for CustomError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for CustomError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.0.source()
    }
}

/// The full released contract for a custom error type: the `Requester` impl
/// exists, non-mutating methods build and send, self-mutating methods build,
/// send and await.
#[test]
fn released_generic_contract_holds_for_custom_error_types() {
    #[allow(dead_code)] // type-checked at definition, never monomorphized
    fn check<B>(bot: B)
    where
        B: Requester<Err = CustomError>,
    {
        let cache = CacheMe::new(bot);

        // The contract itself: `CacheMe<B>: Requester` without further
        // bounds. On the regression this guards against, this line alone
        // fails to compile.
        fn assert_requester<R: Requester>(_: &R) {}
        assert_requester(&cache);

        // A non-mutating method: build and send.
        let _get_me = cache.get_me().send();

        // A self-mutating method: build, send and await. `InvalidateOnSuccess`
        // implements `Future` unconditionally, so accepting it as a future
        // proves the await path needs no error-type traits.
        fn assert_future<F: Future>(_: F) {}
        assert_future(cache.set_my_name().into_future());
    }
}
