//! Screenshots and recordings. The platform module (`mac.rs`, `linux.rs`) captures; ffmpeg joins,
//! cleans and converts.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::process::{Child, Command};
use std::time::{Duration, Instant};
use std::{fs, thread};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::{settings::Settings, sys, ui, AppState};

pub use crate::sys::{copy_text, copy_to_clipboard};

/// What to say when the clipboard would not take something.
#[cfg(target_os = "linux")]
pub const COPY_FAILED: &str = "Could not copy to the clipboard: install wl-clipboard (Wayland) or xclip (X11)";
#[cfg(not(target_os = "linux"))]
pub const COPY_FAILED: &str = "Could not copy to the clipboard";

// ---------- small helpers ----------

/// Local date and time for file names, `2026-11-26_23.22.48`. Never empty: if `date` cannot run,
/// the seconds since 1970 are used, so a name is never just `_shot.png`.
pub fn stamp() -> String {
    let local = Command::new("date").arg("+%Y-%m-%d_%H.%M.%S").output().ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty());
    local.unwrap_or_else(|| {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0).to_string()
    })
}

/// `path`, or `name-2.ext`, `name-3.ext`, … when it is taken: two captures in the same second
/// (stamps have one-second precision) must not overwrite each other.
pub fn unique(path: PathBuf) -> PathBuf {
    if fs::symlink_metadata(&path).is_err() { return path }
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (2..).map(|n| path.with_file_name(format!("{stem}-{n}{ext}")))
        .find(|p| fs::symlink_metadata(p).is_err()).unwrap_or(path)
}

pub fn notify(msg: &str) {
    eprintln!("caprec: {msg}");
    sys::notify(msg);
}

/// Upload in the background, then copy the link. An image with private details opens in the editor
/// instead (see `needs_review`).
pub fn share_and_copy(app: &AppHandle, file: PathBuf) {
    let app = app.clone();
    thread::spawn(move || {
        if needs_review(&app, &file) { return notify("Private details found: check them in the editor before sharing") }
        notify("Uploading…");
        match crate::share::share(&file) {
            Ok(url) if copy_text(&url) => notify(&format!("Share link copied: {url}")),
            Ok(url) => notify(&format!("Share link ready, but it could not be copied: {url}")),
            Err(e) => notify(&format!("Share failed: {e}")),
        }
    });
}

/// Before an image gets a public link: if it shows email addresses, keys, card or phone numbers,
/// open it in the editor (which blurs them first when the setting is "blur") and return true, so
/// the caller does not upload it as it is. Copying and saving are never checked.
pub fn needs_review(app: &AppHandle, file: &Path) -> bool {
    let mode = app.state::<AppState>().settings().share_check;
    let image = file.extension().is_some_and(|e| ["png", "jpg", "jpeg"].contains(&e.to_string_lossy().to_lowercase().as_str()));
    if mode == "off" || !image || crate::share::link_for(file).is_some() { return false }
    let found = sys::find_private(file).map(|f| !f.is_empty()).unwrap_or(false);
    if found {
        let (app2, f) = (app.clone(), file.to_path_buf());
        let query = if mode == "blur" { "blur" } else { "ask" };
        let _ = app.run_on_main_thread(move || ui::open_editor_to_share(&app2, &f, query));
    }
    found
}

/// The ffmpeg shipped inside the app (Contents/MacOS/ffmpeg, next to Caprec); during
/// development, the one in target/ that tauri-build copies there, else any ffmpeg on PATH.
pub fn ffmpeg_bin() -> PathBuf {
    std::env::current_exe().ok().and_then(|e| Some(e.parent()?.join("ffmpeg")))
        .filter(|p| p.exists()).unwrap_or_else(|| "ffmpeg".into())
}

#[cfg(target_os = "linux")]
const FFMPEG_HINT: &str = "install ffmpeg from your distribution";
#[cfg(not(target_os = "linux"))]
const FFMPEG_HINT: &str = "it is missing from the app: reinstall Caprec";

pub fn ffmpeg(args: &[&str]) -> Result<(), String> {
    let out = Command::new(ffmpeg_bin()).args(["-hide_banner", "-v", "error", "-y"]).args(args).output()
        .map_err(|e| format!("could not run ffmpeg ({e}); {FFMPEG_HINT}"))?;
    if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
}

/// Count audio tracks from ffmpeg's own stream listing (ffmpeg -i with no output exits 1).
pub(crate) fn audio_streams(p: &Path) -> usize {
    Command::new(ffmpeg_bin()).args(["-hide_banner", "-i"]).arg(p).output()
        .map(|o| count_audio(&String::from_utf8_lossy(&o.stderr))).unwrap_or(0)
}

fn count_audio(listing: &str) -> usize {
    listing.lines().filter(|l| l.trim_start().starts_with("Stream #") && l.contains(": Audio:")).count()
}

