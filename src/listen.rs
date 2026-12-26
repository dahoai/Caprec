//! Capture separate microphone and desktop audio streams for a live conversation.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::{AppState, capture, dictate, settings::Settings, sys};

const SAMPLE_RATE: u32 = 16_000;
/// 100 ms of 16-bit mono.
const FRAME_BYTES: usize = SAMPLE_RATE as usize / 10 * 2;
/// A piece lasts at least 1.5 s and ends at a pause of 0.5 s, or after 12 s without one.
const MIN_FRAMES: usize = 15;
const PAUSE_FRAMES: usize = 5;
const MAX_FRAMES: usize = 120;

static SESSION: Mutex<Option<Session>> = Mutex::new(None);

struct Session {
    children: Vec<Child>,
    workers: Vec<JoinHandle<()>>,
    cancelled: Arc<AtomicBool>,
}

impl Session {
    fn stop_sources(&mut self) {
        for child in &mut self.children { let _ = child.kill(); }
        for mut child in self.children.drain(..) { let _ = child.wait(); }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
        self.stop_sources();
    }
}

#[derive(Serialize, Clone)]
struct Update {
    id: u64,
    source: &'static str,
    text: String,
    error: bool,
    /// The line is in the conversation's file too.
    saved: bool,
}

pub fn recording() -> bool { SESSION.lock().unwrap().is_some() }

#[cfg(target_os = "macos")]
fn desktop_command() -> Result<Command, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let helper = exe.with_file_name("caprec-listen-system");
    if !helper.is_file() { return Err("System audio helper is missing. Rebuild the macOS bundle.".into()) }
    Ok(Command::new(helper))
}

/// What the computer plays: the monitor of the default output, which PulseAudio and PipeWire's
/// pulse server both name `@DEFAULT_MONITOR@`, as the same 16 kHz mono PCM the macOS helper writes.
/// Unlike the macOS helper, it also hears Caprec's own sound (read aloud).
#[cfg(target_os = "linux")]
fn desktop_command() -> Result<Command, String> {
    let mut c = Command::new(capture::ffmpeg_bin());
    c.args(DESKTOP_ARGS);
    Ok(c)
}

#[cfg(target_os = "linux")]
const DESKTOP_ARGS: &[&str] = &["-hide_banner", "-v", "error", "-f", "pulse", "-i", "@DEFAULT_MONITOR@",
    "-ac", "1", "-ar", "16000", "-c:a", "pcm_s16le", "-f", "s16le", "pipe:1"];

/// Where to look when a source sends nothing at all.
#[cfg(target_os = "macos")]
const NO_AUDIO_HINT: &str = "Check macOS microphone and Screen & System Audio Recording permissions.";
#[cfg(target_os = "linux")]
const NO_AUDIO_HINT: &str = "Check that PulseAudio or PipeWire (pipewire-pulse) is running and that ffmpeg was built with pulse input.";

pub fn start(app: &AppHandle, id: u64) -> Result<(), String> {
    let mut slot = SESSION.lock().unwrap();
    if slot.is_some() { return Err("Already listening".into()) }
    if capture::state(app).is_some() || dictate::recording() {
        return Err("Stop recording or dictating before listening.".into());
    }
    if crate::live::running() {
        return Err("Stop Live control before listening.".into());
    }
    let settings = app.state::<AppState>().settings();
    let stt = settings.endpoint(crate::settings::Job::Stt);
    if stt.is_none() && !crate::transcribe::is_set(&settings) {
        return Err("Set up speech to text first: download Parakeet in Settings → Transcription (free, no key), or add an API key.".into());
    }
    let mut desktop = desktop_command()?;
    let mut mic = Command::new(capture::ffmpeg_bin());
    let device = capture::chosen_mic(&settings);
    let gain = capture::gain_filter(settings.mic_gain_db);
    mic.args(["-hide_banner", "-v", "error"])
        .args(sys::mic_input(device.as_ref()))
        .args(gain.iter().flat_map(|filter| ["-af", filter.as_str()]))
        .args(["-ac", "1", "-ar", "16000", "-c:a", "pcm_s16le", "-f", "s16le", "pipe:1"]);

    let notes = Arc::new(Notes {
        path: settings.listen_save.then(|| settings.dir().join("Conversations").join(format!("{}.txt", capture::stamp()))),
        started: Instant::now(),
    });
    let mut session = Session { children: Vec::new(), workers: Vec::new(), cancelled: Arc::new(AtomicBool::new(false)) };
    for (source, command) in [("Them", &mut desktop), ("Me", &mut mic)] {
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
            .spawn().map_err(|e| format!("Could not start {source} audio: {e}"))?;
        let audio = child.stdout.take().expect("stdout was piped");
        session.children.push(child);
        let (send, receive) = mpsc::sync_channel(16);
        let notes = notes.clone();
        let app = app.clone();
        let reader_app = app.clone();
        let cancelled = session.cancelled.clone();
        let reader_cancelled = cancelled.clone();
        session.workers.push(thread::spawn(move || {
            read_audio(audio, send, &reader_cancelled, |text| emit(&reader_app, id, source, text, true, false));
        }));
        let settings = settings.clone();
        let stt = stt.clone();
        session.workers.push(thread::spawn(move || {
            for pcm in receive {
                if cancelled.load(Ordering::Relaxed) { break }
                match transcribe_chunk(&settings, stt.as_ref(), &pcm) {
                    Ok(text) if !text.trim().is_empty() => {
                        let saved = notes.add(source, &text).unwrap_or_else(|error| { emit(&app, id, source, error, true, false); false });
                        emit(&app, id, source, text, false, saved);
                    }
                    Err(error) => emit(&app, id, source, error, true, false),
                    _ => {}
                }
            }
        }));
    }
    *slot = Some(session);
    Ok(())
}

