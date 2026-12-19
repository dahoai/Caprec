# Caprec

### Love screen recording, hate subscription prompts?

Capture, annotate and share your screen, or tell Caprec what to do and let it work your Mac for you. It's a free, open-source app with no subscription, credit card or Caprec account.
Optional AI, speech and cloud-sharing services are set up by you and may have their own charges.

For macOS 13+ on Apple Silicon and Intel. Everything the app needs is inside Caprec.app—nothing to install with Homebrew.

| Shortcut | Does |
|---|---|
| ⌥S | Region or window screenshot → copied, then opens the annotation editor |
| ⌥⇧F | Full-screen screenshot (the monitor under the mouse) |
| ⌥T | Capture text: select a region and copy only the words in it, read on your Mac (nothing is uploaded) |
| ⌥A | Ask AI: select a region and ask questions about it (goes to the AI server you set up) |
| ⌘\ | Assistant: a floating panel that asks about the current screen (⌘↵ asks, ⌘↑↓←→ move it) |
| ⌥⇧S | Drag a region to record (click once = whole screen). Press again to stop |
| ⌥⇧P | Pause / resume the recording |
| ⌥⇧G | Gallery |
| ⌥D | Dictate: hold and talk, or tap to start and tap to stop. The text is pasted where you were typing |
| ⌥⇧R | Read the selected text aloud (press again to stop) |

All shortcuts can be changed in Settings. The menu bar icon has everything else: 5-second delayed screenshot, full-screen recording, mic / system audio / webcam toggles, last capture, gallery, settings.

## Live: tell your Mac what to do

Press **⌘\**, then type a request, or press **Live** and say it:

- "Open Notes and write hello"
- "Open WhatsApp and find my chat with Sam"
- "What is this error?"

Live reads the app in front of you, then clicks, types, scrolls and opens apps step by step until it's done.

- **You stay in charge.** Move the mouse or press Esc to take over. Clicking a button it recognises as sending, deleting or paying waits for your Confirm.
- **Off limits.** It won't act in terminals, code editors or password fields.
- **Bring your own AI.** It uses your OpenAI API key or your ChatGPT plan (a preview from OpenAI). While it works, screenshots of your screen go to that provider.

