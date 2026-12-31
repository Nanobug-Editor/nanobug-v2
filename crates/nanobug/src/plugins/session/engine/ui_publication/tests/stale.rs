//! Exercise real SDK receipts between supervisor ticks, independent of worker timing.
use super::*;
use crate::commands::{Call as HostCall, Source as CommandSource, Target};
use crate::plugins::session::{RegisteredCommand, Surface};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::{fs, io::Write, path::Path};

fn install_publisher(root: &Path, id: &str, command: &str) -> Result<Key> {
    let file = root.join(format!("{id}.zip"));
    let mut zip = zip::ZipWriter::new(fs::File::create(&file)?);
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("nanobug-plugin.toml", options)?;
    write!(
        zip,
        "name='{id}'\nid='{id}'\nversion='1.0.0'\npermissions=['read_document']\n[engines]\nnanobug='*'\n[experiments]\nui_update={CONTRACT:?}\n[[modules]]\nid='main'\nwasm='main.wasm'\ninteractive=true\n[[commands]]\nid='{command}'\ntitle='{command}'\nmodule='main'\n"
    )?;
    zip.start_file("main.wasm", options)?;
    zip.write_all(&fs::read(
        std::env::var_os("NANOBUG_UI_PUBLICATION_WASM")
            .context("build the ui-publication SDK example")?,
    )?)?;
    zip.finish()?;
    let store = InstallStore::new(root.join("profile"));
    let prepared = store.prepare(&file)?;
    let package = store.install(prepared, &BTreeSet::from([Permission::ReadDocument]))?;
    let key = Key {
        namespace: package.release.manifest.identity().namespace(),
        instance: Instance {
            project: 1,
            module: "main".into(),
        },
    };
    Ok(key)
}

fn projects(root: &Path, revision: u64) -> Projects {
    let project = Project {
        id: 1,
        root: root.into(),
        document: Some(Arc::new(DocumentSnapshot {
            opening: 1,
            revision,
            path: Some(root.join("main.txt")),
            text: format!("private-{revision}"),
        })),
        open_documents: Vec::new(),
    };
    (
        Some(1),
        vec![project],
        Default::default(),
        Default::default(),
        Default::default(),
        Default::default(),
    )
}

