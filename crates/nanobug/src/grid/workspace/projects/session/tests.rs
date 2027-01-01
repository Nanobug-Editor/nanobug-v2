use super::*;
use crate::grid::{
    render::Rect,
    workspace::{editor_splits::SplitAxis, projects::SplitDocument},
};
use std::fs;

/// Give the test tabs an isolated store at `directory`.
fn tabs_with_store(directory: &Path) -> WorkspaceTabs {
    let mut tabs = WorkspaceTabs::new(Vec::new());
    tabs.sessions.directory = Some(directory.to_owned());
    tabs
}

#[cfg(windows)]
#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_project_session_warning_cannot_close_a_replacement_or_later_draft() -> Result<()> {
    use crate::grid::workspace::native_test;
    use nanobug::{
        commands::{Call, Source, Status},
        plugins::session::Options,
        vim::Action,
    };
    let fixture = tempfile::tempdir()?;
    let first = fixture.path().join("first");
    let second = fixture.path().join("second");
    let blocked = fixture.path().join("blocked");
    fs::write(&blocked, "file instead of a directory")?;
    for root in [&first, &second] {
        fs::create_dir(root)?;
        fs::write(root.join("README.md"), "base")?;
    }
    let options = Options::take(&mut vec!["--no-plugins".into()], fixture.path())?;
    native_test::run_async(
        first,
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            handle.update(app, |ws, window, cx| -> Result<()> {
                ws.projects.use_project_session_store(blocked);
                let (index, _) = ws.projects.add(second.canonicalize()?, None);
                let opening = ws.projects.project(index).plugin_scope;
                ensure!(!ws.save_closing_project_sessions(CloseTarget::Tab));
                let answer = ws.session_close_response(CloseTarget::Tab);
                ensure!(ws.select_tab(index, window, cx));
                answer(ws, true, window, cx);
                ensure!(
                    ws.projects.active().plugin_scope == opening
                        && ws.projects.indexed().count() == 2,
                    "old warning closed the new project"
                );
                let answer = ws.session_close_response(CloseTarget::Tab);
                ws.projects.active_mut().editor.edit(|vim, _| {
                    vim.doc.replace(0..4, "draft", true);
                    Action::None
                });
                answer(ws, true, window, cx);
                ws.session_close_response(CloseTarget::Tab)(ws, false, window, cx);
                ensure!(
                    ws.projects.active().plugin_scope == opening
                        && ws.projects.active().editor.vim().doc.text == "draft"
                );
                ensure!(fs::read_to_string(second.join("README.md"))? == "base");
                let close =
                    |ws: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
                        ws.execute_command(
                            "project.close_tab",
                            serde_json::json!({}),
                            Call::user(Source::Keyboard),
                            window,
                            cx,
                        )
                    };
                let first = close(ws, window, cx);
                ensure!(first.status() == Status::Running && ws.editor_close.is_some());
                let abandoned = ws.session_close_response(CloseTarget::Tab);
                ws.cancel_editor_close(Source::Keyboard, window, cx);
                ensure!(first.status() == Status::Cancelled);
                let next = close(ws, window, cx);
                abandoned(ws, true, window, cx);
                ensure!(next.status() == Status::Running && ws.editor_close.is_some());
                ensure!(ws.projects.active().editor.vim().doc.text == "draft");
                ws.cancel_editor_close(Source::Keyboard, window, cx);
                ensure!(next.status() == Status::Cancelled);
                ws.execute_command(
                    "file.save",
                    serde_json::json!({}),
                    Call::user(Source::Keyboard),
                    window,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                ws.session_close_response(CloseTarget::Tab)(ws, true, window, cx);
                ensure!(
                    ws.projects.indexed().count() == 1
                        && ws.projects.active().plugin_scope != opening
                );
                ensure!(fs::read_to_string(second.join("README.md"))? == "draft");
                Ok(())
            })?
        },
    )
}

