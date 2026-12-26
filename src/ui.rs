//! Menu bar icon and the app's windows (editor, gallery, settings, region overlay, controls, camera).

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Wry};

use crate::capture::{monitor_rect, notify};
use crate::AppState;

const TRAY: &str = "main";

// ---------- menu bar ----------

#[derive(Clone, Copy, PartialEq)]
enum IconState { Idle, Recording, Paused }

fn icon(state: IconState) -> Image<'static> {
    let n = 36u32;
    let c = n as f32 / 2.0;
    let mut rgba = vec![0u8; (n * n * 4) as usize];
    for y in 0..n {
        for x in 0..n {
            let d = ((x as f32 + 0.5 - c).powi(2) + (y as f32 + 0.5 - c).powi(2)).sqrt();
            let (on, col) = match state {
                // macOS tints the black template icon for the menu bar; Linux panels are usually dark.
                IconState::Idle => ((d < 14.0 && d > 10.5) || d < 6.0, if cfg!(target_os = "macos") { [0, 0, 0, 255] } else { [230, 230, 230, 255] }),
                IconState::Recording => (d < 13.0, [255, 59, 48, 255]),
                // Two pause bars inside an orange disc.
                IconState::Paused => {
                    let bar = (y as f32 - c).abs() < 6.0 && ((x as f32 - c + 3.5).abs() < 1.6 || (x as f32 - c - 3.5).abs() < 1.6);
                    (d < 13.0 && !bar, [255, 149, 0, 255])
                }
            };
            if on {
                let i = ((y * n + x) * 4) as usize;
                rgba[i..i + 4].copy_from_slice(&col);
            }
        }
    }
    Image::new_owned(rgba, n, n)
}

fn item(app: &AppHandle, id: &str, text: &str, enabled: bool, accel: Option<&str>) -> tauri::Result<MenuItem<Wry>> {
    // A shortcut the menu cannot display is still registered globally; show the item without it.
    MenuItem::with_id(app, id, text, enabled, accel)
        .or_else(|_| MenuItem::with_id(app, id, text, enabled, None::<&str>))
}

fn build_menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let st = app.state::<AppState>();
    let s = st.settings();
    let rec = crate::capture::state(app);
    let has_last = st.last.lock().unwrap().is_some();
    let sep = || PredefinedMenuItem::separator(app);

    let menu = Menu::new(app)?;
    match rec {
        None => {
            menu.append(&item(app, "shot", "Screenshot", true, Some(&s.hotkey_screenshot))?)?;
            menu.append(&item(app, "shot_full", "Screenshot full screen", true, Some(&s.hotkey_fullscreen_shot))?)?;
            menu.append(&item(app, "shot_delay", "Screenshot in 5 seconds", true, None)?)?;
            menu.append(&item(app, "shot_text", "Capture text", true, Some(&s.hotkey_text))?)?;
            menu.append(&item(app, "shot_ask", "Ask AI about a region…", true, Some(&s.hotkey_ask))?)?;
            menu.append(&sep()?)?;
            menu.append(&item(app, "rec_region", "Record region…", true, Some(&s.hotkey_record))?)?;
            menu.append(&item(app, "rec_full", "Record full screen", true, None)?)?;
        }
        Some(state) => {
            menu.append(&item(app, "rec_stop", "Stop and save", true, Some(&s.hotkey_record))?)?;
            let pause = if state == "paused" { "Resume" } else { "Pause" };
            menu.append(&item(app, "rec_pause", pause, true, Some(&s.hotkey_pause))?)?;
            menu.append(&item(app, "rec_cancel", "Discard recording", true, None)?)?;
        }
    }
    menu.append(&item(app, "assistant", "Assistant", true, Some(&s.hotkey_assistant))?)?;
    menu.append(&item(app, "assistant_ask", "Ask about the current screen", true, Some(&s.hotkey_assistant_ask))?)?;
    menu.append(&item(app, "live", "Start / stop Live control", true, Some(&s.hotkey_live))?)?;
    menu.append(&sep()?)?;
    menu.append(&item(app, "dictate", "Dictate (hold or tap)", true, Some(&s.hotkey_dictate))?)?;
    menu.append(&item(app, "speak", "Read selection aloud", true, Some(&s.hotkey_speak))?)?;
    menu.append(&sep()?)?;
    let rec_idle = rec.is_none();
    menu.append(&CheckMenuItem::with_id(app, "mic", "Microphone", rec_idle, s.mic, None::<&str>)?)?;
    menu.append(&CheckMenuItem::with_id(app, "sys", "System audio", rec_idle, s.system_audio, None::<&str>)?)?;
    menu.append(&CheckMenuItem::with_id(app, "camera", "Webcam bubble", true, s.camera, None::<&str>)?)?;
    menu.append(&CheckMenuItem::with_id(app, "halo", "Highlight cursor", rec_idle, s.highlight_cursor, None::<&str>)?)?;
    menu.append(&CheckMenuItem::with_id(app, "launcher", "Side launcher", true, s.launcher, None::<&str>)?)?;
    menu.append(&sep()?)?;
    let last = Submenu::with_items(app, "Last capture", has_last, &[
        &item(app, "last_copy", "Copy", true, None)?,
        &item(app, "last_text", "Copy text", true, None)?,
        &item(app, "last_share", "Copy share link", true, None)?,
        &item(app, "last_edit", "Annotate / open", true, None)?,
        &item(app, "last_reveal", if cfg!(target_os = "macos") { "Show in Finder" } else { "Show in folder" }, true, None)?,
    ])?;
    menu.append(&last)?;
    menu.append(&item(app, "gallery", "Gallery", true, Some(&s.hotkey_gallery))?)?;
    menu.append(&item(app, "settings", "Settings…", true, None)?)?;
    menu.append(&sep()?)?;
    menu.append(&item(app, "quit", "Quit Caprec", true, None)?)?;
    Ok(menu)
}

