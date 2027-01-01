//! Native text-field input policy keeps ordinary movement separate from Vim command sequences.

use super::*;

/// A stacked sidebar and its inset footer all border the same first comparison column.
#[test]
fn directional_focus_uses_pane_edges_and_keeps_tab_order_separate() {
    let frame: Panel = serde_json::from_value(json!({
        "id":"comparison", "focus":"files",
        "layout":{"type":"split","axis":"horizontal","children":[
            {"size":{"type":"fixed","value":30},"node":{"type":"split","axis":"vertical","children":[
                {"size":{"type":"flex","value":2},"node":{"type":"pane","id":"files"}},
                {"size":{"type":"flex","value":1},"node":{"type":"pane_with_footer","id":"draft","footer":"buttons","rows":2}}
            ]}},
            {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"new"}},
            {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"old"}}
        ]},
        "panes":[
            {"id":"files","title":"Files","content":{"type":"list","rows":[]}},
            {"id":"draft","title":"Message","content":{"type":"text","document":{"id":"draft","draft":true}}},
            {"id":"buttons","title":"","content":{"type":"buttons","items":[{"label":"Commit","action":"commit"}]}},
            {"id":"new","title":"New","content":{"type":"text","document":{"id":"new","read_only":true}}},
            {"id":"old","title":"Old","content":{"type":"text","document":{"id":"old","read_only":true}}}
        ]
    })).unwrap();
    frame.validate().unwrap();
    let mut panel = NativePanel::new(&frame, 1, "");
    panel.layout(Rect {
        w: 120,
        h: 36,
        ..Default::default()
    });
    let spacing = TextSpacing::new(
        std::sync::Arc::new(gpui::NoopTextSystem::new()),
        gpui::FontId(0),
        16.,
        9.,
    );
    for (token, expected) in [
        ("ctrl-l", "new"),
        ("ctrl-l", "old"),
        ("ctrl-l", "old"),
        ("ctrl-h", "new"),
        ("ctrl-j", "new"),
        ("ctrl-h", "files"),
        ("ctrl-j", "draft"),
        ("ctrl-l", "new"),
        ("ctrl-h", "files"),
        ("ctrl-j", "draft"),
        ("ctrl-j", "buttons"),
        ("ctrl-k", "draft"),
        ("ctrl-k", "files"),
        ("ctrl-k", "files"),
        ("shift-tab", "old"),
        ("tab", "files"),
    ] {
        key(&mut panel, &spacing, token);
        assert_eq!(panel.focus(), expected, "after {token}");
    }
}

/// Tree arrows follow Explorer: open a directory, or fold it/its nearest visible parent.
#[test]
fn tree_arrows_fold_nearest_parent_without_activating_a_file() {
    let frame: Panel = serde_json::from_value(json!({
        "id":"tree", "focus":"files", "layout":{"type":"pane","id":"files"},
        "panes":[{"id":"files","title":"Files","content":{"type":"list", "selected":"src/nested/a.rs",
            "on_select":"select", "on_activate":"open", "rows":[
                {"id":"src","depth":0,"expanded":true},
                {"id":"src/nested","depth":1,"expanded":true},
                {"id":"src/nested/a.rs","depth":2},
                {"id":"other","depth":0,"expanded":false}
            ]}}]
    })).unwrap();
    let mut panel = NativePanel::new(&frame, 1, "");
    panel.layout(Rect {
        w: 40,
        h: 12,
        ..Default::default()
    });
    let spacing = TextSpacing::new(
        std::sync::Arc::new(gpui::NoopTextSystem::new()),
        gpui::FontId(0),
        16.,
        9.,
    );
    assert!(
        key(&mut panel, &spacing, "right").is_empty(),
        "Right must not enter a leaf"
    );
    for token in ["h", "left"] {
        panel.panes.get_mut("files").unwrap().selected = Some("src/nested/a.rs".into());
        let effects = key(&mut panel, &spacing, token);
        assert_eq!(effects.len(), 2, "select parent then collapse it");
        assert!(
            matches!(&effects[0], Effect::Action { action, argument, .. }
            if action == "select" && argument["id"] == "src/nested")
        );
        assert!(
            matches!(&effects[1], Effect::Action { action, argument, .. }
            if action == "open" && argument["id"] == "src/nested")
        );
    }
    assert!(
        key(&mut panel, &spacing, "right").is_empty(),
        "Right keeps an open directory open"
    );
    panel.panes.get_mut("files").unwrap().selected = Some("other".into());
    assert!(
        matches!(key(&mut panel, &spacing, "right").as_slice(), [Effect::Action { action, argument, .. }]
        if action == "open" && argument["id"] == "other")
    );
    assert!(
        key(&mut panel, &spacing, "left").is_empty(),
        "collapsed root has no parent"
    );
}

