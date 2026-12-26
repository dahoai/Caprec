//! macOS calls: capture with `screencapture`, AVFoundation microphones, clipboard and notifications
//! through AppleScript, login item, Trash, text recognition, and synthetic ⌘C / ⌘V for dictation
//! and reading aloud. `linux.rs` has the same functions for Linux.

use std::ffi::{c_char, c_void, CString};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use std::ptr::null_mut;

use objc2::runtime::{AnyClass, AnyObject, Bool, Sel};
use objc2::encode::{Encode, Encoding};
use objc2::msg_send;

#[link(name = "ServiceManagement", kind = "framework")]
unsafe extern "C" {}

fn class(name: &std::ffi::CStr) -> Result<&'static AnyClass, String> {
    AnyClass::get(name).ok_or_else(|| format!("{name:?} is not available on this macOS"))
}

unsafe fn ns_string(s: &str) -> Result<*mut AnyObject, String> {
    let c = CString::new(s).map_err(|e| e.to_string())?;
    let ptr: *const c_char = c.as_ptr();
    Ok(unsafe { msg_send![class(c"NSString")?, stringWithUTF8String: ptr] })
}

use crate::capture::{Mic, Rect, Shot};

/// Where a permission is turned on, for error messages.
pub const SCREEN_HINT: &str = "allow Caprec under Screen & System Audio Recording";
pub const MIC_HINT: &str = "Allow Caprec under Privacy & Security > Microphone.";
pub const PASTE_HINT: &str = "Dictation copied: press ⌘V. To paste automatically, allow Caprec under Privacy & Security > Accessibility (\"System & App Protection Override\" on newer macOS)";
/// Recordings are written in segments of this type, then joined into an .mp4.
pub const SEGMENT_EXT: &str = "mov";

// ---------- AppleScript: notifications, clipboard, folder picker ----------

