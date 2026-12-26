//! What is on screen on GNOME with Wayland, told by the extension Caprec installs
//! (`linux/gnome-extension`): GNOME itself tells no app. Asked on GNOME Shell's own bus name, so no other
//! program can answer in its place.

use std::path::Path;
use std::thread::sleep;
use std::time::Duration;

use gtk::gio::{self, prelude::*};
use gtk::glib::{Variant, VariantTy};

use crate::capture::Rect;

const SHELL_BUS: &str = "org.gnome.Shell";
const UUID: &str = "caprec@daho.ai";
const PATH: &str = "/ai/daho/caprec/Windows";
const INTERFACE: &str = "ai.daho.caprec.Windows";
/// The error the extension itself answers with: it is there, but has nothing to tell.
const REFUSED: &str = "GDBus.Error:ai.daho.caprec.Error: ";

/// Stands for GNOME Shell where a window's process is asked for.
pub const SHELL: i32 = -2;

// Kinds of text field (IBus.InputPurpose).
pub const PASSWORD: u32 = 8;
pub const PIN: u32 = 9;
pub const TERMINAL: u32 = 10;

#[derive(Debug, Clone, Default)]
pub struct Window {
    /// Its number, for as long as it is open.
    pub id: u64,
    /// The app's id, its window class and its categories, joined with ";".
    pub about: String,
    pub name: String,
    pub title: String,
    pub pid: i32,
    pub frame: Rect,
}

impl Window {
    pub fn holds(&self, at: (f64, f64)) -> bool { crate::aim::holds(self.frame, at) }

    /// Caprec's floating panel and its marks, which clicks go through while Live acts.
    pub fn lets_clicks_through(&self) -> bool {
        self.pid == std::process::id() as i32 && matches!(self.title.as_str(), "Caprec Assistant" | "Caprec live marks")
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Under {
    #[default]
    Nothing,
    Window(usize),
    /// GNOME's own bar, menus and notifications.
    Shell,
}

#[derive(Debug, Clone, Default)]
pub struct Look {
    /// What can be seen, topmost first.
    pub windows: Vec<Window>,
    pub front: Option<usize>,
    /// What a click at the place asked about would land on.
    pub under: Under,
    pub pointer: (f64, f64),
    /// What one point is in pointer movement.
    pub scale: f64,
    /// The kind of text field that has the keyboard.
    pub field: u32,
}

impl Look {
    pub fn front(&self) -> Option<&Window> { self.windows.get(self.front?) }
}

fn call(path: &str, interface: &str, method: &str, args: Option<&Variant>, answer: Option<&VariantTy>) -> Result<Variant, String> {
    crate::portal::bus()?.call_sync(Some(SHELL_BUS), path, interface, method, args, answer, gio::DBusCallFlags::NONE, 1500, gio::Cancellable::NONE)
        .map_err(|e| e.message().to_string())
}

type Seen = (Vec<(u64, String, String, String, i32, i32, i32, i32, i32)>, i32, i32, (f64, f64), f64, u32);

/// What is on screen now, and what is at `at`, in points.
pub fn look(at: Option<(f64, f64)>) -> Result<Look, String> {
    let answer = call(PATH, INTERFACE, "Look", Some(&at.unwrap_or((-1.0, -1.0)).to_variant()), None)
        .map_err(|e| e.strip_prefix(REFUSED).map(str::to_string).unwrap_or(e))?;
    let (windows, front, under, pointer, scale, field) = answer.get::<Seen>().ok_or("Caprec's GNOME extension is another version. Log out and back in.")?;
    let windows: Vec<Window> = windows.into_iter().map(|(id, about, name, title, pid, x, y, w, h)| {
        Window { id, about, name, title, pid, frame: Rect { x: x.into(), y: y.into(), w: w.into(), h: h.into() } }
    }).collect();
    let place = |i: i32| usize::try_from(i).ok().filter(|i| *i < windows.len());
    let under = if under == SHELL { Under::Shell } else { place(under).map_or(Under::Nothing, Under::Window) };
    Ok(Look { front: place(front), under, windows, pointer, scale, field })
}

/// Give the keyboard back to the window behind Caprec's own.
pub fn step_back() {
    if let Err(e) = call(PATH, INTERFACE, "StepBack", None, None) { eprintln!("caprec: {e}") }
}

/// Put text on the clipboard without taking the focus from the app in front, as wl-copy does.
pub fn copy(text: &str) -> Result<(), String> { call(PATH, INTERFACE, "Copy", Some(&(text,).to_variant()), None).map(|_| ()) }

fn answers() -> Result<bool, String> {
    match call(PATH, INTERFACE, "Look", Some(&(-1.0, -1.0).to_variant()), None) {
        Ok(_) => Ok(true),
        Err(e) if e.ends_with("not for this program") => Err("Live control works in the installed Caprec: open it from the apps list.".into()),
        Err(e) => Ok(e.starts_with(REFUSED)),
    }
}

/// Make sure the extension runs, turning it on the first time. GNOME finds a new one only when it starts.
pub fn turn_on() -> Result<(), String> {
    if !std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.contains("GNOME")) {
        return Err("Live can't control apps here: this Wayland desktop does not say which app is in front. Use GNOME, or an X11 session.".into());
    }
    if answers()? { return Ok(()) }
    let known = call("/org/gnome/Shell", "org.gnome.Shell.Extensions", "EnableExtension", Some(&(UUID,).to_variant()), None)?.get::<(bool,)>().is_some_and(|r| r.0);
    for _ in 0..if known { 15 } else { 0 } {
        sleep(Duration::from_millis(100));
        if answers()? { return Ok(()) }
    }
    Err(if known { "GNOME did not start Caprec's extension. Turn on extensions in GNOME's Extensions app, or log out and back in." }
        else if Path::new("/usr/share/gnome-shell/extensions").join(UUID).is_dir() { "One step left: log out and back in once. GNOME then finds Caprec's extension and Live can work." }
        else { "Live control on GNOME needs Caprec installed from its .deb or .rpm package, which brings a GNOME extension." }.into())
}
