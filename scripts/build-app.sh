#!/bin/sh
# Build Caprec.app and Caprec_<version>_universal.dmg (Apple Silicon + Intel, macOS 13+).
#   scripts/build-app.sh             build
#   scripts/build-app.sh --install   build, then replace /Applications/Caprec.app and open it
#
# Signing: APPLE_SIGNING_IDENTITY if set, else the keychain certificate "caprec local signing"
# (see README), else ad-hoc. A fixed certificate keeps macOS permissions across updates.
set -eu
cd "$(dirname "$0")/.."
[ -x binaries/ffmpeg-universal-apple-darwin ] || scripts/build-ffmpeg.sh
[ -x binaries/whisper-cli-universal-apple-darwin ] || scripts/build-whisper.sh
scripts/fetch-mediapipe.sh
CERT="caprec local signing"
if [ -z "${APPLE_SIGNING_IDENTITY:-}" ] && security find-certificate -c "$CERT" >/dev/null 2>&1; then
  export APPLE_SIGNING_IDENTITY="$CERT"
fi
for ARCH in aarch64 x86_64; do
  SWIFT_ARCH="$ARCH"
  [ "$ARCH" != aarch64 ] || SWIFT_ARCH=arm64
  xcrun swiftc -O -parse-as-library -target "$SWIFT_ARCH-apple-macos13.0" \
    native/listen-system.swift -o "binaries/caprec-listen-system-$ARCH-apple-darwin"
done
lipo -create binaries/caprec-listen-system-aarch64-apple-darwin \
  binaries/caprec-listen-system-x86_64-apple-darwin -output binaries/caprec-listen-system-universal-apple-darwin
cargo tauri build --target universal-apple-darwin \
  --config '{"bundle":{"externalBin":["binaries/ffmpeg","binaries/caprec-listen-system","binaries/whisper-cli"]}}'
BUNDLE=target/universal-apple-darwin/release/bundle
ls -lh "$BUNDLE"/dmg/*.dmg
if [ "${1:-}" = --install ]; then
  pkill -x caprec || true
  rm -rf /Applications/Caprec.app
  cp -R "$BUNDLE/macos/Caprec.app" /Applications/
  open /Applications/Caprec.app
  echo "Installed /Applications/Caprec.app"
fi