/// Quote text as an AppleScript string literal.
pub fn as_str(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

pub fn osascript(script: &str) -> Option<String> {
    let out = Command::new("osascript").args(["-e", script]).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

pub fn notify(msg: &str) {
    let script = format!("display notification {} with title \"Caprec\"", as_str(msg));
    std::thread::spawn(move || { osascript(&script); });
}

/// Images go on the clipboard as pixels; videos and GIFs as a file to paste in Finder, Slack or mail.
pub fn copy_to_clipboard(p: &Path) -> bool {
    let path = as_str(&p.display().to_string());
    if p.extension().is_some_and(|e| e == "png") {
        osascript(&format!("set the clipboard to (read (POSIX file {path}) as «class PNGf»)")).is_some()
    } else {
        osascript(&format!("set the clipboard to (POSIX file {path})")).is_some()
    }
}

/// Put plain text (a link) on the clipboard; false when it failed.
pub fn copy_text(s: &str) -> bool {
    osascript(&format!("set the clipboard to {}", as_str(s))).is_some()
}

/// Nothing to set up on macOS (Linux keeps the app to reach its clipboard).
pub fn init(_app: &tauri::AppHandle) {}

pub fn choose_folder() -> Option<String> {
    osascript("POSIX path of (choose folder with prompt \"Save captures in\")")
        .map(|p| p.trim_end_matches('/').to_string())
}

pub fn open(p: &Path) -> Result<(), String> {
    Command::new("open").arg(p).status().map(|_| ()).map_err(|e| e.to_string())
}

/// Show the file selected in Finder.
pub fn reveal(p: &Path) -> Result<(), String> {
    Command::new("open").arg("-R").arg(p).status().map(|_| ()).map_err(|e| e.to_string())
}

// ---------- capture ----------

/// What `screencapture -R` takes: a rectangle in global screen points.
fn region(r: &Rect) -> String {
    format!("-R{},{},{},{}", r.x.round(), r.y.round(), r.w.round(), r.h.round())
}

/// Take a screenshot into `file` (left missing when it was cancelled or failed). `screen` is the
/// monitor under the mouse; macOS works in points, so `_scale` is unused.
pub fn screenshot(kind: &Shot, screen: Option<Rect>, _scale: f64, file: &Path) {
    let mut cmd = Command::new("screencapture");
    cmd.arg("-x");
    match kind {
        Shot::Interactive | Shot::Text | Shot::Ask => { cmd.arg("-i"); }
        Shot::FullScreen => { if let Some(r) = screen { cmd.arg(region(&r)); } }
        Shot::Delayed(s) => {
            cmd.arg(format!("-T{s}"));
            if let Some(r) = screen { cmd.arg(region(&r)); }
        }
    }
    let _ = cmd.arg(file).status();
}

/// Scale an already-captured private assistant image to at most 2,000 px on its longest side and
/// JPEG-encode it. The caller pre-creates both files and removes them; no capture side effects here.
pub fn assistant_jpeg(raw: &Path, scaled: &Path) -> Result<(), String> {
    let status = Command::new("sips")
        .args(["-Z", "2000", "-s", "format", "jpeg", "-s", "formatOptions", "80"])
        .arg(raw).arg("--out").arg(scaled)
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .status().map_err(|e| e.to_string())?;
    if status.success() && scaled.metadata().is_ok_and(|m| m.is_file() && m.len() > 0) {
        Ok(())
    } else {
        Err("could not prepare the assistant image".into())
    }
}

/// `screencapture -R x,y,w,h` always honors one display's rectangle.
pub fn assistant_capture_honors_rect() -> bool { true }

/// Put a real macOS glass material behind a transparent webview: Liquid Glass
/// (`NSGlassEffectView`, macOS 26+) or the dark HUD `NSVisualEffectView` on older macOS.
/// The glass sits below the webview in the window's content view and resizes with it. Main thread.
pub fn install_glass(window: &tauri::WebviewWindow, radius: f64, tint_alpha: f64) -> Result<(), String> {
    let ns = window.ns_window().map_err(|e| e.to_string())? as *mut AnyObject;
    if ns.is_null() { return Err("No native window".into()); }
    unsafe {
        let content: *mut AnyObject = msg_send![ns, contentView];
        if content.is_null() { return Err("No content view".into()); }
        let bounds: CGRect = msg_send![content, bounds];
        let view: *mut AnyObject = if let Some(cls) = AnyClass::get(c"NSGlassEffectView") {
            let v: *mut AnyObject = msg_send![cls, new];
            let _: () = msg_send![v, setFrame: bounds];
            let _: () = msg_send![v, setAutoresizingMask: 18usize]; // width | height
            let _: () = msg_send![v, setCornerRadius: radius];
            let _: () = msg_send![v, setStyle: 0isize]; // NSGlassEffectViewStyleRegular
            if let Some(color_cls) = AnyClass::get(c"NSColor") {
                let tint: *mut AnyObject = msg_send![color_cls, colorWithSRGBRed: 0.06f64, green: 0.06f64, blue: 0.08f64, alpha: tint_alpha];
                if !tint.is_null() { let _: () = msg_send![v, setTintColor: tint]; }
            }
            apply_dark_appearance(v);
            let sel = Sel::register(c"setEffectIsInteractive:");
            let responds: Bool = msg_send![v, respondsToSelector: sel];
            if responds.as_bool() {
                let _: () = msg_send![v, setEffectIsInteractive: Bool::YES];
            }
            v
        } else if let Some(cls) = AnyClass::get(c"NSVisualEffectView") {
            let v: *mut AnyObject = msg_send![cls, new];
            let _: () = msg_send![v, setFrame: bounds];
            let _: () = msg_send![v, setAutoresizingMask: 18usize];
            let _: () = msg_send![v, setMaterial: 13isize]; // NSVisualEffectMaterialHUDWindow
            let _: () = msg_send![v, setBlendingMode: 0isize]; // behindWindow
            let _: () = msg_send![v, setState: 1isize]; // active
            apply_dark_appearance(v);
            let _: () = msg_send![v, setWantsLayer: Bool::YES];
            let layer: *mut AnyObject = msg_send![v, layer];
            if !layer.is_null() {
                let _: () = msg_send![layer, setCornerRadius: radius];
                let _: () = msg_send![layer, setMasksToBounds: Bool::YES];
            }
            v
        } else {
            return Err("No glass view class".into());
        };
        // Keep Tauri's own content view in charge of the webview; the glass sits behind it.
        let _: () = msg_send![content, addSubview: view, positioned: -1isize, relativeTo: null_mut::<AnyObject>()];
        let _: () = msg_send![view, release]; // the content view keeps it; `new` gave us one too many
    }
    Ok(())
}

unsafe fn apply_dark_appearance(view: *mut AnyObject) {
    if let Some(cls) = AnyClass::get(c"NSAppearance")
        && let Ok(name) = unsafe { ns_string("NSAppearanceNameDarkAqua") }
    {
        let appearance: *mut AnyObject = unsafe { msg_send![cls, appearanceNamed: name] };
        if !appearance.is_null() {
            let _: () = unsafe { msg_send![view, setAppearance: appearance] };
        }
    }
}

/// One display as JPEG bytes at most `max_px` on its longest side, captured in-process with
/// ScreenCaptureKit (macOS 14+), leaving out Caprec's own windows and those of the `hidden` processes. None when unavailable or
/// failed, so Live falls back to `screencapture` + `sips`.
pub fn live_jpeg(screen: Rect, max_px: u32, quality: f64, hidden: &[i32]) -> Option<Vec<u8>> {
    unsafe extern "C" {
        fn caprec_live_capture_available() -> i32;
        fn caprec_live_capture(x: f64, y: f64, w: f64, h: f64, max_px: u32, quality: f64, hidden: *const i32, hidden_count: usize, out: *mut *mut u8, out_len: *mut usize) -> i32;
        fn caprec_live_free(ptr: *mut u8);
    }
    if unsafe { caprec_live_capture_available() } != 1 {
        return None;
    }
    let mut ptr: *mut u8 = std::ptr::null_mut();
    let mut len: usize = 0;
    let status = unsafe {
        caprec_live_capture(screen.x, screen.y, screen.w, screen.h, max_px, quality, hidden.as_ptr(), hidden.len(), &mut ptr, &mut len)
    };
    if status != 0 || ptr.is_null() || len == 0 {
        return None;
    }
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len).to_vec() };
    unsafe { caprec_live_free(ptr) };
    Some(bytes)
}

