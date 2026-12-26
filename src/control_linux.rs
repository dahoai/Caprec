//! Linux: what is in front and how to click and type there. With X11, `xdotool` does both. With Wayland
//! on GNOME, Caprec's extension tells what is in front (`gnome.rs`) and the desktop portal clicks and
//! types (`portal.rs`). Other Wayland desktops tell no app what is in front, so Live refuses there.

use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::thread::sleep;
use std::time::Duration;

use super::{AppInfo, Button, Layout, chord_parts};
use crate::gnome::{self, Look, Under, Window};
use crate::sys::wayland;
use crate::{policy, portal};

fn run(args: &[&str]) -> Result<String, String> {
    let out = Command::new("xdotool").args(args).stdin(Stdio::null()).output()
        .map_err(|_| "Live control on Linux needs xdotool installed.".to_string())?;
    if !out.status.success() {
        return Err("xdotool could not perform that action.".into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// The windows on screen, as far as the desktop tells: on X11 only the one in front.
fn look(at: Option<(f64, f64)>) -> Result<Look, String> {
    if wayland() { return gnome::look(at) }
    let (about, pid) = (run(&["getactivewindow", "getwindowclassname"])?, run(&["getactivewindow", "getwindowpid"]).ok().and_then(|p| p.parse().ok()).unwrap_or(0));
    if about.is_empty() { return Err("No app is in front.".into()) }
    let title = run(&["getactivewindow", "getwindowname"]).unwrap_or_default();
    let id = run(&["getactivewindow"])?.parse().unwrap_or(0);
    Ok(Look { windows: vec![Window { id, name: about.clone(), about, title, pid, ..Window::default() }], front: Some(0), ..Look::default() })
}

pub(super) fn yield_focus() { if wayland() { gnome::step_back() } }

pub(super) fn front_pid() -> Option<i32> { look(None).ok()?.front().map(|w| w.pid) }

/// The number of the window in front.
pub fn front_window() -> Option<u64> { look(None).ok()?.front().map(|w| w.id) }

pub(super) fn front_app() -> Option<String> { look(None).ok()?.front().map(|w| w.about.clone()) }

pub fn app_info(pid: i32) -> Option<AppInfo> {
    // A click on the desktop's own bar, menus or notifications: they belong to no window.
    if pid == gnome::SHELL { return Some(AppInfo { pid, id: "gnome-shell".into(), name: "The desktop's own bar".into(), ..AppInfo::default() }) }
    let look = look(None).ok()?;
    look.front().filter(|w| w.pid == pid).or_else(|| look.windows.iter().find(|w| w.pid == pid)).map(info)
}

pub fn running_apps() -> Vec<AppInfo> { look(None).map(|l| l.windows.iter().map(info).collect()).unwrap_or_default() }

fn info(w: &Window) -> AppInfo {
    AppInfo { pid: w.pid, id: w.about.clone(), name: w.name.clone(), browser: policy::known_browser(&w.about), electron: false }
}

/// The title of the window in front, when it belongs to `pid`.
pub fn front_title(pid: i32) -> Option<String> { look(None).ok()?.front().filter(|w| w.pid == pid).map(|w| w.title.clone()) }

/// The process a click at this place would go to, and whether that is the window in front. X11 says it only
/// once the pointer is there (`may_click`). No answer counts as GNOME's own, which is never clicked.
pub fn owner_at(at: (f64, f64)) -> Option<(i32, bool)> {
    if !wayland() { return None }
    let Ok(look) = gnome::look(Some(at)) else { return Some((gnome::SHELL, false)) };
    match look.under {
        Under::Shell => Some((gnome::SHELL, false)),
        Under::Nothing => None,
        // Clicks go through Caprec's own panel while Live acts, to what is behind it.
        Under::Window(i) => look.windows.iter().enumerate().skip(i).find(|(n, w)| (*n == i || w.holds(at)) && !w.lets_clicks_through())
            .map(|(n, w)| (w.pid, look.front == Some(n))),
    }
}

/// The last look before each click, key and piece of text. No answer means no input.
pub(super) fn input_blocked() -> Option<String> {
    let look = match look(None) { Ok(look) => look, Err(why) => return Some(format!("Live can't tell which app is in front, so it does nothing: {why}")) };
    let Some(front) = look.front() else { return Some("No app is in front. Open one first.".into()) };
    match look.field {
        gnome::PASSWORD | gnome::PIN => return Some("A password field is active, so Live will not click, type or press keys. Ask the user to take over.".into()),
        gnome::TERMINAL => return policy::no_input_app("terminal", &front.name),
        _ => {}
    }
    policy::no_input_app(&front.about, &front.name)
}

pub(super) fn self_has_focus() -> bool {
    look(None).is_ok_and(|l| l.front().is_some_and(|w| if wayland() { w.pid == std::process::id() as i32 } else { w.title.to_ascii_lowercase().contains("caprec") }))
}

pub fn ready(ask: bool) -> Result<(), String> {
    if wayland() {
        return if ask { gnome::turn_on() } else if portal::controls() { Ok(()) } else { Err("GNOME no longer lets Live click and type. Start Live again.".into()) };
    }
    match Command::new("xdotool").arg("version").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status() {
        Ok(s) if s.success() => Ok(()),
        _ => Err("Live control on Linux needs xdotool installed.".into()),
    }
}

pub fn begin() -> Result<(), String> { if wayland() { portal::begin_control() } else { Ok(()) } }
pub fn end() { portal::end_control() }

/// Device pixels per logical point of the display Live acts on: xdotool works in pixels,
/// Live in the logical points Tauri reports (they differ on a HiDPI X11 desktop).
static SCALE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0x3FF0_0000_0000_0000); // 1.0

pub fn set_pixel_scale(scale: f64) {
    let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    SCALE.store(scale.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

fn scale() -> f64 { f64::from_bits(SCALE.load(std::sync::atomic::Ordering::Relaxed)) }

pub fn cursor() -> Option<(f64, f64)> {
    if wayland() { return gnome::look(None).ok().map(|l| l.pointer) }
    let text = run(&["getmouselocation", "--shell"]).ok()?;
    let mut x = None;
    let mut y = None;
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("X=") { x = v.parse().ok(); }
        if let Some(v) = line.strip_prefix("Y=") { y = v.parse().ok(); }
    }
    let k = scale();
    x.zip(y).map(|(x, y): (f64, f64)| (x / k, y / k))
}
pub fn moved_away(expected: (f64, f64)) -> bool {
    let Some(now) = cursor() else { return false };
    ((now.0 - expected.0).powi(2) + (now.1 - expected.1).powi(2)).sqrt() > super::POINTER_TOLERANCE
}
pub fn recent_keyboard_input() -> bool { false }
/// Where Live, or the person before a request, left the pointer (GNOME). Anywhere else is the person's hand.
static LEFT_AT: Mutex<Option<(f64, f64)>> = Mutex::new(None);

pub(super) fn arm_takeover() { *LEFT_AT.lock().unwrap() = if wayland() { cursor() } else { None } }
pub(super) fn took_over() -> bool {
    let left = *LEFT_AT.lock().unwrap();
    left.is_some_and(moved_away)
}
pub fn move_to(point: (f64, f64)) -> Result<(), String> {
    if wayland() { return glide(point) }
    let k = scale();
    run(&["mousemove", &format!("{:.0}", point.0 * k), &format!("{:.0}", point.1 * k)]).map(|_| ())
}

/// Move by what is missing until the pointer is there (GNOME). It is not when a hand holds it back.
fn glide(point: (f64, f64)) -> Result<(), String> {
    for _ in 0..6 {
        let look = gnome::look(None)?;
        let (dx, dy) = (point.0 - look.pointer.0, point.1 - look.pointer.1);
        if dx.abs() < 1.0 && dy.abs() < 1.0 {
            *LEFT_AT.lock().unwrap() = Some(look.pointer);
            return Ok(());
        }
        portal::motion(dx * look.scale, dy * look.scale)?;
        sleep(Duration::from_millis(12));
    }
    Err("Paused · You took control".into())
}

/// What the click would really land on, asked at the last moment, with the pointer there: never Caprec's own
/// windows, where the person answers, the desktop's own bar, a terminal or a password manager.
fn may_click(at: (f64, f64)) -> Result<(), String> {
    if !wayland() {
        // Only the app in front was judged: its menus are windows of the same app.
        let under = run(&["getmouselocation", "--shell"])?.lines().find_map(|l| l.strip_prefix("WINDOW=").map(str::to_string)).unwrap_or_default();
        let front = run(&["getactivewindow"])?;
        let app = |window: &str| run(&["getwindowclassname", window]).ok().filter(|c| !c.is_empty());
        return if under == front || app(&under).is_some_and(|a| Some(a) == app(&front)) { Ok(()) }
            else { Err("Another window is at that place. Open its app first, then look again.".into()) };
    }
    let look = gnome::look(Some(at))?;
    match look.under {
        Under::Shell => Err("That place is the desktop's own bar, menu or notification, so Live does not click it.".into()),
        Under::Nothing => Ok(()),
        Under::Window(i) => {
            let w = &look.windows[i];
            if w.pid == std::process::id() as i32 { return Err("Caprec's own window is over that place. Ask the user to move it.".into()) }
            policy::no_input_app(&w.about, &w.name).map_or(Ok(()), Err)
        }
    }
}

const LEFT: i32 = 0x110; // evdev's BTN_LEFT
const RIGHT: i32 = 0x111;

pub fn click(point: (f64, f64), button: Button, count: i64) -> Result<(), String> {
    move_to(point)?;
    if wayland() {
        for _ in 0..count {
            may_click(point)?; // the first press may have opened something there
            portal::click(match button { Button::Left => LEFT, Button::Right => RIGHT }, || { sleep(Duration::from_millis(25)); Ok(()) })?;
            sleep(Duration::from_millis(60));
        }
        return Ok(());
    }
    may_click(point)?;
    let button = match button { Button::Left => "1", Button::Right => "3" };
    run(&["click", "--repeat", &count.to_string(), "--delay", "60", button]).map(|_| ())
}
pub fn drag(from: (f64, f64), to: (f64, f64)) -> Result<(), String> {
    move_to(from)?;
    let glide_to = |to: (f64, f64)| -> Result<(), String> {
        for i in 1..=10 {
            let t = f64::from(i) / 10.0;
            move_to((from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t))?;
            sleep(Duration::from_millis(12));
        }
        Ok(())
    };
    if wayland() {
        may_click(from)?;
        may_click(to)?;
        return portal::click(LEFT, || glide_to(to));
    }
    run(&["mousedown", "1"])?;
    let moved = glide_to(to);
    run(&["mouseup", "1"]).and(moved)
}
pub fn scroll(dy: i64) -> Result<(), String> {
    let button = if dy < 0 { "4" } else { "5" };
    may_click(cursor().ok_or("Could not read the pointer position")?)?;
    let times = ((dy.abs() as f64 / 100.0).ceil() as i64).clamp(1, 20);
    if wayland() {
        for _ in 0..times { portal::wheel(if dy < 0 { -1 } else { 1 })?; sleep(Duration::from_millis(8)); }
        return Ok(());
    }
    run(&["click", "--repeat", &times.to_string(), button]).map(|_| ())
}
/// The characters every keyboard layout in use can type: GNOME drops the others without a word.
pub fn layout() -> Layout {
    use gtk::gdk::{Display, Keymap, keys::Key};
    let Some(keymap) = (if wayland() { Display::default() } else { None }).and_then(|d| Keymap::for_display(&d)) else { return Layout::new() };
    let groups = |key: Key| keymap.entries_for_keyval(*key).iter().map(|k| k.group()).collect::<std::collections::HashSet<_>>();
    // The key left of S has a letter in every layout, so it tells how many there are.
    const LETTER_KEY: u32 = 38;
    let all = keymap.entries_for_keycode(LETTER_KEY).iter().map(|(k, _)| k.group()).collect::<std::collections::HashSet<_>>().len();
    (' '..='\u{17f}').chain(['€', '’', '–', '—', '…']).filter(|c| all > 0 && (*c == ' ' || !c.is_control() && groups(Key::from_unicode(*c)).len() == all))
        .map(|c| (c, 0)).collect()
}

const CTRL: u32 = 0xffe3;
const SHIFT: u32 = 0xffe1;
const ALT: u32 = 0xffe9;

/// The X11 key symbol of a key named in a shortcut (GNOME).
fn key_symbol(key: &str) -> Option<u32> {
    Some(match key {
        "enter" | "return" => 0xff0d,
        "escape" | "esc" => 0xff1b,
        "tab" => 0xff09,
        "space" => 0x20,
        "backspace" => 0xff08,
        "delete" | "del" => 0xffff,
        "home" => 0xff50,
        "left" => 0xff51,
        "up" => 0xff52,
        "right" => 0xff53,
        "down" => 0xff54,
        "pageup" => 0xff55,
        "pagedown" => 0xff56,
        "end" => 0xff57,
        _ => {
            if let Some(n) = key.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()).filter(|n| (1..=12).contains(n)) { return Some(0xffbd + n) }
            let mut chars = key.chars();
            let c = chars.next().filter(|c| chars.next().is_none() && !c.is_control())?;
            char_symbol(c)
        }
    })
}

fn char_symbol(c: char) -> u32 { *gtk::gdk::keys::Key::from_unicode(c) }

pub fn press(chord: &str, _layout: &Layout) -> Result<(), String> {
    let (flags, key) = chord_parts(chord)?;
    // xdotool would take "36" for a key's number, and that one is Enter.
    let symbol = key_symbol(&key).ok_or_else(|| format!("Unknown key: {key}"))?;
    if wayland() {
        let mut keys: Vec<u32> = [(super::FLAG_CONTROL, CTRL), (super::FLAG_ALT, ALT), (super::FLAG_SHIFT, SHIFT)].iter().filter(|(f, _)| flags & f != 0).map(|(_, k)| *k).collect();
        keys.push(symbol);
        return portal::chord(&keys);
    }
    let mut parts: Vec<String> = Vec::new();
    if flags & super::FLAG_CONTROL != 0 { parts.push("ctrl".into()); }
    if flags & super::FLAG_ALT != 0 { parts.push("alt".into()); }
    if flags & super::FLAG_SHIFT != 0 { parts.push("shift".into()); }
    let key = match key.as_str() {
        "enter" | "return" => "Return".to_string(),
        "escape" | "esc" => "Escape".to_string(),
        "tab" => "Tab".to_string(),
        "space" => "space".to_string(),
        "backspace" => "BackSpace".to_string(),
        "delete" => "Delete".to_string(),
        "left" => "Left".to_string(),
        "right" => "Right".to_string(),
        "up" => "Up".to_string(),
        "down" => "Down".to_string(),
        "home" => "Home".to_string(),
        "end" => "End".to_string(),
        "pageup" => "Prior".to_string(),
        "pagedown" => "Next".to_string(),
        other => other.to_string(),
    };
    parts.push(key);
    run(&["key", &parts.join("+")]).map(|_| ())
}
/// Time for an app to take what was pasted, before anything else is typed or copied.
const PASTE: Duration = Duration::from_millis(400);

/// Text cut where the front window must be looked at again: short runs, with Enter and Tab on their own.
pub fn pieces(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut room = 0;
    for c in text.replace("\r\n", "\n").replace('\r', "\n").chars() {
        let key = matches!(c, '\n' | '\t');
        if key || room == 0 { out.push(String::new()); room = 20; }
        out.last_mut().unwrap().push(c);
        room = if key { 0 } else { room - 1 };
    }
    out
}

/// Type one of `pieces`.
pub fn type_text(text: &str, layout: &Layout) -> Result<(), String> {
    if wayland() {
        return match text {
            "\n" => portal::chord(&[0xff0d]),
            "\t" => portal::chord(&[0xff09]).map(|_| sleep(Duration::from_millis(80))), // the next field takes the keyboard
            _ if text.chars().all(|c| layout.contains_key(&c)) => text.chars().try_for_each(|c| {
                sleep(Duration::from_millis(4));
                portal::chord(&[char_symbol(c)])
            }),
            _ => {
                gnome::copy(text)?;
                portal::chord(&[CTRL, char_symbol('v')])?;
                sleep(PASTE);
                Ok(())
            }
        };
    }
    run(&["type", "--clearmodifiers", "--delay", "12", "--", text]).map(|_| ())
}
pub fn find_apps(query: &str) -> Result<Vec<String>, String> {
    let mut names: Vec<String> = Vec::new();
    let home = crate::settings::home();
    let dirs = [
        std::path::PathBuf::from("/usr/share/applications"),
        std::path::PathBuf::from("/usr/local/share/applications"),
        home.join(".local/share/applications"),
    ];
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("desktop") { continue; }
            let fallback = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_string();
            let name = std::fs::read_to_string(&path).ok()
                .and_then(|text| text.lines().find_map(|line| {
                    line.strip_prefix("Name=").map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
                }))
                .unwrap_or(fallback);
            if !name.is_empty() { names.push(name); }
        }
    }
    Ok(super::filter_apps(names, query))
}