// ---------- microphones ----------

/// An audio input. `uid` is how it is saved in Settings (the AVFoundation uid on macOS, the
/// PulseAudio/PipeWire source name on Linux); `index` is only valid for the listing it came from.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Mic { pub index: usize, pub name: String, pub uid: String }

pub fn mics() -> Vec<Mic> { sys::mics() }

/// The microphone chosen in Settings if it is plugged in; None means the default input.
pub fn chosen_mic(s: &Settings) -> Option<Mic> {
    if s.mic_device.is_empty() { return None }
    let found = mics().into_iter().find(|m| m.uid == s.mic_device);
    // Warn once per missing device, not every time a recording, dictation or Live starts.
    static WARNED: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
    let mut warned = WARNED.lock().unwrap_or_else(|e| e.into_inner());
    if found.is_none() && *warned != s.mic_device {
        *warned = s.mic_device.clone();
        notify("Your chosen microphone is not connected: using the default input. Pick another in Settings → Recording.");
    } else if found.is_some() {
        warned.clear(); // plugged back in: warn again if it goes missing later
    }
    found
}

/// ffmpeg filter that boosts a quiet mic by `db` without clipping; None at 0 dB.
pub fn gain_filter(db: f64) -> Option<String> {
    (db > 0.0).then(|| format!("volume={:.1}dB,alimiter=limit=0.95:level=false", db.min(24.0)))
}

/// Filters for the saved audio: optional noise reduction, then the mic boost.
fn audio_filter(denoise: bool, gain_db: f64) -> Option<String> {
    let parts: Vec<String> = [denoise.then(|| "afftdn=nf=-25".to_string()), gain_filter(gain_db)].into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join(","))
}

/// Listen for `secs` and return the loudest level in dB (0 = full scale, about -60 = silence),
/// with the mic boost applied so it matches what gets recorded.
pub fn mic_peak(mic: Option<&Mic>, secs: u32, gain_db: f64) -> Result<f64, String> {
    let af = gain_filter(gain_db).map(|g| format!("{g},volumedetect")).unwrap_or("volumedetect".into());
    let out = Command::new(ffmpeg_bin())
        .arg("-hide_banner").args(sys::mic_input(mic))
        .args(["-t", &secs.to_string(), "-af", &af, "-f", "null", "-"])
        .output().map_err(|e| e.to_string())?;
    let err = String::from_utf8_lossy(&out.stderr);
    peak_db(&err).ok_or_else(|| format!("no sound came in: {}", err.lines().last().unwrap_or("").trim()))
}

fn peak_db(log: &str) -> Option<f64> {
    log.lines().find_map(|l| l.split_once("max_volume:")).and_then(|(_, v)| v.trim().trim_end_matches(" dB").parse().ok())
}

// ---------- geometry ----------

/// A rectangle in global screen points (logical pixels).
#[derive(Debug, Clone, Copy, PartialEq, serde::Deserialize, Serialize, Default)]
pub struct Rect { pub x: f64, pub y: f64, pub w: f64, pub h: f64 }

/// Device pixels per point on the monitor that holds the top-left of `r` (1 when unknown).
pub fn scale_at(app: &AppHandle, r: Rect) -> f64 {
    app.available_monitors().unwrap_or_default().iter().find(|m| {
        let s = m.scale_factor();
        let p = m.position().to_logical::<f64>(s);
        let z = m.size().to_logical::<f64>(s);
        r.x >= p.x && r.y >= p.y && r.x < p.x + z.width && r.y < p.y + z.height
    }).map(|m| m.scale_factor()).unwrap_or(1.0)
}

/// The monitor under the mouse, in points.
pub fn monitor_rect(app: &AppHandle) -> Option<Rect> {
    let m = app.cursor_position().ok()
        .and_then(|p| app.monitor_from_point(p.x, p.y).ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten())?;
    let s = m.scale_factor();
    let pos = m.position().to_logical::<f64>(s);
    let size = m.size().to_logical::<f64>(s);
    Some(Rect { x: pos.x, y: pos.y, w: size.width, h: size.height })
}

// ---------- screenshots ----------

/// `Ask`: pick a region like `Interactive`, then open it in the editor with Ask AI ready.
pub enum Shot { Interactive, FullScreen, Delayed(u32), Text, Ask }

