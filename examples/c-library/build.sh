#!/bin/sh
# Build the C library for this machine, run its C test, then show the result.
# This is a plain C build, not a Morrow command. Morrow packages the result.
set -eu
cd "$(dirname "$0")"

CC="${CC:-cc}"
case "$(uname -s)" in
    Linux) OS=linux ;;
    Darwin) OS=macos ;;
    *) OS="$(uname -s | tr '[:upper:]' '[:lower:]')" ;;
esac
ARCH="$(uname -m)"
PLATFORM="$OS-$ARCH"

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

mkdir -p "native/$PLATFORM"
"$CC" -std=c11 -O2 -Wall -Wextra -Iheaders -c src/morrowmath.c -o "$WORK/morrowmath.o"
ar rcs "native/$PLATFORM/libmorrowmath.a" "$WORK/morrowmath.o"
case "$OS" in
    macos) "$CC" -std=c11 -O2 -Wall -Wextra -Iheaders -dynamiclib \
        src/morrowmath.c -o "native/$PLATFORM/libmorrowmath.dylib" ;;
    *) "$CC" -std=c11 -O2 -Wall -Wextra -Iheaders -fPIC -shared \
        src/morrowmath.c -o "native/$PLATFORM/libmorrowmath.so" ;;
esac
"$CC" -std=c11 -O2 -Wall -Wextra -Iheaders tests/test_morrowmath.c \
    "native/$PLATFORM/libmorrowmath.a" -o "$WORK/test-morrowmath"
"$WORK/test-morrowmath"
printf 'library: native/%s/libmorrowmath.a\n' "$PLATFORM"
case "$OS" in
    macos) printf 'shared: native/%s/libmorrowmath.dylib\n' "$PLATFORM" ;;
    *) printf 'shared: native/%s/libmorrowmath.so\n' "$PLATFORM" ;;
esac
