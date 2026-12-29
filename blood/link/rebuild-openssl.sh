#!/bin/bash
# Run on Apple Silicon with Xcode command line tools, Perl, make and Zig.
set -euo pipefail
cd "$(dirname "$0")"
version=4.1.1
sha256=cb6a1080edd2f71fd0cf785d57df479fe67998aa166151f407cb50e50db8fc62
D=$(mktemp -d)
trap 'rm -rf "$D"' EXIT
curl -fLsS "https://github.com/openssl/openssl/releases/download/openssl-$version/openssl-$version.tar.gz" -o "$D/src.tar.gz"
echo "$sha256  $D/src.tar.gz" | shasum -a 256 -c -
tar -xf "$D/src.tar.gz" -C "$D"
patch -d "$D/openssl-$version" -p1 < qad.patch
(
cd "$D"
export SOURCE_DATE_EPOCH=1790000000 ZERO_AR_DATE=1
for arch in macos x86_64 aarch64; do
 case "$arch" in
 macos) target=darwin64-arm64-cc; export MACOSX_DEPLOYMENT_TARGET=15.0 CC=clang AR=ar RANLIB=ranlib;;
 *) unset MACOSX_DEPLOYMENT_TARGET; target=linux-$arch; export CC="zig cc -target $arch-linux-gnu" AR="zig ar" RANLIB="zig ranlib";;
 esac
 mkdir -p "$arch"
 (
 cd "$arch"
 ../openssl-$version/Configure "$target" --prefix=/usr --openssldir=/etc/ssl -Os -g0 -fPIC -ffunction-sections -fdata-sections -ffile-prefix-map="$D"=. no-shared no-module no-dso no-autoload-config no-tests no-apps no-docs no-legacy no-ssl-trace no-async no-comp no-cms no-cmp no-ct no-dtls no-tls1 no-tls1_1 no-tls1_2 no-srp no-srtp no-sm3 no-sm4 no-aria no-camellia no-bf no-cast no-idea no-rc2 no-rc4 no-des no-seed no-md4 no-rmd160 no-scrypt no-argon2 no-ml-dsa no-slh-dsa no-lms no-filenames no-zlib no-zstd no-brotli
 make -j4 build_libs
 )
done
)
mkdir -p "$D/vendor/include/openssl"
cp "$D/openssl-$version/LICENSE.txt" "$D/vendor/"
clang -MM -I"$D/macos/include" -I"$D/openssl-$version/include" openssl.c quic.c |
    tr ' ' '\n' | grep '^/' | sort -u | while read -r f; do
        cp "$f" "$D/vendor/include/openssl/"
    done
# Generated public headers must agree except for the platform macro.
for arch in x86_64 aarch64; do
    for f in "$D"/vendor/include/openssl/*.h; do
        other="$D/$arch/include/openssl/${f##*/}"
        if [[ -f "$other" ]]; then
            # RC4 is disabled, but its legacy typedef differs on Linux arm64.
            sed -e '/^# ifndef OPENSSL_SYS_MACOSX$/,+2d' -e '/^# define RC4_INT /d' "$f" > "$D/header"
            sed '/^# define RC4_INT /d' "$other" | cmp - "$D/header"
        fi
    done
done
sed -i '' 's/^# ifndef OPENSSL_SYS_MACOSX$/# if defined(__APPLE__) \&\& !defined(OPENSSL_SYS_MACOSX)/' "$D/vendor/include/openssl/configuration.h"
for arch in macos x86_64 aarch64; do
    mkdir -p "$D/vendor/$arch"
    for lib in ssl crypto; do
        cp "$D/$arch/lib$lib.a" "$D/vendor/$arch/libftll$lib.a"
    done
done
mkdir -p vendor
cp -R "$D/vendor/" vendor/
