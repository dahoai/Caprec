//! The desktop portal (xdg-desktop-portal), for Wayland desktops that let no app read the screen
//! directly (GNOME, KDE). The desktop asks the person, then hands over an image or a video stream.
//! Spoken over D-Bus with the GLib that GTK already brings.

use std::collections::HashMap;
use std::os::fd::{FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use std::{fs, thread};

use gtk::gio::{self, prelude::*};
use gtk::glib::variant::ObjectPath;
use gtk::glib::{MainContext, Variant};

const BUS: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const SCREENCAST: &str = "org.freedesktop.portal.ScreenCast";
/// Time for the person to answer the desktop's window.
const ANSWER: Duration = Duration::from_secs(120);

type Dict = HashMap<String, Variant>;

/// The one connection, kept open: GLib closes it when nobody holds it, and the desktop then ends the
/// sessions opened on it and forgets which app this is.
pub fn bus() -> Result<gio::DBusConnection, String> {
    static BUS_LINE: Mutex<Option<gio::DBusConnection>> = Mutex::new(None);
    let mut line = BUS_LINE.lock().unwrap();
    if let Some(open) = line.as_ref().filter(|b| !b.is_closed()) { return Ok(open.clone()) }
    let new = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).map_err(|e| format!("no session bus: {e}"))?;
    *line = Some(new.clone());
    Ok(new)
}

fn call(bus: &gio::DBusConnection, path: &str, interface: &str, method: &str, args: &Variant) -> Result<Variant, String> {
    bus.call_sync(Some(BUS), path, interface, method, Some(args), None, gio::DBusCallFlags::NONE, 10_000, gio::Cancellable::NONE)
        .map_err(|e| format!("the desktop portal refused {method}: {e}"))
}

fn token() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    format!("caprec{}_{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
}

/// Call a portal method that answers later, with a Response signal, and wait for that answer.
/// `args` gets the options (with the handle token in them) and returns the method's arguments.
fn request(interface: &str, method: &str, mut options: Dict, args: impl FnOnce(Dict) -> Variant) -> Result<Dict, String> {
    let bus = bus()?;
    let token = token();
    let sender = bus.unique_name().ok_or("no session bus name")?.trim_start_matches(':').replace('.', "_");
    let handle = format!("{PATH}/request/{sender}/{token}");
    options.insert("handle_token".into(), token.to_variant());
    // Signals arrive on the context that is the thread's default when subscribing: a private one
    // here, so this waits on any thread without running the app's own events.
    let context = MainContext::new();
    context.with_thread_default(|| {
        let (tx, rx) = mpsc::channel();
        let id = bus.signal_subscribe(Some(BUS), Some("org.freedesktop.portal.Request"), Some("Response"), Some(&handle), None,
            gio::DBusSignalFlags::NONE, move |_, _, _, _, _, answer| { let _ = tx.send(answer.get::<(u32, Dict)>()); });
        let answer = call(&bus, PATH, interface, method, &args(options)).and_then(|_| {
            let deadline = Instant::now() + ANSWER;
            loop {
                while context.iteration(false) {}
                match rx.try_recv() {
                    Ok(Some((0, results))) => return Ok(results),
                    Ok(Some((1, _))) => return Err("cancelled".to_string()),
                    Ok(_) => return Err(format!("the desktop portal could not do {method}")),
                    Err(_) if Instant::now() >= deadline => {
                        let _ = call(&bus, &handle, "org.freedesktop.portal.Request", "Close", &().to_variant());
                        return Err("nobody answered the desktop's permission window".into());
                    }
                    Err(_) => thread::sleep(Duration::from_millis(15)),
                }
            }
        });
        bus.signal_unsubscribe(id);
        answer
    }).map_err(|e| e.to_string())?
}

fn open_session(interface: &str) -> Result<String, String> {
    let results = request(interface, "CreateSession", Dict::from([("session_handle_token".into(), token().to_variant())]), |o| (o,).to_variant())?;
    results.get("session_handle").and_then(|v| v.get()).ok_or_else(|| "the desktop portal opened no session".into())
}

