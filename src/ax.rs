//! The front app's controls through macOS Accessibility, so Live can act on a button, field or
//! list row by name instead of guessing pixels from a screenshot. A snapshot lists the visible
//! controls of the focused window with short ids; actions refer to those ids. Menus are pressed by
//! path ("Chat > Search Chat"). Linux has no equivalent here yet: it gets no snapshot and Live
//! falls back to the screenshot.

use crate::capture::Rect;

/// One control the model can act on.
#[derive(Debug, Clone, PartialEq)]
pub struct Control {
    pub role: String,
    pub label: String,
    pub value: String,
    pub frame: Rect,
    pub enabled: bool,
    pub focused: bool,
}

impl Control {
    pub fn center(&self) -> (f64, f64) {
        (self.frame.x + self.frame.w / 2.0, self.frame.y + self.frame.h / 2.0)
    }
}

/// Visible text without the invisible direction marks some apps (WhatsApp) put in every label.
pub fn clean(text: &str) -> String {
    let no_marks: String = text
        .chars()
        .filter(|c| !matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}'))
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    no_marks.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn short(text: &str, max: usize) -> String {
    let text = clean(text);
    if text.chars().count() <= max {
        return text;
    }
    let mut out: String = text.chars().take(max).collect();
    out.push('…');
    out
}

/// "AXTextField" -> "text field": what the model reads in the control list.
pub fn role_name(role: &str) -> String {
    match role {
        "AXButton" => "button",
        "AXTextField" => "text field",
        "AXSearchField" => "search field",
        "AXTextArea" => "text area",
        "AXStaticText" => "text",
        "AXCheckBox" => "checkbox",
        "AXRadioButton" => "radio",
        "AXPopUpButton" => "popup",
        "AXMenuButton" => "menu button",
        "AXComboBox" => "combo box",
        "AXLink" => "link",
        "AXCell" => "cell",
        "AXRow" => "row",
        "AXTab" | "AXTabButton" => "tab",
        "AXImage" => "image",
        "AXSlider" => "slider",
        "AXDisclosureTriangle" => "disclosure",
        "AXMenuItem" => "menu item",
        "AXIncrementor" => "stepper",
        other => return other.trim_start_matches("AX").to_ascii_lowercase(),
    }
    .to_string()
}

/// The list the model reads: `[id] role "label" = value`, ids starting at 1.
pub fn render(controls: &[Control]) -> String {
    let mut out = String::new();
    for (i, c) in controls.iter().enumerate() {
        out.push_str(&format!("[{}] {}", i + 1, role_name(&c.role)));
        if !c.label.is_empty() {
            out.push_str(&format!(" \"{}\"", short(&c.label, 80)));
        }
        if !c.value.is_empty() && c.value != c.label {
            out.push_str(&format!(" = \"{}\"", short(&c.value, 80)));
        }
        if c.focused {
            out.push_str(" (focused)");
        }
        if !c.enabled {
            out.push_str(" (disabled)");
        }
        out.push('\n');
    }
    out
}

/// Split "Chat > Search Chat" (or "Chat → Search Chat") into menu titles.
pub fn menu_path(path: &str) -> Vec<String> {
    path.split(['>', '→', '/'])
        .map(clean)
        .filter(|p| !p.is_empty())
        .collect()
}

/// Titles compare without case, direction marks or a trailing ellipsis ("Save…" == "save").
#[cfg(any(target_os = "macos", test))]
pub fn same_title(a: &str, b: &str) -> bool {
    let norm = |s: &str| clean(s).trim_end_matches(['…', '.']).trim().to_lowercase();
    norm(a) == norm(b)
}

/// What Live sees of the front app.
pub struct Snapshot {
    pub app: String,
    pub window: String,
    pub menus: Vec<String>,
    pub controls: Vec<Control>,
    #[cfg(target_os = "macos")]
    refs: Vec<platform::Element>,
}

impl Snapshot {
    #[cfg(test)]
    pub fn empty_for_test() -> Self {
        Snapshot {
            app: String::new(), window: String::new(), menus: vec![], controls: vec![],
            #[cfg(target_os = "macos")]
            refs: vec![],
        }
    }

    pub fn get(&self, id: usize) -> Result<&Control, String> {
        id.checked_sub(1)
            .and_then(|i| self.controls.get(i))
            .ok_or_else(|| format!("There is no control [{id}] in the latest list. Use an id from the newest screen."))
    }

    /// Press the control through Accessibility, without moving the pointer. None when it has no
    /// press action (the caller clicks it instead); Some(false) when the app reported an error,
    /// which often happens after the press worked (a dialog opened), so never press again blindly.
    pub fn press(&self, id: usize) -> Result<Option<bool>, String> {
        self.get(id)?;
        #[cfg(target_os = "macos")]
        return Ok(self.refs[id - 1].press());
        #[cfg(not(target_os = "macos"))]
        Ok(None)
    }
}

/// The controls of the front app's focused window, or None without Accessibility access or on
/// other platforms. `pid` is the app to read (the one in front, not Caprec).
pub fn snapshot(pid: i32) -> Option<Snapshot> {
    #[cfg(target_os = "macos")]
    return platform::snapshot(pid);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = pid;
        None
    }
}

