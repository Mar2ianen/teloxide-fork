#!/usr/bin/env bash
# Check the actual Cargo graph, not just whether a feature compiles.
set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."

assert_graph() {
    local profile=$1 sqlite=$2 postgres=$3 names want actual driver
    names=$(cargo tree --locked -p teloxide --no-default-features \
        --features "$profile" --edges normal,build --prefix none --format '{p}' |
        awk '{print $1}')
    for driver in sqlite postgres; do
        if [[ "$driver" == sqlite ]]; then want=$sqlite; else want=$postgres; fi
        if grep -Fqx "sqlx-$driver" <<<"$names"; then actual=yes; else actual=no; fi
        if [[ "$actual" != "$want" ]]; then
            printf '%s: expected sqlx-%s=%s, got %s\n' "$profile" "$driver" "$want" "$actual" >&2
            return 1
        fi
    done
    printf '%s: sqlite=%s postgres=%s\n' "$profile" "$sqlite" "$postgres"
}

assert_graph sqlite-storage-nativetls yes no
assert_graph sqlite-storage-rustls yes no
assert_graph postgres-storage-nativetls no yes
assert_graph postgres-storage-rustls no yes
assert_graph sqlx yes yes
assert_graph full yes yes
