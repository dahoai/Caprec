//! Linux calls, with the same functions as `mac.rs`. Everything goes through common desktop tools,
//! so nothing is linked in:
//! - screenshots: ffmpeg's x11grab on X11 (Caprec's own overlay picks the region); on Wayland,
//!   grim + slurp (Sway, Hyprland and other wlroots desktops) or the desktop portal (GNOME, KDE)
//! - recording: ffmpeg x11grab + PulseAudio/PipeWire on X11; on Wayland, wf-recorder (wlroots) or
//!   the portal's video through GStreamer
//! - microphones: PulseAudio/PipeWire sources (`pactl`)
//! - clipboard: Caprec's own GTK clipboard (wl-copy first on Wayland, which works without a focused
//!   window; xclip or xsel if GTK can't), wl-paste / xclip to read the selection
//! - typing ⌘V's equivalent, Ctrl+V: xdotool on X11; wtype or the desktop portal on Wayland
//! - text in images: tesseract
//! - notifications: notify-send; Trash: gio (or the freedesktop Trash folder); login: ~/.config/autostart

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, OnceLock};
use std::time::Duration;
use std::{env, fs, thread};

use tauri::AppHandle;

use crate::capture::{ffmpeg_bin, Mic, Rect, Shot};

/// What to check when capture fails, for error messages.
pub const SCREEN_HINT: &str = "on Wayland, allow Caprec to capture the screen when the desktop asks; Sway and Hyprland need grim, slurp and wf-recorder";
pub const MIC_HINT: &str = "Check the microphone in Settings > Recording and in your sound settings.";
pub const PASTE_HINT: &str = "Dictation copied: press Ctrl+V. To paste automatically, install xdotool (X11) or wtype (Wayland)";
/// Recordings are written in segments of this type (it survives an interrupted recorder), then
/// joined into an .mp4.
pub const SEGMENT_EXT: &str = "mkv";

pub fn wayland() -> bool {
    env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
        || env::var("XDG_SESSION_TYPE").is_ok_and(|v| v == "wayland")
}

/// Wayland desktops that let no app read the screen directly: capture goes through the desktop
/// portal. Sway, Hyprland and the like have grim and wf-recorder instead.
pub fn through_portal() -> bool {
    wayland() && !(has("grim") && has("slurp") && !env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.contains("GNOME") || d.contains("KDE")))
}

/// Settings GTK and WebKit only read from the environment. Call first in main, before any thread.
pub fn prepare_environment() {
    // WebKit plays videos through GStreamer, which reads Tauri's asset: addresses only when they are
    // allowed and with the plugin the packages put next to the program (/usr/lib/Caprec).
    if env::var_os("WEBKIT_GST_ALLOWED_URI_PROTOCOLS").is_none() {
        // SAFETY: nothing else runs yet that could read the environment (here and below).
        unsafe { env::set_var("WEBKIT_GST_ALLOWED_URI_PROTOCOLS", "asset") }
    }
    let plugins = env::current_exe().ok().and_then(|p| Some(p.parent()?.parent()?.join("lib/Caprec/gstreamer-1.0"))).filter(|p| p.is_dir());
    if let Some(ours) = plugins {
        let others = env::var_os("GST_PLUGIN_PATH").unwrap_or_default();
        let all = std::iter::once(ours).chain(env::split_paths(&others).filter(|p| !p.as_os_str().is_empty()));
        if let Ok(all) = env::join_paths(all) { unsafe { env::set_var("GST_PLUGIN_PATH", all) } }
    }
    choose_window_system();
}

/// GNOME and KDE let no Wayland app place its own windows or keep them on top, which the region
/// picker, recording controls and dictation pill need: there Caprec's windows run on XWayland.
/// GDK_BACKEND, when set, wins.
fn choose_window_system() {
    if through_portal() && env::var_os("GDK_BACKEND").is_none() && env::var_os("DISPLAY").is_some_and(|d| !d.is_empty()) {
        unsafe { env::set_var("GDK_BACKEND", "x11") }
    }
}

fn windows_on_x11() -> bool { !wayland() || env::var("GDK_BACKEND").is_ok_and(|b| b == "x11") }

/// True when `cmd` is an executable on PATH.
fn has(cmd: &str) -> bool {
    env::var_os("PATH").is_some_and(|paths| env::split_paths(&paths).any(|d| {
        use std::os::unix::fs::PermissionsExt;
        d.join(cmd).metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }))
}