pub fn create_tray(app: &AppHandle) -> tauri::Result<()> {
    TrayIconBuilder::with_id(TRAY)
        .icon(icon(IconState::Idle))
        .icon_as_template(true)
        .tooltip("Caprec")
        .menu(&build_menu(app)?)
        .on_menu_event(|app, e| crate::menu_action(app, e.id().as_ref()))
        .build(app)?;
    Ok(())
}

/// Redraw the menu and icon from current state.
pub fn refresh_tray(app: &AppHandle) {
    let Some(tray) = app.tray_by_id(TRAY) else { return };
    let state = match crate::capture::state(app) {
        None => IconState::Idle,
        Some("paused") => IconState::Paused,
        Some(_) => IconState::Recording,
    };
    let _ = tray.set_icon(Some(icon(state)));
    let _ = tray.set_icon_as_template(state == IconState::Idle);
    match build_menu(app) {
        Ok(m) => { let _ = tray.set_menu(Some(m)); }
        Err(e) => notify(&format!("menu: {e}")),
    }
}

/// Called whenever a recording starts, pauses, resumes or ends.
pub fn recording_changed(app: &AppHandle) {
    let app2 = app.clone();
    let _ = app.run_on_main_thread(move || {
        refresh_tray(&app2);
        let rect = app2.state::<AppState>().rec.lock().unwrap().as_ref().map(|r| r.rect());
        match rect {
            Some(r) => if app2.get_webview_window("controls").is_none() {
                open_controls(&app2, r);
                let s = app2.state::<AppState>().settings();
                let clicks = s.show_clicks && clicks_in_halo();
                let ring = s.highlight_cursor && pointer_is_known();
                if ring || clicks { open_halo(&app2, ring, clicks) }
            },
            None => for label in ["controls", "halo"] {
                if let Some(w) = app2.get_webview_window(label) { let _ = w.close(); }
            },
        }
        let _ = app2.emit("rec-changed", ());
    });
}

// ---------- windows ----------

/// Percent-encode a query value.
pub fn enc(s: &str) -> String {
    s.bytes().map(|b| match b {
        b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => (b as char).to_string(),
        _ => format!("%{b:02X}"),
    }).collect()
}

/// For windows of a fixed size. GTK gives a window that is not resizable the size its page asks for
/// (200 pixels wide at least), not the size it is told.
pub const RESIZABLE: bool = cfg!(target_os = "linux");

pub fn page<'a>(app: &'a AppHandle, label: &str, url: String) -> WebviewWindowBuilder<'a, Wry, AppHandle> {
    WebviewWindowBuilder::new(app, label, WebviewUrl::App(url.into()))
}

fn show(w: tauri::Result<WebviewWindow>) {
    match w {
        Ok(w) => { let _ = w.set_focus(); }
        Err(e) => notify(&format!("window: {e}")),
    }
}

static EDITORS: AtomicU32 = AtomicU32::new(0);

pub fn open_editor(app: &AppHandle, file: &Path) { open_editor_with(app, file, "", false) }

/// The editor with its Ask AI panel open.
pub fn open_editor_asking(app: &AppHandle, file: &Path) { open_editor_with(app, file, "", true) }

/// `share`: "ask" shows the private details found and asks before sharing; "blur" blurs them and
/// shares; "" just opens the editor.
pub fn open_editor_to_share(app: &AppHandle, file: &Path, share: &str) { open_editor_with(app, file, share, false) }