/// Preparing an explicit checkbox gesture clears the outstanding navigation request.
/// The actual pane and selected row remain the source of truth until another focus move.
#[test]
fn checkbox_key_after_local_focus_keeps_the_selected_control() {
    let frame: Panel = serde_json::from_value(json!({
        "id":"focus", "focus":"draft", "focus_revision":1, "revision":1,
        "layout":{"type":"split","axis":"horizontal","children":[
            {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"files"}},
            {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"draft"}}
        ]},
        "panes":[
            {"id":"files","title":"Files","on_focus":"focus-section","content":{
                "type":"list","selected":"a","rows":[{"id":"a","text":"A","checkbox":"unchecked"}]},
                "bindings":[{"key":"Checkbox","action":"mark"},{"key":"s","action":"mark"}]},
            {"id":"draft","title":"Draft","content":{"type":"label","text":""}}
        ]
    }))
    .unwrap();
    frame.validate().unwrap();
    let mut panel = NativePanel::new(&frame, 1, "");
    panel.layout(Rect {
        w: 50,
        h: 20,
        ..Default::default()
    });
    let spacing = TextSpacing::new(
        std::sync::Arc::new(gpui::NoopTextSystem::new()),
        gpui::FontId(0),
        16.,
        9.,
    );
    key(&mut panel, &spacing, "ctrl-h");
    assert_eq!(panel.focus(), "files");
    let effects = key(&mut panel, &spacing, "s");
    let [
        Effect::Action {
            pane,
            action,
            argument,
        },
    ] = effects.as_slice()
    else {
        panic!("one action")
    };
    panel.prepare_action(pane, action);
    assert!(panel.selected_checkbox(pane, action, argument));
    key(&mut panel, &spacing, "ctrl-l");
    assert!(!panel.selected_checkbox(pane, action, argument));
}

/// A guest may reuse an identifier. Enter must always execute independently, even before j/k.
#[test]
fn checkbox_cursor_never_coalesces_an_activation_with_the_same_callback_name() {
    let frame: Panel = serde_json::from_value(json!({
        "id":"choices","revision":1,"focus":"rows","focus_revision":2,
        "layout":{"type":"pane","id":"rows"},
        "list_snapshots":{"rows":{"revision":3,"retain_rows":false}},
        "panes":[{"id":"rows","title":"Choices","content":{
            "type":"list","selected":"a","on_select":"select","on_activate":"select",
            "rows":[{"id":"a","text":"A","checkbox":"unchecked"},{"id":"b","text":"B","checkbox":"unchecked"}]},
            "bindings":[{"key":"Checkbox","action":"mark"}]}]
    })).unwrap();
    frame.validate().unwrap();
    let mut panel = NativePanel::new(&frame, 1, "");
    panel.layout(Rect {
        w: 50,
        h: 20,
        ..Default::default()
    });
    let spacing = TextSpacing::new(
        std::sync::Arc::new(gpui::NoopTextSystem::new()),
        gpui::FontId(0),
        16.,
        9.,
    );
    let effects = key(&mut panel, &spacing, "enter");
    let [
        Effect::Action {
            pane,
            action,
            argument,
        },
    ] = effects.as_slice()
    else {
        panic!("one activation")
    };
    assert!(
        !panel.checkbox_cursor_report(pane, action, argument),
        "Enter must not be coalesced with the next movement"
    );
}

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
    }))
    .unwrap();
    let mut panel = NativePanel::new(&declaration, 1, "");
    let spacing = TextSpacing::new(
        std::sync::Arc::new(gpui::NoopTextSystem::new()),
        gpui::FontId(0),
        16.,
        9.,
    );
    panel.layout(Rect {
        w: 50,
        h: 20,
        ..Default::default()
    });
    key(&mut panel, &spacing, "tab");
    key(&mut panel, &spacing, "shift-tab");
    assert_eq!(panel.focus(), "a");
    declaration.revision = 2;
    declaration.focus_revision = 2;
    declaration.focus = Some("b".into());
    panel.sync(&declaration, 1, "");
    assert_eq!(
        panel.focus(),
        "a",
        "old acknowledgement stole the newer local focus"
    );
    declaration.revision = 3;
    declaration.focus_revision = 3;
    declaration.focus = Some("a".into());
    panel.sync(&declaration, 1, "");
    assert_eq!(panel.focus(), "a");
    declaration.revision = 4;
    declaration.focus_revision = 4;
    declaration.focus = Some("b".into());
    panel.sync(&declaration, 1, "");
    assert_eq!(
        panel.focus(),
        "a",
        "matching acknowledgement must not reopen a stale focus race"
    );
    panel.prepare_action("a", "open-detail");
    declaration.revision = 5;
    declaration.focus_revision = 5;
    panel.sync(&declaration, 1, "");
    assert_eq!(
        panel.focus(),
        "b",
        "explicit activation must accept its destination focus"
    );
}