/// Run a command quietly; true when it ran and succeeded.
fn ok(cmd: &mut Command) -> bool {
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

fn output(cmd: &mut Command) -> Option<String> {
    let out = cmd.stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// A file:// URI for a path.
fn file_uri(p: &Path) -> String { format!("file://{}", crate::ui::enc(&p.display().to_string())) }

// ---------- notifications, clipboard, folders ----------

pub fn notify(msg: &str) {
    let msg = msg.to_string();
    thread::spawn(move || { ok(Command::new("notify-send").args(["-a", "Caprec", "Caprec", &msg])); });
}

/// Put `data` on the clipboard as `mime`. The clipboard tools stay in the background to serve it.
static APP: OnceLock<AppHandle> = OnceLock::new();

/// Remember the app, so the clipboard can be reached from any thread.
pub fn init(app: &AppHandle) {
    let _ = APP.set(app.clone());
    if through_portal() && let Err(e) = crate::portal::introduce(&app.config().identifier) { eprintln!("caprec: {e}") }
}

/// Run `f` with Caprec's own GTK clipboard, on the main thread. GTK keeps serving the content while
/// Caprec runs and hands it to the desktop's clipboard manager, so no helper program is needed.
fn gtk_clip(f: impl FnOnce(&gtk::Clipboard) -> bool + Send + 'static) -> bool {
    let run = |f: Box<dyn FnOnce(&gtk::Clipboard) -> bool>| {
        let c = gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD);
        let done = f(&c);
        if done { c.store() }
        done
    };
    if gtk::is_initialized_main_thread() { return run(Box::new(f)) }
    let Some(app) = APP.get() else { return false };
    let (tx, rx) = mpsc::channel();
    let posted = app.run_on_main_thread(move || { let _ = tx.send(run(Box::new(f))); });
    posted.is_ok() && rx.recv_timeout(Duration::from_secs(5)).unwrap_or(false)
}

/// Copy with a helper program: wl-copy on Wayland, xclip or xsel on X11.
fn clip_tool(data: &[u8], mime: Option<&str>) -> bool {
    let mut cmd = if wayland() && has("wl-copy") {
        let mut c = Command::new("wl-copy");
        if let Some(m) = mime { c.args(["--type", m]); }
        c
    } else if has("xclip") {
        let mut c = Command::new("xclip");
        c.args(["-selection", "clipboard"]);
        if let Some(m) = mime { c.args(["-t", m]); }
        c
    } else if mime.is_none() && has("xsel") {
        let mut c = Command::new("xsel");
        c.args(["--clipboard", "--input"]);
        c
    } else {
        return false;
    };
    let Ok(mut child) = cmd.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() else { return false };
    if let Some(mut stdin) = child.stdin.take() { let _ = stdin.write_all(data); }
    child.wait().is_ok_and(|s| s.success())
}

/// Put `data` on the clipboard and say whether it worked. With Wayland windows, wl-copy goes first:
/// GTK can only set the clipboard there while one of Caprec's windows has focus, and a hotkey or the
/// tray menu gives it none. With X11 windows, Caprec's own clipboard always works.
fn clip(data: &[u8], mime: Option<&str>, gtk_way: impl FnOnce(&gtk::Clipboard) -> bool + Send + 'static) -> bool {
    let tool_first = !windows_on_x11() && has("wl-copy");
    let copied = (tool_first && clip_tool(data, mime)) || gtk_clip(gtk_way) || (!tool_first && clip_tool(data, mime));
    if !copied { eprintln!("caprec: could not copy to the clipboard") }
    copied
}

/// Images go on the clipboard as pixels; videos and GIFs as a file to paste in a file manager or
/// chat (or, without a helper program, as the file's path).
pub fn copy_to_clipboard(p: &Path) -> bool {
    if p.extension().is_some_and(|e| e == "png") {
        let Ok(bytes) = fs::read(p) else { return false };
        let file = p.to_path_buf();
        clip(&bytes, Some("image/png"), move |c| {
            gtk::gdk_pixbuf::Pixbuf::from_file(&file).map(|px| c.set_image(&px)).is_ok()
        })
    } else {
        let uri = file_uri(p);
        let tool = format!("{uri}\n");
        clip_tool(tool.as_bytes(), Some("text/uri-list")) || gtk_clip(move |c| { c.set_text(&uri); true })
    }
}

/// Put plain text (a link) on the clipboard; false when nothing could take it.
pub fn copy_text(s: &str) -> bool {
    let text = s.to_string();
    clip(s.as_bytes(), None, move |c| { c.set_text(&text); true })
}

pub fn choose_folder() -> Option<String> {
    let home = crate::settings::home().display().to_string() + "/";
    let picked = if has("zenity") {
        output(Command::new("zenity").args(["--file-selection", "--directory", "--title=Save captures in", "--filename", &home]))
    } else if has("kdialog") {
        output(Command::new("kdialog").args(["--getexistingdirectory", &home, "--title", "Save captures in"]))
    } else {
        crate::capture::notify("Install zenity or kdialog to pick a folder, or set CAPREC_DIR");
        None
    };
    picked.map(|p| p.trim().trim_end_matches('/').to_string()).filter(|p| !p.is_empty())
}

pub fn open(p: &Path) -> Result<(), String> {
    let child = Command::new("xdg-open").arg(p).stdout(Stdio::null()).stderr(Stdio::null()).spawn()
        .map_err(|e| format!("xdg-open: {e}"))?;
    thread::spawn(move || { let mut c = child; let _ = c.wait(); });
    Ok(())
}

/// Show the file selected in the file manager, or open its folder.
pub fn reveal(p: &Path) -> Result<(), String> {
    let shown = ok(Command::new("dbus-send").args([
        "--session", "--dest=org.freedesktop.FileManager1", "--type=method_call",
        "/org/freedesktop/FileManager1", "org.freedesktop.FileManager1.ShowItems",
    ]).arg(format!("array:string:{}", file_uri(p))).arg("string:"));
    if shown { Ok(()) } else { open(p.parent().unwrap_or(Path::new("/"))) }
}

// ---------- capture ----------

/// Caprec's overlay picks the screenshot region, except on wlroots desktops, where slurp does.
pub fn pick_region_in_overlay() -> bool { !wayland() || through_portal() }

/// A rectangle in device pixels, with an even width and height (H.264 needs them).
fn pixels(r: Rect, scale: f64) -> (i64, i64, i64, i64) {
    let even = |v: f64| ((v * scale).round() as i64 / 2 * 2).max(2);
    ((r.x * scale).round() as i64, (r.y * scale).round() as i64, even(r.w), even(r.h))
}

/// The X display to grab, e.g. ":0".
fn display() -> String { env::var("DISPLAY").ok().filter(|d| !d.is_empty()).unwrap_or(":0".into()) }

/// grim and wf-recorder take "x,y wxh" in logical pixels.
fn geometry(r: Rect) -> String {
    format!("{},{} {}x{}", r.x.round(), r.y.round(), r.w.round(), r.h.round())
}

/// Take a screenshot into `file` (left missing when it was cancelled or failed). `screen` is the
/// region (the monitor under the mouse, or a region picked in the overlay); `scale` is the device
/// pixels per point there.
pub fn screenshot(kind: &Shot, screen: Option<Rect>, scale: f64, file: &Path) {
    if let Shot::Delayed(s) = kind { thread::sleep(std::time::Duration::from_secs(u64::from(*s))) }
    let region = matches!(kind, Shot::Interactive | Shot::Text | Shot::Ask);
    if !wayland() {
        let mut cmd = Command::new(ffmpeg_bin());
        cmd.args(["-hide_banner", "-v", "error", "-y", "-f", "x11grab", "-draw_mouse", "0"]);
        let input = match screen {
            Some(r) => {
                let (x, y, w, h) = pixels(r, scale);
                cmd.args(["-video_size", &format!("{w}x{h}")]);
                format!("{}+{x},{y}", display())
            }
            None => display(),
        };
        ok(cmd.args(["-i", &input, "-frames:v", "1"]).arg(file));
        return;
    }
    if through_portal() {
        if let Err(e) = portal_screenshot(screen, scale, file) {
            eprintln!("caprec: screenshot: {e}");
            // A missing picture says nothing by itself for these two.
            if matches!(kind, Shot::Text | Shot::Ask) && e != "cancelled" { crate::capture::notify(&format!("Screenshot failed: {e}")) }
        }
        return;
    }
    let geo = if region {
        match output(&mut Command::new("slurp")) { Some(g) if !g.trim().is_empty() => Some(g.trim().to_string()), _ => return }
    } else {
        screen.map(geometry)
    };
    let mut cmd = Command::new("grim");
    if let Some(g) = geo { cmd.args(["-g", &g]); }
    ok(cmd.arg(file));
}

/// One picture out of the portal's video, cut to `rect`. The portal has a Screenshot call too, but
/// GNOME only lets the app in front ask for that, and Caprec is behind the app being captured.
fn portal_screenshot(rect: Option<Rect>, scale: f64, file: &Path) -> Result<(), String> {
    let rect = rect.ok_or("no monitor found")?;
    let asked = std::time::Instant::now();
    let (mut cast, crop) = share_screen(rect, scale, false)?;
    // The desktop's window was up: let it leave the screen.
    if asked.elapsed() > Duration::from_secs(1) { thread::sleep(Duration::from_millis(500)) }
    let remote = cast.remote.take().ok_or("no video")?;
    let mut child = Command::new("gst-launch-1.0")
        .args(["-q", "pipewiresrc", "fd=0", &format!("path={}", cast.node), "num-buffers=1", "always-copy=true", "!"]).args(crop)
        .args(["!", "videoconvert", "!", "pngenc", "!", "filesink"]).arg(format!("location={}", file.display()))
        .stdin(Stdio::from(remote)).stdout(Stdio::null()).stderr(Stdio::inherit()).spawn().map_err(|e| e.to_string())?;
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    let done = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if std::time::Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
            _ => { let _ = child.kill(); let _ = child.wait(); break false }
        }
    };
    if done && file.metadata().is_ok_and(|m| m.len() > 0) { return Ok(()) }
    let _ = fs::remove_file(file);
    Err("no picture came from the desktop".into())
}