fn open_editor_with(app: &AppHandle, file: &Path, share: &str, ask: bool) {
    let n = EDITORS.fetch_add(1, Ordering::Relaxed);
    let name = file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let ask = if ask { "&ask=1" } else { "" };
    show(page(app, &format!("editor-{n}"), format!("editor.html?path={}&share={share}{ask}", enc(&file.display().to_string())))
        .title(format!("Annotate · {name}"))
        .inner_size(1180.0, 800.0).min_inner_size(640.0, 420.0).center()
        .build());
}

pub fn open_gallery(app: &AppHandle, select: Option<&Path>) {
    if let Some(w) = app.get_webview_window("gallery") {
        if let Some(p) = select { let _ = w.emit("gallery-select", p.display().to_string()); }
        let _ = w.unminimize();
        let _ = w.set_focus();
        return;
    }
    let q = select.map(|p| format!("?select={}", enc(&p.display().to_string()))).unwrap_or_default();
    show(page(app, "gallery", format!("gallery.html{q}"))
        .title("Caprec gallery").inner_size(1200.0, 780.0).min_inner_size(720.0, 480.0).center()
        .build());
}

pub fn open_settings(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("settings") { let _ = w.set_focus(); return; }
    show(page(app, "settings", "settings.html".into())
        .title("Caprec settings").inner_size(560.0, 760.0).resizable(true).center().build());
}

// ---------- floating assistant ----------

const ASSISTANT_W: f64 = 440.0;
const ASSISTANT_H: f64 = 480.0;
const ASSISTANT_STEP: f64 = 40.0;
static ASSISTANT_PLACED: AtomicBool = AtomicBool::new(false);

/// Tell the page its backdrop is a real native glass material (macOS), so CSS keeps the
/// panel itself transparent instead of painting its own dark gradient.
#[cfg(target_os = "macos")]
fn native_glass_script<'a>(b: WebviewWindowBuilder<'a, Wry, AppHandle>) -> WebviewWindowBuilder<'a, Wry, AppHandle> {
    b.initialization_script(
        "(function(){var a=function(){document.documentElement.classList.add('native-glass')};if(document.documentElement)a();else document.addEventListener('DOMContentLoaded',a)})();",
    )
}

/// Create the assistant hidden: its capture protection must be on before the first frame is shown.
pub fn create_assistant(app: &AppHandle) {
    if app.get_webview_window("assistant").is_some() { return }
    ASSISTANT_PLACED.store(false, Ordering::Relaxed);
    // The page may only claim what this platform actually does about self-capture.
    let builder = page(app, "assistant", "assistant.html".into())
        .title("Caprec Assistant")
        .decorations(false).transparent(true).shadow(false).resizable(true).accept_first_mouse(true)
        .always_on_top(true).skip_taskbar(true).visible_on_all_workspaces(true)
        .content_protected(true).visible(false)
        .inner_size(ASSISTANT_W, ASSISTANT_H).min_inner_size(360.0, 300.0);
    #[cfg(target_os = "macos")]
    let builder = native_glass_script(builder);
    match builder.build() {
        Ok(w) => {
            above_everything(&w);
            assistant_native_flags(&w);
            #[cfg(target_os = "macos")]
            if let Err(e) = crate::sys::install_glass(&w, 18.0, 0.42) { eprintln!("assistant glass: {e}"); }
        }
        Err(e) => notify(&format!("assistant: {e}")),
    }
}

