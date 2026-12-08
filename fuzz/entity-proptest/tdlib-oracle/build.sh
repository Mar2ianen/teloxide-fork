#!/usr/bin/env bash
# Linux test helper. The source must come from the pinned TDLib revision
# f10611ee1f03f91ddae8185483a1ccfd3d664668 (not a system TDLib install).
set -euo pipefail
if (($# < 2 || $# > 3)); then
    echo "Usage: $0 PINNED_TDLIB_SOURCE BUILD_DIRECTORY [PINNED_TBA_SOURCE]" >&2
    exit 2
fi
src=$(realpath "$1")
mkdir -p "$2"
build=$(realpath "$2")
here=$(cd -- "$(dirname -- "$0")" && pwd)
driver="$here/oracle.cc"
compiler=${CXX:-c++}
(
    cd -- "$src"
    sha256sum --check <<'PIN'
4938d5cf8ad18e7d859bb5b634d49511a85c1670a394bfc66bc2ee1be9cf7a9d  td/telegram/MessageEntity.cpp
65443c4297193e27a9c6e20bcac31cf439f01e1dcfa2dcd70cbe176ed52f7eaf  td/telegram/LinkManager.cpp
5dc5ce7dd5d7174a7c050579a71fb07c2055e14a95dc6af710b1f92494994dd0  td/telegram/FormattedDate.cpp
PIN
    check_blob() {
        local expected=$1 path=$2
        test "$(git hash-object -- "$path")" = "$expected" || {
            echo "TDLib source mismatch: $path" >&2; exit 2;
        }
    }
    check_blob 2ddc2572d2c377746b03e3ced1b5bd475032c24c td/telegram/DialogId.cpp
    check_blob bffca043c8130a554e90e17772e4229d7deb3117 td/telegram/DialogId.h
    check_blob 3aa4f4be37cee46580271746930908e5d8251722 tdutils/td/utils/utf8.cpp
    check_blob ee68af262b1efdc2db120b3a9ffafdc1d6d64d68 tdutils/td/utils/utf8.h
)
CXX="$compiler" cmake -S "$src" -B "$build" -G Ninja \
    -DCMAKE_BUILD_TYPE=Release -DTD_ENABLE_LTO=OFF
cmake --build "$build" --target tdutils tl_generate_mtproto tl_generate_common -j "${JOBS:-3}"
flags=(-std=c++20 -O1 -g0 -ffunction-sections -fdata-sections -I"$src" -I"$src/tdutils"
       -I"$build/tdutils" -I"$src/tdactor" -I"$src/td/generate/auto" -I"$src/tde2e"
       -I"$src/tddb" -I"$src/tdnet" -I"$src/tdtl")
for unit in MessageEntity LinkManager FormattedDate DialogId; do
    "$compiler" "${flags[@]}" -c "$src/td/telegram/$unit.cpp" -o "$build/oracle-$unit.o"
done
extra=()
if (($# == 3)); then
    # Compile unchanged, pinned pure Client.cpp method bodies in a small test
    # translation unit. No actor, API credentials or server startup.
    python3 "$here/extract-tba.py" "$3" "$build/oracle-tba.cc"
    cmake --build "$build" --target tdapi -j "${JOBS:-3}"
    flags+=(-DWITH_TBA_ORACLE -I"$here")
    "$compiler" "${flags[@]}" -c "$build/oracle-tba.cc" -o "$build/oracle-tba.o"
    extra+=("$build/oracle-tba.o" "$build/libtdapi.a")
fi
"$compiler" "${flags[@]}" -Wl,--gc-sections "$driver" "$build/oracle-MessageEntity.o" \
    "$build/oracle-LinkManager.o" "$build/oracle-FormattedDate.o" "$build/oracle-DialogId.o" \
    "${extra[@]}" "$build/tdutils/libtdutils.a" -lcrypto -lz -pthread -o "$build/render-oracle"
echo "$build/render-oracle"
