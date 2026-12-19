#!/bin/sh
# Build Caprec for Linux: a .deb, an .rpm and an AppImage in target/release/bundle/.
#   scripts/build-linux.sh                 all three
#   scripts/build-linux.sh deb             only the .deb (or rpm, appimage; comma-separated)
#
# Needs Rust, `cargo install tauri-cli --version "^2"`, and the WebKitGTK build packages, e.g. on
# Debian/Ubuntu: sudo apt install libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev \
#   libxdo-dev libssl-dev patchelf
# The app uses the system ffmpeg at run time (the .deb and .rpm depend on it), so none is bundled.
set -eu
cd "$(dirname "$0")/.."
scripts/fetch-mediapipe.sh
cargo tauri build --bundles "${1:-deb,rpm,appimage}"
ls -lh target/release/bundle/*/*.deb target/release/bundle/*/*.rpm target/release/bundle/*/*.AppImage 2>/dev/null || true
