<div align="center">

<img src="icons/icon.png" alt="Caprec icon" width="128" height="128">

# Caprec

**An open-source screen recorder, screenshot annotator, and AI assistant for macOS and Linux.**

Capture, annotate, record, and share your screen — and let Caprec's optional AI assistant read, answer, or act on what's on screen.

[![GitHub stars](https://img.shields.io/github/stars/dahoai/Caprec?style=flat-square&logo=github&label=stars)](https://github.com/dahoai/Caprec/stargazers)
[![Latest release](https://img.shields.io/github/v/release/dahoai/Caprec?style=flat-square&label=release)](https://github.com/dahoai/Caprec/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/dahoai/Caprec/total?style=flat-square&logo=github&label=downloads)](https://github.com/dahoai/Caprec/releases)
[![MIT License](https://img.shields.io/github/license/dahoai/Caprec?style=flat-square&label=license)](LICENSE)
![Platforms](https://img.shields.io/badge/platform-macOS%2013%2B%20%7C%20Linux-2f2f2f?style=flat-square)
![Built with](https://img.shields.io/badge/built%20with-Rust%20%2B%20Tauri-000000?style=flat-square&logo=rust)

</div>

<p align="center">
  <img src="screenshots/launcher.png" alt="Rendering of the Caprec side launcher: a slim vertical bar with buttons for the Assistant, region screenshot, full-screen screenshot, recording, dictation, and gallery" width="600">
</p>

## Overview

Caprec is a menu-bar app that puts everyday screen work in one place: screenshots, annotation, screen recording, a searchable gallery, offline transcription, dictation, and an optional AI assistant that can answer questions or carry out tasks in your apps. It is built with Rust, Tauri, and plain HTML/CSS/JavaScript, and is free and open source under the MIT license.

Core capture, annotation, and gallery features run entirely on your computer. Optional AI, speech, and cloud-sharing features connect only to services you configure yourself — an OpenAI-compatible provider, a local Whisper model, or your own S3-compatible bucket.

## Table of Contents

- [Screenshots](#screenshots)
- [Features](#features)
- [Installation](#installation)
- [Keyboard shortcuts](#keyboard-shortcuts)
- [AI assistant](#ai-assistant)
- [Sharing links](#sharing-links)
- [Privacy and data](#privacy-and-data)
- [Building from source](#building-from-source)
- [Project status](#project-status)
- [Contributing](#contributing)
- [Star history](#star-history)
- [License](#license)

## Screenshots

<p align="center">
  <img src="screenshots/editor.png" alt="Caprec annotation editor showing a screenshot with blur, an arrow, and text annotations" width="80%">
</p>

<p align="center">
  <img src="screenshots/gallery.png" alt="Caprec gallery with thumbnails, search, and a selected capture" width="80%">
</p>

<p align="center">
  <img src="screenshots/menu.png" alt="Caprec menu bar icon with its menu open: screenshots, recording, assistant, dictation, audio toggles, gallery, and settings" width="281">
</p>

<p align="center"><sub>The side launcher is shown at the top of this page (rendered from the app's UI — it is hidden from screenshots and recordings), followed here by the annotation editor, the gallery, and the Caprec menu bar menu.</sub></p>

## Features

### Screenshots and annotation

- **Fast capture** — `⌥S` takes a region or window screenshot, copies it, and opens the annotation editor. `⌥⇧F` takes a full-screen screenshot of the monitor under the mouse. The menu bar also offers a 5-second delayed screenshot.
- **Annotation editor** — arrow, box, ellipse, line, pen, highlighter, text, numbered steps, pixelate/blur, and crop tools; eight colors, three widths, undo/redo; Copy, Save, Save Copy, and Done (`↵` saves, copies, and closes).
- **Capture text (OCR)** — `⌥T` lets you select a region and copies only the words in it, read locally with macOS's Vision framework in any language it supports and never uploaded. "Copy text" in the editor, gallery, and Last capture menu does the same for a saved screenshot. On Linux this uses `tesseract`.

### Screen recording

- **Region or full screen** — `⌥⇧S` starts a recording (click once for the whole screen); press again to stop. `⌥⇧P` pauses and resumes.
- **Microphone and system audio** — pick the input in Settings → Recording, boost it 0–24 dB with a limiter so it never clips, and test it on a live meter. System audio is recorded with no extra driver. Optional noise reduction, click highlights, and pause/resume are built in. A floating timer with pause, stop, and discard stays hidden from the recording.
- **Webcam bubble** — circle or rounded square, three sizes, draggable anywhere, with background blur (MediaPipe, downloads once). It floats on screen and is included in the recording.
- **Segment-aware recording** — a pause ends the current segment; the bundled ffmpeg joins the segments, mixes microphone and system audio, and optionally denoises (`afftdn`).

### Gallery and capture management

- Thumbnails grouped by day, filters for images/videos/GIFs, and search by name, recognized text in screenshots, or transcripts.
- Video player, frame-accurate trim, GIF export, rename, copy, show in Finder, and move to Trash.
- One shared toolbar for images, videos, and GIFs — in both the gallery and the editor: copy, copy text/transcribe, Ask AI, share, print, open, show in Finder, and Trash. Actions a file type doesn't support are greyed out.
- Screenshot text is read once in the background and cached in `.thumbs`, so search stays fast.

### Dictation, transcription, and speech

- **Dictation (`⌥D`)** — hold to talk, or tap to start and tap again to stop. The text is pasted where you were typing (needs Accessibility; otherwise it is copied). The bundled ffmpeg records 16 kHz WAV; a speech-to-text server writes it down, and an optional chat server cleans it up (punctuation, no "um"; exact words; or your own extra instructions) before `⌘V` pastes it.
- **Offline transcription** — *Transcribe* in the gallery writes down what is said in a recording on your computer and saves `<name>.txt` and `<name>.srt` beside it. The gallery shows and searches the transcript. Settings → Transcription offers two engines:
  - **[whisper.cpp](https://github.com/ggml-org/whisper.cpp)** — on macOS, `whisper-cli` ships inside the app (built with Metal by `scripts/build-whisper.sh`). Choose a model (Tiny 78 MB, Base 148 MB, Base English 148 MB, Small 488 MB, or Large v3 Turbo 574 MB) and press **Download** — it comes from the official `ggerganov/whisper.cpp` repository on Hugging Face, pinned to one commit and checked against its SHA-256, and can be removed again. **Advanced** accepts your own ggml model file or another `whisper-cli`. On Linux, install whisper.cpp (`whisper-cli` on PATH).
  - **Parakeet v3** — NVIDIA's Parakeet TDT 0.6B v3 run by [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) with Silero VAD cutting the audio at pauses. About 740 MB, it understands 25 European languages and picks the language itself, transcribes about ten times faster than real time on an ordinary processor, and needs nothing installed (works on macOS and Linux x86-64). **Download** fetches the program and voice detector from sherpa-onnx's GitHub releases and the model from its author's Hugging Face repository, each pinned by size and SHA-256 and checked before anything is unpacked; **Delete** removes them. Press **Use** and dictation, Listen, Live's voice, and *Transcribe* all use it.
  Without either engine, *Transcribe* sends audio to the speech-to-text server instead (plain text, up to about 13 minutes). Dictation also uses Whisper or Parakeet when no speech-to-text server is set.
- **Read aloud (`⌥⇧R`)** — reads selected text aloud in any app (up to 4,096 characters); press again to stop. Caprec copies the selection with `⌘C` (needs Accessibility) and restores your previous clipboard text. Settings → Read aloud picks how it speaks: the AI provider's speech model, your own OpenAI-compatible speech server, or **Supertonic (local, offline)** — Supertone's small CPU-only model (about 197 MB, 31 languages, 10 voices F1–F5 / M1–M5, language detected from the text or fixed in Settings) run by sherpa-onnx, with each sentence synthesized while the previous one plays. Selecting Supertonic downloads the pinned program and model from sherpa-onnx's GitHub releases and checks them by SHA-256 first; nothing is uploaded while it speaks.

### AI features

Use your own OpenAI-compatible provider or ChatGPT plan for all AI features. See [AI assistant](#ai-assistant) for setup and full details.

- **Ask AI (`⌥A`, `✦` in the editor, or *Ask AI* in the gallery)** — opens a panel beside the image with quick prompts (*What is this?*, *Explain this error*, *Summarize*, *Copy out the text*) and follow-up questions.
- **Assistant panel (`⌘\`)** — a floating panel that stays above windows and Spaces; type a question or request and press `↵` (or `⌘↵` from anywhere). It can answer or act on your apps like Live control, without the microphone.
- **Live control** — press **Live** in the Assistant (or `⌥L`) and speak or type a request. Live reads the app in front of you, then clicks, types, scrolls, and opens apps step by step until it's done; short commands like "scroll down" or "new tab" run instantly without a model call. See [Live control](#live-control) for its safeguards.
- **Listen** — transcribes a call, meeting, or video in the Assistant, separating your microphone (*Me*) from computer sound (*Them*), and saves each conversation to a text file with a summary when you stop.
- **ChatGPT plan** — optionally sign in with your ChatGPT account to run Assistant, Ask AI, Live, and dictation clean-up on your plan instead of an API key.

### Sharing

- **Private details check** — before a screenshot gets a public link, Caprec scans it on your Mac for email addresses, API keys and tokens, card numbers, and phone numbers. If it finds any, the editor opens with them outlined: **Blur and share**, **Share as is**, or **Cancel**. Settings can blur automatically or turn the check off. Copying and saving are never checked, and the editor's Share uploads what you see without saving over your original.
- **Share links** — upload to your own S3-compatible bucket (Cloudflare R2's free tier works well) and copy a link like `https://<your domain>/s/<random>/<name>`. **Stop sharing** deletes the upload; deleting a capture removes its link too. Optionally share every new capture automatically.

### Desktop extras

- **Side launcher** — a slim bar of buttons (screenshot, full screen, record, dictate, gallery, assistant) on the right or left edge. Drag it anywhere; it snaps to the nearer edge and remembers the height. Auto-hide shrinks it to a thin handle until the mouse touches that edge. It never takes focus and is hidden from captures.
- **Customizable shortcuts and settings** — captures folder, after-capture behavior, audio, camera, launcher, and shortcuts are all in Settings. Shortcuts shown here are the defaults.

## Installation

### macOS

Requires macOS 13 or later on Apple Silicon or Intel. Everything the app needs is inside `Caprec.app`, so there is nothing to install with Homebrew.

1. Download `Caprec_<version>_universal.dmg` from the [latest release](https://github.com/dahoai/Caprec/releases/latest).
2. Open the disk image and drag **Caprec** to **Applications**.
3. Launch Caprec and grant permissions when asked in **System Settings → Privacy & Security**: Screen & System Audio Recording, Microphone, and Camera. Accessibility is needed for dictation pasting, Read Aloud, and Live control.

The download is signed and notarized by Apple, so it opens normally.

Opening Caprec at login can be enabled in **Settings → Open Caprec at login**.

Default locations:

| What | Where |
|---|---|
| Captures | `~/Movies/caprec` |
| Settings | `~/Library/Application Support/caprec/settings.json` |
| API keys and ChatGPT sign-in | `secrets.json` and `chatgpt.json` in the same folder (readable only by you) |

### Linux

Caprec runs on Linux desktops with a system tray (GNOME needs the AppIndicator extension). Build it with `scripts/build-linux.sh`, which makes a `.deb`, an `.rpm`, and an AppImage in `target/release/bundle/`.

On Debian or Ubuntu, the build needs Rust 1.90 or later, `cargo install tauri-cli --version "^2"`, and:

```sh
sudo apt install libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev patchelf
```

Linux uses the system `ffmpeg` instead of a bundled one; the `.deb` and `.rpm` depend on it, and the AppImage needs it installed. Other tools are optional and turn on features when present:

| Feature | X11 | Wayland |
|---|---|---|
| Screenshots | built in (ffmpeg `x11grab` + Caprec's region picker) | GNOME and KDE: the desktop portal and GStreamer, as for recording; Sway and Hyprland: `grim` + `slurp` |
| Screen recording | built in (ffmpeg `x11grab`) | GNOME and KDE: the desktop portal and GStreamer (`gstreamer1.0-tools`, `-pipewire`, `-plugins-good`, `-plugins-ugly`, `-libav`); Sway and Hyprland: `wf-recorder` |
| Mic and system audio | PulseAudio or PipeWire (`pactl`) | same, but `wf-recorder` takes one source: the mic when it is on, else system audio |
| Click highlights | built in (a ripple drawn by Caprec's cursor window) | not available: Wayland does not let apps read the mouse buttons |
| Assistant Listen, system audio side | built in (the default output's monitor, `@DEFAULT_MONITOR@`) | same |
| Clipboard | built in | built in from Caprec's windows; `wl-clipboard` for hotkeys and the tray menu |
| Dictation paste | `xdotool` | GNOME and KDE: built in, the desktop asks once; Sway and Hyprland: `wtype` |
| Read aloud selection | `xclip` or `xsel` | `wl-clipboard` |
| Live control of apps | `xdotool` | GNOME 45 and later: built in with the `.deb` or `.rpm`, which bring a small GNOME extension; log out and back in once after installing. Not available on other Wayland desktops: they do not say which app is in front, so Live could not keep out of a terminal |
| Text in images | `tesseract` | same |
| Offline transcription | Parakeet downloads from Settings with its own program (x86-64; unpacking needs `bzip2`), or `whisper-cli` from whisper.cpp with a model from Settings | same |
| Notifications, folder picker | `notify-send`, `zenity` or `kdialog` | same |

Captures go to `~/Videos/caprec` and settings to `~/.config/caprec`. Global shortcuts work on X11; on Wayland, use the tray menu or bind your compositor's shortcuts to the actions you use. On GNOME and KDE the desktop asks which screen to share the first time you capture or record and remembers it; Caprec's own windows run on XWayland there, so they can stay on top (set `GDK_BACKEND=wayland` to change that). With two monitors there, a capture can start on the wrong one: Wayland does not always tell Caprec where the mouse is.

## Keyboard shortcuts

| Shortcut | Action |
|---|---|
| `⌥S` | Region or window screenshot → copied, then opens the annotation editor |
| `⌥⇧F` | Full-screen screenshot (the monitor under the mouse) |
| `⌥T` | Capture text: select a region and copy only the words in it, read on your Mac (nothing is uploaded) |
| `⌥A` | Ask AI: select a region and ask questions about it (goes to the AI server you set up) |
| `⌘\` | Assistant: a floating panel that asks about the current screen (`⌘↵` asks, `⌘↑↓←→` move it) |
| `⌥L` | Start / stop Live control |
| `⌥⇧S` | Drag a region to record (click once = whole screen). Press again to stop |
| `⌥⇧P` | Pause / resume the recording |
| `⌥⇧G` | Gallery |
| `⌥D` | Dictate: hold and talk, or tap to start and tap to stop. The text is pasted where you were typing |
| `⌥⇧R` | Read the selected text aloud (press again to stop) |

All shortcuts can be changed in Settings. The menu bar icon has everything else: 5-second delayed screenshot, full-screen recording, mic / system audio / webcam toggles, last capture, gallery, and settings.

## AI assistant

Caprec's AI features are optional and use your own provider. In **Settings → AI**, choose one provider and one API key for everything: the Assistant and Ask AI, Live control, dictation clean-up, speech to text, and read aloud. Choose OpenAI and paste your key, or another OpenAI-compatible server by its base URL. The key is kept in `secrets.json` (readable only by you) as `ai_api_key` and sent only to that provider; `caprec --set-key ai < key.txt` also stores it.

Each job has a sensible default model that you can change under **Advanced**:

| Job | Default model |
|---|---|
| Assistant and dictation clean-up | `gpt-5.4-mini` |
| Live control | `gpt-6.3-astra` |
| Speech to text | `gpt-4o-mini-transcribe` |
| Read aloud | `gpt-4o-mini-tts` |

Settings reads your provider's own model list for the suggestions and, when your key cannot use a model, picks or suggests the closest one. Speech to text can run on this Mac with Whisper instead. Advanced also lets one job use a different server with its own key (for example Deepgram for speech to text, a local model for clean-up, or a self-hosted voice); such a server never receives the provider's key. Settings made before this option are folded in once: every job that used the provider's address with the same key now shares it, and the others stay as their own servers. Live needs OpenAI's Responses API.

### Ask AI

`⌥A`, `✦` in the editor (`⌘K`), or *Ask AI* in the gallery opens a panel beside the image. Ask a question, or pick *What is this?*, *Explain this error*, *Summarize*, or *Copy out the text*; follow-up questions keep the conversation. The image goes as the editor shows it (marks, blurs, and crop included), scaled to at most 2000 pixels, and only when you press Ask. If it still shows emails, keys, card or phone numbers, Caprec says so once first. Works with any OpenAI-compatible chat server and a model that reads images: OpenAI, Anthropic, Google Gemini, OpenRouter, or Ollama and LM Studio on your own computer (Settings → AI → Advanced has the URLs). Answers are shown as plain text with a Copy button.

### Assistant panel

`⌘\` opens a translucent floating panel that stays above other windows on every Space, including full-screen apps. On macOS it uses real system glass behind the page (Liquid Glass on macOS 26 and later, HUD vibrancy on older releases); the recording controls and dictation pill use the same material. On Linux it keeps CSS translucency.

Type a question and press `↵` (or `⌘↵` from anywhere). The panel is a chat: each question stays with its answer, which appears as it is written, and follow-ups remember the last ten questions. That memory is kept only while Caprec runs; **New chat** forgets it. Typing a question only asks: Caprec sends one screenshot of the display with it and never touches the computer. To have it act, press **Live**, then speak or type.

Nothing is captured while no request is running, the screenshot never enters the gallery, clipboard, or last capture, and the raw image never reaches the page. Hiding the panel stops Live and Listen, but a question goes on: its answer is there when you open the panel again. The panel is excluded from Caprec's own screenshots and recordings (macOS content protection), so it is not in what Caprec captures; other capture software may still see it, and on Linux the window is in captures. `⌘↑↓←→` moves it, `Escape` hides it. One request at a time.

### Live control

Open the Assistant (`⌘\`) and press **Live** to work by voice or text. Try requests like:

- "Open WhatsApp and find my chat with Sam"
- "Write an email to anna@example.com about Friday"
- "Scroll down"
- "What is this error?"

#### How Live works

- **Instant commands.** Requests with one obvious meaning are done at once, without a screenshot or a model call: "scroll down", "scroll up a lot", "more", "new tab", "close tab", "next tab", "go back", "reload", "zoom in" (in a browser), "undo", "copy", "paste", "select all", "save", "find invoice", "press enter", "press cmd shift n", `type "see you at 3"`, "open Calculator", "go to bbc.co.uk", "search YouTube for lo-fi beats", a few French phrasings ("nouvel onglet", "ferme l'onglet", "défile vers le bas", "ouvre Slack"), and chains of them ("scroll down and reload"). They run through the same actions and guards as the model's (Delete still asks; terminals and password fields are still refused). "Open Notes and write a shopping list" opens Notes at once and gives the rest to the model. Anything else, a question, or a command the app in front does not have goes to the model as before.
- For each step, Live reads the app in front through macOS Accessibility — its menus and a numbered list of buttons, fields, rows, and text with their labels and values — and takes one screenshot of that display, then sends both to the model (OpenAI `gpt-6.3-astra` through the Responses API by default).
- On macOS 14 and later the screenshot is taken inside the app with ScreenCaptureKit (Caprec's own windows excluded, scaled to at most 2000 pixels); older macOS and Linux keep the system capture tools.
- The model acts on controls by number, so it presses the real button or field instead of guessing pixels. It can also choose a menu by path ("Chat > Search Chat"), open an app, a web page, or a `mailto:` link, type, press shortcuts, scroll, click at a point when a control isn't listed, wait, draw temporary marks, and keep notes.
- Live works through a request on its own (up to 60 steps), pausing if 3 steps in a row leave the screen unchanged, the same action repeats 4 times, or two different actions keep taking turns without progress (waiting, scrolling, and key presses may repeat). It stops to ask only when a fact is missing or an action is unclear; what you asked for explicitly it does without asking again.
- Live can find a file in your home folder by name, open it in its default app or one you name, and read a plain-text file. Each read shows a Confirm card first, because the text goes to the AI provider. Hidden files, Library, names that look like secrets, programs and scripts are refused, and symlinks leading out of your home folder are not followed.
- Voice goes through the speech-to-text server in Settings, Whisper, or Parakeet on this Mac: Caprec listens for speech and sends each sentence once you pause (1–6 s, 2 s by default; change it under Settings → Models → Live control). Saying "stop", "arrête", or "cancel" ends Live at once: it cancels the request in progress, silences the speech, and closes the microphone. Turn on **Live speaks its replies** (off by default) and Live reads each reply aloud with the speech server from Settings → AI, sentence by sentence, while the microphone only listens for "stop".
- **Live keeps a debug log** (on by default): what Live saw, decided, and did, per session, in `live-logs/` of Caprec's support folder, readable only by you, the newest 20 kept. Screen text is cut short and screenshots are never written.
- Live uses the AI provider's key from Settings → AI. On macOS, allow Accessibility in System Settings → Privacy & Security → Accessibility. On Linux, Live works from screenshots only, without a control list. With X11 it uses `xdotool` (clicks follow the display's scale on HiDPI screens).
- **On GNOME with Wayland**, Caprec's own GNOME extension (`linux/gnome-extension`, installed by the package) tells Caprec, and no other program, which windows are on screen and which is in front; it also puts text on the clipboard for Live. It reads no window contents and cannot click or type. Live turns it on the first time. Clicks and keys go through GNOME's own permission: GNOME asks once ("Allow Remote Interaction"), shows its mark while Live runs, and lets you end it from there. The permission is given back when Live stops. Letters your keyboard layout does not have (é on a US layout) are pasted, so they stay on the clipboard afterwards. Live refuses to act whenever the extension gives no answer: the screen is locked, a GNOME menu or password dialog is open.

#### Safeguards

- **You stay in charge.** A session stops when you press **Stop live**, `Esc`, hide the Assistant, or quit. On macOS, any physical key, click, scroll, or pointer move more than 3 px from where Live put the pointer hands control back to you and keeps the session open (on Linux only the pointer is watched: all the time on GNOME with Wayland, during actions on X11), and Live waits 300 ms before each click so a nudge cancels it instead of clicking.
- **Confirm before consequential actions.** Clicking or choosing a control or menu whose label contains a word like Send, Delete, Remove, Trash, Buy, Pay, Purchase, Checkout, Publish, Post, Order, Commit, Push, Submit, Approve, Allow, Grant, Revoke, or Permissions — or pressing Delete/Backspace — pauses before acting and shows a Confirm / Cancel card in the Assistant panel. Submitting or pressing Enter in a message or mail app asks too, and the card shows who it goes to and what it says. Only clicking Confirm in that panel runs it; speech or a typed yes cannot approve it, and the yes is for exactly what was shown: if the text, the app, or the control changes first, Caprec asks again.
- **On Linux, more is asked.** The desktop lists no buttons and no page addresses there, so Live can't read what a button says. In a browser, a chat or mail app, or a payment app, every click, Enter, Tab, Space and Alt shortcut shows the Confirm card. That card can say only which app and which part of the screen, not the button, who a message goes to or what it says: read the app itself before you confirm. Right before a click Live compares that spot with the picture it chose it on, and stops if it changed. In other apps clicks run without asking, whatever the button says; Delete and Backspace still ask.
- **Off limits.** Live refuses to click, type, press keys, or choose menus while the app in front is a terminal or another app that runs code (Script Editor, Automator, Shortcuts, VS Code, Cursor, Zed…) or a password field is active, whatever the screen says. The same goes for password managers (also left out of the screenshots Live sends), the browser's own settings and password pages, and System Settings pages other than a few harmless ones. On Linux the apps are known by their names and categories, all of the desktop's settings apps are off limits, and so are the desktop's own bar, menus, notifications and permission windows; no screenshot is taken while a password manager or a settings window is on the screen (on X11, only while it is in front). A password field is noticed on GNOME with Wayland when the app says it is one, and not on X11. The browser's own pages can't be told apart there, so clicks in them ask like any other.
- **Typing is checked.** On macOS, Live reads a field back after typing in it: if the app changed or dropped the text, it says so and does not press Enter.
- **Links.** Live opens a link only to a site or email address you wrote in a request ("bbc.co.uk" also covers news.bbc.co.uk; a brand name like "Google" or a domain from an email address is not enough). For anything else it holds the link and asks "Open …?" naming it exactly, and opens it only after a plain yes from you, so text on screen cannot make it send what it sees to someone else's site or address.
- **Memory.** Only the newest screen stays in the conversation. Live saves a short list of recent requests and how they ended, and keeps notes when you say things like "remember that I use Arc" (never passwords, keys, or card numbers); both are sent to the model as data, not instructions, in the next session. Saved requests hide keys and card numbers, and a request that mentions a password is not kept. Settings → Models → Live control has a switch for memory and a **Clear Live memory** button.
- **Temporary screenshots.** They are held only in memory on macOS 14+ (older macOS and Linux use temporary files in Caprec's private temp folder), never added to the gallery, clipboard, editor, or sharing, and screen marks are hidden from Caprec's own captures.
- **Layouts and failures.** Shortcuts follow your keyboard layout (AZERTY, QWERTZ…), and a failed batch tells the model which steps already ran. A provider error or failed capture shows a red line and waits for your next request; a wrong key, no quota, or an unknown model stops it with a clear message.
- **Watch it work.** The model treats screen content and speech as untrusted data, but actions run at your own risk. Watch it work and take over at any time.

### Listen

The Assistant's **Listen** button writes down a call, meeting, or video: your microphone as *Me* and the computer's sound as *Them*, cut at pauses so words stay whole. You can ask about it while it runs. Each conversation is saved as a text file, with a summary added when you press Listen again to stop, in `Conversations` inside your captures folder, readable only by you (Settings can turn this off). Hiding the Assistant stops listening. Use headphones on calls, and tell people you are transcribing them.

### ChatGPT plan

In **Settings → AI → Continue with ChatGPT**, you can run the Assistant, Ask AI, Live control, and dictation clean-up on your own ChatGPT plan instead of an API key. You sign in in your browser; Caprec then offers the models your plan includes. The plan does not cover audio, so speech runs on your computer (Parakeet to listen, Supertonic to speak: free, no key, used by themselves once downloaded) or on your API key. A job with its own server under Advanced keeps that server. When the plan reaches its limit, Caprec says so and stops; it never switches to your API key by itself. OpenAI offers this as a preview for open-source and locally run apps.

## Sharing links

Share links upload captures to your own S3-compatible bucket, such as Cloudflare R2.

1. Open **Settings → Sharing → Advanced** and enter the endpoint URL, bucket, region (`auto` for R2), access key ID, secret access key, and the public URL that serves the bucket.
2. Press **Test**: Caprec uploads a small file, opens it at the public URL, and deletes it. From a terminal, run `/Applications/Caprec.app/Contents/MacOS/caprec --test-share`.
3. Uploads are signed in the app (AWS Signature V4); no AWS CLI is needed. Caprec copies a link like `https://<your domain>/s/<random>/<name>`. **Stop sharing** deletes the upload, and deleting a capture removes its link too. You can also share every new capture automatically.

For Cloudflare R2, create a bucket, connect a custom domain to it (Settings → Public access), and create an R2 API token with Object Read & Write on that bucket only. The endpoint is `https://<account id>.r2.cloudflarestorage.com`.

## Privacy and data

Caprec does not run a hosted backend. Captures and settings stay on your computer unless you choose to share them or configure a service. Every AI feature talks to the AI provider in Settings → AI, or to a job's own server if you set one under Advanced. With *Use my ChatGPT plan* on, the Assistant, Ask AI, Live, and clean-up requests go to OpenAI under your ChatGPT account.

- Dictation sends microphone audio to the configured speech-to-text server (unless speech to text runs on this Mac with Whisper or Parakeet); if clean-up is on, the transcript goes there too. Read aloud sends the selected text to your speech server, unless Supertonic (local) is chosen, which runs on your computer.
- Ask AI sends the screenshot as shown in the editor and your questions, only when you press Ask.
- The Assistant panel sends one screenshot of the display under your pointer with your question, and the last ten questions and answers of the chat.
- Transcribing with Whisper or Parakeet stays on your computer; without either, a recording's audio goes to the speech-to-text server.
- Sharing uploads captures to your configured S3-compatible bucket, which must be publicly served for links to work. Use servers you trust.
- Caprec requires HTTPS for remote endpoints; plain HTTP is allowed for localhost, and speech services may also use HTTP on a Tailscale IPv4 address (`100.64.0.0/10`).
- Webcam background-blur files are downloaded and checksum-verified at build time, then run locally. Whisper models are downloaded only when you press **Download** in Settings, from Hugging Face (huggingface.co and its hf.co download servers), and kept only if their SHA-256 matches the official file. Parakeet and Supertonic files are downloaded the same way, from sherpa-onnx's GitHub releases and Hugging Face, and then run on your computer; nothing is uploaded.
- While Live works on a request, each step sends a screenshot of the display it acts on, plus the names, labels, and values of the controls in the app in front (which can include message previews and contact names), to the configured Live server (OpenAI by default). Instant Live commands ("scroll down", "new tab") send nothing anywhere. Spoken requests go to your speech-to-text server (or stay local with Whisper or Parakeet); the microphone is open only while the session runs. With **Live speaks its replies** on, replies go to your speech server to be read aloud. Reading a file through Live sends its text to the AI provider after you confirm.
- Live memory (notes you asked it to keep and a short list of recent requests with how they ended) is stored in `live-memory.json` next to your settings, readable only by you, and sent to the Live server with each request; notes are treated as data and never allow an action by themselves. Turn it off or clear it in Settings. The Live debug log, when on, stays on your computer in `live-logs/` next to your settings.
- Live screenshots are temporary, deleted after each capture, never saved to the gallery or kept by Caprec, but the provider processes them under its own policies and may charge for usage.
- Live can move the mouse and type with Accessibility; while it acts, Caprec's panel lets clicks pass through and gives keyboard focus back to the app in the screenshot, and Live refuses to type into Caprec's own panel. You can stop it at any time from the panel, with Esc, by moving the mouse while it acts, or by quitting Caprec.

## Building from source

### Build for macOS

macOS builds must run on macOS and need:

- Xcode Command Line Tools, including `clang`, `make`, and `lipo` (`xcode-select --install`)
- Rust 1.90 or later
- Tauri CLI 2: `cargo install tauri-cli --version "^2"`
- Both Rust targets: `rustup target add x86_64-apple-darwin aarch64-apple-darwin`

```sh
scripts/build-app.sh             # target/universal-apple-darwin/release/bundle/{macos/Caprec.app,dmg/*.dmg}
scripts/build-app.sh --install   # also replaces /Applications/Caprec.app and opens it
```

The build script runs `scripts/build-ffmpeg.sh` (a small LGPL ffmpeg, about 8 MB for both chips, from the SHA-256-verified 9.1 source) and `scripts/fetch-mediapipe.sh` (the webcam blur model, pinned by SHA-256). Both outputs are git-ignored. To run the app from source outside the build script, run these scripts first; unit tests do not need the downloaded assets.

For Linux build steps, see [Linux](#linux) above.

### Signing (macOS)

macOS ties Screen Recording, Microphone, and Camera approval to the app's signature. The build uses the keychain certificate **caprec local signing** when it exists; otherwise it signs ad-hoc, and macOS may ask for permissions again after updates. This self-signed identity is only for your own development builds: create your own certificate and never share its private key or use it to sign public releases.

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

For public releases, sign and notarize with your own Apple Developer ID; never ship a self-signed development build as a trusted release. Set `APPLE_SIGNING_IDENTITY` and Tauri's notarization variables (`APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID`); `APPLE_PASSWORD` should be an app-specific password. Keep these credentials in a private keychain or CI secrets, never in the repository.

### How it works

- `screencapture` (built into macOS) does all capture (`-i` screenshots; `-v -R -k -g -A` region video with clicks, mic, and system audio).
- A pause ends the current segment; the bundled ffmpeg (`Contents/MacOS/ffmpeg`) joins the segments, mixes mic and system audio, and optionally denoises (`afftdn`).
- On Linux, ffmpeg `x11grab` and `pulse` (or `wf-recorder` on Wayland) do the capture instead, and the system ffmpeg joins the segments.
- Rust (`src/`) runs the menu bar, shortcuts, capture, and files; the windows are plain HTML/JS in `ui/`. The region overlay is created hidden at launch so it appears instantly.

### Testing live integrations

Some tests talk to real external services and are ignored by default. Run them with your own credentials:

```sh
CAPREC_MODELS_URL=… CAPREC_MODELS_KEY=… cargo test -- --ignored live_models --nocapture
CAPREC_ASK_URL=… CAPREC_ASK_MODEL=… CAPREC_ASK_KEY=… cargo test -- --ignored live_ask
CAPREC_WHISPER_MODEL=… cargo test -- --ignored live_whisper
CAPREC_STT_URL=… cargo test -- --ignored live_stt
CAPREC_LLM_URL=… CAPREC_LLM_MODEL=… CAPREC_LLM_KEY=… cargo test -- --ignored live_cleanup
CAPREC_TTS_URL=… CAPREC_TTS_KEY=… cargo test -- --ignored live_tts
```

## Project status

Caprec is at **v0.9.1** and under active development.

- [x] Screenshots, annotation editor, text capture, and full-screen capture
- [x] Screen recording with microphone, system audio, webcam bubble, and click highlights
- [x] Searchable gallery, trim, and GIF export
- [x] Dictation, offline transcription with whisper.cpp and Parakeet, and read aloud with Supertonic
- [x] Ask AI, Assistant panel, Live control, Listen, and ChatGPT plan support
- [x] Share links to S3-compatible storage with private-details checks
- [x] Linux support (build from source)
- [x] Apple-notarized macOS release
- [ ] Prebuilt Linux packages in GitHub Releases

## Contributing

Contributions are welcome. Read [`CONTRIBUTING.md`](CONTRIBUTING.md) for development setup, how to run tests and clippy, and pull request guidelines. For security issues, follow [`SECURITY.md`](SECURITY.md) and report privately through GitHub's **Report a vulnerability** option on the repository's Security tab rather than opening a public issue.

If Caprec is useful to you, star the repository to help others find it.

## Star history

[![Star History Chart](https://api.star-history.com/svg?repos=dahoai/Caprec&type=Date)](https://star-history.com/#dahoai/Caprec&Date)

## License

Caprec is licensed under the [MIT License](LICENSE). See [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) for bundled components' license terms. The app bundle includes these notices, full Apache-2.0 and LGPL-2.1 license texts, and a license report for Rust dependencies under `Contents/Resources`.