pub fn screenshot(app: AppHandle, kind: Shot) {
    // On X11 there is no system region picker to rely on: Caprec's own overlay picks the region.
    #[cfg(target_os = "linux")]
    if matches!(kind, Shot::Interactive | Shot::Text | Shot::Ask) && sys::pick_region_in_overlay() {
        let pick = match kind { Shot::Text => ui::Pick::Text, Shot::Ask => ui::Pick::Ask, _ => ui::Pick::Shot };
        return ui::open_overlay_for(&app, pick);
    }
    let dir = app.state::<AppState>().settings().dir();
    let screen = monitor_rect(&app);
    let scale = screen.map(|r| scale_at(&app, r)).unwrap_or(1.0);
    thread::spawn(move || {
        let file = match shot_file(&dir, matches!(kind, Shot::Text)) { Ok(f) => f, Err(e) => return notify(&e) };
        if let Shot::Delayed(s) = kind { notify(&format!("Screenshot in {s} seconds")) }
        sys::screenshot(&kind, screen, scale, &file);
        finish_shot(&app, &kind, &file);
    });
}

/// Text capture keeps only the words: its image goes to a private temp file, not the library.
/// finish_shot removes it.
fn shot_file(dir: &Path, text: bool) -> Result<PathBuf, String> {
    if text { crate::settings::private_tmp_file("text", ".png") }
    else { Ok(unique(dir.join(format!("{}_shot.png", stamp())))) }
}

/// A region picked in Caprec's own overlay (Linux on X11): capture it as a screenshot, as text, or
/// to ask about.
#[cfg(target_os = "linux")]
pub fn screenshot_region(app: AppHandle, rect: Rect, pick: ui::Pick) {
    let dir = app.state::<AppState>().settings().dir();
    let scale = scale_at(&app, rect);
    thread::spawn(move || {
        let kind = match pick { ui::Pick::Text => Shot::Text, ui::Pick::Ask => Shot::Ask, _ => Shot::FullScreen };
        let file = match shot_file(&dir, matches!(kind, Shot::Text)) { Ok(f) => f, Err(e) => return notify(&e) };
        sys::screenshot(&kind, Some(rect), scale, &file);
        finish_shot(&app, &kind, &file);
    });
}

fn finish_shot(app: &AppHandle, kind: &Shot, file: &Path) {
    if matches!(kind, Shot::Text) {
        if file.exists() {
            match copy_text_in(file) {
                Ok(t) => notify(&format!("Copied {} of text", lines(&t))),
                Err(e) => notify(&e),
            }
            let _ = fs::remove_file(file);
        }
    } else if matches!(kind, Shot::Ask) && file.exists() {
        // Saved like any screenshot, but not copied or shared: it opens to ask about.
        *app.state::<AppState>().last.lock().unwrap() = Some(file.to_path_buf());
        let _ = app.emit("library-changed", ());
        let (app2, f) = (app.clone(), file.to_path_buf());
        let _ = app.run_on_main_thread(move || ui::open_editor_asking(&app2, &f));
    } else if file.exists() {
        after_capture(app, file, true);
    } else if !matches!(kind, Shot::Interactive | Shot::Ask) {
        notify(&format!("Screenshot failed: {}", sys::SCREEN_HINT));
    }
}

/// Copy the text in an image (read on this computer); an error when there is none.
pub fn copy_text_in(image: &Path) -> Result<String, String> {
    let text = sys::read_text(image)?;
    let text = text.trim();
    if text.is_empty() { return Err("No text found in this image".into()) }
    if !copy_text(text) { return Err(COPY_FAILED.into()) }
    Ok(text.into())
}

fn lines(t: &str) -> String {
    match t.lines().count() { 1 => "1 line".into(), n => format!("{n} lines") }
}

/// Shared finish for every new file: clipboard, notification, gallery refresh, follow-up window.
pub fn after_capture(app: &AppHandle, file: &Path, is_shot: bool) {
    let s = app.state::<AppState>().settings();
    let copied = if s.share_after_capture {
        share_and_copy(app, file.to_path_buf());
        false
    } else {
        s.copy_after_capture && copy_to_clipboard(file)
    };
    *app.state::<AppState>().last.lock().unwrap() = Some(file.to_path_buf());
    let _ = app.emit("library-changed", ());
    let f = file.to_path_buf();
    let app2 = app.clone();
    if is_shot && s.edit_after_screenshot {
        let _ = app.run_on_main_thread(move || ui::open_editor(&app2, &f));
    } else if !is_shot && s.open_after_recording {
        let _ = app.run_on_main_thread(move || ui::open_gallery(&app2, Some(&f)));
    } else {
        notify(if copied { "Saved and copied" } else if s.copy_after_capture { "Saved, but it could not be copied" } else { "Saved" });
    }
}

// ---------- recording ----------

pub struct Recording {
    rect: Rect,
    scale: f64, // device pixels per point where the region is
    mic: bool,
    mic_uid: Option<String>, // None = the default input
    system_audio: bool,
    clicks: bool,
    tmp: PathBuf,
    segments: Vec<PathBuf>,
    child: Option<Child>,
    recorded: Duration,    // time in finished segments
    since: Option<Instant>, // start of the running segment
    meter: Option<crate::meter::Meter>, // live mic level for the controls
}

