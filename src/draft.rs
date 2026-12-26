//! What a message or a post about to leave says and who it goes to, for the owner's question. The yes is
//! tied to it, so a changed draft or another chat needs a new one. Pure rules for `hands.rs`.

use crate::ax::Control;
use crate::policy::{self, Scene, middle};

/// Who it goes to, then what is written: every filled field, and a mail's body.
pub fn written(controls: &[Control], scene: &Scene) -> Vec<String> {
    let said = |c: &Control| Some(c.value.replace('"', "'")).filter(|v| v.chars().any(char::is_alphanumeric));
    let fields: Vec<&Control> = controls.iter().filter(|c| policy::field(&c.role) && c.role != "AXSearchField" && !policy::address_bar(Some(c), scene)).collect();
    let mut out: Vec<String> = fields.iter().filter_map(|c| said(c)).collect();
    // A window with several fields filled in is a draft: Mail lists its recipients as fields and its body as
    // plain text. A page or a chat has plain text that changes by itself.
    let draft = out.len() > 1 && !scene.browser;
    if draft {
        out.extend(controls.iter().filter(|c| c.role == "AXStaticText" && !c.value.ends_with(':')).filter_map(said));
    }
    let into = fields.iter().find(|c| c.focused).or_else(|| fields.iter().rev().find(|c| c.role == "AXTextArea")).or(fields.last());
    if policy::talks(scene) && !draft && let Some(into) = into {
        let to = recipients(controls, into, scene).unwrap_or_else(|| "someone I can't read".into());
        out.insert(0, format!("to {to}"));
    }
    out
}

/// The mail addresses above the field being written in, else the names at the top of its column: a chat's header.
fn recipients(controls: &[Control], into: &Control, scene: &Scene) -> Option<String> {
    let (left, right) = (into.frame.x, into.frame.x + into.frame.w);
    let top = scene.page_area.filter(|_| scene.browser).map_or(f64::MIN, |a| a.y);
    let mut above: Vec<(f64, String)> = controls.iter()
        .filter(|c| !policy::field(&c.role) && c.frame.y >= top && c.frame.y + c.frame.h <= into.frame.y && c.frame.x < right && c.frame.x + c.frame.w > left)
        .map(|c| (c.frame.y, policy::control_text(c).replace('"', "'")))
        .filter(|(_, text)| text.chars().any(char::is_alphanumeric)).collect();
    above.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut mails: Vec<&str> = above.iter().filter(|(_, t)| t.contains('@')).map(|(_, t)| t.as_str()).collect();
    if mails.is_empty() {
        let first = above.first()?.0;
        mails = above.iter().take_while(|(y, _)| *y < first + 60.0).map(|(_, t)| t.as_str()).take(3).collect();
    }
    mails.dedup();
    Some(mails.join(", "))
}

/// The question with what is written, so the owner sees what would leave.
pub fn with_written(reason: &str, written: &[String]) -> String {
    let (asks, quote) = reason.split_once(": \"").map_or((reason, ""), |(a, q)| (a, q.trim_end_matches('"')));
    // Text about to be typed is not in the window yet; a field it adds to is already part of it.
    let shown = quote.is_empty() || written.iter().any(|w| quote.split('…').all(|part| w.contains(part)));
    let mut parts: Vec<String> = written.iter().filter(|w| shown || !quote.contains(w.as_str())).map(|w| middle(w, 200)).collect();
    if !shown { parts.push(quote.into()); }
    if parts.is_empty() { return reason.into() }
    format!("{asks}: \"{}\"", middle(&parts.join(" · "), 240))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::Rect;

    fn control(role: &str, label: &str, value: &str, x: f64) -> Control {
        Control { role: role.into(), label: label.into(), value: value.into(), frame: Rect { x, y: 10.0, w: 50.0, h: 20.0 }, enabled: true, focused: false }
    }

    #[test]
    fn a_mail_question_shows_who_and_what() {
        let mail = Scene { app_id: "com.apple.mail".into(), app_name: "Mail".into(), ..Scene::default() };
        // As Mail lists a draft: a recipient is a field inside the field, the body is plain text.
        let draft = [
            control("AXStaticText", "", "To:", 0.0), control("AXTextField", "To:", "\u{fffc}", 0.0), control("AXTextField", "", "ann@example.com", 0.0),
            control("AXTextField", "Subject:", "Lunch", 0.0), control("AXSearchField", "Search", "old", 0.0), control("AXStaticText", "", "Hello Ann", 0.0),
        ];
        let found = written(&draft, &mail);
        assert_eq!(found, ["ann@example.com", "Lunch", "Hello Ann"]);
        assert_eq!(with_written("click “Send” in Mail", &found), "click “Send” in Mail: \"ann@example.com · Lunch · Hello Ann\"");
        // A question that quotes the field being written in gets the rest too, once.
        assert_eq!(with_written("send in Mail: \"Lunch\"", &found), "send in Mail: \"ann@example.com · Lunch · Hello Ann\"");
        assert_eq!(with_written("send in Mail: \"Lunch\"", &[]), "send in Mail: \"Lunch\"");
        // In a chat: who it goes to is the name above the message box; messages that arrive don't count.
        let at = |role: &str, label: &str, value: &str, x: f64, y: f64| Control { frame: Rect { x, y, w: 300.0, h: 20.0 }, ..control(role, label, value, 0.0) };
        let chat = |name: &str| [
            at("AXStaticText", "", "Chats", 0.0, 10.0), at("AXButton", name, "", 400.0, 12.0), at("AXStaticText", "", "Hi, are you there?", 400.0, 300.0),
            at("AXTextArea", "Message", "On my way", 400.0, 700.0), at("AXSearchField", "Search", "old", 0.0, 40.0),
        ];
        let app = Scene { app_id: "net.whatsapp.WhatsApp".into(), app_name: "WhatsApp".into(), ..Scene::default() };
        assert_eq!(written(&chat("Awa"), &app), ["to Awa", "On my way"]);
        assert_ne!(written(&chat("Awa"), &app), written(&chat("Bob"), &app), "a yes for one chat is not for another");
        assert_eq!(with_written("send in WhatsApp: \"On my way now\"", &written(&chat("Awa"), &app)), "send in WhatsApp: \"to Awa · On my way now\"");
        let bare = [at("AXTextArea", "Message", "", 400.0, 700.0)];
        assert_eq!(written(&bare, &app), ["to someone I can't read"]);
        // Webmail turns recipients into labels.
        let page = Scene { browser: true, page: url::Url::parse("https://mail.google.com/").ok(), page_area: Some(Rect { x: 0.0, y: 5.0, w: 2000.0, h: 900.0 }), ..app };
        let gmail = [at("AXButton", "ann@example.com", "", 400.0, 500.0), at("AXTextField", "Subject", "Lunch", 400.0, 540.0), at("AXTextArea", "Message Body", "Hello", 400.0, 600.0)];
        assert_eq!(written(&gmail, &page), ["to ann@example.com", "Lunch", "Hello"]);
        // A post's own words, and a long one is cut in the middle so its end shows.
        let x = Scene { app_id: "com.google.Chrome".into(), app_name: "Google Chrome".into(), page: url::Url::parse("https://x.com/").ok(), ..page };
        assert_eq!(written(&[at("AXTextArea", "Post text", "Big news", 400.0, 300.0)], &x), ["Big news"]);
        let long = with_written("click “Post” in x.com", &[format!("start{}end", "x".repeat(900))]);
        assert!(long.contains("start") && long.contains("end\"") && long.contains('…') && long.chars().count() < 300, "{long}");
    }
}
