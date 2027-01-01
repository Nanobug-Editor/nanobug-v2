//! Legacy declarations must fail before either the public scene or local document changes.

use super::*;
use nanobug_plugin_sdk::{
    GridSurface,
    panel::{Content, Panel},
};
use std::sync::Arc;

fn fixture(generation: u64, revision: u64, text: &str) -> Surface {
    let panel: Panel = serde_json::from_value(serde_json::json!({
        "id":"legacy", "revision":revision, "focus":"text",
        "layout":{"type":"pane","id":"text"},
        "panes":[{"id":"text","title":"Draft","content":{"type":"text","document":{
            "id":"draft", "revision":1, "draft":true
        }}}]
    }))
    .unwrap();
    Surface {
        publication: None,
        generation,
        revision,
        frame: Arc::new(GridSurface {
            panel: Some(panel),
            ..Default::default()
        }),
        drawing: None,
        draft: text.into(),
    }
}

fn attached() -> SurfaceWindow {
    let mut window = SurfaceWindow::default();
    window.attach(
        Key {
            namespace: "legacy".into(),
            instance: Instance {
                project: 1,
                module: "main".into(),
            },
        },
        &fixture(2, 10, "saved"),
        true,
    );
    window
        .native_mut()
        .unwrap()
        .editor_mut()
        .unwrap()
        .edit(|vim, _| {
            vim.doc
                .replace(0..vim.doc.text.len(), "new local draft", true);
            nanobug::vim::Action::None
        });
    window
}

#[test]
fn legacy_publication_rejects_old_instance_and_preserves_draft_on_restart() {
    let mut window = attached();
    window.sync_native(&fixture(1, 11, "obsolete"));
    assert_eq!(
        window.native().unwrap().editor().unwrap().vim().doc.text,
        "new local draft"
    );
    window.sync_native(&fixture(3, 12, "saved"));
    assert_eq!(
        window.native().unwrap().editor().unwrap().vim().doc.text,
        "new local draft"
    );
    window.sync_native(&fixture(3, 11, "old"));
    assert_eq!(window.native().unwrap().frame().revision, 12);
}

#[test]
fn invalid_legacy_publication_does_not_replace_scene_or_consume_its_revision() {
    let mut window = attached();
    let mut invalid = fixture(3, 12, "saved");
    Arc::make_mut(&mut invalid.frame)
        .panel
        .as_mut()
        .unwrap()
        .layout = nanobug_plugin_sdk::panel::Layout::Pane {
        id: "missing".into(),
    };
    window.sync_native(&invalid);
    assert_eq!(window.native().unwrap().frame().revision, 10);
    assert!(window.native_mut().unwrap().take_notice().is_some());
    window.sync_native(&fixture(3, 12, "saved"));
    assert_eq!(window.native().unwrap().frame().revision, 12);
    assert_eq!(
        window.native().unwrap().editor().unwrap().vim().doc.text,
        "new local draft"
    );

    let mut unresolved = fixture(3, 13, "saved");
    let Content::Text { document } = &mut Arc::make_mut(&mut unresolved.frame)
        .panel
        .as_mut()
        .unwrap()
        .panes[0]
        .content
    else {
        panic!()
    };
    document.retain_content = true;
    window.sync_native(&unresolved);
    assert_eq!(window.native().unwrap().frame().revision, 12);
}

#[test]
fn old_document_revision_cannot_acknowledge_or_clear_a_newer_draft() {
    let mut window = attached();
    let mut stale = fixture(2, 11, "saved");
    let Content::Text { document } = &mut Arc::make_mut(&mut stale.frame)
        .panel
        .as_mut()
        .unwrap()
        .panes[0]
        .content
    else {
        panic!()
    };
    document.revision = 0;
    window.sync_native(&stale);
    assert_eq!(window.native().unwrap().frame().revision, 10);
    assert_eq!(
        window.native().unwrap().editor().unwrap().vim().doc.text,
        "new local draft"
    );
}

/// The UI boundary cannot accept a drawing whose package resources were never prepared.
#[test]
fn legacy_canvas_without_prepared_resources_is_rejected_before_publication() {
    let mut window = SurfaceWindow::default();
    let key = Key {
        namespace: "legacy-canvas".into(),
        instance: Instance {
            project: 1,
            module: "main".into(),
        },
    };
    let surface = Surface {
        publication: None,
        generation: 1,
        revision: 1,
        frame: Arc::new(GridSurface {
            title: "legacy text".into(),
            lines: vec!["confirmed".into()],
            ..Default::default()
        }),
        drawing: None,
        draft: "confirmed input".into(),
    };
    window.attach(key, &surface, true);
    let invalid = Surface {
        revision: 2,
        frame: Arc::new(GridSurface {
            canvas: Some(Default::default()),
            ..Default::default()
        }),
        ..surface
    };
    window.sync_native(&invalid);
    assert!(
        window.take_publication_error().is_some(),
        "a Canvas missing prepared resources must be rejected"
    );
    assert_eq!(window.draft, "confirmed input");
    assert_eq!(window.accepted_legacy().unwrap().frame.lines, ["confirmed"]);
}

#[test]
fn invalid_surface_kind_replacement_preserves_the_previous_native_document() {
    let mut window = attached();
    let invalid = Surface {
        publication: None,
        generation: 3,
        revision: 12,
        frame: Arc::new(GridSurface {
            canvas: Some(Default::default()),
            ..Default::default()
        }),
        drawing: None,
        draft: String::new(),
    };
    window.sync_native(&invalid);
    assert!(window.take_publication_error().is_some());
    assert_eq!(
        window.native().unwrap().editor().unwrap().vim().doc.text,
        "new local draft"
    );
    window.sync_native(&fixture(2, 11, "saved"));
    assert_eq!(
        window.native().unwrap().frame().revision,
        11,
        "rejected newer owner did not retire the valid old owner"
    );
}

/// Mouse/keyboard callbacks must refer to the accepted revision even if a newer reply failed.
#[test]
fn rejected_native_reply_cannot_change_the_action_source() {
    let mut window = attached();
    let mut invalid = fixture(3, 12, "saved");
    Arc::make_mut(&mut invalid.frame)
        .panel
        .as_mut()
        .unwrap()
        .layout = nanobug_plugin_sdk::panel::Layout::Pane {
        id: "missing".into(),
    };
    window.sync_native(&invalid);
    assert_eq!(window.accepted_surface().unwrap().generation, 2);
    assert_eq!(window.accepted_surface().unwrap().revision, 10);
}
