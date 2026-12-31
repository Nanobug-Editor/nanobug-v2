//! Exercise built-in history through native workspace input without a plugin session.

use super::*;
use crate::grid::workspace::native_test::{self, prepare_project_layout as prepare_layout};
use anyhow::{Context as _, Result, ensure};
use gpui::{
    AppContext, AsyncApp, Context, EntityInputHandler, KeyDownEvent, Keystroke, Window,
    WindowHandle,
};
use nanobug::{file_history::HistorySource, i18n, plugins::session::Options, vim::Mode};

mod browser;
mod loading;
mod menu_wheel;
mod restore;
mod upgrade;

/// Opening history follows the current pane each time, even when other panes target different files.
#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_history_shortcut_follows_focused_file_or_manager_selection() -> Result<()> {
    use crate::grid::windows::file_history::Query;
    use crate::grid::workspace::layout::Focus;

    let temporary = tempfile::tempdir()?;
    let project = temporary.path().join("project");
    let directory = project.join("nested");
    std::fs::create_dir_all(&directory)?;
    let editor_file = project.join("editor.txt");
    let selected_file = directory.join("selected.txt");
    let split_file = project.join("split.txt");
    for file in [&editor_file, &selected_file, &split_file] {
        std::fs::write(file, "saved\n")?;
    }
    // Explorer entries use the project's canonical spelling on Windows.
    let selected_file = selected_file.canonicalize()?;
    let directory = directory.canonicalize()?;
    let store = Arc::new(HistoryStore::open(temporary.path().join("data/history"))?);
    let options = Options::take(
        &mut vec![
            "--plugin-profile".into(),
            temporary.path().join("profile").into_os_string(),
            "--no-plugins".into(),
        ],
        temporary.path(),
    )?;
    native_test::run_async(
        project,
        options,
        move |workspace| workspace.file_history.store = Some(store),
        async move |handle, app| {
            let _keep_temporary = temporary;
            prepare_layout(handle, app).await?;
            app.update(|app| {
                handle.update(app, |workspace, window, cx| -> Result<()> {
                    workspace.open(editor_file.clone(), window, cx);
                    let first_pane = workspace.projects.active().active_editor_id();
                    ensure!(workspace.projects.active_mut().manager.as_mut().context("manager")?
                        .reveal_path(&selected_file)?);

                    // A different tree selection must not override the focused editor's file.
                    for key in ["space", "f", "h"] { press(workspace, key, window, cx)?; }
                    ensure!(matches!(workspace.file_history.window.as_ref().context("editor history")?.query(),
                        Query::File(path) if path.canonicalize()? == editor_file.canonicalize()?),
                        "editor history used the manager selection");
                    press(workspace, "escape", window, cx)?;

                    // Opening from Explorer uses its selection, without opening that file in an editor.
                    workspace.projects.active_mut().focus_pane(Focus::Manager);
                    workspace.sync(window, cx);
                    for key in ["space", "f", "h"] { press(workspace, key, window, cx)?; }
                    ensure!(matches!(workspace.file_history.window.as_ref().context("selected file history")?.query(),
                        Query::File(path) if path.canonicalize()? == selected_file.canonicalize()?),
                        "manager file history used the active editor");
                    press(workspace, "escape", window, cx)?;
                    ensure!(workspace.projects.active().editor.vim().doc.path.as_ref()
                        .context("editor path")?.canonicalize()? == editor_file.canonicalize()?);

                    ensure!(workspace.projects.active_mut().manager.as_mut().context("manager")?
                        .reveal_path(&directory)?);
                    for key in ["space", "f", "h"] { press(workspace, key, window, cx)?; }
                    ensure!(matches!(workspace.file_history.window.as_ref().context("directory history")?.query(),
                        Query::Directory(path) if path.canonicalize()? == directory.canonicalize()?),
                        "manager folder history did not use the newly selected directory");
                    press(workspace, "escape", window, cx)?;

                    // A newly focused split and the original split each retain their own default file.
                    workspace.projects.active_mut().focus_pane(Focus::Editor);
                    workspace.sync(window, cx);
                    workspace.open_editor_split_at(false, true,
                        crate::grid::workspace::projects::SplitDocument::File(split_file.clone(), None),
                        None, window, cx);
                    ensure!(workspace.projects.active().active_editor_id() != first_pane,
                        "split did not open: {}", workspace.projects.active().status);
                    for key in ["space", "f", "h"] { press(workspace, key, window, cx)?; }
                    ensure!(matches!(workspace.file_history.window.as_ref().context("split history")?.query(),
                        Query::File(path) if path.canonicalize()? == split_file.canonicalize()?),
                        "history used the previous split's file");
                    press(workspace, "escape", window, cx)?;
                    ensure!(workspace.focus_editor_pane(first_pane, window, cx));
                    for key in ["space", "f", "h"] { press(workspace, key, window, cx)?; }
                    ensure!(matches!(workspace.file_history.window.as_ref().context("original split history")?.query(),
                        Query::File(path) if path.canonicalize()? == editor_file.canonicalize()?),
                        "history retained the previous opening's target");
                    press(workspace, "escape", window, cx)?;
                    Ok(())
                })?
            })
        },
    )
}

