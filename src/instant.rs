//! Instant commands for Live and the Assistant: requests with one obvious meaning ("scroll down",
//! "new tab", "go back", "press enter", "type hello", "open Calculator", "go to bbc.co.uk") are
//! carried out at once, without a screenshot or a model call. Everything else goes to the model
//! as before. An instant command runs through the same tool calls the model uses, so the same
//! guards apply (no input into terminals or password fields, Confirm for Delete, sites only when
//! the user wrote them).
//!
//! The phrase grammar, the browser shortcut table and the site search templates are adapted from
//! Skyfall's instant layer (MIT, see THIRD_PARTY_NOTICES.md). Skyfall's keystrokes are macOS only;
//! here each one has its Linux browser equivalent, and a few French phrasings are added.

/// One instant action, in the terms of Live's own tools.
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// A shortcut in Live's notation (`primary+t`, `ctrl+tab`, `enter`).
    Press(String),
    /// Text to type, exactly as the user wrote it.
    Type(String),
    /// Scroll by `dy` (positive scrolls down).
    Scroll(i64),
    /// An app, by the name the user said (already checked to be installed).
    Open(String),
    /// An https link built from the user's own words.
    OpenUrl(String),
}

impl Act {
    /// The Live tool and its arguments.
    pub fn tool(&self) -> (&'static str, serde_json::Value) {
        use serde_json::json;
        match self {
            Act::Press(keys) => ("press", json!({ "keys": keys })),
            Act::Type(text) => ("type", json!({ "text": text })),
            Act::Scroll(dy) => ("scroll", json!({ "dy": dy })),
            Act::Open(app) => ("open", json!({ "app": app })),
            Act::OpenUrl(url) => ("open_url", json!({ "url": url })),
        }
    }

    /// A few words for the model's history.
    pub fn describe(&self) -> String {
        match self {
            Act::Press(keys) => format!("pressed {keys}"),
            Act::Type(text) => format!("typed “{}”", text.chars().take(80).collect::<String>()),
            Act::Scroll(dy) => format!("scrolled {}", if *dy < 0 { "up" } else { "down" }),
            Act::Open(app) => format!("opened {app}"),
            Act::OpenUrl(url) => format!("opened {url}"),
        }
    }
}

/// What can be done at once, and what is left for the model ("open Notes and write a list":
/// Notes opens at once, the model writes the list).
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub acts: Vec<Act>,
    pub rest: Option<String>,
}

/// The app in front: a macOS bundle id or a Linux window class.
pub struct Front<'a> {
    pub app: &'a str,
    pub mac: bool,
}

impl Front<'_> {
    fn browser(&self) -> bool { is_browser(self.app) }
}

/// One scroll step, in Live's scroll units (pixels on macOS; xdotool turns 100 into one click).
pub const SCROLL_STEP: i64 = 600;
const MAX_TYPED: usize = 5000;

/// Bundle ids (macOS) and window classes (X11) of the common browsers. A helper process
/// (`com.apple.Safari.SandboxBroker`) counts as its browser.
const BROWSERS: &[&str] = &[
    "com.apple.safari", "com.apple.safaritechnologypreview", "com.google.chrome", "org.mozilla.firefox",
    "com.microsoft.edgemac", "com.brave.browser", "company.thebrowser.browser", "com.vivaldi.vivaldi",
    "com.operasoftware.opera", "app.zen-browser.zen", "com.kagi.kagimacos", "org.chromium.chromium",
];
const LINUX_BROWSERS: &[&str] = &[
    "firefox", "google-chrome", "chromium", "brave-browser", "microsoft-edge", "vivaldi", "opera", "zen", "librewolf",
    "epiphany", "org.gnome.epiphany", "falkon", "floorp", "waterfox", "navigator",
];

pub fn is_browser(app: &str) -> bool {
    let app = app.trim().to_ascii_lowercase();
    if app.is_empty() { return false }
    crate::policy::known_browser(&app) || BROWSERS.iter().any(|b| app == *b || app.starts_with(&format!("{b}.")))
        || LINUX_BROWSERS.iter().any(|b| app == *b || app.starts_with(&format!("{b}-")))
}

