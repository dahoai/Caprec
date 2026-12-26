//! Transcription on this computer with whisper.cpp (`whisper-cli`), nothing uploaded: the speech in
//! a recording (microphone and system audio, as recorded) is written next to it as `<name>.txt`
//! and `<name>.srt` subtitles, and dictation uses it when no speech-to-text server is set.
//!
//! On macOS `whisper-cli` ships inside the app (scripts/build-whisper.sh) and Settings downloads a
//! model from the list below into Caprec's support folder. On Linux, install whisper.cpp. Without a
//! model, recordings can still be transcribed by the speech-to-text server, as plain text.
//!
//! The same list offers Parakeet (src/parakeet.rs), which brings its own program on macOS and on
//! Linux; when the chosen "model" is a Parakeet install, it transcribes instead of whisper.cpp.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use std::{env, fs};

use sha2::{Digest, Sha256};

use crate::capture::{audio_streams, ffmpeg};
use crate::settings::{home, Settings};

/// Program names of whisper.cpp's command-line tool (`whisper-cpp` in some packages).
const NAMES: [&str; 2] = ["whisper-cli", "whisper-cpp"];
/// An app opened from Finder does not get the shell's PATH, so Homebrew's folders are tried too.
const EXTRA_DIRS: [&str; 3] = ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"];
/// OpenAI-compatible servers take up to 25 MB, about 13 minutes of 16 kHz WAV.
const SERVER_LIMIT: u64 = 24_000_000;

/// The chosen model; with none chosen and no speech server set up, Parakeet once it is downloaded.
/// None: no local transcription.
fn chosen(s: &Settings) -> Option<PathBuf> {
    let server = s.endpoint(crate::settings::Job::Stt).is_some();
    choose(&s.whisper_model, crate::parakeet::dir(), |d| !server && crate::parakeet::is_install(d))
}

fn choose(model: &str, parakeet: PathBuf, installed: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    if model.trim().is_empty() { installed(&parakeet).then_some(parakeet) } else { Some(expand(model)) }
}

/// True when this computer can transcribe by itself.
pub fn is_set(s: &Settings) -> bool { chosen(s).is_some() }

fn expand(p: &str) -> PathBuf {
    match p.trim().strip_prefix("~/") { Some(rest) => home().join(rest), None => PathBuf::from(p.trim()) }
}

fn runnable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    p.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// The whisper.cpp program: the one set in Settings (Advanced), else the one inside Caprec.app
/// (next to the caprec executable, like ffmpeg), else the first `whisper-cli` found.
pub fn program(s: &Settings) -> Result<PathBuf, String> {
    if !s.whisper_bin.trim().is_empty() {
        let p = expand(&s.whisper_bin);
        return if runnable(&p) { Ok(p) } else { Err(format!("{} is not a program that can run", p.display())) };
    }
    let mut dirs: Vec<PathBuf> = env::current_exe().ok().and_then(|e| Some(e.parent()?.to_path_buf())).into_iter().collect();
    dirs.extend(env::var_os("PATH").map(|p| env::split_paths(&p).collect::<Vec<_>>()).unwrap_or_default());
    dirs.extend(EXTRA_DIRS.iter().map(PathBuf::from));
    dirs.iter().flat_map(|d| NAMES.iter().map(move |n| d.join(n))).find(|p| runnable(p))
        .ok_or_else(|| "whisper.cpp is missing: reinstall Caprec, or install whisper-cpp (it provides whisper-cli) and set its path in Settings > Transcription > Advanced".into())
}

/// The model file (or Parakeet install), checked.
fn model(s: &Settings) -> Result<PathBuf, String> {
    let m = chosen(s).ok_or("download a Whisper or Parakeet model in Settings > Transcription")?;
    if m.is_file() || crate::parakeet::is_install(&m) { Ok(m) } else { Err(format!("the speech model {} is missing", m.display())) }
}

/// "auto" or a language code (en, fr, …); anything else is treated as "auto".
fn language(s: &Settings) -> String {
    let l = s.whisper_language.trim().to_lowercase();
    if (2..=3).contains(&l.len()) && l.chars().all(|c| c.is_ascii_lowercase()) { l } else { "auto".into() }
}

