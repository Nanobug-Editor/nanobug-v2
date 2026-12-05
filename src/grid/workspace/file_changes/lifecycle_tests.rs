//! Shared-view, independent-project and preedit ownership at the native workspace seam.

use super::*;
use crate::grid::workspace::{editor_splits::SplitAxis, native_test, projects::SplitDocument};
use anyhow::{Result, ensure};
use nanobug::plugins::session::Options;
use std::{fs, time::Instant};

#[test]
fn file_sync_host_move_retargets_loaded_hidden_and_unloaded_buffers() -> Result<()> {
    use crate::grid::workspace::projects::WorkspaceTabs;
    let temporary = tempfile::tempdir()?;
    let root = temporary.path().canonicalize()?;
    let before = root.join("before");
    let after = root.join("after");
    fs::create_dir(&before)?;
    let path = before.join("hidden.txt");
    fs::write(&path, "saved")?;
    let mut tabs = WorkspaceTabs::new(vec![root]);
    let project = tabs.active_mut();
    let initial = project.editor.buffer().id;
    let hidden = project.list_unloaded_file(path.clone(), None);
    let lazy = project.list_unloaded_file(before.join("lazy.txt"), None);
    assert!(project.select_session_buffer(hidden, 0.));
    let label = project.editor.buffer().id;
    project.editor.edit(|vim, _| {
        vim.doc.replace(0..5, "draft", true);
        Action::None
    });
    assert!(project.editor.select_buffer(initial, 0.));
    project.detach_active_label(label, 0.);
    fs::rename(&before, &after)?;
    project.reconcile_detached_paths(&[nanobug::filesystem::PathChange {
        from: before,
        to: Some(after.clone()),
    }]);
    assert_eq!(
        project.session_buffer(hidden).unwrap().vim.doc.path,
        Some(after.join("hidden.txt"))
    );
    assert_eq!(
        project.session_buffer(hidden).unwrap().vim.doc.text,
        "draft"
    );
    assert!(project.session_buffer(hidden).unwrap().vim.doc.modified());
    assert_eq!(
        project.session_buffer(lazy).unwrap().vim.doc.path,
        Some(after.join("lazy.txt"))
    );
    assert!(!project.session_buffer_loaded(lazy));
    Ok(())
}

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_sync_shared_preedit_and_independent_project_draft() -> Result<()> {
    let temporary = tempfile::tempdir()?;
    let first_root = temporary.path().join("first");
    let second_root = temporary.path().join("second");
    fs::create_dir(&first_root)?;
    fs::create_dir(&second_root)?;
    let first_root = first_root.canonicalize()?;
    let file = first_root.join("shared.txt");
    fs::write(&file, "baseline\n")?;
    let loaded = file.clone();
    let options = Options::take(&mut vec!["--no-plugins".into()], temporary.path())?;
    native_test::run_async(
        file.clone(),
        options,
        move |workspace| {
            let area = crate::grid::render::Rect {
                x: 0,
                y: 0,
                w: 100,
                h: 25,
            };
            let project = workspace.projects.active_mut();
            let original = project.active_editor_id();
            assert!(
                project
                    .open_split(SplitAxis::Columns, false, SplitDocument::Current, area, 0.)
                    .unwrap()
            );
            // Composition belongs to the inactive split, which must protect the shared document too.
            let (index, _) = workspace.projects.add(second_root, Some(loaded));
            workspace.projects.select(index);
            workspace.projects.active_mut().editor.edit(|vim, _| {
                vim.doc.replace(0..8, "independent draft", true);
                Action::None
            });
            workspace.projects.select(0);
            workspace
                .projects
                .active_mut()
                .editor_by_id_mut(original)
                .unwrap()
                .composition_mut()
                .mark(None, "拼音", None);
        },
        async move |handle, app| {
            fs::write(&file, "external\n")?;
            let deadline = Instant::now() + Duration::from_secs(6);
            loop {
                let ready = app.update(|app| {
                    handle.update(app, |workspace, _, _| {
                        workspace
                            .projects
                            .project(1)
                            .editor
                            .vim()
                            .doc
                            .has_disk_conflict()
                            && !workspace.file_changes.composing.is_empty()
                    })
                })?;
                if ready {
                    break;
                }
                if Instant::now() >= deadline {
                    let states = app.update(|app| {
                        handle.update(app, |workspace, _, _| {
                            workspace
                                .projects
                                .ordered()
                                .map(|project| {
                                    (
                                        project.root.clone(),
                                        project.editor.vim().doc.path.clone(),
                                        project.editor.vim().doc.text.clone(),
                                        project.editor.vim().doc.has_disk_conflict(),
                                        project
                                            .session_buffers()
                                            .into_iter()
                                            .map(|(pane, _)| {
                                                project
                                                    .editor_by_id(pane)
                                                    .unwrap()
                                                    .composition()
                                                    .text
                                                    .clone()
                                            })
                                            .collect::<Vec<_>>(),
                                    )
                                })
                                .collect::<Vec<_>>()
                        })
                    })?;
                    anyhow::bail!(
                        "independent conflict or shared preedit was not observed: {states:?}"
                    );
                }
                app.background_executor()
                    .timer(Duration::from_millis(20))
                    .await;
            }
            app.update(|app| {
                handle.update(app, |workspace, _, _| -> Result<()> {
                    let project = workspace
                        .projects
                        .iter_mut()
                        .find(|project| project.root == first_root)
                        .unwrap();
                    let panes: Vec<_> = project.editors().map(|(pane, _)| pane).collect();
                    for pane in panes {
                        let editor = project.editor_by_id_mut(pane).unwrap();
                        ensure!(
                            editor.vim().doc.text == "baseline\n",
                            "preedit was replaced through another split"
                        );
                        editor.composition_mut().clear();
                    }
                    Ok(())
                })
            })??;
            let deadline = Instant::now() + Duration::from_secs(6);
            loop {
                let ready = app.update(|app| {
                    handle.update(app, |workspace, _, _| -> Result<bool> {
                        let independent = &workspace.projects.project(1).editor.vim().doc;
                        ensure!(
                            independent.text == "independent draft\n"
                                && independent.modified()
                                && independent.has_disk_conflict()
                        );
                        let project = workspace
                            .projects
                            .ordered()
                            .find(|project| project.root == first_root)
                            .unwrap();
                        let buffers: Vec<_> = project
                            .editors()
                            .map(|(_, editor)| &editor.vim().doc)
                            .collect();
                        let numbers: std::collections::HashSet<_> =
                            buffers.iter().map(|doc| doc.buffer_number()).collect();
                        ensure!(
                            numbers.len() == 1 && buffers.len() == 2,
                            "shared identity was replaced"
                        );
                        Ok(buffers.iter().all(|doc| doc.text == "external\n"))
                    })
                })??;
                if ready {
                    break;
                }
                ensure!(
                    Instant::now() < deadline,
                    "shared hidden views did not resume after preedit"
                );
                app.background_executor()
                    .timer(Duration::from_millis(20))
                    .await;
            }
            Ok(())
        },
    )
}
