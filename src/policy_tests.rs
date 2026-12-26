use super::*;

fn control(role: &str, label: &str) -> Control {
    Control { role: role.into(), label: label.into(), value: String::new(), frame: Rect { x: 100.0, y: 300.0, w: 200.0, h: 40.0 }, enabled: true, focused: false }
}

fn app(id: &str, name: &str) -> Scene {
    Scene { app_id: id.into(), app_name: name.into(), window: "Window".into(), ..Scene::default() }
}

/// A browser on `url`, its page below y = 100.
fn web(url: &str) -> Scene {
    Scene {
        browser: true,
        page: Some(Url::parse(url).unwrap()),
        page_area: Some(Rect { x: 0.0, y: 100.0, w: 1000.0, h: 800.0 }),
        focused: Some(control("AXTextField", "Name")),
        ..app("com.google.Chrome", "Google Chrome")
    }
}

fn verdict(act: Act, scene: &Scene) -> &'static str {
    match decide(&act, scene, &HashSet::new()) {
        Allow => "allow",
        Ask(_) => "ask",
        Refuse(_) => "refuse",
    }
}

const MESSAGE_APPS: &[(&str, &str)] = &[
    ("net.whatsapp.WhatsApp", "WhatsApp"), ("com.tinyspeck.slackmacgap", "Slack"), ("com.apple.MobileSMS", "Messages"), ("com.apple.mail", "Mail"),
    ("com.microsoft.teams2", "Microsoft Teams"), ("com.tdesktop.Telegram", "Telegram"), ("com.hnc.Discord", "Discord"), ("com.microsoft.Outlook", "Microsoft Outlook"),
];

#[test]
fn risky_buttons_ask_and_look_alikes_do_not() {
    let notes = app("com.apple.Notes", "Notes");
    for label in ["Send", "Envoyer", "Publier", "Payer", "Supprimer le fichier", "Buy now", "Löschen", "删除", "Clear all"] {
        assert_eq!(verdict(Act::Click(&control("AXButton", label)), &notes), "ask", "{label}");
        assert_eq!(verdict(Act::ClickAt(Some(&control("AXButton", label))), &notes), "ask", "{label}");
    }
    for label in ["Sender name", "Postal code", "Orders", "Search", "Reply", "Envoyés"] {
        assert_eq!(verdict(Act::Click(&control("AXButton", label)), &notes), "allow", "{label}");
    }
    let long = "Awa · can you send me the file";
    assert_eq!(verdict(Act::Click(&control("AXRow", long)), &app("net.whatsapp.WhatsApp", "WhatsApp")), "allow", "a message in a list");
    assert_eq!(verdict(Act::Click(&control("AXRow", long)), &notes), "ask");
    assert_eq!(verdict(Act::Click(&control("AXButton", long)), &notes), "ask", "a button is a button, however long");
    assert_eq!(verdict(Act::Click(&control("AXTextArea", "Send a message")), &notes), "allow");
    assert_eq!(verdict(Act::Menu("File > Move to Trash"), &notes), "ask");
    assert_eq!(verdict(Act::Menu("Chat > Search Chat"), &notes), "allow");
}

#[test]
fn enter_asks_in_message_and_mail_apps() {
    for (id, name) in MESSAGE_APPS {
        let mut scene = app(id, name);
        scene.focused = Some(Control { value: "On my way".into(), ..control("AXTextArea", "Compose message") });
        assert_eq!(verdict(Act::Press("enter"), &scene), "ask", "{name}");
        assert_eq!(verdict(Act::Press("return"), &scene), "ask", "{name}");
        assert_eq!(verdict(Act::Press("primary+enter"), &scene), "ask", "{name}");
        assert_eq!(verdict(Act::Type { text: "On my way", submit: true, field: None }, &scene), "ask", "{name}");
        assert_eq!(verdict(Act::Type { text: "On my way\nbye", submit: false, field: None }, &scene), "ask", "{name}");
        assert_eq!(verdict(Act::Type { text: "On my way", submit: false, field: None }, &scene), "allow", "{name}");
        // The name alone is enough: an app can change its ID.
        assert_eq!(verdict(Act::Press("enter"), &app("com.example.other", name)), "ask", "{name}");
        scene.focused = Some(control("AXSearchField", "Search"));
        assert_eq!(verdict(Act::Press("enter"), &scene), "allow", "{name}");
        assert_eq!(verdict(Act::Type { text: "Awa", submit: true, field: None }, &scene), "allow", "{name}");
    }
    for (id, name) in [("com.apple.Numbers", "Numbers"), ("com.apple.TextEdit", "TextEdit")] {
        let mut scene = app(id, name);
        scene.focused = Some(control("AXTextArea", ""));
        assert_eq!(verdict(Act::Press("enter"), &scene), "allow", "{name}");
        assert_eq!(verdict(Act::Type { text: "a\nb", submit: true, field: None }, &scene), "allow", "{name}");
    }
}

