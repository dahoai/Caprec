#!/bin/sh
# Build the small ffmpeg that ships inside Caprec.app, for Apple Silicon and Intel, and join them
# into one universal binary. Only what Caprec uses is compiled in (LGPL, no outside libraries:
# VideoToolbox for H.264, AVFoundation for the dictation mic, system zlib), so it is a few MB instead of ~80.
#
#   scripts/build-ffmpeg.sh            -> binaries/ffmpeg-{aarch64,x86_64,universal}-apple-darwin
set -eu

VERSION=9.1
SHA256=$(cat "$(dirname "$0")/ffmpeg-$VERSION.sha256")
MIN_MACOS=13.0
ROOT=$(cd "$(dirname "$0")/.." && pwd)
WORK=${FFMPEG_WORK:-$HOME/Library/Caches/caprec-ffmpeg}
OUT=$ROOT/binaries
mkdir -p "$WORK" "$OUT"
cd "$WORK"

TARBALL=ffmpeg-$VERSION.tar.xz
[ -f "$TARBALL" ] || curl -fsSLO "https://ffmpeg.org/releases/$TARBALL"
echo "$SHA256  $TARBALL" | shasum -a 256 -c -

COMPONENTS="
  --enable-protocol=file,pipe
  --enable-indev=avfoundation
  --enable-demuxer=mov,concat,gif,image2,mp3,wav
  --enable-muxer=mp4,mov,gif,image2,wav,null,pcm_s16le
  --enable-decoder=h264,hevc,aac,mp3,pcm_s16le,pcm_s24le,pcm_f32le,pcm_s16be,png,gif,mjpeg
  --enable-encoder=h264_videotoolbox,aac,gif,mjpeg,png,pcm_s16le
  --enable-parser=h264,hevc,aac,png,gif,mjpeg
  --enable-bsf=h264_mp4toannexb,hevc_mp4toannexb,aac_adtstoasc,extract_extradata,null
  --enable-filter=scale,fps,split,palettegen,paletteuse,amix,afftdn,aresample,aformat,format,null,anull,setpts,asetpts,trim,atrim,copy,acopy,volumedetect,volume,alimiter
"

build() { # $1 = arm64 | x86_64
  dir=build-$1
  rm -rf "$dir" && mkdir "$dir" && tar -xf "$TARBALL" -C "$dir" --strip-components 1
  cd "$dir"
  flags="-arch $1 -mmacosx-version-min=$MIN_MACOS"
  extra=""
  [ "$1" = x86_64 ] && [ "$(uname -m)" = arm64 ] && extra="--enable-cross-compile --arch=x86_64 --target-os=darwin --disable-x86asm"
  # shellcheck disable=SC2086
  ./configure --cc=clang --extra-cflags="$flags" --extra-ldflags="$flags" $extra \
    --disable-everything --disable-autodetect --disable-doc --disable-debug --disable-network \
    --disable-ffplay --disable-ffprobe --enable-static --disable-shared --enable-small \
    --enable-videotoolbox --enable-avfoundation --enable-zlib $COMPONENTS >/dev/null
  make -j"$(sysctl -n hw.ncpu)" ffmpeg >/dev/null
  strip ffmpeg
  cd ..
}

build arm64
build x86_64
cp build-arm64/ffmpeg "$OUT/ffmpeg-aarch64-apple-darwin"
cp build-x86_64/ffmpeg "$OUT/ffmpeg-x86_64-apple-darwin"
lipo -create build-arm64/ffmpeg build-x86_64/ffmpeg -output "$OUT/ffmpeg-universal-apple-darwin"
ls -lh "$OUT"
