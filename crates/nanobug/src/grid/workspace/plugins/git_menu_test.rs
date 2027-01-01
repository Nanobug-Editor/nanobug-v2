//! Real installed Git ZIP: pointer/caret menus and clipboard through native input and Session.
use super::*;

/// The installed guest requests a comparison; native typing, undo and save use the host document.
pub(super) async fn verify_shared_local_comparison(
    app: &gpui::AsyncApp,
    window: gpui::WindowHandle<Workspace>,
    project: &std::path::Path,
) -> Result<()> {
    use nanobug::commands::{Call, Source};
    step(app, window, |workspace, native, cx| {
        for token in ["space", "g", "g"] {
            native_key(workspace, token, native, cx)?;
        }
        Ok(())
    })?;
    until(app, window, "reopen before local comparison", |workspace| {
        Ok(workspace.plugins.surface.native().is_some())
    })
    .await?;
    step(app, window, |workspace, native, cx| {
        native_key(workspace, "2", native, cx)
    })?;
    until(app, window, "local comparison source", |workspace| {
        Ok(workspace
            .plugins
            .surface
            .native()
            .is_some_and(|panel| panel.focus() == "local"))
    })
    .await?;
    step(app, window, |workspace, native, cx| {
        native_key(workspace, "m", native, cx)
    })?;
    until(app, window, "local comparison menu", |workspace| {
        Ok(workspace
            .plugins
            .surface
            .native()
            .is_some_and(|panel| panel.frame().context_menu.is_some()))
    })
    .await?;
    step(app, window, |workspace, native, cx| {
        let menu = workspace
            .plugins
            .surface
            .native()
            .unwrap()
            .frame()
            .context_menu
            .as_ref()
            .unwrap();
        let moves = menu.tree.levels["root"]
            .items
            .iter()
            .filter(|entry| {
                entry.enabled
                    && !matches!(entry.kind, nanobug_plugin_sdk::panel::MenuKind::Separator)
            })
            .position(|entry| entry.id == "root:work-diff")
            .context("enabled local comparison")?;
        native_key(workspace, "home", native, cx)?;
        for _ in 0..moves {
            native_key(workspace, "j", native, cx)?;
        }
        native_key(workspace, "enter", native, cx)
    })?;
    until(app,window,"shared editable comparison bound",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|
        panel.frame().panes.iter().any(|pane|pane.id=="new" && matches!(&pane.content,Content::Text{document} if document.binding.is_some() && !document.read_only))))).await?;
    let before = fs::read_to_string(project.join("src/nested/first.rs"))?;
    step(app, window, |workspace, native, cx| {
        native_key(workspace, "enter", native, cx)
    })?;
    until(app, window, "editable comparison focused", |workspace| {
        Ok(workspace
            .plugins
            .surface
            .native()
            .is_some_and(|panel| panel.focus() == "new"))
    })
    .await?;
    step(app, window, |workspace, native, cx| {
        for _ in 0..2 {
            workspace
                .execute_command(
                    "panel.fold",
                    json!({}),
                    Call::user(Source::Menu),
                    native,
                    cx,
                )
                .into_ready()
                .unwrap()
                .context("toggle the active comparison")?;
        }
        let grants = Call::restricted(
            nanobug::commands::Origin::User(Source::Menu),
            ["panel.activate"],
        );
        ensure!(
            workspace
                .execute_command("panel.apply_hunk", json!({}), grants, native, cx)
                .into_ready()
                .unwrap()
                .is_err()
        );
        ensure!(workspace.projects.active().editor.vim().doc.text.as_str() == before);
        native_key(workspace, "ctrl-l", native, cx)?;
        ensure!(workspace.plugins.surface.native().unwrap().focus() == "old");
        workspace
            .execute_command(
                "panel.append_hunk",
                json!({}),
                Call::user(Source::Menu),
                native,
                cx,
            )
            .into_ready()
            .unwrap()
            .context("append from the read-only side")?;
        ensure!(
            workspace
                .projects
                .active()
                .editor
                .vim()
                .doc
                .text
                .starts_with("// host save barrier fn main() {}\nfn main() {}\n")
        );
        native_key(workspace, "u", native, cx)?;
        ensure!(workspace.projects.active().editor.vim().doc.text.as_str() == before);
        Ok(())
    })?;
    until(
        app,
        window,
        "comparison realigned after undo",
        |workspace| {
            Ok(workspace
                .plugins
                .surface
                .native()
                .is_some_and(|panel| panel.nearest_hunk().is_some()))
        },
    )
    .await?;
    step(app, window, |workspace, native, cx| {
        workspace
            .execute_command(
                "panel.apply_hunk",
                json!({}),
                Call::user(Source::Menu),
                native,
                cx,
            )
            .into_ready()
            .unwrap()
            .context("apply a real change to the bound document")?;
        ensure!(
            !workspace
                .projects
                .active()
                .editor
                .vim()
                .doc
                .text
                .contains("// host save barrier")
        );
        ensure!(
            fs::read_to_string(project.join("src/nested/first.rs"))? == before,
            "applying a change never writes the disk"
        );
        native_key(workspace, "u", native, cx)?;
        ensure!(workspace.projects.active().editor.vim().doc.text.as_str() == before);
        Ok(())
    })?;
    step(app, window, |workspace, native, cx| {
        native_key(workspace, "home", native, cx)?;
        native_key(workspace, "i", native, cx)?;
        ensure!(
            workspace.plugins.surface.native().unwrap().accepts_text(),
            "bound local comparison accepts insert mode"
        );
        workspace.replace_text_in_range(None, "// shared comparison edit\n", native, cx);
        ensure!(
            workspace
                .plugins
                .surface
                .native()
                .unwrap()
                .editor()
                .unwrap()
                .vim()
                .doc
                .text
                .contains("shared comparison edit"),
            "native comparison received typed text"
        );
        native_key(workspace, "escape", native, cx)
    })?;
    until(
        app,
        window,
        "shared editor sees comparison edit",
        |workspace| {
            Ok(workspace
                .projects
                .active()
                .editor
                .vim()
                .doc
                .text
                .contains("shared comparison edit"))
        },
    )
    .await?;
    ensure!(
        fs::read_to_string(project.join("src/nested/first.rs"))? == before,
        "typing remains unsaved"
    );
    step(app, window, |workspace, native, cx| {
        native_key(workspace, "u", native, cx)
    })?;
    until(app, window, "shared undo restores editor", |workspace| {
        Ok(!workspace
            .projects
            .active()
            .editor
            .vim()
            .doc
            .text
            .contains("shared comparison edit"))
    })
    .await?;
    let (number, saved, expected) = step(app, window, |workspace, native, cx| {
        native_key(workspace, "i", native, cx)?;
        workspace.replace_text_in_range(None, "// saved comparison edit\n", native, cx);
        native_key(workspace, "escape", native, cx)?;
        // Change only the session layer. Replacing the entire resolver would also
        // discard the installed guest's real bindings and bypass keymap publication.
        workspace
            .execute_command(
                "keymap.edit",
                json!({
                    "scope":"session", "bindings":[
                        {"keys":"Ctrl+s","unbind":true},
                        {"keys":"F8","command":"file.save","focus":"native"}
                    ]
                }),
                Call::user(Source::Menu),
                native,
                cx,
            )
            .into_ready()
            .unwrap()?;
        let doc = &workspace
            .plugins
            .surface
            .native()
            .unwrap()
            .editor()
            .unwrap()
            .vim()
            .doc;
        let generation = doc.save_generation();
        let number = doc.buffer_number();
        let expected = doc.text.clone();
        ensure!(expected.contains("saved comparison edit"));
        let unrelated = project.join("unrelated.txt");
        fs::write(&unrelated, "untouched")?;
        workspace
            .projects
            .active_mut()
            .editor
            .open(unrelated.clone(), 0.)?;
        ensure!(workspace.projects.active().editor.vim().doc.buffer_number() != number);
        native_key(workspace, "ctrl-s", native, cx)?;
        ensure!(
            fs::read_to_string(project.join("src/nested/first.rs"))? == before,
            "old binding bypassed the workspace"
        );
        native_key(workspace, "f8", native, cx)?;
        ensure!(fs::read_to_string(&unrelated)? == "untouched");
        ensure!(
            workspace
                .projects
                .active()
                .session_buffer(number)
                .unwrap()
                .vim
                .doc
                .save_generation()
                == generation + 1,
            "bound file was not saved exactly once"
        );
        Ok((number, generation + 1, expected))
    })?;
    until(app, window, "comparison save reaches disk", |_| {
        Ok(fs::read_to_string(project.join("src/nested/first.rs"))? == expected)
    })
    .await?;
    let owner = step(app, window, |workspace, native, cx| {
        let key = workspace
            .plugins
            .surface
            .key
            .clone()
            .context("comparison owner")?;
        native_key(workspace, "q", native, cx)?;
        Ok(key)
    })?;
    until(app, window, "local comparison hidden", |workspace| {
        Ok(workspace.plugins.surface.native().is_none()
            && workspace
                .plugins
                .view
                .surfaces
                .get(&owner)
                .and_then(|s| s.frame.panel.as_ref())
                .is_some_and(|panel| panel.closed))
    })
    .await?;
    let request = step(app, window, |workspace, native, cx| {
        let before = workspace.plugins.request_id;
        workspace
            .execute_command(
                "keymap.edit",
                json!({
                    "scope":"session","binding":{"keys":"Space g g","unbind":true}
                }),
                Call::user(Source::Menu),
                native,
                cx,
            )
            .into_ready()
            .unwrap()?;
        for token in ["space", "g", "g"] {
            native_key(workspace, token, native, cx)?;
        }
        ensure!(
            workspace.plugins.request_id == before,
            "unbound plugin key bypassed the resolver"
        );
        ensure!(workspace.plugins.surface.native().is_none());
        workspace
            .execute_command(
                "keymap.edit",
                json!({"scope":"session","index":2}),
                Call::user(Source::Menu),
                native,
                cx,
            )
            .into_ready()
            .unwrap()?;
        for token in ["space", "g", "g"] {
            native_key(workspace, token, native, cx)?;
        }
        ensure!(
            workspace.plugins.request_id == before + 1,
            "restored plugin key must invoke exactly once"
        );
        Ok(before + 1)
    })?;
    until(app, window, "local comparison restored", |workspace| {
        ensure!(workspace.plugins.request_id == request);
        Ok(workspace.plugins.surface.key.as_ref() == Some(&owner)
            && workspace.plugins.surface.native().is_some_and(|panel| {
                panel
                    .frame()
                    .panes
                    .iter()
                    .any(|pane| pane.id == "local-files")
                    && panel.focus() == "new"
                    && panel.editor().is_some_and(|editor| {
                        let doc = &editor.vim().doc;
                        doc.buffer_number() == number
                            && doc.save_generation() == saved
                            && doc.text == expected
                    })
            }))
    })
    .await?;
    Ok(())
}

