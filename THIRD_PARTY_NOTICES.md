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

## Parakeet (downloaded on request, not bundled)

Settings → Transcription can download Parakeet. None of these files are part of
Caprec or its repository; each is fetched from sherpa-onnx's official GitHub
releases, or for the model its author's Hugging Face repository, only when the
user presses Download, and pinned by size and SHA-256 in
[`src/parakeet.rs`](src/parakeet.rs).

| File | License |
|---|---|
| sherpa-onnx 2.0.4 shared build (`sherpa-onnx-vad-with-offline-asr` and its `libonnxruntime`), macOS universal2 or Linux x64 | [Apache-2.0](https://github.com/k2-fsa/sherpa-onnx/blob/v2.0.4/LICENSE) (bundles [ONNX Runtime](https://github.com/microsoft/onnxruntime), MIT) |
| Parakeet TDT 0.6B v3, int8 sherpa-onnx export, by NVIDIA | [CC-BY-4.0](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3) (weights), Apache-2.0 (sherpa-onnx packaging) |
| Silero VAD v5 | [MIT](https://github.com/snakers4/silero-vad/blob/master/LICENSE) |

Attribution for the model, as CC-BY-4.0 asks: "parakeet-tdt-0.6b-v3" by NVIDIA,
licensed under CC-BY-4.0, used unchanged in sherpa-onnx's int8 ONNX export.

## Supertonic 3 (downloaded on request, not bundled)

Settings → Read aloud can download local speech (Supertonic 3). None of these
files are part of Caprec or its repository; both archives are fetched from
sherpa-onnx's official GitHub releases only when the user presses Download, and
pinned by size and SHA-256 in [`src/local_tts.rs`](src/local_tts.rs).

| File | License |
|---|---|
| sherpa-onnx 2.0.4 shared build (`sherpa-onnx-offline-tts` and its `libonnxruntime`), macOS universal2 or Linux x64 | [Apache-2.0](https://github.com/k2-fsa/sherpa-onnx/blob/v2.0.4/LICENSE) (bundles [ONNX Runtime](https://github.com/microsoft/onnxruntime), MIT) |
| Supertonic 3 int8 ONNX model, `sherpa-onnx-supertonic-3-tts-int8-2026-05-11`, by Supertone | [OpenRAIL-M](https://huggingface.co/Supertone/supertonic-3/blob/main/LICENSE) (model), MIT (sherpa-onnx packaging) |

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

## Skyfall

Caprec's instant Live commands (`src/instant.rs`: the phrase grammar, the browser shortcut table,
the site search templates and the "open the apps, give the rest to the model" split) are adapted
from Skyfall's instant layer, and the choice of Parakeet behind Silero VAD for offline speech comes
from Skyfall's speech benchmark.

- Project: <https://github.com/PycKamil/skyfall>
- License: MIT

```
MIT License

Copyright (c) 2026 Kamil Pyć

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
