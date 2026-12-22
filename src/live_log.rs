//! A debug log of what Live saw, decided and did: one file per session in `live-logs/` of Caprec's
//! support folder, readable only by you, the newest 20 kept. Screen text and typed text are cut
//! short; screenshots are never written. Off with "Live keeps a debug log" in Settings.

use std::fs::{self, File};
use std::io::Write;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const KEEP: usize = 20;
const LINE_CHARS: usize = 1500;

static FILE: Mutex<Option<File>> = Mutex::new(None);

pub fn dir() -> std::path::PathBuf { crate::settings::support_dir().join("live-logs") }

/// Open this session's file and write its first line. Does nothing (and `line` stays silent) when `on` is false.
pub fn begin(on: bool, header: &str) {
    let mut slot = FILE.lock().unwrap_or_else(|e| e.into_inner());
    *slot = None;
    if !on { return }
    let dir = dir();
    let Ok(()) = fs::create_dir_all(&dir) else { return };
    let mut old: Vec<_> = fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    old.sort();
    for path in old.iter().take(old.len().saturating_sub(KEEP - 1)) { let _ = fs::remove_file(path); }
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let path = dir.join(format!("live-{secs}.log"));
    let file = {
        use std::os::unix::fs::OpenOptionsExt;
        fs::OpenOptions::new().create_new(true).append(true).mode(0o600).open(&path).ok()
    };
    *slot = file;
    drop(slot);
    line("session", header);
}

/// One timestamped line: `HH:MM:SS.mmm kind text`.
pub fn line(kind: &str, text: &str) {
    let mut slot = FILE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(file) = slot.as_mut() else { return };
    let ms = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let day = (ms / 1000 % 86_400) as u64;
    let one: String = text.chars().map(|c| if c == '\n' || c == '\r' { '⏎' } else { c }).take(LINE_CHARS).collect();
    let _ = writeln!(file, "{:02}:{:02}:{:02}.{:03} {kind:<8} {one}", day / 3600, day / 60 % 60, day % 60, ms % 1000);
}

pub fn end() { *FILE.lock().unwrap_or_else(|e| e.into_inner()) = None; }

#[cfg(test)]
mod tests {
    #[test]
    fn line_is_single_and_bounded() {
        let dir = std::env::temp_dir().join(format!("caprec-livelog-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.log");
        *super::FILE.lock().unwrap() = Some(std::fs::File::create(&path).unwrap());
        super::line("act", &format!("a\nb{}", "x".repeat(5000)));
        super::end();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().count(), 1);
        assert!(text.contains("a⏎b") && text.len() < 1700);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
