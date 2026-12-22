//! Local read aloud on this computer: Supertonic 3 (Supertone, OpenRAIL-M), a small CPU-only
//! multilingual voice (31 languages, 10 voices) run through sherpa-onnx's `sherpa-onnx-offline-tts`.
//! It downloads two pinned files from sherpa-onnx's GitHub releases only when the user asks,
//! checks both by size and SHA-256, and keeps only the named model files and runtime.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

const RELEASES: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/";
const MARKER: &str = "installed.txt";
static CANCEL: AtomicBool = AtomicBool::new(false);

struct Artifact {
    path: &'static str,
    size: u64,
    sha256: &'static str,
    keep: &'static [(&'static str, &'static str)],
}

#[cfg(target_os = "macos")]
const RUNTIME: Option<Artifact> = Some(Artifact {
    path: "v2.0.4/sherpa-onnx-v2.0.4-osx-universal2-shared.tar.bz2",
    size: 68_564_774,
    sha256: "b1bc569a86bedb086561a3545eade4516387938b76c5ad28bbff092e61812e2a",
    keep: &[
        ("sherpa-onnx-v2.0.4-osx-universal2-shared/bin/sherpa-onnx-offline-tts", "runtime/bin/sherpa-onnx-offline-tts"),
        ("sherpa-onnx-v2.0.4-osx-universal2-shared/lib/libonnxruntime.dylib", "runtime/lib/libonnxruntime.dylib"),
    ],
});
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const RUNTIME: Option<Artifact> = Some(Artifact {
    path: "v2.0.4/sherpa-onnx-v2.0.4-linux-x64-shared.tar.bz2",
    size: 45_551_496,
    sha256: "941e4d2617bd6cc7a57c0b5db13d1066cecaf1972c500e885bbfd754d441f4d0",
    keep: &[
        ("sherpa-onnx-v2.0.4-linux-x64-shared/bin/sherpa-onnx-offline-tts", "runtime/bin/sherpa-onnx-offline-tts"),
        ("sherpa-onnx-v2.0.4-linux-x64-shared/lib/libonnxruntime.so", "runtime/lib/libonnxruntime.so"),
    ],
});
#[cfg(not(any(target_os = "macos", all(target_os = "linux", target_arch = "x86_64"))))]
const RUNTIME: Option<Artifact> = None;

const MODEL: Artifact = Artifact {
    path: "tts-models/sherpa-onnx-supertonic-3-tts-int8-2026-05-11.tar.bz2",
    size: 128_774_318,
    sha256: "82fa96f91c4ef8abaae3a14a3f4153facf88bed821d1f7331cec2700f432c427",
    keep: &[
        ("sherpa-onnx-supertonic-3-tts-int8-2026-05-11/duration_predictor.int8.onnx", "model/duration_predictor.int8.onnx"),
        ("sherpa-onnx-supertonic-3-tts-int8-2026-05-11/text_encoder.int8.onnx", "model/text_encoder.int8.onnx"),
        ("sherpa-onnx-supertonic-3-tts-int8-2026-05-11/vector_estimator.int8.onnx", "model/vector_estimator.int8.onnx"),
        ("sherpa-onnx-supertonic-3-tts-int8-2026-05-11/vocoder.int8.onnx", "model/vocoder.int8.onnx"),
        ("sherpa-onnx-supertonic-3-tts-int8-2026-05-11/tts.json", "model/tts.json"),
        ("sherpa-onnx-supertonic-3-tts-int8-2026-05-11/unicode_indexer.bin", "model/unicode_indexer.bin"),
        ("sherpa-onnx-supertonic-3-tts-int8-2026-05-11/voice.bin", "model/voice.bin"),
        ("sherpa-onnx-supertonic-3-tts-int8-2026-05-11/LICENSE", "model/LICENSE"),
    ],
};

/// Supertonic 3 voices, in the order of the model's `voice.bin` (F1–F5, then M1–M5).
pub const VOICES: &[(&str, u32, &str)] = &[
    ("F1", 0, "Calm female"),
    ("F2", 1, "Bright female"),
    ("F3", 2, "Clear female"),
    ("F4", 3, "Confident female"),
    ("F5", 4, "Gentle female"),
    ("M1", 5, "Lively male"),
    ("M2", 6, "Deep male"),
    ("M3", 7, "Authoritative male"),
    ("M4", 8, "Soft male"),
    ("M5", 9, "Warm male"),
];