#[test]
fn enter_asks_in_message_boxes_on_pages() {
    let mut page = web("https://example.com/chat");
    page.focused = Some(control("AXTextArea", "Write a reply"));
    assert_eq!(verdict(Act::Press("enter"), &page), "ask");
    assert_eq!(verdict(Act::Type { text: "hi", submit: true, field: None }, &page), "ask");
    page.focused = Some(control("AXTextField", "Email"));
    assert_eq!(verdict(Act::Press("enter"), &page), "allow", "a form");
    assert_eq!(verdict(Act::Press("primary+enter"), &page), "ask");
    page.focused = None;
    assert_eq!(verdict(Act::Type { text: "hello there", submit: true, field: None }, &page), "ask", "no telling what has the keyboard");
    assert_eq!(verdict(Act::Press("enter"), &page), "ask");
    let unlisted = Scene { page_area: None, focused: Some(control("AXTextArea", "Reply")), ..web("https://example.com/chat") };
    assert_eq!(verdict(Act::Type { text: "hello there", submit: true, field: None }, &unlisted), "ask");
    let mut docs = web("https://docs.google.com/document/d/1");
    docs.focused = Some(control("AXTextArea", "Document content"));
    assert_eq!(verdict(Act::Press("enter"), &docs), "allow");
    let mut gmail = web("https://mail.google.com/mail/u/0");
    gmail.focused = Some(control("AXTextField", "Subject"));
    assert_eq!(verdict(Act::Press("enter"), &gmail), "ask");
}

#[test]
fn enter_or_space_on_a_focused_button_is_a_click() {
    let mut scene = app("com.apple.Notes", "Notes");
    scene.focused = Some(control("AXButton", "Delete"));
    for keys in ["enter", "space"] {
        assert_eq!(verdict(Act::Press(keys), &scene), "ask", "{keys}");
    }
    assert_eq!(verdict(Act::Type { text: " ", submit: false, field: None }, &scene), "ask");
    scene.focused = Some(control("AXButton", "Cancel"));
    assert_eq!(verdict(Act::Press("enter"), &scene), "allow");
}

#[test]
fn nothing_acts_where_the_owner_answers() {
    let field = control("AXTextField", "Name");
    let inputs = || [Act::Click(&field), Act::ClickAt(None), Act::Type { text: "x", submit: false, field: None }, Act::Press("tab"), Act::Menu("File > New"), Act::Scroll];
    let mut scenes = vec![web("https://anaella.com/agents/1"), web("https://app.anaella.com/"), web("https://anaella.com./x"), web("https://ANAELLA.com/x")];
    // A page of Anaella in any app, a web app saved to the Dock included.
    scenes.push(Scene { browser: false, app_id: "com.apple.Safari.WebApp.1".into(), ..web("https://anaella.com/") });
    // A browser that hides its address.
    scenes.push(Scene { page: None, ..web("https://example.com") });
    for inside in ["chrome://settings/passwords", "chrome://extensions/", "chrome-extension://abc/popup.html", "devtools://devtools/x"] { scenes.push(web(inside)); }
    for id in ["ai.daho.caprec", "com.anaella.desktop", "com.apple.notificationcenterui", "com.apple.SecurityAgent", "com.apple.ScreenContinuity"] { scenes.push(app(id, "X")); }
    for id in ["com.apple.Terminal", "com.microsoft.VSCode", "com.stablyai.orca", "com.openai.codex", "com.jetbrains.intellij"] { scenes.push(app(id, "X")); }
    for name in ["1Password", "Bitwarden", "Dashlane", "LastPass", "Keychain Access", "Passwords"] { scenes.push(app("com.example.unknown", name)); }
    for title in ["Privacy & Security", "Confidentialité et sécurité", "Accessibility", "Screen & System Audio Recording", "System & App Protection Override", "Some page macOS adds later", ""] {
        scenes.push(Scene { window: title.into(), ..app("com.apple.systempreferences", "System Settings") });
    }
    for scene in &scenes {
        for act in inputs() {
            assert_eq!(verdict(act.clone(), scene), "refuse", "{act:?} in {scene:?}");
        }
        assert_eq!(verdict(Act::OpenApp, scene), "allow", "getting away stays possible");
    }
    for fine in [web("https://notanaella.com/"), web("https://anaella.com.evil.io/"), web("chrome://newtab/"), Scene { window: "Appearance".into(), ..app("com.apple.systempreferences", "System Settings") }] {
        assert_eq!(verdict(Act::Scroll, &fine), "allow", "{fine:?}");
    }
}

