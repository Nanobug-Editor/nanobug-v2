use super::GridKeyHints;
use crate::ui::text::TextSpacing;
use gpui::{FontId, NoopTextSystem};
use std::sync::Arc;

/// Stable grid metrics for both catalog languages.
fn spacing() -> TextSpacing {
    TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.)
}

/// Unassigned controls do not leave empty captions or consume separator space.
#[test]
fn whitespace_and_missing_bindings_do_not_create_footer_items() {
    let spacing = spacing();
    let row = GridKeyHints::fit(
        80,
        [
            ("Move", ""),
            ("   ", "x"),
            ("Run", " F8 F9 "),
            ("Close", "  "),
        ],
        &spacing,
    );
    assert_eq!(row.visible(80).collect::<Vec<_>>(), ["Run: F8 F9"]);
}

/// Two half-column advances should share one column across the separator.
#[test]
fn mixed_language_hints_round_only_the_final_edge() {
    let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 6.4);
    let items = [("上", "k"), ("下", "j")];
    let first = spacing.columns("上: k");
    let both = spacing.columns("上: k | 下: j");
    assert!(first + spacing.columns(" | ") + spacing.columns("下: j") > both);
    for columns in 0..=both {
        let row = GridKeyHints::fit(columns, items, &spacing);
        let expected = if columns < first {
            ""
        } else if columns < both {
            "上: k"
        } else {
            "上: k | 下: j"
        };
        assert_eq!(
            row.visible(columns).collect::<Vec<_>>().join(" | "),
            expected
        );
        assert_eq!(row.width(), spacing.columns(expected));
    }
}

#[test]
fn failed_append_preserves_space_for_a_shorter_alternative() {
    let spacing = spacing();
    let columns = spacing.columns("Back: Esc | Go: g");
    let items = [("Back", "Esc"), ("Move", "Ctrl+Home"), ("Go", "g")];
    let mut row = GridKeyHints::fit(columns, items, &spacing);
    assert!(row.visible(columns).eq(["Back: Esc"]));
    assert!(!row.push("Move", "Ctrl+Home", &spacing));
    assert!(!row.push("Go", "g\nh", &spacing));
    assert!(row.push("Go", "g", &spacing));
    assert_eq!(row.width(), columns);
    assert!(row.visible(columns).eq(["Back: Esc", "Go: g"]));
}

#[test]
fn missing_keys_are_optional_and_real_shortcuts_are_never_split() {
    let spacing = spacing();
    let partial = [None, Some(" Ctrl+K Ctrl+S "), Some("|")];
    let missing = [None, Some(" ")];
    let mut row = GridKeyHints::new(100);
    assert!(row.push_keys("Open", partial, &spacing));
    assert!(!row.push_keys("Move", missing, &spacing));
    assert!(row.visible(100).eq(["Open: Ctrl+K Ctrl+S/|"]));

    let mut row = GridKeyHints::new(100).with_unbound("未绑定");
    assert!(!row.push_keys("Empty", std::iter::empty::<Option<&str>>(), &spacing));
    assert!(row.push_keys("Move", [Some("Up"), None], &spacing));
    assert!(row.push_keys("Open", missing, &spacing));
    assert!(row.visible(100).eq(["Move: Up/未绑定", "Open: 未绑定"]));
}