/// whisper-cli's arguments: transcribe `wav`, write `<out>.txt` (and `<out>.srt`), print no progress.
fn args(model: &Path, lang: &str, wav: &Path, out: &Path, srt: bool) -> Vec<OsString> {
    let mut a: Vec<OsString> = vec!["-m".into(), model.into(), "-l".into(), lang.into(), "-np".into(), "-otxt".into()];
    if srt { a.push("-osrt".into()) }
    a.extend(["-of".into(), out.into(), "-f".into(), wav.into()]);
    a
}

/// A new folder for one job's temporary files, inside Caprec's private temp folder. `create_dir`
/// (not `create_dir_all`) fails if the name already exists, so nothing else can be reused.
fn work_dir(what: &str) -> Result<PathBuf, String> {
    let d = crate::settings::private_tmp_file(what, "")?;
    fs::create_dir(&d).map_err(|e| e.to_string())?;
    Ok(d)
}

/// Run whisper.cpp on a 16 kHz mono WAV; `out` is the path of its output files without extension.
fn run(s: &Settings, wav: &Path, out: &Path, srt: bool) -> Result<String, String> {
    let model = model(s)?;
    if crate::parakeet::is_install(&model) {
        return crate::parakeet::run(&model, wav, out, srt).map(|text| tidy(&text));
    }
    let bin = program(s)?;
    let o = Command::new(&bin).args(args(&model, &language(s), wav, out, srt))
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).output()
        .map_err(|e| format!("could not run {}: {e}", bin.display()))?;
    if !o.status.success() {
        let err = String::from_utf8_lossy(&o.stderr);
        let tail: Vec<&str> = err.lines().filter(|l| !l.trim().is_empty()).collect();
        return Err(format!("whisper.cpp failed: {}", tail[tail.len().saturating_sub(3)..].join(" ")));
    }
    let text = fs::read_to_string(out.with_extension("txt")).map_err(|e| format!("whisper.cpp wrote no transcript ({e})"))?;
    Ok(tidy(&text))
}

/// One line per line whisper wrote, without the blank ones and stray spaces.
fn tidy(text: &str) -> String {
    text.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}

/// Dictation without a server: the words in a recorded WAV.
pub fn wav_to_text(s: &Settings, wav: &Path) -> Result<String, String> {
    let dir = work_dir("whisper")?;
    let r = run(s, wav, &dir.join("dictation"), false);
    let _ = fs::remove_dir_all(&dir);
    r
}

pub fn text_path(video: &Path) -> PathBuf { video.with_extension("txt") }
pub fn subtitles_path(video: &Path) -> PathBuf { video.with_extension("srt") }

/// A recording's saved transcript, if it has one.
pub fn saved(video: &Path) -> Option<String> { fs::read_to_string(text_path(video)).ok() }

/// ffmpeg's arguments to turn a recording's sound into 16 kHz mono WAV; two tracks (Linux records
/// microphone and system audio separately when the join failed) are mixed into one.
fn extract_args(video: &Path, tracks: usize, wav: &Path) -> Vec<OsString> {
    let mut a: Vec<OsString> = vec!["-i".into(), video.into(), "-vn".into()];
    if tracks >= 2 {
        a.extend(["-filter_complex".into(), "[0:a:0][0:a:1]amix=inputs=2:duration=longest:normalize=0[a]".into(), "-map".into(), "[a]".into()]);
    } else {
        a.extend(["-map".into(), "0:a:0".into()]);
    }
    a.extend(["-ac".into(), "1".into(), "-ar".into(), "16000".into(), "-c:a".into(), "pcm_s16le".into(), wav.into()]);
    a
}

/// Transcribe a recording and save `<name>.txt` (and, with Whisper, `<name>.srt`) next to it.
/// Returns the text.
pub fn recording(s: &Settings, video: &Path) -> Result<String, String> {
    let tracks = audio_streams(video);
    if tracks == 0 { return Err("This recording has no sound to transcribe".into()) }
    if !is_set(s) && s.endpoint(crate::settings::Job::Stt).is_none() {
        return Err("Transcribing needs Whisper on this computer or a speech-to-text server: Settings > Transcription".into());
    }
    let dir = work_dir("transcribe")?;
    let result = transcribe_in(s, video, tracks, &dir);
    let _ = fs::remove_dir_all(&dir);
    let text = result?;
    if text.trim().is_empty() { Ok("(no speech heard)".into()) } else { Ok(text) }
}

