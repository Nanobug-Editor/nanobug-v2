use super::*;
use serde_json::json;

fn list() -> panel::Panel {
    serde_json::from_value(json!({
        "id":"tree", "layout":{"type":"pane","id":"files"},
        "focus":"files", "focus_revision":5,
        "list_snapshots":{"files":{"revision":1,"retain_rows":false}},
        "panes":[{"id":"files","title":"Files","content":{
            "type":"list","selected":"a","on_select":"select","rows":[
                {"id":"a","text":"A","checkbox":"unchecked"},
                {"id":"b","text":"B","checkbox":"unchecked"}
            ]},"bindings":[{"key":"Checkbox","action":"mark"},{"key":"s","action":"mark"}]}]
    }))
    .unwrap()
}

fn argument() -> serde_json::Value {
    json!({"pane":"files","focus":"files","focus_revision":5,"rows_revision":1,"selected":"a","id":"a"})
}

fn publish(
    engine: &mut Engine,
    key: &Key,
    publisher: &mut panel::PanelPublisher,
    panel: panel::Panel,
) -> crate::plugins::session::Surface {
    let transaction = publisher.update_current(panel).unwrap().unwrap();
    engine.publish_ui(
        key,
        1,
        Publication {
            transaction,
            observe_presented: false,
        },
        false,
    );
    let queue = &mut engine.ui_publications.get_mut(key).unwrap().controls;
    let notice = queue.next(true).unwrap();
    let Notice::Receipt {
        receipt: ref accepted,
    } = notice
    else {
        panic!()
    };
    assert!(
        matches!(accepted, UiReceipt::Accepted { .. }),
        "{accepted:?}"
    );
    publisher.acknowledge(accepted).unwrap();
    queue.sent(&notice);
    engine.view.surfaces[key].clone()
}

#[test]
fn checkbox_keeps_the_acknowledged_local_cursor_only() {
    let (_dir, mut engine, key, handle) = fixture();
    let mut publisher = panel::PanelPublisher::new(handle);
    let mut frame = list();
    let first = publish(&mut engine, &key, &mut publisher, frame.clone());
    first.publication.as_ref().unwrap().finish();
    let proof = first.displayed_checkbox().unwrap();
    let mut target = argument();
    target["id"] = json!("b");
    target["selected"] = json!("b");
    let event = PluginEvent::Ui {
        action: "select".into(),
        argument: target.clone(),
    };
    let mut changed = target.clone();
    changed["rows_revision"] = json!(9);
    assert!(
        engine
            .checkbox_cursor(&key, first.revision, "files", "select", &changed)
            .is_none()
    );
    assert!(
        engine
            .checkbox_cursor(&key, first.revision, "files", "write", &target)
            .is_none()
    );
    assert!(
        engine
            .checkbox_cursor(&key, first.revision + 1, "files", "select", &target)
            .is_none()
    );
    let cursor = engine
        .checkbox_cursor(&key, first.revision, "files", "select", &target)
        .unwrap();
    engine.ui_request(&key, &event, 7);
    engine.sent_checkbox_cursor(&key, cursor);
    if let panel::Content::List { selected, .. } = &mut frame.panes[0].content {
        *selected = Some("b".into())
    }
    let second = publish(&mut engine, &key, &mut publisher, frame);
    assert!(
        engine.displayed_checkbox(&key, &second, &proof, "files", "mark", &target),
        "the selected row still matches the user's confirmed cursor"
    );
    assert!(!engine.displayed_checkbox(&key, &second, &proof, "files", "mark", &argument()));
    engine.ui_request(&key, &event, 8);
    assert!(!engine.displayed_checkbox(&key, &second, &proof, "files", "mark", &target));
    assert!(
        engine
            .checkbox_cursor(&key, second.revision, "files", "select", &target)
            .is_none(),
        "unrelated calls cannot forge an acknowledged cursor"
    );
}

