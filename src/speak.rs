//! Read aloud: select text anywhere, press the shortcut, and an OpenAI-compatible text-to-speech
//! server (edge-tts, …) speaks it. Press the shortcut again to stop.

use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use std::{fs, thread};

use tauri::{AppHandle, Manager};

use crate::capture::notify;
use crate::dictate::{agent, endpoint, server_error};
use crate::{settings::Settings, sys, AppState};

/// The usual per-request limit of OpenAI-compatible speech servers; a page at a time is plenty.
const MAX_CHARS: usize = 4096;

static PLAYER: Mutex<Option<Child>> = Mutex::new(None);
static FETCHING: AtomicBool = AtomicBool::new(false);

pub fn on_shortcut(app: &AppHandle) {
    if stop() { return }
    let s = app.state::<AppState>().settings();
    if s.endpoint(crate::settings::Job::Tts).is_none() {
        notify("Read aloud needs an AI provider: add your API key in Settings → AI");
        crate::ui::open_settings(app);
        return;
    }
    if FETCHING.swap(true, Ordering::SeqCst) { return } // already fetching speech for a selection
    thread::spawn(move || {
        let text = sys::selected_text();
        let result = text.and_then(|t| say(&s, &t));
        FETCHING.store(false, Ordering::SeqCst);
        if let Err(e) = result { notify(&format!("Read aloud: {e}")) }
    });
}

/// Stop what is playing; true if something was.
pub fn stop() -> bool {
    let Some(mut c) = PLAYER.lock().unwrap().take() else { return false };
    let _ = c.kill();
    let _ = c.wait();
    true
}

/// Speak `text` with the server in Settings, and wait until it has finished (or was stopped).
pub fn say(s: &Settings, text: &str) -> Result<(), String> {
    let input: String = text.chars().take(MAX_CHARS).collect();
    if input.len() < text.len() { notify("Read aloud: only the first 4,096 characters are read") }
    let audio = synthesize(s, &input)?;
    let file = crate::settings::private_tmp_file("speech", ".mp3")?;
    fs::write(&file, audio).map_err(|e| e.to_string())?;
    stop();
    let child = sys::player(&file).map_err(|e| format!("could not play the speech: {e}"))?;
    *PLAYER.lock().unwrap() = Some(child);
    loop {
        thread::sleep(Duration::from_millis(100));
        let mut g = PLAYER.lock().unwrap();
        let Some(c) = g.as_mut() else { break }; // stopped
        if matches!(c.try_wait(), Ok(None)) { continue }
        g.take();
        break;
    }
    let _ = fs::remove_file(&file);
    Ok(())
}

fn synthesize(s: &Settings, input: &str) -> Result<Vec<u8>, String> {
    let e = s.endpoint(crate::settings::Job::Tts).ok_or("Read aloud needs an AI provider: Settings → AI")?;
    crate::network::validate_speech_url(&e.url)?;
    let mut body = serde_json::json!({ "model": e.model, "input": input, "response_format": "mp3" });
    // OpenAI requires a voice; a server of the job's own may have a default of its own.
    match s.tts_voice.trim() {
        "" if s.tts_url.trim().is_empty() => body["voice"] = "alloy".into(),
        "" => {}
        v => body["voice"] = v.into(),
    }
    let mut req = agent().post(&endpoint(&e.url, "audio/speech")).header("content-type", "application/json");
    if let Some(k) = e.key { req = req.header("authorization", &format!("Bearer {k}")); }
    let resp = req.send(body.to_string()).map_err(|e| format!("could not reach the server: {e}"))?;
    let status = resp.status().as_u16();
    let mut body = resp.into_body();
    if status != 200 { return Err(server_error(status, &body.read_to_string().unwrap_or_default())) }
    let audio = body.with_config().limit(50 << 20).read_to_vec().map_err(|e| e.to_string())?;
    if audio.is_empty() { return Err("the server sent no audio".into()) }
    Ok(audio)
}

#[cfg(test)]
mod tests {
    /// Live: `CAPREC_TTS_URL=http://localhost:5051/v1 CAPREC_TTS_KEY=… cargo test -- --ignored live_tts`
    #[test]
    #[ignore]
    fn live_tts() {
        let url = std::env::var("CAPREC_TTS_URL").expect("CAPREC_TTS_URL");
        crate::network::validate_speech_url(&url).unwrap();
        let key = std::env::var("CAPREC_TTS_KEY").expect("CAPREC_TTS_KEY");
        let req = super::agent().post(&super::endpoint(&url, "audio/speech"))
            .header("authorization", &format!("Bearer {key}")).header("content-type", "application/json");
        let resp = req.send(r#"{"model":"tts-1","voice":"alloy","input":"caprec test"}"#).unwrap();
        assert_eq!(resp.status().as_u16(), 200);
    }
}
