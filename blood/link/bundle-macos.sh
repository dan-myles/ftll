#!/bin/sh
set -eu
binary=${1:?pass the unsigned executable}
dir=$(dirname "$binary")/lib
mkdir -p "$dir"
dependency() {
    otool -L "$1" | awk -v name="/$2.4.dylib" 'index($1, name) {print $1; exit}'
}
for name in libssl libcrypto; do
    src=$(dependency "$binary" "$name")
    test -f "$src"
    dst="$dir/$name.4.dylib"
    cp "$src" "$dst"
    chmod u+w "$dst"
    install_name_tool -id "@loader_path/$name.4.dylib" "$dst"
    install_name_tool -change "$src" "@loader_path/lib/$name.4.dylib" "$binary"
done
ssl="$dir/libssl.4.dylib"
install_name_tool -change "$(dependency "$ssl" libcrypto)" '@loader_path/libcrypto.4.dylib' "$ssl"
