//! Spot private details in a line of text read from a screenshot: email addresses, API keys and
//! tokens, card numbers and phone numbers. Caprec suggests blurring them before a public link is made.
//! It errs toward finding too much: every finding is shown to the user, who can keep it visible.

use std::ops::Range;

/// Byte ranges in `line` and what each one is: "email", "key", "card" or "phone".
pub fn find(line: &str) -> Vec<(Range<usize>, &'static str)> {
    let mut out = vec![];
    for (start, word) in words(line) {
        let lead = word.len() - word.trim_start_matches(|c: char| "([{<\"'".contains(c)).len();
        let t = word[lead..].trim_end_matches(|c: char| ")]}>\"',.;:!?".contains(c));
        let at = start + lead..start + lead + t.len();
        if is_email(t) { out.push((at, "email")) } else if is_key(t) { out.push((at, "key")) }
    }
    for (at, kind) in numbers(line) {
        if !out.iter().any(|(r, _)| r.start < at.end && at.start < r.end) { out.push((at, kind)) }
    }
    out.sort_by_key(|(r, _)| r.start);
    out
}

/// Words split on whitespace, with their byte offsets.
fn words(line: &str) -> impl Iterator<Item = (usize, &str)> {
    line.split_whitespace().map(move |w| (w.as_ptr() as usize - line.as_ptr() as usize, w))
}

fn is_email(t: &str) -> bool {
    let Some((local, domain)) = t.split_once('@') else { return false };
    let labels: Vec<&str> = domain.split('.').collect();
    !local.is_empty() && local.chars().all(|c| c.is_ascii_alphanumeric() || "._%+-".contains(c))
        && labels.len() >= 2
        && labels.iter().all(|l| !l.is_empty() && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
        && labels.last().is_some_and(|tld| tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic()))
}

const KEY_PREFIXES: &[&str] = &[
    "sk-", "sk_", "pk_live_", "rk_live_", "ghp_", "gho_", "ghu_", "ghs_", "github_pat_", "xoxb-", "xoxp-",
    "xoxa-", "glpat-", "hf_", "AKIA", "ASIA", "AIza", "eyJ", "SG.", "shpat_", "whsec_", "npm_",
];

fn is_key(t: &str) -> bool {
    let charset = t.chars().all(|c| c.is_ascii_alphanumeric() || "_-+/=.".contains(c));
    if !charset || t.contains("://") { return false }
    if t.len() >= 16 && KEY_PREFIXES.iter().any(|p| t.starts_with(p)) { return true }
    // Anything else long and random-looking: lower case, upper case and digits mixed together.
    t.len() >= 24 && t.chars().any(|c| c.is_ascii_lowercase()) && t.chars().any(|c| c.is_ascii_uppercase())
        && t.chars().filter(|c| c.is_ascii_digit()).count() >= 2
}

/// Card numbers (13–19 digits that pass the Luhn check) and phone numbers (10–15 digits).
fn numbers(line: &str) -> Vec<(Range<usize>, &'static str)> {
    let b = line.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        if !(b[i].is_ascii_digit() || b[i] == b'+' || b[i] == b'(') { i += 1; continue }
        let start = i;
        while i < b.len() && (b[i].is_ascii_digit() || b" -().+".contains(&b[i])) { i += 1 }
        let mut end = i;
        while end > start && !(b[end - 1].is_ascii_digit() || b[end - 1] == b')') { end -= 1 }
        let run = &line[start..end];
        let digits: Vec<u32> = run.chars().filter_map(|c| c.to_digit(10)).collect();
        let n = digits.len();
        if (13..=19).contains(&n) && run.chars().all(|c| c.is_ascii_digit() || c == ' ' || c == '-') && luhn(&digits) {
            out.push((start..end, "card"));
        } else if (10..=15).contains(&n) && !starts_with_date(run) {
            out.push((start..end, "phone"));
        }
    }
    out
}

fn luhn(d: &[u32]) -> bool {
    let sum: u32 = d.iter().rev().enumerate()
        .map(|(i, &x)| if i % 2 == 1 { let y = x * 2; if y > 9 { y - 9 } else { y } } else { x })
        .sum();
    sum.is_multiple_of(10)
}

/// "2026-11-26 23.06.21" is a date and time, not a phone number.
fn starts_with_date(run: &str) -> bool {
    let b = run.as_bytes();
    b.len() >= 8 && b[..4].iter().all(u8::is_ascii_digit) && (&b[..2] == b"19" || &b[..2] == b"20")
        && matches!(b[4], b'-' | b'.' | b'/')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(line: &str) -> Vec<(&str, &'static str)> {
        find(line).into_iter().map(|(r, k)| (&line[r], k)).collect()
    }

    #[test]
    fn finds_emails() {
        assert_eq!(kinds("Contact: (hello@example.com), thanks"), [("hello@example.com", "email")]);
        assert_eq!(kinds("a.b+tag@mail.co.uk"), [("a.b+tag@mail.co.uk", "email")]);
        assert!(kinds("@handle and user@localhost and x@y.1").is_empty());
    }

    #[test]
    fn finds_keys() {
        assert_eq!(kinds("OPENAI_API_KEY=x sk-proj-abc123DEF456ghi789")[0].1, "key");
        assert_eq!(kinds("token ghp_A1b2C3d4E5f6G7h8I9j0")[0], ("ghp_A1b2C3d4E5f6G7h8I9j0", "key"));
        assert_eq!(kinds("AKIAIOSFODNN7EXAMPLE")[0].1, "key");
        assert_eq!(kinds("Xk29fLm3Qp8Rt5Vw2Yz7Bn4C")[0].1, "key", "long mixed-case random string");
        // Ordinary words, URLs, hashes and file names are not keys.
        assert!(kinds("https://example.com/Some/Long/Path/With2/Digits9").is_empty());
        assert!(kinds("2f7c5f9e1a3b4c5d6e7f8a9b0c1d2e3f4a5b6c7d").is_empty());
        assert!(kinds("Screen & System Audio Recording sk-short").is_empty());
    }

    #[test]
    fn finds_cards_and_phones() {
        assert_eq!(kinds("Card 4242 4242 4242 4242 exp 12/28"), [("4242 4242 4242 4242", "card")]);
        assert!(kinds("4242-4242-4242-4241").is_empty(), "fails Luhn, and too long for a phone");
        assert_eq!(kinds("Call +1 (555) 123-4567 today"), [("+1 (555) 123-4567", "phone")]);
        assert_eq!(kinds("Tel: +229 97 00 00 00"), [("+229 97 00 00 00", "phone")]);
        // Dates, times, prices and short numbers are left alone.
        assert!(kinds("2026-11-26 23.06.21_shot.png").is_empty());
        assert!(kinds("Total 1,234.56 on 12/03 · 118 items").is_empty());
    }

    #[test]
    fn ranges_point_into_unicode_lines() {
        let line = "Écrivez à joé@example.fr ou à bob@example.com";
        assert_eq!(kinds(line), [("bob@example.com", "email")], "non-ASCII local parts are skipped, offsets stay valid");
    }
}