/// Languages Supertonic 3 speaks (`--lang` values).
pub const LANGS: &[(&str, &str)] = &[
    ("en", "English"), ("fr", "French"), ("es", "Spanish"), ("de", "German"), ("it", "Italian"),
    ("pt", "Portuguese"), ("nl", "Dutch"), ("pl", "Polish"), ("ru", "Russian"), ("uk", "Ukrainian"),
    ("bg", "Bulgarian"), ("cs", "Czech"), ("da", "Danish"), ("el", "Greek"), ("et", "Estonian"),
    ("fi", "Finnish"), ("hr", "Croatian"), ("hu", "Hungarian"), ("lt", "Lithuanian"), ("lv", "Latvian"),
    ("ro", "Romanian"), ("sk", "Slovak"), ("sl", "Slovenian"), ("sv", "Swedish"), ("tr", "Turkish"),
    ("vi", "Vietnamese"), ("ar", "Arabic"), ("hi", "Hindi"), ("ja", "Japanese"), ("ko", "Korean"),
    ("id", "Indonesian"),
];

const STOPWORDS: &[(&str, &[&str])] = &[
    ("en", &["the", "and", "is", "are", "was", "were", "of", "to", "in", "on", "for", "with", "that", "this", "these", "those", "it", "you", "not", "have", "has", "be", "do", "does", "what", "where", "how", "please", "yes", "no", "my", "your", "can", "will", "would", "should", "there", "here", "they", "we", "he", "she", "me", "at", "from", "but", "or", "if", "when", "about", "up", "out", "just", "like", "want", "need", "let", "open", "go"]),
    ("fr", &["le", "la", "les", "des", "une", "un", "et", "est", "je", "tu", "il", "elle", "nous", "vous", "ils", "elles", "ce", "cette", "ces", "pour", "avec", "dans", "sur", "pas", "que", "qui", "quoi", "mais", "ou", "où", "du", "au", "aux", "de", "ne", "se", "son", "sa", "mon", "ma", "mes", "votre", "vos", "leur", "leurs", "bien", "oui", "non", "merci", "suis", "sommes", "êtes", "sont", "être", "avoir", "fait", "faire", "plus", "tout", "tous", "peux", "veux", "faut", "comment", "allez", "aujourd", "hui", "compris", "pardon", "vas"]),
    ("es", &["el", "la", "los", "las", "un", "una", "unos", "unas", "de", "del", "que", "y", "en", "es", "son", "estoy", "está", "están", "por", "para", "con", "sin", "no", "se", "su", "sus", "mi", "mis", "tu", "tus", "nuestro", "esta", "este", "estos", "estas", "pero", "más", "donde", "cuando", "como", "cómo", "soy", "eres", "somos", "hola", "gracias", "favor", "puedes", "quiero", "estás"]),
    ("de", &["der", "die", "das", "den", "dem", "des", "ein", "eine", "einen", "einem", "einer", "und", "ist", "sind", "nicht", "mit", "für", "auf", "von", "zu", "im", "in", "sich", "ich", "du", "er", "sie", "es", "wir", "ihr", "haben", "hat", "habe", "werden", "wird", "wurde", "als", "auch", "aber", "oder", "wenn", "bitte", "danke", "wie", "was", "wo", "kann", "kannst", "möchte", "bin", "bist", "gut", "guten", "morgen", "geht", "ihnen", "ja", "nein"]),
    ("it", &["il", "lo", "la", "i", "gli", "le", "un", "uno", "una", "di", "del", "della", "dei", "delle", "che", "e", "è", "sono", "sei", "siamo", "siete", "per", "con", "non", "in", "su", "da", "al", "alla", "ai", "alle", "questo", "questa", "ma", "o", "dove", "come", "io", "tu", "lui", "lei", "noi", "voi", "loro", "ciao", "grazie", "prego", "vorrei", "puoi"]),
    ("pt", &["os", "as", "um", "uma", "de", "do", "da", "dos", "das", "que", "e", "é", "são", "está", "estão", "em", "no", "na", "nos", "nas", "para", "com", "não", "se", "seu", "sua", "este", "esta", "mais", "mas", "ou", "onde", "como", "eu", "você", "nós", "eles", "elas", "olá", "obrigado", "obrigada", "por", "favor", "pode", "quero", "sim"]),
];

fn artifacts() -> Vec<&'static Artifact> {
    match &RUNTIME { Some(runtime) => vec![runtime, &MODEL], None => vec![] }
}

pub fn supported() -> bool { RUNTIME.is_some() }

/// `<support dir>/supertonic-tts`.
pub fn dir() -> PathBuf { crate::settings::support_dir().join("supertonic-tts") }

const BIN: &str = "runtime/bin/sherpa-onnx-offline-tts";