/// Press a menu item of the app by path, e.g. "Chat > Search Chat".
pub fn press_menu(pid: i32, path: &str) -> Result<(), String> {
    let parts = menu_path(path);
    if parts.len() < 2 {
        return Err("Give the menu path as \"Menu > Item\", for example \"File > New Window\".".into());
    }
    #[cfg(target_os = "macos")]
    return platform::press_menu(pid, &parts);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = pid;
        Err("Menus by name are not available on this desktop. Use the screenshot instead.".into())
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use std::ffi::c_void;
    use std::ptr::null;
    use std::time::{Duration, Instant};

    use core_foundation::base::{CFType, CFTypeRef, TCFType};
    use core_foundation::boolean::CFBoolean;
    use core_foundation::number::CFNumber;
    use core_foundation::string::{CFString, CFStringRef};

    use super::{Control, Snapshot, clean, same_title};
    use crate::capture::Rect;

    /// Bounds the walk so a huge window (a long chat, a spreadsheet) cannot stall a step.
    const MAX_NODES: usize = 2500;
    const MAX_CONTROLS: usize = 220;
    const MAX_DEPTH: usize = 40;
    const BUDGET: Duration = Duration::from_millis(1500);

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn AXUIElementCreateApplication(pid: i32) -> CFTypeRef;
        fn AXUIElementCreateSystemWide() -> CFTypeRef;
        fn AXUIElementCopyAttributeValue(element: CFTypeRef, attribute: CFStringRef, value: *mut CFTypeRef) -> i32;
        fn AXUIElementCopyActionNames(element: CFTypeRef, names: *mut CFTypeRef) -> i32;
        fn AXUIElementPerformAction(element: CFTypeRef, action: CFStringRef) -> i32;
        fn AXUIElementSetMessagingTimeout(element: CFTypeRef, seconds: f32) -> i32;
        fn AXValueGetValue(value: CFTypeRef, kind: u32, out: *mut c_void) -> bool;
        fn CFGetTypeID(cf: CFTypeRef) -> usize;
        fn CFArrayGetTypeID() -> usize;
        fn CFArrayGetCount(array: CFTypeRef) -> isize;
        fn CFArrayGetValueAtIndex(array: CFTypeRef, index: isize) -> CFTypeRef;
    }

    #[repr(C)]
    #[derive(Default)]
    struct Point { x: f64, y: f64 }
    #[repr(C)]
    #[derive(Default)]
    struct Size { w: f64, h: f64 }

    /// A retained AXUIElement.
    pub struct Element(CFType);

    impl Element {
        fn raw(&self) -> CFTypeRef { self.0.as_CFTypeRef() }

        fn attr(&self, name: &str) -> Option<CFType> {
            let key = CFString::new(name);
            let mut out: CFTypeRef = null();
            let err = unsafe { AXUIElementCopyAttributeValue(self.raw(), key.as_concrete_TypeRef(), &mut out) };
            (err == 0 && !out.is_null()).then(|| unsafe { CFType::wrap_under_create_rule(out) })
        }

        fn text(&self, name: &str) -> String {
            self.attr(name).and_then(|v| v.downcast::<CFString>()).map(|s| s.to_string()).unwrap_or_default()
        }

        /// AXValue as text: strings as is, numbers (checkbox state, slider) as numbers.
        fn value(&self) -> String {
            let Some(v) = self.attr("AXValue") else { return String::new() };
            if let Some(s) = v.downcast::<CFString>() {
                return s.to_string();
            }
            if let Some(n) = v.downcast::<CFNumber>() {
                return n.to_f64().map(|f| if f.fract() == 0.0 { format!("{f:.0}") } else { format!("{f}") }).unwrap_or_default();
            }
            String::new()
        }

        fn flag(&self, name: &str) -> Option<bool> {
            self.attr(name).and_then(|v| v.downcast::<CFBoolean>()).map(bool::from)
        }

        fn element(&self, name: &str) -> Option<Element> {
            self.attr(name).map(Element)
        }

        fn list(&self, name: &str) -> Vec<Element> {
            let Some(array) = self.attr(name) else { return vec![] };
            let raw = array.as_CFTypeRef();
            if unsafe { CFGetTypeID(raw) != CFArrayGetTypeID() } {
                return vec![];
            }
            let count = unsafe { CFArrayGetCount(raw) };
            (0..count)
                .filter_map(|i| {
                    let item = unsafe { CFArrayGetValueAtIndex(raw, i) };
                    (!item.is_null()).then(|| Element(unsafe { CFType::wrap_under_get_rule(item) }))
                })
                .collect()
        }

        fn frame(&self) -> Option<Rect> {
            let (mut p, mut s) = (Point::default(), Size::default());
            let pos = self.attr("AXPosition")?;
            let size = self.attr("AXSize")?;
            // kAXValueCGPointType = 1, kAXValueCGSizeType = 2.
            let ok = unsafe {
                AXValueGetValue(pos.as_CFTypeRef(), 1, &mut p as *mut Point as *mut c_void)
                    && AXValueGetValue(size.as_CFTypeRef(), 2, &mut s as *mut Size as *mut c_void)
            };
            (ok && s.w > 0.0 && s.h > 0.0).then_some(Rect { x: p.x, y: p.y, w: s.w, h: s.h })
        }

        fn actions(&self) -> Vec<String> {
            let mut out: CFTypeRef = null();
            if unsafe { AXUIElementCopyActionNames(self.raw(), &mut out) } != 0 || out.is_null() {
                return vec![];
            }
            let array = unsafe { CFType::wrap_under_create_rule(out) };
            let raw = array.as_CFTypeRef();
            let count = unsafe { CFArrayGetCount(raw) };
            (0..count)
                .filter_map(|i| {
                    let item = unsafe { CFArrayGetValueAtIndex(raw, i) };
                    (!item.is_null()).then(|| unsafe { CFString::wrap_under_get_rule(item as CFStringRef) }.to_string())
                })
                .collect()
        }

        pub fn press(&self) -> Option<bool> {
            if !self.actions().iter().any(|a| a == "AXPress") {
                return None;
            }
            let action = CFString::new("AXPress");
            Some(unsafe { AXUIElementPerformAction(self.raw(), action.as_concrete_TypeRef()) == 0 })
        }

        fn same(&self, other: &Element) -> bool {
            self.0 == other.0
        }
    }

    fn app(pid: i32) -> Option<Element> {
        let raw = unsafe { AXUIElementCreateApplication(pid) };
        if raw.is_null() {
            return None;
        }
        // A hung app must not hang Live: 1 s for every element (the app element's own timeout
        // does not reach its children).
        static TIMEOUT: std::sync::Once = std::sync::Once::new();
        TIMEOUT.call_once(|| unsafe {
            let system = AXUIElementCreateSystemWide();
            if !system.is_null() {
                AXUIElementSetMessagingTimeout(system, 1.0);
                CFType::wrap_under_create_rule(system);
            }
        });
        let app = Element(unsafe { CFType::wrap_under_create_rule(raw) });
        unsafe { AXUIElementSetMessagingTimeout(app.raw(), 1.0) };
        Some(app)
    }

    /// Roles worth listing even without a press action.
    fn listed(role: &str) -> bool {
        matches!(
            role,
            "AXButton" | "AXTextField" | "AXSearchField" | "AXTextArea" | "AXCheckBox" | "AXRadioButton"
                | "AXPopUpButton" | "AXMenuButton" | "AXComboBox" | "AXLink" | "AXCell" | "AXRow" | "AXTab"
                | "AXTabButton" | "AXSlider" | "AXDisclosureTriangle" | "AXIncrementor" | "AXStaticText"
        )
    }

    /// A row or cell usually has no title of its own: name it after the text inside it.
    fn inner_text(el: &Element, depth: usize, out: &mut Vec<String>) {
        if depth == 0 || out.len() >= 3 {
            return;
        }
        for child in el.list("AXChildren") {
            let role = child.text("AXRole");
            let text = if role == "AXStaticText" { child.value() } else { child.text("AXDescription") };
            let text = clean(&text);
            if !text.is_empty() && !out.contains(&text) {
                out.push(text);
                if out.len() >= 3 {
                    return;
                }
            }
            inner_text(&child, depth - 1, out);
        }
    }

    fn overlaps(a: Rect, b: Rect) -> bool {
        a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
    }

    pub fn snapshot(pid: i32) -> Option<Snapshot> {
        let app = app(pid)?;
        let app_name = clean(&app.text("AXTitle"));
        let window = app.element("AXFocusedWindow").or_else(|| app.element("AXMainWindow"))
            .or_else(|| app.list("AXWindows").into_iter().next())?;
        let window_title = clean(&window.text("AXTitle"));
        let window_frame = window.frame();
        let focused = app.element("AXFocusedUIElement");
        let menus = app.element("AXMenuBar")
            .map(|bar| bar.list("AXChildren").iter().map(|m| clean(&m.text("AXTitle"))).filter(|t| !t.is_empty() && t != "Apple").collect())
            .unwrap_or_default();

        let started = Instant::now();
        let mut controls = Vec::new();
        let mut refs = Vec::new();
        let mut visited = 0usize;
        let mut stack: Vec<(Element, usize)> = vec![(window, 0)];
        // Depth-first in reading order: reverse children onto the stack.
        while let Some((el, depth)) = stack.pop() {
            visited += 1;
            if visited > MAX_NODES || controls.len() >= MAX_CONTROLS || started.elapsed() > BUDGET {
                break;
            }
            let role = el.text("AXRole");
            let frame = el.frame();
            // Off-screen rows of a scrolled list and zero-size helpers are noise.
            let visible = match (frame, window_frame) {
                (Some(f), Some(w)) => overlaps(f, w),
                (Some(_), None) => true,
                _ => false,
            };
            if visible && let Some(frame) = frame {
                let mut label = clean(&el.text("AXTitle"));
                if label.is_empty() {
                    label = clean(&el.text("AXDescription"));
                }
                let value = clean(&el.value());
                if label.is_empty() && matches!(role.as_str(), "AXCell" | "AXRow" | "AXButton" | "AXLink") {
                    let mut parts = Vec::new();
                    inner_text(&el, 3, &mut parts);
                    label = parts.join(" · ");
                }
                let named = !label.is_empty() || !value.is_empty();
                let keep = if role == "AXStaticText" {
                    !value.is_empty()
                } else {
                    (listed(&role) && (named || matches!(role.as_str(), "AXTextField" | "AXTextArea" | "AXSearchField")))
                        || (named && el.actions().iter().any(|a| a == "AXPress"))
                };
                if keep {
                    let is_focused = focused.as_ref().is_some_and(|f| f.same(&el));
                    controls.push(Control {
                        role: role.clone(),
                        label,
                        value,
                        frame,
                        enabled: el.flag("AXEnabled").unwrap_or(true),
                        focused: is_focused,
                    });
                    refs.push(Element(el.0.clone()));
                }
            }
            // A list row is listed once; its own text and buttons inside are still walked.
            if depth < MAX_DEPTH && (visible || frame.is_none()) {
                let children = el.list("AXChildren");
                for child in children.into_iter().rev() {
                    stack.push((child, depth + 1));
                }
            }
        }
        Some(Snapshot { app: app_name, window: window_title, menus, controls, refs })
    }

    pub fn press_menu(pid: i32, parts: &[String]) -> Result<(), String> {
        let app = app(pid).ok_or("Could not read the app's menus.")?;
        let bar = app.element("AXMenuBar").ok_or("This app has no menu bar Live can read.")?;
        let mut items = bar.list("AXChildren");
        for (i, part) in parts.iter().enumerate() {
            let last = i + 1 == parts.len();
            let found = items.into_iter().find(|item| same_title(&item.text("AXTitle"), part));
            let Some(item) = found else {
                return Err(format!("No menu item \"{part}\". Check the menu names in the latest screen."));
            };
            if last {
                if item.flag("AXEnabled") == Some(false) {
                    return Err(format!("\"{part}\" is disabled right now."));
                }
                return match item.press() {
                    Some(true) => Ok(()),
                    Some(false) => Err(format!("\"{part}\" may have been chosen, but the app did not confirm. Check the new screen before trying again.")),
                    None => Err(format!("\"{part}\" cannot be chosen.")),
                };
            }
            // A menu's items live in its one AXMenu child.
            items = item.list("AXChildren").into_iter().next().map(|menu| menu.list("AXChildren")).unwrap_or_default();
        }
        Err("Empty menu path.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn control(role: &str, label: &str, value: &str) -> Control {
        Control { role: role.into(), label: label.into(), value: value.into(), frame: Rect { x: 10.0, y: 20.0, w: 100.0, h: 30.0 }, enabled: true, focused: false }
    }

    #[test]
    fn renders_a_compact_list_with_ids() {
        let mut field = control("AXTextField", "Search", "mon");
        field.focused = true;
        let mut send = control("AXButton", "Send", "");
        send.enabled = false;
        let list = render(&[control("AXCell", "Mon soleil · I love you", ""), field, send]);
        assert_eq!(list, "[1] cell \"Mon soleil · I love you\"\n[2] text field \"Search\" = \"mon\" (focused)\n[3] button \"Send\" (disabled)\n");
        assert_eq!(control("AXButton", "", "").center(), (60.0, 35.0));
    }

    #[test]
    fn strips_direction_marks_and_matches_menu_titles() {
        assert_eq!(clean("\u{200e}Search Chat\u{200e}"), "Search Chat");
        assert_eq!(clean("  a\n\tb  "), "a b");
        assert_eq!(menu_path("Chat > Search Chat"), ["Chat", "Search Chat"]);
        assert_eq!(menu_path("File → Save…"), ["File", "Save…"]);
        assert!(same_title("\u{200e}Search Chat", "search chat"));
        assert!(same_title("Save…", "Save"));
        assert!(!same_title("Save As…", "Save"));
    }

    #[test]
    fn ids_are_checked_against_the_latest_list() {
        let snap = Snapshot {
            app: "X".into(), window: "W".into(), menus: vec![], controls: vec![control("AXButton", "OK", "")],
            #[cfg(target_os = "macos")]
            refs: vec![],
        };
        assert!(snap.get(1).is_ok());
        assert!(snap.get(0).is_err());
        assert!(snap.get(2).unwrap_err().contains("[2]"));
    }

    /// Reads a real app. Needs Accessibility for the process running the tests, so it is ignored
    /// by default: `cargo test --locked ax::tests::reads_finder -- --ignored`.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore]
    fn reads_finder() {
        let name = std::env::var("AX_APP").unwrap_or_else(|_| "Finder".into());
        let pid = std::process::Command::new("pgrep").args(["-x", &name]).output().unwrap();
        let pid: i32 = String::from_utf8_lossy(&pid.stdout).trim().parse().unwrap();
        let snap = snapshot(pid).expect("the app has a window");
        assert!(!snap.menus.is_empty(), "no menus: is Accessibility allowed for this terminal?");
        eprintln!("menus: {:?}", snap.menus);
        eprintln!("{} / {}: {} controls\n{}", snap.app, snap.window, snap.controls.len(), render(&snap.controls));
    }
}
