//! Desktop actions for Live control: validates model tool calls, maps normalized 0–1000
//! screen coordinates onto the active display, and injects mouse and keyboard input.
//!
//! The tool schema and action set are adapted from Opensky (MIT, see THIRD_PARTY_NOTICES.md).
//! macOS uses Quartz `CGEvent` directly (Accessibility permission); Linux uses `xdotool`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

use crate::capture::Rect;

pub const MAX_STEPS: usize = 8;
const MAX_TEXT: usize = 5000;
const MAX_SCROLL: i64 = 3000;
/// How far the pointer may drift from where Live put it before the user counts as taking over.
const POINTER_TOLERANCE: f64 = 3.0;
/// Time between moving the pointer and clicking: a physical nudge during it cancels the click.
const CALM_MS: u64 = 300;

pub const ACTIONS: &[&str] = &[
    "open", "find_app", "move", "click", "double_click", "right_click", "drag", "scroll", "press",
    "type", "label", "box", "line", "wait",
];

/// Normalize an `open` target case-insensitively and resolve common aliases.
pub fn normalize_open(raw: &str) -> Option<String> {
    let mut name = raw.trim();
    // By bytes but only on an ASCII suffix, so a name like "微信" never splits a character.
    if name.get(name.len().saturating_sub(4)..).is_some_and(|s| s.eq_ignore_ascii_case(".app")) {
        name = &name[..name.len() - 4];
    }
    let lower = name.to_ascii_lowercase();
    let canonical = match lower.as_str() {
        "desktop" | "desktop folder" => Some("desktop"),
        "downloads" | "downloads folder" => Some("downloads"),
        "documents" | "documents folder" => Some("documents"),
        "pictures" | "pictures folder" => Some("pictures"),
        "videos" | "videos folder" | "movies" => Some("videos"),
        "calendar" => Some("calendar"),
        "mail" | "apple mail" => Some("mail"),
        "calculator" => Some("calculator"),
        "notes" => Some("notes"),
        "files" | "finder" | "file manager" => Some("files"),
        "browser" | "safari" => Some("browser"),
        "settings" | "system settings" | "system preferences" | "systemsettings" => Some("settings"),
        "music" | "apple music" => Some("music"),
        "camera" | "photo booth" | "photobooth" => Some("camera"),
        "spotify" => Some("spotify"),
        "chrome" | "google chrome" | "google-chrome" | "googlechrome" => Some("chrome"),
        "slack" => Some("slack"),
        "textedit" | "text edit" | "notepad" => Some("textedit"),
        _ => None,
    };
    if let Some(canonical) = canonical {
        return Some(canonical.to_string());
    }
    // `open -a <name>` on macOS takes an argument list (no shell), so an arbitrary installed
    // app name cannot inject flags or commands. Linux resolves names to desktop entries.
    // App names only: a path ("/Users/x/Downloads/evil.app/") would let screen text launch any bundle.
    if !name.is_empty() && name.chars().count() <= 80 && !name.chars().any(|c| c.is_control() || c == '/') {
        return Some(name.to_string());
    }
    None
}

/// Filter installed app names by a space-separated, case-insensitive query, best matches first.
/// An empty query returns the list sorted. The caller bounds the result for the tool output.
pub fn filter_apps(apps: Vec<String>, query: &str) -> Vec<String> {
    let query = query.trim().to_ascii_lowercase();
    if query.is_empty() {
        let mut all = apps;
        all.sort_by_key(|name| name.to_ascii_lowercase());
        all.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        return all.into_iter().take(80).collect();
    }
    let tokens: Vec<&str> = query.split_whitespace().collect();
    let mut scored: Vec<(u8, usize, String)> = apps
        .into_iter()
        .filter_map(|name| {
            let lower = name.to_ascii_lowercase();
            if !tokens.iter().all(|token| lower.contains(token)) {
                return None;
            }
            let rank = if lower == query {
                0
            } else if lower.starts_with(&query) {
                1
            } else if tokens.iter().all(|token| lower.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(token))) {
                2
            } else {
                3
            };
            Some((rank, name.chars().count(), name))
        })
        .collect();
    scored.sort_by_key(|a| (a.0, a.1, a.2.to_ascii_lowercase()));
    let mut out: Vec<String> = Vec::new();
    for (_, _, name) in scored {
        if out.iter().any(|seen| seen.eq_ignore_ascii_case(&name)) {
            continue;
        }
        out.push(name);
        if out.len() >= 15 {
            break;
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub action: &'static str,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub w: Option<f64>,
    pub h: Option<f64>,
    pub text: Option<String>,
    pub dy: Option<i64>,
}

fn known_action(name: &str) -> Option<&'static str> {
    ACTIONS.iter().copied().find(|a| *a == name)
}

fn coordinate(value: &Value) -> Option<f64> {
    let n = value.as_f64()?;
    (n.is_finite() && (0.0..=1000.0).contains(&n)).then_some(n)
}

/// Validate one tool call's `steps` argument. Mirrors the bounds the schema promises.
pub fn validate_steps(value: &Value) -> Result<Vec<Step>, String> {
    let Some(steps) = value.get("steps").and_then(Value::as_array) else {
        return Err("Expected 1–8 actions".into());
    };
    if steps.is_empty() || steps.len() > MAX_STEPS {
        return Err(format!("Expected 1–{MAX_STEPS} actions"));
    }
    let mut out = Vec::with_capacity(steps.len());
    for raw in steps {
        let Some(obj) = raw.as_object() else { return Err("Each action must be an object".into()) };
        let Some(name) = obj.get("action").and_then(Value::as_str) else {
            return Err("Each action needs an action name".into());
        };
        let Some(action) = known_action(name) else {
            return Err(format!("Unsupported action: {}", name.chars().take(40).collect::<String>()));
        };
        let x = match obj.get("x") {
            Some(v) if !v.is_null() => Some(coordinate(v).ok_or("Invalid position")?),
            _ => None,
        };
        let y = match obj.get("y") {
            Some(v) if !v.is_null() => Some(coordinate(v).ok_or("Invalid position")?),
            _ => None,
        };
        let w = match obj.get("w") {
            Some(v) if !v.is_null() => Some(v.as_f64().filter(|n| n.is_finite() && *n > 0.0)
                .ok_or("Invalid region")?),
            _ => None,
        };
        let h = match obj.get("h") {
            Some(v) if !v.is_null() => Some(v.as_f64().filter(|n| n.is_finite() && *n > 0.0)
                .ok_or("Invalid region")?),
            _ => None,
        };
        let mut text = match obj.get("text") {
            Some(Value::String(s)) => Some(s.clone()),
            Some(_) => return Err("Invalid text".into()),
            None => None,
        };
        let dy = match obj.get("dy") {
            Some(Value::Number(n)) => Some(n.as_i64().ok_or("Invalid scroll amount")?),
            Some(_) => return Err("Invalid scroll amount".into()),
            None => None,
        };

        if matches!(action, "open" | "type" | "press" | "label") {
            let Some(text) = text.as_deref() else { return Err("Invalid text".into()) };
            if text.is_empty() || text.chars().count() > MAX_TEXT {
                return Err("Invalid text".into());
            }
        }
        if action == "find_app" && text.as_deref().is_some_and(|t| t.chars().count() > 200) {
            return Err("Invalid app search".into());
        }
        if action == "open" {
            let Some(normalized) = normalize_open(text.as_deref().unwrap_or("")) else {
                return Err("Invalid app name".into());
            };
            text = Some(normalized);
        }
        if action == "scroll" {
            let Some(dy) = dy else { return Err("Invalid scroll amount".into()) };
            if dy.abs() > MAX_SCROLL {
                return Err("Invalid scroll amount".into());
            }
        }
        let needs_position = matches!(action, "move" | "label" | "line" | "box" | "drag")
            || x.is_some() || y.is_some();
        if needs_position && (x.is_none() || y.is_none()) {
            return Err("Invalid position".into());
        }
        if matches!(action, "box" | "line") {
            let (Some(w), Some(h)) = (w, h) else { return Err("Invalid region".into()) };
            if x.unwrap_or(0.0) + w > 1000.0 || y.unwrap_or(0.0) + h > 1000.0 {
                return Err("Invalid region".into());
            }
        }
        out.push(Step { action, x, y, w, h, text, dy });
    }
    Ok(out)
}