fn until(engine: &mut Engine, ready: impl Fn(&Engine) -> bool) -> Result<()> {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        engine.tick();
        if ready(engine) {
            return Ok(());
        }
        ensure!(
            Instant::now() < end,
            "publisher did not settle: {:?}",
            engine.view.runtime_status
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn ready(engine: &Engine, key: &Key, revision: u64) -> bool {
    engine
        .view
        .surfaces
        .get(key)
        .is_some_and(|surface| surface.revision == revision)
        && !engine.ui_control_pending(key)
        && engine
            .view
            .runtime_status
            .get(&key.namespace)
            .is_some_and(|status| status.pending == 0)
}

fn send(
    engine: &mut Engine,
    key: &Key,
    event: PluginEvent,
) -> async_channel::Receiver<Result<CallResult, String>> {
    let (reply, answer) = async_channel::bounded(1);
    engine.action(Action::Invoke {
        key: key.clone(),
        event,
        reply: Some(reply),
        timeout: Duration::from_secs(5),
    });
    answer
}

fn state(engine: &mut Engine, key: &Key) -> Result<Value> {
    let answer = send(
        engine,
        key,
        PluginEvent::Command {
            id: "state".into(),
            argument: Value::Null,
        },
    );
    until(engine, |_| !answer.is_empty())?;
    Ok(answer
        .try_recv()?
        .map_err(anyhow::Error::msg)?
        .output
        .service_value
        .unwrap())
}

fn invoke(
    engine: &mut Engine,
    command: &RegisteredCommand,
    call: HostCall,
) -> async_channel::Receiver<Result<CallResult, String>> {
    let (reply, answer) = async_channel::bounded(1);
    let doc = engine.active_document(command.key());
    let call = call.with_target(Target {
        project: Some(1),
        opening: doc.map(|doc| doc.opening),
        revision: doc.map(|doc| doc.revision),
        ..Default::default()
    });
    engine.action(command.invoke(call, json!({}), Value::Null, reply));
    answer
}

fn click() -> PluginEvent {
    PluginEvent::Ui {
        action: "flip".into(),
        argument: json!({}),
    }
}

// Retain the actual paint leases until the SDK receives backpressure.
fn block_publisher(engine: &mut Engine, key: &Key) -> Result<Vec<Surface>> {
    let mut held = Vec::new();
    for revision in 3..=66 {
        held.push(engine.view.surfaces[key].clone());
        let click = send(engine, key, click());
        until(engine, |e| {
            !click.is_empty() && e.view.runtime_status[&key.namespace].pending == 0
        })?;
        click.try_recv()?.map_err(anyhow::Error::msg)?;
        if engine.view.surfaces[key].revision != revision {
            break;
        }
    }
    ensure_busy(engine, key)?;
    Ok(held)
}

fn ensure_busy(engine: &mut Engine, key: &Key) -> Result<()> {
    let last = state(engine, key)?;
    ensure!(matches!(
        serde_json::from_value::<UiReceipt>(last["last"].clone())?,
        UiReceipt::Busy { .. }
    ));
    Ok(())
}

#[test]
#[ignore = "requires the matching runtime and SDK ui-publication WASM"]
fn blocked_command_cannot_cross_a_same_package_reinstall() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let key = install_publisher(root, "publisher", "wrong-opening")?;
    let mut engine = Engine::new(InstallStore::new(root.join("profile")), true);
    engine.projects(projects(root, 1));
    until(&mut engine, |e| ready(e, &key, 2))?;
    let held = block_publisher(&mut engine, &key)?;
    let old = engine.view.registered_commands(1).next().unwrap();
    let generation = engine.view.surfaces[&key].generation;
    let keyboard = || HostCall::user(CommandSource::Keyboard);
    let waiting = invoke(&mut engine, &old, keyboard());
    // The old guest can answer a state query while its registered command still waits.
    ensure_busy(&mut engine, &key)?;
    ensure!(waiting.is_empty() && engine.view.runtime_status[&key.namespace].pending == 1);

    // Replace the worker without changing the archive, grants, project or document.
    let (reply, installed) = async_channel::bounded(1);
    engine.action(Action::InstallZips {
        paths: vec![root.join("publisher.zip")],
        reply,
    });
    until(&mut engine, |_| {
        !installed.is_empty() && !waiting.is_empty()
    })?;
    let installed = installed.try_recv()?;
    ensure!(
        matches!(&installed[..], [item] if item.result.is_ok()),
        "{installed:?}"
    );
    ensure!(waiting.try_recv()?.err().as_deref() == Some("stale_plugin_command"));
    until(&mut engine, |e| ready(e, &key, 2))?;
    ensure!(engine.view.surfaces[&key].generation != generation);
    let current = engine.view.registered_commands(1).next().unwrap();
    ensure!(current.id() == old.id() && current.digest() == old.digest());
    drop(held);
    let retired = invoke(&mut engine, &old, keyboard());
    until(&mut engine, |_| !retired.is_empty())?;
    ensure!(retired.try_recv()?.err().as_deref() == Some("stale_plugin_command"));

    // The example numbers wrong-opening requests from 101. A replay would consume one.
    let fresh = invoke(&mut engine, &current, keyboard());
    until(&mut engine, |e| !fresh.is_empty() && ready(e, &key, 2))?;
    fresh.try_recv()?.map_err(anyhow::Error::msg)?;
    let value = state(&mut engine, &key)?;
    assert_eq!(value["receipts"], 3);
    assert_eq!(value["last"]["id"], 101);
    Ok(())
}

#[test]
#[ignore = "requires the matching runtime and SDK ui-publication WASM"]
fn blocked_publisher_does_not_hold_other_commands_or_survive_uninstall() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let key = install_publisher(root, "blocked", "state")?;
    let other = install_publisher(root, "independent", "state")?;
    let mut engine = Engine::new(InstallStore::new(root.join("profile")), true);
    engine.projects(projects(root, 1));
    until(&mut engine, |e| ready(e, &key, 2) && ready(e, &other, 2))?;
    let held = block_publisher(&mut engine, &key)?;
    let command = |owner: &Key| {
        engine
            .view
            .registered_commands(1)
            .find(|c| c.key() == owner)
            .unwrap()
    };
    let blocked = command(&key);
    let independent = command(&other);
    let keyboard = || HostCall::user(CommandSource::Keyboard);
    let waiting = invoke(&mut engine, &blocked, keyboard());
    let call = keyboard();
    let cancellation = call.cancellation().clone();
    let cancelled = invoke(&mut engine, &blocked, call);
    let action = send(&mut engine, &other, click());
    let result = invoke(&mut engine, &independent, keyboard());
    cancellation.cancel();
    until(&mut engine, |_| {
        !result.is_empty() && !action.is_empty() && !cancelled.is_empty()
    })?;
    action.try_recv()?.map_err(anyhow::Error::msg)?;
    let receipt = result.try_recv()?.map_err(anyhow::Error::msg)?;
    ensure!(receipt.panel.is_none());
    ensure!(receipt.output.service_value.unwrap()["clicks"] == 1);
    ensure!(cancelled.try_recv()?.err().as_deref() == Some("cancelled"));
    ensure!(
        waiting.is_empty(),
        "blocked instance dispatched before the publisher was ready"
    );
    until(&mut engine, |_| !waiting.is_empty())?;
    ensure!(waiting.try_recv()?.err().as_deref() == Some("command_timeout"));

    let batch: Vec<_> = (0..MAX_RUNTIME_CALLS)
        .map(|_| invoke(&mut engine, &blocked, keyboard()))
        .collect();
    let overflow = invoke(&mut engine, &blocked, keyboard());
    ensure!(overflow.try_recv()?.err().as_deref() == Some("Plugin is busy"));
    engine.projects(projects(root, 2));
    until(&mut engine, |_| batch.iter().all(|r| !r.is_empty()))?;
    for answer in batch {
        ensure!(answer.try_recv()?.err().as_deref() == Some("stale_plugin_command"));
    }

    let waiting = invoke(&mut engine, &blocked, keyboard());
    ensure!(waiting.is_empty());
    engine.action(Action::Uninstall(key.namespace.clone()));
    until(&mut engine, |e| {
        !waiting.is_empty() && !e.view.modules.contains_key(&key)
    })?;
    ensure!(waiting.try_recv()?.err().as_deref() == Some("stale_plugin_command"));
    drop(held);
    ensure!(state(&mut engine, &other)?["clicks"] == 1);
    Ok(())
}

