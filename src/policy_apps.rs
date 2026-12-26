//! Which apps and pages the rules in `policy.rs` treat specially. App IDs marked * were read from the
//! installed app (2026-12-22); the others come from their makers' documentation or are matched by name
//! too, so a wrong or changed ID still falls under its rule.

use url::Url;

fn host_is(url: &Url, domains: &[&str]) -> bool {
    let Some(host) = url.host_str() else { return false };
    let host = host.trim_end_matches('.');
    domains.iter().any(|d| host.eq_ignore_ascii_case(d) || host.to_ascii_lowercase().ends_with(&format!(".{d}")))
}

fn named(name: &str, names: &[&str]) -> bool {
    let name = name.trim().to_lowercase();
    names.iter().any(|n| name == *n)
}

/// Whether one of `words` stands on its own in what a Linux desktop says of an app ("org.gnome.Ptyxis;GNOME;
/// TerminalEmulator"), or in a title.
pub fn says(about: &str, words: &[&str]) -> bool {
    about.split(|c: char| !c.is_alphanumeric()).any(|part| words.contains(&part.to_lowercase().as_str()))
}

/// The same for a part of a word: "lxterminal", "systemsettings".
fn linux_has(about: &str, part: &str) -> bool { cfg!(target_os = "linux") && about.to_lowercase().contains(part) }

fn linux_says(about: &str, words: &[&str]) -> bool { cfg!(target_os = "linux") && says(about, words) }

/// Where the owner answers Caprec or Anaella: their own apps, notifications, macOS permission and password
/// prompts, and a mirrored iPhone (Anaella's mobile app can be on it).
pub fn owner_app(id: &str) -> bool {
    matches!(id, "ai.daho.caprec" | "com.anaella.desktop" | "com.apple.ScreenContinuity"
        | "com.apple.notificationcenterui" | "com.apple.UserNotificationCenter" | "com.apple.SecurityAgent"
        | "com.apple.coreservices.uiagent" | "com.apple.LocalAuthentication.UIAgent"
        // GNOME: its own bar and notifications, and the windows that give permissions and passwords.
        | "gnome-shell")
        || linux_says(id, &["caprec", "anaella", "portal", "polkit", "prompter", "pinentry", "prompting"])
}

pub fn owner_page(url: &Url) -> bool {
    host_is(url, &["anaella.com"])
}

/// Browsers and the web apps they save to the Dock, for the ones macOS doesn't list as browsers.
pub fn known_browser(id: &str) -> bool {
    const IDS: &[&str] = &["com.apple.Safari", "com.google.Chrome", "org.chromium.Chromium", "com.microsoft.edgemac", "com.brave.Browser",
        "com.vivaldi.Vivaldi", "com.operasoftware.Opera", "org.mozilla.firefox", "company.thebrowser.Browser", "company.thebrowser.dia",
        "com.citrolabs.ego.lite"];
    linux_says(id, &["webbrowser", "firefox", "chrome", "chromium", "brave", "edge", "vivaldi", "opera", "epiphany", "librewolf", "zen", "falkon", "waterfox", "floorp"])
        || IDS.iter().any(|b| id.strip_prefix(b).is_some_and(|rest| rest.is_empty() || rest.starts_with('.')))
}

/// Terminals, code editors and other apps that run what is typed: a command typed there runs for real.
pub fn runs_code(id: &str) -> bool {
    matches!(id, "com.apple.Terminal" | "com.googlecode.iterm2" | "dev.warp.Warp-Stable" | "net.kovidgoyal.kitty"
        | "com.mitchellh.ghostty" | "org.alacritty" | "com.github.wez.wezterm" | "co.zeit.hyper"
        | "com.apple.ScriptEditor2" | "com.apple.Automator" | "com.apple.shortcuts" | "com.microsoft.VSCode"
        | "com.microsoft.VSCodeInsiders" | "com.vscodium" | "com.todesktop.230313mzl4w4u92" | "com.exafunction.windsurf"
        | "dev.zed.Zed" | "com.panic.Prompt3" | "com.apple.dt.Xcode" | "com.sublimetext.4"
        | "com.stablyai.orca" | "com.openai.codex" | "dev.kdrag0n.MacVirt" | "com.trycua.spaces.macos" | "dev.herdr.app") // these five *
        || id.starts_with("com.jetbrains.")
        || linux_says(id, &["terminalemulator", "ide", "terminal", "term", "konsole", "console", "kgx", "ptyxis", "xterm", "uxterm", "rxvt", "urxvt", "st", "alacritty", "kitty",
            "tilix", "wezterm", "ghostty", "foot", "footclient", "terminator", "guake", "yakuake", "tilda", "terminology", "warp", "hyper", "rio", "blackbox",
            "code", "vscode", "vscodium", "codium", "cursor", "windsurf", "zed", "zeditor", "jetbrains", "sublime", "emacs", "vim", "gvim", "nvim", "neovide",
            "builder", "codex", "antigravity", "virt", "boxes"])
        || linux_has(id, "terminal")
        || id.split(';').any(|part| part.to_lowercase().starts_with("orca-ide")) // "orca" alone is GNOME's screen reader
}