/// Share the monitor that holds `rect`, and the GStreamer steps that cut its video to `rect`.
fn share_screen(rect: Rect, scale: f64, pointer: bool) -> Result<(crate::portal::Cast, Vec<String>), String> {
    if !has("gst-launch-1.0") { return Err("install gstreamer1.0-tools, -pipewire, -plugins-good, -plugins-ugly and -libav".into()) }
    let monitor = monitor_corner(rect);
    let cast = crate::portal::start_cast(monitor, pointer)?;
    let Some(steps) = crop_steps(rect, cast.position, cast.size, scale) else {
        crate::portal::forget_screen(monitor);
        return Err("the screen you shared is not the one with that area: try again and pick that screen".into());
    };
    Ok((cast, steps))
}

/// The corner of the monitor under the middle of `r`, in points.
fn monitor_corner(r: Rect) -> (i32, i32) {
    let (x, y) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    APP.get().and_then(|a| a.available_monitors().ok()).unwrap_or_default().iter().find_map(|m| {
        let (p, z) = (m.position().to_logical::<f64>(m.scale_factor()), m.size().to_logical::<f64>(m.scale_factor()));
        (x >= p.x && y >= p.y && x < p.x + z.width && y < p.y + z.height).then(|| (p.x.round() as i32, p.y.round() as i32))
    }).unwrap_or((0, 0))
}

/// Linux has no in-process ScreenCaptureKit still; Live uses the existing capture tools.
pub fn live_jpeg(_screen: Rect, _max_px: u32, _quality: f64, _hidden: &[i32]) -> Option<Vec<u8>> { None }

/// How far two pictures differ around a place, in grey levels from 0 to 255. Places and sizes are fractions.
pub fn patch_difference(a: &[u8], b: &[u8], center: (f64, f64), half: (f64, f64)) -> Option<f64> {
    use gtk::gdk_pixbuf::{PixbufLoader, prelude::*};
    const SIDE: i32 = 64;
    let grey = |bytes: &[u8]| -> Option<Vec<f64>> {
        let loader = PixbufLoader::new();
        let written = loader.write(bytes);
        loader.close().ok()?;
        written.ok()?;
        let picture = loader.pixbuf()?;
        let (w, h) = (f64::from(picture.width()), f64::from(picture.height()));
        let (left, top) = (((center.0 - half.0) * w).max(0.0) as i32, ((center.1 - half.1) * h).max(0.0) as i32);
        let (right, bottom) = (((center.0 + half.0) * w).min(w) as i32, ((center.1 + half.1) * h).min(h) as i32);
        if right <= left || bottom <= top { return None }
        let patch = picture.new_subpixbuf(left, top, right - left, bottom - top).scale_simple(SIDE, SIDE, gtk::gdk_pixbuf::InterpType::Bilinear)?;
        let (row, step, data) = (patch.rowstride() as usize, patch.n_channels() as usize, patch.read_pixel_bytes());
        Some((0..SIDE as usize).flat_map(|y| (0..SIDE as usize).map(move |x| y * row + x * step)).map(|i| data[i..i + 3].iter().map(|v| f64::from(*v)).sum::<f64>() / 3.0).collect())
    };
    let (a, b) = (grey(a)?, grey(b)?);
    Some(a.iter().zip(&b).map(|(a, b)| (a - b).abs()).sum::<f64>() / a.len() as f64)
}

