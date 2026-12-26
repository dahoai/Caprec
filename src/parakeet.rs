//! Parakeet TDT 0.6B v3 on this computer, through sherpa-onnx: a second offline speech engine next
//! to Whisper, for recordings, dictation, Listen and Live's voice. It understands 25 European
//! languages (English, French, German, Spanish…) and picks the language itself; Silero VAD cuts
//! the audio at pauses, so long recordings get subtitles too.
//!
//! The model choice comes from Skyfall, whose speech benchmark picked Parakeet behind Silero VAD
//! (exact transcripts on its clean set, about 0.4 s to finish a sentence); see THIRD_PARTY_NOTICES.md.
//! Nothing ships inside Caprec: Settings > Transcription downloads the program and Silero from
//! sherpa-onnx's official GitHub releases, and the model from its author's Hugging Face repository,
//! all pinned by size and SHA-256 below, and keeps only what checks out.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;

pub const ID: &str = "parakeet-v3";
const NAME: &str = "Parakeet v3 (25 languages)";
const HINT: &str = "Fast and accurate, picks the language itself (English, French, Spanish, German and 21 more); runs on the processor";
/// Written last: a folder without it is an unfinished install.
const MARKER: &str = "installed.txt";
const RELEASES: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/";
/// The model at one commit. The archive in the GitHub release is replaced whenever the model is exported
/// again (2026-12-24), which made every new install fail its size check; files at a commit never change.
const MODEL_REPO: &str = "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8/";

/// One download: where from (`base` + `path`), its exact size and SHA-256, and what to keep from it
/// (archive path → path in the install folder). A plain file is kept whole under `keep[0].1`.
struct Artifact {
    base: &'static str,
    path: &'static str,
    size: u64,
    sha256: &'static str,
    archive: bool,
    keep: &'static [(&'static str, &'static str)],
}

#[cfg(target_os = "macos")]
const RUNTIME: Option<Artifact> = Some(Artifact {
    base: RELEASES,
    // Universal: Apple Silicon and Intel, like Caprec.
    path: "v2.0.4/sherpa-onnx-v2.0.4-osx-universal2-shared.tar.bz2",
    size: 68_564_774,
    sha256: "b1bc569a86bedb086561a3545eade4516387938b76c5ad28bbff092e61812e2a",
    archive: true,
    keep: &[
        ("sherpa-onnx-v2.0.4-osx-universal2-shared/bin/sherpa-onnx-vad-with-offline-asr", "runtime/bin/sherpa-onnx-vad-with-offline-asr"),
        ("sherpa-onnx-v2.0.4-osx-universal2-shared/lib/libonnxruntime.dylib", "runtime/lib/libonnxruntime.dylib"),
    ],
});
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const RUNTIME: Option<Artifact> = Some(Artifact {
    base: RELEASES,
    path: "v2.0.4/sherpa-onnx-v2.0.4-linux-x64-shared.tar.bz2",
    size: 45_551_496,
    sha256: "941e4d2617bd6cc7a57c0b5db13d1066cecaf1972c500e885bbfd754d441f4d0",
    archive: true,
    keep: &[
        ("sherpa-onnx-v2.0.4-linux-x64-shared/bin/sherpa-onnx-vad-with-offline-asr", "runtime/bin/sherpa-onnx-vad-with-offline-asr"),
        ("sherpa-onnx-v2.0.4-linux-x64-shared/lib/libonnxruntime.so", "runtime/lib/libonnxruntime.so"),
    ],
});
/// sherpa-onnx publishes no shared build for other machines (Linux on ARM): Parakeet is not offered.
#[cfg(not(any(target_os = "macos", all(target_os = "linux", target_arch = "x86_64"))))]
const RUNTIME: Option<Artifact> = None;

const fn model_file(path: &'static str, size: u64, sha256: &'static str, keep: &'static [(&'static str, &'static str)]) -> Artifact {
    Artifact { base: MODEL_REPO, path, size, sha256, archive: false, keep }
}

const MODEL: [Artifact; 4] = [
    model_file("resolve/1b9656b62082e659d631466eedad15e7fa75b2e0/encoder.int8.onnx", 653_312_901,
        "75746d7d8c3c386eb12e4a853f97bc821c577f2635aba078777ed3466c5dfd2f", &[("", "model/encoder.int8.onnx")]),
    model_file("resolve/1b9656b62082e659d631466eedad15e7fa75b2e0/decoder.int8.onnx", 11_845_274,
        "0222a86147299d4dee90edf95b6d13827edb42ad8b7c9cf0b2582f030937c0b5", &[("", "model/decoder.int8.onnx")]),
    model_file("resolve/1b9656b62082e659d631466eedad15e7fa75b2e0/joiner.int8.onnx", 6_355_277,
        "cbd02f3696e9944970111fb439d9c3fd365a80374565f13f2b9c7007d253fc98", &[("", "model/joiner.int8.onnx")]),
    // `raw`: a small text file, which `resolve` would send through one more redirect.
    model_file("raw/1b9656b62082e659d631466eedad15e7fa75b2e0/tokens.txt", 93_939,
        "d58544679ea4bc6ac563d1f545eb7d474bd6cfa467f0a6e2c1dc1c7d37e3c35d", &[("", "model/tokens.txt")]),
];