/// Password managers: no input, and left out of screenshots.
pub fn private_app(id: &str, name: &str) -> bool {
    matches!(id, "com.apple.Passwords" | "com.apple.keychainaccess" | "com.bitwarden.desktop" // all *
        | "com.1password.1password" | "com.agilebits.onepassword7" | "com.dashlane.Dashlane" | "com.dashlane.dashlanephonefinal"
        | "com.lastpass.LastPass" | "com.lastpass.lastpassmacdesktop" | "org.keepassxc.keepassxc" | "me.proton.pass.electron")
        || named(name, &["1password", "1password 7", "bitwarden", "dashlane", "lastpass", "keychain access", "passwords", "keepassxc", "proton pass", "nordpass", "enpass", "passwords and keys", "secrets"])
        || linux_says(id, &["seahorse", "keepassxc", "keepass", "keepass2", "bitwarden", "1password", "enpass", "nordpass", "dashlane", "lastpass", "kwalletmanager5", "buttercup", "secrets", "pass"])
}

pub const SYSTEM_SETTINGS: &str = "com.apple.systempreferences"; // *

/// The parts of System Settings that may guard the computer: every page but a few harmless ones, since
/// Apple renames them (macOS 27 calls Accessibility access "System & App Protection Override").
/// The window title is the page's name. Note: English and French titles only; elsewhere all are refused.
pub fn private_settings(id: &str, window: &str) -> bool {
    // Linux settings windows don't name the open page: none is touched.
    if linux_says(id, &["settings", "security", "packagemanager", "tweaks", "dconf", "extensions", "firewall", "gufw"]) || linux_has(id, "settings") || linux_has(id, "control-center") { return true }
    id == SYSTEM_SETTINGS && !named(window, &["appearance", "displays", "sound", "wallpaper", "desktop & dock", "menu bar", "battery", "energy",
        "apparence", "moniteurs", "son", "fond d’écran", "bureau et dock", "barre des menus", "batterie", "énergie"])
}

/// Apps where Enter sends what is written.
pub fn message_app(id: &str, name: &str) -> bool {
    matches!(id, "net.whatsapp.WhatsApp" | "com.tinyspeck.slackmacgap" | "com.apple.MobileSMS" | "com.apple.mail" | "com.tdesktop.Telegram" // all *
        | "ru.keepcoder.Telegram" | "com.microsoft.teams" | "com.microsoft.teams2" | "com.hnc.Discord" | "com.microsoft.Outlook"
        | "org.whispersystems.signal-desktop" | "com.facebook.archon" | "com.readdle.SparkDesktop" | "com.mimestream.Mimestream"
        | "org.mozilla.thunderbird" | "com.tencent.xinWeChat" | "com.viber.osx" | "us.zoom.xos")
        || named(name, &["whatsapp", "slack", "messages", "mail", "telegram", "microsoft teams", "microsoft teams (work or school)", "teams", "discord",
            "outlook", "microsoft outlook", "signal", "messenger", "spark", "spark desktop", "mimestream", "superhuman", "thunderbird", "wechat", "line", "viber", "beeper", "skype", "upwork", "zoom.us", "zoom workplace"])
        || linux_says(id, &["instantmessaging", "email", "chat", "ircclient", "slack", "discord", "vesktop", "signal", "telegram", "telegramdesktop", "whatsapp", "whatsie", "zapzap",
            "teams", "zoom", "thunderbird", "betterbird", "evolution", "geary", "kmail", "mailspring", "element", "fractal", "viber", "skype", "beeper"])
}

pub fn message_page(url: &Url) -> bool {
    const PARTS: &[(&str, &str)] = &[("linkedin.com", "/messaging"), ("x.com", "/messages"), ("instagram.com", "/direct"), ("facebook.com", "/messages")];
    PARTS.iter().any(|(site, path)| host_is(url, &[site]) && url.path().starts_with(path)) || host_is(url, &["web.whatsapp.com", "mail.google.com", "chat.google.com", "messages.google.com", "voice.google.com", "outlook.live.com", "outlook.office.com",
        "outlook.office365.com", "outlook.cloud.microsoft", "teams.microsoft.com", "teams.live.com", "app.slack.com", "web.telegram.org", "discord.com", "messenger.com",
        "mail.yahoo.com", "mail.proton.me", "app.superhuman.com", "mail.zoho.com", "mail.hostinger.com"])
}

pub fn payment_app(name: &str) -> bool {
    let name = name.to_lowercase();
    named(&name, &["wallet", "paypal", "wise", "revolut", "stripe", "cash app", "venmo"]) || name.split_whitespace().any(|w| matches!(w, "bank" | "banque" | "banking"))
}

pub fn payment_page(url: &Url) -> bool {
    host_is(url, &["paypal.com", "stripe.com", "wise.com", "revolut.com", "pay.google.com", "venmo.com", "cash.app", "square.com", "squareup.com"])
}

/// Pages where Enter is a new line in a document or a cell, never a send.
pub fn document_page(url: &Url) -> bool {
    host_is(url, &["docs.google.com"])
}

/// A browser's own pages, except a new tab: settings, saved passwords, extensions, developer tools.
pub fn browser_inside(url: &Url) -> bool {
    match url.scheme() {
        "http" | "https" | "file" | "about" => false,
        "favorites" => false, // Safari's start page
        _ => !matches!(url.host_str(), Some("newtab" | "new-tab-page" | "startpage" | "startpageshared")),
    }
}
