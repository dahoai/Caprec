//! Which sites and mail addresses may be opened without asking: the ones the owner wrote or approved.
//! Pure rules for `policy.rs`.

use std::collections::HashSet;

use url::Url;

use crate::control;
use crate::policy::{Scene, Verdict::{self, Allow, Ask, Refuse}, short};

/// Text in the address field: a site is opened like `OpenUrl`, words are a search.
pub fn address(text: &str, scene: &Scene, sites: &HashSet<String>) -> Verdict {
    // As a browser reads it: without invisible marks, any full stop a dot.
    let text: String = text.trim().chars().filter(|c| !matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}'))
        .map(|c| if matches!(c, '。' | '．' | '｡' | '\u{2024}') { '.' } else { c }).collect();
    let text = text.trim();
    if text.chars().any(char::is_control) {
        return Refuse("Type one address or search at a time.".into());
    }
    let Some(first) = text.split_whitespace().next() else { return Allow };
    let host = first.split(['/', '?', '#', ':']).next().unwrap_or_default();
    // "evil%2Ecom" and look-alike dots: read the host as the browser will.
    let host = &if host.is_ascii() && !host.contains('%') { host.to_string() } else {
        Url::parse(&format!("https://{host}")).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_else(|| host.to_string())
    };
    let local = host.eq_ignore_ascii_case("localhost");
    let scheme = !local && first.split_once(':').is_some_and(|(s, _)| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "+-".contains(c)));
    // Words after a bare name are a search ("node.js tutorial"); after a scheme or a path they are part of the address.
    let whole = first.len() == text.len() || first.contains(['/', '?', '#']);
    if !scheme && !(whole && (local || host.contains('.'))) {
        return Allow;
    }
    match control::check_url(&if scheme { text.to_string() } else { format!("https://{text}") }) {
        // Enter on the address already open loads it again.
        Ok(url) if scene.page.as_ref().is_some_and(|p| p.host_str() == url.host_str()) => Allow,
        Ok(url) => open_url(&url, sites),
        Err(why) => Refuse(why),
    }
}

pub fn open_url(url: &Url, sites: &HashSet<String>) -> Verdict {
    if let Err(why) = control::check_url(url.as_str()) {
        return Refuse(why);
    }
    match unapproved_site(url, sites) {
        Some(site) if url.scheme() == "mailto" => Ask(format!("write an email to {}", short(&site, 100))),
        Some(site) => Ask(format!("open {}", short(&site, 100))),
        None => Allow,
    }
}

/// What a link would reach that the owner has neither written nor approved, if anything: its host
/// for a web link, each recipient for a mailto link. `sites` holds exact hosts and addresses, and
/// ".example.com" for a domain with everything under it.
pub fn unapproved_site(url: &Url, sites: &HashSet<String>) -> Option<String> {
    if url.scheme() == "mailto" {
        let mut to: Vec<String> = percent(url.path()).split([',', ';']).map(str::to_string).collect();
        to.extend(url.query_pairs().filter(|(k, _)| matches!(k.to_ascii_lowercase().as_str(), "to" | "cc" | "bcc"))
            .flat_map(|(_, v)| v.split([',', ';']).map(str::to_string).collect::<Vec<_>>()));
        return to.into_iter().map(|a| a.trim().to_lowercase()).filter(|a| !a.is_empty()).find(|a| {
            // Anything but a plain address (a display name, a comment) could hide another recipient.
            let plain = a.matches('@').count() == 1 && a.chars().all(|c| c.is_alphanumeric() || "@._%+-".contains(c));
            !plain || !sites.contains(a)
        });
    }
    let host = url.host_str()?.trim_end_matches('.').to_lowercase();
    let under = sites.iter().any(|s| s.strip_prefix('.').is_some_and(|d| host == d || host.ends_with(s.as_str())));
    (!under && !sites.contains(&host)).then_some(host)
}

/// The sites and addresses someone wrote in a request: "bbc.co.uk" covers news.bbc.co.uk, a brand
/// name alone names no site, and an address counts only when written in full.
pub fn sites_in(text: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    for token in text.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '<' | '>' | '(' | ')' | '"' | '“' | '”' | '«' | '»')) {
        let token = token.trim_matches(|c: char| matches!(c, '.' | ':' | '!' | '?' | '\'')).to_lowercase();
        if token.contains('@') && !token.contains('/') {
            out.insert(token.trim_start_matches("mailto:").to_string());
        } else if let Ok(link) = Url::parse(&token) && let Some(host) = link.host_str() {
            out.insert(format!(".{}", host.trim_end_matches('.')));
        } else if token.contains('.') && token.chars().all(|c| c.is_alphanumeric() || c == '.' || c == '-') {
            out.insert(format!(".{token}"));
        }
    }
    out
}

/// Decode %XX escapes (a mailto path is percent-encoded).
fn percent(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = (bytes[i] == b'%').then(|| text.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(byte) => { out.push(byte); i += 3; }
            None => { out.push(bytes[i]); i += 1; }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