/// How different two screenshots are in a square, given as fractions of the picture (its centre and
/// half its size): 0 is the same, 255 the opposite. None when one can't be read.
pub fn patch_difference(a: &[u8], b: &[u8], center: (f64, f64), half: (f64, f64)) -> Option<f64> {
    unsafe extern "C" {
        fn caprec_patch_difference(a: *const u8, a_len: usize, b: *const u8, b_len: usize, cx: f64, cy: f64, hw: f64, hh: f64) -> f64;
    }
    let d = unsafe { caprec_patch_difference(a.as_ptr(), a.len(), b.as_ptr(), b.len(), center.0, center.1, half.0, half.1) };
    (d >= 0.0).then_some(d)
}


/// Start recording `rect` into `file`. `mic`: None = no microphone, Some(None) = the default input,
/// Some(Some(uid)) = that input. SIGINT makes screencapture write its file.
pub fn recorder(rect: Rect, mic: Option<Option<&str>>, system_audio: bool, clicks: bool, _scale: f64, file: &Path) -> std::io::Result<Child> {
    let mut cmd = Command::new("screencapture");
    cmd.args(["-x", "-v"]);
    if clicks { cmd.arg("-k"); }
    match mic {
        Some(Some(uid)) => { cmd.arg("-G").arg(uid); }
        Some(None) => { cmd.arg("-g"); }
        None => {}
    }
    if system_audio { cmd.arg("-A"); }
    cmd.arg(region(&rect)).arg(file).stdin(Stdio::null()).spawn()
}

