#!/usr/bin/env bash
# Requires the already pinned #156 TDLib parser build; no duplicate download.
set -euo pipefail
if (($# != 4)); then
  echo "usage: $0 TDLIB_GIT_CHECKOUT TBA_GIT_CHECKOUT EXISTING_TDLIB_BUILD OUTPUT_DIR" >&2
  exit 2
fi
td=$(realpath "$1")
tba=$(realpath "$2")
build=$(realpath "$3")
mkdir -p "$4"
out=$(realpath "$4")
here=$(cd -- "$(dirname -- "$0")" && pwd)
[[ $(git -C "$td" rev-parse HEAD) == f10611ee1f03f91ddae8185483a1ccfd3d664668 ]]
[[ $(git -C "$tba" rev-parse HEAD) == 5df614c91dab8662cfbb24a501ec89949fdcfebb ]]
git -C "$td" diff --quiet HEAD --
[[ $(sed -n 's/^CMAKE_HOME_DIRECTORY:INTERNAL=//p' "$build/CMakeCache.txt") == "$td" ]]
[[ $(sed -n 's/^CMAKE_BUILD_TYPE:STRING=//p' "$build/CMakeCache.txt") == Release ]]
# TBA converter read from immutable git object, not mutable checkout.
python3 "$here/extract_tba.py" "$tba" "$out/tba-command.inc"
# Reuse CMake graph, but rebuild native objects from the verified checkout.
cmake --build "$build" --target tdutils tdapi tl_generate_common tl_generate_mtproto -j "${JOBS:-2}"
compiler=${CXX:-c++}
flags=(-std=c++20 -O3 -g0 -ffunction-sections -fdata-sections -I"$td" -I"$td/tdutils"
       -I"$build/tdutils" -I"$td/tdactor" -I"$td/td/generate/auto" -I"$td/tde2e"
       -I"$td/tddb" -I"$td/tdnet" -I"$td/tdtl" -I"$out")
objects=()
for unit in MessageEntity LinkManager FormattedDate DialogId; do
  "$compiler" "${flags[@]}" -c "$td/td/telegram/$unit.cpp" -o "$out/$unit.o"
  objects+=("$out/$unit.o")
done
"$compiler" "${flags[@]}" -Wl,--gc-sections "$here/oracle.cc" "${objects[@]}" \
  "$build/libtdapi.a" "$build/tdutils/libtdutils.a" -lcrypto -lz -pthread -o "$out/oracle"