/// Scale an already-captured private assistant image to at most 2,000 px on its longest side and
/// JPEG-encode it through Caprec's existing ffmpeg path. Small images are not enlarged.
pub fn assistant_jpeg(raw: &Path, scaled: &Path) -> Result<(), String> {
    let src = raw.display().to_string();
    let dst = scaled.display().to_string();
    crate::capture::ffmpeg(&[
        "-i", &src, "-frames:v", "1",
        "-vf", "scale='min(2000,iw)':'min(2000,ih)':force_original_aspect_ratio=decrease",
        "-q:v", "3", &dst,
    ])?;
    if scaled.metadata().is_ok_and(|m| m.is_file() && m.len() > 0) {
        Ok(())
    } else {
        Err("could not prepare the assistant image".into())
    }
}

/// Every way of capturing here takes exactly the requested rectangle; the portal's video holds one
/// monitor only, and an area outside it is refused.
pub fn assistant_capture_honors_rect() -> bool { true }

/// Start recording `rect` into `file`. `mic`: None = no microphone, Some(None) = the default input,
/// Some(Some(name)) = that PulseAudio/PipeWire source. SIGINT makes the recorder finish its file.
/// ffmpeg cannot draw clicks; on X11 the recording's halo window shows them instead (see
/// `clicks_in_halo`), so `_clicks` is unused here.
pub fn recorder(rect: Rect, mic: Option<Option<&str>>, system_audio: bool, _clicks: bool, scale: f64, file: &Path) -> std::io::Result<Child> {
    let mic_source = mic.map(|m| m.unwrap_or("default").to_string());
    if through_portal() { return portal_recorder(rect, mic, system_audio, scale, file) }
    if wayland() {
        if !has("wf-recorder") {
            return Err(std::io::Error::other("recording on Wayland on this desktop needs wf-recorder"));
        }
        // wf-recorder takes one audio input: the microphone, else the system sound.
        let mut cmd = Command::new("wf-recorder");
        cmd.args(["-g", &geometry(rect)]);
        if let Some(src) = mic_source.or_else(|| system_audio.then(|| "@DEFAULT_MONITOR@".to_string())) {
            cmd.arg(format!("--audio={src}"));
        }
        return cmd.arg("-f").arg(file).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    }
    let (x, y, w, h) = pixels(rect, scale);
    let mut cmd = Command::new(ffmpeg_bin());
    cmd.args(["-hide_banner", "-v", "error", "-nostdin", "-y",
              "-thread_queue_size", "512", "-f", "x11grab", "-draw_mouse", "1", "-framerate", "30",
              "-video_size", &format!("{w}x{h}"), "-i", &format!("{}+{x},{y}", display())]);
    let mut tracks = vec![];
    for src in [mic_source, system_audio.then(|| "@DEFAULT_MONITOR@".to_string())].into_iter().flatten() {
        cmd.args(["-thread_queue_size", "512", "-f", "pulse", "-i", &src]);
        tracks.push(tracks.len() + 1);
    }
    cmd.args(["-map", "0:v"]);
    for t in &tracks { cmd.args(["-map", &format!("{t}:a")]); }
    // Fast enough to keep up while recording; the save step can re-encode smaller.
    cmd.args(["-c:v", "libx264", "-preset", "ultrafast", "-crf", "18", "-pix_fmt", "yuv420p"]);
    if !tracks.is_empty() { cmd.args(["-c:a", "aac", "-b:a", "160k"]); }
    cmd.arg(file).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()
}

/// Record the portal's video of a monitor, cut to `rect`, with GStreamer (`gst-launch-1.0 -e` finishes
/// the file on SIGINT). The portal's PipeWire connection is handed over as standard input. The
/// microphone and the system sound are separate tracks, as with ffmpeg on X11.
fn portal_recorder(rect: Rect, mic: Option<Option<&str>>, system_audio: bool, scale: f64, file: &Path) -> std::io::Result<Child> {
    let fail = std::io::Error::other::<String>;
    let (mut cast, crop) = share_screen(rect, scale, true).map_err(fail)?;
    let remote = cast.remote.take().ok_or_else(|| fail("no video".into()))?;
    let mut cmd = Command::new("gst-launch-1.0");
    // keepalive-time repeats the last picture while nothing moves on screen, so time keeps running.
    cmd.args(["-q", "-e", "pipewiresrc", "fd=0", &format!("path={}", cast.node), "do-timestamp=true", "keepalive-time=33", "always-copy=true",
        "!", "queue", "!", "videorate", "!", "video/x-raw,framerate=30/1",
        "!"]).args(crop).args(["!", "videoconvert", "!", "video/x-raw,format=I420",
        "!", "x264enc", "speed-preset=ultrafast", "pass=qual", "quantizer=18", "key-int-max=60", "!", "queue", "!", "mux."]);
    let default_mic = String::new(); // no device property: PulseAudio's default input
    let sources = [mic.map(|m| m.map_or(default_mic, str::to_string)), system_audio.then(|| "@DEFAULT_MONITOR@".to_string())];
    for device in sources.into_iter().flatten() {
        cmd.args(["pulsesrc", "do-timestamp=true"]);
        if !device.is_empty() { cmd.arg(format!("device={device}")); }
        cmd.args(["!", "queue", "!", "audioconvert", "!", "audioresample", "!", "avenc_aac", "bitrate=160000", "!", "aacparse", "!", "queue", "!", "mux."]);
    }
    cmd.args(["matroskamux", "name=mux", "!", "filesink"]).arg(format!("location={}", file.display()));
    let child = cmd.stdin(Stdio::from(remote)).stdout(Stdio::null()).stderr(Stdio::inherit()).spawn()?;
    crate::portal::hold_for_recording(cast);
    Ok(child)
}

/// The video is first scaled to the size `crop_edges` counts in. That changes nothing at 100% or 200%;
/// at 125% the desktop's video has fewer pixels than GTK, which only knows whole scales, says.
fn crop_steps(r: Rect, position: (i32, i32), size: (i32, i32), scale: f64) -> Option<Vec<String>> {
    let [left, top, right, bottom] = crop_edges(r, position, size, scale)?;
    let whole = |v: i32| (f64::from(v) * scale).round() as i64;
    let caps = format!("video/x-raw,width={},height={},pixel-aspect-ratio=1/1", whole(size.0), whole(size.1));
    Some(["videoscale", "!", &caps, "!", "videocrop", &format!("left={left}"), &format!("top={top}"),
        &format!("right={right}"), &format!("bottom={bottom}")].map(String::from).to_vec())
}