/// "more", "again": repeat the last instant scroll.
pub fn is_again(request: &str) -> bool {
    matches!(single(&normalize(strip_polite(request)), request), Some(Cmd::Again))
}

/// A request in, the instant plan out; `None` sends the whole request to the model.
/// `installed` says whether an app name the user said can be opened as is.
pub fn plan(request: &str, front: &Front, installed: &dyn Fn(&str) -> bool) -> Option<Plan> {
    let original = strip_polite(request.trim());
    if original.is_empty() || original.ends_with('?') || original.chars().count() > 300 { return None }
    let lowered = normalize(original);
    if let Some(url) = open_url(&lowered) {
        return Some(Plan { acts: vec![Act::OpenUrl(url)], rest: None });
    }
    if let Some(cmd) = single(&lowered, original) {
        return resolve(cmd, front, installed, original);
    }
    // "scroll down and reload": every part must be a complete command, or none runs at once.
    for separator in [" then ", " and then ", " and ", ", ", ". ", " puis ", " et "] {
        if !lowered.contains(separator) { continue }
        let parts = split(original, separator);
        if parts.len() < 2 { continue }
        let mut acts = vec![];
        let all = parts.iter().all(|part| {
            let low = normalize(part);
            let found = open_url(&low).map(|u| vec![Act::OpenUrl(u)])
                .or_else(|| single(&low, part).and_then(|c| resolve(c, front, installed, part)).filter(|p| p.rest.is_none()).map(|p| p.acts));
            found.map(|a| acts.extend(a)).is_some()
        });
        if all { return Some(Plan { acts, rest: None }) }
    }
    None
}

/// "please scroll down", "can you open Safari please": the polite words carry no command.
fn strip_polite(text: &str) -> &str {
    let mut t = text.trim().trim_end_matches(['.', '!']).trim();
    for prefix in ["please ", "can you ", "could you ", "would you ", "hey caprec ", "caprec ", "s'il te plaît ", "s'il vous plaît ", "peux-tu ", "pourrais-tu "] {
        if t.len() > prefix.len() && t.is_char_boundary(prefix.len()) && t[..prefix.len()].eq_ignore_ascii_case(prefix) {
            t = t[prefix.len()..].trim_start();
        }
    }
    for suffix in [" please", " s'il te plaît", " s'il vous plaît", " for me"] {
        if t.len() > suffix.len() && t.is_char_boundary(t.len() - suffix.len()) && t[t.len() - suffix.len()..].eq_ignore_ascii_case(suffix) {
            t = t[..t.len() - suffix.len()].trim_end();
        }
    }
    t.trim_end_matches(['.', '!', ',']).trim()
}

fn normalize(text: &str) -> String {
    let mut t = text.trim().to_lowercase().replace('’', "'");
    while t.ends_with(['.', '!', ',']) { t.pop(); }
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Split the original text on a separator found case-insensitively.
fn split<'a>(original: &'a str, separator: &str) -> Vec<&'a str> {
    let lower = original.to_lowercase();
    // Lowercasing can change byte lengths outside ASCII; only split when it did not.
    if lower.len() != original.len() { return vec![original] }
    let mut parts = vec![];
    let mut start = 0;
    while let Some(i) = lower[start..].find(separator) {
        parts.push(original[start..start + i].trim());
        start += i + separator.len();
    }
    parts.push(original[start..].trim());
    parts.into_iter().filter(|p| !p.is_empty()).collect()
}

