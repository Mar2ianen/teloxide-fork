use teloxide_core::{adaptors::DefaultParseMode, types::ParseMode, Bot};

fn from_prelude(bot: Bot) -> DefaultParseMode<Bot> {
    use teloxide_core::prelude::*;
    bot.parse_mode(ParseMode::Html)
}

#[test]
fn public_extension_paths_still_construct_the_same_adaptor() {
    fn from_requests(bot: Bot) -> DefaultParseMode<Bot> {
        teloxide_core::requests::RequesterExt::parse_mode(bot, ParseMode::Html)
    }
    let _: fn(Bot) -> DefaultParseMode<Bot> = from_requests;
    let _: fn(Bot) -> DefaultParseMode<Bot> = from_prelude;
}

#[test]
#[cfg(all(
    feature = "cache_me",
    feature = "erased",
    feature = "throttle",
    feature = "trace_adaptor"
))]
fn opt_in_adaptor_constructors_still_resolve_via_requests() {
    use teloxide_core::{
        adaptors::{throttle::Limits, trace::Settings, CacheMe, ErasedRequester, Throttle, Trace},
        requests::RequesterExt,
    };
    let _: fn(Bot) -> CacheMe<Bot> = RequesterExt::cache_me;
    let _: fn(Bot) -> ErasedRequester<'static, teloxide_core::RequestError> = RequesterExt::erase;
    let _: fn(Bot, Limits) -> Throttle<Bot> = RequesterExt::throttle;
    let _: fn(Bot, Settings) -> Trace<Bot> = RequesterExt::trace;
}