/// Checkout must save real dirty buffers before switching, and hiding never cancels a write.
pub(super) async fn verify_checkout_save_barrier(
    app: &gpui::AsyncApp,
    window: gpui::WindowHandle<Workspace>,
    project: &std::path::Path,
) -> Result<()> {
    let repo = project.to_owned();
    app.background_executor()
        .spawn(async move { fixture_git(&repo, &["branch", "topic"]) })
        .await?;
    step(app, window, |workspace, native, cx| {
        native_key(workspace, "q", native, cx)
    })?;
    until(app, window, "panel hidden before editing", |workspace| {
        Ok(workspace.plugins.surface.native().is_none())
    })
    .await?;
    let expected = step(app, window, |workspace, native, cx| {
        workspace.open(project.join("src/nested/first.rs"), native, cx);
        native_key(workspace, "i", native, cx)?;
        workspace.replace_text_in_range(None, "// host save barrier ", native, cx);
        native_key(workspace, "escape", native, cx)?;
        ensure!(
            workspace.projects.active().editor.modified(),
            "fixture must contain a real unsaved editor change"
        );
        let expected = workspace.projects.active().editor.vim().doc.text.clone();
        for token in ["space", "g", "g"] {
            native_key(workspace, token, native, cx)?;
        }
        Ok(expected)
    })?;
    until(app, window, "panel reopened for checkout", |workspace| {
        Ok(workspace.plugins.surface.native().is_some())
    })
    .await?;
    step(app, window, |workspace, native, cx| {
        native_key(workspace, "r", native, cx)
    })?;
    until(app, window, "new local topic", |workspace| {
        Ok(workspace.plugins.surface.native().is_some_and(|panel| {
            panel.frame().panes.iter().any(|pane| {
                pane.id == "local"
                    && matches!(&pane.content,Content::List{rows,..}
            if rows.iter().any(|row|row.id=="refs/heads/topic"))
            })
        }))
    })
    .await?;
    step(app, window, |workspace, native, cx| {
        native_key(workspace, "2", native, cx)
    })?;
    until(app, window, "checkout local focus", |workspace| {
        Ok(workspace
            .plugins
            .surface
            .native()
            .is_some_and(|panel| panel.focus() == "local"))
    })
    .await?;
    step(app, window, |workspace, native, cx| {
        for token in ["home", "j", "m"] {
            native_key(workspace, token, native, cx)?;
        }
        Ok(())
    })?;
    until(app, window, "fixed topic checkout menu", |workspace| {
        Ok(workspace.plugins.surface.native().is_some_and(|panel| {
            panel
                .frame()
                .context_menu
                .as_ref()
                .is_some_and(|menu| menu.target["reference"]["name"] == "refs/heads/topic")
        }))
    })
    .await?;
    step(app, window, |workspace, native, cx| {
        native_key(workspace, "enter", native, cx)
    })?;
    until(app, window, "topic checked out after save", |workspace| {
        Ok(workspace.plugins.surface.native().is_some_and(|panel| {
            panel.frame().panes.iter().any(|pane| {
                pane.id == "local"
                    && matches!(&pane.content,Content::List{rows,..}
            if rows.iter().any(|row|row.id=="refs/heads/topic" && row.current))
            })
        }))
    })
    .await?;
    ensure!(
        fs::read_to_string(project.join("src/nested/first.rs"))? == expected,
        "checkout must first save host text"
    );
    step(app, window, |workspace, native, cx| {
        ensure!(
            !workspace.projects.active().editor.modified(),
            "saved editor is clean"
        );
        for token in ["home", "m"] {
            native_key(workspace, token, native, cx)?;
        }
        Ok(())
    })?;
    until(app, window, "main checkout menu", |workspace| {
        Ok(workspace.plugins.surface.native().is_some_and(|panel| {
            panel
                .frame()
                .context_menu
                .as_ref()
                .is_some_and(|menu| menu.target["reference"]["name"] == "refs/heads/main")
        }))
    })
    .await?;
    step(app, window, |workspace, native, cx| {
        native_key(workspace, "enter", native, cx)?;
        native_key(workspace, "q", native, cx)
    })?;
    until(app, window, "hidden checkout finishes", |workspace| {
        Ok(workspace.plugins.surface.native().is_none()
            && workspace.plugins.view.repository_tools.is_empty()
            && workspace
                .plugins
                .view
                .runtime_status
                .values()
                .all(|state| state.pending == 0))
    })
    .await?;
    let repo = project.to_owned();
    let branch = app
        .background_executor()
        .spawn(async move { fixture_git(&repo, &["symbolic-ref", "--short", "HEAD"]) })
        .await?;
    ensure!(
        String::from_utf8(branch)?.trim() == "main",
        "q must not cancel accepted checkout"
    );
    Ok(())
}