/// What the grammar recognized, before it is matched to the app in front.
#[derive(Debug, Clone, PartialEq)]
enum Cmd {
    Scroll(i64),
    Again,
    Browser(&'static str),
    Any(&'static str),
    Find(String),
    Press(String),
    Type(String),
    Open(Vec<String>),
}

fn single(lowered: &str, original: &str) -> Option<Cmd> {
    let l = lowered;
    if matches!(l, "more" | "again" | "keep going" | "one more" | "a bit more" | "a little more" | "encore") {
        return Some(Cmd::Again);
    }
    if let Some(dy) = scroll(l) { return Some(Cmd::Scroll(dy)) }
    let browser = match l {
        "zoom in" | "zoom in a bit" | "bigger" | "make it bigger" | "zoome" | "agrandis" => Some("zoom_in"),
        "zoom out" | "smaller" | "make it smaller" | "dézoome" | "rétrécis" => Some("zoom_out"),
        "actual size" | "zoom to actual size" | "zoom back to actual size" | "real size" | "100%" | "taille réelle" => Some("actual_size"),
        "next tab" | "go to next tab" | "go to the next tab" | "switch to next tab" | "switch to the next tab" | "onglet suivant" => Some("next_tab"),
        "previous tab" | "prev tab" | "go to previous tab" | "go to the previous tab" | "switch to previous tab"
        | "switch to the previous tab" | "onglet précédent" => Some("prev_tab"),
        "new tab" | "open a new tab" | "open new tab" | "open a tab" | "nouvel onglet" | "ouvre un nouvel onglet" | "ouvre un onglet" => Some("new_tab"),
        "close tab" | "close this tab" | "close the tab" | "ferme l'onglet" | "ferme cet onglet" | "fermer l'onglet" => Some("close_tab"),
        "back" | "go back" | "go back a page" | "back a page" | "previous page" | "retour" | "reviens en arrière" | "page précédente" => Some("back"),
        "forward" | "go forward" | "go forward a page" | "forward a page" | "next page" | "page suivante" => Some("forward"),
        "reload" | "refresh" | "reload this page" | "refresh this page" | "reload the page" | "refresh the page" | "reload page"
        | "refresh page" | "recharge" | "recharge la page" | "actualise" | "actualise la page" => Some("reload"),
        _ => None,
    };
    if let Some(name) = browser { return Some(Cmd::Browser(name)) }
    let any = match l {
        "undo" | "undo that" | "undo it" => Some("undo"),
        "redo" | "redo that" | "redo it" => Some("redo"),
        "copy" | "copy that" | "copy this" | "copy the selection" | "copie" | "copie ça" => Some("copy"),
        "paste" | "paste that" | "paste it" | "paste here" | "colle" | "colle ça" | "colle ici" => Some("paste"),
        "cut" | "cut that" | "cut this" | "cut the selection" | "coupe" | "coupe ça" => Some("cut"),
        "select all" | "select everything" | "sélectionne tout" | "tout sélectionner" => Some("select_all"),
        "save" | "save this" | "save it" | "save the file" | "enregistre" | "sauvegarde" => Some("save"),
        "print" | "print this" | "print it" | "print the page" | "imprime" => Some("print"),
        "find" | "find on this page" | "find on page" => Some("find"),
        _ => None,
    };
    if let Some(name) = any { return Some(Cmd::Any(name)) }
    if let Some(rest) = l.strip_prefix("find ") {
        let rest = rest.strip_suffix(" on this page").or_else(|| rest.strip_suffix(" on the page")).unwrap_or(rest).trim();
        // "find my chat with Sam" is a task, not a word to look for on the page.
        if !rest.is_empty() && rest.split_whitespace().count() <= 4 && !rest.starts_with("my ") && !rest.starts_with("the ") {
            let quoted = quoted(original).unwrap_or(rest);
            return Some(Cmd::Find(quoted.to_string()));
        }
    }
    for prefix in ["press ", "hit ", "push ", "appuie sur ", "tape sur "] {
        if let Some(rest) = l.strip_prefix(prefix)
            && let Some(keys) = keys(rest)
        {
            return Some(Cmd::Press(keys));
        }
    }
    for prefix in ["type in ", "type ", "write ", "tape ", "écris "] {
        if l.starts_with(prefix) {
            let rest = original.get(prefix.len()..).unwrap_or("").trim();
            let text = quoted(rest).unwrap_or(rest);
            // "type in the address bar" names a field; "write an email to Anna" is a task.
            let needs_quotes = prefix.starts_with('w') || prefix.starts_with('é');
            if text.is_empty() || field_mention(text) || (needs_quotes && quoted(rest).is_none()) {
                return None;
            }
            if text.chars().count() > MAX_TYPED { return None }
            return Some(Cmd::Type(text.to_string()));
        }
    }
    for prefix in ["open ", "launch ", "start ", "switch to ", "ouvre ", "lance "] {
        if let Some(rest) = l.strip_prefix(prefix) {
            let names: Vec<String> = rest.split(" and ").flat_map(|p| p.split(" et ")).flat_map(|p| p.split(','))
                .map(str::trim).filter(|p| !p.is_empty()).map(String::from).collect();
            if !names.is_empty() { return Some(Cmd::Open(names)) }
        }
    }
    None
}

fn quoted(text: &str) -> Option<&str> {
    for (open, close) in [('"', '"'), ('“', '”'), ('«', '»'), ('\'', '\'')] {
        let t = text.trim();
        if let Some(inner) = t.strip_prefix(open).and_then(|r| r.strip_suffix(close)) {
            let inner = inner.trim();
            if !inner.is_empty() { return Some(inner) }
        }
    }
    None
}

fn field_mention(text: &str) -> bool {
    let t = text.to_lowercase();
    ["the ", "this ", "that "].iter().any(|p| t.starts_with(p))
        && ["field", "box", "bar", "input", "search", "form"].iter().any(|w| t.split_whitespace().last() == Some(w))
}

/// "scroll", "scroll down a lot", "scroll up by 3", "keep scrolling", "défile vers le bas".
fn scroll(l: &str) -> Option<i64> {
    let rest = if let Some(r) = l.strip_prefix("keep scrolling") { r } else if let Some(r) = l.strip_prefix("scroll") { r } else {
        return match l {
            "descends" | "défile vers le bas" | "fais défiler vers le bas" | "défile" | "page down" => Some(SCROLL_STEP),
            "monte" | "remonte" | "défile vers le haut" | "fais défiler vers le haut" | "page up" => Some(-SCROLL_STEP),
            _ => None,
        };
    };
    if !(rest.is_empty() || rest.starts_with(' ')) { return None }
    let mut rest = rest.trim();
    let mut sign = 1;
    if let Some(r) = rest.strip_prefix("down") { rest = r.trim() } else if let Some(r) = rest.strip_prefix("up") { sign = -1; rest = r.trim() }
    let amount = match rest {
        "" | "more" | "again" | "a bit" | "a little" | "a little bit" | "slightly" => 1,
        "a lot" | "way down" | "way up" | "far" | "a lot more" => 5,
        _ => rest.strip_prefix("by ").and_then(|n| n.trim().parse::<i64>().ok()).filter(|n| (1..=5).contains(n))?,
    };
    Some(sign * amount * SCROLL_STEP)
}

/// "enter", "command shift n", "ctrl+f", "the escape key", "7": a shortcut Live can press.
fn keys(spoken: &str) -> Option<String> {
    let spoken = spoken.trim().strip_prefix("the ").unwrap_or(spoken.trim());
    let spoken = spoken.strip_suffix(" key").unwrap_or(spoken).trim();
    let tokens: Vec<&str> = spoken.split(['+', ' ', '-']).filter(|t| !t.is_empty() && *t != "and").collect();
    if tokens.is_empty() || tokens.len() > 4 { return None }
    let mut parts: Vec<&str> = vec![];
    for (i, token) in tokens.iter().enumerate() {
        let last = i + 1 == tokens.len();
        let modifier = match *token {
            "cmd" | "command" | "primary" => Some("primary"),
            "ctrl" | "control" => Some("ctrl"),
            "shift" => Some("shift"),
            "alt" | "option" | "opt" => Some("alt"),
            _ => None,
        };
        match (modifier, last) {
            (Some(m), false) => { if parts.contains(&m) { return None } parts.push(m) }
            (None, true) => parts.push(key_name(token)?),
            _ => return None,
        }
    }
    Some(parts.join("+"))
}

fn key_name(token: &str) -> Option<&'static str> {
    const NAMED: &[(&[&str], &str)] = &[
        (&["enter", "return", "entrée"], "enter"), (&["escape", "esc", "échap"], "escape"), (&["tab"], "tab"),
        (&["space", "spacebar", "espace"], "space"), (&["up"], "up"), (&["down"], "down"), (&["left"], "left"), (&["right"], "right"),
        (&["backspace"], "backspace"), (&["delete", "del"], "delete"), (&["home"], "home"), (&["end"], "end"),
        (&["pageup"], "pageup"), (&["pagedown"], "pagedown"),
    ];
    if let Some((_, name)) = NAMED.iter().find(|(spoken, _)| spoken.contains(&token)) { return Some(name) }
    const SINGLE: &str = "abcdefghijklmnopqrstuvwxyz0123456789";
    if token.len() == 1 && let Some(i) = SINGLE.find(token) { return SINGLE.get(i..=i) }
    const F: [&str; 12] = ["f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10", "f11", "f12"];
    F.iter().find(|f| **f == token).copied()
}

/// Browser shortcuts. macOS browsers share Safari's; Linux browsers share Chrome's and Firefox's.
fn browser_keys(name: &str, mac: bool) -> Option<&'static str> {
    Some(match (name, mac) {
        ("next_tab", _) => "ctrl+tab",
        ("prev_tab", _) => "ctrl+shift+tab",
        ("new_tab", _) => "primary+t",
        ("close_tab", _) => "primary+w",
        ("reload", _) => "primary+r",
        ("back", true) => "primary+[",
        ("back", false) => "alt+left",
        ("forward", true) => "primary+]",
        ("forward", false) => "alt+right",
        ("actual_size", _) => "primary+0",
        ("zoom_in", _) => "primary+=",
        ("zoom_out", _) => "primary+-",
        _ => return None,
    })
}