fn emit(app: &AppHandle, id: u64, source: &'static str, text: String, error: bool, saved: bool) {
    let _ = app.emit_to("assistant", "listen-update", Update { id, source, text, error, saved });
}

fn read_audio(mut pipe: impl Read, send: mpsc::SyncSender<Vec<u8>>, cancelled: &AtomicBool, report: impl Fn(String)) {
    let mut received_audio = false;
    let mut warned = false;
    let mut cutter = Cutter::default();
    loop {
        let mut frame = vec![0; FRAME_BYTES];
        let mut offset = 0;
        while offset < frame.len() {
            match pipe.read(&mut frame[offset..]) {
                Ok(0) => break,
                Ok(n) => offset += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        if cancelled.load(Ordering::Relaxed) { return }
        received_audio |= offset != 0;
        let ended = offset < FRAME_BYTES;
        frame.truncate(offset & !1);
        let mut piece = cutter.feed(&frame);
        if ended && piece.is_none() { piece = cutter.rest(); }
        if let Some(piece) = piece {
            match send.try_send(piece) {
                Ok(()) => warned = false,
                Err(mpsc::TrySendError::Full(_)) if !warned => {
                    report("Transcription fell behind. Some audio was skipped.".into());
                    warned = true;
                }
                Err(mpsc::TrySendError::Disconnected(_)) => return,
                Err(_) => {}
            }
        }
        if ended { break }
    }
    if !received_audio {
        report(format!("No audio arrived. {NO_AUDIO_HINT}"));
    }
}

/// Cuts audio where people pause, so words are not split between two transcriptions. It drops only
/// silence: how loud "quiet" is follows the speech itself, so a soft voice is kept.
#[derive(Default)]
struct Cutter {
    buf: Vec<u8>,
    /// Loudness of each frame in `buf`.
    levels: Vec<f64>,
    heard: bool,
}

impl Cutter {
    fn feed(&mut self, frame: &[u8]) -> Option<Vec<u8>> {
        if frame.is_empty() { return None }
        self.buf.extend_from_slice(frame);
        self.levels.push(crate::live::rms(frame));
        self.heard |= frame.as_chunks::<2>().0.iter().any(|p| i16::from_le_bytes(*p).unsigned_abs() > 160);
        if !self.heard {
            // Keep a moment before the first sound, so its start is not clipped.
            if self.levels.len() > 3 { self.levels.remove(0); self.buf.drain(..FRAME_BYTES); }
            return None;
        }
        let n = self.levels.len();
        let quiet = self.levels.iter().copied().fold(0.0, f64::max) * 0.2;
        if n >= MIN_FRAMES && self.levels[n - PAUSE_FRAMES..].iter().all(|level| *level < quiet) {
            return self.take(n);
        }
        if n >= MAX_FRAMES {
            // Nobody paused: cut at the quietest moment of the last 3 seconds.
            let from = n - 30;
            let at = (from..n).min_by(|a, b| self.levels[*a].total_cmp(&self.levels[*b])).unwrap_or(n - 1);
            return self.take(at + 1);
        }
        None
    }

    /// What is left when the audio ends.
    fn rest(&mut self) -> Option<Vec<u8>> {
        if self.heard && self.buf.len() >= FRAME_BYTES * 2 { self.take(self.levels.len()) } else { None }
    }

    /// The first `frames` frames; the others stay for the next piece.
    fn take(&mut self, frames: usize) -> Option<Vec<u8>> {
        let tail = self.buf.split_off((frames * FRAME_BYTES).min(self.buf.len()));
        self.levels.drain(..frames);
        self.heard = !self.levels.is_empty();
        Some(std::mem::replace(&mut self.buf, tail))
    }
}

// ---------- the saved conversation ----------

/// The conversation as a text file, written line by line so a crash or a closed panel loses nothing.
struct Notes { path: Option<PathBuf>, started: Instant }

/// The latest conversation's file, once it has a line.
static LATEST: Mutex<Option<PathBuf>> = Mutex::new(None);

pub fn latest() -> Option<PathBuf> { LATEST.lock().unwrap_or_else(|e| e.into_inner()).clone() }

impl Notes {
    /// Returns whether the line was saved; false when saving is off or just failed.
    fn add(&self, source: &str, text: &str) -> Result<bool, String> {
        let Some(path) = &self.path else { return Ok(false) };
        let seconds = self.started.elapsed().as_secs();
        append(path, &format!("[{:02}:{:02}] {source}: {}\n", seconds / 60, seconds % 60, text.trim()))
            .map_err(|e| format!("Could not save the conversation: {e}"))?;
        *LATEST.lock().unwrap_or_else(|e| e.into_inner()) = Some(path.clone());
        Ok(true)
    }
}

/// Add to the file, readable only by this user; its folder is made on the first line.
pub fn append(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    if let Some(dir) = path.parent() { std::fs::create_dir_all(dir)?; }
    std::fs::OpenOptions::new().append(true).create(true).mode(0o600).open(path)?.write_all(text.as_bytes())
}

fn transcribe_chunk(settings: &Settings, stt: Option<&crate::settings::Endpoint>, pcm: &[u8]) -> Result<String, String> {
    let size = pcm.len() as u32;
    let mut wav = Vec::with_capacity(pcm.len() + 44);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + size).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&[16, 0, 0, 0, 1, 0, 1, 0]);
    wav.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    wav.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    wav.extend_from_slice(&[2, 0, 16, 0]);
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&size.to_le_bytes());
    wav.extend_from_slice(pcm);
    let Some(e) = stt else {
        use std::io::Write;
        let mut file = tempfile::Builder::new().suffix(".wav").tempfile().map_err(|e| e.to_string())?;
        file.write_all(&wav).map_err(|e| e.to_string())?;
        return crate::transcribe::wav_to_text(settings, file.path());
    };
    dictate::transcribe_configured(&e.provider, &e.url, e.key.as_deref(), &e.model, &wav)
}

