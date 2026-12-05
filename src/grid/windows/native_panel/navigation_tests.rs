//! Native text-field input policy keeps ordinary movement separate from Vim command sequences.

use super::*;

/// A delayed Tab acknowledgement must not steal focus from the user's subsequent Shift-Tab.
#[test]
fn newer_local_focus_survives_the_previous_focus_reply() {
    let mut declaration: Panel = serde_json::from_value(json!({
        "id":"focus", "focus":"a", "focus_revision":1, "revision":1,
        "layout":{"type":"split","axis":"vertical","children":[
            {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"a"}},
            {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"b"}}
        ]},
        "panes":[
            {"id":"a","title":"A","on_focus":"focus-section","content":{"type":"label","text":""}},
            {"id":"b","title":"B","on_focus":"focus-section","content":{"type":"label","text":""}}
        ]
    })).unwrap();
    let mut panel = NativePanel::new(&declaration, 1, "");
    let spacing = TextSpacing::new(std::sync::Arc::new(gpui::NoopTextSystem::new()), gpui::FontId(0), 16., 9.);
    panel.layout(Rect { w:50, h:20, ..Default::default() });
    key(&mut panel, &spacing, "tab");
    key(&mut panel, &spacing, "shift-tab");
    assert_eq!(panel.focus(), "a");
    declaration.revision = 2;
    declaration.focus_revision = 2;
    declaration.focus = Some("b".into());
    panel.sync(&declaration, 1, "");
    assert_eq!(panel.focus(), "a", "old acknowledgement stole the newer local focus");
    declaration.revision = 3;
    declaration.focus_revision = 3;
    declaration.focus = Some("a".into());
    panel.sync(&declaration, 1, "");
    assert_eq!(panel.focus(), "a");
    declaration.revision = 4;
    declaration.focus_revision = 4;
    declaration.focus = Some("b".into());
    panel.sync(&declaration, 1, "");
    assert_eq!(panel.focus(), "a", "matching acknowledgement must not reopen a stale focus race");
    panel.prepare_action("a", "open-detail");
    declaration.revision = 5;
    declaration.focus_revision = 5;
    panel.sync(&declaration, 1, "");
    assert_eq!(panel.focus(), "b", "explicit activation must accept its destination focus");
}

/// Build a real editable native pane with enough lines to exercise page movement.
fn fixture(navigation: bool) -> (NativePanel, TextSpacing) {
    let text = (0..100).map(|row| format!("Line {row}: commit explanation")).collect::<Vec<_>>().join("\n");
    let frame: Panel = serde_json::from_value(json!({
        "id":"input", "focus":"text", "on_escape":"back",
        "layout":{"type":"pane","id":"text"},
        "panes":[{"id":"text","title":"Commit","content":{"type":"text","document":{
            "id":"draft", "text":text, "draft":true,
            "normal_mode":if navigation { "navigation" } else { "vim" }
        }}}]
    })).unwrap();
    frame.validate().unwrap();
    let spacing = TextSpacing::new(std::sync::Arc::new(gpui::NoopTextSystem::new()), gpui::FontId(0), 16., 9.);
    let mut panel = NativePanel::new(&frame, 1, &text);
    panel.layout(Rect { w: 50, h: 12, ..Default::default() });
    (panel, spacing)
}

/// Send an ordinary platform key through the same native routing as the live panel.
fn key(panel: &mut NativePanel, spacing: &TextSpacing, key: &'static str) -> Vec<Effect> {
    panel.key(&Keystroke::parse(key).unwrap(), spacing, Path::new("."), 0.)
}

/// The commit Enter binding moves inward only in Normal mode; insertion still writes newlines.
#[test]
fn draft_enter_binding_respects_text_entry_and_escape_mode() {
    let (mut panel, spacing) = fixture(true);
    panel.frame.panes[0].bindings = vec![serde_json::from_value(json!({"key":"Enter", "action":"enter-work-files"})).unwrap()];
    assert!(key(&mut panel, &spacing, "enter").iter().any(|effect| matches!(effect,
        Effect::Action { action, .. } if action == "enter-work-files")));
    key(&mut panel, &spacing, "i");
    let before = panel.editor().unwrap().vim().doc.text.len();
    assert!(!key(&mut panel, &spacing, "enter").iter().any(|effect| matches!(effect, Effect::Action { .. })));
    assert_eq!(panel.editor().unwrap().vim().doc.text.len(), before + 1);
    assert!(key(&mut panel, &spacing, "escape").is_empty());
    assert!(key(&mut panel, &spacing, "escape").iter().any(|effect| matches!(effect,
        Effect::Action { action, .. } if action == "back")));
}

