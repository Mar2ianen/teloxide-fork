#!/usr/bin/env bash
set -euo pipefail

# The public tooling is built out of tree. Only this audited commit is used.
generator_commit='580aa5aa72d317130f2e294f9f1bc9ac9ed51227'
toolchain='1.85.1'
repo=$(git -C "$(dirname "${BASH_SOURCE[0]}")" rev-parse --show-toplevel)
head=$(git -C "$repo" rev-parse HEAD)
rustfmt=${RUSTFMT:-$(cd "$repo" && rustup which rustfmt)}

if [[ $# == 1 && $1 == --check ]]; then
    mode=(--verify-teloxide)
elif [[ $# == 2 && $1 == --stage ]]; then
    case "$2" in
      /*) output=$2 ;;
      *) output="$PWD/$2" ;;
    esac
    mode=(--teloxide-out "$output")
else
    echo "usage: $0 --check | --stage NEW_DIRECTORY" >&2
    exit 2
fi

scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
source="$scratch/generator"
git init -q "$source"
GIT_TERMINAL_PROMPT=0 git -C "$source" -c credential.helper= fetch -q --no-tags --depth=1 \
    https://github.com/Telorite/tba-schema.git "$generator_commit"
git -C "$source" -c advice.detachedHead=false checkout -q --detach FETCH_HEAD
[[ $(git -C "$source" rev-parse HEAD) == "$generator_commit" ]]

cargo "+$toolchain" run --locked --manifest-path "$source/Cargo.toml" --bin tba-codegen -- \
    "${mode[@]}" --teloxide-current-types \
    --teloxide-existing-tree "$repo" --teloxide-expected-commit "$head" \
    --teloxide-profiles-dir "$source/tests/fixtures" --rustfmt "$rustfmt"