#[test]
fn quickfix_windows_are_transient_and_leave_the_source_layout_intact() -> Result<()> {
    use crate::grid::windows::editor::{Buffer, ResultList};
    let directory = tempfile::tempdir()?;
    let root = directory.path().canonicalize()?;
    let mut project = Project::new(root.clone(), None);
    let source = project.active_editor_id();
    let list = Buffer::result_list(ResultList::Quickfix, source, "#1|1:1 E| initial");
    let area = Rect {
        x: 0,
        y: 0,
        w: 80,
        h: 40,
    };
    assert!(project.open_split(
        SplitAxis::Rows,
        false,
        SplitDocument::SharedView(Box::new(list)),
        area,
    )?);
    project
        .editor
        .update_result_rows("#1|2:1 E| updated", Some(0));
    assert!(!project.editor.vim().doc.modified());
    let restored = ProjectSnapshot::capture(&project).restore(root)?;
    assert_eq!(restored.splits().ids(), vec![source]);
    assert_eq!(restored.active_editor_id(), source);
    assert!(restored.editor.buffer().list_owner().is_none());
    Ok(())
}

/// Restore a file mark in another Tabpage, using the editor where the jump starts.
#[test]
fn restores_file_marks_for_each_session() -> Result<()> {
    use nanobug::vim::Action;

    let workspace = tempfile::tempdir()?;
    let root = workspace.path().canonicalize()?;
    let store = root.join("sessions");
    let marked = root.join("README.md");
    let other = root.join("other.txt");
    fs::write(&marked, "first\n\t界x\n")?;
    fs::write(&other, "other\n")?;
    {
        let mut tabs = tabs_with_store(&store);
        tabs.replace_start_with_project(root.clone());
        let project = tabs.active_mut();
        project
            .editor
            .edit(|vim, register| vim.text("2G0lmA", register));
        project.open_page(Some(other.clone()), 0.)?;
        assert!(
            tabs.session_batch(Some(CloseTarget::Tab))
                .unwrap()
                .write()
                .is_empty()
        );
    }

    let mut tabs = tabs_with_store(&store);
    let (id, added) = tabs.add(root.clone(), None);
    assert!(added);
    let project = tabs.project_mut(id);
    let departure = project.active_editor_id();
    assert_eq!(
        project.editor.vim().doc.path.as_deref(),
        Some(other.as_path())
    );
    let Action::OpenFileMark {
        name,
        path,
        row,
        column,
        opening,
        linewise,
    } = project
        .editor
        .edit(|vim, register| vim.text("`A", register))
        .action
    else {
        anyhow::bail!("restored mark did not return a file destination");
    };
    project.jump_file_mark(
        name,
        (opening, path.as_deref()),
        (row, column),
        linewise,
        0.,
    )?;
    assert_eq!(project.active_editor_id(), departure);
    assert_eq!(
        project.editor.vim().doc.path.as_deref(),
        Some(marked.as_path())
    );
    assert_eq!(project.editor.vim().doc.cursor, "first\n\t".len());

    let unrelated = tempfile::tempdir()?;
    let mut project = Project::new(unrelated.path().to_owned(), None);
    assert_eq!(
        project
            .editor
            .edit(|vim, register| vim.text("`A", register))
            .action,
        Action::None
    );
    Ok(())
}

