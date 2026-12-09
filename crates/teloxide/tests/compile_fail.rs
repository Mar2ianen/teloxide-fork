#![cfg(feature = "macros")]

#[test]
fn ambiguous_bot_commands_are_diagnosed() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/ui/bot-commands-*.rs");
}