fn close_session(session: &str) {
    if let Err(e) = bus().and_then(|b| call(&b, session, "org.freedesktop.portal.Session", "Close", &().to_variant())) {
        eprintln!("caprec: {e}");
    }
}

/// A permission the person gave is remembered with a token that works once: keep the new one.
fn keep_permission(file: &Path, results: &Dict) {
    match results.get("restore_token").and_then(|v| v.get::<String>()) {
        Some(t) => if let Err(e) = crate::settings::write_atomic(file, t.as_bytes(), 0o600) { eprintln!("caprec: permission not saved: {e}") },
        None => { let _ = fs::remove_file(file); }
    }
}

/// Tell the portal which app this is, before any other call: it gives shortcuts only to a known app,
/// and shows its name when it asks. The identity needs a .desktop file named after it; the packages'
/// own one is named after the product, so a hidden one is written for this user.
pub fn introduce(id: &str) -> Result<(), String> {
    let data = std::env::var_os("XDG_DATA_HOME").filter(|d| !d.is_empty()).map(PathBuf::from)
        .unwrap_or_else(|| crate::settings::home().join(".local/share"));
    let file = data.join(format!("applications/{id}.desktop"));
    let exe = crate::sys::program().map_err(|e| e.to_string())?;
    let entry = format!("[Desktop Entry]\nType=Application\nName=Caprec\nExec={}\nIcon=caprec\nNoDisplay=true\n",
        crate::sys::desktop_quote(&exe.display().to_string()));
    if fs::read_to_string(&file).ok().as_deref() != Some(&entry) {
        if let Some(dir) = file.parent() { fs::create_dir_all(dir).map_err(|e| e.to_string())? }
        fs::write(&file, entry).map_err(|e| format!("{}: {e}", file.display()))?;
    }
    call(&bus()?, PATH, "org.freedesktop.host.portal.Registry", "Register", &(id, Dict::new()).to_variant()).map(|_| ())
}

// ---------- shortcuts ----------

const SHORTCUTS: &str = "org.freedesktop.portal.GlobalShortcuts";

/// A shortcut to ask for: the action's id, what it does (shown by the desktop) and the wanted keys.
#[derive(Clone, PartialEq)]
pub struct Wanted { pub id: &'static str, pub about: &'static str, pub keys: String }

struct Listener { wanted: Vec<Wanted>, context: MainContext, stop: Arc<AtomicBool>, thread: thread::JoinHandle<()> }
static LISTENER: Mutex<Option<Listener>> = Mutex::new(None);

/// Ask the desktop for these shortcuts and call `on(id, pressed)` for each press and release. The
/// person confirms them once, and the desktop keeps the keys from then on. Returns at once;
/// `failed` hears why it could not be done. The same set again changes nothing while it is on.
pub fn listen_shortcuts(wanted: Vec<Wanted>, on: impl Fn(&str, bool) + Send + 'static, failed: impl Fn(&str) + Send + 'static) {
    let mut current = LISTENER.lock().unwrap();
    // One that ended was refused or failed: saving the settings again asks again.
    if current.as_ref().is_some_and(|l| l.wanted == wanted && !l.thread.is_finished()) { return }
    let old = current.take();
    let (context, stop) = (MainContext::new(), Arc::new(AtomicBool::new(false)));
    let (context2, stop2, wanted2) = (context.clone(), stop.clone(), wanted.clone());
    let thread = thread::spawn(move || {
        if let Some(l) = old { // its session must be closed before the keys can be asked for again
            l.stop.store(true, Ordering::SeqCst);
            l.context.wakeup();
            let _ = l.thread.join();
        }
        let done = context2.with_thread_default(|| hold_shortcuts(&context2, &stop2, &wanted2, on));
        if let Err(e) = done.map_err(|e| e.to_string()).and_then(|r| r) { failed(&e) }
    });
    *current = Some(Listener { wanted, context, stop, thread });
}

