//! The one set of safety rules for everything Caprec does on this computer, by voice.
//! `decide` answers for one action on what is in front right now: do it, ask the owner, or refuse.
//! Pure rules, no input and no screen reading here. The model's arguments and the words on screen
//! are untrusted: a rule must hold whatever they say.

use std::collections::HashSet;

use url::Url;

use crate::ax::Control;
use crate::capture::Rect;
use crate::{ax, control, policy_apps as apps};

pub use crate::policy_apps::known_browser;
pub use crate::policy_apps::{owner_page, private_app, private_settings, runs_code};
pub use crate::policy_sites::{sites_in, unapproved_site};
pub use crate::policy_words::risky;
use crate::policy_sites::{address, open_url};
use crate::policy_words::{publishes, words};

/// What is in front, read just before the action.
#[derive(Debug, Clone, Default)]
pub struct Scene {
    pub app_id: String,
    pub app_name: String,
    pub window: String,
    pub browser: bool,
    pub page: Option<Url>,
    /// Where the page is on screen; None when the browser doesn't list its controls.
    pub page_area: Option<Rect>,
    pub focused: Option<Control>,
    /// The desktop lists no controls and no pages (Linux): what can't be known is asked about.
    pub blind: bool,
    /// Tab moved the keyboard since the last click.
    pub tabbed: bool,
}