#[derive(Serialize)]
pub struct RecStatus { pub state: &'static str, pub elapsed_ms: u128, pub busy: bool }

impl Recording {
    pub fn status(&self) -> RecStatus {
        let run = self.since.map(|t| t.elapsed()).unwrap_or_default();
        RecStatus {
            state: if self.child.is_some() { "recording" } else { "paused" },
            elapsed_ms: (self.recorded + run).as_millis(),
            busy: BUSY.load(Ordering::SeqCst),
        }
    }

    pub fn rect(&self) -> Rect { self.rect }

    fn spawn(&self, mic: bool, file: &Path) -> std::io::Result<Child> {
        let mic = mic.then_some(self.mic_uid.as_deref());
        sys::recorder(self.rect, mic, self.system_audio, self.clicks, self.scale, file)
    }

    /// Start a new segment (a recording is one or more segments, split by pauses).
    fn start_segment(&mut self) -> Result<(), String> {
        let file = self.tmp.join(format!("seg{:03}.{}", self.segments.len(), sys::SEGMENT_EXT));
        let mut child = self.spawn(self.mic, &file).map_err(|e| e.to_string())?;
        let mut started = Instant::now(); // after spawn: on Wayland it can wait for the person's permission
        // The recorder exits at once when it cannot use the microphone.
        thread::sleep(Duration::from_millis(600));
        if matches!(child.try_wait(), Ok(Some(_))) {
            #[cfg(target_os = "linux")]
            crate::portal::end_recording(); // it holds the screen sharing of the recorder that just died
            if !self.mic {
                return Err(format!("screen recording did not start: {}", sys::SCREEN_HINT));
            }
            notify("No microphone available: recording without it");
            self.mic = false;
            child = self.spawn(false, &file).map_err(|e| e.to_string())?;
            started = Instant::now();
        }
        self.segments.push(file);
        self.child = Some(child);
        self.since = Some(started);
        Ok(())
    }

    /// End the running segment; SIGINT makes the recorder write its file.
    /// Also runs on drop, so a recorder is never left recording on its own.
    fn end_segment(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = Command::new("kill").args(["-INT", &c.id().to_string()]).status();
            stop_or_kill(&mut c, Duration::from_secs(STOP_GRACE_SECS));
            #[cfg(target_os = "linux")]
            crate::portal::end_recording();
        }
        if let Some(t) = self.since.take() { self.recorded += t.elapsed(); }
    }
}

/// How long a recorder may take to write its file after SIGINT before it is killed. Long enough
/// for a big segment to be finalised; short enough that a hung recorder cannot freeze the app.
const STOP_GRACE_SECS: u64 = 20;

/// Wait for `c` to exit; kill it if it is still running after `grace`.
fn stop_or_kill(c: &mut Child, grace: Duration) {
    let deadline = Instant::now() + grace;
    loop {
        match c.try_wait() {
            Ok(Some(_)) | Err(_) => break,
            Ok(None) if Instant::now() >= deadline => {
                eprintln!("caprec: the recorder did not stop in {} s; stopping it", grace.as_secs());
                let _ = c.kill();
                let _ = c.wait();
                break;
            }
            Ok(None) => thread::sleep(Duration::from_millis(50)),
        }
    }
}

impl Drop for Recording {
    fn drop(&mut self) { self.end_segment() }
}

/// "recording", "paused" or None. Never blocks: while a pause, resume or stop holds the lock to
/// write a segment, the recording is still on.
pub fn state(app: &AppHandle) -> Option<&'static str> {
    match app.state::<AppState>().rec.try_lock() {
        Ok(g) => g.as_ref().map(|r| r.status().state),
        Err(_) => Some("recording"),
    }
}

/// Clears this guard when dropped, so every early return releases it.
struct NotBusy;
impl Drop for NotBusy { fn drop(&mut self) { BUSY.store(false, Ordering::SeqCst) } }

pub fn start(app: &AppHandle, rect: Rect) -> Result<(), String> {
    if crate::listen::recording() { return Err("Stop Assistant Listen before recording.".into()) }
    if crate::live::running() { return Err("Stop Live control before recording.".into()) }
    // A second press while one is starting (it takes ~0.6 s) must not start a second recorder.
    if BUSY.swap(true, Ordering::SeqCst) { return Ok(()) }
    let _done = NotBusy;
    let st = app.state::<AppState>();
    if st.rec.lock().unwrap().is_some() { return Err("already recording".into()) }
    let s = st.settings();
    let tmp = s.dir().join(".caprec-tmp").join(stamp());
    fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let mut rec = Recording {
        rect, scale: scale_at(app, rect), mic: s.mic, mic_uid: None, meter: None, system_audio: s.system_audio, clicks: s.show_clicks, tmp,
        segments: vec![], child: None, recorded: Duration::ZERO, since: None,
    };
    if s.mic {
        let mic = chosen_mic(&s);
        rec.meter = crate::meter::start(app, mic.as_ref(), s.mic_gain_db, "controls");
        rec.mic_uid = mic.map(|m| m.uid);
    }
    if let Err(e) = rec.start_segment() {
        let _ = fs::remove_dir_all(&rec.tmp);
        return Err(e);
    }
    *st.rec.lock().unwrap() = Some(rec);
    ui::recording_changed(app);
    Ok(())
}

