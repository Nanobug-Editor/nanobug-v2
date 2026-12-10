//! Native recent-project opening measurements with an isolated copy of saved navigation.

use super::*;
use crate::grid::workspace::native_test;
use anyhow::{Result, ensure};
use gpui::Keystroke;
use nanobug::plugins::session::Options;
use sha2::{Digest, Sha256};
use std::{
    fs,
    time::{Duration, Instant},
};

/// History maintenance must not delay Enter or consume another navigation key while opening.
#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_recent_project_enter_does_not_wait_for_history_lock() -> Result<()> {
    use crate::grid::workspace::projects::WorkspaceTabs;
    use nanobug::file_history::HistoryStore;
    use std::sync::{Arc, mpsc};

    let temp = tempfile::tempdir()?;
    let root = temp.path().join("project");
    fs::create_dir(&root)?;
    let root = root.canonicalize()?;
    let path = root.join("README.md");
    fs::write(&path, "# Original\r\n")?;
    let sessions = temp.path().join("sessions");
    fs::create_dir(&sessions)?;
    let saved = WorkspaceTabs::new(vec![root.clone()]);
    let snapshot: serde_json::Value = serde_json::from_str(&saved.active().ex_session_snapshot()?)?;
    let name = format!(
        "{:x}.json",
        Sha256::digest(root.as_os_str().as_encoded_bytes())
    );
    fs::write(
        sessions.join(name),
        serde_json::to_vec(&snapshot["layout"])?,
    )?;
    let history_root = temp.path().join("history");
    let store = Arc::new(HistoryStore::open(&history_root)?);
    let retained = store.clone();
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("plugins").into_os_string(),
        ],
        temp.path(),
    )?;
    native_test::run_async_visible(
        temp.path().into(),
        options,
        move |ws| ws.file_history.store = Some(retained),
        async move |handle, app| {
            let _keep_temp = temp;
            app.update(|app| {
                handle.update(app, |ws, window, cx| {
                    ws.projects.use_project_session_store(sessions);
                    ws.open_start_tab(window, cx);
                    ws.projects.start_mut().unwrap().picker =
                        Some(Box::new(ProjectPicker::new(&[root.clone()])));
                    ws.sync(window, cx);
                })
            })?;
            let (locked, ready) = mpsc::sync_channel(1);
            let maintenance = std::thread::spawn(move || -> Result<()> {
                let lock = fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .create(true)
                    .truncate(false)
                    .open(history_root.join("history.lock"))?;
                lock.lock()?;
                locked.send(())?;
                std::thread::sleep(Duration::from_millis(800));
                Ok(())
            });
            ready.recv_timeout(Duration::from_secs(2))?;
            let elapsed = app.update(|app| {
                handle.update(app, |ws, window, cx| -> Result<_> {
                    let started = Instant::now();
                    ws.key_down(
                        &KeyDownEvent {
                            keystroke: Keystroke::parse("enter")?,
                            is_held: false,
                            prefer_character_input: false,
                        },
                        window,
                        cx,
                    );
                    ensure!(ws.projects.active().root == root);
                    ws.key_down(
                        &KeyDownEvent {
                            keystroke: Keystroke::parse("j")?,
                            is_held: false,
                            prefer_character_input: false,
                        },
                        window,
                        cx,
                    );
                    Ok(started.elapsed())
                })
            })??;
            // Joining after the measurement also releases the lock before any assertion exits.
            maintenance.join().unwrap()?;
            ensure!(
                elapsed < Duration::from_millis(250),
                "Enter/navigation waited for history: {elapsed:?}"
            );
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                if let Some(entry) = store.list_file(&root, &path)?.first() {
                    ensure!(store.read(entry)? == b"# Original\r\n");
                    break;
                }
                ensure!(
                    Instant::now() < deadline,
                    "opening baseline was not archived"
                );
                app.background_executor()
                    .timer(Duration::from_millis(20))
                    .await;
            }
            Ok(())
        },
    )
}

/// Measure Enter on an existing project without changing its saved Session or plugin profile.
#[test]
#[ignore = "requires Windows renderer and NANOBUG_RECENT_PROJECT_ROOT with a saved Session"]
fn native_recent_project_enter_latency() -> Result<()> {
    let root = fs::canonicalize(
        std::env::var_os("NANOBUG_RECENT_PROJECT_ROOT").expect("NANOBUG_RECENT_PROJECT_ROOT"),
    )?;
    let source = PathBuf::from(
        std::env::var_os("NANOBUG_RECENT_PROJECT_SESSIONS")
            .expect("NANOBUG_RECENT_PROJECT_SESSIONS"),
    );
    let temp = tempfile::tempdir()?;
    let sessions = temp.path().join("sessions");
    fs::create_dir(&sessions)?;
    let name = format!(
        "{:x}.json",
        Sha256::digest(root.as_os_str().as_encoded_bytes())
    );
    fs::copy(source.join(&name), sessions.join(&name))?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("plugins").into_os_string(),
        ],
        temp.path(),
    )?;
    let history = std::env::var_os("NANOBUG_RECENT_PROJECT_HISTORY")
        .map(|_| {
            nanobug::file_history::HistoryStore::open(temp.path().join("history"))
                .map(std::sync::Arc::new)
        })
        .transpose()?;
    native_test::run_async_visible(
        temp.path().into(),
        options,
        move |ws| ws.file_history.store = history,
        async move |handle, app| {
            let _keep_temp = temp;
            app.update(|app| {
                handle.update(app, |ws, window, cx| {
                    ws.projects.use_project_session_store(sessions);
                    ws.open_start_tab(window, cx);
                    ws.projects.start_mut().unwrap().picker =
                        Some(Box::new(ProjectPicker::new(&[root.clone()])));
                    ws.sync(window, cx);
                })
            })?;
            app.background_executor()
                .timer(Duration::from_millis(150))
                .await;
            let dispatch = app.update(|app| {
                handle.update(app, |ws, window, cx| -> Result<_> {
                    let started = Instant::now();
                    ws.key_down(
                        &KeyDownEvent {
                            keystroke: Keystroke::parse("enter")?,
                            is_held: false,
                            prefer_character_input: false,
                        },
                        window,
                        cx,
                    );
                    let elapsed = started.elapsed();
                    ensure!(
                        ws.projects
                            .active_project()
                            .is_some_and(|project| project.root == root)
                    );
                    eprintln!(
                        "RECENT_PROJECT_ENTER dispatch_ms={:.2}",
                        elapsed.as_secs_f64() * 1000.
                    );
                    Ok(elapsed)
                })
            })??;
            app.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            app.update(|app| {
                handle.update(app, |ws, window, _| -> Result<()> {
                    let started = Instant::now();
                    let _ = window.render_to_image()?;
                    eprintln!(
                        "RECENT_PROJECT_ENTER render_ms={:.2} editors={}",
                        started.elapsed().as_secs_f64() * 1000.,
                        ws.projects.active().editors().count()
                    );
                    Ok(())
                })
            })??;
            ensure!(
                dispatch < Duration::from_millis(250),
                "Recent-project Enter blocked for {dispatch:?}"
            );
            Ok(())
        },
    )
}