pub(super) async fn verify_context_menus(
    app: &gpui::AsyncApp,
    window: gpui::WindowHandle<Workspace>,
    head: &str,
    commits: &str,
) -> Result<()> {
    let ids: Vec<_> = commits.lines().collect();
    ensure!(
        ids.len() == 2 && ids[0] == head && ids[1] != head,
        "expected HEAD and its parent from the fixture"
    );
    step(app, window, |workspace, native, cx| {
        native_key(workspace, "2", native, cx)
    })?;
    until(app, window, "local focus before menu", |workspace| {
        Ok(workspace
            .plugins
            .surface
            .native()
            .is_some_and(|panel| panel.focus() == "local"))
    })
    .await?;
    step(app, window, |workspace, native, cx| {
        native_key(workspace, "m", native, cx)
    })?;
    until(app, window, "current branch menu from m", |workspace| {
        Ok(workspace.plugins.surface.native().is_some_and(|panel| {
            panel
                .frame()
                .context_menu
                .as_ref()
                .is_some_and(|menu| menu.target["class"] == "current")
        }))
    })
    .await?;
    step(app, window, |workspace, native, cx| {
        let menu = workspace
            .plugins
            .surface
            .native()
            .unwrap()
            .frame()
            .context_menu
            .as_ref()
            .unwrap();
        ensure!(
            matches!(
                menu.anchor,
                nanobug_plugin_sdk::panel::MenuAnchor::Selection { .. }
            ),
            "m anchors to row"
        );
        native_key(workspace, "escape", native, cx)
    })?;
    until(app, window, "menu dismissed", |workspace| {
        Ok(workspace
            .plugins
            .surface
            .native()
            .is_some_and(|panel| panel.frame().context_menu.is_none()))
    })
    .await?;
    observe_native_hit_frame(app, window).await?;
    step(app, window, |workspace, native, cx| {
        let panel = workspace.plugins.surface.native().unwrap();
        let pane = panel
            .frame()
            .panes
            .iter()
            .find(|pane| pane.id == "remote")
            .context("remote")?;
        let Content::List { rows, .. } = &pane.content else {
            anyhow::bail!("remote list");
        };
        let index = rows
            .iter()
            .position(|row| row.id == "refs/remotes/origin/main")
            .context("remote main row")?;
        let area = panel.pane_area("remote").context("remote geometry")?;
        let position = workspace
            .metrics
            .at(area.x as f32 + 6.5, area.y as f32 + 1.5 + index as f32);
        workspace.right_mouse_down(
            &MouseDownEvent {
                button: MouseButton::Right,
                position,
                click_count: 1,
                ..Default::default()
            },
            native,
            cx,
        );
        Ok(())
    })?;
    until(app, window, "remote pointer menu", |workspace| {
        Ok(workspace.plugins.surface.native().is_some_and(|panel| {
            panel.frame().context_menu.as_ref().is_some_and(|menu| {
                menu.target["class"] == "remote"
                    && menu.target["reference"]["name"] == "refs/remotes/origin/main"
            })
        }))
    })
    .await?;
    step(app, window, |workspace, native, cx| {
        ensure!(
            matches!(
                workspace
                    .plugins
                    .surface
                    .native()
                    .unwrap()
                    .frame()
                    .context_menu
                    .as_ref()
                    .unwrap()
                    .anchor,
                nanobug_plugin_sdk::panel::MenuAnchor::Pointer { .. }
            ),
            "right click anchors to pointer"
        );
        native_key(workspace, "escape", native, cx)
    })?;
    until(app, window, "remote menu dismissed", |workspace| {
        Ok(workspace
            .plugins
            .surface
            .native()
            .is_some_and(|panel| panel.frame().context_menu.is_none()))
    })
    .await?;
    step(app, window, |workspace, native, cx| {
        native_key(workspace, "2", native, cx)
    })?;
    until(app, window, "local ready for history", |workspace| {
        Ok(workspace
            .plugins
            .surface
            .native()
            .is_some_and(|panel| panel.focus() == "local"))
    })
    .await?;
    step(app, window, |workspace, native, cx| {
        native_key(workspace, "enter", native, cx)
    })?;
    until(app, window, "history menu target", |workspace| {
        Ok(workspace.plugins.surface.native().is_some_and(|panel| {
            panel.focus() == "history"
                && panel.frame().panes.iter().any(|pane| {
                    pane.id == "history"
                        && matches!(&pane.content,Content::List{rows,..} if !rows.is_empty())
                })
        }))
    })
    .await?;
    step(app, window, |workspace, native, cx| {
        native_key(workspace, "m", native, cx)
    })?;
    until(app, window, "commit menu visible", |workspace| {
        Ok(workspace.plugins.surface.native().is_some_and(|panel| {
            panel
                .frame()
                .context_menu
                .as_ref()
                .is_some_and(|menu| menu.target["class"] == "commit")
        }))
    })
    .await?;
    copy_commits(app, window, &[head], head).await?;
    step(app, window, |workspace, native, cx| {
        for token in ["V", "j", "m"] {
            native_key(workspace, token, native, cx)?;
        }
        Ok(())
    })?;
    until(app, window, "multi commit menu", |workspace| {
        Ok(workspace.plugins.surface.native().is_some_and(|panel| {
            panel.frame().context_menu.as_ref().is_some_and(|menu| {
                menu.target["commits"]
                    .as_array()
                    .is_some_and(|ids| ids.len() == 2)
            })
        }))
    })
    .await?;
    copy_commits(app, window, &ids, commits).await?;
    step(app, window, |workspace, native, cx| {
        native_key(workspace, "escape", native, cx)?;
        ensure!(
            workspace.plugins.surface.native().unwrap().focus() == "history",
            "Escape clears selection before returning"
        );
        native_key(workspace, "home", native, cx)
    })?;
    Ok(())
}

