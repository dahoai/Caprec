//! Private, one-shot Ask about the display under the pointer.
//!
//! This deliberately bypasses `capture::screenshot`: assistant captures never enter the gallery,
//! clipboard, editor, sharing flow, or last-capture state. Only the bounded answer crosses IPC.

use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use tauri::{Emitter, AppHandle, Manager};

use crate::capture::{Rect, Shot};
use crate::{AppState, ask as ask_ai, capture, settings, sys};

const MAX_QUESTION_CHARS: usize = 20_000;
const MAX_ANSWER_CHARS: usize = 100_000;
const TRUNCATION_SUFFIX: &str = "\n\n[Answer truncated]";
const TMP_DIR: &str = "assistant-tmp";
const TEMP_PREFIX: &str = "caprec-assistant-";
const CANCELLED: &str = "Ask cancelled.";

static STATE: RequestState = RequestState::new();
static NEXT_FILE: AtomicU64 = AtomicU64::new(0);

/// One in-flight operation, including capture, processing, and the non-cancellable HTTP request.
/// Cancel only marks the renderer's request id: the worker alone releases `busy` when it exits.
///
/// The renderer assigns each Ask a unique, increasing id and sends that id with both Ask and Cancel,
/// so the two commands cannot be mismatched by execution order. A Cancel that reaches native code
/// before its own Ask therefore still rejects it instead of letting a capture and provider request
/// proceed behind an invalidated UI.
struct RequestState {
    busy: AtomicBool,
    cancelled: AtomicU64,
}

impl RequestState {
    const fn new() -> Self {
        Self {
            busy: AtomicBool::new(false),
            cancelled: AtomicU64::new(0),
        }
    }

    /// Take the single Ask slot without a renderer id (startup cleanup of stale files).
    fn lock(&self) -> Result<BusyGuard<'_>, String> {
        self.busy
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .map_err(|_| "An Ask request is already running.".to_string())?;
        Ok(BusyGuard { state: self })
    }

    fn begin(&self, id: u64) -> Result<BusyGuard<'_>, String> {
        if id == 0 {
            return Err("Invalid Ask request.".into());
        }
        let guard = self.lock()?;
        // Checked while busy: a Cancel for this id that ran first has already been recorded, and a
        // Cancel that runs after this point is caught by the checkpoints in `ask`.
        self.ensure_current(id)?;
        Ok(guard)
    }

    fn cancel(&self, id: u64) {
        if id != 0 {
            self.cancelled.fetch_max(id, Ordering::SeqCst);
        }
    }

    fn ensure_current(&self, id: u64) -> Result<(), String> {
        if id > self.cancelled.load(Ordering::SeqCst) {
            Ok(())
        } else {
            Err(CANCELLED.into())
        }
    }
}

struct BusyGuard<'a> {
    state: &'a RequestState,
}

impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        self.state.busy.store(false, Ordering::SeqCst);
    }
}

/// Invalidate a request without unlocking the still-running worker. The id comes from the renderer,
/// so it cancels exactly the request it belongs to, never a later one.
pub fn cancel(id: u64) {
    STATE.cancel(id);
}

/// Remove leftover assistant images after a crash or forced quit. No other capture temp is touched.
/// If an Ask is active, its own RAII guard owns cleanup; the next launch retries stale cleanup.
pub fn clean_tmp() {
    if let Ok(_done) = STATE.lock() {
        clean_tmp_at(&settings::support_dir().join(TMP_DIR));
    }
}

/// The panel's chat so far, sent with the next question. Only in memory: it ends with the app.
static CHAT: Mutex<Vec<ask_ai::Turn>> = Mutex::new(vec![]);
/// Messages kept (a question and its answer are two), and how much of each.
const CHAT_TURNS: usize = 20;
const CHAT_CHARS: usize = 8_000;

fn remember(chat: &mut Vec<ask_ai::Turn>, question: &str, answer: &str) {
    let turn = |role: &str, text: &str| ask_ai::Turn { role: role.into(), content: text.chars().take(CHAT_CHARS).collect() };
    chat.extend([turn("user", question), turn("assistant", answer)]);
    let extra = chat.len().saturating_sub(CHAT_TURNS);
    chat.drain(..extra);
}

/// Forget the panel's chat: the next question starts a new one.
pub fn new_chat() { CHAT.lock().unwrap_or_else(|e| e.into_inner()).clear() }

