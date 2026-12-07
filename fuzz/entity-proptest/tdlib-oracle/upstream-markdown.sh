#!/usr/bin/env bash
# Run the pinned TDLib MarkdownV2 fixtures directly from their upstream source.
# The pinned source carries its Boost Software License; no fixture is vendored.
set -euo pipefail
if (($# != 2)); then
    echo "Usage: $0 PINNED_TDLIB_SOURCE ORACLE_BUILD_DIRECTORY" >&2
    exit 2
fi
src=$(realpath "$1")
build=$(realpath "$2")
fixture="$src/test/message_entities.cpp"
printf '%s  %s\n' \
    '7e39209bf5d17bb3299f0435dadbae4c33ee50773af8b0a6db598046068e5cdc' \
    "$fixture" | sha256sum --check
python3 - "$fixture" "$build/upstream-markdown.cc" <<'PY'
import sys
from pathlib import Path

source = Path(sys.argv[1]).read_text(encoding="utf-8")
start, end = "static void check_parse_markdown(", "static void check_parse_markdown_v3("
assert source.count("TEST(MessageEntities, parse_markdown)") == 1
body = source[source.index(start) : source.index(end)]
preamble = r'''
#include "td/telegram/CustomEmojiId.h"
#include "td/telegram/FormattedDate.h"
#include "td/telegram/MessageEntity.h"
#include "td/telegram/UserId.h"
#include "td/utils/format.h"
#include "td/utils/logging.h"
#include "td/utils/SliceBuilder.h"

#include <cstdlib>
#include <iostream>

static unsigned acceptance_checks = 0;
#define REQUIRE(c) do { if (!(c)) { std::cerr << "TDLib fixture failed at " \
    << __LINE__ << ": " << #c << '\n'; std::abort(); } } while (false)
#define ASSERT_TRUE(c) do { ++acceptance_checks; REQUIRE(c); } while (false)
#define ASSERT_EQ(a, b) REQUIRE((a) == (b))
#define ASSERT_STREQ(a, b) REQUIRE(td::Slice(a) == td::Slice(b))
#define TEST(group, name) static void group ## _ ## name()
'''
entrypoint = r'''
int main() {
    MessageEntities_parse_markdown();
    std::cout << acceptance_checks << " upstream TDLib MarkdownV2 fixtures passed\n";
}
'''
license_header = source[:source.index('#include ')]
Path(sys.argv[2]).write_text(license_header + preamble + body + entrypoint, encoding="utf-8")
PY
compiler=${CXX:-g++}
"$compiler" -std=c++20 -O1 -g0 -ffunction-sections -fdata-sections -Wl,--gc-sections \
    -I"$src" -I"$src/tdutils" -I"$build/tdutils" -I"$src/td/generate/auto" \
    "$build/upstream-markdown.cc" "$build/oracle-MessageEntity.o" \
    "$build/oracle-LinkManager.o" "$build/oracle-FormattedDate.o" "$build/tdutils/libtdutils.a" \
    -lcrypto -lz -pthread -o "$build/upstream-markdown"
"$build/upstream-markdown"
