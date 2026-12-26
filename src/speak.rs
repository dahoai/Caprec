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

const NEEDS_VOICE: &str = "Read aloud needs a voice: in Settings → Read aloud pick Supertonic (free, no key) and download it, or add an API key";

/// Speak with the voice on this computer: chosen, or downloaded with no server set up.
fn here(s: &Settings) -> bool {
    s.tts_local || (s.endpoint(crate::settings::Job::Tts).is_none() && crate::local_tts::is_install(&crate::local_tts::dir()))
}

/// There is something to speak with.
pub fn ready(s: &Settings) -> bool { here(s) || s.endpoint(crate::settings::Job::Tts).is_some() }

pub fn on_shortcut(app: &AppHandle) {
    if stop() { return }
    let s = app.state::<AppState>().settings();
    if !ready(&s) {
        notify(NEEDS_VOICE);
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

/// Set by `stop()`: ends the sentence in flight and the ones still to be fetched.
static CANCEL: AtomicBool = AtomicBool::new(false);

/// Stop what is playing or still being fetched; true if something was.
pub fn stop() -> bool {
    CANCEL.store(true, Ordering::SeqCst);
    let Some(mut c) = PLAYER.lock().unwrap().take() else { return false };
    let _ = c.kill();
    let _ = c.wait();
    true
}

/// Something is being fetched or played right now.
pub fn busy() -> bool {
    FETCHING.load(Ordering::SeqCst) || PLAYER.lock().unwrap().is_some()
}

/// Speak in the background (Live's replies). The microphone only hears "stop" while `busy()`.
pub fn say_in_background(s: Settings, text: String) {
    stop(); // a newer reply replaces one still being read
    FETCHING.store(true, Ordering::SeqCst);
    thread::spawn(move || {
        let result = say(&s, &text);
        FETCHING.store(false, Ordering::SeqCst);
        if let Err(e) = result { notify(&format!("Live could not speak: {e}")) }
    });
}

/// Wake an idle speech server so the first reply is not the slow one (a cold edge-tts took 3.4 s).
pub fn warm_up(s: Settings) {
    if here(&s) { return }
    thread::spawn(move || { let _ = synthesize(&s, "Ready."); });
}

/// Sentences to speak one by one, so the first can play while the rest are still being made.
fn sentences(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut cur = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        cur.push(c);
        let end = matches!(c, '.' | '!' | '?' | '\n') && chars.peek().is_none_or(|n| n.is_whitespace());
        // Very short pieces ("Ok.", "1.") sound choppy alone: they join the next sentence.
        if end && cur.trim().chars().count() >= 25 {
            out.push(std::mem::take(&mut cur).trim().to_string());
        }
    }
    if !cur.trim().is_empty() { out.push(cur.trim().to_string()) }
    out
}

/// Speak `text` with the server in Settings, and wait until it has finished (or was stopped).
/// The next sentence is fetched while the current one plays.
pub fn say(s: &Settings, text: &str) -> Result<(), String> {
    let input: String = text.chars().take(MAX_CHARS).collect();
    if input.len() < text.len() { notify("Read aloud: only the first 4,096 characters are read") }
    CANCEL.store(false, Ordering::SeqCst);
    let (tx, rx) = std::sync::mpsc::sync_channel::<Result<std::path::PathBuf, String>>(1);
    let settings = s.clone();
    let producer = thread::spawn(move || {
        for part in sentences(&input) {
            if CANCEL.load(Ordering::SeqCst) { break }
            let file = synthesize(&settings, &part).and_then(|(audio, ext)| {
                let file = crate::settings::private_tmp_file("speech", &format!(".{ext}"))?;
                fs::write(&file, audio).map_err(|e| e.to_string())?;
                Ok(file)
            });
            let failed = file.is_err();
            if tx.send(file).is_err() || failed { break }
        }
    });
    let mut result = Ok(());
    for file in rx {
        let file = match file { Ok(f) => f, Err(e) => { result = Err(e); break } };
        if !CANCEL.load(Ordering::SeqCst) {
            match sys::player(&file) {
                Ok(child) => {
                    *PLAYER.lock().unwrap() = Some(child);
                    loop {
                        thread::sleep(Duration::from_millis(50));
                        let mut g = PLAYER.lock().unwrap();
                        let Some(c) = g.as_mut() else { break }; // stopped
                        if matches!(c.try_wait(), Ok(None)) { continue }
                        g.take();
                        break;
                    }
                }
                Err(e) => result = Err(format!("could not play the speech: {e}")),
            }
        }
        let _ = fs::remove_file(&file);
        if result.is_err() || CANCEL.load(Ordering::SeqCst) { break }
    }
    CANCEL.store(true, Ordering::SeqCst); // let the producer end if we left early
    let _ = producer.join();
    result
}

/// Audio bytes and the file extension the player should see.
fn synthesize(s: &Settings, input: &str) -> Result<(Vec<u8>, &'static str), String> {
    if here(s) {
        return crate::local_tts::synthesize(input, &s.tts_voice_local, &s.tts_lang_local).map(|wav| (wav, "wav"));
    }
    let e = s.endpoint(crate::settings::Job::Tts).ok_or(NEEDS_VOICE)?;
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
    Ok((audio, "mp3"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn sentences_split_and_short_ones_join() {
        let t = "Ok. I opened Notes and wrote hello for you. Anything else I can do? Version 1.5 works.";
        assert_eq!(super::sentences(t), ["Ok. I opened Notes and wrote hello for you.", "Anything else I can do? Version 1.5 works."]);
        assert_eq!(super::sentences("Hi"), ["Hi"]);
    }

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
