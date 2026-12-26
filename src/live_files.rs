//! Files for Live: find one by name, open it, read it. Every rule is enforced here, in code, because
//! the model's arguments (and anything it read on screen or in a file) are untrusted input: only
//! visible files under the home folder, never secrets, programs or installers.

use std::path::{Path, PathBuf};
use std::process::Command;

const MAX_FOUND: usize = 15;
const MAX_READ_BYTES: u64 = 300_000;
pub const MAX_READ_CHARS: usize = 12_000;

/// What opens as a document. Anything else may run something: programs, installers, scripts, links, pages.
const DOCUMENTS: &[&str] = &["txt", "md", "rtf", "pdf", "log", "csv", "tsv", "json", "yaml", "yml", "xml", "doc", "docx", "odt", "pages",
    "xls", "xlsx", "ods", "numbers", "ppt", "pptx", "odp", "key", "epub", "ics", "vcf", "eml",
    "png", "jpg", "jpeg", "gif", "heic", "heif", "webp", "tif", "tiff", "bmp", "psd", "ai", "sketch", "fig",
    "mp3", "m4a", "wav", "aac", "flac", "aiff", "ogg", "mp4", "mov", "m4v", "avi", "mkv", "webm", "srt", "vtt"];
/// Names that hold secrets.
const SECRET_NAMES: &[&str] = &["secret", "password", "passwd", "credential", "token", "id_rsa", "id_ed25519", ".pem", ".key", ".p12",
    "keychain", "wallet", "seed", "private"];

/// The file's real location if Live may touch it: a visible file inside `home`, not a secret, not
/// in Library. Symlinks are resolved first, so a link cannot lead out.
pub fn allowed(home: &Path, path: &str) -> Result<PathBuf, String> {
    let expanded = path.strip_prefix("~/").map(|rest| home.join(rest)).unwrap_or_else(|| PathBuf::from(path));
    let home = home.canonicalize().map_err(|e| e.to_string())?;
    let real = expanded.canonicalize().map_err(|_| "No such file.".to_string())?;
    let inside = real.strip_prefix(&home).map_err(|_| "Only files in your home folder are allowed.".to_string())?;
    if !real.is_file() { return Err("That is not a file.".into()) }
    // iCloud Drive lives in the Library folder, but its files are the person's own documents.
    let icloud = inside.starts_with("Library/Mobile Documents");
    for part in inside.components() {
        let name = part.as_os_str().to_string_lossy().to_lowercase();
        if name.starts_with('.') || (name == "library" && !icloud) {
            return Err("Hidden files and the Library folder are off limits.".into());
        }
    }
    let name = real.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    if SECRET_NAMES.iter().any(|s| name.contains(s)) { return Err("That file looks like it holds secrets.".into()) }
    Ok(real)
}

fn extension(path: &Path) -> String { path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default() }

/// Files by name (part of it is enough), newest-looking first as the system search returns them.
pub fn find(home: &Path, query: &str) -> Result<Vec<String>, String> {
    let query = query.trim();
    if query.chars().count() < 2 || query.chars().count() > 100 { return Err("Give at least two letters of the file name.".into()) }
    let out = if cfg!(target_os = "macos") {
        Command::new("mdfind").arg("-onlyin").arg(home).arg("-name").arg(query).output()
    } else {
        // find -iname takes a pattern: the query is escaped so it only ever matches literally.
        let pattern: String = query.chars().flat_map(|c| if matches!(c, '*' | '?' | '[' | ']' | '\\') { vec!['\\', c] } else { vec![c] }).collect();
        Command::new("find").arg(home).args(["-maxdepth", "7", "-type", "f", "-iname"]).arg(format!("*{pattern}*")).output()
    }.map_err(|e| format!("Search failed: {e}"))?;
    let found: Vec<String> = String::from_utf8_lossy(&out.stdout).lines()
        .filter_map(|p| allowed(home, p).ok()).map(|p| p.to_string_lossy().into_owned()).take(MAX_FOUND).collect();
    Ok(found)
}

/// Open `path` in its default app, or in `app`.
pub fn open(home: &Path, path: &str, app: &str) -> Result<String, String> {
    let real = allowed(home, path)?;
    let ext = extension(&real);
    if !DOCUMENTS.contains(&ext.as_str()) { return Err(format!("Not opened: only documents, pictures, sound and video are, since others can run code (.{ext}).")) }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if real.metadata().map(|m| m.permissions().mode() & 0o111 != 0).unwrap_or(true) {
            return Err("Not opened: the file is executable.".into());
        }
    }
    // A name only: a path would start any bundle that was downloaded.
    let app = match app.trim() {
        "" => String::new(),
        name => crate::control::normalize_open(name).ok_or("Give `app` as the name of an app, like Preview.")?,
    };
    let mut cmd = if cfg!(target_os = "macos") {
        let mut c = Command::new("open");
        if !app.is_empty() { c.arg("-a").arg(&app); }
        c.arg("--");
        c
    } else {
        Command::new("xdg-open")
    };
    let status = cmd.arg(&real).status().map_err(|e| e.to_string())?;
    if !status.success() { return Err(if app.is_empty() { "Could not open the file.".into() } else { format!("Could not open it in {app}: is it installed?") }) }
    Ok(format!("Opened {}{}.", real.display(), if app.is_empty() { String::new() } else { format!(" in {app}") }))
}

