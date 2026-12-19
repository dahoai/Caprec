# Third-party notices

Caprec source code is licensed under the MIT License; see `LICENSE`.
Third-party components bundled with the app retain their own licenses.
The app bundle's `Contents/Resources` includes the notices, full Apache-2.0
and LGPL-2.1 texts, and the complete generated license report for Rust
dependencies. The report is tracked at
[`licenses/THIRD_PARTY_LICENSES.html`](licenses/THIRD_PARTY_LICENSES.html).

## FFmpeg 9.1

FFmpeg is a separate program bundled with Caprec and is licensed under the
GNU Lesser General Public License, version 2.1 or later. Caprec's build
script uses only LGPL-compatible FFmpeg components; it does not enable GPL
or non-free components.

- License: [`licenses/LGPL-2.1.txt`](licenses/LGPL-2.1.txt)
- Source archive: <https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz>
- Source archive SHA-256:
  `1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433`
- Build recipe: [`scripts/build-ffmpeg.sh`](scripts/build-ffmpeg.sh)
- Additional notice: [`binaries/LICENSE-ffmpeg.md`](binaries/LICENSE-ffmpeg.md)

The source archive is unmodified. The build recipe records the configure
options used to produce Caprec's bundled binary.

## whisper.cpp 1.9.6

`whisper-cli` from whisper.cpp (with ggml) is a separate program bundled with
the macOS app, licensed under the MIT License. Whisper models are not bundled:
Settings downloads them from the official `ggerganov/whisper.cpp` repository
on Hugging Face (MIT), pinned to one commit and checked by SHA-256.

- License: [`licenses/whisper.cpp-MIT.txt`](licenses/whisper.cpp-MIT.txt)
- Source archive: <https://github.com/ggml-org/whisper.cpp/archive/refs/tags/v1.9.6.tar.gz>
- Source archive SHA-256:
  `7ab15dc88022d2425ad94dcffd8abbf1b6d7018089b4e48d6b40780738e0b445`
- Build recipe: [`scripts/build-whisper.sh`](scripts/build-whisper.sh)

## MediaPipe Tasks Vision 0.10.14

The bundled JavaScript and WebAssembly files from `@mediapipe/tasks-vision`
are licensed under the Apache License, Version 2.0.

- License: [`licenses/Apache-2.0.txt`](licenses/Apache-2.0.txt)
- Package: <https://www.npmjs.com/package/@mediapipe/tasks-vision>
- Exact version and file checksums: [`scripts/fetch-mediapipe.sh`](scripts/fetch-mediapipe.sh)

## MediaPipe Selfie Segmenter model

The bundled `selfie_segmenter.tflite` model is identified as Apache-2.0 in
the MediaPipe Image Segmenter model documentation and model card.

- License: [`licenses/Apache-2.0.txt`](licenses/Apache-2.0.txt)
- Model documentation: <https://ai.google.dev/edge/mediapipe/solutions/vision/image_segmenter>
- Model card: <https://huggingface.co/litert-community/MediaPipe-ImageSegmenter-Selfie-Square>
- Download URL and SHA-256: [`scripts/fetch-mediapipe.sh`](scripts/fetch-mediapipe.sh)

## DeskDive

Caprec's Live control consequential-action label list and its input-takeover and loop-guard
patterns (`src/control.rs`, `src/live.rs`) are adapted from DeskDive, an open-source Rust desktop
control tool.

- Project: <https://github.com/lymvista/DeskDive>
- License: MIT OR Apache-2.0, used here under MIT

```
MIT License

Copyright (c) 2026 DeskDive contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Opensky

Caprec's Live control action validation rules and its approach (reading the Accessibility tree
locally, acting on controls by id) are adapted from Opensky, an open-source desktop control assistant.

- Project: <https://github.com/saadkamal/opensky>
- License: MIT
- Copyright 2026 Saad Kamal and Opensky contributors

```
MIT License

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