fn transcribe_in(s: &Settings, video: &Path, tracks: usize, dir: &Path) -> Result<String, String> {
    let wav = dir.join("audio.wav");
    let a = extract_args(video, tracks, &wav);
    ffmpeg(&a.iter().map(|x| x.to_str().unwrap_or_default()).collect::<Vec<_>>())?;
    if is_set(s) {
        let out = dir.join("transcript");
        let text = run(s, &wav, &out, true)?;
        fs::write(text_path(video), &text).map_err(|e| e.to_string())?;
        if let Ok(srt) = fs::read(out.with_extension("srt")) { fs::write(subtitles_path(video), srt).map_err(|e| e.to_string())?; }
        return Ok(text);
    }
    if wav.metadata().map(|m| m.len()).unwrap_or(0) > SERVER_LIMIT {
        return Err("This recording is too long for a speech-to-text server (about 13 minutes at most): set up Whisper in Settings > Transcription".into());
    }
    let audio = fs::read(&wav).map_err(|e| e.to_string())?;
    let _ = fs::remove_file(subtitles_path(video)); // the server sends no timings; old subtitles would not match
    let e = s.endpoint(crate::settings::Job::Stt).ok_or("Transcribing needs Whisper on this computer or an AI provider: Settings → AI")?;
    let text = crate::dictate::transcribe_configured(&e.provider, &e.url, e.key.as_deref(), &e.model, &audio)?;
    fs::write(text_path(video), &text).map_err(|e| e.to_string())?;
    Ok(text)
}

/// Settings' Test: load the model and transcribe a second of silence. Returns how long it took.
pub fn self_test(s: &Settings) -> Result<String, String> {
    let name = if crate::parakeet::is_install(&model(s)?) { "Parakeet".to_string() } else {
        program(s)?.file_name().unwrap_or_default().to_string_lossy().into_owned()
    };
    let dir = work_dir("whisper-test")?;
    let wav = dir.join("silence.wav");
    let started = std::time::Instant::now();
    let r = ffmpeg(&["-f", "lavfi", "-i", "anullsrc=r=16000:cl=mono", "-t", "1", "-c:a", "pcm_s16le", wav.to_str().unwrap_or_default()])
        .or_else(|_| write_silence(&wav))
        .and_then(|_| run(s, &wav, &dir.join("test"), false));
    let _ = fs::remove_dir_all(&dir);
    r.map(|_| format!("Works: {name} ran in {:.1} s", started.elapsed().as_secs_f64()))
}

/// One second of 16 kHz mono silence, for an ffmpeg built without the lavfi device (Caprec's own).
fn write_silence(wav: &Path) -> Result<(), String> {
    let samples: u32 = 16_000;
    let data = samples * 2;
    let mut b = Vec::with_capacity(44 + data as usize);
    b.extend_from_slice(b"RIFF"); b.extend_from_slice(&(36 + data).to_le_bytes()); b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes()); b.extend_from_slice(&1u16.to_le_bytes()); b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&16_000u32.to_le_bytes()); b.extend_from_slice(&32_000u32.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes()); b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data"); b.extend_from_slice(&data.to_le_bytes());
    b.resize(44 + data as usize, 0);
    fs::write(wav, b).map_err(|e| e.to_string())
}

// ---------- models to download ----------

/// The official whisper.cpp models on Hugging Face, pinned to one commit of the repo. Each file is
/// checked against the SHA-256 below (the repo's LFS object id at that commit) before it is used.
const HF_REPO: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/";

#[derive(Debug, serde::Serialize)]
struct WhisperModel {
    id: &'static str,
    name: &'static str,
    #[serde(skip)]
    file: &'static str,
    size: u64,
    #[serde(skip)]
    sha256: &'static str,
    hint: &'static str,
}