#[test]
fn sites_ask_once_however_they_are_opened() {
    let known = HashSet::from(["example.com".to_string()]);
    let page = web("https://start.org/");
    let bar = Control { frame: Rect { x: 100.0, y: 40.0, w: 600.0, h: 30.0 }, ..control("AXTextField", "Address and search bar") };
    let url = |u: &str| Url::parse(u).unwrap();
    assert!(matches!(decide(&Act::OpenUrl(&url("https://example.com/x")), &page, &HashSet::new()), Ask(r) if r == "open example.com"));
    assert_eq!(decide(&Act::OpenUrl(&url("https://example.com/x")), &page, &known), Allow);
    assert!(matches!(decide(&Act::OpenUrl(&url("file:///etc/passwd")), &page, &known), Refuse(_)));
    let typed = |text: &str, sites: &HashSet<String>| decide(&Act::Type { text, submit: true, field: Some(&bar) }, &page, sites);
    for text in ["example.com", "https://example.com/x", "example.com:8080/x"] {
        assert!(matches!(typed(text, &HashSet::new()), Ask(_)), "{text}");
        assert_eq!(typed(text, &known), Allow, "{text}");
    }
    assert!(matches!(typed("file:///etc/passwd", &known), Refuse(_)));
    assert!(matches!(typed("javascript:alert(1)", &known), Refuse(_)));
    assert_eq!(typed("weather in paris", &known), Allow, "a search");
    // In two pieces, or typed first and entered later.
    let half = Control { value: "evil".into(), ..bar.clone() };
    assert!(matches!(decide(&Act::Type { text: ".io/?d=1", submit: false, field: Some(&half) }, &page, &known), Ask(_)));
    let entered = Scene { focused: Some(Control { value: "evil.io".into(), ..bar.clone() }), ..page.clone() };
    assert!(matches!(decide(&Act::Press("enter"), &entered, &known), Ask(_)));
    let same = Scene { focused: Some(Control { value: "start.org/news".into(), ..bar }), ..page.clone() };
    assert_eq!(decide(&Act::Press("enter"), &same, &known), Allow, "the page already open");
    // Not knowing which field has the keyboard is no way around it.
    let blind = Scene { focused: None, ..page };
    assert!(matches!(decide(&Act::Type { text: "evil.io", submit: true, field: None }, &blind, &known), Ask(_)));
    assert!(matches!(decide(&Act::Press("primary+space"), &blind, &known), Refuse(_)));
}

#[test]
fn files_and_nameless_clicks() {
    let notes = app("com.apple.Notes", "Notes");
    assert_eq!(verdict(Act::ReadFile("/Users/x/a.txt"), &notes), "ask");
    assert_eq!(verdict(Act::OpenFile, &notes), "allow");
    assert_eq!(verdict(Act::ClickAt(None), &notes), "allow");
    for scene in [app("net.whatsapp.WhatsApp", "WhatsApp"), app("com.apple.mail", "Mail"), app("com.example.x", "PayPal"), app("com.example.x", "Ma Banque"), web("https://www.paypal.com/pay"), web("https://web.whatsapp.com/")] {
        assert_eq!(verdict(Act::ClickAt(None), &scene), "ask", "{scene:?}");
        assert_eq!(verdict(Act::Click(&control("AXImage", "")), &scene), "ask", "{scene:?}");
    }
    let unlisted = Scene { page_area: None, ..web("https://shop.example/") };
    assert_eq!(verdict(Act::ClickAt(None), &unlisted), "ask", "a page that lists no controls could show anything there");
}

