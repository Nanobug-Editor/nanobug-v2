use super::GridShortcut;
use crate::ui::text::LabelStyle;

fn check(shortcut: &GridShortcut<'_>, expected: &str, key: &str, style: LabelStyle) {
    let spans = shortcut.spans();
    assert_eq!(spans.map(|s| s.0).concat(), expected);
    let keys: Vec<_> = spans
        .into_iter()
        .filter(|(s, style)| {
            !s.is_empty() && matches!(style, LabelStyle::Key | LabelStyle::Superscript)
        })
        .collect();
    assert_eq!(keys.len(), 1);
    assert_eq!(keys[0].0, key);
    assert!(keys[0].1 == style);
    assert!(shortcut.matches(&key.to_ascii_lowercase()));
    assert!(shortcut.matches(&key.to_ascii_uppercase()));
    assert!(!shortcut.matches("x"));
}

#[test]
fn command_buttons_render_assigned_and_unbound_shortcuts_without_a_fallback() {
    let key = GridShortcut::assigned_button("✓", Some("Ctrl+F9".to_owned()));
    check(&key, "[✓ Ctrl+F9]", "Ctrl+F9", LabelStyle::Key);
    let empty = GridShortcut::assigned_button("✕", None);
    assert_eq!(empty.spans().map(|s| s.0).concat(), "[✕]");
    assert!(!empty.matches("escape"));
    for (label, title) in [("&Yes", "Yes"), ("是(&Y)", "是")] {
        check(
            &GridShortcut::assigned_label(label, Some("F9")),
            &format!("[{title} F9]"),
            "F9",
            LabelStyle::Key,
        );
        let plain = GridShortcut::assigned_label(label, None);
        assert_eq!(plain.spans().map(|s| s.0).concat(), format!("[{title}]"));
        assert!(!plain.matches("y"));
    }
}

#[test]
fn access_key_uses_one_legend_for_display_and_dispatch() {
    use LabelStyle::{Key, Superscript};
    for (caption, expected, key, style) in [
        ("设置(&S)", "[设置S]", "S", Superscript),
        ("&Settings", "[Settings]", "S", Key),
        ("Apply(&A)", "[Apply]", "A", Key),
        ("Restore(&T)", "[Restore]", "t", Key),
        ("Save &All", "[Save All]", "A", Key),
        ("本地 &ZIP 安装", "[本地 ZIP 安装]", "Z", Key),
        ("范围(&R): 本项目", "[范围R: 本项目]", "R", Superscript),
        ("选项(&3)", "[选项3]", "3", Superscript),
    ] {
        check(
            &GridShortcut::localized_button(caption),
            expected,
            key,
            style,
        );
    }
    check(
        &GridShortcut::numbered("README", 3),
        "README3",
        "3",
        Superscript,
    );
    for caption in ["文件&", "A && B", "R & D", "无(&字)"] {
        let plain = GridShortcut::localized(caption);
        assert_eq!(plain.spans().map(|s| s.0).concat(), caption);
        assert!(!plain.matches(""));
    }
}

#[test]
fn menu_handles_declared_keys_and_legacy_items_without_losing_context() {
    use LabelStyle::{Key, Superscript};
    for (caption, mnemonic, expected, key, style) in [
        ("Open", 'o', "Open", "O", Key),
        ("重命名", 'r', "重命名R", "R", Superscript),
        ("重命名(&R)", 'r', "重命名R", "R", Superscript),
        ("Git 记录(G)", 'g', "Git 记录G", "G", Superscript),
        ("选择", '1', "选择1", "1", Superscript),
    ] {
        check(
            &GridShortcut::menu(caption, Some(mnemonic)),
            expected,
            key,
            style,
        );
    }
    for (caption, expected, key, style) in [
        ("删除(&D)", "删除D", "D", Superscript),
        ("&Delete", "Delete", "D", Key),
        ("范围(&R): 全部", "范围R: 全部", "R", Superscript),
    ] {
        let (label, mnemonic) = GridShortcut::menu_parts(caption);
        check(&GridShortcut::menu(&label, mnemonic), expected, key, style);
    }
    let literal = GridShortcut::menu("R&D (M)", None);
    assert_eq!(literal.spans().map(|s| s.0).concat(), "R&D (M)");
    assert!(!literal.matches("m"));
}