fn hold_shortcuts(context: &MainContext, stop: &AtomicBool, wanted: &[Wanted], on: impl Fn(&str, bool) + 'static) -> Result<(), String> {
    let bus = bus()?;
    let session = open_session(SHORTCUTS)?;
    let path = ObjectPath::try_from(session.clone()).map_err(|e| e.to_string())?;
    let ours = session.clone();
    let id = bus.signal_subscribe(Some(BUS), Some(SHORTCUTS), None, Some(PATH), None, gio::DBusSignalFlags::NONE,
        move |_, _, _, _, signal, args| {
            if !matches!(signal, "Activated" | "Deactivated") || args.n_children() < 2 { return }
            if args.child_value(0).str() != Some(&ours) { return }
            if let Some(id) = args.child_value(1).str() { on(id, signal == "Activated") }
        });
    let list: Vec<(String, Dict)> = wanted.iter().map(|w| (w.id.to_string(), Dict::from([
        ("description".into(), w.about.to_variant()), ("preferred_trigger".into(), w.keys.to_variant()),
    ]))).collect();
    let bound = request(SHORTCUTS, "BindShortcuts", Dict::new(), |o| (path, list, "", o).to_variant());
    while bound.is_ok() && !stop.load(Ordering::SeqCst) { context.iteration(true); }
    bus.signal_unsubscribe(id);
    close_session(&session);
    bound.map(|_| ())
}

/// "Alt+Shift+F" as the desktop's shortcut format writes it: "ALT+SHIFT+f".
pub fn trigger(keys: &str) -> String {
    keys.split('+').map(|part| {
        let part = part.trim();
        let low = part.to_ascii_lowercase();
        match low.as_str() {
            "alt" | "option" => "ALT".into(),
            "shift" => "SHIFT".into(),
            "ctrl" | "control" | "cmdorctrl" | "commandorcontrol" => "CTRL".into(),
            "super" | "cmd" | "command" | "meta" => "LOGO".into(),
            "enter" => "Return".into(),
            "escape" | "esc" => "Escape".into(),
            "tab" => "Tab".into(),
            "delete" => "Delete".into(),
            "backspace" => "BackSpace".into(),
            "home" => "Home".into(),
            "end" => "End".into(),
            "pageup" => "Page_Up".into(),
            "pagedown" => "Page_Down".into(),
            "quote" => "apostrophe".into(),
            "backquote" => "grave".into(),
            "arrowup" | "up" => "Up".into(),
            "arrowdown" | "down" => "Down".into(),
            "arrowleft" | "left" => "Left".into(),
            "arrowright" | "right" => "Right".into(),
            _ if low.len() > 1 && low.starts_with('f') && low[1..].parse::<u8>().is_ok() => part.to_ascii_uppercase(),
            _ => low.strip_prefix("key").or(low.strip_prefix("digit")).filter(|k| k.len() == 1).unwrap_or(&low).to_string(),
        }
    }).collect::<Vec<_>>().join("+")
}

// ---------- paste ----------

const REMOTE: &str = "org.freedesktop.portal.RemoteDesktop";

/// Press Ctrl+V in the focused app. The person allows Caprec to use the keyboard once. The session
/// is open only for this key press, so nothing else can be typed through it.
pub fn paste() -> Result<(), String> {
    let hands = Hands::allowed(KEYBOARD, "keyboard-token")?;
    thread::sleep(Duration::from_millis(150)); // the focus returns to the app after the desktop's window
    hands.chord(&[0xffe3, 0x76])
}

// Kinds of device to use.
const KEYBOARD: u32 = 1;
const POINTER: u32 = 2;

/// Leave to press keys and move the pointer, given by the person; ended when dropped.
struct Hands { path: ObjectPath, _session: Session }