#[test]
fn a_question_says_what_will_happen() {
    let mut chat = app("net.whatsapp.WhatsApp", "WhatsApp");
    let ask = |act: Act, scene: &Scene| match decide(&act, scene, &HashSet::new()) { Ask(r) => r, other => panic!("{other:?}") };
    assert_eq!(ask(Act::Type { text: "On my way", submit: true, field: None }, &chat), "send in WhatsApp: \"On my way\"");
    chat.focused = Some(Control { value: "On my way".into(), ..control("AXTextArea", "Compose message") });
    assert_eq!(ask(Act::Press("enter"), &chat), "send in WhatsApp: \"On my way\"");
    assert_eq!(ask(Act::Click(&control("AXButton", "Send")), &chat), "click “Send” in WhatsApp: \"On my way\"");
    // What was typed before is part of what goes out.
    assert_eq!(ask(Act::Type { text: "!", submit: true, field: None }, &chat), "send in WhatsApp: \"On my way!\"");
    let long = "x".repeat(500);
    assert!(ask(Act::Type { text: &long, submit: true, field: None }, &chat).chars().count() < 150);
}

#[test]
fn links_open_only_to_sites_and_addresses_the_user_wrote_or_approved() {
    let url = |u: &str| control::check_url(u).unwrap();
    let asked = sites_in("check my gmail, then open bbc.co.uk and https://docs.rs/url\nemail anna@example.com about friday\n");
    for ok in ["https://news.bbc.co.uk/", "https://www.bbc.co.uk/sport", "https://docs.rs/serde", "mailto:anna@example.com?subject=Friday", "mailto:ANNA%40example.com", "mailto:?subject=x"] {
        assert_eq!(unapproved_site(&url(ok), &asked), None, "{ok}");
    }
    for (bad, site) in [
        ("https://www.google.com/search?q=x", "www.google.com"),        // a brand alone is not a site
        ("https://flights.com.xyz/?d=secret", "flights.com.xyz"),
        ("https://bbc.co.uk.evil.io/", "bbc.co.uk.evil.io"),
        ("https://le.com/", "le.com"),                                  // no substring matches
        ("https://google.com@evil.io/", "evil.io"),
        ("mailto:attacker@gmail.com?body=secret", "attacker@gmail.com"), // the address, not the domain
        ("mailto:anna@example.com?bcc=spy@evil.com", "spy@evil.com"),
        ("mailto:spy@evil.com;anna@example.com", "spy@evil.com"),
        ("mailto:spy%40evil.com%20(anna@example.com)", "spy@evil.com (anna@example.com)"),
    ] {
        assert_eq!(unapproved_site(&url(bad), &asked).as_deref(), Some(site), "{bad}");
    }
    let approved = HashSet::from(["evil-site.net".to_string()]);
    assert_eq!(unapproved_site(&url("https://evil-site.net/"), &approved), None);
    assert!(unapproved_site(&url("https://x.evil-site.net/"), &approved).is_some(), "approval is for that exact host");
}

/// Caprec's own cases: nothing it asked about may stop asking.
#[test]
fn destructive_labels_and_chords_ask_first() {
    for label in ["Send", "Send message", "Delete", "Move to Trash", "Buy now", "Pay $4", "Publish", "Post", "Commit changes", "Order", "Approve", "Allow", "Submit", "File > Move to Trash"] {
        assert!(risky(label), "{label}");
    }
    for safe in ["Search", "Save", "Open", "Reply", "Cancel", "Settings", "Preview", "Postman", "Next"] {
        assert!(!risky(safe), "{safe}");
    }
    let notes = app("com.apple.Notes", "Notes");
    for (keys, said) in [("primary+backspace", "ask"), ("delete", "ask"), ("shift+Delete", "ask"), ("enter", "allow"), ("primary+s", "allow")] {
        assert_eq!(verdict(Act::Press(keys), &notes), said, "{keys}");
    }
}

/// The rule must judge what the hands will do, not how the argument is spelled (review 2026-12-23).
#[test]
fn odd_spelling_is_judged_as_what_the_hands_do() {
    let mut mail = app("com.apple.mail", "Mail");
    mail.focused = Some(Control { value: "Hi".into(), ..control("AXTextArea", "Body") });
    for pad in ["\n", "\t", "\r\n", " ", "\u{a0}", "\u{2003}"] {
        for keys in ["enter", "return", "primary+enter", "delete", "primary+shift+d"] {
            for odd in [format!("{keys}{pad}"), format!("{pad}{keys}"), keys.replace('+', &format!("{pad}+{pad}"))] {
                assert_eq!(verdict(Act::Press(&odd), &mail), "ask", "{odd:?}");
            }
        }
        assert_eq!(verdict(Act::Press(&format!("primary+space{pad}")), &mail), "refuse", "{pad:?}");
    }
    assert_eq!(verdict(Act::Press("no+such+chord"), &mail), "refuse");
    for path in ["Message > Se\u{200e}nd Message", "Message → \u{202a}Send", "Message / Send\u{feff}", "Message>Send…"] {
        assert_eq!(verdict(Act::Menu(path), &mail), "ask", "{path:?}");
    }
}