fn desktop_id(name: &str) -> Option<String> {
    let home = crate::settings::home();
    let dirs = [
        std::path::PathBuf::from("/usr/share/applications"),
        std::path::PathBuf::from("/usr/local/share/applications"),
        home.join(".local/share/applications"),
    ];
    let wanted = name.to_ascii_lowercase();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("desktop") { continue; }
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_string();
            let display = std::fs::read_to_string(&path).ok()
                .and_then(|text| text.lines().find_map(|line| line.strip_prefix("Name=").map(|v| v.trim().to_string())));
            if stem.eq_ignore_ascii_case(&wanted) || display.is_some_and(|d| d.eq_ignore_ascii_case(name)) {
                return Some(stem);
            }
        }
    }
    None
}

pub fn open_app(name: &str) -> Result<(), String> {
    let program = match name {
        "calendar" => "gnome-calendar",
        "mail" => "thunderbird",
        "calculator" => "gnome-calculator",
        "notes" => "gnome-text-editor",
        "files" => "xdg-open",
        "browser" => "xdg-open",
        "settings" => "gnome-control-center",
        "music" => "rhythmbox",
        "camera" => "cheese",
        "spotify" => "spotify",
        "chrome" => "google-chrome",
        "slack" => "slack",
        "textedit" | "notepad" => "gedit",
        other => {
            return match desktop_id(other) {
                Some(id) => {
                    let status = Command::new("gtk-launch").arg(&id).stdin(Stdio::null()).stdout(Stdio::null())
                        .stderr(Stdio::null()).status().map_err(|_| "Could not start the app launcher.".to_string())?;
                    if status.success() { Ok(()) } else { Err(format!("Could not open \"{other}\".")) }
                }
                None => Err(format!("No installed app matches \"{other}\". Use find_app to see what is installed.")),
            };
        }
    };
    let mut command = Command::new(program);
    // Only the openers take an argument; the alias itself would open a file named "notes".
    match name {
        "files" => { command.arg(crate::settings::home().join("")); }
        "browser" => { command.arg("https://www.google.com"); }
        _ => {}
    }
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .spawn().map_err(|_| "Could not open that app.".to_string())?;
    // Reap it when it exits, so launches leave no zombie processes.
    std::thread::spawn(move || { let _ = child.wait(); });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_have_their_symbol() {
        for (key, symbol) in [("enter", 0xff0d), ("tab", 0xff09), ("f5", 0xffc2), ("a", 0x61), ("/", 0x2f), ("é", 0xe9), ("€", 0x20ac)] {
            assert_eq!(key_symbol(key), Some(symbol), "{key}");
        }
        for unknown in ["", "f13", "super", "ab"] { assert_eq!(key_symbol(unknown), None, "{unknown}"); }
    }

    #[test]
    fn text_is_cut_at_every_key_that_acts() {
        assert_eq!(pieces("ab\nc\t\r\nd"), ["ab", "\n", "c", "\t", "\n", "d"]);
        assert_eq!(pieces(&"é".repeat(45)).iter().map(|p| p.chars().count()).collect::<Vec<_>>(), [20, 20, 5]);
        assert!(pieces("").is_empty());
    }

    /// Live, on GNOME with Wayland, with the extension installed for this test program and the window of
    /// `tests/gnome/window.py` open: see `tests/gnome/run.sh`, which does all of it without a screen.
    #[test]
    #[ignore]
    fn live_gnome() {
        gtk::init().unwrap();
        ready(true).unwrap();
        assert!(ready(false).is_err(), "no input before the person allowed it");
        assert!(move_to((10.0, 10.0)).is_err());
        begin().unwrap();
        sleep(Duration::from_millis(500));
        let layout = layout();
        assert!(layout.contains_key(&'a') && layout.contains_key(&'Z') && layout.contains_key(&' ') && !layout.contains_key(&'漢'), "{layout:?}");

        let l = look(None).unwrap();
        let w = l.front().unwrap().clone();
        assert_eq!((w.title.as_str(), front_pid(), front_title(w.pid)), ("Entry test", Some(w.pid), Some("Entry test".into())));
        assert_eq!(input_blocked(), None);
        // The window has a text field, a password field and a text area, from top to bottom.
        let x = w.frame.x + w.frame.w / 2.0;
        let (field, password, area) = ((x, w.frame.y + 65.0), (x, w.frame.y + 100.0), (x, w.frame.y + 220.0));
        assert_eq!(owner_at(field), Some((w.pid, true)));
        assert_eq!(owner_at((960.0, 8.0)), Some((gnome::SHELL, false)));
        assert!(may_click((960.0, 8.0)).is_err() && may_click(field).is_ok());

        arm_takeover();
        click(field, Button::Left, 1).unwrap();
        assert!(!took_over(), "Live's own move is not the person's");
        let write = |text: &str| pieces(text).iter().for_each(|p| type_text(p, &layout).unwrap());
        write("Hello World 42!");
        press("primary+a", &layout).unwrap();
        write("Zoé à 漢字, 5 €");
        click(area, Button::Left, 1).unwrap();
        write("one\ntwo ça\tthree\r\n/end");
        sleep(Duration::from_millis(500));
        let written = std::fs::read_to_string(std::env::var("WRITTEN").unwrap()).unwrap();
        assert_eq!(written.trim(), "('Zoé à 漢字, 5 €', '', 'one\\ntwo ça\\tthree\\n/end')");

        // A hand on the mouse.
        portal::motion(40.0, 0.0).unwrap();
        sleep(Duration::from_millis(50));
        assert!(took_over());

        click(password, Button::Left, 1).unwrap();
        sleep(Duration::from_millis(400));
        assert!(input_blocked().unwrap().contains("password"));

        let mut terminal = Command::new("ptyxis").arg("--standalone").spawn().unwrap();
        for _ in 0..50 { if front_pid() != Some(w.pid) { break } sleep(Duration::from_millis(100)); }
        sleep(Duration::from_millis(500));
        let why = input_blocked();
        let front = look(None).unwrap().front().cloned();
        let over = front.as_ref().map(|t| may_click((t.frame.x + 100.0, t.frame.y + 100.0)));
        let _ = terminal.kill().and_then(|_| terminal.wait());
        assert!(why.unwrap().contains("terminal"), "{front:?}");
        assert!(over.unwrap().is_err());
        end();
        assert!(ready(false).is_err() && press("a", &layout).is_err(), "nothing is pressed after the end");
    }
}
