#![no_main]

use libfuzzer_sys::fuzz_target;

#[path = "telegram_context/forward.rs"]
mod forward;
#[path = "telegram_context/quote.rs"]
mod quote;

fuzz_target!(|data: &[u8]| {
    quote::check(data);
    quote::check_rich(data);
    forward::check(data);
});