/// Pixels to cut from each side (left, top, right, bottom) of a monitor's video to leave `r`; None
/// when `r` is not on that monitor.
fn crop_edges(r: Rect, position: (i32, i32), size: (i32, i32), scale: f64) -> Option<[i64; 4]> {
    let (x, y, w, h) = pixels(Rect { x: r.x - f64::from(position.0), y: r.y - f64::from(position.1), ..r }, scale);
    let whole = |v: i32| (f64::from(v) * scale).round() as i64;
    let edges = [x, y, whole(size.0) - x - w, whole(size.1) - y - h];
    edges.iter().all(|e| *e >= 0).then_some(edges)
}

/// True when clicks can be shown by Caprec's halo window during a recording: on X11, where any app
/// may read the pointer's buttons. Wayland keeps them from other apps.
pub fn clicks_in_halo() -> bool { !wayland() }

/// Whether a mouse button is held down anywhere on the screen (X11). Asks GTK on the main thread;
/// false when it cannot tell.
pub fn mouse_down() -> bool {
    fn query() -> bool {
        use gtk::gdk::{self, prelude::*};
        let Some(display) = gdk::Display::default() else { return false };
        let (Some(pointer), Some(root)) = (display.default_seat().and_then(|s| s.pointer()), display.default_screen().root_window())
            else { return false };
        let (_, _, _, mask) = root.device_position(&pointer);
        mask.intersects(gdk::ModifierType::BUTTON1_MASK | gdk::ModifierType::BUTTON2_MASK | gdk::ModifierType::BUTTON3_MASK)
    }
    if gtk::is_initialized_main_thread() { return query() }
    let Some(app) = APP.get() else { return false };
    let (tx, rx) = mpsc::channel();
    app.run_on_main_thread(move || { let _ = tx.send(query()); }).is_ok()
        && rx.recv_timeout(Duration::from_millis(250)).unwrap_or(false)
}

/// H.264 with x264 at a constant quality.
pub fn h264(quality: &str) -> Vec<String> {
    let crf = match quality { "medium" => "24", "small" => "28", _ => "20" };
    ["-c:v", "libx264", "-preset", "veryfast", "-crf", crf, "-pix_fmt", "yuv420p"].map(String::from).to_vec()
}

// ---------- microphones ----------

/// Audio inputs from PulseAudio or PipeWire, without the monitors of outputs.
pub fn mics() -> Vec<Mic> {
    if let Some(json) = output(Command::new("pactl").args(["-f", "json", "list", "sources"])) {
        let found = parse_sources_json(&json);
        if !found.is_empty() { return found }
    }
    output(Command::new("pactl").args(["list", "short", "sources"])).map(|t| parse_sources_short(&t)).unwrap_or_default()
}

fn is_monitor(name: &str) -> bool { name.ends_with(".monitor") }

fn parse_sources_json(json: &str) -> Vec<Mic> {
    let Ok(serde_json::Value::Array(list)) = serde_json::from_str(json) else { return vec![] };
    list.iter().filter_map(|s| {
        let name = s["name"].as_str()?;
        let monitor_of = s["monitor_of_sink"].as_str().filter(|m| *m != "n/a");
        (!is_monitor(name) && monitor_of.is_none()).then(|| (name, s["description"].as_str().unwrap_or(name)))
    }).enumerate().map(|(i, (name, desc))| Mic { index: i, name: desc.into(), uid: name.into() }).collect()
}

fn parse_sources_short(text: &str) -> Vec<Mic> {
    text.lines().filter_map(|l| l.split('\t').nth(1)).filter(|n| !is_monitor(n))
        .enumerate().map(|(i, n)| Mic { index: i, name: n.into(), uid: n.into() }).collect()
}

/// ffmpeg input arguments for a microphone (None = the default input).
pub fn mic_input(mic: Option<&Mic>) -> Vec<String> {
    let src = mic.map(|m| m.uid.clone()).unwrap_or("default".into());
    vec!["-f".into(), "pulse".into(), "-i".into(), src]
}

// ---------- read aloud ----------

/// The selected text: on Linux, selecting text already puts it in the primary selection.
pub fn selected_text() -> Result<String, String> {
    let text = if wayland() && has("wl-paste") {
        output(Command::new("wl-paste").args(["--primary", "--no-newline"]))
    } else if has("xclip") {
        output(Command::new("xclip").args(["-o", "-selection", "primary"]))
    } else if has("xsel") {
        output(Command::new("xsel").args(["--primary", "--output"]))
    } else {
        return Err("install wl-clipboard (Wayland) or xclip (X11) so Caprec can read the selection".into());
    };
    let text = text.unwrap_or_default().trim().to_string();
    if text.is_empty() { Err("select some text first".into()) } else { Ok(text) }
}

/// Play an audio file; killing the child stops it.
pub fn player(file: &Path) -> std::io::Result<Child> {
    let mut cmd = if has("ffplay") {
        let mut c = Command::new("ffplay");
        c.args(["-nodisp", "-autoexit", "-loglevel", "quiet"]);
        c
    } else if has("mpv") {
        let mut c = Command::new("mpv");
        c.args(["--no-video", "--really-quiet"]);
        c
    } else {
        return Err(std::io::Error::other("install ffplay (part of ffmpeg) or mpv"));
    };
    cmd.arg(file).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()
}

// ---------- system ----------

fn autostart_file() -> PathBuf {
    env::var_os("XDG_CONFIG_HOME").filter(|d| !d.is_empty()).map(PathBuf::from)
        .unwrap_or_else(|| crate::settings::home().join(".config")).join("autostart/caprec.desktop")
}