#[test]
#[ignore = "requires the matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn registered_command_reopens_a_panel_after_an_unacknowledged_close() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    fs::create_dir(&project)?;
    ensure!(
        std::process::Command::new("git")
            .current_dir(&project)
            .args(["init", "-q", "-b", "main"])
            .status()?
            .success()
    );
    let store = InstallStore::new(temp.path().join("profile"));
    let zip = std::env::var_os("NANOBUG_GIT_PLUGIN_ZIP").context("Git fixture")?;
    let prepared = store.prepare(Path::new(&zip))?;
    let grants = prepared.release.manifest.permissions.clone();
    store.install(prepared, &grants)?;
    let mut engine = Engine::new(store, true);
    engine.projects(projects(&project, 1));
    until(&mut engine, |e| {
        e.view.registered_commands(1).any(|c| {
            c.declaration().id == "open"
                && e.view.surfaces.contains_key(c.key())
                && e.view.runtime_status[&c.key().namespace].pending == 0
        })
    })?;
    let command = engine
        .view
        .registered_commands(1)
        .find(|c| c.declaration().id == "open")
        .unwrap();
    let key = command.key();
    let open =
        |engine: &mut Engine| invoke(engine, &command, HostCall::user(CommandSource::Keyboard));
    let initial = open(&mut engine);
    until(&mut engine, |e| {
        !initial.is_empty() && e.view.runtime_status[&key.namespace].pending == 0
    })?;
    let initial = initial
        .try_recv()?
        .map_err(anyhow::Error::msg)?
        .panel
        .context("initial command")?;
    let surface = &engine.view.surfaces[key];
    let panel = surface.frame.panel.as_ref().context("open panel")?;
    ensure!(!panel.closed);
    let pane = panel.focus.clone().context("focused pane")?;
    // Both inputs reach the supervisor before its next tick can collect the close publication.
    engine.action(Action::PanelAction {
        origin: crate::plugins::session::PanelOrigin::UserInput,
        key: key.clone(),
        generation: surface.generation,
        surface_revision: surface.revision,
        panel_id: panel.id.clone(),
        panel_revision: panel.revision,
        menu: None,
        checkbox: None,
        action: "close".into(),
        argument: json!({"focus":pane}),
        pane,
    });
    let reopen = open(&mut engine);
    until(&mut engine, |e| {
        !reopen.is_empty() && e.view.runtime_status[&key.namespace].pending == 0
    })?;
    let surface = &engine.view.surfaces[key];
    let panel = surface.frame.panel.as_ref().context("reopened panel")?;
    ensure!(!panel.closed && surface.revision > initial.revision);
    let receipt = reopen
        .try_recv()?
        .map_err(anyhow::Error::msg)?
        .panel
        .context("missing reopened panel receipt")?;
    ensure!(
        receipt.generation == initial.generation
            && receipt.id == initial.id
            && receipt.revision > initial.revision
            && receipt.revision <= surface.revision
    );
    Ok(())
}