/// Restore nested splits and duplicate file views while rereading text from disk.
#[test]
fn restores_project_pages_panes_and_file_views_without_drafts() -> Result<()> {
    let workspace = tempfile::tempdir()?;
    let root = workspace.path().canonicalize()?;
    let store = root.join("sessions");
    let readme = root.join("README.md");
    let source = root.join("source.txt");
    fs::write(&readme, "first\nsecond\nthird\nfourth\n")?;
    fs::write(&source, "source\n")?;

    let mut tabs = tabs_with_store(&store);
    tabs.replace_start_with_project(root.clone());
    let project = tabs.active_mut();
    project.editor.open(source.clone(), 0.)?;
    project.editor.open(readme.clone(), 0.)?;
    let first = project.active_editor_id();
    let buffer = project.editor.buffer_mut();
    buffer.vim.doc.cursor = buffer.vim.doc.offset(1, 2);
    buffer.scroll.y_mut().snap(1, 0.);
    buffer.scroll.x_mut().snap(2, 0.);
    let area = Rect {
        x: 0,
        y: 0,
        w: 120,
        h: 40,
    };
    assert!(project.open_split(
        SplitAxis::Columns,
        true,
        SplitDocument::File(readme.clone(), None),
        area,
    )?);
    let second = project.active_editor_id();
    let buffer = project.editor.buffer_mut();
    buffer.vim.doc.cursor = buffer.vim.doc.offset(2, 3);
    buffer.scroll.y_mut().snap(2, 0.);
    assert!(
        project
            .editor
            .set_markdown_view_mode(crate::grid::windows::editor::MarkdownViewMode::Edit)
    );
    assert!(project.open_split(
        SplitAxis::Rows,
        true,
        SplitDocument::File(source.clone(), None),
        area,
    )?);
    project.sidebar = 33;
    project.open_page(Some(source.clone()), 0.)?;
    assert_eq!(project.active_page(), 1);
    let snapshot = ProjectSnapshot::capture(project);
    project
        .editor
        .edit(|vim, register| vim.text("iPRIVATE DRAFT", register));
    assert!(
        tabs.session_batch(Some(CloseTarget::Tab))
            .unwrap()
            .write()
            .is_empty()
    );
    let bytes = fs::read_to_string(session_path(&store, &root))?;
    assert!(!bytes.contains("PRIVATE DRAFT"));

    let mut reopened = tabs_with_store(&store);
    let (_, added) = reopened.add(root.clone(), None);
    assert!(added);
    let recovered = reopened.project_mut(1);
    assert_eq!(recovered.editor.vim().doc.text, "source\n");
    assert_eq!(recovered.active_page(), 1);
    assert!(ProjectSnapshot::capture(recovered).pages == snapshot.pages);
    assert!(recovered.select_page(0, 0.));
    assert_eq!(recovered.sidebar, 33);
    assert_eq!(recovered.split_count(), 3);
    let shared_number = recovered
        .editor_by_id(first)
        .unwrap()
        .vim()
        .doc
        .buffer_number();
    for (id, row) in [(first, 1), (second, 2)] {
        let pane = recovered.editor_by_id(id).unwrap();
        let buffer = pane.buffer();
        assert_eq!(buffer.vim.doc.path.as_deref(), Some(readme.as_path()));
        assert_eq!(buffer.vim.doc.buffer_number(), shared_number);
        assert_eq!(buffer.vim.doc.location(buffer.vim.doc.cursor).0, row);
        assert_eq!(buffer.scroll.y().target(), row);
    }
    assert_eq!(recovered.editor_by_id(first).unwrap().buffers().len(), 2);
    assert_eq!(
        recovered
            .editor_by_id(first)
            .unwrap()
            .buffer()
            .scroll
            .x()
            .target(),
        2
    );
    assert_eq!(
        recovered.editor_by_id(second).unwrap().markdown_view_mode(),
        Some(crate::grid::windows::editor::MarkdownViewMode::Edit)
    );
    Ok(())
}

/// Share a new buffer override across restored panes without persisting the old override.
#[test]
fn restored_sql_panes_share_buffer_dialect() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path().canonicalize()?;
    let path = root.join("query.sql");
    fs::write(&path, "SELECT 42;\n")?;
    let mut project = Project::new(root.clone(), None);
    project.editor.open(path.clone(), 0.)?;
    let first = project.active_editor_id();
    project
        .editor
        .set_language_profile(Some("postgresql".into()));
    assert!(project.open_split(
        SplitAxis::Columns,
        true,
        SplitDocument::File(path, None),
        Rect {
            x: 0,
            y: 0,
            w: 120,
            h: 40,
        },
    )?);
    let second = project.active_editor_id();
    assert_ne!(second, first);
    assert_eq!(
        project.editor.buffer().language_profile().as_deref(),
        Some("postgresql")
    );

    let mut restored = ProjectSnapshot::capture(&project).restore(root)?;
    assert_eq!(restored.active_editor_id(), second);
    assert_eq!(restored.editor.buffer().language_profile(), None);
    restored.editor.set_language_profile(Some("sqlite".into()));
    let other = restored.editor_by_id(first).unwrap().buffer();
    assert_eq!(other.language_profile().as_deref(), Some("sqlite"));
    Ok(())
}