/// The host performs @clipboard in the key event. Only menu dismissal needs a guest reply.
async fn copy_commits(
    app: &gpui::AsyncApp,
    window: gpui::WindowHandle<Workspace>,
    ids: &[&str],
    expected: &str,
) -> Result<()> {
    let verify_copy = |cx: &gpui::Context<Workspace>| -> Result<()> {
        let copied = cx.read_from_clipboard().and_then(|item| item.text());
        ensure!(
            copied.as_deref() == Some(expected),
            "menu clipboard result: {copied:?}, expected {expected:?}"
        );
        Ok(())
    };
    step(app, window, |workspace, native, cx| {
        let panel = workspace.plugins.surface.native().context("Git panel")?;
        let menu = panel.frame().context_menu.as_ref().context("commit menu")?;
        ensure!(
            menu.target["commits"] == json!(ids),
            "wrong target: {:?}",
            menu.target
        );
        if ids.len() > 1 {
            let checkout = menu.tree.levels["root"]
                .items
                .iter()
                .find(|entry| entry.id == "root:checkout")
                .context("checkout action")?;
            ensure!(
                !checkout.enabled,
                "single target action cannot silently take the first member"
            );
        }
        native_key(workspace, "home", native, cx)?;
        native_key(workspace, "enter", native, cx)?;
        verify_copy(cx)
    })?;
    until(app, window, "copy closes menu and restores history", |ws| {
        Ok(ws.plugins.surface.native().is_some_and(|panel| {
            panel.frame().context_menu.is_none() && panel.focus() == "history"
        }))
    })
    .await?;
    step(app, window, |_, _, cx| verify_copy(cx))
}