#[test]
#[ignore = "requires the matching runtime and SDK ui-publication WASM"]
fn superseded_plugin_publication_is_acknowledged_once_without_applying_it() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let key = install_publisher(root, "publisher", "state")?;
    let mut engine = Engine::new(InstallStore::new(root.join("profile")), true);
    engine.projects(projects(root, 1));
    until(&mut engine, |engine| ready(engine, &key, 2))?;
    let initial = engine.view.surfaces[&key].clone();
    assert_eq!(state(&mut engine, &key)?["receipts"], 2);
    let stale = send(&mut engine, &key, click());
    // Only tick() can consume the worker response; this edit therefore always wins.
    engine.projects(projects(root, 2));
    until(&mut engine, |engine| {
        !stale.is_empty() && ready(engine, &key, 2)
    })?;
    assert_eq!(
        stale.try_recv()?.err().as_deref(),
        Some("Plugin result is out of date")
    );
    assert!(Arc::ptr_eq(
        &initial.frame,
        &engine.view.surfaces[&key].frame
    ));
    let value = state(&mut engine, &key)?;
    assert_eq!(
        value["last"],
        serde_json::to_value(UiReceipt::Stale { id: 3 })?
    );
    assert_eq!(value["receipts"], 3);
    assert_eq!(value["sequence"], 2);
    assert!(!value.to_string().contains("private-"));
    let next = send(&mut engine, &key, click());
    until(&mut engine, |engine| {
        !next.is_empty() && ready(engine, &key, 3)
    })?;
    next.try_recv()?.map_err(anyhow::Error::msg)?;
    let latest = state(&mut engine, &key)?;
    assert_eq!(latest["last"]["id"], 4);
    assert_eq!(latest["receipts"], 4);
    assert_eq!(latest["sequence"], 3);
    let panel = engine.view.surfaces[&key].frame.panel.as_ref().unwrap();
    assert!(panel.panes.iter().any(|pane| matches!(&pane.content,
        panel::Content::Buttons { items } if items[0].label == "Clicked 2")));

    // Drop the project while the child is answering, then reuse the project number.
    let channel = &engine.ui_publications[&key];
    let old_session = channel.grant.session;
    let generation = channel.generation;
    let late = Publication {
        transaction: UiTransaction::snapshot(
            5,
            channel.grant.surfaces[0],
            4,
            NodeSpec::new("private-2", NodeKind::Layout),
        ),
        observe_presented: false,
    };
    let _closing = send(&mut engine, &key, click());
    engine.projects(Projects::default());
    until(&mut engine, |engine| {
        !engine.ui_publications.contains_key(&key)
            && !engine.view.surfaces.contains_key(&key)
            && engine
                .lifecycle
                .runtimes
                .get(&key.namespace)
                .is_none_or(|runtime| !runtime.instances.contains_key(&key.instance))
    })?;
    engine.discard_ui(&key, generation, Some(old_session), Some(&late));
    assert!(!engine.ui_publications.contains_key(&key));
    engine.projects(projects(root, 3));
    until(&mut engine, |engine| ready(engine, &key, 2))?;
    let channel = &engine.ui_publications[&key];
    let current_session = channel.grant.session;
    let current_generation = channel.generation;
    assert_ne!(old_session, current_session);
    engine.discard_ui(&key, current_generation, Some(old_session), Some(&late));
    engine.discard_ui(
        &key,
        current_generation + 1,
        Some(current_session),
        Some(&late),
    );
    assert!(!engine.ui_control_pending(&key));
    let reset = state(&mut engine, &key)?;
    assert_eq!(reset["receipts"], 2);
    assert_eq!(reset["clicks"], 0);
    Ok(())
}
