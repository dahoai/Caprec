#!/bin/sh
# Build whisper.cpp's whisper-cli that ships inside Caprec.app, for Apple Silicon and Intel, and
# join them into one universal binary. Static (no dylibs to ship), Metal on, with the Metal shaders
# embedded so the GPU works without a separate .metallib. MIT licensed. BLAS is off: ggml's
# Accelerate BLAS calls need macOS 13.3 and Caprec supports 13.0 (Metal does the heavy work anyway);
# any other API newer than MIN_MACOS fails the build.
#
#   scripts/build-whisper.sh   -> binaries/whisper-cli-{aarch64,x86_64,universal}-apple-darwin
set -eu

VERSION=1.9.6
# SHA-256 of https://github.com/ggml-org/whisper.cpp/archive/refs/tags/v$VERSION.tar.gz
SHA256=7ab15dc88022d2425ad94dcffd8abbf1b6d7018089b4e48d6b40780738e0b445
MIN_MACOS=13.0
ROOT=$(cd "$(dirname "$0")/.." && pwd)
WORK=${WHISPER_WORK:-$HOME/Library/Caches/caprec-whisper}
OUT=$ROOT/binaries
mkdir -p "$WORK" "$OUT"
cd "$WORK"

TARBALL=whisper.cpp-$VERSION.tar.gz
[ -f "$TARBALL" ] || curl -fsSL -o "$TARBALL" "https://github.com/ggml-org/whisper.cpp/archive/refs/tags/v$VERSION.tar.gz"
echo "$SHA256  $TARBALL" | shasum -a 256 -c -
rm -rf src && mkdir src && tar -xzf "$TARBALL" -C src --strip-components 1

build() { # $1 = arm64 | x86_64
  rm -rf "build-$1"
  cmake -S src -B "build-$1" -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_OSX_ARCHITECTURES="$1" -DCMAKE_OSX_DEPLOYMENT_TARGET=$MIN_MACOS \
    -DCMAKE_C_FLAGS=-Werror=unguarded-availability-new -DCMAKE_CXX_FLAGS=-Werror=unguarded-availability-new \
    -DBUILD_SHARED_LIBS=OFF -DGGML_NATIVE=OFF -DGGML_METAL=ON -DGGML_METAL_EMBED_LIBRARY=ON -DGGML_BLAS=OFF \
    -DWHISPER_BUILD_TESTS=OFF -DWHISPER_BUILD_SERVER=OFF -DWHISPER_SDL2=OFF -DWHISPER_CURL=OFF >/dev/null
  cmake --build "build-$1" --config Release --target whisper-cli -j"$(sysctl -n hw.ncpu)" >/dev/null
  strip "build-$1/bin/whisper-cli"
}

build arm64
build x86_64
cp build-arm64/bin/whisper-cli "$OUT/whisper-cli-aarch64-apple-darwin"
cp build-x86_64/bin/whisper-cli "$OUT/whisper-cli-x86_64-apple-darwin"
lipo -create build-arm64/bin/whisper-cli build-x86_64/bin/whisper-cli -output "$OUT/whisper-cli-universal-apple-darwin"
# Static means no non-system libraries: fail the build if one slipped in.
if otool -L "$OUT/whisper-cli-universal-apple-darwin" | grep '^[[:space:]]' | grep -v -e /usr/lib/ -e /System/Library/; then
  echo "whisper-cli links a non-system library" >&2; exit 1
fi
"$OUT/whisper-cli-universal-apple-darwin" --help >/dev/null 2>&1
ls -lh "$OUT"/whisper-cli-*
