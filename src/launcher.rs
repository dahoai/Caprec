//! Side launcher: a slim bar of buttons docked to the left or right edge of the main screen.
//! Drag it anywhere: when you let go it snaps to the nearer edge and remembers the height.
//! With auto-hide on, it shrinks to a thin handle until the mouse touches that edge.
//! The fold button at its top collapses it to a small tab; clicking the tab opens it again.
//! It is hidden from screenshots and recordings, and clicking it never takes focus.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, WebviewWindow};

use crate::{capture::notify, AppState};

const W: f64 = 46.0; // open
const MINI: f64 = 8.0; // hidden: just a handle
const H: f64 = 274.0;
const TAB: (f64, f64) = (16.0, 44.0); // folded: a small tab, centred where the bar was
const GAP: f64 = 4.0; // space from the screen edge when open

#[derive(Clone, Copy, Debug, PartialEq)]
struct Screen { x: f64, y: f64, w: f64, h: f64 }

fn screen(app: &AppHandle) -> (Screen, f64) {
    app.primary_monitor().ok().flatten().map(|m| {
        let k = m.scale_factor();
        // Linux desktops keep windows out of their dock and top bar: dock to what is left.
        let (at, size) = if cfg!(target_os = "linux") { (m.work_area().position, m.work_area().size) } else { (*m.position(), *m.size()) };
        (Screen { x: at.x as f64 / k, y: at.y as f64 / k, w: size.width as f64 / k, h: size.height as f64 / k }, k)
    }).unwrap_or((Screen { x: 0.0, y: 0.0, w: 1440.0, h: 900.0 }, 2.0))
}

/// Top-left of the bar: on `side`, `frac` of the way down the free height, `width` wide.
fn place(sc: Screen, left: bool, frac: f64, width: f64) -> (f64, f64) {
    let gap = if width < W { 0.0 } else { GAP };
    let x = if left { sc.x + gap } else { sc.x + sc.w - width - gap };
    (x, sc.y + frac.clamp(0.0, 1.0) * (sc.h - H).max(0.0))
}

/// Where a dragged bar was let go: the nearer edge, and its height as a fraction.
fn dropped_at(sc: Screen, x: f64, y: f64) -> (bool, f64) {
    let left = x + W / 2.0 < sc.x + sc.w / 2.0;
    let free = (sc.h - H).max(1.0);
    (left, ((y - sc.y) / free).clamp(0.0, 1.0))
}

// Moves we make ourselves also fire Moved events; only the user's drags count.
static OURS_UNTIL: Mutex<Option<Instant>> = Mutex::new(None);
static DRAGGED_AT: Mutex<Option<Instant>> = Mutex::new(None);
static OPEN: AtomicBool = AtomicBool::new(true);
static FOLDED: AtomicBool = AtomicBool::new(false);

/// The fold button (true) or a click on the folded tab (false).
pub fn fold(on: bool) { FOLDED.store(on, Ordering::Relaxed) }

/// Called for every Moved event of the launcher window.
pub fn moved() {
    let ours = OURS_UNTIL.lock().unwrap().is_some_and(|t| Instant::now() < t);
    if !ours { *DRAGGED_AT.lock().unwrap() = Some(Instant::now()); }
}

fn move_to(w: &WebviewWindow, x: f64, y: f64, (width, height): (f64, f64)) {
    *OURS_UNTIL.lock().unwrap() = Some(Instant::now() + Duration::from_millis(250));
    let _ = w.set_size(LogicalSize::new(width, height));
    let _ = w.set_position(LogicalPosition::new(x, y));
}

pub fn set(app: &AppHandle, on: bool) {
    let app2 = app.clone();
    let _ = app.run_on_main_thread(move || {
        if !on {
            if let Some(w) = app2.get_webview_window("launcher") { let _ = w.close(); }
            return;
        }
        if app2.get_webview_window("launcher").is_some() { return }
        let s = app2.state::<AppState>().settings();
        let (sc, _) = screen(&app2);
        let (x, y) = place(sc, s.launcher_side == "left", s.launcher_y, W);
        *OURS_UNTIL.lock().unwrap() = Some(Instant::now() + Duration::from_millis(500));
        OPEN.store(true, Ordering::Relaxed);
        FOLDED.store(false, Ordering::Relaxed);
        let built = crate::ui::page(&app2, "launcher", "launcher.html".into())
            .title("Caprec launcher")
            .decorations(false).transparent(true).shadow(false).resizable(crate::ui::RESIZABLE).accept_first_mouse(true)
            .always_on_top(true).skip_taskbar(true).visible_on_all_workspaces(true)
            .focused(false).focusable(false).content_protected(true)
            .position(x, y).inner_size(W, H)
            .build();
        match built {
            Ok(_) => { let a = app2.clone(); thread::spawn(move || watch(a)); }
            Err(e) => notify(&format!("launcher: {e}")),
        }
    });
}

