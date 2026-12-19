//! Live microphone level for the recording controls and the dictation pill. A second, tiny ffmpeg
//! reads the same microphone (macOS and PulseAudio/PipeWire let several readers share an input) as 8 kHz mono samples;
//! every 100 ms the peak is sent to one window as `mic-level` in dB (about -60 = silence, 0 = max).

use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::thread;

use tauri::{AppHandle, Emitter};

use crate::capture::{ffmpeg_bin, Mic};

pub struct Meter(Child);

impl Drop for Meter {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// `gain_db` is the mic boost from Settings, so the meter shows what will be recorded.
pub fn start(app: &AppHandle, mic: Option<&Mic>, gain_db: f64, window: &'static str) -> Option<Meter> {
    let mut cmd = Command::new(ffmpeg_bin());
    cmd.args(["-hide_banner", "-v", "error"]).args(crate::sys::mic_input(mic));
    if let Some(g) = crate::capture::gain_filter(gain_db) { cmd.args(["-af", &g]); }
    let mut child = cmd.args(["-ac", "1", "-ar", "8000", "-f", "s16le", "-"])
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn().ok()?;
    let mut out = child.stdout.take()?;
    let app = app.clone();
    thread::spawn(move || {
        let mut buf = [0u8; 1600]; // 800 samples = 100 ms
        while out.read_exact(&mut buf).is_ok() {
            let _ = app.emit_to(window, "mic-level", peak_db(&buf));
        }
    });
    Some(Meter(child))
}

/// Peak of little-endian 16-bit samples in dBFS, floored at -90.
fn peak_db(pcm: &[u8]) -> f64 {
    let peak = pcm.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b).unsigned_abs()).max().unwrap_or(0);
    if peak == 0 { -90.0 } else { (20.0 * (f64::from(peak) / 32768.0).log10()).max(-90.0) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn peaks() {
        assert_eq!(super::peak_db(&[0, 0, 0, 0]), -90.0);
        let full = i16::MIN.to_le_bytes();
        assert!(super::peak_db(&[0, 0, full[0], full[1]]).abs() < 0.01);
        let half = 16384i16.to_le_bytes();
        assert!((super::peak_db(&half) + 6.02).abs() < 0.01);
    }
}