/// One action, with the control it is aimed at.
#[derive(Debug, Clone)]
pub enum Act<'a> {
    Click(&'a Control),
    ClickAt(Option<&'a Control>),
    Type { text: &'a str, submit: bool, field: Option<&'a Control> },
    Press(&'a str),
    Menu(&'a str),
    Scroll,
    OpenApp,
    OpenUrl(&'a Url),
    OpenFile,
    ReadFile(&'a str),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    Allow,
    Ask(String),
    Refuse(String),
}

use Verdict::{Allow, Ask, Refuse};

pub fn decide(act: &Act, scene: &Scene, sites: &HashSet<String>) -> Verdict {
    match act {
        // Always possible, to get away from an app where nothing else is.
        Act::OpenApp | Act::OpenFile => return Allow,
        Act::OpenUrl(url) => return open_url(url, sites),
        Act::ReadFile(path) => return Ask(read_question(path)),
        _ => {}
    }
    if let Some(why) = off_limits(scene) {
        return Refuse(why);
    }
    match act {
        Act::Click(control) => click(control, scene),
        Act::ClickAt(Some(control)) => click(control, scene),
        Act::ClickAt(None) => click_nameless(scene),
        Act::Type { text, submit, field } => type_text(text, *submit, *field, scene, sites),
        Act::Press(keys) => press(keys, scene, sites),
        Act::Menu(path) => menu(path),
        _ => Allow,
    }
}

/// The file's name first: a long folder must not push it out of the question.
fn read_question(path: &str) -> String {
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    format!("read “{}” in {} and send its text to the AI", middle(name, 60), middle(folder, 40))
}

/// Judged as `ax::press_menu` will look for it. The Apple menu shuts down, locks and logs out.
fn menu(path: &str) -> Verdict {
    let parts = ax::menu_path(path);
    let path = parts.join(" > ");
    if risky(&path) || parts.first().is_some_and(|p| ax::same_title(p, "Apple")) {
        return Ask(format!("choose the menu {}", short(&path, 80)));
    }
    Allow
}

/// Why nothing may be clicked, typed or scrolled in what is in front.
fn off_limits(scene: &Scene) -> Option<String> {
    let id = scene.app_id.as_str();
    if scene.blind && id.is_empty() {
        return Some("The desktop does not say which app this is, so Caprec does not act in it. Ask the user to do it.".into());
    }
    if apps::owner_app(id) {
        return Some("This is where the owner answers Caprec's questions, so Caprec never acts in it. Open another app.".into());
    }
    if runs_code(id) {
        return Some("The app in front is a terminal or runs code. Caprec does not click, type or press keys in it. Open another app, or ask the user to do it.".into());
    }
    if private_app(id, &scene.app_name) {
        return Some(format!("{} holds passwords, so Caprec never acts in it. Ask the user to do it.", scene.app_name));
    }
    if private_settings(id, &scene.window) {
        return Some("This settings page guards the computer itself, so Caprec never acts in it. Ask the user to do it.".into());
    }
    let Some(page) = &scene.page else {
        // Only the title tells a page of Anaella apart there.
        if scene.blind && scene.browser && apps::says(&scene.window, &["anaella"]) {
            return Some("This page is Anaella, where the owner answers Anaella's questions, so Caprec never acts in it. Open another page with open_url.".into());
        }
        return (scene.browser && !scene.blind).then(|| "The browser does not say which page is open, so Caprec does not act in it. Use open_url to open the page you need.".into());
    };
    if owner_page(page) {
        return Some("This page is Anaella, where the owner answers Anaella's questions, so Caprec never acts in it. Open another page with open_url.".into());
    }
    (scene.browser && apps::browser_inside(page)).then(|| "This is one of the browser's own pages (settings, passwords, extensions), so Caprec does not act in it. Use open_url to open another page.".into())
}

/// For the check just before each click and typed chunk, which only knows the app.
pub fn no_input_app(id: &str, name: &str) -> Option<String> {
    let scene = Scene { app_id: id.into(), app_name: name.into(), window: "?".into(), blind: cfg!(target_os = "linux"), ..Scene::default() };
    off_limits(&scene)
}

/// What a control says it does: its label, or its text when it is plain text without one.
pub fn control_text(control: &Control) -> &str {
    if control.label.is_empty() && control.role == "AXStaticText" { &control.value } else { &control.label }
}

/// Buttons, checkboxes, menu items and links have a reliable press action.
pub fn presses(role: &str) -> bool {
    matches!(role, "AXButton" | "AXCheckBox" | "AXRadioButton" | "AXMenuItem" | "AXMenuButton" | "AXPopUpButton" | "AXLink" | "AXTab" | "AXTabButton" | "AXDisclosureTriangle")
}

pub fn field(role: &str) -> bool {
    matches!(role, "AXTextField" | "AXTextArea" | "AXSearchField" | "AXComboBox")
}

fn click(control: &Control, scene: &Scene) -> Verdict {
    let text = control_text(control);
    if field(&control.role) {
        return Allow; // a field may be called "Send a message"
    }
    if text.is_empty() {
        return click_nameless(scene);
    }
    // In a chat or mail list a long row is a message, not a button: opening it does nothing by itself.
    let row = talks(scene) && matches!(control.role.as_str(), "AXRow" | "AXCell" | "AXStaticText") && words(text).count() > 4;
    let public = pays(scene) || (scene.browser && scene.page.as_ref().is_some_and(|p| !apps::message_page(p) && !apps::document_page(p)));
    if row || !(risky(text) || public && publishes(text)) {
        return Allow;
    }
    let draft = scene.focused.as_ref().filter(|f| talks(scene) && field(&f.role)).map(|f| quoted(&f.value)).unwrap_or_default();
    Ask(format!("click “{}” in {}{draft}", short(text, 80).replace('"', "'"), place(scene)))
}

fn click_nameless(scene: &Scene) -> Verdict {
    if talks(scene) || pays(scene) || (scene.browser && scene.page_area.is_none()) {
        return Ask(format!("click something without a name in {}", place(scene)));
    }
    Allow
}

/// Nothing tells which button has the keyboard, and what is in front has buttons that send or pay.
fn unseen_buttons(scene: &Scene) -> bool {
    scene.blind && (scene.browser || talks(scene) || pays(scene))
}

fn type_text(text: &str, submit: bool, aimed: Option<&Control>, scene: &Scene, sites: &HashSet<String>) -> Verdict {
    // Some apps take these characters for keys (U+0003 is the keypad's Enter).
    if text.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')) {
        return Refuse("The text has control characters in it: send plain text, and keys with press.".into());
    }
    // Tab can reach a button, which a space or Enter then presses unseen.
    let form = talks(scene) || pays(scene) || (scene.browser && !scene.page.as_ref().is_some_and(apps::document_page));
    if form && text.split_once('\t').is_some_and(|(_, rest)| rest.contains(char::is_whitespace)) {
        return Refuse("Fill one field at a time: type its text, then press tab.".into());
    }
    if unseen_buttons(scene) && !text.is_empty() && (text.contains('\t') || text.trim().is_empty()) {
        return Ask(format!("press tab or space in {}", place(scene)));
    }
    // On a button, the space in the text would press it.
    if unseen_buttons(scene) && scene.tabbed && text.contains(char::is_whitespace) {
        return Ask(format!("type in {}{}", place(scene), quoted(text)));
    }
    // Typing with a control clicks it first.
    if let Some(control) = aimed.filter(|c| !field(&c.role)) {
        let clicked = click(control, scene);
        if clicked != Allow {
            return clicked;
        }
    }
    let target = aimed.or(scene.focused.as_ref());
    // A space typed on a focused button presses it.
    if aimed.is_none() && let Some(button) = target.filter(|c| presses(&c.role)) {
        let clicked = click(button, scene);
        if clicked != Allow {
            return clicked;
        }
    }
    if address_bar(target, scene) {
        let already = target.map(|c| c.value.as_str()).unwrap_or_default();
        for typed in [text.to_string(), format!("{already}{text}")] {
            let verdict = address(&typed, scene, sites);
            if verdict != Allow {
                return verdict;
            }
        }
        if target.is_some() {
            return Allow;
        }
    }
    if (submit || text.contains(['\n', '\r', '\u{2028}', '\u{2029}'])) && sends(target, scene) {
        let before = target.filter(|c| field(&c.role)).map(|c| c.value.as_str()).unwrap_or_default();
        return Ask(format!("send in {}{}", place(scene), quoted(&format!("{before}{text}"))));
    }
    Allow
}

fn press(keys: &str, scene: &Scene, sites: &HashSet<String>) -> Verdict {
    // Parsed by the code that presses it, so the rule and the hands can't read it differently.
    let (flags, key) = match control::chord_parts(keys) {
        Ok(parts) => parts,
        Err(why) => return Refuse(why),
    };
    let has = |flag: u64| flags & flag != 0;
    let (primary, shift) = (has(control::FLAG_COMMAND | control::FLAG_CONTROL), has(control::FLAG_SHIFT));
    // Control with one of these letters types the character Enter does.
    let enter_code = cfg!(target_os = "macos") && flags == control::FLAG_CONTROL && matches!(key.as_str(), "m" | "j" | "c");
    let (enter, space) = (matches!(key.as_str(), "enter" | "return") || enter_code, key == "space");
    if matches!(key.as_str(), "delete" | "del" | "backspace") {
        return Ask(format!("press {} in {}", short(keys.trim(), 60), place(scene)));
    }
    if cfg!(target_os = "macos") && key == "q" && has(control::FLAG_COMMAND) && has(control::FLAG_CONTROL | control::FLAG_SHIFT) {
        return Ask("lock this computer or log out".into());
    }
    if cfg!(target_os = "linux") && key == "q" && primary && shift {
        return Ask("close every window of the app".into());
    }
    if primary && space {
        return Refuse("Do not use the system search: open apps with open, pages with open_url and files with open_file.".into());
    }
    let draft = || quoted(scene.focused.as_ref().map(|c| c.value.as_str()).unwrap_or_default());
    // Apple Mail and others send with primary+shift+d.
    if primary && shift && key == "d" && talks(scene) {
        return Ask(format!("send in {}{}", place(scene), draft()));
    }
    // Alt with a letter presses the button or menu a page or an app gave it; Alt with an arrow goes back.
    let alt = has(control::FLAG_ALT) && !matches!(key.as_str(), "left" | "right");
    if unseen_buttons(scene) && (!primary && (space || key == "tab") || enter && shift || alt || key == "f10") {
        return Ask(format!("press {} in {}", short(keys.trim(), 60), place(scene)));
    }
    if !enter && !space {
        return Allow;
    }
    let target = scene.focused.as_ref();
    if let Some(button) = target.filter(|c| presses(&c.role)) {
        let clicked = click(button, scene);
        if clicked != Allow {
            return clicked;
        }
    }
    if !enter {
        return Allow;
    }
    if primary {
        return if talks(scene) || pays(scene) || scene.browser { Ask(format!("send in {}{}", place(scene), draft())) } else { Allow };
    }
    if address_bar(target, scene) {
        let verdict = address(target.map(|c| c.value.as_str()).unwrap_or_default(), scene, sites);
        if target.is_some() || verdict != Allow {
            return verdict;
        }
    }
    // Shift+Enter is a new line everywhere this list knows.
    if (!shift || pays(scene)) && sends(target, scene) {
        return Ask(format!("send in {}{}", place(scene), draft()));
    }
    Allow
}

/// Enter would send what is written in `target`.
fn sends(target: Option<&Control>, scene: &Scene) -> bool {
    if target.is_some_and(searches) {
        return false;
    }
    // In a payment form Enter pays, whatever field has the keyboard.
    if talks(scene) || pays(scene) {
        return true;
    }
    if !scene.browser || scene.page.as_ref().is_some_and(apps::document_page) {
        return false;
    }
    // On a page: a message box is a text area. Not knowing what has the keyboard counts as one.
    target.is_none_or(|c| c.role == "AXTextArea" || !field(&c.role) && !presses(&c.role))
}

fn searches(control: &Control) -> bool {
    control.role == "AXSearchField" || {
        let label = control.label.to_lowercase();
        ["search", "recherche", "buscar", "suche", "搜索"].iter().any(|w| label.contains(w))
    }
}

pub fn talks(scene: &Scene) -> bool {
    apps::message_app(&scene.app_id, &scene.app_name) || (scene.browser && scene.page.as_ref().is_some_and(apps::message_page))
}

pub fn pays(scene: &Scene) -> bool {
    apps::payment_app(&scene.app_name) || (scene.browser && scene.page.as_ref().is_some_and(apps::payment_page))
}

/// The browser's own address field: a one-line field that is not inside the page. Not knowing which field has
/// the keyboard counts as the address field, so a site can't be typed around the question.
pub fn address_bar(target: Option<&Control>, scene: &Scene) -> bool {
    if !scene.browser {
        return false;
    }
    let Some(control) = target else { return true };
    if !field(&control.role) || control.role == "AXTextArea" {
        return false;
    }
    let (x, y) = control.center();
    scene.page_area.is_none_or(|a| !(x >= a.x && x < a.x + a.w && y >= a.y && y < a.y + a.h))
}

/// Where an action happens, for the question: the site in a browser, else the app.
fn place(scene: &Scene) -> String {
    let host = scene.page.as_ref().filter(|_| scene.browser).and_then(|p| p.host_str());
    host.map(String::from).unwrap_or_else(|| if scene.app_name.is_empty() { "this app".into() } else { scene.app_name.clone() })
}

fn quoted(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() { String::new() } else { format!(": \"{}\"", middle(&text.replace('"', "'"), 120)) }
}

pub fn short(text: &str, max: usize) -> String {
    let mut out: String = text.chars().take(max).collect();
    if text.chars().count() > max {
        out.push('…');
    }
    out
}

/// Cut in the middle, so both ends show.
pub fn middle(text: &str, max: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max { return text.into() }
    let head = max * 2 / 3;
    let part = |c: &[char]| c.iter().collect::<String>();
    format!("{}…{}", part(&chars[..head]), part(&chars[chars.len() - (max - head)..]))
}

#[cfg(test)]
#[path = "policy_tests.rs"]
mod tests;