/// A pause or resume is under way: the recorder takes up to a second or so to write a segment or
/// start one. Further presses are ignored meanwhile instead of queueing up and toggling back.
static BUSY: AtomicBool = AtomicBool::new(false);

/// Runs off the main thread so the controls stay responsive.
pub fn toggle_pause(app: &AppHandle) {
    if BUSY.swap(true, Ordering::SeqCst) { return }
    let app = app.clone();
    thread::spawn(move || {
        let done = NotBusy;
        if let Some(rec) = app.state::<AppState>().rec.lock().unwrap().as_mut() {
            if rec.child.is_some() {
                rec.end_segment();
            } else if let Err(e) = rec.start_segment() {
                notify(&e);
            }
        }
        drop(done);
        ui::recording_changed(&app);
    });
}

/// Stop and save (`keep`), or stop and throw away.
pub fn stop(app: &AppHandle, keep: bool) {
    // Off the main thread: a pause that is still finishing holds the lock.
    let app = app.clone();
    thread::spawn(move || stop_now(&app, keep));
}

/// Stop and save on this thread. Quitting uses it directly so the recording is written before exit.
pub fn stop_now(app: &AppHandle, keep: bool) {
    let Some(mut rec) = app.state::<AppState>().rec.lock().unwrap().take() else { return };
    rec.meter = None; // stop listening now, not after saving
    ui::recording_changed(app);
    rec.end_segment();
    if !keep {
        let _ = fs::remove_dir_all(&rec.tmp);
        notify("Recording discarded");
        return;
    }
    let s = app.state::<AppState>().settings();
    match finish(&rec, &s) {
        Ok(file) => {
            make_thumb(&file);
            after_capture(app, &file, false);
            let _ = fs::remove_dir_all(&rec.tmp);
        }
        // Footage that could not be saved stays in the temp folder (clean_tmp keeps it) to recover by hand.
        Err(e) if rec.segments.iter().any(|p| p.exists()) =>
            notify(&format!("Recording failed: {e}. The raw footage is in {}", rec.tmp.display())),
        Err(e) => {
            notify(&format!("Recording failed: {e}"));
            let _ = fs::remove_dir_all(&rec.tmp);
        }
    }
}

/// Remove empty leftovers of recordings that never wrote a frame. Folders with segments in them
/// (Caprec was killed mid-recording) are kept so the footage can be recovered by hand.
pub fn clean_tmp(dir: &Path) {
    for e in fs::read_dir(dir.join(".caprec-tmp")).into_iter().flatten().flatten() {
        let _ = fs::remove_dir(e.path()); // fails, and keeps it, unless empty
    }
}

/// Join segments into one .mp4 in the save folder, mixing mic + system audio and cleaning noise if asked.
fn finish(rec: &Recording, s: &Settings) -> Result<PathBuf, String> {
    let segs: Vec<&PathBuf> = rec.segments.iter().filter(|p| p.exists()).collect();
    if segs.is_empty() {
        return Err("no video was written (check Screen Recording permission)".into());
    }
    let out = unique(s.dir().join(format!("{}_rec.mp4", stamp())));
    let list = rec.tmp.join("list.txt");
    let body: String = segs.iter().map(|p| format!("file '{}'\n", p.display().to_string().replace('\'', "'\\''"))).collect();
    fs::write(&list, body).map_err(|e| e.to_string())?;

    let list_s = list.display().to_string();
    let out_s = out.display().to_string();
    let mut args: Vec<String> = ["-f", "concat", "-safe", "0", "-i", &list_s].map(String::from).to_vec();
    // With mic + system audio, screencapture mixes both into one track, so the boost lifts both.
    // (On Linux they are two tracks, mixed below.)
    let af = if rec.mic { audio_filter(s.noise_reduction, s.mic_gain_db) } else { None };
    let video = video_args(s.video_fps, &s.video_quality);
    match audio_streams(segs[0]) {
        0 => args.extend(video),
        1 => {
            args.extend(video);
            match &af {
                None => args.extend(["-c:a", "copy"].map(String::from)),
                Some(f) => args.extend(["-af", f, "-c:a", "aac", "-b:a", "160k"].map(String::from)),
            }
        }
        _ => {
            let chain = af.as_ref().map(|f| format!(",{f}")).unwrap_or_default();
            args.extend([
                "-filter_complex", &format!("[0:a:0][0:a:1]amix=inputs=2:duration=longest:normalize=0{chain}[a]"),
                "-map", "0:v", "-map", "[a]", "-c:a", "aac", "-b:a", "160k",
            ].map(String::from));
            args.extend(video);
        }
    }
    args.extend(["-movflags", "+faststart", &out_s].map(String::from));
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    if let Err(e) = ffmpeg(&refs) {
        let _ = fs::remove_file(&out); // a half-written file
        // Keep the raw recording rather than lose it: every segment, in the recorder's own format.
        let kept = keep_raw(&segs, &out).map_err(|e2| format!("{e}; the raw footage could not be moved either: {e2}"))?;
        notify(&format!("Saved the raw recording ({} file{}): ffmpeg could not join it: {e}",
            kept.len(), if kept.len() == 1 { "" } else { "s" }));
        return Ok(kept[0].clone());
    }
    Ok(out)
}