/// Keep the most recent snapshot, skip missing file labels and honor an explicit file request.
#[test]
fn skips_missing_files_and_rejects_an_older_write_after_close() -> Result<()> {
    let workspace = tempfile::tempdir()?;
    let root = workspace.path().canonicalize()?;
    let store = root.join("sessions");
    let readme = root.join("README.md");
    let missing = root.join("missing.txt");
    let requested = root.join("requested.txt");
    fs::write(&readme, "first\nlast\n")?;
    fs::write(&missing, "removed\n")?;
    fs::write(&requested, "explicitly opened\n")?;
    let mut tabs = tabs_with_store(&store);
    tabs.replace_start_with_project(root.clone());
    let delayed = tabs.session_batch(None).unwrap();
    let project = tabs.active_mut();
    let cursor = project.editor.vim().doc.offset(1, 3);
    project.editor.buffer_mut().vim.doc.cursor = cursor;
    project.editor.open(missing.clone(), 0.)?;
    project.open_page(Some(readme), 0.)?;
    assert!(
        tabs.session_batch(Some(CloseTarget::Quit))
            .unwrap()
            .write()
            .is_empty()
    );
    assert!(delayed.write().is_empty());
    assert_eq!(fs::read_dir(&store)?.count(), 1);
    fs::remove_file(missing)?;

    let mut recovered = tabs.sessions.open(root, Some(requested.clone()));
    assert_eq!(recovered.page_count(), 2);
    assert_eq!(
        recovered.editor.vim().doc.path.as_deref(),
        Some(requested.as_path())
    );
    assert_eq!(
        recovered.status,
        i18n::format("project_session.skipped_files", &[("count", &1)])
    );
    assert!(recovered.select_page(0, 0.));
    assert_eq!(recovered.editor.buffers().len(), 1);
    assert_eq!(
        recovered
            .editor
            .vim()
            .doc
            .location(recovered.editor.vim().doc.cursor),
        (1, 3)
    );
    Ok(())
}

/// Reopen the Explorer by path after rows shift, and accept snapshots made before window state was saved.
#[test]
fn restores_explorer_navigation_and_reads_older_sessions() -> Result<()> {
    use nanobug::animation::scroll::ScrollInput;

    let workspace = tempfile::tempdir()?;
    let store = tempfile::tempdir()?;
    let root = workspace.path().canonicalize()?;
    let selected = root.join("src/selected.txt");
    let deleted = root.join("src/deleted.txt");
    fs::create_dir(root.join("src"))?;
    fs::write(&selected, "selected")?;
    fs::write(&deleted, "deleted")?;

    let mut tabs = tabs_with_store(store.path());
    tabs.replace_start_with_project(root.clone());
    let manager = tabs.active_mut().manager.as_mut().unwrap();
    assert!(manager.reveal_path(&deleted)?);
    manager.toggle_mark();
    assert!(manager.select_path(&selected));
    manager.toggle_mark();
    let row = manager.tree().selected;
    manager.track_view(ScrollInput::Position(row), 1, 0.);
    assert!(tabs.session_batch(None).unwrap().write().is_empty());

    fs::remove_file(deleted)?;
    for folder in ["aaa", "bbb"] {
        fs::create_dir(root.join(folder))?;
    }
    let reopened = tabs.sessions.open(root.clone(), None);
    let manager = reopened.manager.as_ref().unwrap();
    assert!(manager.tree().expanded.contains(&root.join("src")));
    assert_eq!(manager.tree().marked, [selected.clone()].into());
    assert_eq!(
        manager.tree().entries[manager.tree().selected].path,
        selected
    );
    assert_eq!(manager.scroll().target(), manager.tree().selected);
    assert_ne!(manager.tree().selected, row);

    let path = session_path(store.path(), &root);
    let mut original: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
    let original = original.as_object_mut().unwrap();
    original.remove("explorer");
    original.remove("plugin_windows");
    fs::write(path, serde_json::to_vec(original)?)?;
    let reopened = tabs.sessions.open(root.clone(), None);
    assert!(reopened.status.is_empty());
    assert_eq!(reopened.manager.unwrap().tree().expanded, [root].into());
    Ok(())
}