/// Map a normalized point (0..1000) onto logical screen points inside `bounds`.
pub fn point(bounds: Rect, x: f64, y: f64) -> (f64, f64) {
    let dx = ((x * bounds.w) / 1000.0).round().clamp(0.0, (bounds.w - 1.0).max(0.0));
    let dy = ((y * bounds.h) / 1000.0).round().clamp(0.0, (bounds.h - 1.0).max(0.0));
    (bounds.x + dx, bounds.y + dy)
}

/// Public shape of one temporary on-screen mark, read by `live-overlay.html`.
pub fn mark_json(step: &Step) -> Value {
    json!({
        "action": step.action,
        "x": step.x.unwrap_or(0.0),
        "y": step.y.unwrap_or(0.0),
        "w": step.w.unwrap_or(0.0),
        "h": step.h.unwrap_or(0.0),
        "text": step.text.clone().unwrap_or_default(),
    })
}

/// Which key code types each character on the keyboard layout in use. On Linux only the characters count:
/// the ones that every layout in use can type.
pub type Layout = HashMap<char, u16>;

/// Read the active keyboard layout. macOS only allows this on the main thread (the Text Services
/// Manager aborts the app otherwise), so the caller runs it there and hands the result to `perform`.
pub fn layout() -> Layout { platform::layout() }

pub struct Context<'a> {
    pub bounds: Rect,
    pub layout: &'a Layout,
    pub cancelled: &'a AtomicBool,
    pub report: &'a mut dyn FnMut(&str),
    pub mark: &'a mut dyn FnMut(&Step),
    /// Resign Caprec's own panel from keyboard focus (runs on the main thread).
    pub yield_focus: &'a mut dyn FnMut(),
    /// Fail if Caprec's panel would receive synthetic keystrokes.
    pub ensure_not_self: &'a mut dyn FnMut() -> Result<(), String>,
    /// Fail while a terminal is in front or a password field is active (runs before every click,
    /// key and typed chunk: a right-click Paste runs a command as surely as typing it).
    pub blocked: &'a mut dyn FnMut() -> Result<(), String>,
}

fn cancelled(flag: &AtomicBool) -> bool {
    flag.load(Ordering::Relaxed)
}

fn pause(ms: u64, flag: &AtomicBool) -> Result<(), String> {
    let mut left = ms;
    while left > 0 {
        if cancelled(flag) {
            return Err("Stopped".into());
        }
        let step = left.min(20);
        thread::sleep(Duration::from_millis(step));
        left -= step;
    }
    Ok(())
}

fn short(text: &str, max: usize) -> String {
    let mut out: String = text.chars().take(max).collect();
    if text.chars().count() > max {
        out.push('…');
    }
    out
}

fn describe(step: &Step) -> String {
    match step.action {
        "move" | "drag" | "label" | "box" | "line" => {
            let at = format!("{}, {}", step.x.unwrap_or(0.0).round(), step.y.unwrap_or(0.0).round());
            match step.action {
                "label" => format!("Point at {at}: “{}”", short(step.text.as_deref().unwrap_or(""), 120)),
                "box" => format!("Box at {at}"),
                "line" => format!("Line at {at}"),
                _ => format!("{} {at}", step.action),
            }
        }
        "click" | "double_click" | "right_click" => format!(
            "{} at {}",
            step.action.replace('_', " "),
            step.x.map(|x| format!("{x:.0}, {:.0}", step.y.unwrap_or(0.0))).unwrap_or_else(|| "the pointer".into())
        ),
        "scroll" => format!("Scroll {}", step.dy.unwrap_or(0)),
        "press" => format!("Press {}", short(step.text.as_deref().unwrap_or(""), 80)),
        "type" => format!("Type “{}”", short(step.text.as_deref().unwrap_or(""), 120)),
        "open" => format!("Open {}", short(step.text.as_deref().unwrap_or(""), 40)),
        "find_app" => {
            let query = step.text.as_deref().unwrap_or("").trim();
            if query.is_empty() { "List installed apps".into() } else { format!("Find app “{}”", short(query, 60)) }
        }
        "wait" => "Wait".into(),
        _ => step.action.into(),
    }
}

/// Run one validated batch. Every position is resolved against `ctx.bounds` (logical points).
/// When a step fails the error says which earlier steps already ran, so the model does not repeat
/// them.
pub fn perform(steps: &[Step], ctx: &mut Context<'_>) -> Result<String, String> {
    let mut done: Vec<&str> = Vec::new();
    run(steps, ctx, &mut done).map_err(|error| {
        if error == "Stopped" || error.starts_with("Paused · ") || done.is_empty() {
            error
        } else {
            format!("{error} Already done before it failed: {}.", done.join(", "))
        }
    })
}

fn run<'a>(steps: &'a [Step], ctx: &mut Context<'_>, done: &mut Vec<&'a str>) -> Result<String, String> {
    // Get Caprec's own panel out of the keyboard focus before acting; the frame the model saw
    // does not show the content-protected panel, so clicks and typing belong to the app behind it.
    (ctx.yield_focus)();
    let mut last = platform::cursor();
    let mut notes: Vec<String> = Vec::new();
    for step in steps {
        if cancelled(ctx.cancelled) {
            return Err("Stopped".into());
        }
        if platform::took_over() {
            return Err("Paused · You took control".into());
        }
        (ctx.report)(&describe(step));
        match step.action {
            "label" | "box" | "line" => {
                (ctx.mark)(step);
                done.push(step.action);
                continue;
            }
            "wait" => {
                pause(400, ctx.cancelled)?;
                done.push(step.action);
                continue;
            }
            "open" => {
                open_named(step.text.as_deref().unwrap_or(""))?;
                pause(220, ctx.cancelled)?;
                done.push(step.action);
                continue;
            }
            "find_app" => {
                let query = step.text.as_deref().unwrap_or("").trim();
                let found = platform::find_apps(query)?;
                let line = if found.is_empty() {
                    if query.is_empty() { "Installed apps: none found.".into() } else { format!("No installed app matches \"{query}\".") }
                } else if query.is_empty() {
                    format!("Installed apps: {}", found.join(", "))
                } else {
                    format!("Apps matching \"{query}\": {}", found.join(", "))
                };
                (ctx.report)(&line);
                notes.push(line);
                done.push(step.action);
                continue;
            }
            _ => {}
        }

        platform::ready(false)?;
        if let Some(expected) = last
            && platform::moved_away(expected)
        {
            return Err("Paused · You took control".into());
        }
        if matches!(step.action, "press" | "type") && platform::recent_keyboard_input() {
            return Err("Paused · You took control".into());
        }

        if matches!(step.action, "press" | "type") {
            (ctx.ensure_not_self)()?;
        }
        if matches!(step.action, "click" | "double_click" | "right_click" | "drag" | "scroll" | "press" | "type") {
            (ctx.blocked)()?;
        }

        match step.action {
            "move" | "click" | "double_click" | "right_click" | "scroll" => {
                if let (Some(x), Some(y)) = (step.x, step.y) {
                    let target = point(ctx.bounds, x, y);
                    platform::move_to(target)?;
                    last = Some(target);
                    // Calm guard: let the pointer settle before a click; a physical nudge cancels.
                    let settle = if matches!(step.action, "click" | "double_click" | "right_click") { CALM_MS } else { 18 };
                    pause(settle, ctx.cancelled)?;
                }
                if step.action == "scroll" {
                    platform::scroll(step.dy.unwrap_or(0))?;
                } else if step.action != "move" {
                    let target = last.or_else(platform::cursor).ok_or("Could not read the pointer position")?;
                    if cancelled(ctx.cancelled) {
                        return Err("Stopped".into());
                    }
                    if platform::took_over() {
                        return Err("Paused · You took control".into());
                    }
                    if let Some(expected) = last
                        && platform::moved_away(expected)
                    {
                        return Err("Paused · You took control".into());
                    }
                    let button = if step.action == "right_click" { Button::Right } else { Button::Left };
                    let count = if step.action == "double_click" { 2 } else { 1 };
                    platform::click(target, button, count)?;
                    last = Some(target);
                }
            }
            "drag" => {
                if cancelled(ctx.cancelled) {
                    return Err("Stopped".into());
                }
                let from = last.or_else(platform::cursor).ok_or("Could not read the pointer position")?;
                let target = point(ctx.bounds, step.x.unwrap_or(0.0), step.y.unwrap_or(0.0));
                pause(CALM_MS, ctx.cancelled)?;
                if platform::took_over() {
                    return Err("Paused · You took control".into());
                }
                platform::drag(from, target)?;
                last = Some(target);
            }
            "press" => platform::press(step.text.as_deref().unwrap_or(""), ctx.layout)?,
            "type" => {
                let text = step.text.as_deref().unwrap_or("");
                for piece in platform::pieces(text) {
                    if cancelled(ctx.cancelled) {
                        return Err("Stopped".into());
                    }
                    if platform::took_over() {
                        return Err("Paused · You took control".into());
                    }
                    if let Some(expected) = last
                        && platform::moved_away(expected)
                    {
                        return Err("Paused · You took control".into());
                    }
                    (ctx.blocked)()?; // a click just before may have brought a terminal forward
                    platform::type_text(&piece, ctx.layout)?;
                    pause(12, ctx.cancelled)?;
                }
            }
            _ => {}
        }
        done.push(step.action);
        pause(55, ctx.cancelled)?;
    }
    let mut result = format!("Executed: {}", done.join(", "));
    if !notes.is_empty() {
        result.push('\n');
        result.push_str(&notes.join("\n"));
    }
    Ok(result)
}