/// Build a real editable native pane with enough lines to exercise page movement.
fn fixture(navigation: bool) -> (NativePanel, TextSpacing) {
    let text = (0..100)
        .map(|row| format!("Line {row}: commit explanation"))
        .collect::<Vec<_>>()
        .join("\n");
    let frame: Panel = serde_json::from_value(json!({
        "id":"input", "focus":"text", "on_escape":"back",
        "layout":{"type":"pane","id":"text"},
        "panes":[{"id":"text","title":"Commit","content":{"type":"text","document":{
            "id":"draft", "text":text, "draft":true,
            "normal_mode":if navigation { "navigation" } else { "vim" }
        }}}]
    }))
    .unwrap();
    frame.validate().unwrap();
    let spacing = TextSpacing::new(
        std::sync::Arc::new(gpui::NoopTextSystem::new()),
        gpui::FontId(0),
        16.,
        9.,
    );
    let mut panel = NativePanel::new(&frame, 1, &text);
    panel.layout(Rect {
        w: 50,
        h: 12,
        ..Default::default()
    });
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
    panel.frame.panes[0].bindings =
        vec![serde_json::from_value(json!({"key":"Enter", "action":"enter-work-files"})).unwrap()];
    assert!(
        key(&mut panel, &spacing, "enter")
            .iter()
            .any(|effect| matches!(effect,
        Effect::Action { action, .. } if action == "enter-work-files"))
    );
    key(&mut panel, &spacing, "i");
    let before = panel.editor().unwrap().vim().doc.text.len();
    assert!(
        !key(&mut panel, &spacing, "enter")
            .iter()
            .any(|effect| matches!(effect, Effect::Action { .. }))
    );
    assert_eq!(panel.editor().unwrap().vim().doc.text.len(), before + 1);
    assert!(key(&mut panel, &spacing, "escape").is_empty());
    assert!(
        key(&mut panel, &spacing, "escape")
            .iter()
            .any(|effect| matches!(effect,
        Effect::Action { action, .. } if action == "back"))
    );
}

