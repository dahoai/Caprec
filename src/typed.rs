//! Did the text go in as it was written? macOS and apps correct, complete and replace words while they
//! are typed ("Mon Soleil's birthday" became "Today" in TextEdit), and the keys alone never show it.

/// Fewer matching characters than this say nothing: the field may hold only its own hint.
const ENOUGH: usize = 3;

/// The visible characters, each with its place in `text`. Smart quotes, dashes and line breaks are
/// typing help, not another text.
fn plain(text: &str) -> Vec<(char, usize)> {
    let mut out = vec![];
    for (at, c) in text.chars().enumerate() {
        match c {
            '‘' | '’' => out.push(('\'', at)),
            '“' | '”' => out.push(('"', at)),
            '…' => out.extend([('.', at); 3]),
            '-' | '–' | '—' => {}
            c if c.is_whitespace() || c.is_control() => {}
            c => out.push((c, at)),
        }
    }
    out
}

/// Where `part` ends the last time it is in `whole`.
fn end_of(part: &[(char, usize)], whole: &[(char, usize)]) -> Option<usize> {
    if part.is_empty() { return Some(0) }
    whole.windows(part.len()).rposition(|w| w.iter().zip(part).all(|(a, b)| a.0 == b.0)).map(|start| start + part.len())
}

fn some(text: &str, from: usize) -> String { text.chars().skip(from).take(40).map(|c| if c.is_control() { ' ' } else { c }).collect() }

/// What to tell the model when `field` holds `typed` with something changed. None when it is all there,
/// or when the field doesn't show enough of it to tell.
pub fn changed(typed: &str, field: &str) -> Option<String> {
    let (want, have) = (plain(typed), plain(field));
    // A shorter start is in the field whenever a longer one is.
    let (mut kept, mut lost) = (0, want.len() + 1);
    while lost - kept > 1 {
        let middle = (kept + lost) / 2;
        if end_of(&want[..middle], &have).is_some() { kept = middle } else { lost = middle }
    }
    if kept == want.len() { return None }
    let tail = &want[want.len() - ENOUGH.min(want.len())..];
    if kept < ENOUGH && (want.len() <= ENOUGH || end_of(tail, &have).is_none()) { return None }
    // Too short a start could be anywhere: show the field from its beginning.
    let (kept, end) = if kept < ENOUGH { (0, 0) } else { (kept, end_of(&want[..kept], &have).unwrap_or(0)) };
    let now = have.get(end).map(|(_, at)| some(field, *at)).unwrap_or_default();
    let asked = some(typed, want[kept].1);
    Some(format!("The app changed the text as it went in: it now has “{now}” where “{asked}” was typed. Correct it before going on."))
}

#[cfg(test)]
mod tests {
    use super::changed;

    #[test]
    fn a_word_replaced_while_typing_is_noticed() {
        let typed = "Next events\n1. Abi's birthday, Friday\n2. Mon Soleil's birthday, Saturday\n3. Katy";
        let field = "Next events 1. Abi’s birthday, Friday Today, Saturday 3. Katy";
        let said = changed(typed, field).unwrap();
        assert!(said.contains("“Today, Saturday 3. Katy” where “2. Mon Soleil's birthday"), "{said}");
        assert!(changed("teh cat sat", "the cat sat").is_some(), "the first word too");
        assert!(changed("1847*36=", "184").is_some(), "keys that were lost");
    }

    #[test]
    fn the_same_text_is_left_alone() {
        for (typed, field) in [
            ("Milk\neggs\nbread", "Milk eggs bread"),
            ("it's \"ok\" -- wait...", "it’s “ok” — wait…"),
            ("world", "Hello world, again"),
            ("example.com", "example.com/some/page"),
            ("é😀", "é😀"),
            ("", "anything"),
        ] {
            assert_eq!(changed(typed, field), None, "{typed}");
        }
    }

    #[test]
    fn a_field_that_does_not_show_the_text_says_nothing() {
        for (typed, field) in [("Hello there", ""), ("Hello there", "Type a message"), ("ab", "x"), ("Total 375", "H")] {
            assert_eq!(changed(typed, field), None, "{typed} / {field}");
        }
    }
}