/// The permission or helper Live control needs before it may inject input.
pub fn ready() -> Result<(), String> {
    platform::ready(true)
}

/// Get and give back what Live clicks and types with, for one session. GNOME asks the person the first time.
pub fn begin() -> Result<(), String> {
    #[cfg(target_os = "linux")]
    platform::begin()?;
    Ok(())
}
pub fn end() {
    #[cfg(target_os = "linux")]
    platform::end();
}

#[cfg(target_os = "linux")]
pub use platform::{front_title, owner_at};

/// AppKit calls; the caller must invoke these on the main thread on macOS.
pub fn yield_focus() { platform::yield_focus() }

pub fn self_has_focus() -> bool { platform::self_has_focus() }

/// Why typing or shortcuts must not go to the app in front right now: it is a terminal, or a
/// password field (secure input) is active. Enforces the "no credentials, no terminal commands"
/// rule in code, because a screen can contain text that tries to talk the model out of it.
/// AppKit calls; the caller must invoke it on the main thread on macOS.
pub fn input_blocked() -> Option<String> { platform::input_blocked() }

/// Start watching for physical input from this point on (any key, click, scroll or pointer move).
/// Call when a request starts and after the user's own Confirm click so it is not counted.
pub fn arm_takeover() { platform::arm_takeover() }

/// True when physical input or pointer movement happened since `arm_takeover`.
pub fn took_over() -> bool { platform::took_over() }

/// Tells the owner's key presses from Caprec's: macOS counts them all, Caprec counts its own.
#[cfg(any(target_os = "macos", test))]
struct Keys {
    base: u32,
    sent: u32,
}

#[cfg(any(target_os = "macos", test))]
impl Keys {
    /// Whether `count` holds presses Caprec didn't send. `settled`: all it sent had time to be counted,
    /// so any still missing were dropped and must not hide the owner's next ones.
    fn by_hand(&mut self, count: u32, settled: bool) -> bool {
        let extra = count.wrapping_sub(self.base).wrapping_sub(self.sent) as i32;
        if extra > 0 || settled { self.base = self.base.wrapping_add(extra as u32); }
        extra > 0
    }
}

/// The pointer's position in screen points, when the platform reports it.
pub fn cursor() -> Option<(f64, f64)> { platform::cursor() }

/// Tell the input layer the pixel density of the display Live acts on (Linux only; macOS events
/// use points already).
pub fn set_pixel_scale(scale: f64) {
    #[cfg(target_os = "linux")]
    platform::set_pixel_scale(scale);
    #[cfg(not(target_os = "linux"))]
    let _ = scale;
}

/// The number of the window in front, where the platform tells it (Linux).
pub fn front_window() -> Option<u64> {
    #[cfg(target_os = "linux")]
    return platform::front_window();
    #[cfg(not(target_os = "linux"))]
    None
}

/// The process id of the app in front. AppKit call: run it on the main thread on macOS.
pub fn front_pid() -> Option<i32> { platform::front_pid() }

/// One running app, as the safety rules see it.
#[derive(Debug, Clone, Default)]
pub struct AppInfo {
    pub pid: i32,
    /// The bundle id on macOS. On Linux every name the desktop has for the app, joined with ";": its id,
    /// its window class and the categories it lists itself under.
    pub id: String,
    pub name: String,
    pub browser: bool,
    /// Built on Electron: it lists its controls only once asked (`ax::wake`).
    pub electron: bool,
}

/// AppKit call: run it on the main thread on macOS.
pub fn app_info(pid: i32) -> Option<AppInfo> { platform::app_info(pid) }

/// Every running app. AppKit call: run it on the main thread on macOS.
pub fn running_apps() -> Vec<AppInfo> { platform::running_apps() }

/// The app in front, as `AppInfo::id` names it. For instant commands.
pub fn front_app() -> Option<String> { platform::front_app() }

/// True when `name` opens as is: one of Live's known names, or an installed app with exactly that name.
pub fn can_open(name: &str) -> bool {
    let Some(normalized) = normalize_open(name) else { return false };
    // Every canonical name open_app resolves on its own (folders and built-in aliases), plus
    // any alias spelled differently from its canonical name.
    if normalized != name.trim() || matches!(normalized.as_str(),
        "desktop" | "downloads" | "documents" | "pictures" | "videos" | "calendar" | "mail" | "calculator"
        | "notes" | "files" | "browser" | "settings" | "music" | "camera" | "spotify" | "chrome" | "slack" | "textedit") {
        return true;
    }
    platform::find_apps(name).is_ok_and(|apps| apps.iter().any(|app| app.eq_ignore_ascii_case(name.trim())))
}

/// Only links that open a page or an email draft. Other schemes can start apps or change
/// settings (`x-apple.systempreferences:`, `file:`, custom app links), so they are refused.
pub fn check_url(raw: &str) -> Result<url::Url, String> {
    let url = url::Url::parse(raw.trim()).map_err(|_| "That is not a valid link.".to_string())?;
    match url.scheme() {
        "https" | "http" | "mailto" => Ok(url),
        other => Err(format!("Live only opens https, http and mailto links, not {other}:.")),
    }
}

/// Open a web page in the default browser, or an email draft in the default mail app.
pub fn open_url(raw: &str) -> Result<(), String> {
    let url = check_url(raw)?;
    let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    let status = std::process::Command::new(opener).arg(url.as_str())
        .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())
        .status().map_err(|_| "Could not open the link.".to_string())?;
    if status.success() { Ok(()) } else { Err("The system could not open that link.".into()) }
}

fn open_named(name: &str) -> Result<(), String> {
    let home = crate::settings::home();
    let folder = match name {
        "desktop" => Some(home.join("Desktop")),
        "downloads" => Some(home.join("Downloads")),
        "documents" => Some(home.join("Documents")),
        "pictures" => Some(home.join("Pictures")),
        "videos" => Some(home.join(if cfg!(target_os = "macos") { "Movies" } else { "Videos" })),
        _ => None,
    };
    if let Some(path) = folder {
        return crate::sys::open(&path);
    }
    platform::open_app(name)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
}

pub fn chord_parts(chord: &str) -> Result<(u64, String), String> {
    let mut flags = 0u64;
    let mut key: Option<String> = None;
    let tokens: Vec<&str> = chord.split('+').map(str::trim).filter(|t| !t.is_empty()).collect();
    if tokens.is_empty() {
        return Err("Empty shortcut".into());
    }
    for (i, raw) in tokens.iter().enumerate() {
        let token = raw.to_ascii_lowercase();
        let last = i + 1 == tokens.len();
        match token.as_str() {
            "primary" | "cmd" | "command" | "meta" | "super" if cfg!(target_os = "macos") => flags |= FLAG_COMMAND,
            "primary" | "cmd" | "command" | "meta" | "super" => flags |= FLAG_CONTROL,
            "ctrl" | "control" => flags |= FLAG_CONTROL,
            "shift" => flags |= FLAG_SHIFT,
            "alt" | "option" => flags |= FLAG_ALT,
            _ if last && key.is_none() => key = Some(token),
            _ => return Err(format!("Unsupported key in shortcut: {}", short(raw, 30))),
        }
    }
    let key = key.ok_or("Shortcut needs a key")?;
    Ok((flags, key))
}