/// Keep the assistant out of Cmd-` window cycling while allowing it over full-screen apps.
/// Preserve Tao's CanJoinAllSpaces and every other existing collection-behavior flag.
#[cfg(target_os = "macos")]
fn assistant_native_flags(w: &WebviewWindow) {
    if let Ok(ns) = w.ns_window() {
        let obj = ns as *mut objc2::runtime::AnyObject;
        const IGNORES_CYCLE: usize = 1 << 6;
        const FULL_SCREEN_AUXILIARY: usize = 1 << 8;
        unsafe {
            let old: usize = objc2::msg_send![obj, collectionBehavior];
            let _: () = objc2::msg_send![obj, setCollectionBehavior: old | IGNORES_CYCLE | FULL_SCREEN_AUXILIARY];
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn assistant_native_flags(_w: &WebviewWindow) {}

fn clamp_assistant(x: f64, y: f64, w: f64, h: f64, m: crate::capture::Rect) -> (f64, f64) {
    const PAD: f64 = 8.0;
    let max_x = m.x + (m.w - w - PAD).max(PAD);
    let max_y = m.y + (m.h - h - PAD).max(PAD);
    (x.clamp(m.x + PAD, max_x), y.clamp(m.y + PAD, max_y))
}

/// The monitor holding the assistant's centre, falling back to the one under the pointer.
fn assistant_monitor(app: &AppHandle, w: &WebviewWindow) -> Option<crate::capture::Rect> {
    let k = w.scale_factor().ok()?;
    let p = w.outer_position().ok()?.to_logical::<f64>(k);
    let z = w.outer_size().ok()?.to_logical::<f64>(k);
    let (cx, cy) = (p.x + z.width / 2.0, p.y + z.height / 2.0);
    app.available_monitors().ok()?.iter().find_map(|m| {
        let k = m.scale_factor();
        let p = m.position().to_logical::<f64>(k);
        let z = m.size().to_logical::<f64>(k);
        (cx >= p.x && cy >= p.y && cx < p.x + z.width && cy < p.y + z.height)
            .then_some(crate::capture::Rect { x: p.x, y: p.y, w: z.width, h: z.height })
    }).or_else(|| monitor_rect(app))
}

fn place_assistant_if_needed(app: &AppHandle, w: &WebviewWindow) {
    let k = w.scale_factor().unwrap_or(1.0);
    let valid = ASSISTANT_PLACED.load(Ordering::Relaxed) && w.outer_position().ok()
        .is_some_and(|p| {
            let p = p.to_logical::<f64>(k);
            on_a_monitor(app, p.x, p.y)
        });
    if valid { return }
    let Some(m) = monitor_rect(app) else { return };
    // On Linux a window never shown has no size yet.
    let z = w.outer_size().ok().filter(|z| z.width > 1).map_or(tauri::LogicalSize::new(ASSISTANT_W, ASSISTANT_H), |z| z.to_logical::<f64>(k));
    let (x, y) = clamp_assistant(m.x + m.w - z.width - 24.0, m.y + 56.0, z.width, z.height, m);
    let _ = w.set_position(tauri::LogicalPosition::new(x, y));
    ASSISTANT_PLACED.store(true, Ordering::Relaxed);
}

fn show_assistant(app: &AppHandle) {
    if app.get_webview_window("assistant").is_none() { create_assistant(app) }
    let Some(w) = app.get_webview_window("assistant") else { return };
    place_assistant_if_needed(app, &w);
    let _ = w.show();
    above_everything(&w);
    assistant_native_flags(&w);
    let _ = w.unminimize();
    let _ = w.set_focus();
    let _ = w.emit("assistant-visibility", true);
}

pub fn toggle_assistant(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("assistant")
        && w.is_visible().unwrap_or(false) { hide_assistant(app); return }
    show_assistant(app);
}

pub fn hide_assistant(app: &AppHandle) {
    crate::listen::cancel();
    crate::live::stop();
    if let Some(w) = app.get_webview_window("assistant") {
        let _ = w.hide();
        let _ = w.emit("assistant-visibility", false);
    }
}

pub fn show_assistant_ask(app: &AppHandle) {
    show_assistant(app);
    if let Some(w) = app.get_webview_window("assistant") { let _ = w.emit("assistant-focus-ask", ()); }
}

/// The Live shortcut: open the Assistant if needed and let it start or stop Live.
pub fn toggle_live(app: &AppHandle) {
    show_assistant(app);
    if let Some(w) = app.get_webview_window("assistant") { let _ = w.emit("assistant-toggle-live", ()); }
}

pub fn move_assistant(app: &AppHandle, dx: f64, dy: f64) {
    let Some(w) = app.get_webview_window("assistant") else { return };
    if !w.is_visible().unwrap_or(false) { return }
    let Some(m) = assistant_monitor(app, &w) else { return };
    let Ok(k) = w.scale_factor() else { return };
    let (Ok(p), Ok(z)) = (w.outer_position(), w.outer_size()) else { return };
    let p = p.to_logical::<f64>(k);
    let z = z.to_logical::<f64>(k);
    let (x, y) = clamp_assistant(p.x + dx, p.y + dy, z.width, z.height, m);
    let _ = w.set_position(tauri::LogicalPosition::new(x, y));
}

pub fn move_assistant_action(app: &AppHandle, direction: &str) {
    let (dx, dy) = match direction {
        "up" => (0.0, -ASSISTANT_STEP),
        "down" => (0.0, ASSISTANT_STEP),
        "left" => (-ASSISTANT_STEP, 0.0),
        "right" => (ASSISTANT_STEP, 0.0),
        _ => return,
    };
    move_assistant(app, dx, dy);
}

/// Put a borderless window above the menu bar and Dock.
#[cfg(target_os = "macos")]
fn above_everything(w: &WebviewWindow) {
    if let Ok(ns) = w.ns_window() {
        let obj = ns as *mut objc2::runtime::AnyObject;
        // NSStatusWindowLevel (25) is above the menu bar (24).
        unsafe { let _: () = objc2::msg_send![obj, setLevel: 25isize]; }
    }
}

/// Linux: always-on-top is as high as a window can ask to be.
#[cfg(not(target_os = "macos"))]
fn above_everything(w: &WebviewWindow) { let _ = w.set_always_on_top(true); }

/// Make a window cover a whole monitor. Size first, then position: macOS grows a window upwards from
/// its bottom edge, so one still at its first, smaller size would end up too high.
fn cover(w: &WebviewWindow, m: crate::capture::Rect) {
    let _ = w.set_size(tauri::LogicalSize::new(m.w, m.h));
    let _ = w.set_position(tauri::LogicalPosition::new(m.x, m.y));
    // GNOME moves any other window out from under its dock and top bar.
    #[cfg(target_os = "linux")]
    let _ = w.set_fullscreen(true);
}

/// One of Caprec's windows that takes clicks covers this point (the panel lets them through while
/// Live acts, the marks always do). Call it on the main thread.
pub fn own_window_at(app: &AppHandle, (x, y): (f64, f64)) -> bool {
    app.webview_windows().iter().filter(|(label, w)| !matches!(label.as_str(), "assistant" | "live-overlay") && w.is_visible().unwrap_or(false)).any(|(_, w)| {
        let scale = w.scale_factor().unwrap_or(1.0);
        let (Ok(at), Ok(size)) = (w.outer_position(), w.outer_size()) else { return true };
        let (at, size) = (at.to_logical::<f64>(scale), size.to_logical::<f64>(scale));
        x >= at.x && x < at.x + size.width && y >= at.y && y < at.y + size.height
    })
}

/// Let clicks pass through a window, or stop them again.
fn click_through(w: &WebviewWindow, through: bool) {
    let w2 = w.clone();
    let _ = w.run_on_main_thread(move || {
        // Tao crashes when a window that was never shown has no GDK window yet: make it first.
        #[cfg(target_os = "linux")]
        if let Ok(g) = w2.gtk_window() { gtk::prelude::WidgetExt::realize(&g) }
        let _ = w2.set_ignore_cursor_events(through);
    });
}

// ---------- live control overlay ----------

static LIVE_MARK_EPOCH: AtomicU64 = AtomicU64::new(0);

/// Click-through layer where Live draws temporary pointers, boxes and labels. It is created
/// hidden at launch, never takes focus and is hidden from Caprec's own captures.
pub fn create_live_overlay(app: &AppHandle) {
    if app.get_webview_window("live-overlay").is_some() { return }
    let w = page(app, "live-overlay", "live-overlay.html".into())
        .title("Caprec live marks")
        .decorations(false).transparent(true).shadow(false).resizable(RESIZABLE).accept_first_mouse(false)
        .always_on_top(true).skip_taskbar(true).visible_on_all_workspaces(true).content_protected(true)
        .focused(false).focusable(false).visible(false)
        .build();
    match w {
        Ok(w) => {
            click_through(&w, true);
            above_everything(&w);
        }
        Err(e) => notify(&format!("live overlay: {e}")),
    }
}

/// Show one mark on `display` (the one Live is looking at), above all other windows but without focus.
/// Action workers call this off the main thread, so the AppKit window work is dispatched there.
pub fn show_live_mark(app: &AppHandle, mark: serde_json::Value, display: crate::capture::Rect) {
    let main_app = app.clone();
    let _ = app.run_on_main_thread(move || show_live_mark_main(&main_app, mark, display));
}

fn show_live_mark_main(app: &AppHandle, mark: serde_json::Value, m: crate::capture::Rect) {
    if app.get_webview_window("live-overlay").is_none() { create_live_overlay(app) }
    let Some(w) = app.get_webview_window("live-overlay") else { return };
    cover(&w, m);
    let _ = w.emit("live-mark", mark);
    #[cfg(target_os = "macos")]
    show_inactive(&w);
    #[cfg(not(target_os = "macos"))]
    { let _ = w.show(); }
    let epoch = LIVE_MARK_EPOCH.fetch_add(1, Ordering::SeqCst) + 1;
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(7000));
        if LIVE_MARK_EPOCH.load(Ordering::SeqCst) != epoch { return; }
        let main_app = app.clone();
        let _ = app.run_on_main_thread(move || {
            if LIVE_MARK_EPOCH.load(Ordering::SeqCst) == epoch
                && let Some(w) = main_app.get_webview_window("live-overlay")
            {
                let _ = w.emit("live-clear", ());
                let _ = w.hide();
            }
        });
    });
}