impl Hands {
    fn allowed(devices: u32, token: &str) -> Result<Hands, String> {
        let session = Session(open_session(REMOTE)?);
        let path = ObjectPath::try_from(session.0.clone()).map_err(|e| e.to_string())?;
        let allowed = crate::settings::support_dir().join(token);
        let mut options = Dict::from([("types".into(), devices.to_variant()), ("persist_mode".into(), 2u32.to_variant())]);
        if let Ok(t) = fs::read_to_string(&allowed) { options.insert("restore_token".into(), t.trim().to_variant()); }
        request(REMOTE, "SelectDevices", options, |o| (path.clone(), o).to_variant())?;
        let results = request(REMOTE, "Start", Dict::new(), |o| (path.clone(), "", o).to_variant())?;
        keep_permission(&allowed, &results);
        if results.get("devices").and_then(|v| v.get::<u32>()).unwrap_or(0) & devices != devices { return Err("the keyboard or the pointer was not allowed".into()) }
        Ok(Hands { path, _session: session })
    }

    fn send(&self, method: &str, args: &Variant) -> Result<(), String> { call(&bus()?, PATH, REMOTE, method, args).map(|_| ()) }

    /// Press keys (X11 key symbols) together. Always lets go of all, or Ctrl would stay down for the person.
    fn chord(&self, keys: &[u32]) -> Result<(), String> {
        let key = |sym: u32, down: u32| self.send("NotifyKeyboardKeysym", &(&self.path, Dict::new(), sym as i32, down).to_variant());
        let pressed = keys.iter().try_for_each(|k| key(*k, 1));
        keys.iter().rev().fold(pressed, |done, k| { let up = key(*k, 0); done.and(up) })
    }
}

/// What Live clicks and types with on GNOME: held for one Live session. The desktop shows its mark
/// meanwhile, and the person can end it there too.
static CONTROL: Mutex<Option<Hands>> = Mutex::new(None);

/// Ask the desktop for the keyboard and pointer. The person allows it the first time.
pub fn begin_control() -> Result<(), String> {
    if controls() { return Ok(()) }
    let hands = Hands::allowed(KEYBOARD | POINTER, "control-token").map_err(|e| format!("Live can't click or type: {e}."))?;
    *CONTROL.lock().unwrap() = Some(hands);
    Ok(())
}
pub fn end_control() { *CONTROL.lock().unwrap() = None }
pub fn controls() -> bool { CONTROL.lock().unwrap().is_some() }

fn control<T>(f: impl FnOnce(&Hands) -> Result<T, String>) -> Result<T, String> {
    let mut held = CONTROL.lock().unwrap();
    let done = f(held.as_ref().ok_or("Live has no leave to click or type.")?);
    // Ended from the desktop's own mark: not asked for again until Live is started again.
    if done.is_err() { *held = None }
    done.map_err(|e| format!("GNOME no longer lets Live click and type: {e}"))
}

pub fn chord(keys: &[u32]) -> Result<(), String> { control(|h| h.chord(keys)) }

pub fn motion(dx: f64, dy: f64) -> Result<(), String> {
    control(|h| h.send("NotifyPointerMotion", &(&h.path, Dict::new(), dx, dy).to_variant()))
}

/// Turn the wheel by one notch, down when `steps` is 1 and up when it is -1.
pub fn wheel(steps: i32) -> Result<(), String> {
    control(|h| h.send("NotifyPointerAxisDiscrete", &(&h.path, Dict::new(), 0u32, steps).to_variant()))
}

/// Hold a button (evdev's code) while `f` runs. It is always let go.
pub fn click(button: i32, f: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    let press = |down: u32| control(|h| h.send("NotifyPointerButton", &(&h.path, Dict::new(), button, down).to_variant()));
    let done = press(1).and_then(|_| f());
    let up = press(0);
    done.and(up)
}

// ---------- capture ----------

/// A session with the desktop, ended when dropped.
struct Session(String);
impl Drop for Session { fn drop(&mut self) { close_session(&self.0) } }

/// One monitor's video: a PipeWire connection, its node, and where the monitor is, in points. The
/// desktop shows its sharing mark while this is held.
pub struct Cast { pub remote: Option<OwnedFd>, pub node: u32, pub position: (i32, i32), pub size: (i32, i32), _session: Session }