/// The program to start Caprec with. An AppImage runs from a temporary mount: the .AppImage file itself.
pub fn program() -> std::io::Result<PathBuf> {
    env::var_os("APPIMAGE").map(PathBuf::from).map(Ok).unwrap_or_else(env::current_exe)
}

/// Quote a path for a .desktop file's Exec line.
pub fn desktop_quote(s: &str) -> String {
    let mut q = String::from("\"");
    for c in s.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') { q.push('\\') }
        q.push(c);
    }
    q.push('"');
    q
}

/// Start Caprec at login with an XDG autostart entry. A development binary (in target/) is left alone.
pub fn set_login_item(on: bool) -> Result<(), String> {
    let f = autostart_file();
    if !on {
        if f.exists() { fs::remove_file(&f).map_err(|e| e.to_string())? }
        return Ok(());
    }
    let exe = program().map_err(|e| e.to_string())?;
    if exe.components().any(|c| c.as_os_str() == "target") { return Ok(()) }
    let entry = format!("[Desktop Entry]\nType=Application\nName=Caprec\nComment=Screenshots and screen recording\nExec={}\nIcon=caprec\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
        desktop_quote(&exe.display().to_string()));
    if let Some(dir) = f.parent() { fs::create_dir_all(dir).map_err(|e| e.to_string())? }
    fs::write(&f, entry).map_err(|e| e.to_string())
}

/// Move a file to the Trash (the file manager can restore it).
pub fn trash(p: &Path) -> Result<(), String> {
    if has("gio") && ok(Command::new("gio").arg("trash").arg(p)) { return Ok(()) }
    trash_by_hand(p).map_err(|e| format!("could not move {} to the Trash: {e}", p.display()))
}

/// The freedesktop.org Trash: the file goes to Trash/files, a note of where it came from to Trash/info.
fn trash_by_hand(p: &Path) -> std::io::Result<()> {
    let trash = env::var_os("XDG_DATA_HOME").filter(|d| !d.is_empty()).map(PathBuf::from)
        .unwrap_or_else(|| crate::settings::home().join(".local/share")).join("Trash");
    let (files, info) = (trash.join("files"), trash.join("info"));
    fs::create_dir_all(&files)?;
    fs::create_dir_all(&info)?;
    let name = p.file_name().ok_or_else(|| std::io::Error::other("no file name"))?.to_string_lossy().to_string();
    let mut pick = name.clone();
    let mut n = 1;
    while files.join(&pick).exists() || info.join(format!("{pick}.trashinfo")).exists() {
        n += 1;
        pick = format!("{n}_{name}");
    }
    let when = Command::new("date").arg("+%Y-%m-%dT%H:%M:%S").output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    let full = p.canonicalize()?;
    fs::write(info.join(format!("{pick}.trashinfo")),
        format!("[Trash Info]\nPath={}\nDeletionDate={when}\n", crate::ui::enc(&full.display().to_string())))?;
    let dest = files.join(&pick);
    // A file on another disk cannot be renamed into the Trash: copy it, then remove it.
    fs::rename(&full, &dest).or_else(|_| fs::copy(&full, &dest).and_then(|_| fs::remove_file(&full)))
}

// ---------- text recognition ----------