/// H.264 on the Mac's video encoder. Constant quality only exists on Apple Silicon; Intel Macs
/// get a bitrate instead.
pub fn h264(quality: &str) -> Vec<String> {
    let (q, rate) = match quality { "medium" => ("55", "4M"), "small" => ("40", "1500k"), _ => ("70", "8M") };
    let rate_arg = if cfg!(target_arch = "aarch64") { ["-q:v", q] } else { ["-b:v", rate] };
    ["-c:v", "h264_videotoolbox", rate_arg[0], rate_arg[1]].map(String::from).to_vec()
}

// ---------- microphones ----------

/// Audio inputs as AVFoundation lists them. `index` is only valid for the listing it came from.
pub fn mics() -> Vec<Mic> {
    Command::new(crate::capture::ffmpeg_bin()).args(["-hide_banner", "-f", "avfoundation", "-list_devices", "true", "-i", ""])
        .output().map(|o| parse_mics(&String::from_utf8_lossy(&o.stderr))).unwrap_or_default()
}

fn parse_mics(listing: &str) -> Vec<Mic> {
    let mut audio = false;
    listing.lines().filter_map(|l| {
        if l.contains("AVFoundation audio devices:") { audio = true; return None }
        if l.contains("AVFoundation video devices:") { audio = false; return None }
        if !audio { return None }
        let (_, rest) = l.split_once("] [")?;
        let (index, rest) = rest.split_once("] ")?;
        let (name, rest) = rest.split_once("  [uid:")?;
        let uid = rest.split(']').next()?;
        Some(Mic { index: index.parse().ok()?, name: name.trim().into(), uid: uid.into() })
    }).collect()
}

/// ffmpeg input arguments for a microphone (None = the macOS default input).
pub fn mic_input(mic: Option<&Mic>) -> Vec<String> {
    let input = mic.map(|m| format!(":{}", m.index)).unwrap_or(":default".into());
    vec!["-f".into(), "avfoundation".into(), "-i".into(), input]
}

// ---------- read aloud ----------

/// Copy the selection with ⌘C, read it, and put back what the clipboard held before.
pub fn selected_text() -> Result<String, String> {
    if !can_paste(true) {
        return Err("allow Caprec under Privacy & Security > Accessibility (\"System & App Protection Override\" on newer macOS), so it can copy the selected text".into());
    }
    let before = clipboard_count();
    let old = pbpaste();
    press_copy();
    let t = Instant::now();
    while clipboard_count() == before {
        if t.elapsed() > Duration::from_millis(600) { return Err("select some text first".into()) }
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(30)); // the app may still be writing other formats
    let text = pbpaste();
    // Note: only text is put back; an image you had copied is replaced by the selection.
    if !old.is_empty() { copy_text(&old); }
    let text = text.trim().to_string();
    if text.is_empty() { Err("the selection has no text".into()) } else { Ok(text) }
}

