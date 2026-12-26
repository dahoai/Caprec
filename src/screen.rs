//! Looking at the screen for `hands.rs`: the front app's controls as text and a picture of the
//! display, with password managers left out of both.

use std::thread;
use std::time::Duration;

use tauri::AppHandle;

use crate::ax::{self, Control};
use crate::capture::{self, Rect, Shot};
use crate::{control, policy, settings, sys};

pub const NO_DISPLAY: &str = "No display found: check the HDMI plug.";
/// How long a browser or Electron app takes to list its page's controls once asked.
const WAKE: Duration = Duration::from_millis(900);

/// Picture sizes to try, best first (longest side in pixels, JPEG quality), and the most bytes allowed.
pub struct Look {
    pub max_bytes: usize,
    pub sizes: &'static [(u32, f64)],
}

/// Sent straight to the AI provider, full detail.
pub const LIVE: Look = Look { max_bytes: 14_000_000, sizes: &[(2000, 0.8)] };

/// What an action needs to know about the last reading.
pub struct Seen {
    pub pid: Option<i32>,
    pub snapshot: Option<ax::Snapshot>,
    pub display: Rect,
    pub jpeg: Vec<u8>,
    size: (u32, f64),
    hidden: Vec<i32>,
}

impl Seen {
    pub fn controls(&self) -> &[Control] {
        self.snapshot.as_ref().map(|s| s.controls.as_slice()).unwrap_or_default()
    }
}

pub struct Reading {
    pub text: String,
    /// Empty while a password manager is in front.
    pub jpeg: Vec<u8>,
}

pub fn read(app: &AppHandle, look: &Look) -> Result<(Reading, Seen), String> {
    let display = capture::monitor_rect(app).ok_or(NO_DISPLAY)?;
    let own = std::process::id() as i32;
    let (front, running) = crate::ui::on_main(app, || (control::front_pid().and_then(control::app_info), control::running_apps()))?;
    let front = front.filter(|f| f.pid != own);
    let hidden: Vec<i32> = running.iter().filter(|a| policy::private_app(&a.id, &a.name)).map(|a| a.pid).collect();
    // Pages of System Settings that guard the computer stay out of the picture too.
    let guards = |a: &&control::AppInfo| (a.id.starts_with("com.apple.systempref") || cfg!(target_os = "linux")) && policy::private_settings(&a.id, &ax::front(a.pid).window);
    let hidden: Vec<i32> = hidden.into_iter().chain(running.iter().filter(guards).map(|a| a.pid)).collect();
    let pid = front.as_ref().map(|f| f.pid);
    if let Some(app) = front.as_ref().filter(|f| policy::private_app(&f.id, &f.name)) {
        let text = format!("App in front: {}. It holds passwords, so its window is not shown. Open another app.", app.name);
        return Ok((Reading { text, jpeg: vec![] }, Seen { pid, snapshot: None, display, jpeg: vec![], size: look.sizes[0], hidden }));
    }
    if cfg!(target_os = "linux") && !hidden.is_empty() {
        let text = "A password manager or a settings window is on the screen, so no picture is taken. Ask the user to close or minimize it, or do what was asked without looking.".into();
        return Ok((Reading { text, jpeg: vec![] }, Seen { pid, snapshot: None, display, jpeg: vec![], size: look.sizes[0], hidden }));
    }
    if front.as_ref().is_some_and(|f| (f.browser || f.electron) && ax::wake(f.pid)) {
        thread::sleep(WAKE);
    }
    let snapshot = pid.and_then(ax::snapshot);
    let (jpeg, size) = picture(app, display, look, &hidden)?;
    let mut text = match (&snapshot, &front) {
        (None, Some(f)) => format!("App in front: {}, window \"{}\".\n{}", f.name, ax::front(f.pid).window, describe(None)),
        _ => describe(snapshot.as_ref()),
    };
    if jpeg.is_empty() { text.push_str("\nA password manager or a protected settings page is open, so there is no screenshot and click_at does not work. Use the controls by id."); }
    Ok((Reading { text, jpeg: jpeg.clone() }, Seen { pid, snapshot, display, jpeg, size, hidden }))
}

/// The same picture taken again now, to compare a part of it. None when it can't be taken.
pub fn again(app: &AppHandle, seen: &Seen) -> Option<Vec<u8>> {
    if cfg!(target_os = "linux") { return helper_jpeg(app, seen.display).ok() }
    sys::live_jpeg(seen.display, seen.size.0, seen.size.1, &seen.hidden)
}

/// The best picture under the limit, or the smallest one when none is.
fn fit_jpeg(look: &Look, mut shoot: impl FnMut(u32, f64) -> Option<Vec<u8>>) -> Option<(Vec<u8>, (u32, f64))> {
    let mut last = None;
    for &(px, quality) in look.sizes {
        let jpeg = shoot(px, quality)?;
        let fits = jpeg.len() <= look.max_bytes;
        last = Some((jpeg, (px, quality)));
        if fits { break }
    }
    last
}

