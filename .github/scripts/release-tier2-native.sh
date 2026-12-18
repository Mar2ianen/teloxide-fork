#!/bin/sh
# Invoked only by release-tier2-platforms.yml. The target also contains
# unrelated tests, so execute only these allowlisted ordinary test names.
set -eu

: "${EXPECTED_RUST_HOST:?missing expected Rust host}"
: "${EXPECTED_SOURCE_SHA:?missing expected source SHA}"
: "${CI_NATIVE_RUST:?missing pinned Rust release}"

test "$(git rev-parse HEAD)" = "$EXPECTED_SOURCE_SHA"
toolchain="$CI_NATIVE_RUST-$EXPECTED_RUST_HOST"
rustup toolchain install "$toolchain" --profile minimal
rustc "+$toolchain" -vV
actual_host=$(rustc "+$toolchain" -vV | sed -n 's/^host: //p')
test "$actual_host" = "$EXPECTED_RUST_HOST" || {
    echo "Expected native host $EXPECTED_RUST_HOST, got $actual_host" >&2
    exit 1
}

# On Windows this runs in Git Bash. POSIX sh also works inside FreeBSD.
log=$(mktemp)
trap 'rm -f -- "$log"' EXIT
for ordinary in \
    mixed_reply_and_pin_lifecycle_matches_workerd_fixture \
    ordinary_callback_reply_and_inaccessible_pin_survive_full_lifecycle \
    message_update_envelope_matrix_preserves_a_reply_across_lifecycle
do
    if ! cargo "+$toolchain" test --locked -p telorite-core --no-default-features \
        --target "$EXPECTED_RUST_HOST" --test message_nesting_recovery "$ordinary" -- --exact \
        > "$log" 2>&1
    then
        cat "$log"
        exit 1
    fi
    cat "$log"
    # Fail closed if a rename, cfg, filter, ignore or libtest change made it a
    # zero-test command: a green 'cargo test' exit alone is insufficient.
    grep -F "test $ordinary ... ok" "$log"
    grep -F 'test result: ok. 1 passed; 0 failed; 0 ignored' "$log"
done