It can make mistakes, so watch it work. Full details are under [Features](#features).

## Screenshots

<p align="center">
  <img src="screenshots/editor.png" alt="Caprec annotation editor with a sample walkthrough" width="48%">
  <img src="screenshots/gallery.png" alt="Caprec gallery with a selected sample capture" width="48%">
</p>

## About

Caprec is an independent macOS menu-bar app that brings screenshots, screen recording, annotation, capture management and an AI assistant that can work your apps together. Captures stay on your Mac unless you choose to share them or use a service you configure. No Caprec account is required.

## Features

- **Annotation editor**: arrow, box, ellipse, line, pen, highlighter, text, numbered steps, pixelate/blur, crop; 8 colours, 3 widths, undo/redo; Copy, Save, Save copy, Done (↵ = save + copy + close).
- **Recording**: region or full screen, microphone, **system audio** (no extra driver), click highlights, pause/resume, noise reduction, floating timer with pause / stop / discard (hidden from the recording).
- **Webcam bubble**: circle or rounded square, three sizes, drag anywhere, background blur (MediaPipe, downloads once). It floats on screen, so it is part of the recording.
- **Gallery**: thumbnails by day, filter, search by name or by the words in a screenshot (read once in the background and cached in `.thumbs`), player, frame-accurate trim, GIF export, rename, copy, show in Finder, move to Trash. The same icon toolbar sits on top for images, videos and GIFs, in the gallery and in the editor: copy, text (copy it from an image, transcribe a video), Ask AI, share, print, open, show in Finder, Trash. Actions a kind does not have are greyed out.
- **Text in images**: ⌥T copies the words in a region instead of a picture; "Copy text" in the editor, the gallery and the Last capture menu does the same for a saved screenshot. macOS's Vision framework reads it on your Mac, in any language it supports; nothing is uploaded.
- **Ask AI about a screenshot**: ⌥A, ✦ in the editor (⌘K) or *Ask AI* in the gallery opens a panel beside the image. Ask a question, or pick *What is this?*, *Explain this error*, *Summarize* or *Copy out the text*; follow-up questions keep the conversation. The image goes as the editor shows it (marks, blurs and crop included), scaled to at most 2000 pixels, and only when you press Ask. If it still shows emails, keys, card or phone numbers, Caprec says so once first. Works with any OpenAI-compatible chat server and a model that reads images: OpenAI, Anthropic, Google Gemini, OpenRouter, or Ollama and LM Studio on your own computer (Settings → AI → Advanced has the URLs). Answers are shown as plain text with a Copy button.
- **Live control**: open the Assistant (⌘\) and press **Live** to work by voice or text. Say or type things like “Open WhatsApp and find my chat with Sam”, “Write an email to anna@example.com about Friday”, “Scroll down” or “What is this error?”. For each step Live reads the app in front through macOS Accessibility (its menus and a numbered list of buttons, fields, rows and text, with their labels and values) and takes one screenshot of that display, then sends both to the model (OpenAI `gpt-6.3-astra` through the Responses API by default). On macOS 14 and later the screenshot is taken inside the app with ScreenCaptureKit (Caprec's own windows left out, scaled to at most 2000 pixels); older macOS and Linux keep the system capture tools. The model acts on controls by number, so it presses the real button or field instead of guessing pixels; it can also choose a menu by path (“Chat > Search Chat”), open an app, a web page or a `mailto:` link, type, press shortcuts, scroll, click at a point when a control isn't listed, wait, draw temporary marks, and keep notes. It works through a request on its own (up to 60 steps, pausing if 3 steps in a row leave the screen unchanged or the same action repeats 4 times; waiting, scrolling and key presses may repeat) and only stops to ask when a fact is missing or an action is unclear; what you asked for explicitly it does without asking again. Voice goes through the speech-to-text server in Settings, or Whisper on this Mac: Caprec listens for speech, sends each sentence, and “stop” or “arrête” cancels the current task. Live uses the AI provider's key from Settings → AI. On macOS allow Accessibility (System Settings → Privacy & Security → Accessibility). On Linux Live uses `xdotool` (clicks follow the display's scale on HiDPI screens) and screenshots only, without a control list. A session stops when you press **Stop live**, **Esc**, hide the Assistant, or quit; on macOS any physical key, click, scroll or pointer move more than 3 px from where Live put the pointer hands control back to you and keeps the session open (Linux keeps its pointer check during actions), and Live waits 300 ms before each click so a nudge cancels it instead of clicking. Clicking or choosing a control or menu whose label contains a word like Send, Delete, Remove, Trash, Buy, Pay, Purchase, Checkout, Publish, Post, Order, Commit, Push, Submit, Approve, Allow, Grant, Revoke or Permissions, or pressing Delete/Backspace, pauses before acting and shows a Confirm / Cancel card in the Assistant panel; only clicking Confirm in that panel runs it (speech or a typed yes cannot approve it). Live remembers: only the newest screen stays in the conversation, it saves a short list of recent requests and how they ended, and keeps notes when you say things like “remember that I use Arc” (never passwords, keys or card numbers); both are sent to the model as data, not instructions, in the next session. A provider error or failed capture shows a red line and Live waits for your next request; a wrong key, no quota or an unknown model stops it with a clear message. Settings → Models → Live control has a switch for memory and a **Clear Live memory** button. Screenshots are held only in memory on macOS 14+ (older macOS and Linux use temporary files in Caprec's private temp folder), never added to the gallery, clipboard, editor or sharing, and screen marks are hidden from Caprec's own captures. Live refuses to click, type, press keys or choose menus while the app in front is a terminal or another app that runs code (Script Editor, Automator, Shortcuts, VS Code, Cursor, Zed…) or a password field is active, whatever the screen says. Saved requests hide keys and card numbers, and a request that mentions a password is not kept. Live opens a link only to a site or email address you wrote in a request (“bbc.co.uk” also covers news.bbc.co.uk; a brand name like “Google” or a domain from an email address is not enough). For anything else it holds the link and asks “Open …?” naming it exactly, and opens it only after a plain yes from you, so text on screen cannot make it send what it sees to someone else's site or address. Shortcuts follow your keyboard layout (AZERTY, QWERTZ…), and a failed batch tells the model which steps already ran. The model treats screen content and speech as untrusted data, but actions run at your own risk: watch it work and take over at any time.
- **Assistant panel**: ⌘\ opens a translucent floating panel that stays above other windows on every Space, including full-screen apps. On macOS it uses real system glass behind the page (Liquid Glass on macOS 26 and later, HUD vibrancy on older releases); the recording controls and dictation pill use the same material. On Linux it keeps CSS translucency. Type a question or a request and press ↵ (or ⌘↵ from anywhere): it runs like Live control, under the same rules, with the same actions, Confirm card and takeover, but without the microphone, so “What is this error?” gets an answer and “Open Notes and write hello” gets done. Follow-ups continue the conversation; **New** starts over. Where Caprec cannot act (no Accessibility permission, or a provider without the Responses API) it captures the display once, sends it with your question to the Ask AI server and shows a plain answer with the reason under it. Nothing is captured while no request is running, the screenshot never enters the gallery, clipboard or last capture, and the raw image never reaches the page. Hiding the panel stops a running request. The panel is excluded from Caprec's own screenshots and recordings (macOS content protection), so it is not in what Caprec captures; other capture software may still see it, and on Linux the window is in captures. ⌘↑↓←→ move it, Escape hides it. One request at a time.
- **Transcribe recordings, offline**: *Transcribe* in the gallery writes down what is said in a recording (microphone and system audio, as recorded) with [whisper.cpp](https://github.com/ggml-org/whisper.cpp) on your computer, nothing uploaded, and saves `<name>.txt` and `<name>.srt` subtitles next to it. The gallery shows the transcript and searches it. Dictation uses Whisper too when no speech-to-text server is set. On macOS whisper.cpp's `whisper-cli` ships inside the app (built from source with Metal by `scripts/build-whisper.sh`); in Settings → Transcription pick a model (Tiny 78 MB, Base 148 MB, Base English 148 MB, Small 488 MB or Large v3 Turbo 574 MB) and press **Download**: it comes from the official `ggerganov/whisper.cpp` repository on Hugging Face, pinned to one commit, is checked against its SHA-256 before it is kept in Caprec's support folder (`whisper/`), and can be deleted there again. **Advanced** takes your own ggml model file or another `whisper-cli`. On Linux install whisper.cpp (`whisper-cli` on PATH). Without Whisper, *Transcribe* sends the audio to the speech-to-text server instead (plain text, up to about 13 minutes).
- **Private details before sharing**: before a screenshot gets a public link, Caprec looks for email addresses, API keys and tokens, card numbers and phone numbers (read on your Mac). If it finds any, the screenshot opens in the editor with them outlined: *Blur and share*, *Share as is* or *Cancel*. Settings can blur them automatically instead, or turn the check off. Copying and saving are never checked, and the editor's Share uploads what you see without saving over your original.
- **Share links**: upload to your own S3-compatible bucket (Cloudflare R2's free tier works well) and copy `https://<your domain>/s/<random>/<name>`. Stop sharing deletes the upload; deleting a capture removes its link too. Optional: share every new capture automatically.
- **Dictation**: the bundled ffmpeg records the chosen mic (16 kHz WAV), a speech-to-text server writes it down, an optional chat server cleans it up (punctuation, no "um"; or the exact words; or your own extra instructions), then Caprec pastes it with ⌘V (needs Accessibility once; otherwise it is only copied).
- **ChatGPT plan**: Settings → AI → *Continue with ChatGPT* runs the Assistant, Ask AI, Live control and dictation clean-up on your own ChatGPT plan instead of an API key. You sign in in your browser; Caprec then offers the models your plan includes. The plan does not cover audio, so speech to text and read aloud still use your API key, or Whisper on this Mac. A job with its own server under Advanced keeps that server. When the plan reaches its limit Caprec says so and stops; it never switches to your API key by itself. OpenAI offers this as a preview for open-source and locally run apps.
- **Listen**: the Assistant's **Listen** button writes down a call, meeting or video: your microphone as *Me* and the computer's sound as *Them*, cut at pauses so words stay whole. Ask about it while it runs. Each conversation is saved as a text file, with a summary added when you press Listen again to stop, in `Conversations` inside your captures folder, readable only by you (Settings can turn this off). Hiding the Assistant stops listening. Use headphones on calls, and tell people you are transcribing them.
- **AI provider**: Settings → AI takes one provider and one API key for everything: the Assistant and Ask AI, Live control, dictation clean-up, speech to text and read aloud. Choose OpenAI and paste your key, or another OpenAI-compatible server by its base URL. The key is kept in `secrets.json` (readable only by you) as `ai_api_key` and sent only to that provider; `caprec --set-key ai < key.txt` also stores it. Each job has a sensible model (Assistant and clean-up `gpt-5.4-mini`, Live `gpt-6.3-astra`, speech to text `gpt-4o-mini-transcribe`, read aloud `gpt-4o-mini-tts`) that you can change under Advanced. Speech to text can run on this Mac with Whisper instead. Advanced also lets one job use a different server with its own key (for example Deepgram for speech to text, a local model for clean-up, or a self-hosted voice); such a server never receives the provider's key. Settings made before this change are folded in once: every job that used the provider's address with the same key now shares it, and the others stay as their own servers. Live needs OpenAI's Responses API. Live checks: `CAPREC_ASK_URL=… CAPREC_ASK_MODEL=… CAPREC_ASK_KEY=… cargo test -- --ignored live_ask`, `CAPREC_WHISPER_MODEL=… cargo test -- --ignored live_whisper`, `CAPREC_STT_URL=… cargo test -- --ignored live_stt`, `CAPREC_LLM_URL=… CAPREC_LLM_MODEL=… CAPREC_LLM_KEY=… cargo test -- --ignored live_cleanup`, `CAPREC_TTS_URL=… CAPREC_TTS_KEY=… cargo test -- --ignored live_tts`.
- **Read aloud**: select text in any app and press ⌥⇧R. Caprec copies it with ⌘C (needs Accessibility), puts your previous clipboard text back, and plays the speech (up to 4,096 characters).
- **Microphone**: pick the input (Settings → Recording), boost it 0–24 dB with a limiter so it never clips, and test it on a live meter. The boost applies to recordings, dictation and every meter.
- **Side launcher**: a slim bar of buttons (screenshot, full screen, record, dictate, gallery, assistant) on the right or left edge. Drag it anywhere: it snaps to the nearer edge and remembers the height. Auto-hide shrinks it to a thin handle until the mouse touches that edge. It never takes focus and is hidden from captures.
- **Settings**: captures folder, after-capture behaviour, audio, camera, launcher, shortcuts.

Captures go to `~/Movies/caprec` by default. Settings: `~/Library/Application Support/caprec/settings.json` (API keys are in `secrets.json` there and the ChatGPT sign-in in `chatgpt.json`, both readable only by your user).

## Privacy and data

Captures and settings stay on this Mac unless you choose to share or use a configured server. Every AI feature talks to the AI provider in Settings → AI, or to a job's own server if you set one under Advanced. With *Use my ChatGPT plan* on, the Assistant, Ask AI, Live and clean-up requests go to OpenAI under your ChatGPT account. Dictation sends microphone audio there for speech to text (unless speech to text runs on this Mac with Whisper); if clean-up is on, the transcript goes there too. Read aloud sends the selected text. Ask AI sends the screenshot as shown in the editor and your questions, only when you press Ask. The assistant panel works like Live (below) on what you type, without the microphone; when it can only answer, it sends one screenshot of the display under your pointer with your question. Transcribing with Whisper stays on your computer; without Whisper, a recording's audio goes to the speech-to-text server. Sharing uploads captures to your configured S3-compatible bucket, which must be publicly served for links to work. Use servers you trust. Caprec requires HTTPS for remote endpoints; plain HTTP is allowed for localhost, and speech services may also use HTTP on a Tailscale IPv4 address (`100.64.0.0/10`). Webcam background-blur files are downloaded and checksum-verified at build time, then run locally. Whisper models are downloaded only when you press Download in Settings, from Hugging Face (huggingface.co and its hf.co download servers), and kept only if their SHA-256 matches the official file. While Live works on a request, each step sends a screenshot of the display it acts on, plus the names, labels and values of the controls in the app in front (which can include message previews and contact names), to the configured Live server (OpenAI by default). Spoken requests go to your speech-to-text server (or stay local with Whisper); the microphone is open only while the session runs. Live memory (notes you asked it to keep and a short list of recent requests with how they ended) is stored in `live-memory.json` next to your settings, readable only by you, and sent to the Live server with each request; notes are treated as data and never allow an action by themselves. Turn it off or clear it in Settings. Screenshots are temporary, deleted after each capture, never saved to the gallery or kept by Caprec, but the provider processes them under its own policies and may charge for usage. Live can move the mouse and type with Accessibility; while it acts, Caprec's panel lets clicks pass through and gives keyboard focus back to the app in the screenshot, and Live refuses to type into Caprec's own panel. You can stop it at any time from the panel, with Esc, by moving the mouse while it acts, or by quitting Caprec.

## Install on a Mac

Download `Caprec_<version>_universal.dmg` from the [latest release](https://github.com/dahoai/Caprec/releases/latest), open it, and drag Caprec to Applications. It is not notarized by Apple yet, so macOS
blocks the first launch: go to System Settings → Privacy & Security and press **Open Anyway**.

Then allow Caprec in Privacy & Security → Screen & System Audio Recording, Microphone and Camera when asked.
Opening Caprec at login can be enabled in Settings → Open Caprec at login.

## Linux

Caprec also runs on Linux desktops with a system tray (GNOME needs the AppIndicator extension). Build it with
`scripts/build-linux.sh`, which makes a `.deb`, an `.rpm` and an AppImage in `target/release/bundle/`. On Debian or
Ubuntu the build needs Rust 1.90 or later, `cargo install tauri-cli --version "^2"`, and:

```sh
sudo apt install libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev patchelf
```

Linux uses the system ffmpeg instead of a bundled one; the `.deb` and `.rpm` depend on it, and the AppImage needs it
installed. Other tools are optional and turn on features when present:

| Feature | X11 | Wayland |
|---|---|---|
| Screenshots | built in (ffmpeg `x11grab` + Caprec's region picker) | `grim` + `slurp`, `gnome-screenshot` or `spectacle` |
| Screen recording | built in (ffmpeg `x11grab`) | `wf-recorder` (wlroots compositors such as Sway and Hyprland) |
| Mic and system audio | PulseAudio or PipeWire (`pactl`) | same, but `wf-recorder` takes one source: the mic when it is on, else system audio |
| Click highlights | built in (a ripple drawn by Caprec's cursor window) | not available: Wayland does not let apps read the mouse buttons |
| Assistant Listen, system audio side | built in (the default output's monitor, `@DEFAULT_MONITOR@`) | same |
| Clipboard | built in | built in from Caprec's windows; `wl-clipboard` for hotkeys and the tray menu |
| Dictation paste, read aloud selection | `xdotool` | `wtype`, `wl-clipboard` |
| Text in images | `tesseract` | same |
| Offline transcription | `whisper-cli` from whisper.cpp; the model downloads from Settings | same |
| Notifications, folder picker | `notify-send`, `zenity` or `kdialog` | same |

Captures go to `~/Videos/caprec` and settings to `~/.config/caprec`. Global shortcuts work on X11; on Wayland use
the tray menu, or bind your compositor's shortcuts to the actions you use. GNOME and KDE on Wayland do not allow
apps to record the screen without a portal, which Caprec does not use yet, so recording there needs an X11 session.

## Build

macOS builds must run on macOS and need Xcode Command Line Tools (including `clang`, `make` and `lipo`), Rust 1.90 or later, and
`cargo install tauri-cli --version "^2"`, plus `rustup target add x86_64-apple-darwin aarch64-apple-darwin`.
Install the command-line tools with `xcode-select --install` if they are not already present.

```sh
scripts/build-app.sh             # target/universal-apple-darwin/release/bundle/{macos/Caprec.app,dmg/*.dmg}
scripts/build-app.sh --install   # also replaces /Applications/Caprec.app and opens it
```

The app build script runs `scripts/build-ffmpeg.sh` (a small LGPL ffmpeg, about 8 MB for both chips, from the
SHA-256-verified 9.1 source) and `scripts/fetch-mediapipe.sh` (the webcam blur model, pinned by SHA-256). Both outputs
are git-ignored. To run the app from source outside the build script, run these scripts first; unit tests do not need
the downloaded assets.

### Signing

macOS ties Screen Recording, Microphone and Camera approval to the app's signature. The build
uses the keychain certificate **caprec local signing** when it exists; otherwise it signs ad-hoc
and macOS may ask for permissions again after updates. This self-signed identity is only for your
own development builds: create your own certificate and never share its private key or use it to
sign public releases.

```sh
tmp="$(mktemp -d)"
trap 'rm -f "$tmp/c.cnf" "$tmp/k.pem" "$tmp/c.pem" "$tmp/c.p12"; rmdir "$tmp"' EXIT
cat > "$tmp/c.cnf" <<'CNF'
[req]
distinguished_name = dn
x509_extensions = ext
prompt = no
[dn]
CN = caprec local signing
[ext]
basicConstraints = critical, CA:false
keyUsage = critical, digitalSignature
extendedKeyUsage = critical, codeSigning
CNF
openssl req -x509 -newkey rsa:2048 -nodes -keyout "$tmp/k.pem" -out "$tmp/c.pem" -days 3650 -config "$tmp/c.cnf"
openssl pkcs12 -export -legacy -inkey "$tmp/k.pem" -in "$tmp/c.pem" -name "caprec local signing" -out "$tmp/c.p12" -passout pass:tmp
security import "$tmp/c.p12" -k ~/Library/Keychains/login.keychain-db -P tmp -T /usr/bin/codesign
```

For public releases, sign and notarize with your own Apple Developer ID; never ship a self-signed
development build as a trusted release. Set `APPLE_SIGNING_IDENTITY` and Tauri's notarization
variables (`APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID`); `APPLE_PASSWORD` should be an
app-specific password. Keep these credentials in a private keychain or CI secrets, never in the
repository.

## Share links setup

Settings → Sharing → Advanced: endpoint URL, bucket, region (`auto` for R2), access key ID, secret access key, and the public
URL that serves the bucket. **Test** uploads a small file, opens it at the public URL and deletes it. From a terminal:
`/Applications/Caprec.app/Contents/MacOS/caprec --test-share`.

Cloudflare R2: create a bucket, connect a custom domain to it (Settings → Public access), and create an R2 API token
with Object Read & Write on that bucket only. The endpoint is `https://<account id>.r2.cloudflarestorage.com`.
Uploads are signed in the app (AWS Signature V4); no AWS CLI needed.

## How it works

`screencapture` (built into macOS) does all capture (`-i` screenshots; `-v -R -k -g -A` region video with clicks, mic and system audio).
A pause ends the current segment; the bundled ffmpeg (`Contents/MacOS/ffmpeg`) joins the segments, mixes mic + system audio and optionally denoises (`afftdn`).
On Linux, ffmpeg `x11grab` and `pulse` (or `wf-recorder` on Wayland) do the capture instead, and the system ffmpeg joins the segments.
Rust (`src/`) runs the menu bar, shortcuts, capture and files; the windows are plain HTML/JS in `ui/`.
The region overlay is created hidden at launch so it appears instantly.

## License

Caprec is licensed under the MIT License. See [`LICENSE`](LICENSE) and
[`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) for bundled components'
separate license terms. The app bundle includes these notices, full Apache-2.0
and LGPL-2.1 license texts, and a license report for Rust dependencies under
`Contents/Resources`.
