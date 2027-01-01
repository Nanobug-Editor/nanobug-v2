//! Exercise stale native pagination through the real Session action queue and WASM worker.

use super::*;
use serde_json::{Value, json};

/// A visible invocation counter makes accepted and rejected actions observable without sleeps.
fn package(path: &Path) {
    let response = serde_json::to_string(
        &json!({"message":"calls-0","surface":{"title":"calls-0","panel":{
            "id":"paging","layout":{"type":"pane","id":"list"},
            "panes":[{"id":"list","title":"List","content":{"type":"list",
                "rows":[{"id":"first"},{"id":"last"}],"on_select":"select","on_reach_end":"more"}}],
            "menu":{"title":"Frozen target","items":[{"label":"Choose","action":"choose","argument":{"id":"first"}}]}
        }}}),
    )
    .unwrap();
    let write_counters = response
        .match_indices("calls-0")
        .map(|(index, _)| {
            format!(
                "(i32.store8 (i32.const {}) (global.get $calls))",
                16 + index + 6
            )
        })
        .collect::<String>();
    let escaped = response
        .bytes()
        .map(|byte| format!("\\{byte:02x}"))
        .collect::<String>();
    let pointer = (16_u64 << 32) | response.len() as u64;
    let wasm = wat::parse_str(format!(
        r#"(module
        (memory (export "memory") 20)
        (global $calls (mut i32) (i32.const 48))
        (data (i32.const 16) "{escaped}")
        (func (export "nb_alloc") (param i32) (result i32) i32.const 8192)
        (func (export "nb_run") (param i32 i32) (result i64)
            (global.set $calls (i32.add (global.get $calls) (i32.const 1)))
            {write_counters} i64.const {pointer})
        (func (export "nb_free") (param i32 i32)))"#
    ))
    .unwrap();
    let manifest = format!(
        "name='Pagination Fixture'\nid='paging-test'\nversion='1.0.0'\npermissions=[]\n[engines]\nnanobug='>=0.1.0'\n[experiments]\nnative_panel={:?}\n[[modules]]\nid='workspace'\nwasm='main.wasm'\nrule='detect.js'\ninteractive=true\n",
        nanobug_plugin_sdk::panel::CONTRACT
    );
    let mut zip = ZipWriter::new(File::create(path).unwrap());
    for (name, bytes) in [
        ("nanobug-plugin.toml", manifest.as_bytes()),
        ("main.wasm", wasm.as_slice()),
        ("detect.js", b"return true;".as_slice()),
    ] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
}

fn barrier(session: &Session, key: &Key) -> u8 {
    let (reply, answer) = async_channel::bounded(1);
    session
        .send(Action::Invoke {
            key: key.clone(),
            event: PluginEvent::Ui {
                action: "barrier".into(),
                argument: Value::Null,
            },
            reply: Some(reply),
            timeout: Duration::from_secs(4),
        })
        .unwrap();
    let reply = answer.recv_blocking().unwrap().unwrap();
    let title = reply.output.message;
    wait(session, |view| {
        view.surfaces
            .get(key)
            .is_some_and(|surface| surface.frame.title == title)
    });
    title.as_bytes()[6]
}

#[test]
fn native_pagination_survives_paint_revision_but_rejects_stale_regular_actions() {
    let temp = tempfile::tempdir().unwrap();
    let archive = temp.path().join("paging.zip");
    package(&archive);
    let editor = session(&temp.path().join("profile"), false);
    let project = project(temp.path(), 1);
    editor.projects(Some(1), vec![project]);
    let namespace = install(&editor, archive, "1.0.0");
    let key = key(&namespace, 1);
    wait(&editor, |view| {
        view.modules.get(&key) == Some(&State::Ready)
    });
    editor
        .send(Action::Invoke {
            key: key.clone(),
            event: PluginEvent::Command {
                id: "open".into(),
                argument: Value::Null,
            },
            reply: None,
            timeout: Duration::from_secs(4),
        })
        .unwrap();
    let first = wait(&editor, |view| view.surfaces.contains_key(&key));
    let old = first.surfaces[&key].clone();
    let old_panel = old.frame.panel.as_ref().unwrap();
    let send = |action: &str, argument: Value, generation: u64| {
        editor
            .send(Action::PanelAction {
                origin: nanobug::plugins::session::PanelOrigin::UserInput,
                key: key.clone(),
                generation,
                surface_revision: old.revision,
                panel_id: old_panel.id.clone(),
                panel_revision: old_panel.revision,
                menu: None,
                checkbox: None,
                pane: "list".into(),
                action: action.into(),
                argument,
            })
            .unwrap()
    };
    let before = barrier(&editor, &key);
    send("select", json!({"id":"last"}), old.generation);
    assert_eq!(
        barrier(&editor, &key),
        before + 1,
        "stale ordinary action must never run"
    );
    send("more", json!({"loaded":2,"last_id":"last"}), old.generation);
    let accepted = wait(&editor, |view| {
        view.surfaces
            .get(&key)
            .is_some_and(|surface| surface.frame.title.as_bytes()[6] == before + 2)
    });
    assert_eq!(
        accepted.surfaces[&key].frame.title.as_bytes()[6],
        before + 2
    );
    send(
        "more",
        json!({"loaded":2,"last_id":"wrong-tail"}),
        old.generation,
    );
    send("more", json!({"loaded":1,"last_id":"last"}), old.generation);
    send(
        "more",
        json!({"loaded":2,"last_id":"last"}),
        old.generation + 1,
    );
    assert_eq!(
        barrier(&editor, &key),
        before + 3,
        "different data or worker cannot reuse a pagination request"
    );
}

/// Legacy menu targets may outlive a visual repaint, but never a changed menu or owner.
#[test]
fn unchanged_native_menu_survives_repaint_without_accepting_a_different_target() {
    let temp = tempfile::tempdir().unwrap();
    let archive = temp.path().join("menu.zip");
    package(&archive);
    let editor = session(&temp.path().join("profile"), false);
    editor.projects(Some(1), vec![project(temp.path(), 1)]);
    let namespace = install(&editor, archive, "1.0.0");
    let key = key(&namespace, 1);
    wait(&editor, |view| {
        view.modules.get(&key) == Some(&State::Ready)
    });
    barrier(&editor, &key);
    let old = editor.view().surfaces[&key].clone();
    let old_panel = old.frame.panel.as_ref().unwrap();
    let original = old_panel.menu.clone().unwrap();
    let before = barrier(&editor, &key);
    let send = |menu, generation| {
        editor
            .send(Action::PanelAction {
                origin: nanobug::plugins::session::PanelOrigin::UserInput,
                key: key.clone(),
                generation,
                surface_revision: old.revision,
                panel_id: old_panel.id.clone(),
                panel_revision: old_panel.revision,
                menu: Some(menu),
                checkbox: None,
                pane: "@menu".into(),
                action: "choose".into(),
                argument: json!({"id":"first"}),
            })
            .unwrap()
    };
    send(original.clone(), old.generation);
    assert_eq!(
        barrier(&editor, &key),
        before + 2,
        "unchanged menu action was silently dropped after repaint"
    );
    let mut replaced = original.clone();
    replaced.items[0].argument = json!({"id":"different"});
    send(replaced, old.generation);
    let mut disabled = original.clone();
    disabled.items[0].disabled = true;
    send(disabled, old.generation);
    send(original, old.generation + 1);
    assert_eq!(
        barrier(&editor, &key),
        before + 3,
        "changed menu or owner reused stale action authority"
    );
}
