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

/// Labels that usually mean an action is hard to undo or leaves the machine (sending, paying,
/// deleting, publishing). Live pauses for a local click before pressing one.
pub fn destructive(label: &str) -> bool {
    label
        .split(|c: char| !c.is_ascii_alphanumeric())
        .map(str::to_ascii_lowercase)
        .any(|word| matches!(word.as_str(),
            "delete" | "remove" | "trash" | "erase" | "send" | "submit" | "purchase" | "buy" | "pay"
            | "checkout" | "publish" | "post" | "order" | "commit" | "push" | "grant" | "revoke"
            | "approve" | "allow" | "permissions" | "permission"))
}

/// Keyboard chords that delete things: Delete or Backspace, with or without a modifier.
pub fn destructive_chord(chord: &str) -> bool {
    chord
        .split(['+', ' '])
        .filter(|key| !key.is_empty())
        .map(str::to_ascii_lowercase)
        .any(|key| matches!(key.as_str(), "delete" | "del" | "backspace"))
}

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

/// Which key code types each character on the keyboard layout in use.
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
                let chars: Vec<char> = text.chars().collect();
                for chunk in chars.chunks(60) {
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
                    platform::type_text(&chunk.iter().collect::<String>())?;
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
pub fn ready(ask: bool) -> Result<(), String> {
    platform::ready(ask)
}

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

/// The process id of the app in front. AppKit call: run it on the main thread on macOS.
pub fn front_pid() -> Option<i32> { platform::front_pid() }

/// The app in front: its bundle id on macOS, its window class on Linux (X11). For instant commands.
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

const FLAG_SHIFT: u64 = 0x0002_0000;
const FLAG_CONTROL: u64 = 0x0004_0000;
const FLAG_ALT: u64 = 0x0008_0000;
const FLAG_COMMAND: u64 = 0x0010_0000;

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
            if marker != SYNTHETIC_MARKER {
                LAST_INPUT_MS.store(now_ms(), Ordering::Relaxed);
            }
        }
        event
    }

    fn ensure_tap() {
        if TAP_STARTED.swap(true, Ordering::SeqCst) { return; }
        let spawned = std::thread::Builder::new().name("caprec input tap".into()).spawn(|| {
            let tap = unsafe {
                // 1 = kCGSessionEventTap, 0 = head insert, 1 = listen only.
                CGEventTapCreate(1, 0, 1, TAP_EVENTS, input_tap, null_mut())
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
        if let Some(point) = cursor() { set_anchor(point); }
        LAST_INPUT_MS.store(0, Ordering::Relaxed);
        ARM_AT_MS.store(now_ms().max(1), Ordering::Relaxed);
        TAKEOVER_ARMED.store(true, Ordering::Relaxed);
    }

    pub(super) fn took_over() -> bool {
        if !TAKEOVER_ARMED.load(Ordering::Relaxed) { return false; }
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

    /// Terminal emulators: Live never types into them (a command typed there runs for real).
    const TERMINALS: &[&str] = &[
        "com.apple.Terminal", "com.googlecode.iterm2", "dev.warp.Warp-Stable", "net.kovidgoyal.kitty",
        "com.mitchellh.ghostty", "org.alacritty", "com.github.wez.wezterm", "co.zeit.hyper",
        // Apps that run scripts or hold a terminal of their own.
        "com.apple.ScriptEditor2", "com.apple.Automator", "com.apple.shortcuts", "com.microsoft.VSCode",
        "com.todesktop.230313mzl4w4u92", "com.exafunction.windsurf", "dev.zed.Zed", "com.panic.Prompt3",
    ];

    fn frontmost_bundle_id() -> Option<String> {
        unsafe {
            let workspace = AnyClass::get(c"NSWorkspace")?;
            let shared: *mut AnyObject = msg_send![workspace, sharedWorkspace];
            if shared.is_null() { return None; }
            let app: *mut AnyObject = msg_send![shared, frontmostApplication];
            if app.is_null() { return None; }
            let id: *mut AnyObject = msg_send![app, bundleIdentifier];
            if id.is_null() { return None; }
            let text: *const std::ffi::c_char = msg_send![id, UTF8String];
            if text.is_null() { return None; }
            std::ffi::CStr::from_ptr(text).to_str().ok().map(String::from)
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
        TERMINALS.contains(&front_bundle?)
            .then(|| "The app in front is a terminal or runs code. Live does not click, type or press keys in it. Open another app, or ask the user to do it.".into())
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
            Err("Allow Caprec under System Settings → Privacy & Security → Accessibility to let Live control the mouse and keyboard.".into())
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

    /// macOS takes at most 20 UTF-16 units per key event; never split a surrogate pair (emoji).
    fn utf16_chunks(text: &str, max: usize) -> Vec<Vec<u16>> {
        let mut chunks = vec![];
        let mut current: Vec<u16> = vec![];
        for c in text.chars() {
            let mut buf = [0u16; 2];
            let units = c.encode_utf16(&mut buf);
            if current.len() + units.len() > max {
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

    pub fn type_text(text: &str) -> Result<(), String> {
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
mod platform {
    use std::process::{Command, Stdio};

    use super::{Button, chord_parts};

    fn run(args: &[&str]) -> Result<String, String> {
        let out = Command::new("xdotool").args(args).stdin(Stdio::null()).output()
            .map_err(|_| "Live control on Linux needs xdotool installed.".to_string())?;
        if !out.status.success() {
            return Err("xdotool could not perform that action.".into());
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    pub(super) fn yield_focus() {}

    pub(super) fn front_pid() -> Option<i32> { None }

    pub(super) fn front_app() -> Option<String> {
        run(&["getactivewindow", "getwindowclassname"]).ok().filter(|class| !class.is_empty())
    }

    pub(super) fn input_blocked() -> Option<String> {
        // The window class, not the title: GNOME Terminal's title is just "user@host: ~".
        let class = run(&["getactivewindow", "getwindowclassname"]).ok()?.to_ascii_lowercase();
        ["terminal", "konsole", "xterm", "alacritty", "kitty", "tilix", "wezterm", "ghostty", "foot", "terminator", "code", "cursor"].iter()
            .any(|t| class.contains(t))
            .then(|| "The app in front is a terminal or runs code. Live does not click, type or press keys in it. Open another app, or ask the user to do it.".into())
    }

    pub(super) fn self_has_focus() -> bool {
        run(&["getactivewindow", "getwindowname"]).is_ok_and(|title| title.to_ascii_lowercase().contains("caprec"))
    }

    pub fn ready(_ask: bool) -> Result<(), String> {
        match Command::new("xdotool").arg("version").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status() {
            Ok(s) if s.success() => Ok(()),
            _ => Err("Live control on Linux needs xdotool installed.".into()),
        }
    }
    /// Device pixels per logical point of the display Live acts on: xdotool works in pixels,
    /// Live in the logical points Tauri reports (they differ on a HiDPI X11 desktop).
    static SCALE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0x3FF0_0000_0000_0000); // 1.0

    pub fn set_pixel_scale(scale: f64) {
        let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
        SCALE.store(scale.to_bits(), std::sync::atomic::Ordering::Relaxed);
    }

    fn scale() -> f64 { f64::from_bits(SCALE.load(std::sync::atomic::Ordering::Relaxed)) }

    pub fn cursor() -> Option<(f64, f64)> {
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
    pub(super) fn arm_takeover() {}
    pub(super) fn took_over() -> bool { false }
    pub fn move_to(point: (f64, f64)) -> Result<(), String> {
        let k = scale();
        run(&["mousemove", &format!("{:.0}", point.0 * k), &format!("{:.0}", point.1 * k)]).map(|_| ())
    }
    pub fn click(point: (f64, f64), button: Button, count: i64) -> Result<(), String> {
        move_to(point)?;
        let button = match button { Button::Left => "1", Button::Right => "3" };
        run(&["click", "--repeat", &count.to_string(), "--delay", "60", button]).map(|_| ())
    }
    pub fn drag(from: (f64, f64), to: (f64, f64)) -> Result<(), String> {
        move_to(from)?;
        run(&["mousedown", "1"])?;
        for i in 1..=10 {
            let t = f64::from(i) / 10.0;
            move_to((from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t))?;
            std::thread::sleep(std::time::Duration::from_millis(12));
        }
        run(&["mouseup", "1"]).map(|_| ())
    }
    pub fn scroll(dy: i64) -> Result<(), String> {
        let button = if dy < 0 { "4" } else { "5" };
        let times = ((dy.abs() as f64 / 100.0).ceil() as i64).clamp(1, 20);
        run(&["click", "--repeat", &times.to_string(), button]).map(|_| ())
    }
    pub fn layout() -> super::Layout { super::Layout::new() }

    pub fn press(chord: &str, _layout: &super::Layout) -> Result<(), String> {
        let (flags, key) = chord_parts(chord)?;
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
    pub fn type_text(text: &str) -> Result<(), String> {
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
}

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
    fn destructive_labels_and_chords_ask_first() {
        for label in ["Send", "Send message", "Delete", "Move to Trash", "Buy now", "Pay $4", "Publish", "Post", "Commit changes", "Order", "Approve", "Allow", "Submit", "File > Move to Trash"] {
            assert!(destructive(label), "{label}");
        }
        for safe in ["Search", "Save", "Open", "Reply", "Cancel", "Settings", "Preview", "Postman", "Next"] {
            assert!(!destructive(safe), "{safe}");
        }
        assert!(destructive_chord("primary+backspace"));
        assert!(destructive_chord("delete"));
        assert!(destructive_chord("shift+Delete"));
        assert!(!destructive_chord("enter"));
        assert!(!destructive_chord("primary+s"));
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
