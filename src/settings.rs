//! User settings, stored as JSON in settings.json in the support folder (`support_dir`).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::{env, fs};

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    pub save_dir: String,
    pub mic: bool,
    pub mic_device: String, // uid of the chosen microphone (see capture::Mic); empty = default input
    pub system_audio: bool,
    pub show_clicks: bool,
    pub highlight_cursor: bool, // yellow halo around the mouse in recordings
    pub video_fps: u32,         // 0 = as recorded
    pub video_quality: String,  // "original" | "high" | "medium" | "small"
    pub launcher: bool,         // small button bar on the screen edge
    pub launcher_side: String,  // "right" | "left"
    pub launcher_y: f64,        // 0 = top … 1 = bottom of the screen
    pub launcher_autohide: bool, // shrink to a handle until the mouse reaches the edge
    pub mic_gain_db: f64,       // boost for a quiet microphone, 0 … 24 dB
    pub noise_reduction: bool,
    pub copy_after_capture: bool,
    pub share_after_capture: bool, // upload and copy a share link instead of the file
    pub share_check: String, // image with private details before sharing: "ask" (open the editor) | "blur" | "off"
    pub edit_after_screenshot: bool,
    pub open_after_recording: bool,
    pub camera: bool,
    pub camera_blur: bool,
    pub camera_shape: String, // "circle" | "rounded"
    pub camera_size: u32,     // window side in points
    pub camera_device: String,
    pub camera_pos: Option<(f64, f64)>, // last place you dragged the bubble (points)
    pub hotkey_screenshot: String,
    pub hotkey_fullscreen_shot: String,
    pub hotkey_text: String, // select a region and copy only the text in it
    pub hotkey_record: String,
    pub hotkey_pause: String,
    pub hotkey_gallery: String,
    pub hotkey_dictate: String,
    pub dictation_mode: String,   // "raw" | "clean" | "custom"
    pub dictation_prompt: String, // extra instructions for "custom"
    pub listen_save: bool, // keep each Listen conversation as a text file in <captures>/Conversations
    pub dictation_paste: bool,    // paste into the app you were typing in (else only copy)
    // One AI provider for every job: an OpenAI-compatible base URL whose key is "ai_api_key" in
    // secrets.json, and a model per job. See `Settings::endpoint`.
    pub ai_url: String,
    pub ai_model: String,       // Assistant, Ask AI and dictation clean-up
    pub ai_live_model: String,  // Live control (needs the Responses API)
    pub ai_stt_model: String,   // speech to text
    pub ai_tts_model: String,   // read aloud
    pub speech_on_mac: bool,    // speech to text with Whisper on this Mac instead of the provider
    // Assistant, Ask AI, clean-up and Live on the user's ChatGPT plan (see chatgpt.rs) instead of the
    // provider's key. Speech is not part of the plan and stays with the provider.
    pub chatgpt_plan: bool,
    pub chatgpt_model: String,
    pub chatgpt_live_model: String,
    pub ai_migrated: bool,      // the per-job servers below were folded into the provider once
    // Advanced: a different server for one job, any OpenAI-compatible base URL, e.g.
    // http://localhost:8890/v1. Each has its own key in secrets.json ("stt_api_key", "tts_api_key",
    // "llm_api_key", "ask_api_key", "live_api_key"), sent only to that server. Empty = the provider.
    pub stt_url: String, // speech to text (dictation)
    pub stt_model: String,
    // "openai" uses multipart /audio/transcriptions; "deepgram" uses its native /listen API.
    // Empty keeps backwards compatibility with existing OpenAI-compatible speech servers.
    pub stt_provider: String,
    pub llm_url: String, // chat model that cleans up dictated text; empty = no clean-up
    pub llm_model: String,
    pub llm_extra: String, // JSON object added to each clean-up request, e.g. {"thinking":{"type":"disabled"}}
    pub tts_url: String,
    pub tts_model: String,
    pub tts_voice: String,
    pub tts_local: bool,        // read aloud with Supertonic 3 on this computer
    pub tts_voice_local: String, // Supertonic voice: "F1"–"F5" | "M1"–"M5"
    pub tts_lang_local: String,  // Supertonic language code, e.g. "fr"; empty = detect from the text
    pub hotkey_speak: String, // read the selected text aloud
    // Ask AI about a screenshot: any OpenAI-compatible chat server with a vision model (OpenAI,
    // Anthropic, Gemini, OpenRouter, Ollama…). Empty URL = use the clean-up chat server above.
    // Its key is "ask_api_key" in secrets.json.
    pub ask_url: String,
    pub ask_model: String,
    pub ask_extra: String, // JSON object added to each request, like llm_extra
    pub hotkey_ask: String, // select a region and ask about it
    // Live control: an OpenAI Responses API model that acts step by step (default models::LIVE at
    // https://api.openai.com/v1 when empty); its key is "live_api_key" in secrets.json.
    pub live_url: String,
    pub live_model: String,
    // Keep notes and recent requests between Live sessions (live-memory.json, this Mac only).
    pub live_memory: bool,
    pub live_log: bool, // keep a debug log of what Live saw and did
    pub live_speak: bool, // Live reads its replies aloud with the text-to-speech server
    pub live_pause: f64,  // seconds of quiet before Live treats a spoken request as finished
    // Floating assistant: show/hide, ask about the active display, and move the window.
    pub hotkey_assistant: String,
    pub hotkey_assistant_ask: String,
    pub hotkey_assistant_up: String,
    pub hotkey_assistant_down: String,
    pub hotkey_assistant_left: String,
    pub hotkey_assistant_right: String,
    pub hotkey_live: String, // start / stop voice Live control
    // Offline transcription with whisper.cpp: recordings in the gallery, and dictation when no
    // speech-to-text server is set. Empty binary = look for whisper-cli.
    pub whisper_bin: String,
    pub whisper_model: String, // path to a ggml model file, e.g. ggml-base.en.bin
    pub whisper_language: String, // "auto" or a language code such as "en"
    // Sharing: any S3-compatible bucket served at share_public_url. The secret is in secrets.json.
    pub share_endpoint: String,
    pub share_bucket: String,
    pub share_key_id: String,
    pub share_region: String,
    pub share_public_url: String,
    pub open_at_login: bool,
}