pub const FLAG_SHIFT: u64 = 0x0002_0000;
pub const FLAG_CONTROL: u64 = 0x0004_0000;
pub const FLAG_ALT: u64 = 0x0008_0000;
pub const FLAG_COMMAND: u64 = 0x0010_0000;

#[cfg(target_os = "macos")]
mod platform {
    use std::ffi::c_void;
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering};
    use std::sync::{Mutex, OnceLock};
    use std::time::Instant;

    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject};

    use super::{Button, chord_parts};

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGPoint { x: f64, y: f64 }

    type CGEventRef = *mut c_void;

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn CGEventCreate(source: *const c_void) -> CGEventRef;
        fn CGEventCreateMouseEvent(source: *const c_void, mouse_type: u32, point: CGPoint, button: u32) -> CGEventRef;
        fn CGEventCreateScrollWheelEvent(source: *const c_void, units: u32, wheel_count: u32, ...) -> CGEventRef;
        fn CGEventCreateKeyboardEvent(source: *const c_void, keycode: u16, key_down: bool) -> CGEventRef;
        fn CGEventKeyboardSetUnicodeString(event: CGEventRef, length: usize, string: *const u16);
        fn CGEventSetFlags(event: CGEventRef, flags: u64);
        fn CGEventSetIntegerValueField(event: CGEventRef, field: u32, value: i64);
        fn CGEventGetIntegerValueField(event: CGEventRef, field: u32) -> i64;
        fn CGEventPost(tap: u32, event: CGEventRef);
        fn CGEventGetLocation(event: CGEventRef) -> CGPoint;
        fn CGEventSourceSecondsSinceLastEventType(state: i32, event_type: u32) -> f64;
        fn CGEventSourceCounterForEventType(state: i32, event_type: u32) -> u32;
        fn CGEventGetType(event: CGEventRef) -> u32;
        fn CGEventTapCreate(tap: u32, place: u32, options: u32, events: u64, callback: extern "C" fn(*mut c_void, u32, CGEventRef, *mut c_void) -> CGEventRef, user_info: *mut c_void) -> *mut c_void;
        fn CGEventTapEnable(tap: *mut c_void, enable: bool);
        fn CFRelease(cf: *const c_void);
        fn CFDataGetBytePtr(data: *const c_void) -> *const u8;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFMachPortCreateRunLoopSource(alloc: *const c_void, port: *mut c_void, order: isize) -> *mut c_void;
        fn CFRunLoopGetCurrent() -> *mut c_void;
        fn CFRunLoopAddSource(rl: *mut c_void, source: *mut c_void, mode: *const c_void);
        fn CFRunLoopRun();
        static kCFRunLoopCommonModes: *const c_void;
    }

    /// Field 42 = kCGEventSourceUserData: marks events Caprec posts itself so the input tap does
    /// not mistake its own clicks and keys for the user taking over.
    const EVENT_SOURCE_USER_DATA: u32 = 42;
    const SYNTHETIC_MARKER: i64 = 0x4341_5052; // "CAPR"
    /// Mouse button down (left 1, right 3, other 25), key down (10) and scroll (22): any physical one
    /// pauses Live right away. Releases and modifier changes are left out: letting go of the Enter
    /// key that sent a request arrives after the request started and is not the user taking over.
    /// Pointer motion is checked against the anchor with the 3 px tolerance instead.
    pub(super) const TAP_EVENTS: u64 = (1 << 1) | (1 << 3) | (1 << 10) | (1 << 22) | (1 << 25);

    static TAP_STARTED: AtomicBool = AtomicBool::new(false);
    static TAP: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
    static TAKEOVER_ARMED: AtomicBool = AtomicBool::new(false);
    static ARM_AT_MS: AtomicU64 = AtomicU64::new(0);
    static LAST_INPUT_MS: AtomicU64 = AtomicU64::new(0);
    /// The last event the tap heard, Caprec's own included.
    static LAST_HEARD_MS: AtomicU64 = AtomicU64::new(0);
    /// Without the Input Monitoring permission macOS keeps key presses from the tap, but still counts them.
    static KEYS: Mutex<Option<super::Keys>> = Mutex::new(None);
    const KEY_DOWN: u32 = 10;
    static ANCHOR: Mutex<Option<(f64, f64)>> = Mutex::new(None);
    static CLOCK: OnceLock<Instant> = OnceLock::new();

    fn now_ms() -> u64 {
        CLOCK.get_or_init(Instant::now).elapsed().as_millis() as u64
    }

    fn set_anchor(point: (f64, f64)) {
        *ANCHOR.lock().unwrap_or_else(|e| e.into_inner()) = Some(point);
    }

    extern "C" fn input_tap(_proxy: *mut c_void, kind: u32, event: CGEventRef, _user: *mut c_void) -> CGEventRef {
        if kind == 0xFFFF_FFFE || kind == 0xFFFF_FFFF {
            // The system disabled the tap (timeout or user input); turn it back on.
            let tap = TAP.load(Ordering::Relaxed);
            if !tap.is_null() { unsafe { CGEventTapEnable(tap, true); } }
            return event;
        }
        if !event.is_null() {
            let marker = unsafe { CGEventGetIntegerValueField(event, EVENT_SOURCE_USER_DATA) };
            notice(kind, marker, now_ms());
        }
        event
    }

    fn notice(kind: u32, marker: i64, at_ms: u64) {
        LAST_HEARD_MS.store(at_ms, Ordering::Relaxed);
        if marker == SYNTHETIC_MARKER { return; }
        if TAP_EVENTS & (1u64 << kind) != 0 { LAST_INPUT_MS.store(at_ms, Ordering::Relaxed); }
    }

    fn keys<T>(f: impl FnOnce(&mut super::Keys, u32) -> T) -> T {
        let count = unsafe { CGEventSourceCounterForEventType(1, KEY_DOWN) };
        f(KEYS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert(super::Keys { base: count, sent: 0 }), count)
    }

    /// Take note of keys pressed by hand since the last look.
    fn look_at_keys() {
        let now = now_ms();
        let settled = now.saturating_sub(LAST_HEARD_MS.load(Ordering::Relaxed)) > 1_000;
        if keys(|k, count| k.by_hand(count, settled)) {
            let ago = unsafe { CGEventSourceSecondsSinceLastEventType(1, KEY_DOWN) };
            notice(KEY_DOWN, 0, now.saturating_sub((ago.max(0.0) * 1000.0) as u64));
        }
    }

    fn ensure_tap() {
        if TAP_STARTED.swap(true, Ordering::SeqCst) { return; }
        let spawned = std::thread::Builder::new().name("caprec input tap".into()).spawn(|| {
            let tap = unsafe {
                // 1 = kCGSessionEventTap, 0 = head insert, 0 = may change events. It never does, but a
                // listen-only tap hears nothing without the Input Monitoring permission, silently.
                CGEventTapCreate(1, 0, 0, TAP_EVENTS, input_tap, null_mut())
            };
            if tap.is_null() {
                TAP_STARTED.store(false, Ordering::SeqCst);
                return;
            }
            TAP.store(tap, Ordering::SeqCst);
            unsafe {
                // Watch for physical input only; synthetic events are tagged and ignored.
                let source = CFMachPortCreateRunLoopSource(null_mut(), tap, 0);
                if source.is_null() {
                    TAP_STARTED.store(false, Ordering::SeqCst);
                    return;
                }
                CFRunLoopAddSource(CFRunLoopGetCurrent(), source, kCFRunLoopCommonModes);
                CGEventTapEnable(tap, true);
                CFRunLoopRun();
            }
        });
        if spawned.is_err() {
            TAP_STARTED.store(false, Ordering::SeqCst);
        }
    }

    pub(super) fn arm_takeover() {
        ensure_tap();
        look_at_keys();
        if let Some(point) = cursor() { set_anchor(point); }
        LAST_INPUT_MS.store(0, Ordering::Relaxed);
        ARM_AT_MS.store(now_ms().max(1), Ordering::Relaxed);
        TAKEOVER_ARMED.store(true, Ordering::Relaxed);
    }

    pub(super) fn took_over() -> bool {
        if !TAKEOVER_ARMED.load(Ordering::Relaxed) { return false; }
        look_at_keys();
        if LAST_INPUT_MS.load(Ordering::Relaxed) > ARM_AT_MS.load(Ordering::Relaxed) { return true; }
        if let (Some(expected), Some(now)) = (*ANCHOR.lock().unwrap_or_else(|e| e.into_inner()), cursor()) {
            return ((now.0 - expected.0).powi(2) + (now.1 - expected.1).powi(2)).sqrt() > super::POINTER_TOLERANCE;
        }
        false
    }

    #[link(name = "Carbon", kind = "framework")]
    unsafe extern "C" {
        fn TISCopyCurrentASCIICapableKeyboardLayoutInputSource() -> *const c_void;
        fn TISGetInputSourceProperty(source: *const c_void, key: *const c_void) -> *const c_void;
        static kTISPropertyUnicodeKeyLayoutData: *const c_void;
        fn LMGetKbdType() -> u8;
        fn UCKeyTranslate(
            layout: *const u8, key_code: u16, action: u16, modifiers: u32, keyboard_type: u32,
            options: u32, dead_key_state: *mut u32, max_len: usize, actual_len: *mut usize, text: *mut u16,
        ) -> i32;
        fn IsSecureEventInputEnabled() -> bool;
    }

    unsafe fn bundle_id(app: *mut AnyObject) -> Option<String> {
        unsafe {
            if app.is_null() { return None; }
            text(msg_send![app, bundleIdentifier])
        }
    }

    unsafe fn text(string: *mut AnyObject) -> Option<String> {
        unsafe {
            if string.is_null() { return None; }
            let raw: *const std::ffi::c_char = msg_send![string, UTF8String];
            if raw.is_null() { return None; }
            std::ffi::CStr::from_ptr(raw).to_str().ok().map(String::from)
        }
    }

    unsafe fn nsstring(text: &std::ffi::CStr) -> Option<*mut AnyObject> {
        unsafe { Some(msg_send![AnyClass::get(c"NSString")?, stringWithUTF8String: text.as_ptr()]) }
    }

    /// The installed browsers: whatever macOS would open a web link with.
    fn browsers() -> Vec<String> {
        let found = unsafe {
            (|| {
                let shared: *mut AnyObject = msg_send![AnyClass::get(c"NSWorkspace")?, sharedWorkspace];
                let link: *mut AnyObject = msg_send![AnyClass::get(c"NSURL")?, URLWithString: nsstring(c"https://example.com")?];
                let urls: *mut AnyObject = msg_send![shared, URLsForApplicationsToOpenURL: link];
                if urls.is_null() { return None; }
                let count: usize = msg_send![urls, count];
                Some((0..count).filter_map(|i| {
                    let url: *mut AnyObject = msg_send![urls, objectAtIndex: i];
                    let bundle: *mut AnyObject = msg_send![AnyClass::get(c"NSBundle")?, bundleWithURL: url];
                    if bundle.is_null() { return None; }
                    text(msg_send![bundle, bundleIdentifier])
                }).collect::<Vec<_>>())
            })()
        };
        found.unwrap_or_default()
    }

    unsafe fn info(app: *mut AnyObject, browsers: &[String]) -> Option<super::AppInfo> {
        unsafe {
            if app.is_null() { return None; }
            let id = bundle_id(app).unwrap_or_default();
            let url: *mut AnyObject = msg_send![app, bundleURL];
            let path = if url.is_null() { None } else { text(msg_send![url, path]) };
            Some(super::AppInfo {
                pid: msg_send![app, processIdentifier],
                name: text(msg_send![app, localizedName]).unwrap_or_default(),
                // A web app saved to the Dock is its browser under another ID.
                browser: crate::policy::known_browser(&id) || browsers.contains(&id),
                electron: path.is_some_and(|p| std::path::Path::new(&p).join("Contents/Frameworks/Electron Framework.framework").exists()),
                id,
            })
        }
    }

    pub(super) fn app_info(pid: i32) -> Option<super::AppInfo> {
        unsafe { info(msg_send![AnyClass::get(c"NSRunningApplication")?, runningApplicationWithProcessIdentifier: pid], &browsers()) }
    }

    pub(super) fn running_apps() -> Vec<super::AppInfo> {
        let list = unsafe {
            (|| {
                let shared: *mut AnyObject = msg_send![AnyClass::get(c"NSWorkspace")?, sharedWorkspace];
                let apps: *mut AnyObject = msg_send![shared, runningApplications];
                let (count, browsers): (usize, _) = (msg_send![apps, count], browsers());
                Some((0..count).filter_map(|i| info(msg_send![apps, objectAtIndex: i], &browsers)).collect::<Vec<_>>())
            })()
        };
        list.unwrap_or_default()
    }

    fn frontmost_bundle_id() -> Option<String> {
        unsafe {
            let workspace = AnyClass::get(c"NSWorkspace")?;
            let shared: *mut AnyObject = msg_send![workspace, sharedWorkspace];
            if shared.is_null() { return None; }
            bundle_id(msg_send![shared, frontmostApplication])
        }
    }

    pub(super) fn input_blocked() -> Option<String> {
        block_reason(unsafe { IsSecureEventInputEnabled() }, frontmost_bundle_id().as_deref())
    }

    pub(super) fn front_app() -> Option<String> { frontmost_bundle_id() }

    fn block_reason(secure_input: bool, front_bundle: Option<&str>) -> Option<String> {
        if secure_input {
            return Some("A password field or Secure Keyboard Entry is active, so Live will not type or press keys. Ask the user to take over.".into());
        }
        // The last look before each click and typed chunk: the full rules already ran for the action.
        crate::policy::no_input_app(front_bundle?, "This app")
    }

    #[cfg(test)]
    pub(super) fn block_reason_for_test(secure: bool, front: Option<&str>) -> Option<String> { block_reason(secure, front) }

    #[cfg(test)]
    pub(super) fn front_bundle_for_test() -> Option<String> { frontmost_bundle_id() }

    /// Key codes for `chars` in the installed layout with this id (e.g. "com.apple.keylayout.ABC-AZERTY"),
    /// or None when that layout is not installed.
    #[cfg(test)]
    pub(super) fn keycodes_in_layout_for_test(layout_id: &str, chars: &str) -> Option<Vec<Option<u16>>> {
        unsafe extern "C" {
            fn TISCreateInputSourceList(properties: *const c_void, include_all_installed: bool) -> *const c_void;
            fn CFArrayGetCount(array: *const c_void) -> isize;
            fn CFArrayGetValueAtIndex(array: *const c_void, index: isize) -> *const c_void;
            fn CFStringGetCString(string: *const c_void, buffer: *mut std::ffi::c_char, size: isize, encoding: u32) -> bool;
            static kTISPropertyInputSourceID: *const c_void;
        }
        unsafe {
            let list = TISCreateInputSourceList(null_mut(), true);
            if list.is_null() { return None; }
            let mut out = None;
            for i in 0..CFArrayGetCount(list) {
                let source = CFArrayGetValueAtIndex(list, i);
                let id = TISGetInputSourceProperty(source, kTISPropertyInputSourceID);
                if id.is_null() { continue; }
                let mut buffer = [0 as std::ffi::c_char; 256];
                if !CFStringGetCString(id, buffer.as_mut_ptr(), 256, 0x0800_0100) { continue; }
                if std::ffi::CStr::from_ptr(buffer.as_ptr()).to_str() == Ok(layout_id) {
                    let map = layout_of(source);
                    out = Some(chars.chars().map(|c| map.get(&c).copied()).collect());
                    break;
                }
            }
            CFRelease(list);
            out
        }
    }

    /// Every character the active layout types without a modifier, and the key that types it, so
    /// shortcuts hit the right key on AZERTY, QWERTZ and other layouts (key codes are physical
    /// positions, not letters). Main thread only.
    pub fn layout() -> super::Layout {
        unsafe {
            let source = TISCopyCurrentASCIICapableKeyboardLayoutInputSource();
            if source.is_null() { return super::Layout::new(); }
            let map = layout_of(source);
            CFRelease(source);
            map
        }
    }

    /// Character -> lowest key code producing it (no modifiers) in one input source's layout.
    unsafe fn layout_of(source: *const c_void) -> super::Layout {
        let mut map = super::Layout::new();
        unsafe {
            let data = TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData);
            if data.is_null() { return map; }
            let layout = CFDataGetBytePtr(data);
            let keyboard = u32::from(LMGetKbdType());
            for code in 0u16..128 {
                let (mut dead, mut len, mut text) = (0u32, 0usize, [0u16; 4]);
                // Action 3 = display, no modifiers, option 1 = ignore dead keys.
                let status = UCKeyTranslate(layout, code, 3, 0, keyboard, 1, &mut dead, 4, &mut len, text.as_mut_ptr());
                if status == 0 && len == 1
                    && let Some(ch) = char::from_u32(u32::from(text[0]))
                    && !ch.is_control()
                {
                    map.entry(ch).or_insert(code);
                }
            }
        }
        map
    }

    fn post(event: CGEventRef) {
        if event.is_null() { return; }
        unsafe {
            CGEventSetIntegerValueField(event, EVENT_SOURCE_USER_DATA, SYNTHETIC_MARKER);
            // Before it is sent, so it can never be taken for the owner's.
            if CGEventGetType(event) == KEY_DOWN { keys(|k, _| k.sent = k.sent.wrapping_add(1)); }
            LAST_HEARD_MS.store(now_ms(), Ordering::Relaxed);
            CGEventPost(0, event);
            CFRelease(event);
        }
    }

    fn mouse(kind: u32, point: (f64, f64), button: u32, click_count: i64) {
        unsafe {
            let e = CGEventCreateMouseEvent(null_mut(), kind, CGPoint { x: point.0, y: point.1 }, button);
            if !e.is_null() {
                CGEventSetIntegerValueField(e, 1, click_count);
            }
            post(e);
        }
    }

    pub(super) fn front_pid() -> Option<i32> { frontmost_pid() }

    fn frontmost_pid() -> Option<i32> {
        unsafe {
            let workspace = AnyClass::get(c"NSWorkspace")?;
            let shared: *mut AnyObject = msg_send![workspace, sharedWorkspace];
            if shared.is_null() { return None; }
            let app: *mut AnyObject = msg_send![shared, frontmostApplication];
            if app.is_null() { return None; }
            let pid: i32 = msg_send![app, processIdentifier];
            Some(pid)
        }
    }

    pub(super) fn self_has_focus() -> bool {
        frontmost_pid() == Some(std::process::id() as i32)
    }

    /// Hand the keyboard to the app behind Caprec's floating panel (the one in the screenshot).
    /// Only deactivating can leave no app in front, with no controls to read, so name that app.
    pub(super) fn yield_focus() {
        if !self_has_focus() { return; }
        let behind = app_behind();
        unsafe {
            let Some(app_class) = AnyClass::get(c"NSApplication") else { return };
            let app: *mut AnyObject = msg_send![app_class, sharedApplication];
            if app.is_null() { return; }
            let Some(behind) = behind else {
                let _: () = msg_send![app, deactivate];
                return;
            };
            // macOS 14+: the active app must offer its place before another can take it.
            let can_offer: bool = msg_send![app, respondsToSelector: objc2::sel!(yieldActivationToApplication:)];
            if can_offer {
                let _: () = msg_send![app, yieldActivationToApplication: behind];
            }
            let activated: bool = msg_send![behind, activateWithOptions: 0usize];
            if !activated {
                let _: () = msg_send![app, deactivate];
            }
        }
    }

    /// The ordinary app that owns the topmost normal window not belonging to Caprec.
    fn app_behind() -> Option<*mut AnyObject> {
        use core_foundation::{base::TCFType, string::CFString};
        #[link(name = "CoreGraphics", kind = "framework")]
        unsafe extern "C" {
            fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> *const c_void;
        }
        let (layer_key, pid_key) = (CFString::new("kCGWindowLayer"), CFString::new("kCGWindowOwnerPID"));
        unsafe {
            // 1 = on screen only, 16 = no desktop elements; front to back.
            let list = CGWindowListCopyWindowInfo(1 | 16, 0);
            if list.is_null() { return None; }
            let windows = list as *mut AnyObject; // CFArray and CFDictionary are NSArray and NSDictionary
            let count: usize = msg_send![windows, count];
            let number = |window: *mut AnyObject, key: &CFString| -> Option<i32> {
                let value: *mut AnyObject = msg_send![window, objectForKey: key.as_concrete_TypeRef() as *mut AnyObject];
                if value.is_null() { return None; }
                Some(msg_send![value, intValue])
            };
            let running = AnyClass::get(c"NSRunningApplication");
            let mut found = None;
            for i in 0..count {
                let window: *mut AnyObject = msg_send![windows, objectAtIndex: i];
                if number(window, &layer_key) != Some(0) { continue; }
                let Some(pid) = number(window, &pid_key).filter(|p| *p != std::process::id() as i32) else { continue };
                let Some(class) = running else { break };
                let app: *mut AnyObject = msg_send![class, runningApplicationWithProcessIdentifier: pid];
                if app.is_null() { continue; }
                let policy: isize = msg_send![app, activationPolicy];
                if policy == 0 { found = Some(app); break; } // a regular app, with a Dock icon
            }
            CFRelease(list);
            found
        }
    }

    pub fn ready(ask: bool) -> Result<(), String> {
        if crate::sys::can_paste(ask) {
            Ok(())
        } else {
            Err("Allow Caprec under System Settings → Privacy & Security → Accessibility (\"System & App Protection Override\" on newer macOS) to let Live control the mouse and keyboard.".into())
        }
    }

    pub fn cursor() -> Option<(f64, f64)> {
        unsafe {
            let e = CGEventCreate(null_mut());
            if e.is_null() { return None; }
            let p = CGEventGetLocation(e);
            CFRelease(e);
            Some((p.x, p.y))
        }
    }

    pub fn moved_away(expected: (f64, f64)) -> bool {
        let Some(now) = cursor() else { return false };
        ((now.0 - expected.0).powi(2) + (now.1 - expected.1).powi(2)).sqrt() > super::POINTER_TOLERANCE
    }

    pub fn recent_keyboard_input() -> bool {
        // kCGEventSourceStateHIDSystemState = 1, kCGEventKeyDown = 10.
        unsafe { CGEventSourceSecondsSinceLastEventType(1, 10) < 0.032 }
    }

    pub fn move_to(point: (f64, f64)) -> Result<(), String> {
        mouse(5, point, 0, 0); // kCGEventMouseMoved
        set_anchor(point);
        Ok(())
    }

    pub fn click(point: (f64, f64), button: Button, count: i64) -> Result<(), String> {
        let (button_index, down, up) = match button {
            Button::Left => (0, 1, 2),
            Button::Right => (1, 3, 4),
        };
        for i in 1..=count {
            mouse(down, point, button_index, i);
            mouse(up, point, button_index, i);
        }
        set_anchor(point);
        Ok(())
    }

    pub fn drag(from: (f64, f64), to: (f64, f64)) -> Result<(), String> {
        // 1 = left down, 6 = left dragged, 2 = left up.
        mouse(1, from, 0, 1);
        for i in 1..=10 {
            let t = f64::from(i) / 10.0;
            mouse(6, (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t), 0, 1);
            std::thread::sleep(std::time::Duration::from_millis(12));
        }
        mouse(2, to, 0, 1);
        set_anchor(to);
        Ok(())
    }

    pub fn scroll(dy: i64) -> Result<(), String> {
        unsafe {
            // Unit 0 = pixels; negative wheel1 scrolls the content down, matching dy > 0.
            let e = CGEventCreateScrollWheelEvent(null_mut(), 0, 1, (-dy).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32);
            post(e);
        }
        Ok(())
    }

    fn keycode(key: &str, layout: &super::Layout) -> Option<u16> {
        let mut chars = key.chars();
        if let (Some(ch), None) = (chars.next(), chars.next())
            && let Some(code) = layout.get(&ch)
        {
            return Some(*code);
        }
        static_keycode(key)
    }

    /// US-layout key codes: named keys on every layout, and the fallback for characters the
    /// current layout cannot produce without a modifier.
    #[cfg(test)]
    pub(super) fn keycode_for_test(key: &str, layout: &super::Layout) -> Option<u16> { keycode(key, layout) }

    fn static_keycode(key: &str) -> Option<u16> {
        Some(match key {
            "enter" | "return" => 36,
            "tab" => 48,
            "space" => 49,
            "escape" | "esc" => 53,
            "backspace" => 51,
            "delete" => 117,
            "left" => 123,
            "right" => 124,
            "down" => 125,
            "up" => 126,
            "home" => 115,
            "end" => 119,
            "pageup" => 116,
            "pagedown" => 121,
            "-" => 27,
            "=" => 24,
            "," => 43,
            "." => 47,
            "/" => 44,
            "[" => 33,
            "]" => 30,
            ";" => 41,
            "'" => 39,
            "`" => 50,
            "\\" => 42,
            letter if letter.len() == 1 => {
                let b = letter.as_bytes()[0];
                const LETTERS: [u16; 26] = [0, 11, 8, 2, 14, 3, 5, 4, 34, 38, 40, 37, 46, 45, 31, 35, 12, 15, 1, 17, 32, 9, 13, 7, 16, 6];
                const DIGITS: [u16; 10] = [29, 18, 19, 20, 21, 23, 22, 26, 28, 25];
                if b.is_ascii_lowercase() { LETTERS[(b - b'a') as usize] }
                else if b.is_ascii_digit() { DIGITS[(b - b'0') as usize] }
                else { return None }
            }
            _ => return None,
        })
    }

    fn key_event(code: u16, down: bool, flags: u64) {
        unsafe {
            let e = CGEventCreateKeyboardEvent(null_mut(), code, down);
            if !e.is_null() {
                CGEventSetFlags(e, flags);
            }
            post(e);
        }
    }

    pub fn press(chord: &str, layout: &super::Layout) -> Result<(), String> {
        let (flags, key) = chord_parts(chord)?;
        let code = keycode(&key, layout).ok_or_else(|| format!("Unsupported key: {key}"))?;
        key_event(code, true, flags);
        key_event(code, false, flags);
        Ok(())
    }

    /// The text as key events. Each printable ASCII character is a key of its own: Calculator and other
    /// apps that read keys take only the first character of an event. Anything else may be part of a
    /// longer sign (emoji), so it stays together, up to the 20 UTF-16 units macOS takes, and never
    /// splits a surrogate pair. A line break stays with what is before it: alone it could act as Enter.
    fn utf16_chunks(text: &str, max: usize) -> Vec<Vec<u16>> {
        let mut chunks = vec![];
        let mut current: Vec<u16> = vec![];
        for c in text.chars() {
            let mut buf = [0u16; 2];
            let units = c.encode_utf16(&mut buf);
            if !current.is_empty() && (c == ' ' || c.is_ascii_graphic() || current.len() + units.len() > max) {
                chunks.push(std::mem::take(&mut current));
            }
            current.extend_from_slice(units);
        }
        if !current.is_empty() {
            chunks.push(current);
        }
        chunks
    }

    #[cfg(test)]
    pub(super) fn utf16_chunks_for_test(text: &str, max: usize) -> Vec<Vec<u16>> { utf16_chunks(text, max) }

    pub fn pieces(text: &str) -> Vec<String> {
        text.chars().collect::<Vec<_>>().chunks(60).map(|c| c.iter().collect()).collect()
    }

    pub fn type_text(text: &str, _layout: &super::Layout) -> Result<(), String> {
        for units in utf16_chunks(text, 20) {
            for down in [true, false] {
                unsafe {
                    let e = CGEventCreateKeyboardEvent(null_mut(), 0, down);
                    if e.is_null() { return Err("Could not create keyboard event".into()); }
                    CGEventSetFlags(e, 0);
                    CGEventKeyboardSetUnicodeString(e, units.len(), units.as_ptr());
                    post(e);
                }
            }
        }
        Ok(())
    }

    fn scan_apps(dir: &std::path::Path, depth: u8, names: &mut Vec<String>) {
        if depth == 0 || names.len() > 600 { return; }
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            let file_name = entry.file_name();
            let Some(file_name) = file_name.to_str() else { continue };
            if let Some(stem) = file_name.strip_suffix(".app") {
                if !stem.is_empty() { names.push(stem.to_string()); }
                continue;
            }
            // Vendor folders such as /Applications/Adobe or Utilities hold apps one level down.
            if path.is_dir() { scan_apps(&path, depth - 1, names); }
        }
    }

    pub fn find_apps(query: &str) -> Result<Vec<String>, String> {
        let mut names: Vec<String> = Vec::new();
        let home = crate::settings::home();
        let dirs = [
            std::path::PathBuf::from("/Applications"),
            std::path::PathBuf::from("/System/Applications"),
            std::path::PathBuf::from("/System/Library/CoreServices"),
            std::path::PathBuf::from("/System/Library/CoreServices/Applications"),
            home.join("Applications"),
        ];
        for dir in dirs {
            scan_apps(&dir, 2, &mut names);
        }
        Ok(super::filter_apps(names, query))
    }

    fn launch(target: &str) -> Result<(), String> {
        let status = std::process::Command::new("open").args(["-a", target]).stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())
            .status().map_err(|_| "Could not start the app launcher.".to_string())?;
        if status.success() { Ok(()) } else { Err(format!("Could not open \"{target}\". Is it installed?")) }
    }

    pub fn open_app(name: &str) -> Result<(), String> {
        let target = match name {
            "calendar" => "Calendar",
            "mail" => "Mail",
            "calculator" => "Calculator",
            "notes" => "Notes",
            "files" => "Finder",
            "browser" => "Safari",
            "settings" => "System Settings",
            "music" => "Music",
            "camera" => "Photo Booth",
            "spotify" => "Spotify",
            "chrome" => "Google Chrome",
            "slack" => "Slack",
            "textedit" | "notepad" => "TextEdit",
            other => other,
        };
        if launch(target).is_ok() {
            return Ok(());
        }
        // The exact name was not installed: search every application folder for the best match
        // so "open the spreadsheet app" can resolve to Numbers or Excel when it is unambiguous.
        let matches = find_apps(target)?;
        if let Some(exact) = matches.iter().find(|app| app.eq_ignore_ascii_case(target)) {
            return launch(exact);
        }
        match matches.as_slice() {
            [only] => launch(only),
            [] => Err(format!("No installed app matches \"{target}\". Use find_app to see what is installed.")),
            many => Err(format!(
                "No app is named exactly \"{target}\". Installed matches: {}. Call open with one of these names, or use find_app.",
                many.join(", ")
            )),
        }
    }

}