pub fn is_install(path: &Path) -> bool {
    supported() && path.join(MARKER).is_file() && artifacts().iter().flat_map(|a| a.keep).all(|(_, dest)| path.join(dest).is_file())
}

pub fn status() -> serde_json::Value {
    serde_json::json!({
        "supported": supported(),
        "installed": is_install(&dir()),
        "size": artifacts().iter().map(|a| a.size).sum::<u64>(),
    })
}

pub fn delete() -> Result<(), String> {
    match fs::remove_dir_all(dir()) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

pub fn cancel() { CANCEL.store(true, Ordering::SeqCst); }

/// Download, check and unpack both archives into a fresh folder, then put it in place.
pub fn install(progress: &mut dyn FnMut(u64, u64)) -> Result<PathBuf, String> {
    if !supported() { return Err("Local read aloud is not available for this computer".into()) }
    CANCEL.store(false, Ordering::SeqCst);
    let staging = crate::settings::private_tmp_file("supertonic-tts", "")?;
    fs::create_dir(&staging).map_err(|e| e.to_string())?;
    let total: u64 = artifacts().iter().map(|a| a.size).sum();
    let mut before = 0u64;
    let mut get = |a: &Artifact, file: &Path| {
        let mut report = |done: u64| progress(before + done, total);
        let r = crate::transcribe::fetch_pinned(&format!("{RELEASES}{}", a.path), a.size, a.sha256, file,
            crate::parakeet::redirect_ok, "GitHub", &CANCEL, &mut report);
        before += a.size;
        r
    };
    let r = install_into(&staging, &mut get);
    if r.is_err() { let _ = fs::remove_dir_all(&staging); }
    if r.is_ok() { progress(total, total) }
    r
}

fn install_into(staging: &Path, get: &mut dyn FnMut(&Artifact, &Path) -> Result<(), String>) -> Result<PathBuf, String> {
    for a in artifacts() {
        let file = staging.join("download.part");
        get(a, &file)?;
        unpack(a, &file, staging)?;
        let _ = fs::remove_file(&file);
    }
    fs::write(staging.join(MARKER), "sherpa-onnx 2.0.4, Supertonic 3 int8 2026-05-11\n").map_err(|e| e.to_string())?;
    if !is_install(staging) { return Err("The download was incomplete; nothing was saved".into()) }
    let dest = dir();
    let _ = fs::remove_dir_all(&dest);
    fs::rename(staging, &dest).map_err(|e| e.to_string())?;
    Ok(dest)
}

fn unpack(a: &Artifact, file: &Path, staging: &Path) -> Result<(), String> {
    let out = staging.join("unpack");
    fs::create_dir(&out).map_err(|e| e.to_string())?;
    let mut cmd = Command::new("tar");
    cmd.arg("-xjf").arg(file).arg("-C").arg(&out).args(a.keep.iter().map(|(member, _)| member));
    let o = cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).output()
        .map_err(|e| format!("Could not run tar to unpack the download: {e}"))?;
    if !o.status.success() {
        let err = String::from_utf8_lossy(&o.stderr);
        let hint = if err.contains("bzip2") { " (install bzip2)" } else { "" };
        return Err(format!("Could not unpack the download{hint}: {}", err.lines().last().unwrap_or("").trim()));
    }
    for (member, dest) in a.keep {
        let from = out.join(member);
        if !fs::symlink_metadata(&from).is_ok_and(|m| m.file_type().is_file()) {
            return Err(format!("The download did not contain {member}"));
        }
        let to = staging.join(dest);
        if let Some(parent) = to.parent() { fs::create_dir_all(parent).map_err(|e| e.to_string())?; }
        fs::rename(&from, &to).map_err(|e| e.to_string())?;
    }
    let _ = fs::remove_dir_all(&out);
    if a.keep.iter().any(|(_, dest)| *dest == BIN) {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(staging.join(BIN), fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Speaker ID of a Supertonic voice name ("F1" … "M5"); unknown names use F1.
fn speaker_id(voice: &str) -> u32 {
    let name = voice.trim();
    VOICES.iter().find(|(n, ..)| n.eq_ignore_ascii_case(name)).map(|(_, id, _)| *id).unwrap_or(0)
}

pub fn known_voice(voice: &str) -> bool {
    VOICES.iter().any(|(n, ..)| n.eq_ignore_ascii_case(voice.trim()))
}

fn diacritics(t: &str, lang: &str) -> i32 {
    let has = |set: &str| t.chars().filter(|c| set.contains(*c)).count() as i32;
    match lang {
        "fr" => has("œ") * 3 + has("éèêëàâîïôûùç") * 2,
        "es" => has("ñ¿¡") * 3 + has("áíóúü") * 2,
        "pt" => has("ãõ") * 3 + has("áâàçéêíóôú"),
        "de" => has("ß") * 3 + has("äöü"),
        "it" => has("ìòù") * 2 + has("àèé"),
        _ => 0,
    }
}

/// Pick a Supertonic language from the text, for the setting's "Auto" mode.
pub fn detect_language(text: &str) -> &'static str {
    let t = text.to_lowercase();
    let any = |range: std::ops::RangeInclusive<u32>| t.chars().any(|c| range.contains(&(c as u32)));
    if any(0x3040..=0x30ff) { return "ja" }
    if any(0xac00..=0xd7af) { return "ko" }
    if any(0x0600..=0x06ff) { return "ar" }
    if any(0x0900..=0x097f) { return "hi" }
    if any(0x0370..=0x03ff) { return "el" }
    if any(0x0400..=0x04ff) {
        return if t.chars().any(|c| matches!(c, 'і' | 'ї' | 'є' | 'ґ')) { "uk" } else { "ru" };
    }
    let words: Vec<&str> = t.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() > 1).collect();
    let (mut best, mut top) = ("", 0);
    for (lang, list) in STOPWORDS {
        let hits = words.iter().filter(|w| list.contains(w)).count() as i32;
        let score = hits + diacritics(&t, lang);
        if score > top { best = lang; top = score; }
    }
    if best.is_empty() { "en" } else { best }
}

fn resolve_lang<'a>(setting: &'a str, text: &str) -> &'a str {
    let set = setting.trim();
    LANGS.iter().find(|(c, _)| c.eq_ignore_ascii_case(set)).map(|(c, _)| *c)
        .unwrap_or_else(|| detect_language(text))
}