/// Shortcuts nearly every app has.
fn app_keys(name: &str) -> Option<&'static str> {
    Some(match name {
        "undo" => "primary+z",
        "redo" => "primary+shift+z",
        "copy" => "primary+c",
        "paste" => "primary+v",
        "cut" => "primary+x",
        "select_all" => "primary+a",
        "save" => "primary+s",
        "print" => "primary+p",
        "find" => "primary+f",
        _ => return None,
    })
}

fn resolve(cmd: Cmd, front: &Front, installed: &dyn Fn(&str) -> bool, original: &str) -> Option<Plan> {
    let one = |act: Act| Some(Plan { acts: vec![act], rest: None });
    match cmd {
        // Repeating needs the last instant action; the caller has it.
        Cmd::Again => None,
        Cmd::Scroll(dy) => one(Act::Scroll(dy)),
        // Outside a browser the same words mean something else (TextEdit's "back"), so the model decides.
        Cmd::Browser(name) => front.browser().then(|| browser_keys(name, front.mac)).flatten().and_then(|k| one(Act::Press(k.into()))),
        Cmd::Any(name) => one(Act::Press(app_keys(name)?.into())),
        Cmd::Find(text) => Some(Plan { acts: vec![Act::Press("primary+f".into()), Act::Type(text)], rest: None }),
        Cmd::Press(keys) => one(Act::Press(keys)),
        Cmd::Type(text) => one(Act::Type(text)),
        Cmd::Open(names) => {
            // Open what is installed, left to right; the first name that is not an app starts what
            // is left for the model ("open Calculator and add 2 and 2").
            let mut acts = vec![];
            for (i, name) in names.iter().enumerate() {
                let name = name.strip_prefix("the ").unwrap_or(name).trim().trim_end_matches(" app");
                if name.chars().count() <= 40 && installed(name) {
                    acts.push(Act::Open(name.to_string()));
                } else {
                    if acts.is_empty() { return None }
                    let rest = names[i..].join(" and ");
                    return Some(Plan { acts, rest: Some(remainder(original, &rest)) });
                }
            }
            Some(Plan { acts, rest: None })
        }
    }
}

