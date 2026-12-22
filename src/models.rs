//! Which models a provider offers. The names below are only the starting choice for each job;
//! Settings reads the provider's own list and moves off a name the key cannot use.

use std::collections::BTreeSet;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::settings::{Settings, on_this_computer, same_server, secret};

/// Assistant, Ask AI and dictation clean-up.
pub const CHAT: &str = "gpt-5.4-mini";
/// Live control, and any job on a ChatGPT plan whose model list cannot be read.
pub const LIVE: &str = "gpt-6.3-astra";
pub const STT: &str = "gpt-4o-mini-transcribe";
pub const TTS: &str = "gpt-4o-mini-tts";

#[derive(Serialize)]
pub struct Defaults { chat: &'static str, live: &'static str, stt: &'static str, tts: &'static str }
pub const DEFAULTS: Defaults = Defaults { chat: CHAT, live: LIVE, stt: STT, tts: TTS };

/// Live needs the same kind of model as chat.
#[derive(Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Kind { Chat, Stt, Tts }

/// A job's model as it stands in Settings.
#[derive(Deserialize)]
pub struct Want { kind: Kind, model: String }

#[derive(Serialize, Deserialize, Debug, PartialEq, Clone)]
pub struct Voice {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Voices offered by an OpenAI-compatible speech server. Servers differ (edge-tts serves
/// `<root>/audio/voices`, others `/v1/audio/voices` or `/voices`), so each is tried in turn;
/// a server with no voice endpoint returns an error and the UI keeps its short built-in list.
pub fn voices(s: &Settings, url: &str, key: &str) -> Result<Vec<Voice>, String> {
    let (target, key): (String, Option<String>) = if url.trim().is_empty() {
        match s.endpoint(crate::settings::Job::Tts) {
            Some(e) => (e.url, e.key),
            None => return Ok(vec![]),
        }
    } else {
        let u = url.trim().to_string();
        let k = key_for(&u, key, &s.tts_url, || secret("tts_api_key"));
        (u, k)
    };
    crate::network::validate_speech_url(&target)?;
    let base = target.trim().trim_end_matches('/');
    let mut roots = vec![base.to_string()];
    if let Some(root) = base.strip_suffix("/v1") { roots.push(root.to_string()); }
    let mut urls = vec![];
    for root in roots {
        for suffix in ["/audio/voices", "/voices"] {
            let u = format!("{root}{suffix}");
            if !urls.contains(&u) { urls.push(u); }
        }
    }
    let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).max_redirects(0)
        .timeout_global(Some(Duration::from_secs(4))).build().into();
    let mut last = "no voice list".to_string();
    for u in urls {
        let mut req = agent.get(&u);
        if let Some(k) = key.as_deref() { req = req.header("authorization", &format!("Bearer {k}")); }
        match crate::dictate::read(req.call()) {
            Ok(v) => {
                let found = parse_voices(&v);
                if !found.is_empty() { return Ok(found) }
                last = "empty voice list".into();
            }
            Err(e) => last = e,
        }
    }
    Err(format!("no voice list from the speech server ({last})"))
}

fn parse_voices(v: &Value) -> Vec<Voice> {
    let list = [&v["voices"], &v["data"], v].into_iter().find_map(Value::as_array);
    let mut out: Vec<Voice> = vec![];
    for item in list.into_iter().flatten() {
        let (id, name) = if let Some(s) = item.as_str() {
            (s.trim().to_string(), None)
        } else {
            let Some(id) = item["id"].as_str().or_else(|| item["voice"].as_str()).or_else(|| item["name"].as_str()) else { continue };
            let name = item["name"].as_str().filter(|n| *n != id).map(str::to_string);
            (id.trim().to_string(), name)
        };
        if !id.is_empty() && !out.iter().any(|o| o.id == id) { out.push(Voice { id, name }); }
    }
    out
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Found {
    /// Names to offer for this job, newest first.
    choices: Vec<String>,
    available: bool,
    /// The closest model to switch to when the wanted one is not available.
    best: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
struct Model { id: String, created: u64 }

/// Ask the provider `which` ("ai", or a job with its own server) for its models and compare them
/// with what Settings wants. An empty `key` means the saved one, which only ever goes to the server
/// it was saved for. Empty when there is no key to ask with.
pub fn check(s: &Settings, which: &str, url: &str, key: &str, wants: &[Want]) -> Result<Vec<Found>, String> {
    let saved_url = match which {
        "ai" => &s.ai_url, "ask" => &s.ask_url, "llm" => &s.llm_url, "live" => &s.live_url,
        "stt" => &s.stt_url, "tts" => &s.tts_url, _ => return Err("unknown provider".into()),
    };
    let key = key_for(url, key, saved_url, || secret(&format!("{which}_api_key")));
    if url.trim().is_empty() || (key.is_none() && !on_this_computer(url)) { return Ok(vec![]) }
    if matches!(which, "stt" | "tts") { crate::network::validate_speech_url(url)? } else { crate::network::validate_url(url)? }
    let all = fetch(url, key.as_deref())?;
    if all.is_empty() { return Err("the server's model list is empty".into()) }
    Ok(wants.iter().map(|w| find(&all, w.kind, w.model.trim())).collect())
}

fn key_for(url: &str, typed: &str, saved_url: &str, saved: impl Fn() -> Option<String>) -> Option<String> {
    let typed = typed.trim();
    if !typed.is_empty() { return Some(typed.into()) }
    if same_server(url, saved_url) { saved() } else { None }
}

fn fetch(url: &str, key: Option<&str>) -> Result<Vec<Model>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).max_redirects(0)
        .timeout_global(Some(Duration::from_secs(8))).build().into();
    let root = url.trim().trim_end_matches('/').trim_end_matches("/models");
    // Gemini's own API (not its OpenAI-compatible one) has another key header, and pages of 50.
    let gemini = root.contains("://generativelanguage.googleapis.com") && !root.ends_with("/openai");
    let mut req = agent.get(format!("{root}/models{}", if gemini { "?pageSize=1000" } else { "" }));
    if let Some(k) = key {
        req = if gemini { req.header("x-goog-api-key", k) } else { req.header("authorization", &format!("Bearer {k}")) };
    }
    Ok(parse(&crate::dictate::read(req.call())?))
}

/// OpenAI's `{"data":[{"id","created"}]}`, the same list bare, or Gemini's `{"models":[{"name"}]}`.
fn parse(v: &Value) -> Vec<Model> {
    let list = [&v["data"], &v["models"], v].into_iter().find_map(Value::as_array);
    let mut all: Vec<Model> = list.into_iter().flatten().filter_map(|m| {
        let id = m["id"].as_str().or(m["name"].as_str())?;
        Some(Model { id: id.strip_prefix("models/").unwrap_or(id).into(), created: m["created"].as_u64().unwrap_or(0) })
    }).collect();
    all.sort_by_key(|m| std::cmp::Reverse(m.created)); // stable: without dates the server's order stays
    all
}

/// Providers list names, not abilities, so the job is read from the name.
fn kind(id: &str) -> Option<Kind> {
    let id = id.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| id.contains(w));
    if has(&["realtime", "gpt-live", "diarize", "embed", "moderation", "image", "dall-e", "sora", "veo", "3.5-turbo-instruct",
        "davinci", "babbage", "deep-research", "rerank", "guard"]) { return None }
    if has(&["transcribe", "whisper"]) { return Some(Kind::Stt) }
    if has(&["tts"]) { return Some(Kind::Tts) }
    if has(&["audio"]) { return None }
    Some(Kind::Chat)
}