fn args(dir: &Path, out: &Path, voice: &str, lang: &str, text: &str) -> Vec<OsString> {
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).clamp(1, 4);
    let flag = |name: &str, rel: &str| -> OsString {
        let mut s = OsString::from(format!("--{name}="));
        s.push(dir.join(rel));
        s
    };
    let mut out_flag = OsString::from("--output-filename=");
    out_flag.push(out);
    vec![
        flag("supertonic-duration-predictor", "model/duration_predictor.int8.onnx"),
        flag("supertonic-text-encoder", "model/text_encoder.int8.onnx"),
        flag("supertonic-vector-estimator", "model/vector_estimator.int8.onnx"),
        flag("supertonic-vocoder", "model/vocoder.int8.onnx"),
        flag("supertonic-tts-json", "model/tts.json"),
        flag("supertonic-unicode-indexer", "model/unicode_indexer.bin"),
        flag("supertonic-voice-style", "model/voice.bin"),
        OsString::from(format!("--lang={lang}")),
        OsString::from(format!("--sid={}", speaker_id(voice))),
        OsString::from(format!("--num-threads={threads}")),
        out_flag,
        OsString::from(text),
    ]
}

/// Synthesize `text` into a WAV with Supertonic 3 on this computer. An empty `lang` detects it.
pub fn synthesize(text: &str, voice: &str, lang: &str) -> Result<Vec<u8>, String> {
    synthesize_in(&dir(), text, voice, lang)
}