const VAD: Artifact = Artifact {
    base: RELEASES,
    path: "asr-models/silero_vad_v5.onnx",
    size: 2_313_101,
    sha256: "6b99cbfd39246b6706f98ec13c7c50c6b299181f2474fa05cbc8046acc274396",
    archive: false,
    keep: &[("", "silero_vad_v5.onnx")],
};

fn artifacts() -> Vec<&'static Artifact> {
    RUNTIME.as_ref().map(|runtime| std::iter::once(runtime).chain(&MODEL).chain([&VAD]).collect()).unwrap_or_default()
}

pub fn supported() -> bool { RUNTIME.is_some() }

/// `<support dir>/parakeet`.
pub fn dir() -> PathBuf { crate::settings::support_dir().join("parakeet") }

const BIN: &str = "runtime/bin/sherpa-onnx-vad-with-offline-asr";

/// True for a finished Parakeet install (what Settings stores as the model path).
pub fn is_install(path: &Path) -> bool {
    supported() && path.join(MARKER).is_file() && artifacts().iter().flat_map(|a| a.keep).all(|(_, dest)| path.join(dest).is_file())
}

/// The entry for Settings' model list, shaped like the Whisper ones.
pub fn list_entry() -> Option<serde_json::Value> {
    supported().then(|| {
        let size: u64 = artifacts().iter().map(|a| a.size).sum();
        let d = dir();
        serde_json::json!({
            "model": { "id": ID, "name": NAME, "size": size, "hint": HINT },
            "path": is_install(&d).then(|| d.to_string_lossy().into_owned()),
        })
    })
}