/// Run a short AppKit call on the main thread from an action worker and wait for its result.
pub fn on_main<T: Send + 'static>(app: &AppHandle, f: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    app.run_on_main_thread(move || { let _ = tx.send(f()); }).map_err(|e| e.to_string())?;
    rx.recv_timeout(std::time::Duration::from_secs(3)).map_err(|_| "The app did not answer in time.".to_string())
}

/// While the agent is clicking and typing, let clicks fall through Caprec's own panel so a
/// hidden (content-protected) panel never swallows a model click or steals typed keys.
pub fn set_assistant_click_through(app: &AppHandle, through: bool) {
    let main_app = app.clone();
    let _ = on_main(app, move || {
        if let Some(w) = main_app.get_webview_window("assistant") {
            click_through(&w, through);
        }
    });
}

pub fn clear_live_marks(app: &AppHandle) {
    LIVE_MARK_EPOCH.fetch_add(1, Ordering::SeqCst);
    let main_app = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(w) = main_app.get_webview_window("live-overlay") {
            let _ = w.emit("live-clear", ());
            let _ = w.hide();
        }
    });
}

pub fn hide_live_overlay(app: &AppHandle) {
    clear_live_marks(app);
}

#[cfg(target_os = "macos")]
fn show_inactive(w: &WebviewWindow) {
    if let Ok(ns) = w.ns_window() {
        let obj = ns as *mut objc2::runtime::AnyObject;
        unsafe { let _: () = objc2::msg_send![obj, orderFrontRegardless]; }
    }
}