#[cfg(target_os = "linux")]
#[path = "control_linux.rs"]
mod platform;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_actions_and_bounds() {
        let ok = json!({ "steps": [
            { "action": "click", "x": 10, "y": 20 },
            { "action": "type", "text": "hello" },
            { "action": "press", "text": "primary+a" },
            { "action": "scroll", "dy": -400 },
            { "action": "drag", "x": 0, "y": 1000 },
        ]});
        let steps = validate_steps(&ok).unwrap();
        assert_eq!(steps.len(), 5);
        assert_eq!(steps[0].x, Some(10.0));

        assert!(validate_steps(&json!({ "steps": [] })).is_err());
        assert!(validate_steps(&json!({ "steps": [{"action": "click", "x": 1001, "y": 0}] })).is_err());
        assert!(validate_steps(&json!({ "steps": [{"action": "click", "x": 10}] })).is_err());
        assert!(validate_steps(&json!({ "steps": [{"action": "rm -rf"}] })).is_err());
        assert_eq!(validate_steps(&json!({ "steps": [{"action": "open", "text": "Chrome"}] })).unwrap()[0].text.as_deref(), Some("chrome"));
        assert_eq!(validate_steps(&json!({ "steps": [{"action": "open", "text": "Safari.app"}] })).unwrap()[0].text.as_deref(), Some("browser"));
        assert_eq!(validate_steps(&json!({ "steps": [{"action": "open", "text": "Google Chrome"}] })).unwrap()[0].text.as_deref(), Some("chrome"));
        let other_app = validate_steps(&json!({ "steps": [{"action": "open", "text": "Visual Studio Code"}] }));
        assert_eq!(other_app.unwrap()[0].text.as_deref(), Some("Visual Studio Code"));
        assert!(validate_steps(&json!({ "steps": [{"action": "open", "text": "bad\nname"}] })).is_err());
        let find = validate_steps(&json!({ "steps": [{"action": "find_app", "text": "spread"}] })).unwrap();
        assert_eq!(find[0].action, "find_app");
        assert!(validate_steps(&json!({ "steps": [{"action": "find_app"}] })).is_ok(), "empty query lists apps");
        assert!(validate_steps(&json!({ "steps": [{"action": "find_app", "text": "x".repeat(201)}] })).is_err());