fn check_list_scroll(
    ws: &mut Workspace,
    w: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    settle_history(ws, w, cx)?;
    let panel = ws.native_overlay().context("history")?;
    let area = panel.pane_area("history").context("list")?;
    let explorer = panel.list_navigation("explorer");
    let editor = ws.projects.active().editor.buffer().scroll.y().target();
    let position = ws.metrics.at(area.x as f32 + 3., area.y as f32 + 3.);
    let mut previous = 0;
    for delta in [-3., -4., 2., -500., -9., 500., 2.] {
        ws.scroll(
            &gpui::ScrollEvent {
                position,
                delta: gpui::ScrollDelta::Lines(gpui::point(0., delta)),
                ..Default::default()
            },
            w,
            cx,
        );
        let panel = ws.native_overlay().context("history")?;
        let (_, position, target) = panel.list_navigation("history").context("history scroll")?;
        if delta == -9. || delta == 2. && previous == 0 {
            ensure!(target == previous, "wheel leaked at boundary");
        } else if delta < 0. {
            ensure!(
                target > previous,
                "wheel did not advance {previous} -> {target}"
            );
        } else {
            ensure!(
                target < previous,
                "reversal did not move {previous} -> {target}"
            );
        }
        if delta == -500. {
            ensure!(
                target > 40 && target < 80 && position < target as f32,
                "expected animation near the end"
            );
        }
        previous = target;
        ensure!(panel.list_navigation("explorer").map(|v| v.2) == explorer.as_ref().map(|v| v.2));
        ensure!(ws.projects.active().editor.buffer().scroll.y().target() == editor);
    }
    ensure!(previous == 0);
    Ok(())
}