fn find(all: &[Model], want: Kind, model: &str) -> Found {
    let fits: Vec<&Model> = all.iter().filter(|m| kind(&m.id) == Some(want)).collect();
    // Ollama lists "llama3" as "llama3:latest".
    let available = !model.is_empty() && all.iter().any(|m| m.id == model || m.id.strip_suffix(":latest") == Some(model));
    let best = if available { None } else { closest(&fits, want, model) };
    // Names we do not recognise (a speech server's own model): offer the whole list.
    let choices = if fits.is_empty() { all.iter().collect() } else { fits };
    Found { choices: choices.into_iter().map(|m| m.id.clone()).collect(), available, best }
}

/// Same size first (a mini is not swapped for a costlier model when another mini exists), then the
/// most words in common, then the plainest name, then the newest.
fn closest(fits: &[&Model], want: Kind, model: &str) -> Option<String> {
    const SIZES: [&str; 8] = ["mini", "nano", "lite", "flash", "turbo", "pro", "max", "codex"];
    let words = |id: &str| id.to_ascii_lowercase().split(['-', '/', ':', '_']).filter(|w| !w.is_empty())
        .map(String::from).collect::<BTreeSet<_>>();
    let sizes = |w: &BTreeSet<String>| SIZES.map(|s| w.contains(s));
    let wanted = words(model);
    let (shared, best) = fits.iter().rev().map(|m| {
        let w = words(&m.id);
        let shared = w.intersection(&wanted).count();
        ((sizes(&w) == sizes(&wanted), shared, std::cmp::Reverse(w.len()), m.created), shared, m)
    }).max_by_key(|(score, ..)| *score).map(|(_, shared, m)| (shared, m))?;
    // A chat model with nothing in common is a guess about price and ability: leave it to the user.
    (want != Kind::Chat || shared > 0 || fits.len() == 1).then(|| best.id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn models(ids: &[&str]) -> Vec<Model> {
        ids.iter().enumerate().map(|(i, id)| Model { id: id.to_string(), created: 1000 - i as u64 }).collect()
    }
    fn best(ids: &[&str], kind: Kind, want: &str) -> Option<String> { find(&models(ids), kind, want).best }

    #[test]
    fn reads_each_list_shape_newest_first() {
        let ids = |v| parse(&v).into_iter().map(|m| m.id).collect::<Vec<_>>();
        assert_eq!(ids(json!({ "data": [{ "id": "old", "created": 1 }, { "id": "new", "created": 2 }] })), ["new", "old"]);
        assert_eq!(ids(json!([{ "id": "a" }, { "id": "b" }])), ["a", "b"]);
        assert_eq!(ids(json!({ "models": [{ "name": "models/gemini-x" }] })), ["gemini-x"]);
        assert!(ids(json!({ "error": "no" })).is_empty());
    }

    #[test]
    fn reads_voice_lists_in_their_shapes() {
        let v = |j| parse_voices(&j);
        assert_eq!(v(json!({ "voices": [{ "id": "alloy", "name": "en-US-JennyNeural" }, { "id": "nova", "name": "en-US-AriaNeural" }] })),
            vec![Voice { id: "alloy".into(), name: Some("en-US-JennyNeural".into()) }, Voice { id: "nova".into(), name: Some("en-US-AriaNeural".into()) }]);
        assert_eq!(v(json!({ "voices": ["af_heart", "af_bella"] })).iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), ["af_heart", "af_bella"]);
        assert_eq!(v(json!({ "data": [{ "id": "alloy" }, { "id": "alloy" }] })), vec![Voice { id: "alloy".into(), name: None }]);
        assert!(v(json!({ "error": "not found" })).is_empty());
    }

    #[test]
    fn each_job_is_offered_its_own_kind() {
        let all = models(&["gpt-5.5", "gpt-realtime-2", "gpt-live-1.2", "gpt-live-transcribe", "gpt-4o-transcribe", "gpt-4o-transcribe-diarize", "whisper-1",
            "tts-1", "gpt-image-2", "text-embedding-3-small", "gpt-audio"]);
        assert_eq!(find(&all, Kind::Chat, "gpt-5.5"), Found { choices: vec!["gpt-5.5".into()], available: true, best: None });
        assert_eq!(find(&all, Kind::Stt, "").choices, ["gpt-4o-transcribe", "whisper-1"]);
        assert_eq!(find(&all, Kind::Tts, "").choices, ["tts-1"]);
        assert_eq!(find(&models(&["phonon-2"]), Kind::Stt, "phonon-2"), Found { choices: vec!["phonon-2".into()], available: true, best: None });
        assert!(find(&models(&["llama3:latest"]), Kind::Chat, "llama3").available);
    }

    #[test]
    fn a_missing_model_moves_to_the_closest() {
        let list = ["gpt-6.4-pro", "gpt-6.4", "gpt-5.5-mini-2026-03-05", "gpt-5.5-mini", "gpt-5.4", "gpt-6.2-astra"];
        assert_eq!(best(&list, Kind::Chat, CHAT).as_deref(), Some("gpt-5.5-mini"));
        assert_eq!(best(&list, Kind::Chat, LIVE).as_deref(), Some("gpt-6.2-astra"));
        assert_eq!(best(&["whisper-large-v3", "llama-4"], Kind::Stt, STT).as_deref(), Some("whisper-large-v3"));
        assert_eq!(best(&["llama-4", "qwen-4"], Kind::Chat, CHAT), None, "nothing in common: the user chooses");
        assert_eq!(best(&["llama-4"], Kind::Chat, CHAT).as_deref(), Some("llama-4"));
        assert_eq!(best(&["llama-4"], Kind::Tts, TTS), None);
    }

    #[test]
    fn a_saved_key_only_goes_to_its_own_server() {
        let saved = || Some("saved".to_string());
        assert_eq!(key_for("https://a.com/v1/", "", "https://a.com/v1", saved).as_deref(), Some("saved"));
        assert_eq!(key_for("https://b.com/v1", "", "https://a.com/v1", saved), None);
        assert_eq!(key_for("https://b.com/v1", " typed ", "https://a.com/v1", saved).as_deref(), Some("typed"));
    }

    /// `CAPREC_MODELS_URL=https://api.openai.com/v1 CAPREC_MODELS_KEY=… cargo test -- --ignored live_models --nocapture`
    #[test]
    #[ignore]
    fn live_models() {
        let all = fetch(&std::env::var("CAPREC_MODELS_URL").unwrap(), std::env::var("CAPREC_MODELS_KEY").ok().as_deref()).unwrap();
        for (k, m) in [(Kind::Chat, CHAT), (Kind::Chat, LIVE), (Kind::Stt, STT), (Kind::Tts, TTS), (Kind::Chat, "gpt-5.0-mini"), (Kind::Chat, "gpt-6.9-astra")] {
            println!("{m}: {:?}", find(&all, k, m));
        }
    }
}