/// A file's text, for a person who said yes to sending it: plain text only, cut at MAX_READ_CHARS.
pub fn read(home: &Path, path: &str) -> Result<(PathBuf, String), String> {
    let real = allowed(home, path)?;
    let size = real.metadata().map_err(|e| e.to_string())?.len();
    if size > MAX_READ_BYTES { return Err("That file is too large to read (300 KB at most).".into()) }
    let bytes = std::fs::read(&real).map_err(|e| e.to_string())?;
    if bytes.contains(&0) { return Err("That is not a text file.".into()) }
    let text = String::from_utf8(bytes).map_err(|_| "That is not a UTF-8 text file.".to_string())?;
    let total = text.chars().count();
    let mut shown: String = text.chars().take(MAX_READ_CHARS).collect();
    if total > MAX_READ_CHARS { shown.push_str(&format!("\n[cut: {MAX_READ_CHARS} of {total} characters]")) }
    Ok((real, shown))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> PathBuf {
        // A directory per test, not per process: the tests run in parallel and remove it at the end.
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let h = std::env::temp_dir().join(format!("caprec-files-{}-{n}", std::process::id())).join("home");
        for d in ["Documents", ".ssh", "Library/Keychains"] { std::fs::create_dir_all(h.join(d)).unwrap(); }
        for f in ["Documents/resume.md", "Documents/notes.txt", ".ssh/id_rsa", "Library/Keychains/a.txt", "Documents/my-password.txt", "Documents/run.command"] {
            std::fs::write(h.join(f), "hello").unwrap();
        }
        h
    }

    #[test]
    fn only_visible_non_secret_files_inside_home() {
        let h = home();
        assert!(allowed(&h, h.join("Documents/resume.md").to_str().unwrap()).is_ok());
        assert!(allowed(&h, "~/Documents/notes.txt").is_ok());
        for bad in [".ssh/id_rsa", "Library/Keychains/a.txt", "Documents/my-password.txt", "Documents", "Documents/missing.md"] {
            assert!(allowed(&h, h.join(bad).to_str().unwrap()).is_err(), "{bad}");
        }
        assert!(allowed(&h, "/etc/hosts").is_err());
        assert!(allowed(&h, "~/../../../etc/hosts").is_err());
        let link = h.join("Documents/link.txt");
        std::os::unix::fs::symlink("/etc/hosts", &link).unwrap();
        assert!(allowed(&h, link.to_str().unwrap()).is_err(), "a symlink out of home");
        std::fs::remove_dir_all(h.parent().unwrap()).unwrap();
    }

    #[test]
    fn icloud_files_are_allowed_and_the_rest_of_library_is_not() {
        let h = home();
        let drive = h.join("Library/Mobile Documents/com~apple~CloudDocs");
        std::fs::create_dir_all(&drive).unwrap();
        for f in ["budget.numbers", "passwords.txt", ".hidden"] { std::fs::write(drive.join(f), "x").unwrap(); }
        assert!(allowed(&h, drive.join("budget.numbers").to_str().unwrap()).is_ok());
        assert!(allowed(&h, drive.join("passwords.txt").to_str().unwrap()).is_err());
        assert!(allowed(&h, drive.join(".hidden").to_str().unwrap()).is_err());
        assert!(allowed(&h, "~/Library/Keychains/a.txt").is_err());
        std::fs::remove_dir_all(h.parent().unwrap()).unwrap();
    }

    #[test]
    fn only_documents_open_and_only_in_an_installed_app() {
        let h = home();
        for f in ["x.html", "x.svg", "x.fileloc", "x.url", "x.mpkg", "x.saver", "x.applescript", "x.iso", "x.jnlp", "x.py", "x"] {
            std::fs::write(h.join("Documents").join(f), "x").unwrap();
            assert!(open(&h, &format!("~/Documents/{f}"), "").unwrap_err().starts_with("Not opened"), "{f}");
        }
        for app in ["/Users/x/Downloads/evil.app", "../evil", "a\nb"] {
            assert!(open(&h, "~/Documents/notes.txt", app).unwrap_err().contains("name of an app"), "{app}");
        }
        std::fs::remove_dir_all(h.parent().unwrap()).unwrap();
    }

    #[test]
    fn code_files_are_not_opened_and_text_is_read_and_cut() {
        let h = home();
        assert!(open(&h, h.join("Documents/run.command").to_str().unwrap(), "").unwrap_err().contains("run code"));
        std::fs::write(h.join("Documents/long.md"), "x".repeat(MAX_READ_CHARS + 50)).unwrap();
        let (_, text) = read(&h, "~/Documents/long.md").unwrap();
        assert!(text.contains("[cut:") && text.starts_with("xxx"));
        std::fs::write(h.join("Documents/bin.dat"), [0u8, 1, 2]).unwrap();
        assert!(read(&h, "~/Documents/bin.dat").is_err());
        std::fs::remove_dir_all(h.parent().unwrap()).unwrap();
    }
}
