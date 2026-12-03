//! Native editing must keep the shared comparison projection bound to the live result text.

use super::*;
use nanobug_plugin_sdk::{
    comparison::{ComparisonPane, three_way},
    panel::TextDocument,
};

/// Build the same three-source/result declaration used by Git and other comparison callers.
fn merge_frame() -> Panel {
    let pane = |id: &str, editable: bool| {
        ComparisonPane::new(
            id,
            id,
            TextDocument {
                id: id.into(),
                text: "head\ntail\n".into(),
                read_only: !editable,
                on_change: editable.then(|| "changed".into()),
                ..Default::default()
            },
        )
    };
    let view = three_way(
        pane("current", false),
        pane("result", true),
        pane("incoming", false),
        "merge",
    );
    Panel {
        id: "comparison-tests".into(),
        revision: 1,
        focus: Some("result".into()),
        layout: view.layout,
        panes: view.panes,
        ..Default::default()
    }
}

/// A confirmed newline becomes visible before any asynchronous guest acknowledgement arrives.
#[test]
fn native_merge_edit_immediately_realigns_all_three_documents() {
    let mut panel = NativePanel::new(&merge_frame(), 1, "");
    panel.editor_mut().unwrap().edit(|vim, _| {
        vim.mode = Mode::Insert;
        nanobug::vim::Action::None
    });
    let effects = panel.text("new\n");
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::Action { action, .. } if action == "changed"))
    );
    assert_eq!(panel.editor().unwrap().vim().doc.text, "new\nhead\ntail\n");
    let rows = |id: &str| match &panel
        .frame()
        .panes
        .iter()
        .find(|pane| pane.id == id)
        .unwrap()
        .content
    {
        Content::Text { document } => document.presentation.rows.clone(),
        _ => unreachable!(),
    };
    assert_eq!(rows("result"), vec![Some(0), Some(1), Some(2), Some(3)]);
    assert_eq!(rows("current"), vec![None, Some(0), Some(1), Some(2)]);
    assert_eq!(rows("incoming"), vec![None, Some(0), Some(1), Some(2)]);
}

/// A late transformation cannot attach old row maps to newer manual text or consume its revision.
#[test]
fn native_merge_stale_reply_keeps_live_text_and_its_projection() {
    let mut frame = merge_frame();
    let mut panel = NativePanel::new(&frame, 1, "");
    panel.editor_mut().unwrap().edit(|vim, _| {
        vim.mode = Mode::Insert;
        nanobug::vim::Action::None
    });
    panel.text("new\n");
    let revision = panel.editor().unwrap().vim().doc.revision;
    frame.revision += 1;
    if let Content::Text { document } = &mut frame
        .panes
        .iter_mut()
        .find(|pane| pane.id == "result")
        .unwrap()
        .content
    {
        document.revision += 1;
        document.expected_revision = Some(0);
    }
    panel.sync(&frame, 1, "");
    assert_eq!(panel.editor().unwrap().vim().doc.text, "new\nhead\ntail\n");
    assert_eq!(panel.editor().unwrap().vim().doc.revision, revision);
    let Content::Text { document } = &panel
        .frame()
        .panes
        .iter()
        .find(|pane| pane.id == "result")
        .unwrap()
        .content
    else {
        unreachable!()
    };
    assert_eq!(
        document.presentation.rows,
        vec![Some(0), Some(1), Some(2), Some(3)]
    );
    assert_eq!(
        panel.panes["result"].document.as_ref().unwrap().1,
        0,
        "rejected guest revisions must remain eligible for a later valid acknowledgement"
    );
}

/// Local projection updates must not impersonate the guest acknowledgement used before save actions.
#[test]
fn native_merge_projection_keeps_published_text_until_guest_acknowledges() {
    let mut frame = merge_frame();
    let mut panel = NativePanel::new(&frame, 1, "");
    panel.editor_mut().unwrap().edit(|vim, _| {
        vim.mode = Mode::Insert;
        nanobug::vim::Action::None
    });
    panel.text("new\n");
    let published = |panel: &NativePanel| match &panel
        .frame()
        .panes
        .iter()
        .find(|pane| pane.id == "result")
        .unwrap()
        .content
    {
        Content::Text { document } => document.text.clone(),
        _ => unreachable!(),
    };
    assert_eq!(
        published(&panel),
        "head\ntail\n",
        "local edits are not guest acknowledgements"
    );
    frame.revision += 1;
    panel.sync(&frame, 1, "");
    assert_eq!(
        published(&panel),
        "head\ntail\n",
        "a stale sync cannot acknowledge local edits either"
    );
    assert_eq!(panel.editor().unwrap().vim().doc.text, "new\nhead\ntail\n");
    frame.revision += 1;
    if let Content::Text { document } = &mut frame
        .panes
        .iter_mut()
        .find(|pane| pane.id == "result")
        .unwrap()
        .content
    {
        document.text = "new\nhead\ntail\n".into();
    }
    panel.sync(&frame, 1, "");
    assert_eq!(published(&panel), "new\nhead\ntail\n");
}