/// Numeric prefixes, operators and user remaps cannot turn navigation into edits.
#[test]
fn native_navigation_ignores_counts_and_operators_but_keeps_insertion() {
    let (mut panel, spacing) = fixture(true);
    let original = panel.editor().unwrap().vim().doc.text.clone();
    panel.editor_mut().unwrap().edit(|vim, register| vim.execute_ex_line("nnoremap j dd", register));
    for token in ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "d", "d", "x", "r", "s", "g", "g", "q", "a", "v"] {
        assert!(key(&mut panel, &spacing, token).is_empty());
        let vim = panel.editor().unwrap().vim();
        assert!(!vim.awaiting_key(), "{token} left a command prefix");
        assert_eq!(vim.doc.cursor, 0);
        assert_eq!(vim.mode, Mode::Normal);
        assert_eq!(vim.doc.text, original);
    }
    for token in ["j", "right", "l", "h", "left", "down", "up"] {
        key(&mut panel, &spacing, token);
    }
    let vim = panel.editor().unwrap().vim();
    assert_eq!(vim.doc.location(vim.doc.cursor), (1, 0));
    assert_eq!(vim.doc.text, original, "Normal-mode j mapping must not delete a line");
    key(&mut panel, &spacing, "end");
    assert!(panel.editor().unwrap().vim().doc.location(panel.editor().unwrap().vim().doc.cursor).1 > 0);
    key(&mut panel, &spacing, "home");
    // Explicit region commands take precedence over navigation only in Normal mode.
    panel.frame.panes[0].bindings = ["1", "2", "3", "4"].into_iter().map(|token| {
        serde_json::from_value(json!({"key":token, "action":"section", "argument":{"section":token}})).unwrap()
    }).collect();
    for token in ["1", "2", "3", "4"] {
        let effects = key(&mut panel, &spacing, token);
        assert!(matches!(effects.as_slice(), [Effect::Action { action, argument, .. }]
            if action == "section" && argument["section"] == token));
        let vim = panel.editor().unwrap().vim();
        assert!(!vim.awaiting_key());
        assert_eq!(vim.doc.text, original);
    }
    key(&mut panel, &spacing, "i");
    assert_eq!(panel.editor().unwrap().vim().mode, Mode::Insert);
    for token in ["1", "2", "3", "4"] {
        assert!(!key(&mut panel, &spacing, token).iter().any(|effect| matches!(effect, Effect::Action { .. })));
        assert_eq!(panel.focus(), "text");
        assert_eq!(panel.editor().unwrap().vim().mode, Mode::Insert);
    }
    assert!(panel.text("123中文").iter().any(|effect| matches!(effect, Effect::Draft(text) if text.contains("123中文"))));
    assert!(key(&mut panel, &spacing, "escape").is_empty());
    assert_eq!(panel.editor().unwrap().vim().mode, Mode::Normal);
    assert!(key(&mut panel, &spacing, "escape").iter().any(|effect| matches!(effect, Effect::Action { action, .. } if action == "back")));
}

/// Counts cannot multiply page/half-page movement; other native Vim panes still accept counts.
#[test]
fn native_navigation_paging_is_uncounted_and_default_vim_is_unchanged() {
    for token in ["pagedown", "ctrl-f", "ctrl-d"] {
        let (mut plain, spacing) = fixture(true);
        let (mut prefixed, _) = fixture(true);
        let (mut reference, _) = fixture(false);
        key(&mut prefixed, &spacing, "9");
        key(&mut prefixed, &spacing, "9");
        key(&mut plain, &spacing, token);
        key(&mut prefixed, &spacing, token);
        key(&mut reference, &spacing, token);
        let cursor = plain.editor().unwrap().vim().doc.cursor;
        assert!(cursor > 0, "{token} must move");
        assert_eq!(cursor, prefixed.editor().unwrap().vim().doc.cursor);
        assert_eq!(cursor, reference.editor().unwrap().vim().doc.cursor);
        key(&mut plain, &spacing, "pageup");
        key(&mut reference, &spacing, "pageup");
        // At the first viewport PageUp may retain its row; use the ordinary editor's boundary rule.
        assert_eq!(plain.editor().unwrap().vim().doc.cursor, reference.editor().unwrap().vim().doc.cursor);
    }
    let (mut normal, spacing) = fixture(false);
    key(&mut normal, &spacing, "3");
    assert!(normal.editor().unwrap().vim().awaiting_key());
    key(&mut normal, &spacing, "j");
    let vim = normal.editor().unwrap().vim();
    assert_eq!(vim.doc.location(vim.doc.cursor).0, 3);
}