/// What the overlay's region is for. Recording on macOS; on Linux under X11 the overlay also picks
/// the region for screenshots and text capture.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pick {
    Record,
    #[cfg_attr(target_os = "macos", allow(dead_code))] Shot,
    #[cfg_attr(target_os = "macos", allow(dead_code))] Text,
    #[cfg_attr(target_os = "macos", allow(dead_code))] Ask,
}

static PICK: std::sync::Mutex<Pick> = std::sync::Mutex::new(Pick::Record);

#[derive(serde::Serialize, Clone)]
struct OverlayInit { x: f64, y: f64, w: f64, h: f64, purpose: &'static str }

/// Transparent full-monitor layer where you drag the region to record. It is created hidden
/// at launch, because starting a web view takes a couple of seconds; the hotkey only shows it.
pub fn create_overlay(app: &AppHandle) {
    let w = page(app, "overlay", "overlay.html".into())
        .title("Caprec region")
        .decorations(false).transparent(true).shadow(false).resizable(RESIZABLE).accept_first_mouse(true)
        .always_on_top(true).skip_taskbar(true).visible_on_all_workspaces(true).visible(false)
        .build();
    match w {
        Ok(w) => above_everything(&w),
        Err(e) => notify(&format!("overlay: {e}")),
    }
}

pub fn open_overlay(app: &AppHandle) { open_overlay_for(app, Pick::Record) }

pub fn open_overlay_for(app: &AppHandle, pick: Pick) {
    *PICK.lock().unwrap() = pick;
    if app.get_webview_window("overlay").is_none() { create_overlay(app) }
    let Some(w) = app.get_webview_window("overlay") else { return };
    if w.is_visible().unwrap_or(false) { return }
    let Some(m) = monitor_rect(app) else { notify("No monitor found"); return };
    cover(&w, m);
    let purpose = match pick { Pick::Record => "record", Pick::Shot => "shot", Pick::Text => "text", Pick::Ask => "ask" };
    let _ = w.emit("overlay-init", OverlayInit { x: m.x, y: m.y, w: m.w, h: m.h, purpose });
    let _ = w.show();
    above_everything(&w);
    let _ = w.set_focus();
}

/// Hide the overlay; returns what its region was for.
pub fn close_overlay(app: &AppHandle) -> Pick {
    if let Some(w) = app.get_webview_window("overlay") { let _ = w.hide(); }
    std::mem::replace(&mut *PICK.lock().unwrap(), Pick::Record)
}

/// Small floating timer with pause, stop and discard; hidden from the recording itself.
/// The small "Listening" pill for dictation, created hidden at launch so it shows instantly.
/// It never takes focus: the text must land in the app you were typing in.
pub fn create_pill(app: &AppHandle) {
    let builder = page(app, "dictate", "dictate.html".into())
        .title("Caprec dictation")
        .decorations(false).transparent(true).shadow(false).resizable(RESIZABLE).accept_first_mouse(true)
        .always_on_top(true).skip_taskbar(true).visible_on_all_workspaces(true).visible(false)
        .focused(false).focusable(false).inner_size(290.0, 44.0);
    #[cfg(target_os = "macos")]
    let builder = native_glass_script(builder);
    match builder.build() {
        Ok(w) => {
            #[cfg(not(target_os = "macos"))]
            let _ = w;
            #[cfg(target_os = "macos")]
            if let Err(e) = crate::sys::install_glass(&w, 22.0, 0.42) { eprintln!("dictation glass: {e}"); }
        }
        Err(e) => notify(&format!("dictation pill: {e}")),
    }
}

/// Bottom centre of the screen under the mouse, in front, without activating Caprec.
pub fn show_pill(w: &WebviewWindow) {
    if let Some(m) = monitor_rect(w.app_handle()) {
        let _ = w.set_position(tauri::LogicalPosition::new(m.x + m.w / 2.0 - 145.0, m.y + m.h - 140.0));
    }
    #[cfg(target_os = "macos")]
    if let Ok(ns) = w.ns_window() {
        let obj = ns as *mut objc2::runtime::AnyObject;
        unsafe {
            let _: () = objc2::msg_send![obj, setLevel: 25isize];
            let _: () = objc2::msg_send![obj, orderFrontRegardless];
        }
    }
    #[cfg(not(target_os = "macos"))]
    { let _ = w.show(); }
}

/// macOS's recorder draws clicks itself (`screencapture -k`); on Linux under X11 the halo does.
#[cfg(target_os = "linux")]
fn clicks_in_halo() -> bool { crate::sys::clicks_in_halo() }
#[cfg(not(target_os = "linux"))]
fn clicks_in_halo() -> bool { false }

/// Wayland does not tell an app where the pointer is over other apps, so no halo can follow it.
#[cfg(target_os = "linux")]
fn pointer_is_known() -> bool { crate::sys::clicks_in_halo() }
#[cfg(not(target_os = "linux"))]
fn pointer_is_known() -> bool { true }

#[cfg(target_os = "linux")]
fn mouse_down() -> bool { crate::sys::mouse_down() }
#[cfg(not(target_os = "linux"))]
fn mouse_down() -> bool { false }

/// Window that follows the mouse during a recording: a yellow halo (`ring`), and/or a ripple at
/// each click (`clicks`, Linux on X11). It must not be content-protected (it is meant to show in
/// the video) and lets every click through.
fn open_halo(app: &AppHandle, ring: bool, clicks: bool) {
    const SIZE: f64 = 64.0;
    if app.get_webview_window("halo").is_some() { return } // one follower thread at a time
    let url = format!("halo.html?ring={}&clicks={}", u8::from(ring), u8::from(clicks));
    let w = page(app, "halo", url)
        .decorations(false).transparent(true).shadow(false).resizable(RESIZABLE)
        .always_on_top(true).skip_taskbar(true).visible_on_all_workspaces(true)
        .focused(false).focusable(false).inner_size(SIZE, SIZE)
        .build();
    let Ok(w) = w else { return };
    click_through(&w, true);
    above_everything(&w);
    let app = app.clone();
    std::thread::spawn(move || {
        let mut last = None;
        let mut was_down = false;
        // Note: polls the mouse 60 times a second; a CGEventTap would only wake on movement.
        while app.get_webview_window("halo").is_some() {
            if let Ok(p) = app.cursor_position() {
                let k = w.scale_factor().unwrap_or(1.0);
                let at = (p.x - SIZE / 2.0 * k, p.y - SIZE / 2.0 * k);
                if last != Some(at) {
                    let _ = w.set_position(tauri::PhysicalPosition::new(at.0, at.1));
                    last = Some(at);
                }
            }
            if clicks {
                let down = mouse_down();
                if down && !was_down { let _ = app.emit_to("halo", "halo-click", ()); }
                was_down = down;
            }
            std::thread::sleep(std::time::Duration::from_millis(16));
        }
    });
}

fn open_controls(app: &AppHandle, r: crate::capture::Rect) {
    let (cw, ch) = (300.0, 52.0);
    let m = monitor_rect(app).unwrap_or(r);
    let mut x = r.x + r.w / 2.0 - cw / 2.0;
    let mut y = r.y + r.h + 14.0;
    if y + ch > m.y + m.h - 8.0 { y = m.y + m.h - ch - 90.0; } // region reaches the bottom: float above the Dock
    x = x.clamp(m.x + 8.0, m.x + m.w - cw - 8.0);
    let builder = page(app, "controls", "controls.html".into())
        .decorations(false).transparent(true).shadow(false).resizable(RESIZABLE).accept_first_mouse(true)
        .always_on_top(true).skip_taskbar(true).visible_on_all_workspaces(true)
        .content_protected(true).focused(false).focusable(false)
        .position(x, y).inner_size(cw, ch);
    #[cfg(target_os = "macos")]
    let builder = native_glass_script(builder);
    match builder.build() {
        Ok(w) => {
            #[cfg(not(target_os = "macos"))]
            let _ = w;
            #[cfg(target_os = "macos")]
            if let Err(e) = crate::sys::install_glass(&w, 26.0, 0.42) { eprintln!("controls glass: {e}"); }
        }
        Err(e) => notify(&format!("controls: {e}")),
    }
}

const TOOLBAR_H: f64 = 42.0;

/// True when a point (in points) is on a connected monitor, so a saved spot from an
/// unplugged screen is not reused.
fn on_a_monitor(app: &AppHandle, x: f64, y: f64) -> bool {
    app.available_monitors().unwrap_or_default().iter().any(|m| {
        let s = m.scale_factor();
        let p = m.position().to_logical::<f64>(s);
        let z = m.size().to_logical::<f64>(s);
        x >= p.x && y >= p.y && x < p.x + z.width - 40.0 && y < p.y + z.height - 40.0
    })
}

/// Remember where the bubble was dragged.
pub fn camera_moved(app: &AppHandle, w: &tauri::Window) {
    let (Ok(pos), Ok(scale)) = (w.outer_position(), w.scale_factor()) else { return };
    let p = pos.to_logical::<f64>(scale);
    let st = app.state::<AppState>();
    let mut s = st.settings();
    if s.camera_pos == Some((p.x, p.y)) { return }
    s.camera_pos = Some((p.x, p.y));
    let _ = crate::settings::save(&s);
    st.set_settings(s);
}

/// Round webcam window that floats above everything, so it is part of any recording.
pub fn set_camera(app: &AppHandle, on: bool) {
    let existing = app.get_webview_window("camera");
    if !on {
        if let Some(w) = existing { let _ = w.close(); }
        return;
    }
    let size = app.state::<AppState>().settings().camera_size as f64;
    let height = size + TOOLBAR_H; // room for the toolbar under the bubble
    if let Some(w) = existing {
        // Resizing can move the window; keep its top-left where it was.
        let pos = w.outer_position().ok();
        let _ = w.set_size(tauri::LogicalSize::new(size, height));
        if let Some(p) = pos { let _ = w.set_position(p); }
        let _ = w.emit("settings-changed", ());
        return;
    }
    let m = monitor_rect(app).unwrap_or(crate::capture::Rect { x: 0.0, y: 0.0, w: 1440.0, h: 900.0 });
    let (x, y) = app.state::<AppState>().settings().camera_pos
        .filter(|&(x, y)| on_a_monitor(app, x, y))
        .unwrap_or((m.x + 24.0, m.y + m.h - height - 90.0));
    let w = page(app, "camera", "camera.html".into())
        .decorations(false).transparent(true).shadow(false).resizable(RESIZABLE).accept_first_mouse(true)
        .always_on_top(true).skip_taskbar(true).visible_on_all_workspaces(true).focused(false)
        .position(x, y).inner_size(size, height);
    // WebKitGTK refuses the camera unless the app allows it; this page is Caprec's own.
    #[cfg(target_os = "linux")]
    let w = w.on_permission_request(|_, kind| {
        use tauri::webview::{PermissionKind, PermissionResponse};
        if kind == PermissionKind::Camera { PermissionResponse::Allow } else { PermissionResponse::Default }
    });
    let w = w.build();
    if let Err(e) = w { notify(&format!("camera: {e}")); }
}

#[cfg(test)]
mod tests {
    use super::{clamp_assistant, enc};
    use crate::capture::Rect;

    #[test]
    fn query_encoding() {
        assert_eq!(enc("/Users/me/My shots/a&b.png"), "/Users/me/My%20shots/a%26b.png");
        assert_eq!(enc("é"), "%C3%A9");
    }

    #[test]
    fn assistant_stays_on_its_monitor() {
        let left = Rect { x: -1440.0, y: 0.0, w: 1440.0, h: 900.0 };
        assert_eq!(clamp_assistant(-2000.0, -50.0, 440.0, 600.0, left), (-1432.0, 8.0));
        assert_eq!(clamp_assistant(-100.0, 800.0, 440.0, 600.0, left), (-448.0, 292.0));
        // A window larger than the display remains at the display's padded origin.
        assert_eq!(clamp_assistant(-500.0, 20.0, 1600.0, 1000.0, left), (-1432.0, 8.0));
    }
}