/// Navigation callbacks stay small even in large documents; text entry and legacy actions still work.
#[test]
fn metadata_close_binding_omits_text_and_preserves_insert_input() {
    let (mut panel, spacing) = fixture(true);
    panel.frame.metadata_actions = vec!["close".into()];
    panel.frame.panes[0].bindings = serde_json::from_value(json!([
        {"key":"q","action":"close"}, {"key":"m","action":"legacy"}
    ]))
    .unwrap();
    let effects = key(&mut panel, &spacing, "q");
    let [
        Effect::Action {
            action, argument, ..
        },
    ] = effects.as_slice()
    else {
        panic!("close callback")
    };
    assert_eq!(action, "close");
    assert!(argument.get("text").is_none());
    assert_eq!(argument["document_id"], "draft");
    assert_eq!(argument["focus"], "text");
    assert!(serde_json::to_vec(argument).unwrap().len() < 256);
    assert!(
        key(&mut panel, &spacing, "m")
            .iter()
            .any(|effect| matches!(effect,
        Effect::Action { argument, .. } if argument.get("text").is_some()))
    );
    key(&mut panel, &spacing, "i");
    assert!(
        !key(&mut panel, &spacing, "q")
            .iter()
            .any(|effect| matches!(effect,
        Effect::Action { action, .. } if action == "close"))
    );
    panel.text("q");
    assert!(panel.editor().unwrap().vim().doc.text.contains('q'));
    key(&mut panel, &spacing, "escape");
    panel.frame.menu = Some(
        serde_json::from_value(json!({"title":"Menu","items":[
            {"label":"&Quit","action":"close"}
        ]}))
        .unwrap(),
    );
    panel.sync_context_menu(&panel.frame.clone());
    let effects = key(&mut panel, &spacing, "q");
    assert!(
        matches!(effects.as_slice(), [Effect::Action { action, argument, .. }]
        if action == "close" && argument.get("text").is_none())
    );
}

/// Numeric prefixes and pending operators cannot turn navigation into edits.
#[test]
fn native_navigation_ignores_counts_and_operators_but_keeps_insertion() {
    let (mut panel, spacing) = fixture(true);
    let original = panel.editor().unwrap().vim().doc.text.clone();
    panel
        .editor_mut()
        .unwrap()
        .edit(|vim, register| vim.key("d", register));
    for token in [
        "1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "d", "d", "x", "r", "s", "g", "g", "q",
        "a", "v",
    ] {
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
    assert_eq!(
        vim.doc.text, original,
        "navigation must not apply an operator"
    );
    key(&mut panel, &spacing, "end");
    assert!(
        panel
            .editor()
            .unwrap()
            .vim()
            .doc
            .location(panel.editor().unwrap().vim().doc.cursor)
            .1
            > 0
    );
    key(&mut panel, &spacing, "home");
    // Explicit region commands take precedence over navigation only in Normal mode.
    panel.frame.panes[0].bindings = ["1", "2", "3", "4"]
        .into_iter()
        .map(|token| {
            serde_json::from_value(
                json!({"key":token, "action":"section", "argument":{"section":token}}),
            )
            .unwrap()
        })
        .collect();
    for token in ["1", "2", "3", "4"] {
        let effects = key(&mut panel, &spacing, token);
        assert!(
            matches!(effects.as_slice(), [Effect::Action { action, argument, .. }]
            if action == "section" && argument["section"] == token)
        );
        let vim = panel.editor().unwrap().vim();
        assert!(!vim.awaiting_key());
        assert_eq!(vim.doc.text, original);
    }
    key(&mut panel, &spacing, "i");
    assert_eq!(panel.editor().unwrap().vim().mode, Mode::Insert);
    for token in ["1", "2", "3", "4"] {
        assert!(
            !key(&mut panel, &spacing, token)
                .iter()
                .any(|effect| matches!(effect, Effect::Action { .. }))
        );
        assert_eq!(panel.focus(), "text");
        assert_eq!(panel.editor().unwrap().vim().mode, Mode::Insert);
    }
    assert!(
        panel
            .text("123中文")
            .iter()
            .any(|effect| matches!(effect, Effect::Draft(text) if text.contains("123中文")))
    );
    assert!(key(&mut panel, &spacing, "escape").is_empty());
    assert_eq!(panel.editor().unwrap().vim().mode, Mode::Normal);
    assert!(
        key(&mut panel, &spacing, "escape")
            .iter()
            .any(|effect| matches!(effect, Effect::Action { action, .. } if action == "back"))
    );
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
        assert_eq!(
            plain.editor().unwrap().vim().doc.cursor,
            reference.editor().unwrap().vim().doc.cursor
        );
    }
    let (mut normal, spacing) = fixture(false);
    key(&mut normal, &spacing, "3");
    assert!(normal.editor().unwrap().vim().awaiting_key());
    key(&mut normal, &spacing, "j");
    let vim = normal.editor().unwrap().vim();
    assert_eq!(vim.doc.location(vim.doc.cursor).0, 3);
}
