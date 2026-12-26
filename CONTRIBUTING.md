# Contributing

Thanks for considering a contribution. Caprec is a menu-bar app for macOS and Linux built
with Rust, Tauri, and plain HTML/CSS/JavaScript.

## Development setup

- macOS 13 or later
- Xcode Command Line Tools (`clang`, `make`, and `lipo`)
- Rust 1.90 or later and Cargo
- Tauri CLI 2: `cargo install tauri-cli --version "^2"`
- Rust targets: `rustup target add x86_64-apple-darwin aarch64-apple-darwin`

On Linux, install the packages listed under Linux in the README instead of the
Xcode tools and Apple targets; `scripts/build-ffmpeg.sh` is not needed there.
Platform code lives in `src/mac.rs` and `src/linux.rs`, which offer the same
functions; `xvfb-run -a cargo test -- --ignored live_x11` checks screenshots and
recording on a virtual display. `tests/gnome/run.sh` starts a real GNOME Shell without a screen, with its own
home folder, and checks Live control's hands there: run it after touching `linux/gnome-extension`,
`src/gnome.rs`, `src/control_linux.rs` or `src/portal.rs`.

For camera background blur and capture/encoding features, prepare the ignored
build assets with:

```sh
scripts/build-ffmpeg.sh
scripts/fetch-mediapipe.sh
```

Run the automated checks before opening a pull request:

```sh
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

## Pull requests

- Keep changes focused and explain user-visible behavior changes.
- Add or update tests for behavior changes.
- Do not commit generated binaries, captures, API keys, bucket credentials,
  personal device identifiers, or local configuration.
- Changes to bundled dependencies must update `THIRD_PARTY_NOTICES.md` and
  preserve their license files.
- The project is MIT-licensed; see `LICENSE`.
- When changing Rust dependencies, regenerate `licenses/THIRD_PARTY_LICENSES.html`:

  ```sh
  cargo install cargo-about --version 0.9.3 --locked --features cli
  scripts/generate-license-report.sh
  ```

## Reporting issues

Do not attach recordings, screenshots, API keys, or other private data to
public issues. Include macOS version, Mac architecture, reproduction steps,
and relevant sanitized logs instead.