const MODELS: [WhisperModel; 5] = [
    WhisperModel { id: "tiny", name: "Tiny", file: "ggml-tiny.bin", size: 77_691_713,
        sha256: "be07e048e1e599ad46341c8d2a135645097a538221678b7acdd1b1919c6e1b21", hint: "Fastest, rough: fine for quick dictation" },
    WhisperModel { id: "base", name: "Base", file: "ggml-base.bin", size: 147_951_465,
        sha256: "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe", hint: "Fast, good for clear speech, any language" },
    WhisperModel { id: "base.en", name: "Base (English)", file: "ggml-base.en.bin", size: 147_964_211,
        sha256: "a03779c86df3323075f5e796cb2ce5029f00ec8869eee3fdfb897afe36c6d002", hint: "Fast, more accurate than Base for English only" },
    WhisperModel { id: "small", name: "Small", file: "ggml-small.bin", size: 487_601_967,
        sha256: "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b", hint: "Slower, better with accents and other languages" },
    // The 5-bit version: about as accurate as the full 1.6 GB file, a third of the size.
    WhisperModel { id: "large-v3-turbo", name: "Large v3 Turbo", file: "ggml-large-v3-turbo-q5_0.bin", size: 574_041_195,
        sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2", hint: "Most accurate; best on Apple Silicon" },
];

static DOWNLOADING: AtomicBool = AtomicBool::new(false);
static CANCEL: AtomicBool = AtomicBool::new(false);
const CANCELLED: &str = "Download cancelled";

fn find_model(id: &str) -> Result<&'static WhisperModel, String> {
    MODELS.iter().find(|m| m.id == id).ok_or_else(|| "unknown Whisper model".into())
}

/// Where downloaded models live: `<support dir>/whisper/<file>`.
fn model_path(m: &WhisperModel) -> PathBuf { crate::settings::support_dir().join("whisper").join(m.file) }

/// The list for Settings, with the path of each model already downloaded (whole: right size).
/// Parakeet comes first where it runs.
pub fn model_list() -> Vec<serde_json::Value> {
    crate::parakeet::list_entry().into_iter().chain(MODELS.iter().map(|m| {
        let p = model_path(m);
        let have = p.metadata().is_ok_and(|d| d.is_file() && d.len() == m.size);
        serde_json::json!({ "model": m, "path": have.then(|| p.to_string_lossy().into_owned()) })
    })).collect()
}

pub fn cancel_download() { CANCEL.store(true, Ordering::SeqCst) }