/// Exercise the actual activity, menu and comparison routes with a nontrivial index.
#[test]
#[ignore = "requires Windows DirectWrite and DirectX on a local disk"]
fn native_file_history_browser_latency() -> Result<()> {
    use crate::grid::windows::file_history::Query;
    use nanobug::file_history::{ChangeInput, ChangeSetInput};
    use std::time::{Duration, Instant};

    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    std::fs::create_dir_all(project.join("src"))?;
    let file = project.join("src/file0.rs");
    std::fs::write(&file, "current\n")?;
    let store = Arc::new(HistoryStore::open(temp.path().join("history"))?);
    store.commit(ChangeSetInput {
        scope: project.clone(),
        source: HistorySource::Saved,
        label: None,
        timestamp_ms: None,
        changes: (0..200)
            .map(|i| ChangeInput::snapshot(project.join(format!("src/file{i}.rs")), b"old\n"))
            .collect(),
    })?;
    store.prune()?;
    let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
    native_test::run_async(
        project,
        options,
        |ws| ws.file_history.store = None,
        async move |handle, app| {
            let _temp = temp;
            prepare_layout(handle, app).await?;
            handle.update(app, |ws, window, cx| -> Result<()> {
                ws.open(file.clone(), window, cx);
                // Keep the 200-file fixture stable. An opening baseline would otherwise
                // race the browser and measure a background write in the first sample.
                ws.file_history.store = Some(store.clone());
                let selected = file.canonicalize()?;
                ensure!(ws.projects.active_mut().manager.as_mut().context("manager")?.reveal_path(&selected)?);
                let start = Instant::now();
                ws.click_activity_for_test(1, window, cx)?;
                settle_history(ws, window, cx)?;
                ensure!(matches!(ws.file_history.window.as_ref().context("list")?.query(), Query::File(_)));
                let list = start.elapsed();
                let now = Instant::now();
                for key in ["m", "k"] {
                    press(ws, key, window, cx)?;
                }
                ws.replace_text_in_range(None, "milestone", window, cx);
                press(ws, "enter", window, cx)?;
                let label = now.elapsed();
                let now = Instant::now();
                for key in ["end", "enter"] {
                    press(ws, key, window, cx)?;
                }
                ensure!(ws.file_history.window.as_ref().context("preview")?.comparison().is_some());
                let compare = now.elapsed();
                let now = Instant::now();
                for key in ["r", "y"] {
                    press(ws, key, window, cx)?;
                }
                ensure!(ws.file_history.window.is_none());
                ensure!(ws.projects.active().editor.vim().doc.file_bytes() == b"old\n");
                let restore = now.elapsed();
                let now = Instant::now();
                ws.click_activity_for_test(1, window, cx)?;
                settle_history(ws, window, cx)?;
                for key in ["m", "d"] {
                    press(ws, key, window, cx)?;
                }
                ensure!(matches!(ws.file_history.window.as_ref().context("directory")?.query(), Query::Directory(_)));
                for key in ["m", "p"] {
                    press(ws, key, window, cx)?;
                }
                ensure!(matches!(ws.file_history.window.as_ref().context("project")?.query(), Query::Project));
                let scopes = now.elapsed();
                let total = start.elapsed();
                // The same metadata is still live. Filtering and re-opening a preview get
                // their own samples and do not inflate the original end-to-end measurement.
                let now = Instant::now();
                press(ws, "/", window, cx)?;
                ws.replace_text_in_range(None, "milestone", window, cx);
                press(ws, "enter", window, cx)?;
                ensure!(browser::rows(ws, "history")? == 1);
                let filter = now.elapsed();
                let now = Instant::now();
                press(ws, "enter", window, cx)?;
                ensure!(ws.file_history.window.as_ref().and_then(|h| h.comparison()).is_some());
                let first = now.elapsed();
                press(ws, "escape", window, cx)?;
                let now = Instant::now();
                press(ws, "enter", window, cx)?;
                ensure!(ws.file_history.window.as_ref().and_then(|h| h.comparison()).is_some());
                let repeated = now.elapsed();
                eprintln!("filter={filter:?} filtered-preview={first:?} repeat-preview={repeated:?}");
                eprintln!("list={list:?} label={label:?} compare={compare:?} restore={restore:?} reopen+scopes={scopes:?} total={total:?}");
                ensure!(total < Duration::from_secs(1), "history input stalled for {total:?}");
                let store = ws.file_history.store.as_ref().context("history store")?;
                let entries = store.list_file(&ws.projects.active().root, &file)?;
                ensure!(entries.iter().any(|entry| entry.label.as_deref() == Some("milestone")));
                ensure!(entries.iter().any(|entry| entry.source == HistorySource::BeforeRestore));
                Ok(())
            })?
        },
    )
}

/// Dispatch `key` through the same workspace entry used by real keyboard input.
fn press(
    workspace: &mut Workspace,
    key: &'static str,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    settle_history(workspace, window, cx)?;
    raw_key(workspace, key, window, cx)?;
    settle_history(workspace, window, cx)?;
    check_history_panel(workspace)
}