fn pbpaste() -> String {
    Command::new("pbpaste").output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

/// Play an audio file; killing the child stops it.
pub fn player(file: &Path) -> std::io::Result<Child> { Command::new("afplay").arg(file).spawn() }

// ---------- system ----------

/// Start Caprec at login (System Settings > General > Login Items lists it as Caprec).
/// Only an installed .app can register; a development binary is left alone.
pub fn set_login_item(on: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    if !exe.to_string_lossy().contains(".app/Contents/MacOS/") { return Ok(()) }
    unsafe {
        let svc: *mut AnyObject = msg_send![class(c"SMAppService")?, mainAppService];
        // 0 not registered, 1 enabled, 2 waiting for approval in System Settings, 3 not found.
        let status: isize = msg_send![svc, status];
        if on == (status == 1 || status == 2) { return Ok(()) }
        let mut err: *mut AnyObject = null_mut();
        let ok: Bool = if on { msg_send![svc, registerAndReturnError: &mut err] }
                       else { msg_send![svc, unregisterAndReturnError: &mut err] };
        if ok.as_bool() { Ok(()) } else { Err("macOS refused to change the login item".into()) }
    }
}

/// Move a file to the Trash (Finder's Put Back works).
pub fn trash(p: &Path) -> Result<(), String> {
    unsafe {
        let path = ns_string(&p.display().to_string())?;
        let url: *mut AnyObject = msg_send![class(c"NSURL")?, fileURLWithPath: path];
        let fm: *mut AnyObject = msg_send![class(c"NSFileManager")?, defaultManager];
        let mut err: *mut AnyObject = null_mut();
        let ok: Bool = msg_send![fm, trashItemAtURL: url, resultingItemURL: null_mut::<*mut AnyObject>(), error: &mut err];
        if ok.as_bool() { Ok(()) } else { Err(format!("could not move {} to the Trash", p.display())) }
    }
}

// ---------- text recognition ----------

#[link(name = "Vision", kind = "framework")]
unsafe extern "C" {}

/// The text in an image, one line per line of text, read on this Mac by the Vision framework
/// (nothing is uploaded). Empty when the image has no text.
pub fn read_text(p: &Path) -> Result<String, String> {
    Ok(recognize(p, |_| vec![])?.0.join("\n"))
}

/// A private detail found in an image: what it is, its text, and where it is, as fractions of the
/// image size measured from the top left.
#[derive(serde::Serialize, Debug, Clone, PartialEq)]
pub struct Found { pub kind: &'static str, pub text: String, pub x: f64, pub y: f64, pub w: f64, pub h: f64 }

/// Email addresses, keys, card and phone numbers in an image, with their places.
pub fn find_private(p: &Path) -> Result<Vec<Found>, String> {
    Ok(recognize(p, crate::private::find)?.1)
}

#[repr(C)] #[derive(Clone, Copy)] struct NSRange { location: usize, length: usize }
#[repr(C)] #[derive(Clone, Copy, Debug)] struct CGPoint { x: f64, y: f64 }
#[repr(C)] #[derive(Clone, Copy, Debug)] struct CGSize { w: f64, h: f64 }
#[repr(C)] #[derive(Clone, Copy, Debug)] struct CGRect { origin: CGPoint, size: CGSize }
unsafe impl Encode for NSRange { const ENCODING: Encoding = Encoding::Struct("_NSRange", &[usize::ENCODING, usize::ENCODING]); }
unsafe impl Encode for CGPoint { const ENCODING: Encoding = Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]); }
unsafe impl Encode for CGSize { const ENCODING: Encoding = Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]); }
unsafe impl Encode for CGRect { const ENCODING: Encoding = Encoding::Struct("CGRect", &[CGPoint::ENCODING, CGSize::ENCODING]); }

/// Read every line of text, and for the parts of a line that `pick` returns (byte ranges), where
/// they are in the image.
fn recognize<F>(p: &Path, pick: F) -> Result<(Vec<String>, Vec<Found>), String>
where F: Fn(&str) -> Vec<(std::ops::Range<usize>, &'static str)> {
    // Vision can fail to initialize its accurate model. Its fast recognizer uses
    // a different model and can still return both text and redaction bounds.
    match recognize_at_level(p, &pick, 0) {
        Ok(result) => Ok(result),
        Err(accurate_error) => recognize_at_level(p, &pick, 1)
            .map_err(|fast_error| format!("{accurate_error}; fast OCR also failed: {fast_error}")),
    }
}