pub fn delete() -> Result<(), String> {
    match fs::remove_dir_all(dir()) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

/// Download, check and unpack everything into a fresh folder, then put it in place. Reports
/// (bytes so far, total) across all the files. A cancelled or failed install leaves nothing.
pub fn install(cancel: &AtomicBool, progress: &mut dyn FnMut(u64, u64)) -> Result<PathBuf, String> {
    if !supported() { return Err("Parakeet is not available for this computer".into()) }
    let staging = crate::settings::private_tmp_file("parakeet", "")?;
    fs::create_dir(&staging).map_err(|e| e.to_string())?;
    let total: u64 = artifacts().iter().map(|a| a.size).sum();
    let mut before = 0u64;
    let mut get = |a: &Artifact, file: &Path| {
        let mut report = |done: u64| progress(before + done, total);
        let (allowed, source): (fn(&str) -> bool, _) = if a.base == RELEASES { (redirect_ok, "GitHub") } else { (crate::transcribe::redirect_ok, "Hugging Face") };
        let r = crate::transcribe::fetch_pinned(&format!("{}{}", a.base, a.path), a.size, a.sha256, file, allowed, source, cancel, &mut report);
        before += a.size;
        r
    };
    let r = install_into(&staging, &mut get);
    if r.is_err() { let _ = fs::remove_dir_all(&staging); }
    if r.is_ok() { progress(total, total) }
    r
}

/// `get` puts one checked download at the path it is given.
fn install_into(staging: &Path, get: &mut dyn FnMut(&Artifact, &Path) -> Result<(), String>) -> Result<PathBuf, String> {
    for a in artifacts() {
        let file = staging.join("download.part");
        get(a, &file)?;
        unpack(a, &file, staging)?;
        let _ = fs::remove_file(&file);
    }
    fs::write(staging.join(MARKER), "sherpa-onnx 2.0.4, Parakeet TDT 0.6B v3 int8, Silero VAD v5\n").map_err(|e| e.to_string())?;
    if !is_install(staging) { return Err("The download was incomplete; nothing was saved".into()) }
    let dest = dir();
    let _ = fs::remove_dir_all(&dest);
    fs::rename(staging, &dest).map_err(|e| e.to_string())?;
    Ok(dest)
}

/// Keep what `a` lists from the checked download `file`. Archives are opened with the system's
/// tar, naming each member, so nothing else in them is written.
fn unpack(a: &Artifact, file: &Path, staging: &Path) -> Result<(), String> {
    if !a.archive {
        let dest = staging.join(a.keep[0].1);
        if let Some(parent) = dest.parent() { fs::create_dir_all(parent).map_err(|e| e.to_string())?; }
        return fs::rename(file, dest).map_err(|e| e.to_string());
    }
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
        // A link in the archive could point anywhere: only plain files are kept.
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

/// GitHub sends release files to its asset servers; nothing else is followed. The SHA-256 check
/// is what proves the file is the pinned one.
pub fn redirect_ok(location: &str) -> bool {
    let Ok(uri) = location.parse::<ureq::http::Uri>() else { return false };
    let host = uri.host().unwrap_or_default().to_ascii_lowercase();
    uri.scheme_str() == Some("https") && uri.port().is_none()
        && matches!(host.as_str(), "release-assets.githubusercontent.com" | "objects.githubusercontent.com")
        && !uri.authority().is_some_and(|a| a.as_str().contains('@'))
}

fn args(install: &Path, wav: &Path) -> Vec<OsString> {
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).clamp(1, 4);
    let flag = |name: &str, rel: &str| -> OsString {
        let mut s = OsString::from(format!("--{name}="));
        s.push(install.join(rel));
        s
    };
    vec![
        flag("silero-vad-model", "silero_vad_v5.onnx"),
        flag("tokens", "model/tokens.txt"),
        flag("encoder", "model/encoder.int8.onnx"),
        flag("decoder", "model/decoder.int8.onnx"),
        flag("joiner", "model/joiner.int8.onnx"),
        "--model-type=nemo_transducer".into(),
        format!("--num-threads={threads}").into(),
        wav.into(),
    ]
}

/// One stretch of speech: start and end in seconds, and its words.
#[derive(Debug, PartialEq)]
struct Segment { start: f64, end: f64, text: String }

/// sherpa-onnx prints one `0.030 -- 3.852: words` line per stretch of speech.
fn segments(stdout: &str) -> Vec<Segment> {
    stdout.lines().filter_map(|line| {
        let (times, text) = line.split_once(": ")?;
        let (start, end) = times.split_once(" -- ")?;
        let (start, end) = (start.trim().parse::<f64>().ok()?, end.trim().parse::<f64>().ok()?);
        let text = text.trim();
        (start.is_finite() && end >= start && !text.is_empty()).then(|| Segment { start, end, text: text.to_string() })
    }).collect()
}

fn srt(segments: &[Segment]) -> String {
    let stamp = |t: f64| {
        let ms = (t * 1000.0).round() as u64;
        format!("{:02}:{:02}:{:02},{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
    };
    segments.iter().enumerate()
        .map(|(i, s)| format!("{}\n{} --> {}\n{}\n", i + 1, stamp(s.start), stamp(s.end), s.text))
        .collect::<Vec<_>>().join("\n")
}

/// Transcribe a 16 kHz mono WAV; writes `<out>.txt` (and `<out>.srt`), like whisper.cpp does.
pub fn run(install: &Path, wav: &Path, out: &Path, with_srt: bool) -> Result<String, String> {
    let bin = install.join(BIN);
    let o = Command::new(&bin).args(args(install, wav))
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).output()
        .map_err(|e| format!("could not run Parakeet ({}): {e}", bin.display()))?;
    if !o.status.success() {
        let err = String::from_utf8_lossy(&o.stderr);
        let tail: Vec<&str> = err.lines().filter(|l| !l.trim().is_empty()).collect();
        return Err(format!("Parakeet failed: {}", tail[tail.len().saturating_sub(2)..].join(" ")));
    }
    let segs = segments(&String::from_utf8_lossy(&o.stdout));
    let text = segs.iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join("\n");
    fs::write(out.with_extension("txt"), &text).map_err(|e| e.to_string())?;
    if with_srt { fs::write(out.with_extension("srt"), srt(&segs)).map_err(|e| e.to_string())?; }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::Digest;

    #[test]
    fn reads_sherpa_output() {
        let out = "0.030 -- 3.852: Ask not what your country can do for you.\n\
                   5.886 -- 10.784: Ne vous demandez pas ce que votre pays peut faire pour vous.\n\
                   7.0 -- 7.5: \nnot a line\n9 -- 1: backwards\n";
        let s = segments(out);
        assert_eq!(s.len(), 2);
        assert_eq!(s[1], Segment { start: 5.886, end: 10.784, text: "Ne vous demandez pas ce que votre pays peut faire pour vous.".into() });
        assert_eq!(srt(&s), "1\n00:00:00,030 --> 00:00:03,852\nAsk not what your country can do for you.\n\n\
                             2\n00:00:05,886 --> 00:00:10,784\nNe vous demandez pas ce que votre pays peut faire pour vous.\n");
        assert_eq!(srt(&[Segment { start: 3725.5, end: 3726.0, text: "x".into() }]), "1\n01:02:05,500 --> 01:02:06,000\nx\n");
    }

    #[test]
    fn arguments_name_the_installed_files() {
        let a = args(Path::new("/s/parakeet"), Path::new("/t/a.wav"));
        let a: Vec<&str> = a.iter().map(|s| s.to_str().unwrap()).collect();
        assert_eq!(a[0], "--silero-vad-model=/s/parakeet/silero_vad_v5.onnx");
        assert_eq!(a[2], "--encoder=/s/parakeet/model/encoder.int8.onnx");
        assert!(a.contains(&"--model-type=nemo_transducer"));
        assert_eq!(*a.last().unwrap(), "/t/a.wav");
    }

    #[test]
    fn pins_are_sound() {
        for a in MODEL.iter().chain([&VAD]).chain(RUNTIME.as_ref()) {
            assert!(a.sha256.len() == 64 && a.sha256.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
            assert!(a.size > 10_000 && a.size < 1_000_000_000);
            assert!(a.archive || a.keep.len() == 1);
            if a.base == RELEASES {
                assert!(a.path.starts_with("v2.0.4/") || a.path == VAD.path, "a model in a release can be replaced");
            } else {
                let commit = a.path.split('/').nth(1).unwrap();
                assert!(commit.len() == 40 && commit.chars().all(|c| c.is_ascii_hexdigit()), "pinned to a commit, not a branch");
            }
            for (member, dest) in a.keep {
                assert!(!dest.contains("..") && !dest.starts_with('/'), "{dest}");
                assert!(!member.contains("..") && !member.starts_with('/'), "{member}");
            }
        }
        assert!(artifacts().iter().flat_map(|a| a.keep).any(|(_, d)| *d == BIN) == supported());
    }

    #[test]
    fn redirects_only_to_github_assets() {
        assert!(redirect_ok("https://release-assets.githubusercontent.com/github-production-release-asset/531380835/x?sp=r"));
        assert!(redirect_ok("https://objects.githubusercontent.com/a"));
        for bad in ["http://release-assets.githubusercontent.com/a", "https://evil.com/release-assets.githubusercontent.com",
                    "https://release-assets.githubusercontent.com.evil.com/a", "https://x@release-assets.githubusercontent.com/a",
                    "https://release-assets.githubusercontent.com:444/a", "/relative", ""] {
            assert!(!redirect_ok(bad), "{bad}");
        }
    }

    #[test]
    fn an_unfinished_install_is_not_one() {
        let d = crate::settings::private_tmp_file("parakeet-test", "").unwrap();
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

    /// Live: downloads about 740 MB into `$HOME/…/caprec/parakeet` and transcribes a
    /// 16 kHz WAV. Point HOME at a scratch folder to leave your own alone. CAPREC_PARAKEET_FILES
    /// names a folder that already holds the downloads (checked the same way) instead:
    /// `HOME=/tmp/caprec-home CAPREC_PARAKEET_WAV=… cargo test -- --ignored live_parakeet --nocapture`
    #[test]
    #[ignore]
    fn live_parakeet() {
        let cancel = AtomicBool::new(false);
        let d = match std::env::var("CAPREC_PARAKEET_FILES") {
            _ if is_install(&dir()) => dir(),
            Ok(files) => {
                let staging = crate::settings::private_tmp_file("parakeet", "").unwrap();
                fs::create_dir(&staging).unwrap();
                install_into(&staging, &mut |a, to| {
                    let from = Path::new(&files).join(a.path.rsplit('/').next().unwrap());
                    let bytes = fs::read(&from).map_err(|e| format!("{}: {e}", from.display()))?;
                    let hex: String = sha2::Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
                    if bytes.len() as u64 != a.size || hex != a.sha256 { return Err(format!("{} does not match its pin", from.display())) }
                    fs::write(to, bytes).map_err(|e| e.to_string())
                }).unwrap()
            }
            Err(_) => install(&cancel, &mut |d, t| if d == t { println!("{d}/{t}") }).unwrap(),
        };
        assert!(is_install(&d));
        let wav = std::env::var("CAPREC_PARAKEET_WAV").expect("CAPREC_PARAKEET_WAV");
        let out = crate::settings::private_tmp_file("parakeet-live", "").unwrap();
        let started = std::time::Instant::now();
        let text = run(&d, Path::new(&wav), &out, true).unwrap();
        println!("{text}\n({:.1} s)\n{}", started.elapsed().as_secs_f64(), fs::read_to_string(out.with_extension("srt")).unwrap());
        assert!(!text.trim().is_empty());
        let _ = fs::remove_file(out.with_extension("txt"));
        let _ = fs::remove_file(out.with_extension("srt"));
    }
}