/// Capture and ask on the caller's worker thread. The app never sends raw pixels to a webview.
pub fn ask(app: &AppHandle, id: u64, question: &str, transcript: &str) -> Result<String, String> {
    let question = validate_question(question)?;
    let _done = STATE.begin(id)?;

    // Resolve configuration and its existing secret route before capturing anything.
    let settings = app.state::<AppState>().settings();
    let server = ask_ai::server(&settings).map_err(|_| {
        "Ask AI needs a chat server with a vision model: Settings → AI.".to_string()
    })?;

    if transcript.chars().count() > 20_000 {
        return Err("The conversation transcript is too long.".into());
    }
    let image = screen_image(app, id).ok();
    STATE.ensure_current(id)?;
    let earlier = CHAT.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let answer = ask_ai::stream_context(&server, &earlier, question, transcript, image.as_deref(),
        || STATE.ensure_current(id),
        |text| { let _ = app.emit_to("assistant", "assistant-answer-delta", (id, text)); })?;
    STATE.ensure_current(id)?;
    remember(&mut CHAT.lock().unwrap_or_else(|e| e.into_inner()), question, &answer);
    Ok(bound_answer(&answer))
}

fn screen_image(app: &AppHandle, id: u64) -> Result<String, String> {
    let dir = settings::support_dir().join(TMP_DIR);
    prepare_tmp_dir(&dir)
        .map_err(|_| "Could not create private assistant temporary storage.".to_string())?;
    let files = TempFiles::create(&dir)
        .map_err(|_| "Could not create private assistant temporary files.".to_string())?;

    // Exactly one explicit-Ask capture, directly through sys, with none of capture::finish_shot's
    // gallery, clipboard, editor, share, notification, or last-capture side effects.
    let screen = capture::monitor_rect(app)
        .ok_or_else(|| "Could not find the active display.".to_string())?;
    capture_display(app, screen, files.raw())?;
    STATE.ensure_current(id)?;

    sys::assistant_jpeg(files.raw(), files.scaled())
        .map_err(|_| "Could not prepare the screenshot for Ask.".to_string())?;
    check_private_image(files.scaled())
        .map_err(|_| "Could not prepare the screenshot for Ask.".to_string())?;
    STATE.ensure_current(id)?;

    let jpeg = fs::read(files.scaled())
        .map_err(|_| "Could not read the prepared screenshot.".to_string())?;
    Ok(format!(
        "data:image/jpeg;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(jpeg)
    ))
}

fn validate_question(question: &str) -> Result<&str, String> {
    let question = question.trim();
    if question.is_empty() {
        return Err("The question is empty.".into());
    }
    if question.chars().count() > MAX_QUESTION_CHARS {
        return Err("The question is too long (20,000 characters maximum).".into());
    }
    Ok(question)
}

fn capture_display(app: &AppHandle, screen: Rect, raw: &Path) -> Result<(), String> {
    // The assistant asks about one display. A backend that can only grab the whole desktop would
    // send other monitors (and this window on Linux) to the provider, so refuse instead of guessing.
    if !sys::assistant_capture_honors_rect() {
        return Err(
            "Ask about the screen is unavailable on this desktop: Caprec cannot capture only the \
             active display here."
                .to_string(),
        );
    }
    let scale = capture::scale_at(app, screen);
    sys::screenshot(&Shot::FullScreen, Some(screen), scale, raw);
    check_private_image(raw)
        .map_err(|_| format!("Could not capture the active display. {}", sys::SCREEN_HINT))
}

/// Bound by Unicode scalar values, never splitting a UTF-8 sequence. The suffix is included in the
/// 100,000-character total so the renderer has a hard bound as well as a visible truncation marker.
fn bound_answer(answer: &str) -> String {
    if answer.chars().count() <= MAX_ANSWER_CHARS {
        return answer.into();
    }
    let keep = MAX_ANSWER_CHARS - TRUNCATION_SUFFIX.chars().count();
    let mut bounded: String = answer.chars().take(keep).collect();
    bounded.push_str(TRUNCATION_SUFFIX);
    bounded
}

fn prepare_tmp_dir(dir: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true).mode(0o700).create(dir)?;
    let metadata = fs::symlink_metadata(dir)?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(io::Error::other(
            "assistant temporary path is not a private directory",
        ));
    }
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
}

fn create_private_file(path: &Path) -> io::Result<()> {
    let file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    if let Err(error) = file.set_permissions(fs::Permissions::from_mode(0o600)) {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(error);
    }
    Ok(())
}