/// The rest of the request in the user's own spelling, when it can be found.
fn remainder(original: &str, lowered_rest: &str) -> String {
    let lower = original.to_lowercase();
    match lower.rfind(lowered_rest) {
        Some(i) if lower.len() == original.len() => original[i..].to_string(),
        _ => lowered_rest.to_string(),
    }
}

/// "go to bbc.co.uk", "open github", "search youtube for cats": a link from the user's words.
fn open_url(l: &str) -> Option<String> {
    let l = l.replace(" dot ", ".");
    if let Some(url) = search(&l) { return Some(url) }
    let mut found = None;
    for verb in ["go to ", "open ", "visit ", "navigate to ", "browse to ", "take me to ", "pull up ", "va sur ", "ouvre "] {
        if let Some(r) = l.strip_prefix(verb) { found = Some((verb, r.trim())); break }
    }
    let (verb, mut rest) = found?;
    // "open Safari.app" is an app.
    if matches!(verb, "open " | "ouvre ") && rest.ends_with(".app") { return None }
    for p in ["the ", "my "] { rest = rest.strip_prefix(p).unwrap_or(rest) }
    for s in [" website", " site", " homepage", " page"] { rest = rest.strip_suffix(s).unwrap_or(rest) }
    const KNOWN: &[(&str, &str)] = &[
        ("github", "https://github.com"), ("youtube", "https://www.youtube.com"), ("wikipedia", "https://en.wikipedia.org"),
        ("hacker news", "https://news.ycombinator.com"), ("stack overflow", "https://stackoverflow.com"),
        ("stackoverflow", "https://stackoverflow.com"), ("arxiv", "https://arxiv.org"),
    ];
    if let Some((_, url)) = KNOWN.iter().find(|(name, _)| *name == rest) { return Some(url.to_string()) }
    if !rest.contains('.') { return None }
    https(rest)
}