/// A private detail found in an image: what it is, its text, and where it is, as fractions of the
/// image size measured from the top left.
#[derive(serde::Serialize, Debug, Clone, PartialEq)]
pub struct Found { pub kind: &'static str, pub text: String, pub x: f64, pub y: f64, pub w: f64, pub h: f64 }

/// The text in an image, one line per line of text, read on this computer by tesseract (nothing
/// is uploaded). Empty when the image has no text.
pub fn read_text(p: &Path) -> Result<String, String> {
    Ok(recognize(p)?.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n"))
}

/// Email addresses, keys, card and phone numbers in an image, with their places.
pub fn find_private(p: &Path) -> Result<Vec<Found>, String> {
    let page = recognize(p)?;
    let mut found = vec![];
    for line in &page.lines {
        for (r, kind) in crate::private::find(&line.text) {
            let boxes: Vec<&Word> = line.words.iter().filter(|w| w.start < r.end && w.end > r.start).collect();
            if boxes.is_empty() || page.w <= 0.0 || page.h <= 0.0 { continue }
            let left = boxes.iter().map(|w| w.left).fold(f64::MAX, f64::min);
            let top = boxes.iter().map(|w| w.top).fold(f64::MAX, f64::min);
            let right = boxes.iter().map(|w| w.left + w.width).fold(0.0, f64::max);
            let bottom = boxes.iter().map(|w| w.top + w.height).fold(0.0, f64::max);
            found.push(Found { kind, text: line.text[r].to_string(),
                x: left / page.w, y: top / page.h, w: (right - left) / page.w, h: (bottom - top) / page.h });
        }
    }
    Ok(found)
}

/// A word and where it is: its bytes in the line's text, and its box in pixels.
struct Word { start: usize, end: usize, left: f64, top: f64, width: f64, height: f64 }
struct Line { text: String, words: Vec<Word> }
struct Page { w: f64, h: f64, lines: Vec<Line> }

fn recognize(p: &Path) -> Result<Page, String> {
    if !p.exists() { return Err(format!("could not read the text in {}: no such file", p.display())) }
    if !has("tesseract") { return Err("Reading text needs tesseract: install the tesseract-ocr package".into()) }
    let out = Command::new("tesseract").arg(p).args(["-", "tsv"]).stdin(Stdio::null()).output()
        .map_err(|e| format!("tesseract: {e}"))?;
    if !out.status.success() { return Err(format!("could not read the text in {}", p.display())) }
    Ok(parse_tsv(&String::from_utf8_lossy(&out.stdout)))
}

/// tesseract's TSV: one row per page, block, paragraph, line and word (level 1–5), in reading order.
fn parse_tsv(tsv: &str) -> Page {
    let mut page = Page { w: 0.0, h: 0.0, lines: vec![] };
    let mut key = None;
    for row in tsv.lines().skip(1) {
        let c: Vec<&str> = row.split('\t').collect();
        if c.len() < 12 { continue }
        let num = |i: usize| c[i].trim().parse::<f64>().unwrap_or(0.0);
        match c[0] {
            "1" => { page.w = num(8); page.h = num(9); }
            "5" => {
                let text = c[11].trim();
                if text.is_empty() { continue }
                let this = (c[1], c[2], c[3], c[4]);
                if key != Some(this) {
                    page.lines.push(Line { text: String::new(), words: vec![] });
                    key = Some(this);
                }
                let line = page.lines.last_mut().expect("pushed above");
                if !line.text.is_empty() { line.text.push(' ') }
                let start = line.text.len();
                line.text.push_str(text);
                line.words.push(Word { start, end: line.text.len(), left: num(6), top: num(7), width: num(8), height: num(9) });
            }
            _ => {}
        }
    }
    page
}

/// macOS reads a small image at launch to load its text model; tesseract needs no warm-up.
pub fn warm_up_text() {}

// ---------- paste ----------

/// Typing Ctrl+V into other apps needs xdotool (X11) or wtype (Wayland). `_ask` is for macOS's
/// Accessibility prompt.
pub fn can_paste(_ask: bool) -> bool { if through_portal() { true } else if wayland() { has("wtype") } else { has("xdotool") } }

/// Press Ctrl+V in the focused app.
pub fn press_paste() {
    if through_portal() {
        if let Err(e) = crate::portal::paste() { crate::capture::notify(&format!("Copied: press Ctrl+V. Caprec could not paste it ({e})")) }
        return;
    }
    if wayland() {
        ok(Command::new("wtype").args(["-M", "ctrl", "v", "-m", "ctrl"]));
    } else {
        ok(Command::new("xdotool").args(["key", "--clearmodifiers", "ctrl+v"]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixel_rects_are_even_and_scaled() {
        assert_eq!(pixels(Rect { x: 10.0, y: 20.0, w: 101.0, h: 51.0 }, 1.0), (10, 20, 100, 50));
        assert_eq!(pixels(Rect { x: 10.0, y: 20.0, w: 100.0, h: 50.0 }, 2.0), (20, 40, 200, 100));
        assert_eq!(geometry(Rect { x: 10.4, y: 0.6, w: 99.5, h: 50.0 }), "10,1 100x50");
    }

    #[test]
    fn a_region_is_cut_out_of_its_monitor() {
        let r = Rect { x: 1930.0, y: 20.0, w: 100.0, h: 50.0 };
        assert_eq!(crop_edges(r, (1920, 0), (1920, 1080), 1.0), Some([10, 20, 1810, 1010]));
        assert_eq!(crop_edges(r, (1920, 0), (1920, 1080), 2.0), Some([20, 40, 3620, 2020]));
        assert_eq!(crop_edges(r, (0, 0), (1920, 1080), 1.0), None, "another monitor");
        // 125%: the video is 1920x1080, the monitor 1536x864 points, and GTK says scale 2.
        let steps = crop_steps(Rect { x: 10.0, y: 20.0, w: 200.0, h: 100.0 }, (0, 0), (1536, 864), 2.0).unwrap().join(" ");
        assert_eq!(steps, "videoscale ! video/x-raw,width=3072,height=1728,pixel-aspect-ratio=1/1 ! videocrop left=20 top=40 right=2652 bottom=1488");
    }

    #[test]
    fn lists_microphones_without_monitors() {
        let json = r#"[{"index":0,"name":"alsa_output.pci.analog-stereo.monitor","description":"Monitor of Speakers","monitor_of_sink":"alsa_output.pci.analog-stereo"},
            {"index":1,"name":"alsa_input.usb-Logitech_USB_Headset-00.mono-fallback","description":"Logitech USB Headset Mono","monitor_of_sink":"n/a"}]"#;
        assert_eq!(parse_sources_json(json), vec![Mic { index: 0, name: "Logitech USB Headset Mono".into(), uid: "alsa_input.usb-Logitech_USB_Headset-00.mono-fallback".into() }]);
        let short = "52\talsa_output.pci.analog-stereo.monitor\tPipeWire\ts32le 2ch 48000Hz\tSUSPENDED\n\
                     53\talsa_input.pci.analog-stereo\tPipeWire\ts32le 2ch 48000Hz\tSUSPENDED\n";
        assert_eq!(parse_sources_short(short), vec![Mic { index: 0, name: "alsa_input.pci.analog-stereo".into(), uid: "alsa_input.pci.analog-stereo".into() }]);
        assert!(parse_sources_json("not json").is_empty());
        assert_eq!(mic_input(None), ["-f", "pulse", "-i", "default"]);
    }

    #[test]
    fn desktop_entry_quoting() {
        assert_eq!(desktop_quote("/opt/My Apps/caprec"), r#""/opt/My Apps/caprec""#);
        assert_eq!(desktop_quote(r#"/a"$b"#), r#""/a\"\$b""#);
    }

    #[test]
    fn reads_tesseract_tsv() {
        let tsv = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n\
            1\t1\t0\t0\t0\t0\t0\t0\t420\t90\t-1\t\n\
            4\t1\t1\t1\t1\t0\t10\t10\t200\t20\t-1\t\n\
            5\t1\t1\t1\t1\t1\t10\t10\t80\t20\t95\tInvoice\n\
            5\t1\t1\t1\t1\t2\t95\t10\t50\t20\t95\t2041\n\
            5\t1\t1\t1\t2\t1\t10\t50\t200\t20\t95\thello@example.com\n";
        let page = parse_tsv(tsv);
        assert_eq!((page.w, page.h), (420.0, 90.0));
        let texts: Vec<&str> = page.lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["Invoice 2041", "hello@example.com"]);
        assert_eq!((page.lines[0].words[1].start, page.lines[0].words[1].end), (8, 12));
    }

    #[test]
    fn trash_moves_the_file() {
        let f = std::env::temp_dir().join(format!("caprec-trash-test-{}.txt", std::process::id()));
        std::fs::write(&f, b"x").unwrap();
        trash(&f).unwrap();
        assert!(!f.exists());
    }

    /// Read the X11 clipboard with xclip while this thread's GTK answers for Caprec.
    fn read_clipboard(target: &str) -> Vec<u8> {
        let mut child = Command::new("xclip").args(["-selection", "clipboard", "-o", "-t", target])
            .stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("xclip");
        let mut out = child.stdout.take().unwrap();
        let reader = thread::spawn(move || { let mut v = Vec::new(); std::io::Read::read_to_end(&mut out, &mut v).map(|_| v) });
        let t = std::time::Instant::now();
        while child.try_wait().unwrap().is_none() {
            while gtk::events_pending() { gtk::main_iteration(); }
            assert!(t.elapsed() < Duration::from_secs(10), "xclip never got the clipboard");
            thread::sleep(Duration::from_millis(10));
        }
        reader.join().unwrap().unwrap()
    }

    /// Live, on an X11 display: Caprec's own clipboard serves text and images, with no helper
    /// program holding them, and copy_text says when it worked.
    #[test]
    #[ignore]
    fn live_x11_clipboard() {
        gtk::init().expect("an X11 display");
        // GTK runs on one thread per process, so the pointer check for click highlights is here
        // too: the buttons can be read, and none is down on an idle display.
        assert!(clicks_in_halo(), "X11 lets caprec show clicks");
        assert!(!mouse_down());
        assert!(gtk_clip(|c| { c.set_text("caprec owns this"); true }));
        assert_eq!(read_clipboard("UTF8_STRING"), b"caprec owns this");
        assert!(copy_text("https://example.com/caprec/a.png"));
        assert_eq!(read_clipboard("UTF8_STRING"), b"https://example.com/caprec/a.png");
        let png = env::temp_dir().join(format!("caprec-clip-test-{}.png", std::process::id()));
        let px = gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 4, 3).unwrap();
        px.fill(0xff0000ff);
        px.savev(&png, "png", &[]).unwrap();
        assert!(copy_to_clipboard(&png));
        assert!(read_clipboard("image/png").starts_with(b"\x89PNG"));
        let _ = fs::remove_file(png);
    }

    /// Live, on GNOME or KDE with Wayland: `cargo test -- --ignored live_portal`. The desktop asks
    /// which screen to share the first time: allow it.
    #[test]
    #[ignore]
    fn live_portal_screenshot_and_recording() {
        assert!(through_portal(), "run on GNOME or KDE with Wayland");
        // Ask as Caprec itself: the terminal running the tests may already be allowed.
        crate::portal::introduce("ai.daho.caprec").unwrap();
        let dir = env::temp_dir().join(format!("caprec-portal-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let r = Rect { x: 10.0, y: 10.0, w: 321.0, h: 201.0 };
        let probe = |f: &Path| String::from_utf8_lossy(&Command::new(ffmpeg_bin()).arg("-i").arg(f).output().unwrap().stderr).into_owned();
        let shot = dir.join("shot.png");
        screenshot(&Shot::FullScreen, Some(r), 1.0, &shot);
        assert!(probe(&shot).contains("320x200"), "{}", probe(&shot));
        let seg = dir.join(format!("seg000.{SEGMENT_EXT}"));
        let mut child = recorder(r, Some(None), true, false, 1.0, &seg).unwrap();
        thread::sleep(Duration::from_secs(4));
        assert!(child.try_wait().unwrap().is_none(), "recorder still running");
        ok(Command::new("kill").args(["-INT", &child.id().to_string()]));
        let _ = child.wait();
        crate::portal::end_recording();
        let info = probe(&seg);
        assert!(info.contains("Video: h264") && info.contains("320x200"), "{info}");
        assert_eq!(info.matches("Audio: aac").count(), 2, "{info}");
        assert!(info.contains("Duration: 00:00:03") || info.contains("Duration: 00:00:04"), "{info}");
        fs::remove_dir_all(dir).unwrap();
    }

    /// Live, on an X11 display (CI uses Xvfb): `cargo test -- --ignored live_x11`
    #[test]
    #[ignore]
    fn live_x11_screenshot_and_recording() {
        assert!(!wayland(), "run on X11");
        let dir = std::env::temp_dir().join(format!("caprec-x11-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let r = Rect { x: 10.0, y: 10.0, w: 321.0, h: 201.0 };
        let shot = dir.join("shot.png");
        screenshot(&Shot::FullScreen, Some(r), 1.0, &shot);
        assert!(shot.metadata().unwrap().len() > 0, "screenshot written");
        let seg = dir.join(format!("seg000.{SEGMENT_EXT}"));
        let mut child = recorder(r, None, false, false, 1.0, &seg).unwrap();
        thread::sleep(std::time::Duration::from_secs(2));
        assert!(child.try_wait().unwrap().is_none(), "recorder still running");
        ok(Command::new("kill").args(["-INT", &child.id().to_string()]));
        let _ = child.wait(); // ffmpeg exits with 255 after a signal, but finishes the file first
        let probe = Command::new(ffmpeg_bin()).arg("-i").arg(&seg).output().unwrap();
        let info = String::from_utf8_lossy(&probe.stderr);
        assert!(info.contains("Video: h264") && info.contains("320x200"), "{info}");
        fs::remove_dir_all(dir).unwrap();
    }

    // Needs tesseract (CI installs tesseract-ocr).
    #[test]
    fn reads_text_in_an_image() {
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/testdata/text.png");
        assert_eq!(read_text(&p).unwrap(), "Invoice 2041 is due\nhello@example.com");
        assert!(read_text(Path::new("/nonexistent.png")).is_err());
    }

    #[test]
    fn finds_private_details_and_where_they_are() {
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/testdata/text.png");
        let f = find_private(&p).unwrap();
        assert_eq!(f.len(), 1);
        assert_eq!((f[0].kind, f[0].text.as_str()), ("email", "hello@example.com"));
        assert!(f[0].x < 0.1 && f[0].y > 0.5 && f[0].y + f[0].h <= 1.0, "{:?}", f[0]);
        assert!(f[0].w > 0.3 && f[0].w < 0.6, "{:?}", f[0]);
    }
}