pub fn cancel() {
    drop(SESSION.lock().unwrap().take());
}

pub fn finish() {
    let session = SESSION.lock().unwrap().take();
    if let Some(mut session) = session {
        session.stop_sources();
        // Readers drain the captured tail and emit the final text before returning.
        for worker in session.workers.drain(..) { let _ = worker.join(); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sound(level: i16, frames: usize) -> Vec<u8> {
        (0..FRAME_BYTES / 2 * frames).flat_map(|i| (if i % 2 == 0 { level } else { -level }).to_le_bytes()).collect()
    }

    fn pieces(input: &[u8]) -> Vec<usize> {
        let (send, receive) = mpsc::sync_channel(50);
        read_audio(input, send, &AtomicBool::new(false), |r| panic!("{r}"));
        receive.iter().map(|p| p.len() / FRAME_BYTES).collect()
    }

    #[test]
    fn audio_is_cut_at_pauses_and_silence_is_dropped() {
        let talk = [sound(0, 50), sound(3000, 30), sound(20, 40), sound(3000, 20)].concat();
        assert_eq!(pieces(&talk), [38, 23], "3 frames before each sound, speech, then the pause or the end");
        assert_eq!(pieces(&[sound(200, 30), sound(0, 10)].concat()), [35], "a soft voice is kept");
        assert!(pieces(&sound(0, 200)).is_empty());
    }

    #[test]
    fn long_speech_is_cut_at_its_quietest_moment_without_losing_any() {
        let talk = [sound(3000, 100), sound(1500, 1), sound(3000, 59)].concat();
        assert_eq!(pieces(&talk), [101, 59]);
    }

    #[test]
    fn reports_lag_once() {
        let talk = [sound(3000, 20), sound(0, 10)].concat().repeat(4);
        let (send, _receive) = mpsc::sync_channel(1);
        let reports = Mutex::new(vec![]);
        read_audio(&talk[..], send, &AtomicBool::new(false), |r| reports.lock().unwrap().push(r));
        assert_eq!(*reports.lock().unwrap(), ["Transcription fell behind. Some audio was skipped."]);
    }

    #[test]
    fn conversations_are_saved_privately_line_by_line() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Conversations/a.txt");
        let notes = Notes { path: Some(path.clone()), started: Instant::now() };
        assert!(notes.add("Me", " Hello ").unwrap() && notes.add("Them", "Hi").unwrap());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "[00:00] Me: Hello\n[00:00] Them: Hi\n");
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        assert!(!Notes { path: None, started: Instant::now() }.add("Me", "x").unwrap(), "saving can be off");
    }

    #[test]
    fn says_when_nothing_arrives() {
        let (send, _receive) = mpsc::sync_channel(1);
        let reports = Mutex::new(vec![]);
        read_audio(&[][..], send, &AtomicBool::new(false), |r| reports.lock().unwrap().push(r));
        assert!(reports.lock().unwrap()[0].starts_with("No audio arrived."));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_hears_the_default_output() {
        let cmd = desktop_command().unwrap();
        let args: Vec<_> = cmd.get_args().map(|a| a.to_str().unwrap()).collect();
        assert!(args.windows(2).any(|w| w == ["-i", "@DEFAULT_MONITOR@"]));
        assert_eq!(args[args.len() - 3..], ["-f", "s16le", "pipe:1"], "the same PCM the macOS helper writes");
    }
}
