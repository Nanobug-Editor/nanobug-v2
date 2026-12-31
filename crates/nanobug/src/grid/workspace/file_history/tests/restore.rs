//! Recover actual Windows files through the same focus, prompt and document paths as the user.
use super::*;
use nanobug::file_history::{ChangeInput, ChangeSetInput, Original};
use std::{fs, path::Path};

fn run(
    test: impl FnOnce(
        &Path,
        &HistoryStore,
        &mut Workspace,
        &mut Window,
        &mut Context<Workspace>,
    ) -> Result<()>
    + 'static,
) -> Result<()> {
    let directory = tempfile::tempdir()?;
    let project = directory.path().join("project");
    fs::create_dir(&project)?;
    let store = Arc::new(HistoryStore::open(directory.path().join("history"))?);
    let options = Options::take(&mut vec!["--no-plugins".into()], directory.path())?;
    native_test::run_async(
        project.clone(),
        options,
        |_| {},
        async move |handle, app| {
            let _directory = directory;
            prepare_layout(handle, app).await?;
            handle.update(app, |ws, w, cx| {
                ws.file_history.store = Some(store.clone());
                test(&project, &store, ws, w, cx)
            })?
        },
    )
}

fn keys(
    ws: &mut Workspace,
    w: &mut Window,
    cx: &mut Context<Workspace>,
    keys: &[&'static str],
) -> Result<()> {
    for key in keys {
        press(ws, key, w, cx)?;
    }
    Ok(())
}

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_history_restore_paths_are_opt_in_and_exclusive() -> Result<()> {
    run(|root, store, ws, w, cx| {
        let old = root.join("original.txt");
        let middle = root.join("renamed.txt");
        let now = root.join("src/final.txt");
        fs::create_dir(root.join("src"))?;
        fs::write(&now, b"current\n")?;
        store.capture(root, &old, b"original\n", HistorySource::Baseline, None)?;
        store.record_move(
            root,
            &old,
            &middle,
            b"middle\n",
            HistorySource::FileOperation,
            None,
        )?;
        let entry = store.record_move(
            root,
            &middle,
            &now,
            b"current\n",
            HistorySource::FileOperation,
            None,
        )?;
        ws.open(now.clone(), w, cx);
        let buffer = ws.projects.active().editor.vim().doc.buffer_number();
        ws.open_file_history(w, cx);
        keys(ws, w, cx, &["end", "enter", "r", "y"])?;
        ensure!(!old.exists() && fs::read(&now)? == b"current\n");
        ensure!(ws.projects.active().editor.vim().doc.modified());
        press(ws, "u", w, cx)?;
        ws.open_file_history(w, cx);
        keys(ws, w, cx, &["end", "enter", "r", "p"])?;
        fs::write(&old, b"occupied\n")?;
        press(ws, "y", w, cx)?;
        ensure!(
            ws.file_history.window.is_some()
                && fs::read(&old)? == b"occupied\n"
                && fs::read(&now)? == b"current\n",
            "occupied destination must veto the operation"
        );
        fs::remove_file(&old)?;
        keys(ws, w, cx, &["r", "p"])?;
        let menu = ws
            .file_history
            .window
            .as_ref()
            .context("history")?
            .snapshot()
            .menu
            .context("second prompt")?;
        ensure!(
            menu.items.iter().any(|i| i.label.contains('☑')),
            "path option not set: {:?}",
            menu.items
        );
        press(ws, "w", w, cx)?;
        ensure!(
            ws.file_history.window.is_none(),
            "restore and save: {:?} {:?} {:?}",
            old.exists(),
            now.exists(),
            ws.projects.active().editor.vim().doc.path
        );
        let doc = &ws.projects.active().editor.vim().doc;
        ensure!(
            !doc.modified()
                && doc.buffer_number() == buffer
                && doc.path.as_deref() == Some(old.canonicalize()?.as_path())
        );
        ensure!(!middle.exists() && !now.exists() && fs::read(&old)? == b"original\n");
        ensure!(store.current_path(&entry)?.canonicalize()? == old.canonicalize()?);
        ensure!(nanobug::document::Document::open(&old)?.file_bytes() == b"original\n");
        Ok(())
    })
}

fn mixed(remove: bool, modified: bool) -> Result<()> {
    run(move |root, store, ws, w, cx| {
        let added = root.join("added.txt");
        let deleted = root.join("deleted.txt");
        let edited = root.join("edited.txt");
        fs::write(&added, if modified { "added later" } else { "added" })?;
        fs::write(&edited, "after")?;
        let entries = store.commit(ChangeSetInput {
            scope: root.to_owned(),
            source: HistorySource::FileOperation,
            label: None,
            timestamp_ms: None,
            changes: vec![
                ChangeInput::snapshot(&added, b"added").with_original(Original::Absent),
                ChangeInput::deleted(&deleted, b"deleted"),
                ChangeInput::snapshot(&edited, b"after")
                    .with_original(Original::Bytes(b"before".to_vec())),
            ],
        })?;
        keys(ws, w, cx, &["alt-h", "enter", "e"])?;
        ensure!(
            ws.file_history
                .window
                .as_ref()
                .context("review")?
                .snapshot()
                .panes
                .iter()
                .any(|p| p.id == "restore-plan")
        );
        if remove {
            press(ws, "d", w, cx)?;
        }
        if modified {
            press(ws, "escape", w, cx)?;
            ensure!(!deleted.exists() && fs::read(&added)? == b"added later");
            keys(ws, w, cx, &["e", "d", "s"])?;
        } else {
            press(ws, "w", w, cx)?;
        }
        ensure!(
            ws.file_history.window.is_none(),
            "restore decision was not applied"
        );
        ensure!(fs::read(&deleted)? == b"deleted");
        ensure!(
            store
                .list_file(root, &deleted)?
                .iter()
                .any(|e| e.file_id == entries[1].file_id && e.id != entries[1].id),
            "restored deletion should keep lineage"
        );
        ensure!(fs::read_to_string(&edited)? == if modified { "after" } else { "before" });
        if modified {
            ensure!(fs::read(&added)? == b"added later");
            ensure!(
                ws.projects
                    .active()
                    .editor
                    .buffers()
                    .iter()
                    .any(|b| b.vim.doc.file_bytes() == b"before" && b.vim.doc.modified())
            );
        } else if remove {
            ensure!(!added.exists());
            let backup = store
                .list_file(root, &added)?
                .into_iter()
                .find(|e| e.source == HistorySource::BeforeRestore)
                .context("added backup")?;
            ensure!(store.read(&backup)? == b"added");
        } else {
            ensure!(fs::read(&added)? == b"added");
        }
        Ok(())
    })
}

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_history_restore_mixed_default_keeps_created() -> Result<()> {
    mixed(false, false)
}
#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_history_restore_mixed_removes_only_explicitly() -> Result<()> {
    mixed(true, false)
}
#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_history_restore_mixed_can_skip_modified_creation() -> Result<()> {
    mixed(true, true)
}

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_history_restore_reused_deletion_and_failed_backup_are_safe() -> Result<()> {
    run(|root, store, ws, w, cx| {
        let file = root.join("file.txt");
        store.record_delete(root, &file, b"deleted", HistorySource::FileOperation, None)?;
        fs::write(&file, b"new owner")?;
        keys(ws, w, cx, &["alt-h", "enter", "enter", "r", "w"])?;
        ensure!(ws.file_history.window.is_some() && fs::read(&file)? == b"new owner");
        ensure!(!ws.projects.active().editor.modified());
        ensure!(
            store.list_scope(root, None)?.len() == 1,
            "must not add a backup for a different owner"
        );
        Ok(())
    })?;
    run(|root, store, ws, w, cx| {
        let file = root.join("file.txt");
        fs::write(&file, b"preserve")?;
        store.capture(root, &file, b"previous", HistorySource::Baseline, None)?;
        ws.open(file.clone(), w, cx);
        ws.open_file_history(w, cx);
        keys(ws, w, cx, &["end", "enter", "r"])?;
        // Force the next atomic event publication to fail without touching an existing event.
        let events = root.parent().context("tempdir")?.join("history/events");
        let next = fs::read_dir(&events)?.count() + 1;
        let occupied = events.join(format!("{next:020}.json"));
        fs::create_dir(&occupied)?;
        press(ws, "w", w, cx)?;
        ensure!(ws.file_history.window.is_some() && fs::read(&file)? == b"preserve");
        ensure!(ws.projects.active().editor.vim().doc.file_bytes() == b"preserve");
        fs::remove_dir(occupied)?;
        ensure!(
            !store
                .list_file(root, &file)?
                .iter()
                .any(|e| e.source == HistorySource::BeforeRestore)
        );
        Ok(())
    })
}

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_history_saved_restore_invalidates_an_older_transfer() -> Result<()> {
    use crate::grid::workspace::layout::Focus;
    use nanobug::commands::{Call, Source, Status};
    run(|root, store, ws, w, cx| {
        let source = root.join("source.txt");
        let folder = root.join("folder");
        let copy = folder.join("source.txt");
        fs::write(&source, "initial")?;
        fs::create_dir(&folder)?;
        // The copy itself may be archived as a new version. Restore the earlier path history.
        store.capture(root, &copy, b"restored", HistorySource::Baseline, None)?;
        let project = ws.projects.active_mut();
        project.focus_pane(Focus::Manager);
        let manager = project.manager.as_mut().context("manager")?;
        manager.refresh()?;
        ensure!(manager.select_path(&source.canonicalize()?));
        keys(ws, w, cx, &["s", "c"])?;
        ensure!(
            ws.projects
                .active_mut()
                .manager
                .as_mut()
                .context("manager")?
                .select_path(&folder.canonicalize()?)
        );
        press(ws, "v", w, cx)?;
        ensure!(fs::read_to_string(&copy)? == "initial");
        ensure!(
            ws.projects
                .active()
                .manager
                .as_ref()
                .context("manager")?
                .can_replay_transfer(false)
        );
        ws.open(copy.clone(), w, cx);
        ensure!(ws.projects.active().editor.vim().doc.text == "initial");
        ws.open_file_history(w, cx);
        keys(ws, w, cx, &["end", "enter", "r"])?;
        ensure!(
            ws.file_history
                .window
                .as_ref()
                .is_some_and(|history| history.confirming())
        );
        press(ws, "w", w, cx)?;
        ensure!(
            fs::read_to_string(&copy)? == "restored",
            "restore did not write to disk"
        );
        if ws.file_history.window.is_some() {
            press(ws, "escape", w, cx)?;
        }
        ws.projects.active_mut().focus_pane(Focus::Editor);
        press(ws, "u", w, cx)?;
        ensure!(ws.projects.active().editor.vim().doc.text == "initial");
        ensure!(
            fs::read_to_string(&copy)? == "restored",
            "text undo wrote to disk"
        );
        press(ws, "ctrl-r", w, cx)?;
        ensure!(ws.projects.active().editor.vim().doc.text == "restored");
        ws.projects.active_mut().focus_pane(Focus::Manager);
        let replay = ws.execute_command(
            "files.undo_transfer",
            serde_json::json!({}),
            Call::user(Source::Palette),
            w,
            cx,
        );
        ensure!(
            matches!(replay.status(), Status::Failed | Status::Unavailable),
            "unexpected transfer result {:?}",
            replay.status()
        );
        press(ws, "u", w, cx)?;
        ensure!(fs::read_to_string(&source)? == "initial");
        ensure!(fs::read_to_string(&copy)? == "restored");
        ensure!(ws.projects.active().editor.vim().doc.text == "restored");
        Ok(())
    })
}

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_history_restore_and_save_respects_vim_read_only() -> Result<()> {
    run(|root, store, ws, w, cx| {
        let file = root.join("view.txt");
        fs::write(&file, b"on disk")?;
        store.capture(root, &file, b"old", HistorySource::Baseline, None)?;
        ws.open(file.clone(), w, cx);
        ws.run_vim(|vim, register| vim.execute_ex_line("view", register), w, cx);
        ensure!(ws.projects.active().editor.vim().file_read_only());
        ws.open_file_history(w, cx);
        keys(ws, w, cx, &["end", "enter", "r", "w"])?;
        ensure!(
            fs::read(&file)? == b"on disk",
            "restore overwrote a read-only buffer"
        );
        let doc = &ws.projects.active().editor.vim().doc;
        ensure!(doc.modified() && doc.text == "old" && doc.save_generation() == 0);
        ensure!(ws.file_history.window.is_some());
        let backup = store
            .list_file(root, &file)?
            .into_iter()
            .find(|entry| entry.source == HistorySource::BeforeRestore)
            .context("restore did not keep its backup")?;
        ensure!(store.read(&backup)? == b"on disk");
        Ok(())
    })
}

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_history_restore_failed_save_preserves_bytes_and_backup() -> Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    run(|root, store, ws, w, cx| {
        let file = root.join("locked.txt");
        fs::write(&file, b"preserve")?;
        store.capture(root, &file, b"old", HistorySource::Baseline, None)?;
        ws.open(file.clone(), w, cx);
        ws.open_file_history(w, cx);
        keys(ws, w, cx, &["end", "enter", "r"])?;
        let _lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(3)
            .open(&file)?;
        press(ws, "w", w, cx)?;
        ensure!(ws.file_history.window.is_some() && fs::read(&file)? == b"preserve");
        let backup = store
            .list_file(root, &file)?
            .into_iter()
            .find(|e| e.source == HistorySource::BeforeRestore)
            .context("backup")?;
        ensure!(store.read(&backup)? == b"preserve");
        Ok(())
    })
}

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_history_restore_rechecks_source_after_backup_compaction() -> Result<()> {
    run(|root, store, ws, w, cx| {
        let file = root.join("live.txt");
        fs::write(&file, b"preserve\n")?;
        let old = store
            .commit(ChangeSetInput {
                source: HistorySource::Saved,
                scope: root.to_owned(),
                label: None,
                timestamp_ms: Some(1),
                changes: vec![ChangeInput::snapshot(&file, b"expired\n")],
            })?
            .remove(0);
        ws.open(file.clone(), w, cx);
        ws.open_file_history(w, cx);
        keys(ws, w, cx, &["end", "enter", "r"])?;
        // The next publication will compact away the source the user is confirming.
        let events = root.parent().context("tempdir")?.join("history/events");
        for _ in fs::read_dir(&events)?.count()..63 {
            store.capture(
                root,
                &root.join("other"),
                b"kept",
                HistorySource::ManualLabel,
                Some("fill"),
            )?;
        }
        ensure!(store.current_path(&old).is_ok());
        press(ws, "w", w, cx)?;
        ensure!(
            store.current_path(&old).is_err(),
            "source should have expired"
        );
        ensure!(
            fs::read(&file)? == b"preserve\n",
            "restored an expired source"
        );
        ensure!(ws.projects.active().editor.vim().doc.file_bytes() == b"preserve\n");
        ensure!(ws.file_history.window.is_some());
        ensure!(
            !store
                .list_file(root, &file)?
                .iter()
                .any(|e| e.source == HistorySource::BeforeRestore)
        );
        Ok(())
    })
}