/// A plain host or URL the user said, as https: no spaces, no credentials, a real-looking host.
fn https(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() || raw.len() > 300 || raw.chars().any(|c| c.is_whitespace() || c.is_control() || c == '"' || c == '\\') { return None }
    let with_scheme = if raw.starts_with("https://") || raw.starts_with("http://") { raw.to_string() } else { format!("https://{raw}") };
    let url = url::Url::parse(&with_scheme).ok()?;
    if url.scheme() != "https" && url.scheme() != "http" || !url.username().is_empty() || url.password().is_some() { return None }
    let host = url.host_str()?.to_ascii_lowercase();
    let labels: Vec<&str> = host.split('.').collect();
    let tld = labels.last()?;
    if labels.len() < 2 || tld.len() < 2 || !tld.chars().all(|c| c.is_ascii_alphabetic())
        || labels.iter().any(|l| l.is_empty() || l.len() > 63 || !l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
    { return None }
    Some(url.to_string())
}

fn search(l: &str) -> Option<String> {
    const SITES: &[(&[&str], &str)] = &[
        (&["youtube"], "https://www.youtube.com/results?search_query="),
        (&["github"], "https://github.com/search?q="),
        (&["wikipedia"], "https://en.wikipedia.org/w/index.php?search="),
        (&["google", "the web", "the internet", "online"], "https://www.google.com/search?q="),
        (&["stack overflow", "stackoverflow"], "https://stackoverflow.com/search?q="),
        (&["arxiv"], "https://arxiv.org/search/?searchtype=all&query="),
    ];
    let mut rest = None;
    for p in ["search for ", "search ", "look up ", "google ", "cherche "] {
        if let Some(r) = l.strip_prefix(p) { rest = Some((p, r)); break }
    }
    let (prefix, rest) = rest?;
    let encode = |q: &str| url::form_urlencoded::byte_serialize(q.trim().as_bytes()).collect::<String>();
    if prefix == "google " { return (!rest.trim().is_empty()).then(|| format!("https://www.google.com/search?q={}", encode(rest))) }
    for (names, template) in SITES {
        for name in *names {
            for marker in [format!(" on {name}"), format!(" in {name}"), format!(" sur {name}")] {
                if let Some(q) = rest.strip_suffix(marker.as_str()) {
                    let q = q.strip_prefix("for ").unwrap_or(q);
                    if !q.trim().is_empty() { return Some(format!("{template}{}", encode(q))) }
                }
            }
            if let Some(q) = rest.strip_prefix(&format!("{name} for ")) && !q.trim().is_empty() {
                return Some(format!("{template}{}", encode(q)));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAFARI: Front = Front { app: "com.apple.Safari", mac: true };
    const FIREFOX: Front = Front { app: "firefox", mac: false };
    const NOTES: Front = Front { app: "com.apple.Notes", mac: true };

    fn apps(name: &str) -> bool { ["calculator", "notes", "safari", "mail", "slack"].contains(&name) }
    fn acts(request: &str, front: &Front) -> Option<Vec<Act>> { plan(request, front, &apps).filter(|p| p.rest.is_none()).map(|p| p.acts) }
    fn press(k: &str) -> Option<Vec<Act>> { Some(vec![Act::Press(k.into())]) }

    #[test]
    fn scrolling() {
        assert_eq!(acts("scroll down", &NOTES), Some(vec![Act::Scroll(SCROLL_STEP)]));
        assert_eq!(acts("Scroll up a bit.", &NOTES), Some(vec![Act::Scroll(-SCROLL_STEP)]));
        assert_eq!(acts("please scroll down a lot", &NOTES), Some(vec![Act::Scroll(5 * SCROLL_STEP)]));
        assert_eq!(acts("scroll up by 3", &NOTES), Some(vec![Act::Scroll(-3 * SCROLL_STEP)]));
        assert_eq!(acts("défile vers le bas", &NOTES), Some(vec![Act::Scroll(SCROLL_STEP)]));
        assert_eq!(acts("scroll to the comments", &NOTES), None, "a target needs the model");
        assert_eq!(acts("scrolling is slow", &NOTES), None);
        assert_eq!(acts("scroll down by 50", &NOTES), None, "bounded");
    }

    #[test]
    fn browser_commands_only_in_browsers() {
        assert_eq!(acts("new tab", &SAFARI), press("primary+t"));
        assert_eq!(acts("go back", &SAFARI), press("primary+["));
        assert_eq!(acts("go back", &FIREFOX), press("alt+left"));
        assert_eq!(acts("Reload the page", &FIREFOX), press("primary+r"));
        assert_eq!(acts("next tab", &FIREFOX), press("ctrl+tab"));
        assert_eq!(acts("ferme l'onglet", &SAFARI), press("primary+w"));
        assert_eq!(acts("go back", &NOTES), None, "Notes has no back: the model decides");
        assert_eq!(acts("new tab", &Front { app: "", mac: false }), None, "unknown app");
        assert!(is_browser("com.apple.Safari.SandboxBroker") && is_browser("Google-chrome") && is_browser("firefox-esr"));
        assert!(!is_browser("com.apple.Notes") && !is_browser("firefoxish"));
    }

    #[test]
    fn app_shortcuts_and_keys() {
        assert_eq!(acts("undo that", &NOTES), press("primary+z"));
        assert_eq!(acts("select all", &FIREFOX), press("primary+a"));
        assert_eq!(acts("press enter", &NOTES), press("enter"));
        assert_eq!(acts("hit the escape key", &NOTES), press("escape"));
        assert_eq!(acts("press command shift n", &NOTES), press("primary+shift+n"));
        assert_eq!(acts("press ctrl+f", &NOTES), press("ctrl+f"));
        assert_eq!(acts("press 7", &NOTES), press("7"));
        assert_eq!(acts("press delete", &NOTES), press("delete"), "still confirmed by Live like any Delete");
        assert_eq!(acts("press the big red button", &NOTES), None);
        assert_eq!(acts("press shift shift", &NOTES), None);
    }

    #[test]
    fn typing_keeps_the_users_text() {
        assert_eq!(acts("type Hello World", &NOTES), Some(vec![Act::Type("Hello World".into())]));
        assert_eq!(acts("type \"see you at 3\"", &NOTES), Some(vec![Act::Type("see you at 3".into())]));
        assert_eq!(acts("write “Bonjour à tous”", &NOTES), Some(vec![Act::Type("Bonjour à tous".into())]));
        assert_eq!(acts("type in the search field", &NOTES), None, "a field, not text");
        assert_eq!(acts("write an email to anna@example.com about Friday", &NOTES), None, "a task for the model");
        assert_eq!(acts("type", &NOTES), None);
    }

    #[test]
    fn find_on_page() {
        assert_eq!(acts("find invoice", &SAFARI), Some(vec![Act::Press("primary+f".into()), Act::Type("invoice".into())]));
        assert_eq!(acts("find my chat with Sam", &SAFARI), None);
    }

    #[test]
    fn opening_apps_and_the_rest() {
        assert_eq!(acts("open calculator", &NOTES), Some(vec![Act::Open("calculator".into())]));
        assert_eq!(acts("Open Notes and Mail", &NOTES), Some(vec![Act::Open("notes".into()), Act::Open("mail".into())]));
        let p = plan("Open Calculator and add 2 and 2", &NOTES, &apps).unwrap();
        assert_eq!(p.acts, vec![Act::Open("calculator".into())]);
        assert_eq!(p.rest.as_deref(), Some("add 2 and 2"));
        assert_eq!(plan("open my chat with Sam", &NOTES, &apps), None, "not an app: the model finds it");
        assert_eq!(acts("ouvre slack", &NOTES), Some(vec![Act::Open("slack".into())]));
    }

    #[test]
    fn links_from_the_users_words() {
        assert_eq!(acts("go to bbc.co.uk", &NOTES), Some(vec![Act::OpenUrl("https://bbc.co.uk/".into())]));
        assert_eq!(acts("open github", &NOTES), Some(vec![Act::OpenUrl("https://github.com".into())]));
        assert_eq!(acts("visit example dot com", &NOTES), Some(vec![Act::OpenUrl("https://example.com/".into())]));
        assert_eq!(acts("search youtube for lo-fi beats", &NOTES), Some(vec![Act::OpenUrl("https://www.youtube.com/results?search_query=lo-fi+beats".into())]));
        assert_eq!(acts("search for rust tauri on github", &NOTES), Some(vec![Act::OpenUrl("https://github.com/search?q=rust+tauri".into())]));
        assert_eq!(acts("google best pho in london ontario", &NOTES), Some(vec![Act::OpenUrl("https://www.google.com/search?q=best+pho+in+london+ontario".into())]));
        assert_eq!(acts("go to user:pw@evil.com", &NOTES), None);
        assert_eq!(acts("go to the kitchen", &NOTES), None);
        assert_eq!(acts("search my mail for the invoice", &NOTES), None);
    }

    #[test]
    fn compound_requests_run_only_when_every_part_is_known() {
        assert_eq!(acts("scroll down and reload", &SAFARI), Some(vec![Act::Scroll(SCROLL_STEP), Act::Press("primary+r".into())]));
        assert_eq!(acts("new tab then go to github.com", &SAFARI), Some(vec![Act::Press("primary+t".into()), Act::OpenUrl("https://github.com/".into())]));
        assert_eq!(acts("scroll down and tell me what it says", &SAFARI), None);
    }

    #[test]
    fn questions_and_long_requests_go_to_the_model() {
        assert_eq!(acts("can you scroll down?", &NOTES), None);
        assert_eq!(acts("what is this error", &NOTES), None);
        assert_eq!(acts(&"scroll down ".repeat(40), &NOTES), None);
        assert_eq!(acts("", &NOTES), None);
        assert_eq!(acts("again", &NOTES), None, "the caller repeats");
        assert!(is_again("Again!") && is_again("a bit more") && !is_again("again open notes"));
        assert_eq!(acts("open Safari.app", &NOTES), None);
    }

    #[test]
    fn every_tool_call_is_one_live_validates() {
        for act in [Act::Press("primary+t".into()), Act::Type("hi".into()), Act::Scroll(600), Act::Open("notes".into()), Act::OpenUrl("https://a.com".into())] {
            let (name, args) = act.tool();
            assert!(["press", "type", "scroll", "open", "open_url"].contains(&name));
            assert!(args.is_object() && !act.describe().is_empty());
        }
        for k in ["primary+t", "ctrl+shift+tab", "alt+left", "primary+[", "primary+=", "primary+-", "enter", "primary+shift+n"] {
            assert!(crate::control::chord_parts(k).is_ok(), "{k}");
        }
    }
}