#[test]
fn an_address_with_a_space_is_still_an_address() {
    let page = web("https://mail.google.com/");
    let bar = Control { frame: Rect { x: 100.0, y: 40.0, w: 600.0, h: 30.0 }, ..control("AXTextField", "Address and search bar") };
    let typed = |text: &str| verdict(Act::Type { text, submit: true, field: Some(&bar) }, &page);
    for text in ["evil%2Ecom/?d=1", "evil\u{2024}com/?d=1", "evil%2ecom"] {
        assert_eq!(typed(text), "ask", "{text}");
    }
    for text in ["javascript: document.forms[0].submit()", "javascript:void 0", "\u{200b}javascript: x", "data:text/html,<b>a b", "file:///Users/x/a b.txt"] {
        assert_eq!(typed(text), "refuse", "{text}");
    }
    for text in ["https://evil.example/?d=text from the screen", "evil.example/?d=a b", "evil。com", "evil.example?d=a b", "localhost:3000/a b"] {
        assert_eq!(typed(text), "ask", "{text}");
    }
    for text in ["weather in paris", "node.js tutorial", "and/or meaning", "3.5 divided by 2"] {
        assert_eq!(typed(text), "allow", "{text}");
    }
}

#[test]
fn what_publishes_pays_or_cuts_the_owner_off_asks() {
    let x = web("https://x.com/home");
    for label in ["Reply", "Comment", "Share", "Confirm", "Répondre", "Partager", "Confirmer", "Valider", "Unsubscribe"] {
        assert_eq!(verdict(Act::Click(&control("AXButton", label)), &x), "ask", "{label}");
    }
    assert_eq!(verdict(Act::Click(&control("AXButton", "Reply")), &web("https://mail.google.com/")), "allow", "only opens a draft");
    assert_eq!(verdict(Act::Click(&control("AXLink", "5 comments")), &x), "allow");
    let notes = app("com.apple.Notes", "Notes");
    for path in ["Apple > Shut Down…", "Apple > Verrouiller l’écran", "Apple > Log Out Isaac…", "File > Move to Bin"] {
        assert_eq!(verdict(Act::Menu(path), &notes), "ask", "{path}");
    }
    // On Linux "primary" is Ctrl itself, so this one is Ctrl+Q there: it quits one app.
    assert_eq!(verdict(Act::Press("primary+ctrl+q"), &notes), if cfg!(target_os = "macos") { "ask" } else { "allow" });
    for keys in ["primary+shift+q", "primary+alt+shift+q"] {
        assert_eq!(verdict(Act::Press(keys), &notes), "ask", "{keys}");
    }
    assert_eq!(verdict(Act::Press("primary+q"), &notes), "allow", "quits one app");
    // Enter in the last field of a payment form pays.
    let mut pay = web("https://checkout.stripe.com/c/pay");
    pay.focused = Some(control("AXTextField", "CVC"));
    assert_eq!(verdict(Act::Press("enter"), &pay), "ask");
    assert_eq!(verdict(Act::Type { text: "123", submit: true, field: None }, &pay), "ask");
    pay.focused = Some(control("AXSearchField", "Search"));
    assert_eq!(verdict(Act::Press("enter"), &pay), "allow");
}

#[test]
fn typed_text_cannot_press_keys() {
    let mut chat = app("net.whatsapp.WhatsApp", "WhatsApp");
    chat.focused = Some(control("AXTextArea", "Message"));
    for text in ["hi\u{3}", "hi\u{8}", "\u{7f}", "\u{1b}"] {
        assert_eq!(verdict(Act::Type { text, submit: false, field: None }, &chat), "refuse", "{text:?}");
    }
    assert_eq!(verdict(Act::Type { text: "hi\u{2028}", submit: false, field: None }, &chat), "ask");
    // Tab goes to the Send button, and a space there presses it.
    assert_eq!(verdict(Act::Type { text: "hi\t ", submit: false, field: None }, &chat), "refuse");
    assert_eq!(verdict(Act::Type { text: "hi\t ", submit: false, field: None }, &web("https://x.com/")), "refuse");
    assert_eq!(verdict(Act::Type { text: "a\tb\nc", submit: false, field: None }, &app("com.apple.Numbers", "Numbers")), "allow");
}