fn check_private_image(path: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if metadata.file_type().is_symlink() || !metadata.is_file() || metadata.len() == 0 {
        return Err(io::Error::other("assistant image was not written"));
    }
    // A platform tool should truncate our pre-created file, but enforce 0600 even if it replaced it.
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
}

/// Owns both paths from pre-creation onward. Early errors, cancellation, provider failures, and
/// success all unwind through this guard; a process crash is covered by `clean_tmp` next launch.
struct TempFiles {
    files: Vec<PathBuf>,
}

impl TempFiles {
    fn create(dir: &Path) -> io::Result<Self> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let serial = NEXT_FILE.fetch_add(1, Ordering::Relaxed);
        let stem = format!("{TEMP_PREFIX}{}-{nanos}-{serial}", std::process::id());
        Self::with_stem(dir, &stem)
    }

    fn with_stem(dir: &Path, stem: &str) -> io::Result<Self> {
        let mut guard = Self { files: vec![] };
        for extension in ["png", "jpg"] {
            let path = dir.join(format!("{stem}.{extension}"));
            if let Err(error) = create_private_file(&path) {
                // If a later create_new fails (for example, a name collision on the JPEG),
                // remove any earlier file created for this request before returning.
                drop(guard);
                return Err(error);
            }
            guard.files.push(path);
        }
        Ok(guard)
    }

    fn raw(&self) -> &Path {
        &self.files[0]
    }

    fn scaled(&self) -> &Path {
        &self.files[1]
    }
}

impl Drop for TempFiles {
    fn drop(&mut self) {
        for path in &self.files {
            let _ = fs::remove_file(path);
        }
    }
}