fn recognize_at_level<F>(p: &Path, pick: &F, level: isize) -> Result<(Vec<String>, Vec<Found>), String>
where F: Fn(&str) -> Vec<(std::ops::Range<usize>, &'static str)> {
    objc2::rc::autoreleasepool(|_| unsafe {
        let path = ns_string(&p.display().to_string())?;
        let url: *mut AnyObject = msg_send![class(c"NSURL")?, fileURLWithPath: path];
        let opts: *mut AnyObject = msg_send![class(c"NSDictionary")?, dictionary];
        let handler: *mut AnyObject = msg_send![class(c"VNImageRequestHandler")?, alloc];
        let handler: *mut AnyObject = msg_send![handler, initWithURL: url, options: opts];
        let req: *mut AnyObject = msg_send![class(c"VNRecognizeTextRequest")?, alloc];
        let req: *mut AnyObject = msg_send![req, init];
        let _: () = msg_send![req, setRecognitionLevel: level];
        let _: () = msg_send![req, setUsesLanguageCorrection: Bool::YES];
        let auto_language = if level == 0 { Bool::YES } else { Bool::NO };
        let _: () = msg_send![req, setAutomaticallyDetectsLanguage: auto_language];
        let reqs: *mut AnyObject = msg_send![class(c"NSArray")?, arrayWithObject: req];
        let mut err: *mut AnyObject = null_mut();
        let ok: Bool = msg_send![handler, performRequests: reqs, error: &mut err];
        let (mut lines, mut found) = (vec![], vec![]);
        if ok.as_bool() {
            // Vision lists the lines in reading order.
            let results: *mut AnyObject = msg_send![req, results];
            let n: usize = if results.is_null() { 0 } else { msg_send![results, count] };
            for i in 0..n {
                let obs: *mut AnyObject = msg_send![results, objectAtIndex: i];
                let best: *mut AnyObject = msg_send![obs, topCandidates: 1usize];
                let cand: *mut AnyObject = msg_send![best, firstObject];
                if cand.is_null() { continue }
                let text: *mut AnyObject = msg_send![cand, string];
                let utf8: *const c_char = msg_send![text, UTF8String];
                if utf8.is_null() { continue }
                let line = std::ffi::CStr::from_ptr(utf8).to_string_lossy().into_owned();
                for (r, kind) in pick(&line) {
                    // Vision counts in UTF-16 units.
                    let range = NSRange { location: line[..r.start].encode_utf16().count(), length: line[r.clone()].encode_utf16().count() };
                    let mut e: *mut AnyObject = null_mut();
                    let rect_obs: *mut AnyObject = msg_send![cand, boundingBoxForRange: range, error: &mut e];
                    if rect_obs.is_null() { continue }
                    // Normalised, with the origin at the bottom left.
                    let b: CGRect = msg_send![rect_obs, boundingBox];
                    found.push(Found { kind, text: line[r].to_string(), x: b.origin.x, y: 1.0 - b.origin.y - b.size.h, w: b.size.w, h: b.size.h });
                }
                lines.push(line);
            }
        }
        let _: () = msg_send![req, release];
        let _: () = msg_send![handler, release];
        if ok.as_bool() { Ok((lines, found)) } else { Err(format!("could not read the text in {}", p.display())) }
    })
}

/// The first read after a new build of the app takes ~30 s while macOS prepares its text model,
/// so read a small built-in image at launch and ⌥T answers in about a second.
pub fn warm_up_text() {
    let f = std::env::temp_dir().join(format!("caprec-warm-{}.png", std::process::id()));
    if std::fs::write(&f, include_bytes!("testdata/text.png")).is_ok() { let _ = read_text(&f); }
    let _ = std::fs::remove_file(f);
}

// ---------- paste ----------

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrustedWithOptions(options: *const c_void) -> bool;
    fn CGEventCreateKeyboardEvent(source: *const c_void, key: u16, down: bool) -> *mut c_void;
    fn CGEventSetFlags(event: *mut c_void, flags: u64);
    fn CGEventPost(tap: u32, event: *mut c_void);
    fn CFRelease(cf: *const c_void);
}

/// Accessibility lets Caprec type ⌘V into other apps. The first call adds Caprec to
/// System Settings > Privacy & Security > Accessibility and asks you to turn it on.
pub fn can_paste(ask: bool) -> bool {
    use core_foundation::{base::TCFType, boolean::CFBoolean, dictionary::CFDictionary, string::CFString};
    let opts = CFDictionary::from_CFType_pairs(&[(
        CFString::from_static_string("AXTrustedCheckOptionPrompt").as_CFType(),
        CFBoolean::from(ask).as_CFType(),
    )]);
    unsafe { AXIsProcessTrustedWithOptions(opts.as_concrete_TypeRef() as *const c_void) }
}