/// Move each raw segment next to `out`, named after it (`…_rec.mov`, or `…_rec_part2.mkv` and on
/// when there were pauses). Returns the new paths, first segment first.
fn keep_raw(segs: &[&PathBuf], out: &Path) -> Result<Vec<PathBuf>, String> {
    let stem = out.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let mut kept = vec![];
    for (i, seg) in segs.iter().enumerate() {
        let ext = seg.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_else(|| sys::SEGMENT_EXT.into());
        let name = if i == 0 { format!("{stem}.{ext}") } else { format!("{stem}_part{}.{ext}", i + 1) };
        let dest = unique(out.with_file_name(name));
        fs::rename(seg, &dest).map_err(|e| e.to_string())?;
        kept.push(dest);
    }
    kept.first().ok_or("no footage")?;
    Ok(kept)
}

/// Video codec arguments: copy the recording as is, or re-encode at a frame rate / size.
/// `fps` 0 keeps the recorded rate; quality is "original", "high", "medium" or "small".
fn video_args(fps: u32, quality: &str) -> Vec<String> {
    if fps == 0 && quality == "original" { return vec!["-c:v".into(), "copy".into()] }
    let mut a = h264(quality);
    if fps > 0 { a.extend(["-r".into(), fps.to_string()]) }
    a
}

fn h264(quality: &str) -> Vec<String> { sys::h264(quality) }

// ---------- library helpers used by the gallery ----------

pub fn thumb_path(file: &Path) -> PathBuf {
    let name = file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    file.parent().unwrap_or(Path::new(".")).join(".thumbs").join(format!("{name}.jpg"))
}

/// The words in a screenshot, cached beside its thumbnail so the gallery can search them.
pub fn text_path(file: &Path) -> PathBuf { thumb_path(file).with_extension("txt") }

/// The cached text, if it was read after the image last changed (an edited image is read again).
pub fn cached_text(file: &Path) -> Option<String> {
    let t = text_path(file);
    if is_fresh(&t, file) { fs::read_to_string(t).ok() } else { None }
}

/// True when `derived` exists and was written after `source` last changed.
fn is_fresh(derived: &Path, source: &Path) -> bool {
    let time = |p: &Path| p.metadata().ok()?.modified().ok();
    matches!((time(derived), time(source)), (Some(d), Some(s)) if d >= s)
}

/// Read one image's text and cache it (empty when it has none).
pub fn index_text(file: &Path) -> Result<String, String> {
    let text = sys::read_text(file)?;
    let t = text_path(file);
    fs::create_dir_all(t.parent().unwrap_or(Path::new("."))).map_err(|e| e.to_string())?;
    fs::write(&t, &text).map_err(|e| e.to_string())?;
    Ok(text)
}

static INDEXING: AtomicBool = AtomicBool::new(false);

/// Read the images that have no cached text yet, one at a time on a background thread, then tell
/// the gallery to reload. A second call while it runs does nothing; the next gallery load catches up.
pub fn index_in_background(app: &AppHandle, files: Vec<PathBuf>) {
    if files.is_empty() || INDEXING.swap(true, Ordering::SeqCst) { return }
    let app = app.clone();
    thread::spawn(move || {
        for f in &files { let _ = index_text(f); }
        INDEXING.store(false, Ordering::SeqCst);
        let _ = app.emit("library-changed", ());
    });
}

pub fn make_thumb(file: &Path) -> Option<PathBuf> {
    let t = thumb_path(file);
    // Reuse the thumbnail only while it is newer than the file: an edit saved over the original
    // must not keep showing the old picture.
    if is_fresh(&t, file) { return Some(t) }
    fs::create_dir_all(t.parent()?).ok()?;
    let (src, dst) = (file.display().to_string(), t.display().to_string());
    // Seek a little in so the frame is not black; fall back to the first frame for short clips.
    ffmpeg(&["-ss", "0.5", "-i", &src, "-frames:v", "1", "-vf", "scale=480:-2", &dst])
        .or_else(|_| ffmpeg(&["-i", &src, "-frames:v", "1", "-vf", "scale=480:-2", &dst])).ok()?;
    t.exists().then_some(t)
}