fn synthesize_in(install: &Path, text: &str, voice: &str, lang: &str) -> Result<Vec<u8>, String> {
    if !is_install(install) {
        return Err("Local read aloud is not downloaded. Open Settings → Read aloud and press Download.".into())
    }
    let lang = resolve_lang(lang, text);
    let out = crate::settings::private_tmp_file("supertonic-tts-out", ".wav")?;
    let bin = install.join(BIN);
    let o = Command::new(&bin).args(args(install, &out, voice, lang, text))
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).output()
        .map_err(|e| format!("could not run local read aloud ({}): {e}", bin.display()))?;
    if !o.status.success() {
        let err = String::from_utf8_lossy(&o.stderr);
        let tail: Vec<&str> = err.lines().filter(|l| !l.trim().is_empty()).collect();
        let _ = fs::remove_file(&out);
        return Err(format!("Local read aloud failed: {}", tail[tail.len().saturating_sub(2)..].join(" ")));
    }
    let wav = fs::read(&out).map_err(|e| e.to_string())?;
    let _ = fs::remove_file(&out);
    if wav.len() <= 44 || &wav[..4] != b"RIFF" { return Err("Local read aloud produced no audio".into()) }
    Ok(wav)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pins_are_sound() {
        for a in [&MODEL].into_iter().chain(RUNTIME.as_ref()) {
            assert!(a.sha256.len() == 64 && a.sha256.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
            assert!(a.size > 1_000_000 && a.size < 500_000_000);
            for (member, dest) in a.keep {
                assert!(!member.contains("..") && !member.starts_with('/'), "{member}");
                assert!(!dest.contains("..") && !dest.starts_with('/'), "{dest}");
            }
        }
        assert!(artifacts().iter().flat_map(|a| a.keep).any(|(_, d)| *d == BIN) == supported());
    }

    #[test]
    fn arguments_name_the_installed_files() {
        let a = args(Path::new("/s/supertonic"), Path::new("/t/out.wav"), "M2", "fr", "Bonjour");
        let a: Vec<&str> = a.iter().map(|s| s.to_str().unwrap()).collect();
        assert_eq!(a[0], "--supertonic-duration-predictor=/s/supertonic/model/duration_predictor.int8.onnx");
        assert_eq!(a[3], "--supertonic-vocoder=/s/supertonic/model/vocoder.int8.onnx");
        assert!(a.contains(&"--lang=fr"));
        assert!(a.contains(&"--sid=6"), "M2 is speaker 6");
        assert_eq!(*a.last().unwrap(), "Bonjour");
        assert_eq!(speaker_id("unknown"), 0, "unknown voice falls back to F1");
    }

    #[test]
    fn language_is_detected_when_auto() {
        assert_eq!(detect_language("Hello, this is a quick test of the new voice."), "en");
        assert_eq!(detect_language("Bonjour, ceci est un test de la langue."), "fr");
        assert_eq!(detect_language("Ouvrez le fichier et dites-moi ce que vous voyez."), "fr");
        assert_eq!(detect_language("Hola, ¿cómo estás?"), "es");
        assert_eq!(detect_language("Guten Morgen, wie geht es Ihnen?"), "de");
        assert_eq!(detect_language("Привет, как дела?"), "ru");
        assert_eq!(resolve_lang("fr", "Hello there"), "fr", "an explicit language wins");
        assert_eq!(resolve_lang("", "Bonjour, ceci est un test."), "fr");
    }

    #[test]
    fn an_unfinished_install_is_not_one() {
        let d = crate::settings::private_tmp_file("supertonic-tts-test", "").unwrap();
        fs::create_dir(&d).unwrap();
        assert!(!is_install(&d));
        for (_, dest) in artifacts().iter().flat_map(|a| a.keep) {
            fs::create_dir_all(d.join(dest).parent().unwrap()).unwrap();
            fs::write(d.join(dest), b"x").unwrap();
        }
        assert!(!is_install(&d), "no marker yet");
        fs::write(d.join(MARKER), "").unwrap();
        assert_eq!(is_install(&d), supported());
        fs::remove_dir_all(d).unwrap();
    }

    /// Live: downloads ~197 MB from GitHub into `<support>/supertonic-tts` and speaks.
    /// `CAPREC_LOCAL_TTS_FILES=<folder with the two archives> cargo test -- --ignored live_local_tts --nocapture`
    #[test]
    #[ignore]
    fn live_local_tts() {
        let d = if let Ok(files) = std::env::var("CAPREC_LOCAL_TTS_FILES") {
            let staging = crate::settings::private_tmp_file("supertonic-tts", "").unwrap();
            fs::create_dir(&staging).unwrap();
            install_into(&staging, &mut |a, to| {
                let from = Path::new(&files).join(a.path.rsplit('/').next().unwrap());
                let bytes = fs::read(&from).map_err(|e| format!("{}: {e}", from.display()))?;
                use sha2::Digest;
                let hex: String = sha2::Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
                if bytes.len() as u64 != a.size || hex != a.sha256 { return Err(format!("{} does not match its pin", from.display())) }
                fs::write(to, bytes).map_err(|e| e.to_string())
            }).unwrap()
        } else if is_install(&dir()) {
            dir()
        } else {
            install(&mut |d, t| if d == t { println!("{d}/{t}") }).unwrap()
        };
        assert!(is_install(&d));
        let wav = synthesize_in(&d, "Hello from local read aloud on this computer.", "F1", "").unwrap();
        assert_eq!(&wav[..4], b"RIFF");
        assert!(wav.len() > 4000, "audio too short: {}", wav.len());
        let fr = synthesize_in(&d, "Bonjour, ceci est un test de la voix locale.", "F1", "").unwrap();
        assert!(fr.len() > 4000, "French audio too short: {}", fr.len());
        println!("English {} bytes, French {} bytes", wav.len(), fr.len());
    }
}