pub fn home() -> PathBuf {
    PathBuf::from(env::var_os("HOME").unwrap_or_default())
}

/// Settings, secrets and share records: ~/Library/Application Support/caprec on macOS,
/// $XDG_CONFIG_HOME/caprec (~/.config/caprec) on Linux.
pub fn support_dir() -> PathBuf {
    if cfg!(target_os = "macos") { return home().join("Library/Application Support/caprec") }
    env::var_os("XDG_CONFIG_HOME").filter(|d| !d.is_empty()).map(PathBuf::from)
        .unwrap_or_else(|| home().join(".config")).join("caprec")
}

/// Captures go to ~/Movies/caprec on macOS and ~/Videos/caprec on Linux.
fn default_dir() -> PathBuf {
    home().join(if cfg!(target_os = "macos") { "Movies/caprec" } else { "Videos/caprec" })
}

impl Default for Settings {
    fn default() -> Self {
        let save_dir = env::var("CAPREC_DIR")
            .unwrap_or_else(|_| default_dir().display().to_string());
        let assistant_mod = if cfg!(target_os = "macos") { "Super" } else { "Control" };
        Self {
            save_dir,
            mic: true,
            mic_device: String::new(),
            system_audio: false,
            show_clicks: true,
            highlight_cursor: false,
            video_fps: 0,
            video_quality: "original".into(),
            launcher: true,
            launcher_side: "right".into(),
            launcher_y: 0.5,
            launcher_autohide: false,
            mic_gain_db: 0.0,
            noise_reduction: false,
            copy_after_capture: true,
            share_after_capture: false,
            share_check: "ask".into(),
            edit_after_screenshot: true,
            open_after_recording: true,
            camera: false,
            camera_blur: false,
            camera_shape: "circle".into(),
            camera_size: 220,
            camera_device: String::new(),
            camera_pos: None,
            hotkey_screenshot: "Alt+S".into(),
            hotkey_fullscreen_shot: "Alt+Shift+F".into(),
            hotkey_text: "Alt+T".into(),
            hotkey_record: "Alt+Shift+S".into(),
            hotkey_pause: "Alt+Shift+P".into(),
            hotkey_gallery: "Alt+Shift+G".into(),
            hotkey_dictate: "Alt+D".into(),
            dictation_mode: "clean".into(),
            dictation_prompt: String::new(),
            listen_save: true,
            dictation_paste: true,
            stt_url: String::new(),
            stt_model: String::new(),
            stt_provider: String::new(),
            llm_url: String::new(),
            llm_model: String::new(),
            llm_extra: String::new(),
            tts_url: String::new(),
            tts_model: String::new(),
            tts_voice: String::new(),
            tts_local: false,
            tts_voice_local: "F1".into(),
            tts_lang_local: String::new(),
            hotkey_speak: "Alt+Shift+R".into(),
            ai_url: "https://api.openai.com/v1".into(),
            ai_model: crate::models::CHAT.into(),
            ai_live_model: crate::models::LIVE.into(),
            ai_stt_model: crate::models::STT.into(),
            ai_tts_model: crate::models::TTS.into(),
            speech_on_mac: false,
            chatgpt_plan: false,
            chatgpt_model: String::new(),
            chatgpt_live_model: String::new(),
            ai_migrated: false,
            ask_url: String::new(),
            ask_model: String::new(),
            ask_extra: String::new(),
            hotkey_ask: "Alt+A".into(),
            live_url: String::new(),
            live_model: String::new(),
            live_memory: true,
            live_log: true,
            live_speak: false,
            live_pause: 2.0,
            hotkey_assistant: format!("{assistant_mod}+Backslash"),
            hotkey_assistant_ask: format!("{assistant_mod}+Enter"),
            hotkey_assistant_up: format!("{assistant_mod}+ArrowUp"),
            hotkey_assistant_down: format!("{assistant_mod}+ArrowDown"),
            hotkey_assistant_left: format!("{assistant_mod}+ArrowLeft"),
            hotkey_assistant_right: format!("{assistant_mod}+ArrowRight"),
            hotkey_live: "Alt+L".into(),
            whisper_bin: String::new(),
            whisper_model: String::new(),
            whisper_language: "auto".into(),
            share_endpoint: String::new(),
            share_bucket: String::new(),
            share_key_id: String::new(),
            share_region: "auto".into(),
            share_public_url: String::new(),
            open_at_login: false,
        }
    }
}