pub fn trim(file: &Path, start: f64, end: f64) -> Result<PathBuf, String> {
    if !(start >= 0.0 && end > start) { return Err("end must be after start".into()) }
    let stem = file.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let out = unique(file.with_file_name(format!("{stem}_trim_{}.mp4", stamp())));
    let (src, dst) = (file.display().to_string(), out.display().to_string());
    // Re-encode so the cut is frame accurate, not keyframe-snapped.
    let (ss, to) = (format!("{start:.3}"), format!("{end:.3}"));
    let mut args: Vec<String> = ["-i", &src, "-ss", &ss, "-to", &to].map(String::from).to_vec();
    args.extend(h264("high"));
    args.extend(["-c:a", "aac", "-b:a", "160k", "-movflags", "+faststart", &dst].map(String::from));
    ffmpeg(&args.iter().map(String::as_str).collect::<Vec<_>>())?;
    Ok(out)
}

pub fn to_gif(file: &Path, start: f64, end: f64) -> Result<PathBuf, String> {
    let out = file.with_extension("gif");
    let out = if out.exists() { unique(file.with_file_name(format!("{}_{}.gif",
        file.file_stem().unwrap_or_default().to_string_lossy(), stamp()))) } else { out };
    let (src, dst) = (file.display().to_string(), out.display().to_string());
    let mut args = vec![];
    let (ss, to) = (format!("{start:.3}"), format!("{end:.3}"));
    if end > start { args.extend(["-ss", ss.as_str(), "-to", to.as_str()]); }
    args.extend(["-i", &src, "-vf",
        "fps=12,scale='min(960,iw)':-2:flags=lanczos,split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4",
        "-loop", "0", &dst]);
    ffmpeg(&args)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn clean_tmp_keeps_unfinished_footage() {
        let d = std::env::temp_dir().join(format!("caprec-clean-{}", std::process::id()));
        let t = d.join(".caprec-tmp");
        fs::create_dir_all(t.join("empty")).unwrap();
        fs::create_dir_all(t.join("crashed")).unwrap();
        fs::write(t.join("crashed/seg000.mov"), b"x").unwrap();
        super::clean_tmp(&d);
        assert!(!t.join("empty").exists());
        assert!(t.join("crashed/seg000.mov").exists());
        fs::remove_dir_all(&d).unwrap();
    }

    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("caprec-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn stamps_are_never_empty() {
        let s = stamp();
        assert!(!s.is_empty());
        assert!(s.chars().all(|c| c.is_ascii_digit() || "-_.".contains(c)), "{s}");
    }

    #[test]
    fn names_taken_in_the_same_second_get_a_suffix() {
        let d = scratch("unique");
        let a = d.join("2026-01-01_10.00.00_shot.png");
        assert_eq!(unique(a.clone()), a);
        fs::write(&a, b"1").unwrap();
        let b = unique(a.clone());
        assert_eq!(b, d.join("2026-01-01_10.00.00_shot-2.png"));
        fs::write(&b, b"2").unwrap();
        assert_eq!(unique(a), d.join("2026-01-01_10.00.00_shot-3.png"));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn raw_segments_are_all_kept_in_their_own_format() {
        let d = scratch("keepraw");
        let tmp = d.join(".caprec-tmp");
        fs::create_dir_all(&tmp).unwrap();
        let segs: Vec<PathBuf> = (0..3).map(|i| tmp.join(format!("seg{i:03}.mkv"))).collect();
        for s in &segs { fs::write(s, b"x").unwrap() }
        let refs: Vec<&PathBuf> = segs.iter().collect();
        let kept = keep_raw(&refs, &d.join("2026_rec.mp4")).unwrap();
        assert_eq!(kept, [d.join("2026_rec.mkv"), d.join("2026_rec_part2.mkv"), d.join("2026_rec_part3.mkv")]);
        assert!(kept.iter().all(|k| k.exists()) && segs.iter().all(|s| !s.exists()));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn thumbnails_and_text_go_stale_when_the_file_changes() {
        let d = scratch("fresh");
        let (src, derived) = (d.join("a.png"), d.join("a.jpg"));
        fs::write(&src, b"1").unwrap();
        assert!(!is_fresh(&derived, &src), "missing");
        fs::write(&derived, b"t").unwrap();
        assert!(is_fresh(&derived, &src));
        let later = std::time::SystemTime::now() + Duration::from_secs(5);
        fs::File::options().write(true).open(&src).unwrap().set_modified(later).unwrap();
        assert!(!is_fresh(&derived, &src), "the image was saved over after its thumbnail");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_recorder_that_ignores_sigint_is_killed() {
        let mut c = Command::new("sh").args(["-c", "trap '' INT; sleep 30"]).spawn().unwrap();
        let _ = Command::new("kill").args(["-INT", &c.id().to_string()]).status();
        let started = Instant::now();
        stop_or_kill(&mut c, Duration::from_millis(300));
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(c.try_wait().unwrap().is_some(), "reaped");
    }

    #[test]
    fn reads_peak_level() {
        assert_eq!(peak_db("[Parsed_volumedetect_0 @ 0x1] mean_volume: -60.1 dB\n[Parsed_volumedetect_0 @ 0x1] max_volume: -46.4 dB"), Some(-46.4));
        assert_eq!(peak_db("nothing"), None);
    }

    #[test]
    fn audio_filters() {
        assert_eq!(audio_filter(false, 0.0), None);
        assert_eq!(audio_filter(true, 0.0).as_deref(), Some("afftdn=nf=-25"));
        assert_eq!(audio_filter(true, 6.0).as_deref(), Some("afftdn=nf=-25,volume=6.0dB,alimiter=limit=0.95:level=false"));
        assert_eq!(gain_filter(40.0).as_deref(), Some("volume=24.0dB,alimiter=limit=0.95:level=false"), "capped");
    }

    #[test]
    fn video_encoding_choices() {
        assert_eq!(video_args(0, "original"), ["-c:v", "copy"]);
        let a = video_args(30, "original");
        assert_eq!(a[..2], ["-c:v", if cfg!(target_os = "macos") { "h264_videotoolbox" } else { "libx264" }]);
        assert_eq!(a[a.len() - 2..], ["-r", "30"]);
        assert!(!video_args(0, "small").contains(&"-r".to_string()));
    }

    #[test]
    fn counts_audio_tracks() {
        let listing = "Input #0, mov,mp4, from 'x.mov':\n  Stream #0:0[0x1](und): Video: h264\n  \
            Stream #0:1[0x2](und): Audio: aac (LC)\n  Stream #0:2[0x3](und): Audio: aac (LC)\n      handler_name: Audio: x";
        assert_eq!(count_audio(listing), 2);
    }

    #[test]
    fn text_is_cached_until_the_image_changes() {
        let dir = std::env::temp_dir().join(format!("caprec-text-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let img = dir.join("shot.png");
        fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/testdata/text.png"), &img).unwrap();
        assert_eq!(text_path(&img), dir.join(".thumbs/shot.png.txt"));
        assert_eq!(cached_text(&img), None);
        assert!(index_text(&img).unwrap().contains("Invoice 2041"));
        assert!(cached_text(&img).unwrap().contains("hello@example.com"));
        // Saving the image again (the editor does) makes the cache stale.
        thread::sleep(Duration::from_millis(20));
        fs::write(&img, fs::read(&img).unwrap()).unwrap();
        assert_eq!(cached_text(&img), None);
        fs::remove_dir_all(dir).unwrap();
    }

    /// Live, Linux on X11 with a PulseAudio/PipeWire server: records two segments with the default
    /// microphone and the system sound, then saves them as one .mp4 with one mixed audio track.
    /// `cargo test -- --ignored live_linux_recording`
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore]
    fn live_linux_recording() {
        let dir = std::env::temp_dir().join(format!("caprec-rec-{}", std::process::id()));
        let tmp = dir.join(".caprec-tmp/t");
        fs::create_dir_all(&tmp).unwrap();
        let mut rec = Recording {
            rect: Rect { x: 0.0, y: 0.0, w: 320.0, h: 240.0 }, scale: 1.0, mic: true, mic_uid: None,
            system_audio: true, clicks: false, tmp: tmp.clone(), segments: vec![], child: None,
            recorded: Duration::ZERO, since: None, meter: None,
        };
        for _ in 0..2 {
            rec.start_segment().unwrap();
            assert!(rec.mic, "the microphone opened");
            thread::sleep(Duration::from_secs(4)); // audio inputs can take a moment to start
            rec.end_segment();
        }
        assert_eq!(audio_streams(&rec.segments[0]), 2, "mic and system sound are separate tracks");
        let s = Settings { save_dir: dir.display().to_string(), noise_reduction: true, mic_gain_db: 6.0, ..Default::default() };
        let out = finish(&rec, &s).unwrap();
        assert_eq!(out.extension().unwrap(), "mp4");
        assert_eq!(audio_streams(&out), 1, "mixed into one track");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn thumb_lives_next_to_file() {
        assert_eq!(thumb_path(Path::new("/x/y/rec.mp4")), PathBuf::from("/x/y/.thumbs/rec.mp4.jpg"));
    }
}