        let apps = ["Safari", "Google Chrome", "Calculator", "Notes", "Chrome Remote Desktop"].map(String::from).to_vec();
        assert_eq!(filter_apps(apps.clone(), "google")[0], "Google Chrome");
        assert_eq!(filter_apps(apps.clone(), "remote")[0], "Chrome Remote Desktop");
        assert_eq!(filter_apps(apps.clone(), "notes"), vec!["Notes"]);
        assert_eq!(filter_apps(apps, "").len(), 5);
        assert!(validate_steps(&json!({ "steps": [{"action": "scroll", "dy": 3001}] })).is_err());
        assert!(validate_steps(&json!({ "steps": [{"action": "scroll"}] })).is_err());
        assert!(validate_steps(&json!({ "steps": [{"action": "box", "x": 900, "y": 0, "w": 200, "h": 100}] })).is_err());
        assert!(validate_steps(&json!({ "steps": [{"action": "type", "text": ""}] })).is_err());
        let nine: Vec<Value> = (0..9).map(|_| json!({"action": "wait"})).collect();
        assert!(validate_steps(&json!({ "steps": nine })).is_err());
    }

    #[test]
    fn maps_normalized_points_inside_the_display() {
        let bounds = Rect { x: 100.0, y: 50.0, w: 1000.0, h: 500.0 };
        assert_eq!(point(bounds, 0.0, 0.0), (100.0, 50.0));
        assert_eq!(point(bounds, 500.0, 500.0), (600.0, 300.0));
        assert_eq!(point(bounds, 1000.0, 1000.0), (1099.0, 549.0), "never past the last pixel");
    }

    #[test]
    fn parses_shortcut_chords_with_platform_primary() {
        let (flags, key) = chord_parts("primary+shift+T").unwrap();
        assert_eq!(key, "t");
        assert_ne!(flags & FLAG_SHIFT, 0);
        if cfg!(target_os = "macos") { assert_ne!(flags & FLAG_COMMAND, 0); }
        else { assert_ne!(flags & FLAG_CONTROL, 0); }
        assert_eq!(chord_parts("enter").unwrap(), (0, "enter".into()));
        assert!(chord_parts("ctrl+shift").is_err());
        assert!(chord_parts("").is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn letters_resolve_through_the_keyboard_layout() {
        // Whatever layout is active, "a" must map to a real key, and an unknown glyph to none.
        let layout = Layout::new();
        assert_eq!(platform::keycode_for_test("a", &layout), Some(0), "no layout: US fallback");
        assert_eq!(platform::keycode_for_test("enter", &layout), Some(36));
        let azerty = Layout::from([('a', 12)]);
        assert_eq!(platform::keycode_for_test("a", &azerty), Some(12), "the layout wins over the US table");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn shortcuts_follow_azerty_and_qwerty_layouts() {
        // US key codes: a=0 q=12 w=13 z=6 m=46. On AZERTY the letters sit on other physical keys,
        // so reusing the US codes would turn select-all (a) into quit (q).
        let azerty = platform::keycodes_in_layout_for_test("com.apple.keylayout.ABC-AZERTY", "aqwzm");
        let qwerty = platform::keycodes_in_layout_for_test("com.apple.keylayout.US", "aqwzm");
        let Some(qwerty) = qwerty else { return eprintln!("US layout not installed: skipped") };
        assert_eq!(qwerty, [Some(0), Some(12), Some(13), Some(6), Some(46)]);
        let Some(azerty) = azerty else { return eprintln!("AZERTY layout not installed: skipped") };
        assert_eq!(azerty, [Some(12), Some(0), Some(6), Some(13), Some(41)], "AZERTY moves a, q, w, z, m");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn typing_is_blocked_for_terminals_and_password_fields() {
        for terminal in ["com.apple.Terminal", "com.googlecode.iterm2", "dev.warp.Warp-Stable"] {
            assert!(platform::block_reason_for_test(false, Some(terminal)).unwrap().contains("terminal"), "{terminal}");
        }
        assert!(platform::block_reason_for_test(true, Some("com.apple.Safari")).unwrap().contains("password"));
        assert!(platform::block_reason_for_test(true, None).is_some(), "secure input blocks even with no known app");
        assert!(platform::block_reason_for_test(false, Some("com.apple.Safari")).is_none());
        assert!(platform::block_reason_for_test(false, None).is_none());
        // The real lookup works on this machine: a bundle id looks like one.
        if let Some(id) = platform::front_bundle_for_test() {
            assert!(id.contains('.'), "{id}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn typed_text_fits_key_events_without_splitting_emoji() {
        let text = "😀".repeat(15) + "abc";
        let chunks = platform::utf16_chunks_for_test(&text, 20);
        assert!(chunks.iter().all(|c| c.len() <= 20));
        let joined: Vec<u16> = chunks.concat();
        assert_eq!(String::from_utf16(&joined).unwrap(), text);
        assert!(chunks.iter().all(|c| String::from_utf16(c).is_ok()), "no chunk ends mid-pair");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn each_plain_character_is_a_key_of_its_own() {
        let keys = |text: &str| -> Vec<String> { platform::utf16_chunks_for_test(text, 20).iter().map(|c| String::from_utf16(c).unwrap()).collect() };
        assert_eq!(keys("18*3="), ["1", "8", "*", "3", "="], "Calculator reads one character per key");
        assert_eq!(keys("a\n\nb"), ["a\n\n", "b"], "a line break alone could act as Enter");
        assert_eq!(keys("👩‍👩‍👧"), ["👩‍👩‍👧"], "a joined emoji stays whole");
    }

    #[test]
    fn app_names_never_panic_or_take_paths() {
        assert_eq!(normalize_open("微信").as_deref(), Some("微信"));
        assert_eq!(normalize_open("Safari.APP").as_deref(), Some("browser"));
        assert_eq!(normalize_open("é.app").as_deref(), Some("é"));
        assert!(normalize_open("/Users/x/Downloads/evil.app/").is_none());
        // Instant "open ..." accepts every built-in alias, not only names installed as such.
        for name in ["chrome", "files", "settings", "browser", "camera", "google chrome", "safari", "desktop", "notes", "textedit"] {
            assert!(can_open(name), "{name}");
        }
        assert!(!can_open("open the pod bay doors"));
    }

    /// Enter sends a typed request on key down; its key up comes once the request is running.
    #[cfg(target_os = "macos")]
    #[test]
    fn releasing_a_key_or_button_is_not_a_takeover() {
        for release in [2, 4, 11, 12, 26] { // left up, right up, key up, flags changed, other up
            assert_eq!(platform::TAP_EVENTS & (1 << release), 0, "event {release}");
        }
        for press in [1, 3, 10, 22, 25] {
            assert_ne!(platform::TAP_EVENTS & (1 << press), 0, "event {press}");
        }
    }

    #[test]
    fn keys_pressed_by_hand_are_told_from_our_own() {
        let mut k = Keys { base: u32::MAX, sent: 0 };
        assert!(!k.by_hand(u32::MAX, true));
        k.sent += 2;
        assert!(!k.by_hand(0, false), "one of ours counted, one on its way");
        assert!(!k.by_hand(1, false), "both counted");
        assert!(k.by_hand(2, false), "one more: the owner's");
        assert!(!k.by_hand(2, false), "told once");
        k.sent += 1;
        assert!(!k.by_hand(2, true), "ours was dropped");
        assert!(k.by_hand(3, false), "so it does not hide the owner's");
    }

    #[test]
    fn only_web_and_mail_links_open() {
        assert!(check_url("https://example.com/a?b=c").is_ok());
        assert!(check_url("mailto:ann@example.com?subject=Hi&body=See%20you").is_ok());
        for bad in ["file:///etc/passwd", "x-apple.systempreferences:com.apple.preference.security", "javascript:alert(1)", "whatsapp://send?text=x", "not a url"] {
            assert!(check_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_failed_batch_says_what_already_ran() {
        let steps = validate_steps(&json!({ "steps": [{"action": "wait"}, {"action": "open", "text": "Zzqx No Such App 4821"}] })).unwrap();
        let (cancel, mut none) = (AtomicBool::new(false), || {});
        let (mut report, mut mark) = (|_: &str| {}, |_: &Step| {});
        let mut ok = || Ok(());
        let mut ok2 = || Ok(());
        let layout = Layout::new();
        let mut ctx = Context { bounds: Rect { x: 0.0, y: 0.0, w: 100.0, h: 100.0 }, layout: &layout, cancelled: &cancel, report: &mut report, mark: &mut mark, yield_focus: &mut none, ensure_not_self: &mut ok, blocked: &mut ok2 };
        let err = perform(&steps, &mut ctx).unwrap_err();
        assert!(err.contains("Already done before it failed: wait"), "{err}");
    }

}