// ---------- secrets ----------
//
// API keys live in secrets.json next to the settings, readable only by your user (0600), like
// ~/.aws/credentials. Not the Keychain: without an Apple Developer ID, macOS ties Keychain access
// to the exact build, so every update asked for the login password (and froze Caprec meanwhile).

fn secrets_file() -> PathBuf { support_dir().join("secrets.json") }

pub fn secret(name: &str) -> Option<String> {
    let all: std::collections::BTreeMap<String, String> =
        fs::read_to_string(secrets_file()).ok().and_then(|s| serde_json::from_str(&s).ok())?;
    all.get(name).cloned().filter(|v| !v.is_empty())
}

/// Save (or, with an empty value, remove) one secret.
pub fn set_secret(name: &str, value: &str) -> Result<(), String> {
    let f = secrets_file();
    let mut all: std::collections::BTreeMap<String, String> =
        fs::read_to_string(&f).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    if value.is_empty() { all.remove(name); } else { all.insert(name.into(), value.into()); }
    // Never briefly world-readable or half-written.
    write_atomic(&f, serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?.as_bytes(), 0o600)
}

/// Write `bytes` to `path` through a new file beside it (created with `mode`), then rename it into
/// place, so a crash or a second writer never leaves a half-written file behind.
pub fn write_atomic(path: &Path, bytes: &[u8], mode: u32) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let dir = path.parent().ok_or("no folder for the file")?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let tmp = dir.join(format!(".{name}.{}-{}.tmp", std::process::id(), next_id()));
    let written = fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(&tmp)
        .and_then(|mut out| { out.write_all(bytes)?; out.sync_all() })
        .and_then(|_| fs::rename(&tmp, path));
    if written.is_err() { let _ = fs::remove_file(&tmp); }
    written.map_err(|e| e.to_string())
}