/// Press ⌘V in the frontmost app.
pub fn press_paste() { press_command(9) }

/// Press ⌘C in the frontmost app.
pub fn press_copy() { press_command(8) }

/// Counts up every time anything is copied, so a copy can be detected even when the text is the same.
pub fn clipboard_count() -> isize {
    unsafe {
        let Ok(cls) = class(c"NSPasteboard") else { return 0 };
        let pb: *mut AnyObject = msg_send![cls, generalPasteboard];
        msg_send![pb, changeCount]
    }
}

// Note: key codes 8 (C) and 9 (V) are the same on QWERTY and AZERTY; Dvorak would need a lookup.
fn press_command(key: u16) {
    const COMMAND: u64 = 0x0010_0000;
    unsafe {
        for down in [true, false] {
            let e = CGEventCreateKeyboardEvent(null_mut(), key, down);
            if e.is_null() { return }
            CGEventSetFlags(e, COMMAND); // only ⌘, even if ⌥ from the shortcut is still held
            CGEventPost(0, e); // kCGHIDEventTap
            CFRelease(e);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::capture::{Mic, Rect};

    #[test]
    fn rect_arg_rounds() {
        assert_eq!(super::region(&Rect { x: 10.4, y: 0.6, w: 99.5, h: 50.0 }), "-R10,1,100,50");
    }

    #[test]
    fn applescript_quoting() {
        assert_eq!(super::as_str("/a/b \"c\".png"), r#""/a/b \"c\".png""#);
        assert_eq!(super::as_str(r"a\b"), r#""a\\b""#);
    }

    #[test]
    fn lists_only_audio_inputs() {
        let l = "[AVFoundation indev @ 0x1] AVFoundation video devices:\n\
            [AVFoundation indev @ 0x1] [0] GENERAL WEBCAM  [uid:0x1430001b170211] [serial:GENERAL WEBCAM]\n\
            [AVFoundation indev @ 0x1] AVFoundation audio devices:\n\
            [AVFoundation indev @ 0x1] [0] Example iPhone Microphone  [uid:example-device-id]\n\
            [AVFoundation indev @ 0x1] [1] Logitech USB Headset  [uid:AppleUSBAudioEngine:Logitech USB Headset:Logitech USB Headset:144000:1]\n\
            [in#0 @ 0x2] Error opening input: Input/output error";
        let m = super::parse_mics(l);
        assert_eq!(m.len(), 2);
        assert_eq!(m[0], Mic { index: 0, name: "Example iPhone Microphone".into(), uid: "example-device-id".into() });
        assert_eq!(m[1].uid, "AppleUSBAudioEngine:Logitech USB Headset:Logitech USB Headset:144000:1");
    }

    #[test]
    fn trash_moves_the_file() {
        let f = std::env::temp_dir().join(format!("caprec-trash-test-{}.txt", std::process::id()));
        std::fs::write(&f, b"x").unwrap();
        super::trash(&f).unwrap();
        assert!(!f.exists());
    }

    #[test]
    fn reads_text_in_an_image() {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/testdata/text.png");
        assert_eq!(super::read_text(&p).unwrap(), "Invoice 2041 is due\nhello@example.com");
        assert!(super::read_text(std::path::Path::new("/nonexistent.png")).is_err());
    }

    #[test]
    fn finds_private_details_and_where_they_are() {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/testdata/text.png");
        let f = super::find_private(&p).unwrap();
        assert_eq!(f.len(), 1);
        assert_eq!((f[0].kind, f[0].text.as_str()), ("email", "hello@example.com"));
        // It is on the lower line, near the left edge (the image is 420 × 90).
        assert!(f[0].x < 0.1 && f[0].y > 0.5 && f[0].y + f[0].h <= 1.0, "{:?}", f[0]);
        assert!(f[0].w > 0.3 && f[0].w < 0.6, "{:?}", f[0]);
    }
}

#[cfg(test)]
mod permission_tests {
}