/// The sharing of the recording under way; a screenshot meanwhile has its own.
static RECORDING: Mutex<Option<Cast>> = Mutex::new(None);

pub fn hold_for_recording(cast: Cast) { *RECORDING.lock().unwrap() = Some(cast) }
pub fn end_recording() { *RECORDING.lock().unwrap() = None }

/// The permission for one monitor (its corner names it): each is asked for once.
fn token_file(monitor: (i32, i32)) -> PathBuf {
    crate::settings::support_dir().join(format!("screencast-token-{}x{}", monitor.0, monitor.1))
}

/// Forget the screen allowed for `monitor`, so the desktop asks again next time.
pub fn forget_screen(monitor: (i32, i32)) { let _ = fs::remove_file(token_file(monitor)); }

/// Start sharing a monitor. The person picks it once; the desktop remembers it after that.
pub fn start_cast(monitor: (i32, i32), pointer: bool) -> Result<Cast, String> {
    open_cast(Session(open_session(SCREENCAST)?), monitor, pointer)
}

fn open_cast(held: Session, monitor: (i32, i32), pointer: bool) -> Result<Cast, String> {
    let session = ObjectPath::try_from(held.0.clone()).map_err(|e| e.to_string())?;
    let mut options = Dict::from([
        ("types".into(), 1u32.to_variant()),        // monitors
        ("cursor_mode".into(), if pointer { 2u32 } else { 1 }.to_variant()), // drawn in the video, or hidden
        ("persist_mode".into(), 2u32.to_variant()), // until the person takes it back
    ]);
    if let Ok(t) = fs::read_to_string(token_file(monitor)) { options.insert("restore_token".into(), t.trim().to_variant()); }
    request(SCREENCAST, "SelectSources", options, |o| (session.clone(), o).to_variant())?;
    let results = request(SCREENCAST, "Start", Dict::new(), |o| (session.clone(), "", o).to_variant())?;
    keep_permission(&token_file(monitor), &results);
    let streams: Vec<(u32, Dict)> = results.get("streams").and_then(|v| v.get()).ok_or("the desktop portal shared no screen")?;
    let (node, about) = streams.into_iter().next().ok_or("the desktop portal shared no screen")?;
    let pair = |key: &str| about.get(key).and_then(|v| v.get::<(i32, i32)>());
    let (_, fds) = bus()?.call_with_unix_fd_list_sync(Some(BUS), PATH, SCREENCAST, "OpenPipeWireRemote",
        Some(&(session, Dict::new()).to_variant()), None, gio::DBusCallFlags::NONE, 10_000, gio::UnixFDList::NONE, gio::Cancellable::NONE)
        .map_err(|e| format!("the desktop portal gave no video: {e}"))?;
    let fd = fds.get(0).map_err(|e| e.to_string())?;
    // SAFETY: `get` returns a duplicate that belongs to the caller; nothing else closes it.
    let remote = unsafe { OwnedFd::from_raw_fd(fd) };
    Ok(Cast { remote: Some(remote), _session: held, node, position: pair("position").unwrap_or((0, 0)), size: pair("size").ok_or("the desktop portal gave no screen size")? })
}

#[cfg(test)]
mod tests {
    use super::trigger;

    /// Live, on GNOME or KDE with Wayland: presses Ctrl+V in whatever app has the focus.
    #[test]
    #[ignore]
    fn live_portal_paste() { super::paste().unwrap() }

    #[test]
    fn shortcuts_in_the_desktops_format() {
        for (ours, theirs) in [("Alt+S", "ALT+s"), ("Alt+Shift+F", "ALT+SHIFT+f"), ("Control+Alt+Backslash", "CTRL+ALT+backslash"),
            ("Super+ArrowUp", "LOGO+Up"), ("Ctrl+Enter", "CTRL+Return"), ("Alt+F5", "ALT+F5"), ("alt+KeyS", "ALT+s"), ("Alt+Digit1", "ALT+1")] {
            assert_eq!(trigger(ours), theirs);
        }
    }
}
