//! What an action is aimed at: the same control as before, everything named under a point, and the
//! exact thing a yes is good for. Pure rules for `hands.rs`.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use crate::ax::Control;
use crate::capture::Rect;
use crate::policy::{self, Act, Verdict};

/// What a yes is for. Another app, control, text or place is another target.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub action: String,
    pub app_id: String,
    /// The app's name, for the question.
    pub app: String,
    pub label: String,
    pub detail_hash: u64,
}

pub fn target(action: &str, app_id: &str, label: &str, detail: &[&str]) -> Target {
    let mut hasher = DefaultHasher::new();
    detail.hash(&mut hasher);
    Target { action: action.into(), app_id: app_id.into(), app: String::new(), label: label.into(), detail_hash: hasher.finish() }
}

/// A window title without its counters: "(3) WhatsApp" is still the window the yes was for.
pub fn steady_title(title: &str) -> String {
    title.to_lowercase().replace("new items", "").replace("new item", "").chars().filter(|c| c.is_alphabetic()).collect()
}

/// Every named thing under a point counts, so a button can't hide under a nameless picture.
pub fn clicks_at(under: &[Control]) -> Vec<Act<'_>> {
    let named: Vec<Act> = under.iter()
        .filter(|c| !policy::control_text(c).is_empty() || matches!(c.role.as_str(), "AXTextField" | "AXTextArea" | "AXSearchField" | "AXComboBox"))
        .map(|c| Act::ClickAt(Some(c))).collect();
    if named.is_empty() { vec![Act::ClickAt(None)] } else { named }
}

pub fn worst(a: Verdict, b: Verdict) -> Verdict {
    let rank = |v: &Verdict| match v { Verdict::Allow => 0, Verdict::Ask(_) => 1, Verdict::Refuse(_) => 2 };
    if rank(&b) > rank(&a) { b } else { a }
}

pub fn holds(f: Rect, (x, y): (f64, f64)) -> bool {
    x >= f.x && x < f.x + f.w && y >= f.y && y < f.y + f.h
}

/// The same control in the same place, saying the same thing.
pub fn same_control(before: &Control, now: &Control) -> bool {
    before.role == now.role && policy::control_text(before) == policy::control_text(now) && before.frame == now.frame
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::policy::Scene;

    fn control(role: &str, label: &str, value: &str, x: f64) -> Control {
        Control { role: role.into(), label: label.into(), value: value.into(), frame: Rect { x, y: 10.0, w: 50.0, h: 20.0 }, enabled: true, focused: false }
    }

    #[test]
    fn a_control_must_be_the_same_one_in_the_same_place() {
        let before = control("AXButton", "Cancel", "", 0.0);
        assert!(same_control(&before, &before));
        for now in [control("AXLink", "Cancel", "", 0.0), control("AXButton", "Send", "", 0.0), control("AXButton", "Cancel", "", 1.0)] {
            assert!(!same_control(&before, &now), "{now:?}");
        }
        assert!(!same_control(&control("AXStaticText", "", "Cancel", 0.0), &control("AXStaticText", "", "Pay", 0.0)));
        assert!(same_control(&control("AXTextField", "Name", "a", 0.0), &control("AXTextField", "Name", "ab", 0.0)), "typing in a field does not make it another one");
    }

    #[test]
    fn a_click_by_point_on_a_destructive_button_is_caught() {
        let judge = |under: &[Control]| clicks_at(under).iter().map(|a| policy::decide(a, &Scene { app_id: "com.example.chat".into(), app_name: "WhatsApp".into(), ..Scene::default() }, &HashSet::new())).reduce(worst).unwrap();
        assert!(matches!(judge(&[control("AXButton", "Send", "", 0.0), control("AXImage", "Paper plane", "", 0.0)]), Verdict::Ask(_)));
        assert_eq!(judge(&[control("AXButton", "Search", "", 0.0)]), Verdict::Allow);
        assert_eq!(judge(&[control("AXTextField", "", "", 0.0)]), Verdict::Allow, "a field is not a button");
        assert!(matches!(judge(&[control("AXGroup", "", "", 0.0)]), Verdict::Ask(_)), "nameless in a chat app");
        assert!(matches!(judge(&[]), Verdict::Ask(_)));
        assert!(holds(control("AXButton", "", "", 0.0).frame, (10.0, 15.0)) && !holds(control("AXButton", "", "", 0.0).frame, (50.0, 15.0)));
    }

    #[test]
    fn the_strictest_verdict_wins_and_a_yes_is_for_one_target() {
        let (ask, refuse) = (Verdict::Ask("x".into()), Verdict::Refuse("y".into()));
        assert_eq!(worst(Verdict::Allow, ask.clone()), ask);
        assert_eq!(worst(refuse.clone(), ask.clone()), refuse);
        assert_eq!(steady_title("(3) general – Acme – 2 new items"), steady_title("general – Acme"));
        assert_ne!(steady_title("general"), steady_title("random"));
        let one = target("type", "a", "", &["On my way"]);
        assert_eq!(one, target("type", "a", "", &["On my way"]));
        for other in [target("press", "a", "", &["On my way"]), target("type", "b", "", &["On my way"]), target("type", "a", "Send", &["On my way"]), target("type", "a", "", &["On my way!"])] {
            assert_ne!(one, other);
        }
    }
}