/// A number no other call in this process gets, for temporary file names.
pub fn next_id() -> u64 {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Caprec's own temporary folder, `<support dir>/tmp`, which only this user can open (0700).
/// Work files go here instead of the shared /tmp, where another user could create or symlink a
/// predictable name first.
pub fn private_tmp() -> Result<PathBuf, String> { private_dir("tmp") }

/// `<support dir>/<name>`, created if needed, a real folder (not a symlink) only this user can open (0700).
pub fn private_dir(name: &str) -> Result<PathBuf, String> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let dir = support_dir().join(name);
    match fs::symlink_metadata(&dir) {
        Ok(m) if m.file_type().is_symlink() || !m.is_dir() => return Err(format!("{} is not a folder", dir.display())),
        Ok(_) => {}
        Err(_) => {
            fs::create_dir_all(support_dir()).map_err(|e| e.to_string())?;
            if let Err(e) = fs::DirBuilder::new().mode(0o700).create(&dir)
                && e.kind() != std::io::ErrorKind::AlreadyExists { return Err(e.to_string()) }
        }
    }
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
    Ok(dir)
}

/// A fresh path in `private_tmp()`, `<prefix>-<pid>-<n><suffix>`; nothing is created there yet.
pub fn private_tmp_file(prefix: &str, suffix: &str) -> Result<PathBuf, String> {
    Ok(private_tmp()?.join(format!("{prefix}-{}-{}{suffix}", std::process::id(), next_id())))
}

fn file() -> PathBuf {
    support_dir().join("settings.json")
}