/// Synchronous event sequences run inside a single GPUI update. Drain the real worker's
/// reply through the production delivery method before dispatching the next user action.
/// Lock and cancellation tests instead run the event loop and dispatch without waiting.
fn settle_history(
    ws: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    let start = std::time::Instant::now();
    while let Some(reply) = ws.file_history.reads.pending.clone() {
        match reply.try_recv() {
            Ok(result) => ws.deliver_history(&reply, result, window, cx),
            Err(async_channel::TryRecvError::Empty) => {
                ensure!(
                    start.elapsed() < std::time::Duration::from_secs(8),
                    "history read timed out"
                );
                std::thread::sleep(std::time::Duration::from_micros(100));
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

fn raw_key(
    workspace: &mut Workspace,
    key: &'static str,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    workspace.key_down(
        &KeyDownEvent {
            keystroke: Keystroke::parse(key)?,
            is_held: false,
            prefer_character_input: false,
        },
        window,
        cx,
    );
    Ok(())
}

fn check_history_panel(workspace: &Workspace) -> Result<()> {
    if let Some(history) = &workspace.file_history.window {
        let frame = history.snapshot();
        frame.validate().map_err(anyhow::Error::msg)?;
        if let Some(menu) = &frame.menu {
            check_buttons(&menu.items)?;
        }
        for pane in &frame.panes {
            if let nanobug_plugin_sdk::panel::Content::Buttons { items } = &pane.content {
                check_buttons(items)?;
            }
        }
    }
    Ok(())
}

/// Check the localized labels with the same parser used for key dispatch and painting.
fn check_buttons(items: &[nanobug_plugin_sdk::panel::MenuItem]) -> Result<()> {
    use crate::ui::components::grid_shortcut::GridShortcut;
    for letter in b'a'..=b'z' {
        let key = char::from(letter).to_string();
        ensure!(
            items
                .iter()
                .filter(|item| GridShortcut::localized_button(&item.label).matches(&key))
                .count()
                <= 1,
            "duplicate history button mnemonic {key}"
        );
    }
    for item in items {
        let parsed = GridShortcut::localized_button(&item.label);
        let expected = match i18n::locale() {
            i18n::Locale::English => crate::ui::text::LabelStyle::Key,
            i18n::Locale::SimplifiedChinese => crate::ui::text::LabelStyle::Superscript,
        };
        ensure!(
            parsed
                .spans()
                .iter()
                .filter(|(text, style)| !text.is_empty() && *style == expected)
                .count()
                == 1,
            "missing history access key on {}",
            item.label
        );
    }
    Ok(())
}

/// A deeply scrolled revision list and distinct same-path drafts keep their original owners.
#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_history_retains_list_and_targets_own_project_buffer() -> Result<()> {
    let temporary = tempfile::tempdir()?;
    let first = temporary.path().join("first");
    let second = temporary.path().join("second");
    std::fs::create_dir(&first)?;
    std::fs::create_dir(&second)?;
    let file = first.join("shared.txt");
    std::fs::write(&file, "disk\n")?;
    let store = Arc::new(HistoryStore::open(temporary.path().join("data/history"))?);
    for index in 0..80 {
        store.capture(
            &second,
            &file,
            format!("revision-{index}\n").as_bytes(),
            HistorySource::ManualLabel,
            Some(&format!("version-{index}")),
        )?;
    }
    let options = Options::take(
        &mut vec![
            "--plugin-profile".into(),
            temporary.path().join("profile").into_os_string(),
            "--no-plugins".into(),
        ],
        temporary.path(),
    )?;
    native_test::run_async(
        first,
        options,
        move |workspace| {
            workspace.file_history.store = Some(store);
        },
        async move |handle, app| {
            let _keep_temporary = temporary;
            prepare_layout(handle, app).await?;
            app.update(|app| {
                handle.update(app, |workspace, window, cx| -> Result<()> {
                    workspace.open(file.clone(), window, cx);
                    workspace
                        .projects
                        .active_mut()
                        .editor
                        .restore_history_bytes(b"first dirty\n")?;
                    let first_owner = workspace.projects.active().plugin_scope;
                    let first_buffer = workspace.projects.active().editor.vim().doc.buffer_number();
                    let (tab, _) = workspace.projects.add(second, None);
                    workspace.projects.select(tab);
                    workspace
                        .projects
                        .active_mut()
                        .open_editor_file(file.clone(), 0.)?;
                    workspace
                        .projects
                        .active_mut()
                        .editor
                        .restore_history_bytes(b"second dirty\n")?;
                    let second_owner = workspace.projects.active().plugin_scope;
                    let second_buffer =
                        workspace.projects.active().editor.vim().doc.buffer_number();
                    ensure!(first_buffer != second_buffer);
                    workspace.sync(window, cx);
                    workspace.open_file_history(window, cx);
                    check_list_scroll(workspace, window, cx)?;
                    press(workspace, "end", window, cx)?;
                    for _ in 0..6 {
                        press(workspace, "k", window, cx)?;
                    }
                    let before = workspace
                        .native_overlay()
                        .context("history panel")?
                        .list_navigation("history")
                        .context("list")?;
                    ensure!(
                        before.2 > 20,
                        "fixture did not scroll the real revision list"
                    );
                    press(workspace, "enter", window, cx)?;
                    let detail = workspace
                        .file_history
                        .window
                        .as_ref()
                        .context("history")?
                        .comparison()
                        .context("detail")?;
                    ensure!(
                        detail.current == b"second dirty\n",
                        "preview read another project's draft or disk"
                    );
                    let restored = detail.bytes.clone();
                    ensure!(detail.buffer == Some(second_buffer));
                    press(workspace, "escape", window, cx)?;
                    workspace.sync_native_plugin_panel();
                    let after = workspace
                        .native_overlay()
                        .context("history panel")?
                        .list_navigation("history")
                        .context("list")?;
                    ensure!(
                        before.0 == after.0 && before.2 == after.2,
                        "return changed list selection or scroll target: {before:?} -> {after:?}"
                    );
                    ensure!(after.1 >= before.1, "return reset the animated viewport");
                    press(workspace, "enter", window, cx)?;
                    press(workspace, "r", window, cx)?;
                    press(workspace, "y", window, cx)?;
                    ensure!(workspace.file_history.window.is_none());
                    ensure!(workspace.projects.active().plugin_scope == second_owner);
                    ensure!(
                        workspace.projects.active().editor.vim().doc.buffer_number()
                            == second_buffer
                    );
                    ensure!(workspace.projects.active().editor.vim().doc.file_bytes() == *restored);
                    ensure!(
                        workspace
                            .projects
                            .ordered()
                            .find(|project| project.plugin_scope == first_owner)
                            .context("first owner")?
                            .session_buffer(first_buffer)
                            .context("first buffer")?
                            .vim
                            .doc
                            .text
                            == "first dirty\n"
                    );
                    ensure!(std::fs::read(&file)? == b"disk\n");
                    // Delete the backing file while retaining this loaded draft; restoration must
                    // accept normalized and verbatim paths and still apply to the pinned buffer.
                    std::fs::remove_file(&file)?;
                    workspace.open_file_history(window, cx);
                    press(workspace, "end", window, cx)?;
                    press(workspace, "enter", window, cx)?;
                    let deleted_version = workspace
                        .file_history
                        .window
                        .as_ref()
                        .context("deleted history")?
                        .comparison()
                        .context("deleted comparison")?
                        .bytes
                        .clone();
                    press(workspace, "r", window, cx)?;
                    press(workspace, "y", window, cx)?;
                    ensure!(workspace.file_history.window.is_none());
                    ensure!(std::fs::read(&file)? == *deleted_version);
                    ensure!(
                        workspace.projects.active().editor.vim().doc.buffer_number()
                            == second_buffer
                    );
                    let oversized = workspace
                        .projects
                        .active()
                        .root
                        .join("oversized-deleted.txt");
                    workspace.open_file_history(window, cx);
                    workspace
                        .file_history
                        .store
                        .as_ref()
                        .context("store")?
                        .capture(
                            &workspace.projects.active().root,
                            &oversized,
                            &vec![b'a'; nanobug::document::MAX_FILE_BYTES + 1],
                            HistorySource::ManualLabel,
                            Some("oversized snapshot"),
                        )?;
                    press(workspace, "m", window, cx)?;
                    press(workspace, "p", window, cx)?;
                    press(workspace, "home", window, cx)?;
                    press(workspace, "enter", window, cx)?;
                    ensure!(
                        workspace
                            .file_history
                            .window
                            .as_ref()
                            .context("oversized history")?
                            .comparison()
                            .is_none(),
                        "oversized snapshot was loaded for restoration"
                    );
                    ensure!(
                        !oversized.exists(),
                        "rejected snapshot created a deleted target"
                    );
                    press(workspace, "escape", window, cx)?;
                    let external = workspace
                        .projects
                        .active()
                        .root
                        .join("oversized-external.txt");
                    std::fs::File::create(&external)?
                        .set_len(nanobug::document::MAX_FILE_BYTES as u64 + 1)?;
                    workspace.open_file_history(window, cx);
                    workspace
                        .file_history
                        .store
                        .as_ref()
                        .context("store")?
                        .capture(
                            &workspace.projects.active().root,
                            &external,
                            b"small history\n",
                            HistorySource::ManualLabel,
                            Some("oversized external"),
                        )?;
                    press(workspace, "m", window, cx)?;
                    press(workspace, "p", window, cx)?;
                    press(workspace, "home", window, cx)?;
                    press(workspace, "enter", window, cx)?;
                    ensure!(
                        workspace
                            .file_history
                            .window
                            .as_ref()
                            .context("external history")?
                            .comparison()
                            .is_none(),
                        "oversized disk contents were loaded"
                    );
                    ensure!(
                        std::fs::metadata(&external)?.len()
                            == nanobug::document::MAX_FILE_BYTES as u64 + 1
                    );
                    Ok(())
                })?
            })
        },
    )
}

/// Opening, searching, cancelling and restoring history must never leak input to the covered editor.
#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_history_routes_search_restore_and_back_without_a_plugin() -> Result<()> {
    let temporary = tempfile::tempdir()?;
    let project = temporary.path().join("project");
    std::fs::create_dir(&project)?;
    let directory = project.join("nested");
    std::fs::create_dir(&directory)?;
    let file = project.join("history.txt");
    let original_file = project.join("before-rename.txt");
    let current = "first\n中文\nlast\n";
    let old = "first\nold\nlast\n";
    std::fs::write(&original_file, current)?;
    let store = Arc::new(HistoryStore::open(temporary.path().join("data/history"))?);
    store.capture(
        &project,
        &original_file,
        old.as_bytes(),
        HistorySource::Baseline,
        None,
    )?;
    std::fs::rename(&original_file, &file)?;
    store.record_move(
        &project,
        &original_file,
        &file,
        current.as_bytes(),
        HistorySource::FileOperation,
        None,
    )?;
    let options = Options::take(
        &mut vec![
            "--plugin-profile".into(),
            temporary.path().join("profile").into_os_string(),
            "--no-plugins".into(),
        ],
        temporary.path(),
    )?;
    native_test::run_async(
        project,
        options,
        move |workspace| {
            workspace.file_history.store = Some(store);
        },
        async move |handle, app| {
            let _keep_temporary = temporary;
            prepare_layout(handle, app).await?;
            app.update(|app| {
                handle.update(app, |workspace, window, cx| -> Result<()> {
                    press(workspace, "space", window, cx)?;
                    press(workspace, "f", window, cx)?;
                    press(workspace, "h", window, cx)?;
                    ensure!(
                        workspace
                            .file_history
                            .window
                            .as_ref()
                            .is_some_and(|history| matches!(
                                history.query(),
                                crate::grid::windows::file_history::Query::Project
                            )),
                        "project history requires an open file"
                    );
                    press(workspace, "end", window, cx)?;
                    std::fs::remove_file(&file)?;
                    press(workspace, "m", window, cx)?;
                    press(workspace, "k", window, cx)?;
                    workspace.replace_text_in_range(None, "missing-label", window, cx);
                    press(workspace, "enter", window, cx)?;
                    ensure!(workspace.file_history.window.as_ref().context("missing label")?.snapshot().id == "builtin-file-history-label", "a missing unopened file was checkpointed as empty");
                    let entries = workspace.file_history.store.as_ref().context("store")?.list_file(&workspace.projects.active().root, &file)?;
                    ensure!(!entries.iter().any(|entry| entry.label.as_deref() == Some("missing-label")));
                    press(workspace, "escape", window, cx)?;
                    std::fs::write(&file, current)?;
                    press(workspace, "m", window, cx)?;
                    press(workspace, "k", window, cx)?;
                    workspace.replace_text_in_range(None, "rename-checkpoint", window, cx);
                    press(workspace, "enter", window, cx)?;
                    {
                        let store = workspace.file_history.store.as_ref().context("store")?;
                        let entries = store.list_file(&workspace.projects.active().root, &file)?;
                        let label = entries.iter().find(|entry| entry.label.as_deref() == Some("rename-checkpoint")).context("renamed checkpoint")?;
                        ensure!(store.read(label)? == current.as_bytes());
                        ensure!(label.path.file_name() == file.file_name());
                    }
                    ensure!(!original_file.exists(), "checkpoint recreated the obsolete filename");
                    press(workspace, "end", window, cx)?;
                    press(workspace, "enter", window, cx)?;
                    let comparison = workspace.file_history.window.as_ref().context("project history")?.comparison().context("project comparison")?;
                    ensure!(comparison.entry.path.file_name() == original_file.file_name());
                    ensure!(comparison.path.file_name() == file.file_name(), "project history used the obsolete file name");
                    ensure!(comparison.current == current.as_bytes());
                    press(workspace, "escape", window, cx)?;
                    press(workspace, "escape", window, cx)?;
                    let directory = workspace.projects.active().root.join("nested");
                    {
                        let project = workspace.projects.active_mut();
                        ensure!(project.manager.as_mut().context("manager")?.reveal_path(&directory)?);
                        project.focus_pane(crate::grid::workspace::layout::Focus::Manager);
                    }
                    workspace.open_file_history(window, cx);
                    ensure!(workspace.file_history.window.as_ref().is_some_and(|history| matches!(history.query(), crate::grid::windows::file_history::Query::Directory(path) if path == directory)), "manager directory was not used as history scope");
                    press(workspace, "escape", window, cx)?;
                    workspace.open(file.clone(), window, cx);
                    workspace.open_file_history(window, cx);
                    ensure!(
                        workspace.file_history.window.is_some(),
                        "history did not open"
                    );
                    ensure!(
                        !workspace.plugins.owns_input(),
                        "history incorrectly requires plugin ownership"
                    );
                    ensure!(workspace.plugin_surface_area() == Some(workspace.layout.visible_region(workspace.layout.pane_area())));
                    ensure!(
                        !workspace.accepts_text_input(window, cx),
                        "list browsing must disable IME"
                    );

                    press(workspace, "end", window, cx)?;
                    press(workspace, "enter", window, cx)?;
                    ensure!(
                        workspace
                            .file_history
                            .window
                            .as_ref()
                            .is_some_and(|history| history.comparison().is_some())
                    );
                    ensure!(workspace.native_overlay().context("comparison")?.focus() == "current");
                    press(workspace, "i", window, cx)?;
                    ensure!(
                        !workspace.accepts_text_input(window, cx),
                        "comparison source became editable"
                    );
                    ensure!(
                        workspace
                            .native_overlay()
                            .and_then(|panel| panel.editor())
                            .context("current editor")?
                            .vim()
                            .doc
                            .text
                            == current
                    );

                    press(workspace, "/", window, cx)?;
                    ensure!(
                        workspace.accepts_text_input(window, cx),
                        "read-only search must accept native text"
                    );
                    workspace.replace_and_mark_text_in_range(None, "zhong", Some(5..5), window, cx);
                    ensure!(workspace.marked_text_range(window, cx) == Some(0..5));
                    workspace.replace_text_in_range(None, "中文", window, cx);
                    ensure!(workspace.marked_text_range(window, cx).is_none());
                    ensure!(
                        workspace
                            .native_overlay()
                            .and_then(|panel| panel.editor())
                            .context("search editor")?
                            .command_text()
                            .contains("中文")
                    );
                    press(workspace, "escape", window, cx)?;
                    ensure!(
                        !workspace.accepts_text_input(window, cx),
                        "leaving search must disable native text"
                    );
                    press(workspace, "j", window, cx)?;
                    ensure!(
                        workspace
                            .native_overlay()
                            .and_then(|panel| panel.editor())
                            .context("comparison editor")?
                            .vim()
                            .mode
                            == Mode::Normal
                    );
                    ensure!(
                        workspace.projects.active().editor.vim().doc.text == current,
                        "native history input reached the covered document"
                    );

                    ensure!(workspace.can_switch_activity());
                    workspace.click_activity_for_test(1, window, cx)?;
                    ensure!(workspace.file_history.window.as_ref().is_some_and(|history| history.comparison().is_some()));
                    press(workspace, "r", window, cx)?;
                    ensure!(!workspace.can_switch_activity());
                    workspace.click_activity_for_test(0, window, cx)?;
                    ensure!(
                        workspace
                            .file_history
                            .window
                            .as_ref()
                            .is_some_and(|history| history.snapshot().menu.is_some())
                    );
                    press(workspace, "escape", window, cx)?;
                    ensure!(
                        workspace
                            .file_history
                            .window
                            .as_ref()
                            .is_some_and(|history| !history.snapshot().menu.is_some()
                                && history.comparison().is_some())
                    );
                    ensure!(
                        std::fs::read_to_string(&file)? == current,
                        "cancel wrote the source file"
                    );
                    ensure!(workspace.projects.active().editor.vim().doc.text == current);

                    press(workspace, "escape", window, cx)?;
                    ensure!(
                        workspace
                            .file_history
                            .window
                            .as_ref()
                            .is_some_and(|history| history.comparison().is_none())
                    );
                    press(workspace, "escape", window, cx)?;
                    ensure!(
                        workspace.file_history.window.is_none(),
                        "second back must close the browser"
                    );

                    workspace.open_file_history(window, cx);
                    press(workspace, "end", window, cx)?;
                    press(workspace, "enter", window, cx)?;
                    std::fs::write(&file, "external edit")?;
                    press(workspace, "r", window, cx)?;
                    press(workspace, "y", window, cx)?;
                    ensure!(
                        workspace.file_history.window.is_some(),
                        "external disk edit was not rejected"
                    );
                    ensure!(workspace.projects.active().editor.vim().doc.text == current);
                    ensure!(std::fs::read_to_string(&file)? == "external edit");
                    std::fs::remove_file(&file)?;
                    press(workspace, "r", window, cx)?;
                    press(workspace, "y", window, cx)?;
                    ensure!(
                        workspace.file_history.window.is_some(),
                        "deleted disk target was not rejected"
                    );
                    ensure!(!file.exists());
                    press(workspace, "escape", window, cx)?;
                    press(workspace, "enter", window, cx)?;
                    std::fs::write(&file, "")?;
                    press(workspace, "r", window, cx)?;
                    press(workspace, "y", window, cx)?;
                    ensure!(
                        workspace.file_history.window.is_some(),
                        "missing and empty disk states were confused"
                    );
                    ensure!(std::fs::read(&file)?.is_empty());
                    std::fs::write(&file, current)?;
                    press(workspace, "escape", window, cx)?;
                    press(workspace, "enter", window, cx)?;
                    press(workspace, "r", window, cx)?;
                    press(workspace, "y", window, cx)?;
                    ensure!(
                        workspace.file_history.window.is_none(),
                        "confirmed restore must return to the editor"
                    );
                    ensure!(workspace.projects.active().editor.vim().doc.text == old);
                    ensure!(
                        workspace.projects.active().editor.vim().doc.modified(),
                        "restoration should be an unsaved edit"
                    );
                    ensure!(
                        std::fs::read_to_string(&file)? == current,
                        "restore overwrote disk before save"
                    );
                    press(workspace, "u", window, cx)?;
                    ensure!(
                        workspace.projects.active().editor.vim().doc.text == current,
                        "restoration must remain undoable"
                    );
                    workspace.open_file_history(window, cx);
                    press(workspace, "m", window, cx)?;
                    press(workspace, "k", window, cx)?;
                    ensure!(
                        workspace
                            .file_history
                            .window
                            .as_ref()
                            .is_some_and(
                                |history| history.snapshot().id == "builtin-file-history-label"
                            ),
                        "checkpoint mnemonic did not open label input"
                    );
                    ensure!(
                        workspace.accepts_text_input(window, cx),
                        "checkpoint input did not enable IME"
                    );
                    ensure!(!workspace.can_switch_activity());
                    workspace.replace_and_mark_text_in_range(None, "ming", Some(4..4), window, cx);
                    workspace.replace_text_in_range(None, "命名版本", window, cx);
                    press(workspace, "escape", window, cx)?;
                    ensure!(
                        !workspace.accepts_text_input(window, cx),
                        "cancel label left native text enabled"
                    );
                    ensure!(
                        !workspace
                            .file_history
                            .store
                            .as_ref()
                            .context("store")?
                            .list_file(&workspace.projects.active().root, &file)?
                            .iter()
                            .any(|entry| entry.label.as_deref() == Some("命名版本")),
                        "cancel label wrote a checkpoint"
                    );
                    press(workspace, "m", window, cx)?;
                    press(workspace, "k", window, cx)?;
                    press(workspace, "enter", window, cx)?;
                    ensure!(workspace.accepts_text_input(window, cx), "invalid label lost its editable prompt");
                    workspace.replace_text_in_range(None, "命名版本", window, cx);
                    press(workspace, "enter", window, cx)?;
                    ensure!(
                        workspace
                            .file_history
                            .store
                            .as_ref()
                            .context("store")?
                            .list_file(&workspace.projects.active().root, &file)?
                            .iter()
                            .any(|entry| entry.label.as_deref() == Some("命名版本")),
                        "confirmed label was not saved"
                    );
                    ensure!(!workspace.accepts_text_input(window, cx));
                    ensure!(
                        std::fs::read_to_string(&file)? == current,
                        "label changed disk contents"
                    );
                    Ok(())
                })?
            })
        },
    )
}