fn clean_tmp_at(dir: &Path) {
    // Startup cleanup runs before any Ask, without `prepare_tmp_dir`: validate the path itself so a
    // symlinked `assistant-tmp` can never make this delete matching files somewhere else.
    let Ok(metadata) = fs::symlink_metadata(dir) else { return };
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return;
    }
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if !kind.is_file() {
            continue;
        }
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if name.starts_with(TEMP_PREFIX) && (name.ends_with(".png") || name.ends_with(".jpg")) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chat_keeps_the_last_turns_in_order() {
        let mut chat = vec![];
        for i in 0..15 { remember(&mut chat, &format!("q{i}"), &"a".repeat(CHAT_CHARS + 5)); }
        assert_eq!(chat.len(), CHAT_TURNS);
        assert_eq!((chat[0].role.as_str(), chat[0].content.as_str()), ("user", "q5"), "whole pairs go, the oldest first");
        assert_eq!((chat[19].role.as_str(), chat[19].content.chars().count()), ("assistant", CHAT_CHARS));
    }

    fn test_dir(name: &str) -> PathBuf {
        let serial = NEXT_FILE.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "caprec-assistant-test-{name}-{}-{serial}",
            std::process::id()
        ))
    }

    #[test]
    fn rejects_empty_and_oversized_questions_by_characters() {
        assert!(validate_question(" \n\t ").is_err());
        assert_eq!(
            validate_question("  What is shown?  ").unwrap(),
            "What is shown?"
        );
        assert!(validate_question(&"é".repeat(MAX_QUESTION_CHARS)).is_ok());
        assert!(validate_question(&"é".repeat(MAX_QUESTION_CHARS + 1)).is_err());
    }

    #[test]
    fn answer_bound_includes_suffix_and_preserves_utf8() {
        let short = "A plain answer.";
        assert_eq!(bound_answer(short), short);
        let exact = "x".repeat(MAX_ANSWER_CHARS);
        assert_eq!(bound_answer(&exact), exact);

        let bounded = bound_answer(&"é".repeat(MAX_ANSWER_CHARS + 100));
        assert_eq!(bounded.chars().count(), MAX_ANSWER_CHARS);
        assert!(bounded.ends_with(TRUNCATION_SUFFIX));
        let keep = MAX_ANSWER_CHARS - TRUNCATION_SUFFIX.chars().count();
        assert_eq!(
            bounded.chars().take(keep).collect::<String>(),
            "é".repeat(keep)
        );
    }

    #[test]
    fn cancel_does_not_release_busy_or_allow_overlap() {
        let state = RequestState::new();
        let done = state.begin(1).unwrap();
        assert!(state.begin(2).is_err());

        state.cancel(1);
        assert!(state.busy.load(Ordering::SeqCst));
        assert!(state.begin(2).is_err());
        assert_eq!(state.ensure_current(1).unwrap_err(), CANCELLED);

        drop(done);
        assert!(!state.busy.load(Ordering::SeqCst));
        let next = state.begin(2).unwrap();
        assert!(state.ensure_current(2).is_ok());
        drop(next);
    }

    #[test]
    fn a_cancel_that_arrives_before_its_ask_still_rejects_it() {
        let state = RequestState::new();
        // Cancel can run before the Ask command reaches native code; the shared id makes that win.
        state.cancel(7);
        assert_eq!(state.begin(7).err().unwrap(), CANCELLED);
        assert!(!state.busy.load(Ordering::SeqCst), "a rejected ask must not hold the slot");

        // Cancelling one request never blocks a later, different one.
        let done = state.begin(8).unwrap();
        assert!(state.ensure_current(8).is_ok());
        drop(done);
        assert!(state.begin(0).is_err());
    }

    #[test]
    fn temp_files_are_private_unique_and_deleted_on_drop() {
        let dir = test_dir("permissions");
        prepare_tmp_dir(&dir).unwrap();
        assert_eq!(
            fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
            0o700
        );

        let first = TempFiles::create(&dir).unwrap();
        let raw = first.raw().to_path_buf();
        let scaled = first.scaled().to_path_buf();
        for path in [&raw, &scaled] {
            assert_eq!(
                fs::metadata(path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let second = TempFiles::create(&dir).unwrap();
        assert_ne!(first.raw(), second.raw());
        assert_ne!(first.scaled(), second.scaled());

        drop(first);
        assert!(!raw.exists());
        assert!(!scaled.exists());
        let second_raw = second.raw().to_path_buf();
        let second_scaled = second.scaled().to_path_buf();
        drop(second);
        assert!(!second_raw.exists());
        assert!(!second_scaled.exists());
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn partial_temp_creation_also_cleans_up() {
        let dir = test_dir("partial");
        prepare_tmp_dir(&dir).unwrap();
        let stem = "caprec-assistant-collision";
        let existing = dir.join(format!("{stem}.jpg"));
        fs::write(&existing, b"keep").unwrap();

        assert!(TempFiles::with_stem(&dir, stem).is_err());
        assert!(!dir.join(format!("{stem}.png")).exists());
        assert_eq!(fs::read(&existing).unwrap(), b"keep");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn failed_second_file_creation_cleans_the_first_file() {
        let dir = test_dir("second-file-failure");
        prepare_tmp_dir(&dir).unwrap();
        let stem = "caprec-assistant-second-file-failure";
        let existing = dir.join(format!("{stem}.jpg"));
        fs::write(&existing, b"keep").unwrap();

        assert!(TempFiles::with_stem(&dir, stem).is_err());
        assert!(!dir.join(format!("{stem}.png")).exists());
        assert_eq!(fs::read(&existing).unwrap(), b"keep");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn stale_cleanup_removes_only_assistant_images() {
        let dir = test_dir("stale");
        prepare_tmp_dir(&dir).unwrap();
        let files = TempFiles::create(&dir).unwrap();
        let raw = files.raw().to_path_buf();
        let scaled = files.scaled().to_path_buf();
        std::mem::forget(files); // Simulate files left by process termination.

        let unrelated = dir.join("unrelated.txt");
        let lookalike = dir.join("caprec-assistant-notes.txt");
        fs::write(&unrelated, b"keep").unwrap();
        fs::write(&lookalike, b"keep").unwrap();
        clean_tmp_at(&dir);

        assert!(!raw.exists());
        assert!(!scaled.exists());
        assert!(unrelated.exists());
        assert!(lookalike.exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn stale_cleanup_does_not_follow_a_symlinked_directory() {
        let base = test_dir("symlink");
        fs::create_dir_all(&base).unwrap();
        let target = base.join("elsewhere");
        fs::create_dir(&target).unwrap();
        let kept = target.join("caprec-assistant-123.png");
        fs::write(&kept, b"keep").unwrap();

        let link = base.join(TMP_DIR);
        std::os::unix::fs::symlink(&target, &link).unwrap();
        clean_tmp_at(&link);

        assert!(kept.exists(), "cleanup followed a symlink out of its directory");
        fs::remove_dir_all(base).unwrap();
    }
}