pub fn load() -> Settings {
    let parsed: Option<Settings> = fs::read_to_string(file()).ok().and_then(|s| serde_json::from_str(&s).ok());
    // No file, or one that does not parse: defaults, with nothing to migrate and nothing written.
    let Some(mut s) = parsed else { return Settings { ai_migrated: true, ..Settings::default() } };
    // Live no longer runs on realtime models (they cannot work step by step with tools).
    if s.live_model.starts_with("gpt-realtime") {
        s.live_model.clear();
    }
    // Local read aloud moved from Pocket TTS voices to Supertonic's F1–F5 / M1–M5.
    if !crate::local_tts::known_voice(&s.tts_voice_local) {
        s.tts_voice_local = "F1".into();
    }
    if let Some(folded) = migrate_to_one_provider(&mut s, secret, |name, value| { let _ = set_secret(name, value); })
        && save(&s).is_ok()
    {
        for key in folded {
            let _ = set_secret(&key, "");
        }
    }
    s
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Job { Ask, Clean, Stt, Tts, Live }

/// Where one job's requests go.
#[derive(Clone, Debug, PartialEq)]
pub struct Endpoint {
    pub url: String,
    pub model: String,
    pub key: Option<String>,
    /// JSON object merged into chat requests (only for a job's own server).
    pub extra: String,
    /// Speech-to-text dialect ("openai", "deepgram"; only for a job's own server).
    pub provider: String,
    /// Runs on the user's ChatGPT plan, through chatgpt.rs: no key here.
    pub plan: bool,
}

/// The URL is on this computer, where a server may need no key.
pub fn on_this_computer(url: &str) -> bool {
    url::Url::parse(url.trim()).ok().and_then(|u| u.host_str().map(str::to_ascii_lowercase))
        .is_some_and(|h| h == "localhost" || h == "[::1]" || h.starts_with("127."))
}

impl Settings {
    /// A job's own server (Advanced) with its own key; else the shared provider with the shared key
    /// and the job's model. None when nothing is set up (no key for a remote provider), or for
    /// speech to text when it runs on this Mac. The shared key never goes to a job's own server.
    pub fn endpoint(&self, job: Job) -> Option<Endpoint> { self.endpoint_with(job, secret) }

    fn endpoint_with(&self, job: Job, secret: impl Fn(&str) -> Option<String>) -> Option<Endpoint> {
        let (url, model, extra, key, provider, shared_model) = match job {
            Job::Ask => (&self.ask_url, &self.ask_model, self.ask_extra.as_str(), "ask_api_key", "", &self.ai_model),
            Job::Clean => (&self.llm_url, &self.llm_model, self.llm_extra.as_str(), "llm_api_key", "", &self.ai_model),
            Job::Stt => (&self.stt_url, &self.stt_model, "", "stt_api_key", self.stt_provider.as_str(), &self.ai_stt_model),
            Job::Tts => (&self.tts_url, &self.tts_model, "", "tts_api_key", "", &self.ai_tts_model),
            Job::Live => (&self.live_url, &self.live_model, "", "live_api_key", "", &self.ai_live_model),
        };
        if !url.trim().is_empty() {
            return Some(Endpoint { url: url.trim().into(), model: model.trim().into(), key: secret(key), extra: extra.to_string(), provider: provider.into(), plan: false });
        }
        if job == Job::Stt && self.speech_on_mac {
            return None;
        }
        if self.chatgpt_plan && matches!(job, Job::Ask | Job::Clean | Job::Live) {
            let model = if job == Job::Live { &self.chatgpt_live_model } else { &self.chatgpt_model };
            let model = if model.trim().is_empty() { crate::models::LIVE } else { model.trim() };
            return Some(Endpoint { url: crate::chatgpt::API.into(), model: model.into(), key: None, extra: String::new(), provider: String::new(), plan: true });
        }
        let shared = self.ai_url.trim();
        let key = secret("ai_api_key");
        if shared.is_empty() || (key.is_none() && !on_this_computer(shared)) {
            return None;
        }
        Some(Endpoint { url: shared.into(), model: shared_model.trim().into(), key, extra: String::new(), provider: String::new(), plan: false })
    }
}

pub fn same_server(a: &str, b: &str) -> bool {
    a.trim().trim_end_matches('/').eq_ignore_ascii_case(b.trim().trim_end_matches('/'))
}

/// Once: fold every job that used the same server and key as the provider (OpenAI by default) into
/// it, so an existing setup ends up with one key; jobs on other servers stay as their own (Advanced).
/// Speech to text that ran on Whisper keeps doing so, and clean-up that was off stays off.
/// Returns None when already done, else the folded job keys: delete them only once the new
/// settings are saved, or a failed save would leave those jobs without a key.
fn migrate_to_one_provider(s: &mut Settings, secret: impl Fn(&str) -> Option<String>, mut set_secret: impl FnMut(&str, &str)) -> Option<Vec<String>> {
    if s.ai_migrated {
        return None;
    }
    s.ai_migrated = true;
    let same = same_server;
    // Ask after clean-up: the Assistant's (vision) model wins when both fold.
    let jobs = ["live", "llm", "ask", "stt", "tts"];
    let url_of = |s: &Settings, job: &str| match job {
        "live" => s.live_url.clone(), "ask" => s.ask_url.clone(), "llm" => s.llm_url.clone(), "stt" => s.stt_url.clone(), _ => s.tts_url.clone(),
    };
    let mut shared_key = secret("ai_api_key");
    if shared_key.is_none() {
        shared_key = jobs.iter().find_map(|j| same(&url_of(s, j), &s.ai_url).then(|| secret(&format!("{j}_api_key"))).flatten());
        if let Some(key) = &shared_key {
            set_secret("ai_api_key", key);
        }
    }
    if s.stt_url.trim().is_empty() && !s.whisper_model.trim().is_empty() {
        s.speech_on_mac = true;
    }
    // An empty clean-up server meant "off"; it now means the provider, so keep the exact words.
    if s.llm_url.trim().is_empty() {
        s.dictation_mode = "raw".into();
    }
    // Live's model without a server of its own already meant the default provider.
    if s.live_url.trim().is_empty() && !s.live_model.trim().is_empty() {
        s.ai_live_model = std::mem::take(&mut s.live_model);
    }
    let mut folded = vec![];
    for job in jobs {
        let key_name = format!("{job}_api_key");
        // Extra request fields only apply to a job's own server, so a job with some stays one.
        let extra = match job { "ask" => &s.ask_extra, "llm" => &s.llm_extra, _ => "" };
        if !same(&url_of(s, job), &s.ai_url) || secret(&key_name) != shared_key || !extra.trim().is_empty() {
            continue;
        }
        let take = |url: &mut String, model: &mut String, into: &mut String| {
            url.clear();
            if !model.trim().is_empty() {
                *into = std::mem::take(model);
            }
            model.clear();
        };
        match job {
            "live" => { let (u, m) = (&mut s.live_url, &mut s.live_model); take(u, m, &mut s.ai_live_model) }
            "ask" => { let (u, m) = (&mut s.ask_url, &mut s.ask_model); take(u, m, &mut s.ai_model) }
            "llm" => { let (u, m) = (&mut s.llm_url, &mut s.llm_model); take(u, m, &mut s.ai_model) }
            "stt" => { let (u, m) = (&mut s.stt_url, &mut s.stt_model); take(u, m, &mut s.ai_stt_model); s.stt_provider.clear() }
            _ => { let (u, m) = (&mut s.tts_url, &mut s.tts_model); take(u, m, &mut s.ai_tts_model) }
        }
        folded.push(key_name);
    }
    Some(folded)
}

pub fn save(s: &Settings) -> Result<(), String> {
    let json = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    write_atomic(&file(), json.as_bytes(), 0o644)
}

impl Settings {
    pub fn dir(&self) -> PathBuf {
        let d = PathBuf::from(&self.save_dir);
        let _ = fs::create_dir_all(&d);
        d
    }
}

#[cfg(test)]
mod tests {
    use super::{Job, Settings, migrate_to_one_provider};
    use std::collections::BTreeMap;

    fn keys(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn every_job_uses_the_provider_unless_it_has_its_own_server() {
        let secrets = keys(&[("ai_api_key", "sk-shared"), ("llm_api_key", "local-key")]);
        let get = |n: &str| secrets.get(n).cloned();
        let mut s = Settings::default();
        let ask = s.endpoint_with(Job::Ask, get).unwrap();
        assert_eq!((ask.url.as_str(), ask.model.as_str(), ask.key.as_deref()), ("https://api.openai.com/v1", "gpt-5.4-mini", Some("sk-shared")));
        assert_eq!(s.endpoint_with(Job::Live, get).unwrap().model, "gpt-6.3-astra");
        assert_eq!(s.endpoint_with(Job::Stt, get).unwrap().model, "gpt-4o-mini-transcribe");
        s.llm_url = "http://localhost:11434/v1".into();
        s.llm_model = "llama".into();
        let clean = s.endpoint_with(Job::Clean, get).unwrap();
        assert_eq!((clean.url.as_str(), clean.key.as_deref()), ("http://localhost:11434/v1", Some("local-key")));
        s.tts_url = "https://speech.example.com/v1".into();
        assert_eq!(s.endpoint_with(Job::Tts, get).unwrap().key, None, "the shared key never goes to a job's own server");
        s.speech_on_mac = true;
        assert_eq!(s.endpoint_with(Job::Stt, get), None, "speech on this Mac uses Whisper");
        let none = |_: &str| None;
        assert_eq!(Settings::default().endpoint_with(Job::Ask, none), None, "no key for a remote provider: not set up");
        let local = Settings { ai_url: "http://127.0.0.1:8080/v1".into(), ..Settings::default() };
        assert!(local.endpoint_with(Job::Ask, none).is_some(), "a server on this computer may need no key");
    }

    #[test]
    fn the_chatgpt_plan_runs_everything_but_speech() {
        let get = |n: &str| (n == "ai_api_key").then(|| "sk-shared".to_string());
        let mut s = Settings { chatgpt_plan: true, chatgpt_model: "small".into(), ..Settings::default() };
        for (job, model) in [(Job::Ask, "small"), (Job::Clean, "small"), (Job::Live, "gpt-6.3-astra")] {
            let e = s.endpoint_with(job, get).unwrap();
            assert_eq!((e.plan, e.model.as_str(), e.key), (true, model, None), "{job:?} never carries the API key");
        }
        for job in [Job::Stt, Job::Tts] {
            let e = s.endpoint_with(job, get).unwrap();
            assert_eq!((e.plan, e.key.as_deref()), (false, Some("sk-shared")));
        }
        s.ask_url = "http://localhost:11434/v1".into();
        assert!(!s.endpoint_with(Job::Ask, get).unwrap().plan, "a job's own server still wins");
    }

    #[test]
    fn existing_openai_jobs_fold_into_one_key_and_others_stay() {
        let mut secrets = keys(&[("live_api_key", "sk-live"), ("ask_api_key", "sk-live"), ("llm_api_key", "zai-key"), ("stt_api_key", "sk-other")]);
        let mut s = Settings {
            live_url: "https://api.openai.com/v1/".into(), live_model: "gpt-6.2-astra".into(),
            ask_url: "https://api.openai.com/v1".into(), ask_model: "gpt-5.5".into(),
            llm_url: "https://api.z.ai/api/paas/v4".into(), llm_model: "glm".into(),
            stt_url: "https://api.openai.com/v1".into(), stt_model: "whisper-1".into(),
            ..Settings::default()
        };
        let snapshot = secrets.clone();
        let mut writes = vec![];
        let folded = migrate_to_one_provider(&mut s, |n| snapshot.get(n).cloned(), |n, v| writes.push((n.to_string(), v.to_string()))).unwrap();
        for (n, v) in &writes { secrets.insert(n.clone(), v.clone()); }
        assert_eq!(secrets.get("ai_api_key").map(String::as_str), Some("sk-live"));
        assert_eq!(folded, ["live_api_key", "ask_api_key"], "folded keys go once the settings are saved");
        assert_eq!((s.live_url.as_str(), s.ai_live_model.as_str()), ("", "gpt-6.2-astra"));
        assert_eq!((s.ask_url.as_str(), s.ai_model.as_str()), ("", "gpt-5.5"));
        assert_eq!(s.llm_url, "https://api.z.ai/api/paas/v4", "another server stays the job's own");
        assert_eq!(s.dictation_mode, "clean", "clean-up that had a server keeps cleaning up");
        assert_eq!(s.stt_url, "https://api.openai.com/v1", "same server, different key: kept, so no key is mixed up");
        assert!(migrate_to_one_provider(&mut s, |_| None, |_, _| panic!("runs once")).is_none());
    }

    #[test]
    fn the_assistant_model_wins_and_extras_keep_their_server() {
        let secrets = keys(&[("llm_api_key", "sk"), ("ask_api_key", "sk"), ("tts_api_key", "sk")]);
        let mut s = Settings {
            llm_url: "https://api.openai.com/v1".into(), llm_model: "gpt-cheap".into(),
            ask_url: "https://api.openai.com/v1".into(), ask_model: "gpt-vision".into(),
            ..Settings::default()
        };
        let folded = migrate_to_one_provider(&mut s, |n| secrets.get(n).cloned(), |_, _| {}).unwrap();
        assert_eq!((s.ai_model.as_str(), folded.len()), ("gpt-vision", 2));
        let mut s = Settings {
            ask_url: "https://api.openai.com/v1".into(), ask_extra: r#"{"reasoning":{}}"#.into(),
            ..Settings::default()
        };
        migrate_to_one_provider(&mut s, |n| secrets.get(n).cloned(), |_, _| {}).unwrap();
        assert_eq!(s.ask_url, "https://api.openai.com/v1", "its extra fields only go to its own server");
    }

    #[test]
    fn whisper_users_keep_speech_on_this_mac_and_clean_up_off_stays_off() {
        let mut s = Settings { whisper_model: "~/m/ggml-base.bin".into(), ..Settings::default() };
        migrate_to_one_provider(&mut s, |_| None, |_, _| {});
        assert!(s.speech_on_mac);
        assert_eq!(s.dictation_mode, "raw", "no clean-up server meant no clean-up");
    }

    #[test]
    fn atomic_writes_replace_the_whole_file_with_the_mode_asked() {
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(format!("caprec-atomic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let f = d.join("secrets.json");
        super::write_atomic(&f, b"a much longer first version", 0o600).unwrap();
        super::write_atomic(&f, b"short", 0o600).unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"short");
        assert_eq!(f.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1, "no temp file left behind");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn private_temp_files_are_in_a_folder_only_this_user_opens() {
        use std::os::unix::fs::PermissionsExt;
        let (a, b) = (super::private_tmp_file("t", ".wav").unwrap(), super::private_tmp_file("t", ".wav").unwrap());
        assert_ne!(a, b);
        assert!(!a.exists(), "nothing is created yet");
        assert_eq!(a.parent().unwrap().metadata().unwrap().permissions().mode() & 0o777, 0o700);
    }
}
