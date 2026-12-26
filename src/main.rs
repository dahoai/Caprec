//! Caprec: menu-bar screen capture for macOS and Linux (screenshots + annotation, recording, webcam, gallery).

mod aim;
mod draft;
mod hands;
mod policy;
mod policy_apps;
mod policy_sites;
mod policy_words;
mod screen;
mod typed;
mod ask;
mod assistant;
mod capture;
mod chatgpt;
mod control;
mod dictate;
mod instant;
mod launcher;
mod listen;
mod ax;
mod live;
mod live_files;
mod live_log;
mod live_memory;
mod meter;
mod parakeet;
mod local_tts;
mod models;
#[cfg_attr(target_os = "macos", path = "mac.rs")]
#[cfg_attr(target_os = "linux", path = "linux.rs")]
mod sys;
mod network;
mod private;
mod settings;
mod share;
#[cfg(target_os = "linux")]
mod portal;
#[cfg(target_os = "linux")]
mod gnome;
mod speak;
mod transcribe;
mod ui;

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::{env, fs};

use base64::Engine;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, RunEvent, State};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

use capture::{copy_to_clipboard, notify, Rect, Recording, Shot};
use settings::Settings;

pub struct AppState {
    settings: Mutex<Settings>,
    pub rec: Mutex<Option<Recording>>,
    pub last: Mutex<Option<PathBuf>>,
    shortcuts: Mutex<Vec<(Shortcut, &'static str)>>,
}

impl AppState {
    pub fn settings(&self) -> Settings { self.settings.lock().unwrap().clone() }
    pub fn set_settings(&self, s: Settings) { *self.settings.lock().unwrap() = s }
}

fn main() {
    #[cfg(target_os = "linux")]
    sys::prepare_environment();
    // `Caprec.app/Contents/MacOS/caprec --test-share`: check the sharing setup from a terminal.
    if env::args().nth(1).as_deref() == Some("--test-share") {
        let r = share::self_test();
        println!("{}", r.as_ref().unwrap_or_else(|e| e));
        std::process::exit(i32::from(r.is_err()));
    }
    // `caprec --set-key ai|stt|tts|llm|ask|live < key.txt` / `--set-share-secret`: store a key without the Settings window.
    let args: Vec<String> = env::args().collect();
    if let Some(flag @ ("--set-key" | "--set-share-secret")) = args.get(1).map(String::as_str) {
        let mut key = String::new();
        let _ = std::io::stdin().read_line(&mut key);
        let saved = if flag == "--set-key" { set_server_key(args.get(2).map_or("", String::as_str), &key) } else { share::set_secret(key.trim()) };
        match saved {
            Ok(()) => println!("Saved"),
            Err(e) => { eprintln!("{e}"); std::process::exit(1) }
        }
        return;
    }
    run()
}

fn run() {
    let state = AppState {
        settings: Mutex::new(settings::load()),
        rec: Mutex::new(None),
        last: Mutex::new(None),
        shortcuts: Mutex::new(vec![]),
    };
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_global_shortcut::Builder::new()
            .with_handler(|app, shortcut, event| {
                let action = app.state::<AppState>().shortcuts.lock().unwrap()
                    .iter().find(|(s, _)| s == shortcut).map(|(_, a)| *a);
                let pressed = event.state() == ShortcutState::Pressed;
                if let Some(a) = action { run_shortcut(app, a, pressed) }
            })
            .build())
        .manage(state)
        .on_window_event(|w, e| {
            if matches!(e, tauri::WindowEvent::Moved(_)) {
                match w.label() {
                    "camera" => ui::camera_moved(w.app_handle(), w),
                    "launcher" => launcher::moved(),
                    _ => {}
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_settings, set_settings, choose_folder,
            assistant_ask, assistant_cancel, assistant_new_chat, assistant_hide, assistant_listen_start, assistant_listen_finish, assistant_listen_cancel, assistant_listen_insights, assistant_listen_reveal,
            live_start, live_stop, live_command, live_confirm, live_memory_info, live_memory_clear,
            list_captures, thumb, delete_capture, rename_capture, reveal, copy_capture, open_path, open_folder,
            trim_video, export_gif, transcribe_capture, test_whisper, ask_ai, share_capture, unshare_capture, copy_text, copy_capture_text, share_image_data, open_link, find_private, edit_image, read_image, save_image, copy_image_data,
            region_selected, cancel_select, rec_status, rec_pause, rec_stop, rec_cancel,
            toggle_camera, camera_size, open_gallery, open_settings, js_log,
            share_status, set_share_secret, test_share, dictate_stop, dictate_cancel, list_mics, test_mic, launcher_action, print_page,
            set_speech_key, test_tts, model_defaults, check_models, tts_voices,
            tts_local_status, tts_local_download, tts_local_cancel, tts_local_delete,
            chatgpt_status, chatgpt_models, chatgpt_sign_in, chatgpt_cancel, chatgpt_sign_out,
            whisper_models, whisper_download, whisper_cancel, whisper_delete,
        ])
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            let h = app.handle().clone();
            sys::init(&h);
            let st = h.state::<AppState>();
            let mut s = st.settings();
            if share::import_share_env(&mut s) { let _ = settings::save(&s); st.set_settings(s.clone()) }
            if let Err(e) = sys::set_login_item(s.open_at_login) { eprintln!("login item: {e}") }
            capture::clean_tmp(&s.dir());
            allow_dir(&h);
            if let Err(e) = register_shortcuts(&h) { notify(&e) }
            ui::create_tray(&h)?;
            assistant::clean_tmp();
            transcribe::clean_partial_downloads();
            ui::create_assistant(&h);
            ui::create_live_overlay(&h);
            ui::create_overlay(&h);
            ui::create_pill(&h);
            if s.launcher { launcher::set(&h, true) }
            std::thread::spawn(sys::warm_up_text);
            if h.state::<AppState>().settings().camera { ui::set_camera(&h, true) }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("Caprec failed to start");
    app.run(|app, event| match event {
        // Closing the last window must not quit a menu-bar app; only "Quit" (code Some) does.
        RunEvent::ExitRequested { api, code: None, .. } => api.prevent_exit(),
        // Save a running recording before the process ends (stop() would do it on a thread that dies).
        RunEvent::Exit => { listen::cancel(); live::stop(); assistant::cancel(u64::MAX); speak::stop(); capture::stop_now(app, true) }
        _ => {}
    });
}

fn run_shortcut(app: &AppHandle, action: &str, pressed: bool) {
    match action {
        // Dictation also needs the release, for hold-to-talk.
        "dictate" => dictate::on_shortcut(app, pressed),
        a if pressed => menu_action(app, a),
        _ => {}
    }
}

/// Everything the menu and the shortcuts can do.
pub fn menu_action(app: &AppHandle, id: &str) {
    let st = app.state::<AppState>();
    let recording = capture::state(app).is_some();
    let last = st.last.lock().unwrap().clone();
    match id {
        "dictate" => dictate::on_shortcut(app, true),
        "speak" => speak::on_shortcut(app),
        "shot" => capture::screenshot(app.clone(), Shot::Interactive),
        "shot_full" => capture::screenshot(app.clone(), Shot::FullScreen),
        "shot_delay" => capture::screenshot(app.clone(), Shot::Delayed(5)),
        "shot_text" => capture::screenshot(app.clone(), Shot::Text),
        "shot_ask" => capture::screenshot(app.clone(), Shot::Ask),
        "assistant" => ui::toggle_assistant(app),
        "assistant_ask" => ui::show_assistant_ask(app),
        "live" => ui::toggle_live(app),
        "assistant_up" | "assistant_down" | "assistant_left" | "assistant_right" => {
            ui::move_assistant_action(app, id.trim_start_matches("assistant_"));
        }
        "record" if recording => capture::stop(app, true),
        "record" | "rec_region" => ui::open_overlay(app),
        "rec_full" => if let Some(r) = capture::monitor_rect(app) {
            let app = app.clone();
            std::thread::spawn(move || start_or_notify(&app, r));
        },
        "rec_stop" => capture::stop(app, true),
        "rec_pause" | "pause" => capture::toggle_pause(app),
        "rec_cancel" => capture::stop(app, false),
        "mic" | "sys" | "camera" | "halo" | "launcher" => {
            let mut s = st.settings();
            match id {
                "mic" => s.mic = !s.mic,
                "sys" => s.system_audio = !s.system_audio,
                "halo" => s.highlight_cursor = !s.highlight_cursor,
                "launcher" => s.launcher = !s.launcher,
                _ => { s.camera = !s.camera; ui::set_camera(app, s.camera) }
            }
            let _ = apply_settings(app, s);
        }
        "last_copy" => if let Some(f) = last { notify(if copy_to_clipboard(&f) { "Copied" } else { capture::COPY_FAILED }) },
        "last_text" => if let Some(f) = last {
            std::thread::spawn(move || notify(&capture::copy_text_in(&f).map(|_| "Text copied".into()).unwrap_or_else(|e| e)));
        },
        "last_share" => if let Some(f) = last { capture::share_and_copy(app, f) },
        "last_edit" => if let Some(f) = last { open_capture(app, &f) },
        "last_reveal" => if let Some(f) = last { let _ = sys::reveal(&f); },
        "gallery" => ui::open_gallery(app, None),
        "settings" => ui::open_settings(app),
        "quit" => app.exit(0),
        _ => {}
    }
}

fn start_or_notify(app: &AppHandle, r: Rect) {
    if let Err(e) = capture::start(app, r) { notify(&format!("Cannot record: {e}")) }
}

/// Images open in the editor, videos in the gallery player.
fn open_capture(app: &AppHandle, f: &Path) {
    if f.extension().is_some_and(|e| e == "png" || e == "jpg") { ui::open_editor(app, f) } else { ui::open_gallery(app, Some(f)) }
}

fn configured_shortcuts(s: &Settings) -> Vec<(&str, &'static str)> {
    vec![
        (&s.hotkey_screenshot, "shot"), (&s.hotkey_fullscreen_shot, "shot_full"), (&s.hotkey_text, "shot_text"),
        (&s.hotkey_record, "record"), (&s.hotkey_pause, "pause"), (&s.hotkey_gallery, "gallery"),
        (&s.hotkey_dictate, "dictate"), (&s.hotkey_speak, "speak"), (&s.hotkey_ask, "shot_ask"),
        (&s.hotkey_assistant, "assistant"), (&s.hotkey_assistant_ask, "assistant_ask"),
        (&s.hotkey_assistant_up, "assistant_up"), (&s.hotkey_assistant_down, "assistant_down"),
        (&s.hotkey_assistant_left, "assistant_left"), (&s.hotkey_assistant_right, "assistant_right"),
        (&s.hotkey_live, "live"),
    ]
}

/// Validate the whole set before touching shortcuts that already work.
fn parse_shortcuts(entries: &[(&str, &'static str)]) -> Result<Vec<(Shortcut, &'static str)>, String> {
    let mut parsed: Vec<(Shortcut, &'static str)> = vec![];
    for (key, action) in entries {
        let key = key.trim();
        if key.is_empty() { continue }
        let sc = key.parse::<Shortcut>().map_err(|e| format!("Shortcut {key} is not valid ({e})"))?;
        if parsed.iter().any(|(old, _)| *old == sc) { return Err(format!("Shortcut {key} is assigned more than once")) }
        parsed.push((sc, *action));
    }
    Ok(parsed)
}

fn register_shortcuts(app: &AppHandle) -> Result<(), String> {
    let s = app.state::<AppState>().settings();
    // Parsing first means a bad key never unregisters a shortcut that currently works.
    let parsed = parse_shortcuts(&configured_shortcuts(&s))?;
    #[cfg(target_os = "linux")]
    if sys::through_portal() { portal_shortcuts(app, &s); return Ok(()) }
    let old = app.state::<AppState>().shortcuts.lock().unwrap().clone();
    install_shortcuts(app, parsed, &old)
}

/// GNOME and KDE on Wayland give shortcuts through the desktop portal. The desktop keeps the keys the
/// person confirmed, so a key changed in Caprec's Settings is changed in the desktop's settings too.
#[cfg(target_os = "linux")]
fn portal_shortcuts(app: &AppHandle, s: &Settings) {
    let about = |action| match action {
        "shot" => "Screenshot a region", "shot_full" => "Screenshot the whole screen", "shot_text" => "Copy the text in a region",
        "record" => "Start or stop recording", "pause" => "Pause or resume the recording", "gallery" => "Open the gallery",
        "dictate" => "Dictate", "speak" => "Read the selected text aloud", "shot_ask" => "Ask about a region",
        "assistant" => "Show or hide the assistant", "assistant_ask" => "Ask the assistant", "live" => "Start or stop Live control",
        "assistant_up" => "Move the assistant up", "assistant_down" => "Move the assistant down",
        "assistant_left" => "Move the assistant left", "assistant_right" => "Move the assistant right",
        other => other,
    };
    let wanted = configured_shortcuts(s).into_iter().filter(|(keys, _)| !keys.trim().is_empty())
        .map(|(keys, id)| portal::Wanted { id, about: about(id), keys: portal::trigger(keys) }).collect();
    let app = app.clone();
    portal::listen_shortcuts(wanted, move |id, pressed| {
        let (app2, id) = (app.clone(), id.to_string());
        let _ = app.run_on_main_thread(move || run_shortcut(&app2, &id, pressed));
    }, |e| notify(&format!("Shortcuts are off: {e}. The tray menu still works.")));
}

/// Install a fully parsed set, restoring the previous one if the OS refuses any registration.
fn install_shortcuts(app: &AppHandle, parsed: Vec<(Shortcut, &'static str)>, old: &[(Shortcut, &'static str)]) -> Result<(), String> {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    let mut list = vec![];
    for (sc, action) in parsed {
        if let Err(e) = gs.register(sc) {
            // Registration is transactional: an external conflict must not erase the working set.
            return Err(restore_shortcuts(app, old, format!("Shortcut {sc} is taken ({e})")));
        }
        list.push((sc, action));
    }
    *app.state::<AppState>().shortcuts.lock().unwrap() = list;
    Ok(())
}

/// Re-register the previously working set after a failed install and describe the real end state:
/// a shortcut the OS also refused to restore is named instead of being reported as recovered.
fn restore_shortcuts(app: &AppHandle, old: &[(Shortcut, &'static str)], error: String) -> String {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    let mut restored = vec![];
    let mut failed = vec![];
    for &(sc, action) in old {
        if gs.register(sc).is_ok() { restored.push((sc, action)); } else { failed.push(sc.to_string()) }
    }
    *app.state::<AppState>().shortcuts.lock().unwrap() = restored;
    if failed.is_empty() {
        format!("{error}; kept the previous shortcuts")
    } else {
        format!("{error}; could not restore {} either — set your shortcuts in Settings", failed.join(", "))
    }
}

/// The webviews may only load files from the captures folder.
fn allow_dir(app: &AppHandle) {
    let dir = app.state::<AppState>().settings().dir();
    let scope = app.asset_protocol_scope();
    let _ = scope.allow_directory(&dir, true);
    // Globs skip dot-folders, so the thumbnail cache needs its own entry.
    let _ = scope.allow_directory(dir.join(".thumbs"), false);
}

fn apply_settings(app: &AppHandle, s: Settings) -> Result<(), String> {
    // Settings and shortcuts change as one transaction: if either fails, the previous working
    // configuration stays active instead of leaving a saved setup that cannot be registered.
    let previous = app.state::<AppState>().settings();
    app.state::<AppState>().set_settings(s.clone());
    if let Err(e) = register_shortcuts(app) {
        // Either parsing failed before touching anything, or install_shortcuts already restored
        // the previous set. Registering a second time would unregister that restore.
        app.state::<AppState>().set_settings(previous);
        return Err(e);
    }
    if let Err(e) = settings::save(&s) {
        app.state::<AppState>().set_settings(previous);
        return Err(match register_shortcuts(app) {
            Ok(()) => e,
            Err(restore) => format!("{e}; {restore}"),
        });
    }
    // A key only ever goes to the server it was given for, whichever window changed the server.
    for (which, old, new) in [
        ("ai", &previous.ai_url, &s.ai_url), ("ask", &previous.ask_url, &s.ask_url), ("llm", &previous.llm_url, &s.llm_url),
        ("stt", &previous.stt_url, &s.stt_url), ("tts", &previous.tts_url, &s.tts_url), ("live", &previous.live_url, &s.live_url),
    ] {
        if !settings::same_server(old, new) { let _ = settings::set_secret(&format!("{which}_api_key"), ""); }
    }
    if let Err(e) = sys::set_login_item(s.open_at_login) { notify(&e) }
    if previous.launcher != s.launcher { launcher::set(app, s.launcher) }
    allow_dir(app);
    ui::refresh_tray(app);
    let _ = app.emit("settings-changed", ());
    Ok(())
}

/// Resolve a path from a page and make sure it is inside the captures folder.
fn inside(st: &AppState, p: &str) -> Result<PathBuf, String> {
    let dir = st.settings().dir().canonicalize().map_err(|e| e.to_string())?;
    let path = Path::new(p).canonicalize().map_err(|e| format!("{p}: {e}"))?;
    if path.starts_with(&dir) && path != dir { Ok(path) } else { Err("not a Caprec capture".into()) }
}

// ---------- commands: settings ----------

#[tauri::command]
fn get_settings(st: State<AppState>) -> Settings { st.settings() }

#[tauri::command]
fn set_settings(app: AppHandle, settings: Settings) -> Result<(), String> {
    let camera_changed = settings.camera != app.state::<AppState>().settings().camera;
    let on = settings.camera;
    apply_settings(&app, settings)?;
    if camera_changed || on { ui::set_camera(&app, on) }
    Ok(())
}

#[tauri::command]
async fn choose_folder() -> Option<String> {
    sys::choose_folder()
}

#[tauri::command]
fn assistant_listen_start(window: tauri::WebviewWindow, id: u64) -> Result<(), String> {
    if window.label() != "assistant" || !window.is_visible().unwrap_or(false) {
        return Err("Open the Assistant to listen.".into());
    }
    listen::start(window.app_handle(), id)
}

#[tauri::command]
async fn assistant_listen_finish(window: tauri::WebviewWindow) -> Result<(), String> {
    if window.label() != "assistant" { return Err("Open the Assistant to finish listening.".into()) }
    listen::finish();
    Ok(())
}

#[tauri::command]
async fn assistant_listen_insights(window: tauri::WebviewWindow, transcript: String, done: bool) -> Result<String, String> {
    if window.label() != "assistant" || transcript.trim().is_empty() || transcript.chars().count() > 20_000 {
        return Err("Expected a conversation transcript.".into());
    }
    let settings = window.state::<AppState>().settings();
    // At the end, sum up the whole conversation: the panel only keeps its latest part.
    let file = (done && settings.listen_save).then(listen::latest).flatten();
    let whole = file.as_ref().and_then(|f| fs::read_to_string(f).ok()).filter(|t| t.chars().count() <= 300_000);
    let answer = ask::ask_about_transcript(&ask::server(&settings)?,
        "Briefly summarize the conversation and list any concrete actions and useful follow-up questions. Keep it under 200 words.",
        whole.as_deref().unwrap_or(&transcript))?;
    if let Some(file) = file && let Err(e) = listen::append(&file, &format!("\nSummary\n{answer}\n")) {
        eprintln!("caprec: could not save the summary: {e}");
    }
    Ok(answer)
}

/// Show the latest conversation's file in Finder or the file manager.
#[tauri::command]
fn assistant_listen_reveal(window: tauri::WebviewWindow) -> Result<(), String> {
    if window.label() != "assistant" { return Err("Open the Assistant to see its conversations.".into()) }
    sys::reveal(&listen::latest().ok_or("No conversation was saved yet.")?)
}

#[tauri::command]
fn assistant_listen_cancel(window: tauri::WebviewWindow) {
    if window.label() == "assistant" { listen::cancel(); }
}

// ---------- commands: Live control ----------

#[tauri::command]
fn live_start(window: tauri::WebviewWindow, id: u64) -> Result<(), String> {
    if window.label() != "assistant" || !window.is_visible().unwrap_or(false) {
        return Err("Open the Assistant to start Live control.".into());
    }
    live::start(window.app_handle(), id)
}

#[tauri::command]
fn live_stop() { live::stop(); }

/// Only the Assistant panel's own Confirm/Cancel buttons may answer a destructive-action prompt.
#[tauri::command]
fn live_confirm(window: tauri::WebviewWindow, id: u64, nonce: u64, approve: bool) -> Result<(), String> {
    if window.label() != "assistant" {
        return Err("Open the Assistant to confirm a Live action.".into());
    }
    live::confirm(id, nonce, approve)
}

#[tauri::command]
fn live_command(window: tauri::WebviewWindow, id: u64, text: String, transcript: String) -> Result<(), String> {
    if window.label() != "assistant" { return Err("Open the Assistant to use Live control.".into()); }
    live::send_text(id, &text, &transcript)
}

/// How much Live control remembers, for the Settings page. Only the counts leave this file.
#[tauri::command]
fn live_memory_info(window: tauri::WebviewWindow) -> Result<serde_json::Value, String> {
    if window.label() != "settings" { return Err("Open Settings to manage Live memory.".into()); }
    let memory = live_memory::load();
    Ok(serde_json::json!({ "notes": memory.notes.len(), "requests": memory.history.len() }))
}

#[tauri::command]
fn live_memory_clear(window: tauri::WebviewWindow) -> Result<(), String> {
    if window.label() != "settings" { return Err("Open Settings to manage Live memory.".into()); }
    live_memory::clear()
}

// ---------- commands: floating assistant ----------

#[tauri::command]
async fn assistant_ask(app: AppHandle, id: u64, question: String, transcript: Option<String>) -> Result<String, String> {
    assistant::ask(&app, id, &question, transcript.as_deref().unwrap_or_default())
}

#[tauri::command]
fn assistant_cancel(id: u64) { assistant::cancel(id) }

#[tauri::command]
fn assistant_new_chat() { assistant::new_chat() }

#[tauri::command]
fn assistant_hide(app: AppHandle) { ui::hide_assistant(&app) }

// ---------- commands: gallery ----------

#[derive(Serialize)]
struct Item {
    path: String, name: String, kind: &'static str, size: u64, modified: u64, url: Option<String>,
    text: Option<String>, // words in a screenshot; None until it has been read
}

fn kind_of(p: &Path) -> Option<&'static str> {
    match p.extension()?.to_str()?.to_lowercase().as_str() {
        "png" | "jpg" | "jpeg" => Some("image"),
        "gif" => Some("gif"),
        // .mkv: a Linux recording kept raw when ffmpeg could not join it.
        "mp4" | "mov" | "mkv" => Some("video"),
        _ => None,
    }
}

#[tauri::command]
async fn list_captures(app: AppHandle) -> Vec<Item> {
    let shared = share::records();
    let mut unread = vec![];
    let mut items: Vec<Item> = fs::read_dir(app.state::<AppState>().settings().dir()).into_iter().flatten().flatten()
        .filter_map(|e| {
            let p = e.path();
            let kind = kind_of(&p)?;
            let md = e.metadata().ok()?;
            let modified = md.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
            // Screenshots: the words in them. Recordings: their transcript, once made.
            let text = match kind { "image" => capture::cached_text(&p), "video" => transcribe::saved(&p), _ => None };
            if kind == "image" && text.is_none() { unread.push(p.clone()) }
            Some(Item {
                text,
                name: p.file_name()?.to_string_lossy().to_string(),
                url: shared.get(&p.display().to_string()).map(|s| s.url.clone()),
                path: p.display().to_string(), kind, size: md.len(), modified,
            })
        })
        .collect();
    items.sort_by(|a, b| b.modified.cmp(&a.modified).then(b.name.cmp(&a.name)));
    capture::index_in_background(&app, unread);
    items
}

#[tauri::command]
async fn thumb(app: AppHandle, path: String) -> Result<Option<String>, String> {
    let p = inside(&app.state::<AppState>(), &path)?;
    Ok(capture::make_thumb(&p).map(|t| t.display().to_string()))
}

#[tauri::command]
async fn delete_capture(app: AppHandle, path: String) -> Result<(), String> {
    let p = inside(&app.state::<AppState>(), &path)?;
    // A deleted capture should not stay online.
    if let Err(e) = share::unshare(&p) { notify(&format!("Could not remove its share link: {e}")) }
    sys::trash(&p)?;
    if kind_of(&p) == Some("video") {
        for t in [transcribe::text_path(&p), transcribe::subtitles_path(&p)] { if t.exists() { let _ = sys::trash(&t); } }
    }
    let _ = fs::remove_file(capture::thumb_path(&p));
    let _ = fs::remove_file(capture::text_path(&p));
    update_last(&app, &p, None);
    let _ = app.emit("library-changed", ());
    Ok(())
}

/// The "Last capture" menu follows a renamed file (`to`) and forgets a deleted one (`None`).
fn update_last(app: &AppHandle, from: &Path, to: Option<&Path>) {
    let st = app.state::<AppState>();
    let mut last = st.last.lock().unwrap();
    let same = last.as_deref().is_some_and(|l| l == from || (l.file_name() == from.file_name()
        && l.parent().and_then(|d| d.canonicalize().ok()).as_deref() == from.parent()));
    if !same { return }
    *last = to.map(Path::to_path_buf);
    drop(last);
    let a = app.clone();
    let _ = app.run_on_main_thread(move || ui::refresh_tray(&a));
}

#[tauri::command]
async fn rename_capture(app: AppHandle, path: String, name: String) -> Result<String, String> {
    let p = inside(&app.state::<AppState>(), &path)?;
    let name = name.trim();
    if name.is_empty() || name.contains(['/', '\0']) || name.starts_with('.') { return Err("invalid name".into()) }
    let ext = p.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_default();
    let new = p.with_file_name(if name.ends_with(&format!(".{ext}")) { name.to_string() } else { format!("{name}.{ext}") });
    if new.exists() { return Err("a file with that name exists".into()) }
    fs::rename(&p, &new).map_err(|e| e.to_string())?;
    share::renamed(&p, &new);
    let _ = fs::rename(capture::thumb_path(&p), capture::thumb_path(&new));
    let _ = fs::rename(capture::text_path(&p), capture::text_path(&new));
    if kind_of(&p) == Some("video") {
        let _ = fs::rename(transcribe::text_path(&p), transcribe::text_path(&new));
        let _ = fs::rename(transcribe::subtitles_path(&p), transcribe::subtitles_path(&new));
    }
    update_last(&app, &p, Some(&new));
    let _ = app.emit("library-changed", ());
    Ok(new.display().to_string())
}

#[tauri::command]
async fn reveal(app: AppHandle, path: String) -> Result<(), String> {
    sys::reveal(&inside(&app.state::<AppState>(), &path)?)
}

#[tauri::command]
async fn open_path(app: AppHandle, path: String) -> Result<(), String> {
    sys::open(&inside(&app.state::<AppState>(), &path)?)
}

#[tauri::command]
fn open_folder(st: State<AppState>) {
    let _ = sys::open(&st.settings().dir());
}

#[tauri::command]
async fn copy_capture(app: AppHandle, path: String) -> Result<(), String> {
    if copy_to_clipboard(&inside(&app.state::<AppState>(), &path)?) { Ok(()) } else { Err(capture::COPY_FAILED.into()) }
}

/// Copy the words in a screenshot, read on this computer. Returns them.
#[tauri::command]
async fn copy_capture_text(app: AppHandle, path: String) -> Result<String, String> {
    capture::copy_text_in(&inside(&app.state::<AppState>(), &path)?)
}

#[tauri::command]
async fn trim_video(app: AppHandle, path: String, start: f64, end: f64) -> Result<String, String> {
    let p = inside(&app.state::<AppState>(), &path)?;
    let out = capture::trim(&p, start, end)?;
    capture::make_thumb(&out);
    let _ = app.emit("library-changed", ());
    Ok(out.display().to_string())
}

#[tauri::command]
async fn export_gif(app: AppHandle, path: String, start: f64, end: f64) -> Result<String, String> {
    let p = inside(&app.state::<AppState>(), &path)?;
    let out = capture::to_gif(&p, start, end)?;
    let _ = app.emit("library-changed", ());
    Ok(out.display().to_string())
}

#[tauri::command]
async fn share_capture(app: AppHandle, path: String) -> Result<Shared, String> {
    let p = inside(&app.state::<AppState>(), &path)?;
    if capture::needs_review(&app, &p) { return Err("it shows private details: check them in the editor that opened".into()) }
    let url = share::share(&p)?;
    let copied = capture::copy_text(&url);
    let _ = app.emit("library-changed", ());
    Ok(Shared { url, copied })
}

/// A new share link, and whether it made it to the clipboard (the window shows it either way).
#[derive(Serialize)]
struct Shared { url: String, copied: bool }

/// The editor shares what it shows (annotations, blurs, crop) without saving over the original:
/// the image is uploaded from a temporary copy, and the link is recorded for the capture.
#[tauri::command]
async fn share_image_data(app: AppHandle, path: String, data_url: String) -> Result<Shared, String> {
    let p = inside(&app.state::<AppState>(), &path)?;
    // A folder of its own, so the upload keeps the capture's name; in Caprec's private temp folder.
    let dir = settings::private_tmp_file("share", "")?;
    fs::create_dir(&dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(p.with_extension("png").file_name().ok_or("bad file name")?);
    let result = fs::write(&tmp, decode_png(&data_url)?).map_err(|e| e.to_string())
        .and_then(|_| share::unshare(&p)) // a new version replaces the old link
        .and_then(|_| share::share(&tmp));
    let _ = fs::remove_dir_all(&dir);
    let url = result?;
    share::renamed(&tmp, &p);
    let copied = capture::copy_text(&url);
    let _ = app.emit("library-changed", ());
    Ok(Shared { url, copied })
}

/// Private details in a screenshot, for the editor to outline and blur.
#[tauri::command]
async fn find_private(app: AppHandle, path: String) -> Result<Vec<sys::Found>, String> {
    sys::find_private(&inside(&app.state::<AppState>(), &path)?)
}

#[tauri::command]
async fn unshare_capture(app: AppHandle, path: String) -> Result<(), String> {
    let p = inside(&app.state::<AppState>(), &path)?;
    share::unshare(&p)?;
    let _ = app.emit("library-changed", ());
    Ok(())
}

#[tauri::command]
fn copy_text(text: String) -> Result<(), String> {
    if capture::copy_text(&text) { Ok(()) } else { Err(capture::COPY_FAILED.into()) }
}

/// Open a share link in the browser.
#[tauri::command]
fn open_link(url: String) -> Result<(), String> {
    if !is_web_link(&url) { return Err("not a web link".into()) }
    sys::open(std::path::Path::new(&url))
}

/// An https link, or plain http to this computer. The host is parsed, so `http://localhost.evil.com`
/// or `http://localhost@evil.com` is not taken for localhost.
fn is_web_link(link: &str) -> bool {
    let Ok(u) = url::Url::parse(link) else { return false };
    match u.scheme() {
        "https" => u.host().is_some(),
        "http" => match u.host() {
            Some(url::Host::Domain(d)) => d.eq_ignore_ascii_case("localhost"),
            Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
            Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
            None => false,
        },
        _ => false,
    }
}

/// `ask`: open with the Ask AI panel.
#[tauri::command]
fn edit_image(app: AppHandle, path: String, ask: Option<bool>) -> Result<(), String> {
    let p = inside(&app.state::<AppState>(), &path)?;
    if ask == Some(true) { ui::open_editor_asking(&app, &p) } else { ui::open_editor(&app, &p) }
    Ok(())
}

// ---------- commands: Ask AI and transcription ----------

/// Ask about a screenshot: `image` is what the editor shows (a PNG or JPEG data URL), `turns` the
/// conversation so far, ending with the new question. Returns the answer.
#[tauri::command]
async fn ask_ai(app: AppHandle, image: String, turns: Vec<ask::Turn>) -> Result<String, String> {
    let srv = ask::server(&app.state::<AppState>().settings())?;
    ask::ask(&srv, &image, &turns)
}

/// Transcribe a recording; the text is saved next to it and returned.
#[tauri::command]
async fn transcribe_capture(app: AppHandle, path: String) -> Result<String, String> {
    let p = inside(&app.state::<AppState>(), &path)?;
    if kind_of(&p) != Some("video") { return Err("only recordings can be transcribed".into()) }
    let text = transcribe::recording(&app.state::<AppState>().settings(), &p)?;
    let _ = app.emit("library-changed", ());
    Ok(text)
}

#[tauri::command]
async fn test_whisper(app: AppHandle) -> Result<String, String> {
    transcribe::self_test(&app.state::<AppState>().settings())
}

// ---------- commands: Whisper models (Settings window only) ----------

fn in_settings(window: &tauri::WebviewWindow) -> Result<(), String> {
    if window.label() == "settings" { Ok(()) } else { Err("Open Settings to manage Whisper models.".into()) }
}

#[tauri::command]
fn whisper_models(window: tauri::WebviewWindow) -> Result<Vec<serde_json::Value>, String> {
    in_settings(&window)?;
    Ok(transcribe::model_list())
}

/// Download a model from the list; progress goes to the Settings window only. Returns its path.
#[tauri::command]
async fn whisper_download(window: tauri::WebviewWindow, id: String) -> Result<String, String> {
    in_settings(&window)?;
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || {
        transcribe::download_model(&id, |done, total| {
            let _ = app.emit_to("settings", "whisper-progress", serde_json::json!({ "id": id, "done": done, "total": total }));
        }).map(|p| p.to_string_lossy().into_owned())
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
fn whisper_cancel(window: tauri::WebviewWindow) -> Result<(), String> {
    in_settings(&window)?;
    transcribe::cancel_download();
    Ok(())
}

#[tauri::command]
fn whisper_delete(window: tauri::WebviewWindow, id: String) -> Result<(), String> {
    in_settings(&window)?;
    transcribe::delete_model(&id)
}

/// The editor loads pixels through here: an image from the file protocol would taint its canvas
/// and block export.
#[tauri::command]
async fn read_image(app: AppHandle, path: String) -> Result<String, String> {
    let p = inside(&app.state::<AppState>(), &path)?;
    let mime = if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("png")) { "png" } else { "jpeg" };
    let bytes = fs::read(&p).map_err(|e| e.to_string())?;
    Ok(format!("data:image/{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

fn decode_png(data_url: &str) -> Result<Vec<u8>, String> {
    let b64 = data_url.strip_prefix("data:image/png;base64,").ok_or("expected a PNG data URL")?;
    base64::engine::general_purpose::STANDARD.decode(b64).map_err(|e| e.to_string())
}

/// Save the editor's result: over the original, or as a new "_edited" file.
#[tauri::command]
async fn save_image(app: AppHandle, path: String, data_url: String, as_copy: bool) -> Result<String, String> {
    let p = inside(&app.state::<AppState>(), &path)?;
    let bytes = decode_png(&data_url)?;
    let out = if as_copy {
        let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        capture::unique(p.with_file_name(format!("{stem}_edited_{}.png", capture::stamp())))
    } else {
        p.with_extension("png")
    };
    fs::write(&out, bytes).map_err(|e| e.to_string())?;
    *app.state::<AppState>().last.lock().unwrap() = Some(out.clone());
    let _ = app.emit("library-changed", ());
    Ok(out.display().to_string())
}

#[tauri::command]
async fn copy_image_data(data_url: String) -> Result<(), String> {
    // The clipboard reads the file before copy_to_clipboard returns, so it can go right after.
    let tmp = settings::private_tmp_file("clip", ".png")?;
    let copied = fs::write(&tmp, decode_png(&data_url)?).map_err(|e| e.to_string()).map(|_| copy_to_clipboard(&tmp));
    let _ = fs::remove_file(&tmp);
    if copied? { Ok(()) } else { Err(capture::COPY_FAILED.into()) }
}

// ---------- commands: recording ----------

#[tauri::command]
fn region_selected(app: AppHandle, rect: Rect) {
    let pick = ui::close_overlay(&app);
    #[cfg(target_os = "linux")]
    if pick != ui::Pick::Record { return capture::screenshot_region(app, rect, pick) }
    let _ = pick;
    // Let the overlay disappear before the first frame is captured.
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(150));
        start_or_notify(&app, rect);
    });
}

#[tauri::command]
fn cancel_select(app: AppHandle) { ui::close_overlay(&app); }

#[tauri::command]
fn rec_status(st: State<AppState>) -> Option<capture::RecStatus> {
    // try_lock: while a pause or stop is writing its segment, don't freeze the main thread.
    st.rec.try_lock().ok()?.as_ref().map(Recording::status)
}

#[tauri::command]
fn rec_pause(app: AppHandle) { capture::toggle_pause(&app) }

#[tauri::command]
fn rec_stop(app: AppHandle) { capture::stop(&app, true) }

#[tauri::command]
fn rec_cancel(app: AppHandle) { capture::stop(&app, false) }

#[tauri::command]
fn toggle_camera(app: AppHandle) { menu_action(&app, "camera") }

#[tauri::command]
fn camera_size(app: AppHandle, size: u32) -> Result<(), String> {
    let mut s = app.state::<AppState>().settings();
    s.camera_size = size.clamp(100, 600);
    apply_settings(&app, s)?;
    ui::set_camera(&app, true);
    Ok(())
}

/// Pages report errors here so they land in Caprec's log (stderr).
#[tauri::command]
fn js_log(window: tauri::Window, msg: String) {
    eprintln!("caprec [{}]: {}", window.label(), msg.chars().take(2000).collect::<String>());
}

#[tauri::command]
fn open_gallery(app: AppHandle) { ui::open_gallery(&app, None) }

#[tauri::command]
fn open_settings(app: AppHandle) { ui::open_settings(&app) }

// ---------- commands: sharing setup ----------

#[derive(Serialize)]
struct ShareStatus { has_secret: bool, has_ai_key: bool, has_stt_key: bool, has_llm_key: bool, has_tts_key: bool, has_ask_key: bool, has_live_key: bool }

#[tauri::command]
async fn share_status() -> ShareStatus {
    ShareStatus {
        has_secret: share::has_secret(),
        has_ai_key: dictate::key("ai_api_key").is_some(),
        has_stt_key: dictate::key("stt_api_key").is_some(),
        has_llm_key: dictate::key("llm_api_key").is_some(),
        has_tts_key: dictate::key("tts_api_key").is_some(),
        has_ask_key: dictate::key("ask_api_key").is_some(),
        has_live_key: dictate::key("live_api_key").is_some(),
    }
}

/// The secret goes to secrets.json (private to your user), never into settings.json.
#[tauri::command]
fn set_share_secret(secret: String) -> Result<(), String> { share::set_secret(secret.trim()) }

/// Buttons on the side launcher run the same actions as the menu.
#[tauri::command]
fn launcher_action(app: AppHandle, id: String) {
    match id.as_str() {
        "fold" | "unfold" => launcher::fold(id == "fold"),
        "shot" | "shot_full" | "record" | "dictate" | "gallery" | "assistant" => menu_action(&app, &id),
        _ => {}
    }
}

/// The page's print CSS decides what is printed (the image, not the buttons).
#[tauri::command]
fn print_page(window: tauri::WebviewWindow) -> Result<(), String> { window.print().map_err(|e| e.to_string()) }

#[tauri::command]
async fn list_mics() -> Vec<capture::Mic> { capture::mics() }

/// Listen for 2 seconds on a microphone (its uid; empty = default) and return the peak level in dB.
#[tauri::command]
async fn test_mic(uid: String, gain_db: f64) -> Result<f64, String> {
    let mic = capture::mics().into_iter().find(|m| m.uid == uid);
    if !uid.is_empty() && mic.is_none() { return Err("that microphone is not connected".into()) }
    capture::mic_peak(mic.as_ref(), 2, gain_db)
}

/// The key of the AI provider ("ai") or of one job's own server ("stt", "tts", "llm", "ask",
/// "live"). Empty removes it.
fn set_server_key(which: &str, key: &str) -> Result<(), String> {
    match which {
        "ai" | "stt" | "tts" | "llm" | "ask" | "live" => settings::set_secret(&format!("{which}_api_key"), key.trim()),
        _ => Err("use ai, stt, tts, llm, ask or live".into()),
    }
}

#[tauri::command]
fn set_speech_key(which: String, key: String) -> Result<(), String> { set_server_key(&which, &key) }

// ---------- commands: AI models ----------

#[tauri::command]
fn model_defaults() -> models::Defaults { models::DEFAULTS }

/// What the provider offers for each job. Sends a key, so for the Settings window only.
#[tauri::command]
async fn check_models(window: tauri::WebviewWindow, which: String, url: String, key: String, wants: Vec<models::Want>) -> Result<Vec<models::Found>, String> {
    if window.label() != "settings" { return Err("Open Settings to choose a model.".into()) }
    let s = window.state::<AppState>().settings();
    models::check(&s, &which, &url, &key, &wants)
}

/// Voices from the chosen speech server; empty when the server has no voice endpoint.
#[tauri::command]
async fn tts_voices(window: tauri::WebviewWindow, url: String, key: String) -> Result<Vec<models::Voice>, String> {
    if window.label() != "settings" { return Err("Open Settings to choose a voice.".into()) }
    let s = window.state::<AppState>().settings();
    tauri::async_runtime::spawn_blocking(move || models::voices(&s, &url, &key)).await.map_err(|e| e.to_string())?
}

/// Whether local read aloud (Supertonic) is available and downloaded.
#[tauri::command]
fn tts_local_status() -> serde_json::Value { local_tts::status() }

#[tauri::command]
async fn tts_local_download(app: AppHandle) -> Result<String, String> {
    let progress_app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        local_tts::install(&mut |done, total| {
            let _ = progress_app.emit("tts-local-progress", serde_json::json!({ "done": done, "total": total }));
        }).map(|p| p.to_string_lossy().into_owned())
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
fn tts_local_cancel() { local_tts::cancel(); }

#[tauri::command]
fn tts_local_delete() -> Result<(), String> { local_tts::delete() }

// ---------- commands: ChatGPT plan ----------

#[tauri::command]
async fn chatgpt_status() -> chatgpt::Status { chatgpt::status() }

#[tauri::command]
async fn chatgpt_models() -> Result<Vec<chatgpt::Model>, String> { chatgpt::models() }

/// Sign in through the browser, then switch the Assistant, clean-up and Live to the plan.
#[tauri::command]
async fn chatgpt_sign_in(app: AppHandle, other: bool) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        chatgpt::sign_in(other, |url| sys::open(Path::new(url)))?;
        let offered = chatgpt::models().unwrap_or_default();
        let mut s = app.state::<AppState>().settings();
        s.chatgpt_plan = true;
        for model in [&mut s.chatgpt_model, &mut s.chatgpt_live_model] {
            // No list: keep the choice (an empty one means the default).
            if let Some(first) = offered.first() && !offered.iter().any(|m| m.slug == *model) {
                *model = first.slug.clone();
            }
        }
        let main = app.clone();
        ui::on_main(&app, move || apply_settings(&main, s))?
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
fn chatgpt_cancel() { chatgpt::cancel_sign_in() }

/// Returns false when OpenAI could not be told, so the page can say so.
#[tauri::command]
async fn chatgpt_sign_out(app: AppHandle) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let told = chatgpt::sign_out()?;
        let mut s = app.state::<AppState>().settings();
        s.chatgpt_plan = false;
        let main = app.clone();
        ui::on_main(&app, move || apply_settings(&main, s))??;
        Ok(told)
    }).await.map_err(|e| e.to_string())?
}

/// Speak a sample sentence with the saved text-to-speech settings.
#[tauri::command]
async fn test_tts(app: AppHandle) -> Result<String, String> {
    let s = app.state::<AppState>().settings();
    let started = std::time::Instant::now();
    speak::say(&s, "This is how Caprec reads your selected text aloud.")?;
    Ok(format!("Works: spoke the sample ({:.1} s)", started.elapsed().as_secs_f64()))
}

#[tauri::command]
fn dictate_stop(app: AppHandle) { dictate::stop(&app, true) }

#[tauri::command]
fn dictate_cancel(app: AppHandle) { dictate::stop(&app, false) }

#[tauri::command]
async fn test_share() -> Result<String, String> { share::self_test() }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        assert_eq!(kind_of(Path::new("a.PNG")), Some("image"));
        assert_eq!(kind_of(Path::new("a.mp4")), Some("video"));
        assert_eq!(kind_of(Path::new("a.gif")), Some("gif"));
        assert_eq!(kind_of(Path::new("a.mkv")), Some("video"));
        assert_eq!(kind_of(Path::new("a.txt")), None);
    }

    #[test]
    fn web_links_are_parsed_not_prefix_matched() {
        assert!(is_web_link("https://example.com/s/abc/shot.png"));
        assert!(is_web_link("http://localhost:8080/x"));
        assert!(is_web_link("http://127.0.0.1:11434/"));
        assert!(is_web_link("http://[::1]/"));
        assert!(!is_web_link("http://localhost.evil.com/x"), "a lookalike host");
        assert!(!is_web_link("http://localhost@evil.com/"), "user info, not the host");
        assert!(!is_web_link("http://example.com/"));
        assert!(!is_web_link("file:///etc/passwd"));
        assert!(!is_web_link("javascript:alert(1)"));
        assert!(!is_web_link("https://"));
    }

    #[test]
    fn png_data_url() {
        assert_eq!(decode_png("data:image/png;base64,aGk=").unwrap(), b"hi");
        assert!(decode_png("data:image/jpeg;base64,aGk=").is_err());
    }

    #[test]
    fn default_assistant_shortcuts_are_valid_and_unique() {
        let parsed = parse_shortcuts(&configured_shortcuts(&Settings::default())).unwrap();
        assert_eq!(parsed.len(), 16);
        assert!(parsed.iter().any(|(_, a)| *a == "assistant"));
        assert!(parsed.iter().any(|(_, a)| *a == "assistant_ask"));
        assert!(parsed.iter().any(|(_, a)| *a == "live"));
    }

    #[test]
    fn duplicate_shortcuts_are_rejected_before_registration() {
        let err = parse_shortcuts(&[("Alt+A", "shot"), ("Alt+A", "assistant")]).unwrap_err();
        assert!(err.contains("more than once"), "{err}");
        assert!(parse_shortcuts(&[("not a shortcut", "shot")]).is_err());
    }
}
