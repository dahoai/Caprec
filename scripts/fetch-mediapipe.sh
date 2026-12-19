#!/bin/sh
# Put the webcam background-blur files (MediaPipe Tasks Vision 0.10.14, Apache-2.0) inside the app,
# so no code is loaded from the internet at run time. Each file is pinned by its sha256.
set -eu
cd "$(dirname "$0")/.."
OUT=ui/vendor/mediapipe
CDN=https://cdn.jsdelivr.net/npm/@mediapipe/tasks-vision@0.10.14
MODEL=https://storage.googleapis.com/mediapipe-models/image_segmenter/selfie_segmenter/float16/1/selfie_segmenter.tflite
mkdir -p "$OUT"
if command -v shasum >/dev/null; then SHA256="shasum -a 256"; else SHA256=sha256sum; fi
get() { # url file sha256
  [ -f "$OUT/$2" ] || curl -fsSL -o "$OUT/$2" "$1"
  echo "$3  $OUT/$2" | $SHA256 -c - >/dev/null || { rm -f "$OUT/$2"; echo "checksum mismatch: $2" >&2; exit 1; }
}
get "$CDN/vision_bundle.mjs" vision_bundle.mjs e77f281f9619150d937023c355bae170e9120e3b9e43f1e23a2a7bee07197669
get "$CDN/wasm/vision_wasm_internal.js" vision_wasm_internal.js 9440cf0cc0cea21800e31581ec32aeedcc5fbf9df4509796bbc7d3f99e52ab9c
get "$CDN/wasm/vision_wasm_internal.wasm" vision_wasm_internal.wasm f82a8e6c05e08a44cc9f9e7ec5f845935bcbb1b1500ebe8c2f4812fb4e2917dc
get "$MODEL" selfie_segmenter.tflite 191ac9529ae506ee0beefa6b2c945a172dab9d07d1e802a290a4e4038226658b
echo "MediaPipe files ready in $OUT"