pub fn delete_model(id: &str) -> Result<(), String> {
    if id == crate::parakeet::ID { return crate::parakeet::delete() }
    match fs::remove_file(model_path(find_model(id)?)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

/// Download a model from the list, reporting (bytes so far, total). One at a time; a cancelled or
/// failed download leaves nothing behind. Returns the model's path.
pub fn download_model(id: &str, mut progress: impl FnMut(u64, u64)) -> Result<PathBuf, String> {
    let parakeet = id == crate::parakeet::ID;
    let m = if parakeet { None } else { Some(find_model(id)?) };
    if DOWNLOADING.swap(true, Ordering::SeqCst) { return Err("Another model is downloading".into()) }
    let r = match m {
        None => crate::parakeet::install(&CANCEL, &mut progress),
        Some(m) => crate::settings::private_tmp_file("whisper-model", ".part").and_then(|tmp| {
            let r = fetch(m, &tmp, &mut progress);
            if r.is_err() { let _ = fs::remove_file(&tmp); }
            r
        }),
    };
    // Reset at the end, not the start: a Cancel pressed before the download began still counts.
    CANCEL.store(false, Ordering::SeqCst);
    DOWNLOADING.store(false, Ordering::SeqCst);
    r
}

/// A download cut short by quitting leaves its `.part` file; remove those at launch.
pub fn clean_partial_downloads() {
    let Ok(dir) = crate::settings::private_tmp() else { return };
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("whisper-model-") && name.ends_with(".part") { let _ = fs::remove_file(e.path()); }
        // An unfinished Parakeet or Supertonic install is a folder.
        if (name.starts_with("parakeet-") || name.starts_with("supertonic-tts-")) && e.path().is_dir() { let _ = fs::remove_dir_all(e.path()); }
        if name.starts_with("supertonic-tts-out-") { let _ = fs::remove_file(e.path()); }
    }
}

/// The one redirect allowed: Hugging Face sends model files to its own CDN (us.aws.cdn.hf.co,
/// cas-bridge.xethub.hf.co, cdn-lfs.hf.co… the name changes over time), so any https host under
/// hf.co or huggingface.co is accepted. The host is a second line of defence: the SHA-256 check
/// is what proves the file is the pinned one.
pub(crate) fn redirect_ok(location: &str) -> bool {
    let Ok(uri) = location.parse::<ureq::http::Uri>() else { return false };
    let host = uri.host().unwrap_or_default().to_ascii_lowercase();
    uri.scheme_str() == Some("https") && uri.port().is_none()
        && (host == "huggingface.co" || host.ends_with(".huggingface.co") || host.ends_with(".hf.co"))
}

/// Download `url` into the new file `tmp`, following one redirect that `redirect_ok` accepts, and
/// keep it only when it is exactly `size` bytes with this SHA-256. Reports bytes so far.
#[allow(clippy::too_many_arguments)]
pub(crate) fn fetch_pinned(url: &str, size: u64, sha256: &str, tmp: &Path, redirect_ok: fn(&str) -> bool, source: &str,
    cancel: &AtomicBool, progress: &mut dyn FnMut(u64)) -> Result<(), String> {
    use std::os::unix::fs::OpenOptionsExt;
    let agent: ureq::Agent = ureq::Agent::config_builder().https_only(true).http_status_as_error(false).max_redirects(0)
        .timeout_connect(Some(Duration::from_secs(20))).timeout_per_read(Some(Duration::from_secs(60))).build().into();
    let net = |e: ureq::Error| format!("Could not reach {source}: {e}");
    let mut resp = agent.get(url).call().map_err(net)?;
    if resp.status().is_redirection() {
        let to = resp.headers().get("location").and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
        if !redirect_ok(&to) { return Err(format!("{source} sent the download somewhere unexpected; nothing was saved")) }
        resp = agent.get(&to).call().map_err(net)?;
    }
    if resp.status() != 200 { return Err(format!("{source} answered {}", resp.status())) }
    let length = resp.headers().get("content-length").and_then(|v| v.to_str().ok()?.parse::<u64>().ok());
    if length.is_some_and(|l| l != size) { return Err("The download is not the expected size; nothing was saved".into()) }

    let mut body = resp.into_body().into_reader();
    let mut file = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(tmp).map_err(|e| e.to_string())?;
    let (mut hash, mut buf, mut done, mut shown) = (Sha256::new(), vec![0u8; 1 << 18], 0u64, 0u64);
    progress(0);
    loop {
        if cancel.load(Ordering::SeqCst) { return Err(CANCELLED.into()) }
        let n = body.read(&mut buf).map_err(|e| format!("The download stopped: {e}"))?;
        if n == 0 { break }
        done += n as u64;
        if done > size { return Err("The download is larger than expected; nothing was saved".into()) }
        hash.update(&buf[..n]);
        file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        if done - shown >= size / 100 { progress(done); shown = done; }
    }
    file.sync_all().map_err(|e| e.to_string())?;
    let hex: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if !matches_pin(done, &hex, size, sha256) { return Err("The download did not match the official file (checksum); nothing was saved".into()) }
    Ok(())
}

fn matches_pin(len: u64, sha256_hex: &str, size: u64, sha256: &str) -> bool { len == size && sha256_hex == sha256 }

/// True when `len` bytes hashing to `sha256_hex` are exactly the model's file.
#[cfg(test)]
fn is_model(m: &WhisperModel, len: u64, sha256_hex: &str) -> bool { matches_pin(len, sha256_hex, m.size, m.sha256) }

fn fetch(m: &WhisperModel, tmp: &Path, progress: &mut impl FnMut(u64, u64)) -> Result<PathBuf, String> {
    let dir = crate::settings::private_dir("whisper")?;
    let size = m.size;
    fetch_pinned(&format!("{HF_REPO}{}", m.file), m.size, m.sha256, tmp, redirect_ok, "Hugging Face", &CANCEL, &mut |done| progress(done, size))?;
    let dest = dir.join(m.file);
    fs::rename(tmp, &dest).map_err(|e| e.to_string())?;
    progress(m.size, m.size);
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whisper_arguments() {
        let a = args(Path::new("/m/ggml-base.bin"), "auto", Path::new("/t/a.wav"), Path::new("/t/out"), true);
        let a: Vec<&str> = a.iter().map(|s| s.to_str().unwrap()).collect();
        assert_eq!(a, ["-m", "/m/ggml-base.bin", "-l", "auto", "-np", "-otxt", "-osrt", "-of", "/t/out", "-f", "/t/a.wav"]);
        assert!(!args(Path::new("m"), "en", Path::new("a"), Path::new("o"), false).iter().any(|s| s == "-osrt"));
    }

    #[test]
    fn a_downloaded_parakeet_needs_no_choice() {
        let dir = || PathBuf::from("/s/parakeet");
        assert_eq!(choose(" ", dir(), |_| true), Some(dir()));
        assert_eq!(choose("", dir(), |_| false), None);
        assert_eq!(choose("/m/ggml.bin", dir(), |_| true), Some("/m/ggml.bin".into()), "a choice wins");
    }

    #[test]
    fn languages() {
        let mut s = Settings::default();
        assert_eq!(language(&s), "auto");
        s.whisper_language = " FR ".into();
        assert_eq!(language(&s), "fr");
        s.whisper_language = "-x 1".into();
        assert_eq!(language(&s), "auto", "nothing but a language code reaches the command");
    }

    #[test]
    fn mixes_two_tracks() {
        let a = extract_args(Path::new("r.mov"), 2, Path::new("a.wav"));
        assert!(a.iter().any(|s| s.to_str().unwrap().contains("amix=inputs=2")));
        let a = extract_args(Path::new("r.mp4"), 1, Path::new("a.wav"));
        assert!(a.iter().any(|s| s == "0:a:0") && a.last().unwrap() == "a.wav");
    }

    #[test]
    fn transcript_files_sit_next_to_the_recording() {
        assert_eq!(text_path(Path::new("/c/2026_rec.mp4")), Path::new("/c/2026_rec.txt"));
        assert_eq!(subtitles_path(Path::new("/c/2026_rec.mp4")), Path::new("/c/2026_rec.srt"));
        assert_eq!(tidy(" one \n\n two\n"), "one\ntwo");
    }

    #[test]
    fn silence_is_a_valid_wav() {
        let d = work_dir("silence-test").unwrap();
        let f = d.join("s.wav");
        write_silence(&f).unwrap();
        let b = fs::read(&f).unwrap();
        assert_eq!(&b[..4], b"RIFF");
        assert_eq!(b.len(), 44 + 32_000);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn needs_a_model_and_a_program() {
        let s = Settings { whisper_model: "/nowhere/ggml.bin".into(), whisper_bin: "/nowhere/whisper-cli".into(), ..Default::default() };
        assert!(program(&s).unwrap_err().contains("/nowhere/whisper-cli"));
        assert!(model(&s).unwrap_err().contains("missing"));
    }

    #[test]
    fn model_table_is_sound() {
        let mut ids = std::collections::HashSet::new();
        for m in &MODELS {
            assert!(ids.insert(m.id), "duplicate id {}", m.id);
            assert!(m.file.starts_with("ggml-") && m.file.ends_with(".bin"), "{}", m.file);
            assert!(m.file.chars().all(|c| c.is_ascii_alphanumeric() || "-._".contains(c)), "{}", m.file);
            assert_eq!(Path::new(m.file).file_name().unwrap(), m.file, "a plain file name, no folders");
            assert!(m.sha256.len() == 64 && m.sha256.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()), "{}", m.id);
            assert!(m.size > 10_000_000 && m.size < 2_000_000_000, "{}", m.id);
            assert!(!m.name.is_empty() && !m.hint.is_empty());
        }
        assert!(HF_REPO.starts_with("https://huggingface.co/ggerganov/whisper.cpp/resolve/") && HF_REPO.ends_with('/'));
        let commit = HF_REPO.trim_end_matches('/').rsplit('/').next().unwrap();
        assert!(commit.len() == 40 && commit.chars().all(|c| c.is_ascii_hexdigit()), "pinned to a commit, not a branch");
    }

    #[test]
    fn models_live_in_the_support_folder() {
        let tiny = find_model("tiny").unwrap();
        assert_eq!(model_path(tiny), crate::settings::support_dir().join("whisper/ggml-tiny.bin"));
        assert!(find_model("../secrets").is_err() && find_model("").is_err());
        assert!(delete_model("../../settings").is_err(), "only files from the list can be deleted");
        let list = model_list();
        let json = serde_json::to_string(&list[usize::from(crate::parakeet::supported())]).unwrap();
        assert!(json.contains("\"size\":77691713") && !json.contains("sha256") && !json.contains("\"file\""), "{json}");
        let first = serde_json::to_string(&list[0]).unwrap();
        assert_eq!(first.contains(crate::parakeet::ID), crate::parakeet::supported(), "Parakeet leads the list where it runs");
        assert_eq!(list.len(), MODELS.len() + usize::from(crate::parakeet::supported()));
    }

    #[test]
    fn checks_size_and_hash() {
        let tiny = find_model("tiny").unwrap();
        assert!(is_model(tiny, tiny.size, tiny.sha256));
        assert!(!is_model(tiny, tiny.size - 1, tiny.sha256));
        assert!(!is_model(tiny, tiny.size, &tiny.sha256.to_uppercase()));
        let empty: String = Sha256::digest(b"").iter().map(|b| format!("{b:02x}")).collect();
        assert!(!is_model(tiny, tiny.size, &empty));
    }

    #[test]
    fn redirects_only_to_hugging_face_over_https() {
        assert!(redirect_ok("https://us.aws.cdn.hf.co/xet-bridge-us/abc?x=1"));
        assert!(redirect_ok("https://cdn-lfs.huggingface.co/repos/a/b"));
        assert!(redirect_ok("https://huggingface.co/x"));
        for bad in ["http://cdn-lfs.hf.co/a", "https://hf.co.evil.com/a", "https://evilhf.co/a", "https://example.com/hf.co",
                    "/relative/path", "https://cdn-lfs.hf.co:8443/a", "https://cdn-lfs.hf.co@evil.com/a", "ftp://cdn-lfs.hf.co/a", ""] {
            assert!(!redirect_ok(bad), "{bad}");
        }
    }

    /// Live: downloads the smallest model into `$HOME/Library/Application Support/caprec/whisper`.
    /// Point HOME at a scratch folder to leave your own alone:
    /// `HOME=/tmp/caprec-home CARGO_HOME=~/.cargo RUSTUP_HOME=~/.rustup cargo test -- --ignored live_model_download`
    #[test]
    #[ignore]
    fn live_model_download() {
        // Cancel a bigger one as soon as it starts: nothing may be left behind.
        let err = download_model("base", |done, _| if done > 0 { cancel_download() }).unwrap_err();
        assert_eq!(err, CANCELLED);
        assert!(!model_path(find_model("base").unwrap()).exists());
        let leftovers = fs::read_dir(crate::settings::private_tmp().unwrap()).unwrap()
            .filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with("whisper-model")).count();
        assert_eq!(leftovers, 0, "the partial file is removed");
        let p = download_model("tiny", |d, t| if d == t { println!("{d}/{t}") }).unwrap();
        assert_eq!(p.metadata().unwrap().len(), MODELS[0].size);
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(p.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        println!("{}", p.display());
    }

    /// Live, with whisper.cpp installed and a model (or a Parakeet install folder), and optionally a 16 kHz WAV to transcribe:
    /// `CAPREC_WHISPER_MODEL=~/models/ggml-base.en.bin CAPREC_WHISPER_WAV=… cargo test -- --ignored live_whisper`
    #[test]
    #[ignore]
    fn live_whisper() {
        let s = Settings { whisper_model: env::var("CAPREC_WHISPER_MODEL").expect("CAPREC_WHISPER_MODEL"), ..Default::default() };
        if !crate::parakeet::is_install(&model(&s).unwrap()) { println!("{}", program(&s).unwrap().display()) }
        println!("{}", self_test(&s).unwrap());
        if let Ok(wav) = env::var("CAPREC_WHISPER_WAV") { println!("{}", wav_to_text(&s, Path::new(&wav)).unwrap()) }
    }
}