#[test]
fn displayed_checkbox_survives_one_unrelated_publication_only() {
    let (_dir, mut engine, key, handle) = fixture();
    let mut publisher = panel::PanelPublisher::new(handle);
    let mut paint = |engine: &mut Engine, revision: &str| {
        let mut panel = list();
        panel.hints = revision.into();
        publish(engine, &key, &mut publisher, panel)
    };
    let first = paint(&mut engine, "first");
    let second = paint(&mut engine, "second");
    assert!(first.displayed_checkbox().is_none(), "unpainted frame");
    first.publication.as_ref().unwrap().finish();
    let proof = first.displayed_checkbox().unwrap();
    let valid = |engine: &Engine, arg: &serde_json::Value| {
        engine.displayed_checkbox(
            &key,
            &engine.view.surfaces[&key],
            &proof,
            "files",
            "mark",
            arg,
        )
    };
    assert!(
        valid(&engine, &argument()),
        "same painted checkbox still live"
    );
    let mut other_project = key.clone();
    other_project.instance.project += 1;
    assert!(!engine.displayed_checkbox(
        &other_project,
        &second,
        &proof,
        "files",
        "mark",
        &argument()
    ));
    let mut replaced = second.clone();
    replaced.generation += 1;
    assert!(!engine.displayed_checkbox(&key, &replaced, &proof, "files", "mark", &argument()));
    let mut duplicate = second.clone();
    duplicate.frame = Arc::new((*second.frame).clone());
    assert!(!engine.displayed_checkbox(&key, &duplicate, &proof, "files", "mark", &argument()));
    let grant = &mut engine.ui_publications.get_mut(&key).unwrap().grant;
    let original = grant.surfaces[0].opening;
    grant.surfaces[0].opening += 1;
    assert!(!valid(&engine, &argument()), "different surface opening");
    engine.ui_publications.get_mut(&key).unwrap().grant.surfaces[0].opening = original;
    assert!(valid(&engine, &argument()));
    for (field, value) in [
        ("pane", json!("other")),
        ("id", json!("b")),
        ("selected", json!("b")),
        ("focus_revision", json!(6)),
        ("rows_revision", json!(18)),
        ("extra", json!("write")),
    ] {
        let mut arg = argument();
        arg[field] = value;
        assert!(!valid(&engine, &arg), "{field}");
    }
    assert!(!engine.displayed_checkbox(&key, &second, &proof, "files", "delete", &argument()));
    let third = paint(&mut engine, "third");
    assert!(!valid(&engine, &argument()), "the boundary is one epoch");
    second.publication.as_ref().unwrap().finish();
    let proof = second.displayed_checkbox().unwrap();
    assert!(engine.displayed_checkbox(&key, &third, &proof, "files", "mark", &argument()));
    engine.ui_request(
        &key,
        &PluginEvent::Ui {
            action: "mark".into(),
            argument: argument(),
        },
        42,
    );
    assert!(
        !engine.displayed_checkbox(&key, &third, &proof, "files", "mark", &argument()),
        "second delivery"
    );
}

#[test]
fn delayed_checkbox_refuses_target_and_authority_changes() {
    let old = list();
    let valid =
        |panel: &panel::Panel| same_checkbox(&old, panel, "files", "mark", &argument(), None);
    assert!(valid(&old));
    let mut prior = old.clone();
    prior.focus = Some("other".into());
    let mut accepted = old.clone();
    accepted.focus_revision += 1;
    assert!(same_checkbox(
        &prior,
        &accepted,
        "files",
        "mark",
        &argument(),
        None
    ));
    accepted.focus = Some("another".into());
    assert!(!same_checkbox(
        &prior,
        &accepted,
        "files",
        "mark",
        &argument(),
        None
    ));
    for change in [
        (|p: &mut panel::Panel| p.id = "other".into()) as fn(&mut panel::Panel),
        |p| p.layout = serde_json::from_value(json!({"type":"pane","id":"other"})).unwrap(),
        |p| {
            p.selection_groups.insert("files".into(), "files".into());
        },
        |p| p.closed = true,
        |p| p.focus_revision += 1,
        |p| p.focus = None,
        |p| p.panes[0].bindings[0].action = "other".into(),
        |p| p.panes[0].bindings[0].argument = json!({"dangerous":true}),
        |p| {
            p.action_locks.insert("mark".into(), vec!["files".into()]);
        },
        |p| p.locked_panes.push("files".into()),
        |p| p.list_snapshots.get_mut("files").unwrap().revision += 1,
        |p| {
            if let panel::Content::List { selected, .. } = &mut p.panes[0].content {
                *selected = Some("b".into())
            }
        },
        |p| {
            if let panel::Content::List { rows, .. } = &mut p.panes[0].content {
                rows[0].disabled = true
            }
        },
        |p| {
            if let panel::Content::List { rows, .. } = &mut p.panes[0].content {
                rows[0].text = "other".into()
            }
        },
        |p| {
            if let panel::Content::List { rows, .. } = &mut p.panes[0].content {
                rows[0].checkbox = Some(panel::CheckState::Checked)
            }
        },
        |p| {
            p.row_overlays.insert("files".into(), Default::default());
        },
    ] {
        let mut next = old.clone();
        change(&mut next);
        assert!(!valid(&next));
    }
}
