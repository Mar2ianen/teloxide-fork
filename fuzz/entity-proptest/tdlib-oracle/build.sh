#!/usr/bin/env bash
# Linux test helper. The source must come from the pinned TDLib revision
# f10611ee1f03f91ddae8185483a1ccfd3d664668 (not a system TDLib install).
set -euo pipefail
if (($# != 2)); then
    echo "Usage: $0 PINNED_TDLIB_SOURCE BUILD_DIRECTORY" >&2
    exit 2
fi
src=$(realpath "$1")
mkdir -p "$2"
build=$(realpath "$2")
driver=$(cd -- "$(dirname -- "$0")" && pwd)/oracle.cc
compiler=${CXX:-c++}
(
    cd -- "$src"
    sha256sum --check <<'PIN'
4938d5cf8ad18e7d859bb5b634d49511a85c1670a394bfc66bc2ee1be9cf7a9d  td/telegram/MessageEntity.cpp
65443c4297193e27a9c6e20bcac31cf439f01e1dcfa2dcd70cbe176ed52f7eaf  td/telegram/LinkManager.cpp
5dc5ce7dd5d7174a7c050579a71fb07c2055e14a95dc6af710b1f92494994dd0  td/telegram/FormattedDate.cpp
PIN
)
CXX="$compiler" cmake -S "$src" -B "$build" -G Ninja \
    -DCMAKE_BUILD_TYPE=Release -DTD_ENABLE_LTO=OFF
cmake --build "$build" --target tdutils tl_generate_mtproto tl_generate_common -j "${JOBS:-3}"
flags=(-std=c++20 -O1 -g0 -ffunction-sections -fdata-sections -I"$src" -I"$src/tdutils"
       -I"$build/tdutils" -I"$src/tdactor" -I"$src/td/generate/auto" -I"$src/tde2e"
       -I"$src/tddb" -I"$src/tdnet" -I"$src/tdtl")
for unit in MessageEntity LinkManager FormattedDate; do
    "$compiler" "${flags[@]}" -c "$src/td/telegram/$unit.cpp" -o "$build/oracle-$unit.o"
done
"$compiler" "${flags[@]}" -Wl,--gc-sections "$driver" "$build/oracle-MessageEntity.o" \
    "$build/oracle-LinkManager.o" "$build/oracle-FormattedDate.o" \
    "$build/tdutils/libtdutils.a" -lcrypto -lz -pthread -o "$build/render-oracle"
echo "$build/render-oracle"