/// Ten times a second: finish a drag (snap + remember), and open or hide the bar.
fn watch(app: AppHandle) {
    let mut last_near = Instant::now();
    let mut last_folded = false;
    while let Some(w) = app.get_webview_window("launcher") {
        thread::sleep(Duration::from_millis(100));
        let st = app.state::<AppState>();
        let s = st.settings();
        let (sc, k) = screen(&app);
        let Ok(pos) = w.outer_position() else { continue };
        let pos = pos.to_logical::<f64>(k);

        // A drag ended 400 ms ago: remember the new edge and height.
        let drag = *DRAGGED_AT.lock().unwrap();
        if let Some(t) = drag {
            if t.elapsed() < Duration::from_millis(400) { continue } // still dragging
            *DRAGGED_AT.lock().unwrap() = None;
            if FOLDED.load(Ordering::Relaxed) { continue } // the tab can't be dragged
            let (left, frac) = dropped_at(sc, pos.x, pos.y);
            let handle = app.clone();
            let _ = app.run_on_main_thread(move || {
                let state = handle.state::<AppState>();
                let mut settings = state.settings();
                settings.launcher_side = if left { "left" } else { "right" }.into();
                settings.launcher_y = frac;
                if let Err(error) = crate::settings::save(&settings) {
                    notify(&error);
                    return;
                }
                let position = (settings.launcher_side.clone(), settings.launcher_y);
                state.set_settings(settings);
                let _ = handle.emit("launcher-position-changed", position);
            });
            continue;
        }

        let left = s.launcher_side == "left";
        let open = if !s.launcher_autohide { true } else {
            let cur = app.cursor_position().map(|p| (p.x / k, p.y / k)).unwrap_or((-1.0, -1.0));
            let at_edge = if left { cur.0 <= sc.x + 2.0 } else { cur.0 >= sc.x + sc.w - 3.0 };
            let (_, y) = place(sc, left, s.launcher_y, W);
            let beside = cur.1 >= y - 40.0 && cur.1 <= y + H + 40.0;
            let over = cur.0 >= pos.x - 16.0 && cur.0 <= pos.x + W + 16.0 && beside;
            if (at_edge && beside) || (OPEN.load(Ordering::Relaxed) && over) { last_near = Instant::now(); }
            last_near.elapsed() < Duration::from_millis(900)
        };
        let folded = FOLDED.load(Ordering::Relaxed);
        let open = open && !folded;
        let size = if folded { TAB } else if open { (W, H) } else { (MINI, H) };
        let (x, y) = place(sc, left, s.launcher_y, size.0);
        let y = y + (H - size.1) / 2.0;
        let mode = if folded { "fold" } else if open { "open" } else { "mini" };
        if open != OPEN.swap(open, Ordering::Relaxed) || folded != last_folded { let _ = w.emit("launcher-mode", mode); }
        last_folded = folded;
        let wrong_size = w.inner_size().map(|z| (z.width as f64 / k - size.0).abs() > 1.0 || (z.height as f64 / k - size.1).abs() > 1.0).unwrap_or(false);
        if (pos.x - x).abs() > 1.0 || (pos.y - y).abs() > 1.0 || wrong_size {
            let w2 = w.clone();
            let _ = app.run_on_main_thread(move || move_to(&w2, x, y, size));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SC: Screen = Screen { x: 0.0, y: 0.0, w: 1920.0, h: 1080.0 };

    #[test]
    fn placement() {
        assert_eq!(place(SC, false, 0.5, W), (1920.0 - W - GAP, (1080.0 - H) / 2.0));
        assert_eq!(place(SC, true, 0.0, W), (GAP, 0.0));
        assert_eq!(place(SC, false, 2.0, MINI), (1920.0 - MINI, 1080.0 - H), "hidden handle touches the edge; frac clamps");
    }

    #[test]
    fn drop_snaps_to_nearer_edge() {
        assert_eq!(dropped_at(SC, 300.0, 0.0), (true, 0.0));
        let (left, frac) = dropped_at(SC, 1500.0, (1080.0 - H) / 4.0);
        assert!(!left);
        assert!((frac - 0.25).abs() < 1e-9);
        // A second screen to the left of the main one
        let s2 = Screen { x: -1440.0, y: 0.0, w: 1440.0, h: 900.0 };
        assert!(dropped_at(s2, -1400.0, 0.0).0);
    }
}