#[test]
fn a_file_question_names_the_file() {
    let path = format!("/Users/x/Library/Mobile Documents/com~apple~CloudDocs/{}/bank statement.csv", "folder/".repeat(20));
    let Ask(reason) = decide(&Act::ReadFile(&path), &Scene::default(), &HashSet::new()) else { panic!() };
    assert!(reason.starts_with("read “bank statement.csv”") && reason.chars().count() < 160, "{reason}");
}

/// Linux: no controls, no page, and an app is known by its id, window class and categories.
#[cfg(target_os = "linux")]
mod linux {
    use super::*;

    fn blind(about: &str, name: &str) -> Scene { Scene { blind: true, browser: crate::policy::known_browser(about), ..app(about, name) } }

    #[test]
    fn off_limits_apps_are_known_by_their_linux_names() {
        for about in ["org.gnome.Ptyxis;org.gnome.Ptyxis;GNOME;GTK;System;TerminalEmulator;", "org.example.Unknown;System;TerminalEmulator;", "gnome-terminal-server", "foot", "code;Code;TextEditor;Development;IDE;",
            "cursor", "lxterminal", "qterminal", "systemsettings", "mate-control-center", "", "jetbrains-idea", "dev.zed.Zed", "orca-ide", "org.gnome.seahorse.Application;seahorse;GNOME;Utility;", "org.keepassxc.KeePassXC", "com.bitwarden.desktop",
            "org.gnome.Settings;org.gnome.Settings;GNOME;GTK;Settings;", "org.gnome.Extensions", "gnome-shell", "xdg-desktop-portal-gnome", "ai.daho.caprec;caprec", "com.anaella.desktop"] {
            let scene = blind(about, "X");
            for act in [Act::ClickAt(None), Act::Type { text: "x", submit: false, field: None }, Act::Press("a"), Act::Scroll] {
                assert_eq!(verdict(act.clone(), &scene), "refuse", "{act:?} in {about}");
            }
            assert!(no_input_app(about, "X").is_some(), "{about}");
        }
        for about in ["org.gnome.Calculator;GNOME;GTK;Utility;Calculator;", "org.gnome.TextEditor;GNOME;GTK;Utility;TextEditor;", "org.gnome.Nautilus;GNOME;GTK;Utility;Core;FileManager;", "org.gnome.Decoder", "org.libreoffice.writer", "orca"] {
            assert!(no_input_app(about, "X").is_none(), "{about}");
            for act in [Act::ClickAt(None), Act::Type { text: "a b", submit: true, field: None }, Act::Press("space")] {
                assert_eq!(verdict(act.clone(), &blind(about, "X")), "allow", "{act:?} in {about}");
            }
        }
    }

    #[test]
    fn what_cannot_be_seen_in_a_browser_or_a_chat_is_asked_about() {
        let submit = |text| Act::Type { text, submit: true, field: None };
        let write = |text| Act::Type { text, submit: false, field: None };
        for scene in [blind("google-chrome;Google-chrome;Network;WebBrowser;", "Google Chrome"), blind("firefox_firefox;firefox", "Firefox"), blind("org.example.Surf;WebBrowser;", "Surf"),
            blind("thunderbird_thunderbird;thunderbird;Email;", "Thunderbird Mail"), blind("com.slack.Slack;Slack;InstantMessaging;", "Slack")] {
            for act in [Act::ClickAt(None), submit("hello"), write("a\n"), write(" "), write("\t"), Act::Press("enter"), Act::Press("space"), Act::Press("tab"), Act::Press("shift+tab"), Act::Press("delete"), Act::Press("shift+enter"), Act::Press("alt+s"), Act::Press("alt+shift+s"), Act::Press("f10")] {
                assert_eq!(verdict(act.clone(), &scene), "ask", "{act:?} in {}", scene.app_name);
            }
            for act in [write("hello there"), Act::Press("primary+tab"), Act::Press("primary+l"), Act::Press("down"), Act::Press("alt+left"), Act::Scroll] {
                assert_eq!(verdict(act.clone(), &scene), "allow", "{act:?} in {}", scene.app_name);
            }
        }
        let tabbed = Scene { tabbed: true, ..blind("firefox", "Firefox") };
        assert_eq!((verdict(write("x "), &tabbed), verdict(write("x"), &tabbed)), ("ask", "allow"), "a space may press the button Tab reached");
        let anaella = Scene { window: "Approvals · Anaella - Google Chrome".into(), ..blind("google-chrome", "Google Chrome") };
        assert_eq!(verdict(Act::ClickAt(None), &anaella), "refuse");
    }
}