fn picture(app: &AppHandle, display: Rect, look: &Look, hidden: &[i32]) -> Result<(Vec<u8>, (u32, f64)), String> {
    // macOS 14+: one in-process ScreenCaptureKit still, no helper process or temp files.
    if let Some(found) = fit_jpeg(look, |px, quality| sys::live_jpeg(display, px, quality, hidden)) {
        return Ok(found);
    }
    // The fallback can't leave a window out: no picture then, only the list of controls.
    if !hidden.is_empty() { return Ok((vec![], look.sizes[0])) }
    Ok((helper_jpeg(app, display)?, look.sizes[0]))
}

fn helper_jpeg(app: &AppHandle, display: Rect) -> Result<Vec<u8>, String> {
    struct Temp(Vec<std::path::PathBuf>);
    impl Drop for Temp {
        fn drop(&mut self) {
            for path in &self.0 {
                let _ = std::fs::remove_file(path);
            }
        }
    }
    let raw = settings::private_tmp_file("live-frame", ".png")?;
    let scaled = settings::private_tmp_file("live-frame", ".jpg")?;
    let _temp = Temp(vec![raw.clone(), scaled.clone()]);
    sys::screenshot(&Shot::FullScreen, Some(display), capture::scale_at(app, display), &raw);
    if !raw.is_file() || raw.metadata().map(|m| m.len()).unwrap_or(0) == 0 {
        return Err(format!("Could not capture the active display. {}", sys::SCREEN_HINT));
    }
    sys::assistant_jpeg(&raw, &scaled).map_err(|_| "Could not prepare the screen image.".to_string())?;
    let jpeg = std::fs::read(&scaled).map_err(|_| "Could not read the prepared screen image.".to_string())?;
    if jpeg.is_empty() { Err("The screen capture was empty.".into()) } else { Ok(jpeg) }
}

/// Which app is in front, its menus and its controls.
fn describe(snapshot: Option<&ax::Snapshot>) -> String {
    let Some(s) = snapshot else {
        return "No control list is available for the app in front. Use the screenshot: click_at, press and type.".into();
    };
    let mut text = format!("App in front: {}", if s.app.is_empty() { "unknown" } else { &s.app });
    if !s.window.is_empty() {
        text.push_str(&format!(", window \"{}\"", s.window));
    }
    text.push('.');
    if !s.menus.is_empty() {
        text.push_str(&format!("\nMenus: {}.", s.menus.join(", ")));
    }
    if s.controls.is_empty() {
        text.push_str("\nThe window lists no controls. Use the screenshot: click_at, press and type.");
    } else {
        text.push_str("\nControls (id role \"label\" = value):\n");
        text.push_str(&ax::render(&s.controls));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_largest_picture_under_the_limit_is_kept() {
        const SMALL: Look = Look { max_bytes: 300_000, sizes: &[(1600, 0.8), (1400, 0.7), (1200, 0.6), (1000, 0.5)] };
        for (weight, size) in [(100, 1600), (200, 1400), (240, 1200), (299, 1000), (900, 1000)] {
            let (jpeg, chosen) = fit_jpeg(&SMALL, |px, _| Some(vec![0; px as usize * weight])).unwrap();
            assert_eq!(chosen.0, size, "{weight}");
            assert_eq!(jpeg.len(), size as usize * weight);
        }
        assert!(fit_jpeg(&SMALL, |_, _| None).is_none());
    }

    #[test]
    fn the_text_lists_menus_and_controls() {
        let mut snap = ax::Snapshot::empty_for_test();
        snap.app = "WhatsApp".into();
        snap.window = "WhatsApp".into();
        snap.menus = vec!["File".into(), "Chat".into()];
        snap.controls = vec![ax::Control { role: "AXTextArea".into(), label: "Compose message".into(), value: String::new(), frame: Rect { x: 0.0, y: 0.0, w: 10.0, h: 10.0 }, enabled: true, focused: false }];
        let text = describe(Some(&snap));
        assert!(text.contains("App in front: WhatsApp") && text.contains("Menus: File, Chat.") && text.contains("[1] text area \"Compose message\""));
        assert!(describe(None).contains("click_at"));
    }

    #[test]
    fn a_changed_spot_is_told_from_an_unchanged_one() {
        // A 64x64 BMP, white with a black square of `side` pixels in the middle.
        let picture = |side: i32| {
            let mut bmp = b"BM".to_vec();
            for n in [54 + 64 * 64 * 3, 0, 54, 40, 64, 64, 1 | 24 << 16, 0, 0, 0, 0, 0, 0] { bmp.extend_from_slice(&i32::to_le_bytes(n)); }
            for y in 0..64 { for x in 0..64 {
                let black = (x - 32i32).abs() * 2 < side && (y - 32i32).abs() * 2 < side;
                bmp.extend([if black { 0 } else { 255 }; 3]);
            } }
            bmp
        };
        let difference = |a: i32, b: i32, half: f64| sys::patch_difference(&picture(a), &picture(b), (0.5, 0.5), (half, half)).unwrap();
        assert!(difference(20, 20, 0.5) < 0.01);
        assert!(difference(0, 30, 0.25) > 100.0);
        assert!(difference(0, 2, 0.5) < 2.0, "a speck is not a change");
        assert!(sys::patch_difference(b"no", &picture(0), (0.5, 0.5), (0.2, 0.2)).is_none());
    }
}
